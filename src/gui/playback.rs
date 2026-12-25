//! Odtwarzanie: stan „teraz gra”, polecenia i pasek odtwarzacza na dole okna.
//!
//! Skąd wiemy, co gra (jak w Spotifast):
//! 1. Stan Spotify Connect wypychany przez serwer (`Event::Connect`), także dla innych urządzeń.
//! 2. Zdarzenia wbudowanego odtwarzacza (`Event::Player`): ładowanie, start, pauza, dokładna pozycja.
//! 3. Web API `/me/player` tylko wtedy, gdy wbudowany odtwarzacz nie działa (co 10 s).

use super::data::{self, slim};
use super::theme::icon;
use super::{Gui, panel, widgets};
use eframe::egui::{self, Align2, FontId, Rect, Sense};
use serde_json::{Value, json};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub struct Now {
    /// Utwór (w kształcie Web API); może przyjść chwilę po samym adresie.
    pub item: Option<Value>,
    pub uri: Option<String>,
    pub context: Option<String>,
    /// Aktywne urządzenie Connect: `{ id, name, volume_percent, is_local }`.
    pub device: Option<Value>,
    pub devices: Vec<Value>,
    pub connect_known: bool,
    pub playing: bool,
    pub loading: bool,
    position: u64,
    pub stamp: Instant,
    pub shuffle: bool,
    pub repeat: String,
    /// Ostatni utwór z poprzedniego uruchomienia, gotowy do wznowienia.
    pub restored: bool,
    pub next: Vec<String>,
    /// Utwór, o który właśnie poprosiliśmy: starszy stan z serwera go nie nadpisze.
    expect: Option<(String, Instant)>,
    loading_since: Option<Instant>,
    last_skip: Option<Instant>,
    remembered: Option<String>,
    last_saved: Option<(String, bool, Instant)>,
    refusals: Vec<Instant>,
    refusal_wait: u64,
    pub refused_until: Option<Instant>,
    volume_sent: Option<Instant>,
    volume_dirty: bool,
    /// Numer bieżącej serii ponownych połączeń; nowe zerwanie unieważnia starą.
    reconnect_gen: u64,
    /// Po przewinięciu przez użytkownika stare pozycje z odtwarzacza/serwera są ignorowane.
    seek_guard: Option<(u64, Instant)>,
    /// Kiedy ostatnio coś grało na tym komputerze: po zerwaniu połączenia wznawiamy od razu.
    live_at: Option<Instant>,
}

impl Default for Now {
    fn default() -> Self {
        Self {
            item: None,
            uri: None,
            context: None,
            device: None,
            devices: Vec::new(),
            connect_known: false,
            playing: false,
            loading: false,
            position: 0,
            stamp: Instant::now(),
            shuffle: false,
            repeat: "off".into(),
            restored: false,
            next: Vec::new(),
            expect: None,
            loading_since: None,
            last_skip: None,
            remembered: None,
            last_saved: None,
            refusals: Vec::new(),
            refusal_wait: 0,
            refused_until: None,
            volume_sent: None,
            volume_dirty: false,
            reconnect_gen: 0,
            seek_guard: None,
            live_at: None,
        }
    }
}

impl Now {
    /// Bieżąca pozycja w ms, liczona od ostatniego potwierdzonego stanu.
    pub fn position(&self) -> u64 {
        let length = self.item.as_ref().map_or(0, data::duration);
        let p = self.position + if self.playing { self.stamp.elapsed().as_millis() as u64 } else { 0 };
        if self.repeat == "track" && self.playing && length > 0 {
            return p % length;
        }
        if length > 0 { p.min(length) } else { p }
    }

    pub fn set_position(&mut self, ms: u64) {
        if let Some((target, at)) = self.seek_guard {
            let waited = at.elapsed();
            let expected = target + if self.playing { waited.as_millis() as u64 } else { 0 };
            // powtarzany utwór po przewinięciu pod sam koniec zaczyna od zera: to nie jest stara pozycja
            let length = self.item.as_ref().map_or(0, data::duration);
            let wrapped = self.repeat == "track" && length > 0 && ms < 3000 && expected + 3000 >= length;
            if !wrapped && waited < Duration::from_millis(2500) && ms.abs_diff(expected) > 3000 {
                return;
            }
            self.seek_guard = None;
        }
        self.position = ms;
        self.stamp = Instant::now();
    }

    pub(super) fn stamp_media(&mut self) {}

    pub fn uri(&self) -> &str {
        self.uri.as_deref().unwrap_or_default()
    }

    /// Inny utwór: ochrona po przewinięciu dotyczyła poprzedniego i odrzuciłaby pozycję 0 nowego.
    fn new_track(&mut self, uri: &str) {
        if !uri.is_empty() && self.uri.as_deref() != Some(uri) {
            self.seek_guard = None;
        }
    }

    fn expect(&mut self, uri: Option<&str>) {
        self.expect = uri.map(|u| (u.to_string(), Instant::now()));
    }

    fn start_loading(&mut self) {
        let at = self.position();
        self.set_position(at);
        self.playing = false;
        self.loading = true;
        self.loading_since = Some(Instant::now());
    }
}

fn epoch_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// Prośba o odtworzenie.
#[derive(Default, Clone)]
pub struct Play {
    pub context: Option<String>,
    pub offset: Option<String>,
    pub uris: Vec<String>,
    pub position: u64,
    /// Utwór pokazywany od razu, zanim serwer potwierdzi zmianę.
    pub item: Option<Value>,
}

impl Gui {
    /// Czy gra (lub ma grać) ten komputer.
    pub fn is_local(&self) -> bool {
        match &self.now.device {
            Some(d) => d["is_local"] == true || d["id"] == self.config.device_id.as_str(),
            None => false,
        }
    }

    fn here(&self) -> bool {
        self.now.device.is_none() || self.is_local()
    }

    // ── źródła stanu ──

    /// Zmiana utworu: szczegóły z pamięci albo pobrane w tle.
    fn set_track(&mut self, uri: &str) {
        if self.now.uri.as_deref() == Some(uri) && self.now.item.is_some() {
            return;
        }
        self.now.uri = Some(uri.to_string());
        self.now.restored = false;
        match self.meta.get(uri).cloned() {
            Some(item) => self.track_changed(item),
            None => self.need_meta(&[uri.to_string()]),
        }
    }

    /// Przyszły szczegóły utworów: może to ten, który właśnie gra.
    pub fn meta_arrived(&mut self) {
        if let Some(uri) = self.now.uri.clone()
            && self.now.item.as_ref().is_none_or(|i| data::uri(i) != uri)
            && let Some(item) = self.meta.get(&uri).cloned()
        {
            self.track_changed(item);
        }
    }

    fn track_changed(&mut self, item: Value) {
        let uri = data::uri(&item).to_string();
        self.now.item = Some(item.clone());
        self.check_likes([uri.clone()]);
        if self.full || self.panel == Some(panel::Tab::Lyrics) {
            self.need_lyrics(&item);
        }
        if let Some(url) = data::cover(&item, 640) {
            self.images.warm(&url, 640);
        }
        // okładka i szczegóły następnego utworu, zanim skończy się bieżący
        let next: Vec<String> = self.now.next.iter().take(3).cloned().collect();
        self.need_meta(&next);
    }

    /// Stan Spotify Connect wypchnięty przez serwer.
    pub fn connect_event(&mut self, s: Value) {
        self.now.connect_known = true;
        self.now.devices = s["devices"].as_array().cloned().unwrap_or_default();
        let Some(track) = s["track"].as_str().map(str::to_string) else {
            // nic nie jest aktywne: zostaje ostatni utwór, gotowy do wznowienia
            if self.now.device.is_some() {
                let at = self.now.position();
                self.now.set_position(at);
                self.now.device = None;
                self.now.playing = false;
                self.now.loading = false;
            }
            return;
        };
        // tuż po naszej zmianie głośności telefonu serwer potrafi przysłać jeszcze starą wartość
        let kept_volume = self
            .now
            .device
            .as_ref()
            .filter(|_| !self.here() && self.now.volume_sent.is_some_and(|t| t.elapsed() < Duration::from_secs(2)))
            .map(|d| (d["id"].clone(), d["volume_percent"].clone()));
        self.now.device = s["device"].as_object().map(|d| Value::Object(d.clone()));
        if let (Some((id, volume)), Some(d)) = (kept_volume, self.now.device.as_mut())
            && d["id"] == id
        {
            d["volume_percent"] = volume;
        }
        if let Some((want, at)) = &self.now.expect {
            if *want != track && at.elapsed() < Duration::from_secs(4) {
                return;
            }
            self.now.expect = None;
        }
        self.now.new_track(&track);
        self.now.context = s["context"].as_str().map(str::to_string);
        self.now.shuffle = s["shuffle"] == true;
        self.now.repeat = s["repeat"].as_str().unwrap_or("off").to_string();
        self.now.next = s["next"].as_array().into_iter().flatten().filter_map(|u| u.as_str().map(str::to_string)).collect();
        let playing = s["playing"] == true;
        // dla tego komputera ważniejsze są zdarzenia odtwarzacza (dokładna pozycja i ładowanie)
        // (także w trakcie grania: serwerowa pozycja bywa stara i cofała tekst piosenki na początek)
        let engine_fresh = self.is_local() && (self.now.loading || (self.player_running && self.now.uri() == track && self.now.position() > 0));
        if !engine_fresh {
            let mut position = s["position"].as_i64().unwrap_or(0);
            if playing {
                position += (epoch_ms() - s["timestamp"].as_i64().unwrap_or(0)).clamp(0, 10_000);
            }
            self.now.playing = playing;
            self.now.set_position(position.max(0) as u64);
        }
        self.set_track(&track);
        let next: Vec<String> = self.now.next.iter().take(3).cloned().collect();
        self.need_meta(&next);
        self.after_change();
    }

    /// Zdarzenie wbudowanego odtwarzacza.
    pub fn engine_event(&mut self, e: &Value) {
        let state = e["state"].as_str().unwrap_or_default();
        let uri = e["uri"].as_str().unwrap_or_default().to_string();
        let position = e["position"].as_u64().unwrap_or(0);
        if !self.here() {
            return;
        }
        // Soloist wczytuje muzykę przez serwer Spotify, więc przez chwilę melduje jeszcze poprzedni utwór
        if self.config.soloist() && self.now.expect.as_ref().is_some_and(|(want, at)| *want != uri && at.elapsed() < Duration::from_secs(4)) {
            return;
        }
        if self.now.device.is_none() {
            self.now.device = Some(json!({ "id": self.config.device_id, "name": self.config.device_name, "is_local": true }));
        }
        if state != "position" {
            self.now.new_track(&uri);
        }
        match state {
            "loading" => {
                self.now.loading = true;
                self.now.loading_since = Some(Instant::now());
                self.now.playing = false;
                self.now.set_position(position);
            }
            "playing" => {
                self.now.loading = false;
                self.now.playing = true;
                self.now.set_position(position);
                self.now.refusal_wait = 0;
                self.now.live_at = Some(Instant::now());
            }
            "paused" => {
                self.now.loading = false;
                self.now.playing = false;
                self.now.set_position(position);
            }
            "position" => {
                if self.now.uri() == uri {
                    self.now.set_position(position);
                }
                return;
            }
            "stopped" => {
                let was_on = self.now.playing || self.now.loading;
                self.now.loading = false;
                self.now.playing = false;
                // muzyka nie może po prostu ucichnąć: po końcu kolejki gramy propozycje
                if was_on && self.player_running {
                    self.now.live_at = Some(Instant::now());
                    let last = if uri.is_empty() { self.now.uri().to_string() } else { uri.clone() };
                    // chwilę czekamy: zatrzymanie bywa też skutkiem zerwanego połączenia (wtedy wznawiamy ten sam utwór)
                    let sink = self.sink();
                    self.rt.spawn(async move {
                        tokio::time::sleep(Duration::from_millis(1500)).await;
                        sink.apply(move |g| {
                            if g.player_running && !g.now.playing && !g.now.loading {
                                g.keep_playing(&last);
                            }
                        });
                    });
                }
            }
            "unavailable" => {
                self.now.loading = false;
                self.now.playing = false;
                self.unavailable();
                return;
            }
            _ => return,
        }
        if !uri.is_empty() {
            self.now.expect = None;
            self.set_track(&uri);
        }
        self.after_change();
    }

    /// Stan z Web API (gdy wbudowany odtwarzacz nie działa).
    fn web_state(&mut self, p: Value) {
        if !p["item"].is_object() {
            if self.now.device.is_some() {
                let at = self.now.position();
                self.now.set_position(at);
                self.now.device = None;
                self.now.playing = false;
            }
            return;
        }
        let uri = data::uri(&p["item"]).to_string();
        if let Some((want, at)) = &self.now.expect {
            if *want != uri && at.elapsed() < Duration::from_secs(4) {
                return;
            }
            self.now.expect = None;
        }
        self.now.new_track(&uri);
        self.meta.insert(uri.clone(), slim(&p["item"]));
        let mut device = p["device"].clone();
        device["is_local"] = json!(device["id"] == self.config.device_id.as_str());
        self.now.device = Some(device);
        self.now.playing = p["is_playing"] == true;
        self.now.loading = false;
        self.now.set_position(p["progress_ms"].as_u64().unwrap_or(0));
        self.now.shuffle = p["shuffle_state"] == true;
        self.now.repeat = p["repeat_state"].as_str().unwrap_or("off").to_string();
        self.now.context = p["context"]["uri"].as_str().map(str::to_string);
        self.set_track(&uri);
        self.after_change();
    }

    /// Po każdej zmianie: historia, zapamiętanie ostatniego utworu.
    fn after_change(&mut self) {
        let Some(item) = self.now.item.clone() else { return };
        let uri = data::uri(&item).to_string();
        if self.now.playing && self.is_local() && self.now.remembered.as_deref() != Some(&uri) {
            self.now.remembered = Some(uri.clone());
            self.fire("historyAdd", slim(&item), false);
        }
        let Some(me) = self.me.as_ref() else { return };
        if self.now.restored || self.now.loading {
            return;
        }
        let fresh = self.now.last_saved.as_ref().is_some_and(|(u, playing, at)| {
            *u == uri && *playing == self.now.playing && at.elapsed() < Duration::from_secs(4)
        });
        if fresh {
            return;
        }
        self.now.last_saved = Some((uri, self.now.playing, Instant::now()));
        let last = json!({
            "user": me["id"],
            "item": slim(&item),
            "context": self.now.context,
            "position": self.now.position(),
        });
        self.fire("lastSave", last, false);
    }

    /// Pokazuje ostatni utwór po uruchomieniu, gotowy do odtworzenia.
    pub fn restore_last(&mut self) {
        self.call("lastGet", Value::Null, |g, r| {
            let Ok(last) = r else { return };
            let user = g.me.as_ref().map(|m| m["id"].clone());
            if !last["item"].is_object() || Some(&last["user"]) != user.as_ref() || g.now.item.is_some() {
                return;
            }
            let item = last["item"].clone();
            g.now.uri = Some(data::uri(&item).to_string());
            g.now.item = Some(item.clone());
            g.now.context = last["context"].as_str().map(str::to_string);
            g.now.set_position(last["position"].as_u64().unwrap_or(0));
            g.now.restored = true;
            g.check_likes([data::uri(&item).to_string()]);
        });
    }

    // ── odtwarzacz na tym komputerze ──

    pub fn start_player(&mut self, quiet: bool, resume_after: bool) {
        if !self.player_set_up || self.starting_player {
            return;
        }
        self.starting_player = true;
        let live = self.now.playing || self.now.loading || self.now.live_at.is_some_and(|t| t.elapsed() < Duration::from_secs(20));
        let resume = resume_after && self.now.item.is_some() && live && self.here();
        self.call("playerStart", Value::Null, move |g, r| {
            g.starting_player = false;
            match r {
                Ok(_) => {
                    g.player_running = true;
                    if let Some(text) = g.ready_toast.take() {
                        g.toast(g.t(text));
                    }
                    if resume {
                        g.resume();
                    }
                    if g.panel == Some(panel::Tab::Devices) {
                        panel::opened(g, panel::Tab::Devices);
                    }
                }
                Err(e) => {
                    g.player_running = false;
                    g.ready_toast = None;
                    if quiet {
                        let text = g.lang.f("Could not start the player: {0}", &[&g.lang.error(&e)]);
                        g.push_toast(text, true);
                    } else {
                        g.error(&e);
                    }
                }
            }
        });
    }

    /// Pierwsza konfiguracja (osobna zgoda w przeglądarce) albo ponowne połączenie.
    pub fn connect_player(&mut self) {
        if self.player_set_up {
            self.ready_toast = Some("Player ready");
            self.start_player(false, true);
            return;
        }
        self.starting_player = true;
        self.call("playerSetup", Value::Null, |g, r| {
            g.starting_player = false;
            match r {
                Ok(_) => {
                    g.player_set_up = true;
                    g.player_running = true;
                    g.toast(g.t("Player ready"));
                }
                Err(e) => g.error(&e),
            }
        });
    }

    pub fn player_stopped(&mut self) {
        self.player_running = false;
        if self.config.soloist() {
            // zerwało się tylko połączenie do czytania biblioteki; Soloist gra dalej
            self.now.reconnect_gen += 1;
            self.reconnect(self.now.reconnect_gen, 0, false, SystemTime::now());
            return;
        }
        // Spotify co jakiś czas zamyka połączenie z serwerem; łączymy się od razu i po cichu
        // wznawiamy od tego samego miejsca (komunikat tylko, gdyby ponowne połączenie się nie udało)
        if self.now.playing || self.now.loading {
            self.now.live_at = Some(Instant::now());
        }
        let live = self.now.live_at.is_some_and(|t| t.elapsed() < Duration::from_secs(20));
        let resume = live && self.now.item.is_some() && self.here();
        let at = self.now.position();
        self.now.playing = false;
        self.now.loading = false;
        self.now.set_position(at);
        self.now.reconnect_gen += 1;
        self.reconnect(self.now.reconnect_gen, 0, resume, SystemTime::now());
    }

    /// Ponawia połączenie coraz rzadziej, aż się uda (np. Wi-Fi wraca dopiero po kilkunastu sekundach).
    fn reconnect(&mut self, series: u64, attempt: usize, resume: bool, lost: SystemTime) {
        const WAIT_MS: [u64; 6] = [800, 3_000, 8_000, 20_000, 40_000, 60_000];
        let wait = Duration::from_millis(WAIT_MS[attempt.min(WAIT_MS.len() - 1)]);
        let sink = self.sink();
        self.rt.spawn(async move {
            tokio::time::sleep(wait).await;
            sink.apply(move |g| {
                if series != g.now.reconnect_gen || g.me.is_none() || !g.player_set_up || g.player_running {
                    return;
                }
                if g.starting_player {
                    g.reconnect(series, attempt, resume, lost);
                    return;
                }
                g.starting_player = true;
                g.call("playerStart", Value::Null, move |g, r| {
                    g.starting_player = false;
                    match r {
                        Ok(_) => {
                            g.player_running = true;
                            // po długiej przerwie (np. uśpienie) muzyka nie może nagle sama ruszyć
                            let recent = lost.elapsed().is_ok_and(|t| t < Duration::from_secs(120));
                            if resume && recent && !g.now.playing && !g.now.loading && g.here() {
                                g.resume();
                            }
                            if g.panel == Some(panel::Tab::Devices) {
                                panel::opened(g, panel::Tab::Devices);
                            }
                        }
                        Err(e) => {
                            if attempt == 3 {
                                let text = g.lang.f("Could not start the player: {0}", &[&g.lang.error(&e)]);
                                g.push_toast(text, true);
                            }
                            g.reconnect(series, attempt + 1, resume, lost);
                        }
                    }
                });
            });
        });
    }

    /// Pojedynczy niedostępny utwór librespot pomija sam. Seria oznacza, że Spotify odmawia
    /// kluczy do dźwięku: każda następna próba to kolejna odmowa, więc zatrzymujemy odtwarzacz.
    fn unavailable(&mut self) {
        let now = Instant::now();
        self.now.refusals.retain(|t| now.duration_since(*t) < Duration::from_secs(20));
        self.now.refusals.push(now);
        // Wcześniej seria odmów zatrzymywała cały odtwarzacz i muzyka cichła „bez powodu”.
        // Teraz nigdy nie zatrzymujemy: librespot sam przechodzi do następnego utworu,
        // a my tylko raz na serię informujemy, że utwór został pominięty.
        if self.now.refusals.len() == 1 {
            self.error(self.t("This song cannot be played here."));
        } else if self.now.refusals.len() == 3 {
            self.error(self.t("Spotify refuses to play here. Try the Soloist engine in Settings."));
        }
    }

    /// Koniec kolejki na tym komputerze: gdy autoodtwarzanie jest włączone, gramy dalej podobną muzykę
    /// (wykonawca ostatniego utworu, a jego kontekst Spotify dalej przedłuża własnymi propozycjami).
    fn keep_playing(&mut self, last: &str) {
        if !self.config.autoplay {
            return;
        }
        // zabezpieczenie przed pętlą, gdyby i to się nie udało
        let id = egui::Id::unique("autoplay-fallback");
        let now = self.ctx.input(|i| i.time);
        let before: f64 = self.ctx.data(|d| d.get_temp(id)).unwrap_or(-100.0);
        if now - before < 20.0 {
            return;
        }
        self.ctx.data_mut(|d| d.insert_temp(id, now));
        let item = self.meta.get(last).cloned().or_else(|| self.now.item.clone());
        let Some((artist, _)) = item.as_ref().and_then(|i| data::first_artist(i).map(|(a, n)| (a.to_string(), n.to_string()))) else { return };
        self.play_context(&format!("spotify:artist:{artist}"), None);
    }

    fn local(&mut self, action: &'static str, extra: Value, fallback: impl FnOnce(&mut Gui) + Send + 'static) {
        let mut args = extra;
        args["action"] = json!(action);
        self.call("local", args, move |g, r| {
            if r.is_err() {
                fallback(g);
            }
        });
    }

    /// Polecenie przez Web API dla aktywnego urządzenia.
    fn remote(&mut self, method: &'static str, path: &str) {
        let device = self.now.device.as_ref().map(|d| data::id(d).to_string()).unwrap_or_default();
        let sep = if path.contains('?') { '&' } else { '?' };
        let path = if device.is_empty() { path.to_string() } else { format!("{path}{sep}device_id={device}") };
        self.api(method, path, None, |g, r| {
            if let Err(e) = r {
                g.error(&e);
            }
            g.poll_soon();
        });
    }

    fn poll_soon(&mut self) {
        if !self.player_running {
            self.last_poll = Instant::now() - Duration::from_secs(9);
        }
    }

    // ── polecenia ──

    pub fn play(&mut self, mut req: Play) {
        if self.here() && self.now.refused_until.is_some_and(|t| t > Instant::now()) {
            let left = self.now.refused_until.map_or(0, |t| t.saturating_duration_since(Instant::now()).as_secs());
            let text = self.lang.f("Spotify refused to unlock the audio. Trying again in {0} s.", &[&left]);
            self.push_toast(text, true);
            return;
        }
        if let Some(item) = req.item.clone() {
            // klikniętą piosenkę pokazujemy od razu, zanim cokolwiek zostanie pobrane lub załadowane
            let uri = data::uri(&item).to_string();
            self.meta.entry(uri.clone()).or_insert_with(|| slim(&item));
            self.now.uri = Some(uri.clone());
            self.now.item = Some(item.clone());
            self.now.restored = false;
            self.now.seek_guard = None;
            self.now.set_position(req.position);
            self.now.start_loading();
            self.now.expect(Some(&uri));
            self.track_changed(item);
        }
        // librespot nie umie wczytać „Polubionych” jako listy, więc podajemy mu same utwory
        if let Some(ctx) = req.context.clone().filter(|c| c.ends_with(":collection")) {
            let key = super::pages::liked_key(self);
            if let Some((_, rows)) = self.memory.get(&key) {
                let mut uris: Vec<String> = rows.iter().filter(|r| data::playable(r)).map(|r| data::uri(r).to_string()).collect();
                uris = queue_from(uris, req.offset.as_deref(), self.now.shuffle);
                req.uris = uris;
                req.context = None;
                req.offset = None;
            } else {
                // listy jeszcze nie ma w pamięci: wczytujemy ją i próbujemy jeszcze raz
                let _ = ctx;
                super::pages::load_liked_then(self, move |g| g.play(req));
                return;
            }
        }
        if req.context.is_none() && req.uris.is_empty() {
            return;
        }
        if self.here() {
            if self.player_running {
                self.play_local(req, true);
            } else if self.player_set_up {
                self.start_player(true, false);
                let sink = self.sink();
                // odtwarzacz startuje w tle; po starcie wczytujemy utwór
                self.rt.spawn(async move {
                    for _ in 0..60 {
                        tokio::time::sleep(Duration::from_millis(250)).await;
                        let (tx, rx) = tokio::sync::oneshot::channel();
                        sink.apply(move |g| {
                            let _ = tx.send((g.player_running, g.starting_player));
                        });
                        match rx.await {
                            Ok((true, _)) => {
                                sink.apply(move |g| g.play_local(req, false));
                                return;
                            }
                            Ok((false, false)) => return,
                            _ => {}
                        }
                    }
                });
            } else {
                self.now.loading = false;
                self.error(self.t("Set up playback on this computer first."));
                if self.panel != Some(panel::Tab::Devices) {
                    self.toggle_panel(panel::Tab::Devices);
                }
            }
        } else {
            self.play_remote(req);
        }
    }

    fn play_local(&mut self, req: Play, retry: bool) {
        if req.item.is_none() {
            self.now.expect(None);
            self.now.start_loading();
        }
        let args = json!({
            "action": "load",
            "context": req.context,
            "track": req.offset,
            "uris": if req.uris.is_empty() { Value::Null } else { json!(req.uris) },
            "position": req.position,
        });
        self.call("local", args, move |g, r| {
            if r.is_err() {
                if retry && g.player_set_up && !g.config.soloist() {
                    // odtwarzacz właśnie się restartuje: próbujemy ponownie po starcie
                    g.player_running = false;
                    g.start_player(true, false);
                    let sink = g.sink();
                    g.rt.spawn(async move {
                        tokio::time::sleep(Duration::from_secs(3)).await;
                        sink.apply(move |g| g.play_local(req, false));
                    });
                } else {
                    g.now.loading = false;
                    if let Err(e) = r {
                        g.error(&e);
                    }
                }
            }
        });
    }

    fn play_remote(&mut self, req: Play) {
        let device = self.now.device.as_ref().map(|d| data::id(d).to_string()).unwrap_or_default();
        let mut body = json!({ "position_ms": req.position });
        match &req.context {
            Some(c) => {
                body["context_uri"] = json!(c);
                if let Some(o) = &req.offset {
                    body["offset"] = json!({ "uri": o });
                }
            }
            None => body["uris"] = json!(req.uris.iter().take(100).collect::<Vec<_>>()),
        }
        let path = format!("/me/player/play?device_id={device}");
        let fallback = req.offset.clone();
        self.api("PUT", path.clone(), Some(body), move |g, r| {
            if r.is_err() {
                // kontekst nie dał się wczytać: gramy sam utwór
                if let Some(uri) = fallback {
                    g.api("PUT", path, Some(json!({ "uris": [uri], "position_ms": req.position })), |g, r| {
                        if let Err(e) = r {
                            g.now.loading = false;
                            g.error(&e);
                        }
                    });
                } else if let Err(e) = r {
                    g.now.loading = false;
                    g.error(&e);
                }
            }
            g.poll_soon();
        });
    }

    pub fn play_context(&mut self, context: &str, offset: Option<&Value>) {
        self.play(Play {
            context: Some(context.to_string()),
            offset: offset.map(|t| data::uri(t).to_string()),
            item: offset.cloned(),
            ..Default::default()
        });
    }

    pub fn play_tracks(&mut self, uris: Vec<String>, item: Option<Value>) {
        self.play(Play { uris, item, ..Default::default() });
    }

    /// Wznawia bieżący (także zapamiętany) utwór od zapisanego miejsca.
    pub fn resume(&mut self) {
        let Some(item) = self.now.item.clone() else {
            self.toast(self.t("Pick a song first."));
            return;
        };
        let position = self.now.position();
        let uri = data::uri(&item).to_string();
        let context = self.now.context.clone().filter(|c| c.contains(":album:") || c.contains(":playlist:") || c.ends_with(":collection"));
        self.play(Play {
            offset: context.as_ref().map(|_| uri.clone()),
            uris: if context.is_none() { vec![uri] } else { Vec::new() },
            context,
            position,
            item: Some(item),
        });
    }

    pub fn toggle(&mut self) {
        if self.now.item.is_none() {
            self.toast(self.t("Pick a song first."));
            return;
        }
        let on = !(self.now.playing || self.now.loading);
        self.set_playing(on);
    }

    pub fn set_playing(&mut self, on: bool) {
        if self.now.device.is_none() {
            if on {
                self.resume();
            }
            return;
        }
        let at = self.now.position();
        if self.is_local() && self.player_running {
            // pauza jest natychmiastowa, a wznowienie czeka na potwierdzenie odtwarzacza
            if !on {
                self.now.set_position(at);
                self.now.playing = false;
            }
            self.local(if on { "play" } else { "pause" }, json!({}), move |g| {
                if on { g.resume() }
            });
            return;
        }
        self.now.set_position(at);
        self.now.playing = on;
        self.remote("PUT", if on { "/me/player/play" } else { "/me/player/pause" });
    }

    pub fn skip(&mut self, next: bool) {
        // seria szybkich kliknięć nie może zasypać odtwarzacza poleceniami
        if self.now.last_skip.is_some_and(|t| t.elapsed() < Duration::from_millis(350)) {
            return;
        }
        self.now.last_skip = Some(Instant::now());
        if self.now.item.is_some() && self.now.device.is_none() {
            self.resume();
            return;
        }
        if self.is_local() && self.player_running {
            self.now.seek_guard = None;
            let restart = !next && self.now.position() > 3000;
            if restart {
                self.now.set_position(0);
            } else if next
                && let Some(item) = self.now.next.first().and_then(|u| self.meta.get(u)).cloned()
                && self.now.repeat != "track"
            {
                // następny utwór jest znany: pokazujemy go bez czekania na serwer
                self.now.uri = Some(data::uri(&item).to_string());
                self.now.expect(Some(data::uri(&item)));
                self.now.set_position(0);
                self.track_changed(item);
            }
            self.now.start_loading();
            self.local(if next { "next" } else { "prev" }, json!({}), |g| g.now.loading = false);
            return;
        }
        self.remote("POST", if next { "/me/player/next" } else { "/me/player/previous" });
    }

    pub fn seek(&mut self, ms: u64) {
        self.now.seek_guard = None;
        self.seek_inner(ms);
        self.now.seek_guard = Some((ms, Instant::now()));
    }

    fn seek_inner(&mut self, ms: u64) {
        self.now.set_position(ms);
        if self.now.device.is_none() {
            return;
        }
        if self.is_local() && self.player_running {
            // bez stanu „ładowanie”: po przewinięciu w tym samym utworze odtwarzacz przysyła tylko
            // pozycję (bez „playing”), więc takie ładowanie nigdy by się nie kończyło i tekst by stanął
            self.now.set_position(ms);
            self.local("seek", json!({ "position": ms }), |_| {});
            return;
        }
        self.remote("PUT", &format!("/me/player/seek?position_ms={ms}"));
    }

    pub fn toggle_shuffle(&mut self) {
        if self.now.device.is_none() {
            self.toast(self.t("Start playback first."));
            return;
        }
        let on = !self.now.shuffle;
        self.now.shuffle = on;
        if self.is_local() && self.player_running {
            self.local("shuffle", json!({ "on": on }), |_| {});
        } else {
            self.remote("PUT", &format!("/me/player/shuffle?state={on}"));
        }
    }

    pub fn cycle_repeat(&mut self) {
        if self.now.device.is_none() {
            self.toast(self.t("Start playback first."));
            return;
        }
        let mode = match self.now.repeat.as_str() {
            "off" => "context",
            "context" => "track",
            _ => "off",
        };
        self.now.repeat = mode.into();
        if self.is_local() && self.player_running {
            self.local("repeat", json!({ "mode": mode }), |_| {});
        } else {
            self.remote("PUT", &format!("/me/player/repeat?state={mode}"));
        }
    }

    /// Głośność urządzenia, które gra: gdy to telefon lub głośnik, to jego, nie tego komputera.
    pub fn volume(&self) -> u8 {
        let remote = self.now.device.as_ref().filter(|_| !self.here()).and_then(|d| d["volume_percent"].as_u64());
        remote.map_or(self.config.volume, |v| v.min(100) as u8)
    }

    pub fn set_volume(&mut self, percent: u8) {
        let percent = percent.min(100);
        if self.here() {
            self.config.volume = percent;
        }
        if let Some(d) = self.now.device.as_mut() {
            d["volume_percent"] = json!(percent);
        }
        self.now.volume_dirty = true;
        self.push_volume();
    }

    /// Lokalnie zmiana idzie prosto do odtwarzacza (często), zdalnie przez Web API (rzadziej).
    fn push_volume(&mut self) {
        if !self.now.volume_dirty {
            return;
        }
        let local = self.here();
        let gap = Duration::from_millis(if local { 30 } else { 250 });
        if self.now.volume_sent.is_some_and(|t| t.elapsed() < gap) {
            return;
        }
        self.now.volume_dirty = false;
        self.now.volume_sent = Some(Instant::now());
        let v = self.volume();
        if local {
            self.fire("volume", json!(v), false);
        } else if let Some(d) = self.now.device.as_ref() {
            let path = format!("/me/player/volume?volume_percent={v}&device_id={}", data::id(d));
            self.api("PUT", path, None, |g, r| {
                if let Err(e) = r {
                    g.error(&e);
                }
            });
        }
    }

    pub fn queue_add(&mut self, uri: &str) {
        let uri = uri.to_string();
        if self.is_local() && self.player_running {
            self.call("local", json!({ "action": "queue", "uri": uri }), |g, r| match r {
                Ok(_) => g.toast(g.t("Added to queue")),
                Err(e) => g.error(&e),
            });
            return;
        }
        let device = self.now.device.as_ref().map(|d| data::id(d).to_string()).unwrap_or_default();
        let path = format!("/me/player/queue?{}", super::query(&[("uri", &uri), ("device_id", &device)]));
        self.api("POST", path, None, |g, r| match r {
            Ok(_) => g.toast(g.t("Added to queue")),
            Err(e) => g.error(&e),
        });
    }

    pub fn transfer(&mut self, device: &Value) {
        let id = data::id(device).to_string();
        let name = data::name(device).to_string();
        if id == self.config.device_id && !self.player_running {
            self.start_player(false, false);
        }
        let body = json!({ "device_ids": [id], "play": self.now.playing });
        self.api("PUT", "/me/player", Some(body), move |g, r| match r {
            Ok(_) => {
                let text = g.lang.f("Switched to: {0}", &[&name]);
                g.toast(text);
                g.poll_soon();
            }
            Err(e) => g.error(&e),
        });
    }

    pub fn media_action(&mut self, action: &str) {
        match action {
            "toggle" => self.toggle(),
            "play" => self.set_playing(true),
            "pause" => self.set_playing(false),
            "next" => self.skip(true),
            "prev" => self.skip(false),
            "shuffle" => self.toggle_shuffle(),
            "repeat" => self.cycle_repeat(),
            _ => {}
        }
    }
}

/// Najdłuższa kolejka układana z „Polubionych”.
const QUEUE_LIMIT: usize = 1000;

/// Kolejka z listy utworów: od klikniętego (bez losowania) albo cała przetasowana,
/// z klikniętym utworem na początku.
fn queue_from(mut uris: Vec<String>, start: Option<&str>, random: bool) -> Vec<String> {
    let at = start.and_then(|s| uris.iter().position(|u| u == s));
    if random {
        match at {
            Some(at) => {
                uris.swap(0, at);
                shuffle(&mut uris[1..]);
            }
            None => shuffle(&mut uris),
        }
    } else if let Some(at) = at {
        uris.drain(..at);
    }
    uris.truncate(QUEUE_LIMIT);
    uris
}

fn shuffle(list: &mut [String]) {
    for i in (1..list.len()).rev() {
        let j = rand::random_range(0..=i);
        list.swap(i, j);
    }
}

/// Raz na klatkę: zapasowe odpytywanie, głośność, koniec utworu, zawieszone ładowanie.
pub fn tick(g: &mut Gui) {
    g.push_volume();
    if g.me.is_none() {
        return;
    }
    // gdyby nic nie ruszyło, kółko nie może kręcić się w nieskończoność
    if g.now.loading && g.now.loading_since.is_some_and(|t| t.elapsed() > Duration::from_secs(8)) {
        g.now.loading = false;
        g.now.loading_since = None;
    }
    if g.player_running {
        return;
    }
    // bez wbudowanego odtwarzacza nie ma stanu z Connect: pytamy Web API
    let hidden = g.ctx.input(|i| i.viewport().minimized.unwrap_or(false));
    let every = Duration::from_secs(if hidden { 60 } else { 15 });
    if g.last_poll.elapsed() >= every {
        g.last_poll = Instant::now();
        g.get("/me/player?additional_types=episode", |g, r| {
            if let Ok(p) = r {
                g.web_state(p);
            }
        });
    }
    g.ctx.request_repaint_after(every);
}

// ── pasek odtwarzacza ──

/// Pasek odtwarzacza (`.player`): trzy kolumny 1fr / 1,5fr / 1fr z odstępem 18, więc środek
/// zawsze leży dokładnie pośrodku okna, a lewa i prawa strona są lustrzane.
pub fn bar(g: &mut Gui, ui: &mut egui::Ui) {
    // poświata tylko w ciemnym motywie (na jasnym wyglądałaby jak brudna plama)
    super::theme::glow_set(ui.ctx(), g.dark());
    bar_inner(g, ui);
    super::theme::glow_set(ui.ctx(), false);
}

fn bar_inner(g: &mut Gui, ui: &mut egui::Ui) {
    let p = g.p;
    let area = ui.max_rect();
    ui.allocate_rect(area, Sense::hover());
    let unit = ((area.width() - 36.0) / 3.5).max(60.0);
    let col = |x: f32, w: f32| Rect::from_min_size(egui::pos2(area.left() + x, area.top()), egui::vec2(w, area.height()));
    let left = col(0.0, unit);
    let mid = col(unit + 18.0, unit * 1.5);
    let right = col(unit * 2.5 + 36.0, unit);
    let child = |ui: &mut egui::Ui, rect: Rect, layout: egui::Layout| {
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(layout));
        c.spacing_mut().item_spacing = egui::Vec2::ZERO;
        c
    };
    let mut l = child(ui, left, egui::Layout::left_to_right(egui::Align::Center));
    now_playing(g, &mut l, left);
    let mut m = child(ui, mid, egui::Layout::top_down(egui::Align::Center));
    controls(g, &mut m, mid);
    let mut r = child(ui, right, egui::Layout::right_to_left(egui::Align::Center));
    r.spacing_mut().item_spacing.x = 6.0;
    // Przejście do widoku pełnoekranowego: trzy ikony po kolei (od lewej) spadają i lekko się przekręcają,
    // potem zwija się ich miejsce, przycisk „widok” wyjeżdża w prawo i wjeżdża „×”, a za nim pełny ekran,
    // który odsuwa głośność. Wyjście odtwarza to samo od końca.
    let k = r.ctx().animate_value_with_time(egui::Id::unique("bar-full"), if g.full { 1.0 } else { 0.0 }, 1.1);
    let ph = |start: f32, dur: f32| widgets::ease(((k - start) / dur).clamp(0.0, 1.0));
    let swap = ph(0.6, 0.25);
    let (slot, _) = r.allocate_exact_size(egui::vec2(36.0, 36.0), Sense::hover());
    if swap < 1.0 {
        let mut c = r.new_child(egui::UiBuilder::new().id_salt("bar-expand").max_rect(slot.translate(egui::vec2(30.0 * swap, 0.0))));
        c.set_opacity(1.0 - swap);
        if widgets::icon_button(&mut c, &p, icon::EXPAND, 20.0, false, g.t("Full screen")).clicked() && !g.full && swap < 0.5 {
            g.set_full(true);
        }
    }
    if swap > 0.0 {
        let mut c = r.new_child(egui::UiBuilder::new().id_salt("bar-close").max_rect(slot.translate(egui::vec2(30.0 * (1.0 - swap), 0.0))));
        c.set_opacity(swap);
        if widgets::icon_button(&mut c, &p, icon::CLOSE, 20.0, false, g.t("Close")).clicked() && g.full && swap > 0.5 {
            g.set_full(false);
        }
    }
    let grow = ph(0.78, 0.22);
    if grow > 0.0 {
        let (slot, _) = r.allocate_exact_size(egui::vec2(36.0 * grow, 36.0), Sense::hover());
        let at = egui::Rect::from_min_size(egui::pos2(slot.right() - 36.0 + 20.0 * (1.0 - grow), slot.top()), egui::vec2(36.0, 36.0));
        let mut c = r.new_child(egui::UiBuilder::new().id_salt("bar-fullscreen").max_rect(at));
        c.set_opacity(grow);
        let (glyph, tip) = if g.os_full { (icon::WINDOWED, "Exit full screen") } else { (icon::FULLSCREEN, "Full screen") };
        if widgets::icon_button(&mut c, &p, glyph, 20.0, false, g.t(tip)).clicked() && g.full && grow > 0.5 {
            g.set_os_full(!g.os_full);
        }
    }    r.add_space(6.0);
    let volume = g.volume();
    let (changed, _) = widgets::bar(&mut r, &p, f32::from(volume) / 100.0, 104.0);
    if let Some(v) = changed {
        g.set_volume((v * 100.0).round() as u8);
    }
    // tylko prawdziwe zdarzenia kółka: wygasające przewijanie strony nie może ruszać głośnością
    let scroll: f32 = r.ctx().input(|i| {
        i.events
            .iter()
            .map(|e| if let egui::Event::MouseWheel { delta, .. } = e { delta.y } else { 0.0 })
            .sum()
    });
    if r.rect_contains_pointer(r.min_rect()) && scroll != 0.0 {
        let v = (i32::from(g.volume()) + if scroll > 0.0 { 4 } else { -4 }).clamp(0, 100);
        g.set_volume(v as u8);
    }
    let mute_glyph = if volume == 0 { icon::MUTE } else { icon::VOLUME };
    if widgets::icon_button(&mut r, &p, mute_glyph, 20.0, false, g.t("Mute")).clicked() {
        let restore = r.ctx().data_mut(|d| *d.get_temp_mut_or(egui::Id::unique("before-mute"), 70u8));
        if volume > 0 {
            r.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("before-mute"), volume));
            g.set_volume(0);
        } else {
            g.set_volume(restore.max(10));
        }
    }
    let collapse = ph(0.45, 0.15);
    for (i, (tab, glyph, tip)) in [
        (panel::Tab::Devices, icon::SPEAKER, "Devices"),
        (panel::Tab::Queue, icon::QUEUE, "Queue"),
        (panel::Tab::Lyrics, icon::MIC, "Lyrics"),
    ]
    .into_iter()
    .enumerate()
    {
        let width = 36.0 * (1.0 - collapse);
        if width < 0.5 {
            continue;
        }
        // spadają od lewej do prawej: tekst, kolejka, urządzenia
        let drop = ph((2 - i) as f32 * 0.09, 0.28);
        let (slot, _) = r.allocate_exact_size(egui::vec2(width, 36.0), Sense::hover());
        let on = g.panel == Some(tab) || (tab == panel::Tab::Devices && g.is_local() && g.now.device.is_some());
        if drop == 0.0 {
            let at = egui::Rect::from_min_size(egui::pos2(slot.right() - 36.0, slot.top()), egui::vec2(36.0, 36.0));
            let mut c = r.new_child(egui::UiBuilder::new().id_salt(("bar-panel", i)).max_rect(at));
            if widgets::icon_button(&mut c, &p, glyph, 20.0, on, g.t(tip)).clicked() {
                g.toggle_panel(tab);
            }
        } else {
            let center = egui::pos2(slot.right() - 18.0, slot.center().y + 22.0 * drop);
            let color = if on { p.accent } else { p.muted }.gamma_multiply(1.0 - drop);
            super::theme::paint_rotated(r.painter(), center, 20.0, glyph, color, 0.5 * drop);
        }
    }    if g.now.playing || g.now.loading {
        ui.ctx().request_repaint_after(Duration::from_millis(250));
    }
}

/// `.now`: okładka 64 px (rogi 9), tytuł i wykonawcy, serce.
fn now_playing(g: &mut Gui, ui: &mut egui::Ui, area: Rect) {
    let p = g.p;
    let Some(item) = g.now.item.clone() else {
        let galley = widgets::elided(ui, g.t("Nothing playing"), FontId::proportional(14.0), p.muted, area.width());
        ui.painter().galley(egui::pos2(area.left(), area.center().y - galley.size().y / 2.0), galley, p.muted);
        return;
    };
    let url = data::cover(&item, 64);
    let art = Rect::from_min_size(egui::pos2(area.left(), area.center().y - 32.0), egui::vec2(64.0, 64.0));
    let cover = ui.interact(art, ui.scope_id().with("np-cover"), Sense::click());
    widgets::paint_art(ui, &p, &mut g.images, url.as_deref(), art, 9.0, false, icon::MUSIC);
    widgets::hand(&cover);
    if cover.clicked()
        && let Some(id) = item["album"]["id"].as_str()
    {
        g.go(super::Page::Album(id.to_string()));
    }
    let uri = data::uri(&item).to_string();
    let liked = g.likes.get(&uri).copied();
    let text_left = art.right() + 14.0;
    let text_right = area.right() - if liked.is_some() { 42.0 } else { 0.0 };
    let width = (text_right - text_left).max(40.0);
    let name = widgets::elided(ui, data::name(&item), FontId::new(15.0, super::theme::medium()), p.text, width);
    let name_w = name.size().x;
    let name_pos = egui::pos2(text_left, area.center().y - 10.5 - name.size().y / 2.0);
    widgets::glow_text(ui.painter(), name_pos, &name, p.text);
    ui.painter().galley(name_pos, name, p.text);
    let artists: Vec<(String, String)> = item["artists"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| (data::name(a).to_string(), data::id(a).to_string()))
        .collect();
    let names: Vec<String> = if artists.is_empty() { vec![data::artists(&item)] } else { artists.iter().map(|a| a.0.clone()).collect() };
    let id = ui.scope_id().with("np-artists");
    if let Some(i) = widgets::link_row(ui, id, &names, FontId::proportional(13.0), p.muted, p.text, egui::pos2(text_left, area.center().y + 11.0), width)
        && let Some((_, aid)) = artists.get(i)
        && !aid.is_empty()
    {
        g.go(super::Page::Artist(aid.clone()));
    }
    if let Some(on) = liked {
        // serce stoi tuż za dłuższą z dwóch linii tekstu
        let joined = ui.painter().layout_no_wrap(names.join(", "), FontId::proportional(13.0), p.muted);
        let used = name_w.max(joined.size().x).min(width);
        let rect = Rect::from_min_size(egui::pos2((text_left + used + 10.0).min(area.right() - 32.0), area.center().y - 16.0), egui::vec2(32.0, 32.0));
        let r = ui.interact(rect, ui.scope_id().with("np-like"), Sense::click());
        widgets::paint_rm(ui, &p, rect, &r, if on { icon::HEART_FILL } else { icon::HEART }, on);
        let tip = g.t("Like").to_string();
        if r.on_hover_text(tip).clicked() {
            g.toggle_like(&uri);
        }
    }
}
/// `.controls`: rząd przycisków (odstęp 14, odtwarzanie 44 px) i pod nim pasek postępu.
fn controls(g: &mut Gui, ui: &mut egui::Ui, area: Rect) {
    let p = g.p;
    let total = 4.0 * 36.0 + 44.0 + 4.0 * 14.0;
    let top = area.center().y - (44.0 + 8.0 + 16.0) / 2.0;
    let row = Rect::from_min_size(egui::pos2(area.center().x - total / 2.0, top), egui::vec2(total, 44.0));
    let mut ui_row = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(egui::Layout::left_to_right(egui::Align::Center)));
    ui_row.spacing_mut().item_spacing.x = 14.0;
    let ui = &mut ui_row;
    if widgets::icon_button(ui, &p, icon::SHUFFLE, 20.0, g.now.shuffle, g.t("Shuffle")).clicked() {
        g.toggle_shuffle();
    }
    if widgets::icon_button(ui, &p, icon::PREV, 20.0, false, g.t("Previous")).clicked() {
        g.skip(false);
    }
    let busy = g.now.loading;
    let response = widgets::play_button_busy(ui, &p, g.now.playing || busy, busy, 44.0, g.t("Play / pause"));
    if response.clicked() {
        g.toggle();
    }
    if widgets::icon_button(ui, &p, icon::NEXT, 20.0, false, g.t("Next")).clicked() {
        g.skip(true);
    }
    let repeat = g.now.repeat.clone();
    let glyph = if repeat == "track" { icon::REPEAT_ONE } else { icon::REPEAT };
    if widgets::icon_button(ui, &p, glyph, 20.0, repeat != "off", g.t("Repeat")).clicked() {
        g.cycle_repeat();
    }
    // `.seek`: czasy po 40 px, odstęp 10, pasek między nimi
    let length = g.now.item.as_ref().map_or(0, data::duration);
    let position = g.now.position();
    let seek = Rect::from_min_size(egui::pos2(area.left(), top + 52.0), egui::vec2(area.width(), 16.0));
    let drag_id = egui::Id::unique("seek-drag");
    let dragging: Option<f32> = ui.ctx().data(|d| d.get_temp(drag_id));
    let shown = dragging.map_or(position, |f| (f * length as f32) as u64);
    let label = |ui: &egui::Ui, at: egui::Pos2, text: String| {
        ui.painter().text(at, Align2::CENTER_CENTER, text, FontId::proportional(12.0), p.muted);
    };
    label(ui, egui::pos2(seek.left() + 20.0, seek.center().y), data::time(shown));
    label(ui, egui::pos2(seek.right() - 20.0, seek.center().y), data::time(length));
    let bar_rect = Rect::from_min_max(egui::pos2(seek.left() + 50.0, seek.top()), egui::pos2(seek.right() - 50.0, seek.bottom()));
    let mut bar_ui = ui.new_child(egui::UiBuilder::new().max_rect(bar_rect));
    let fraction = if length > 0 { shown as f32 / length as f32 } else { 0.0 };
    let (value, released) = widgets::wave_bar(&mut bar_ui, &p, fraction, bar_rect.width(), g.now.playing);
    if let Some(v) = value {
        ui.ctx().data_mut(|d| d.insert_temp(drag_id, v));
    }
    if released {
        if let Some(v) = value.or(dragging) {
            g.seek((v * length as f32) as u64);
        }
        ui.ctx().data_mut(|d| d.remove::<f32>(drag_id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now_at_end(repeat: &str) -> Now {
        let mut now = Now { uri: Some("spotify:track:a".into()), playing: true, repeat: repeat.into(), ..Now::default() };
        now.item = Some(json!({ "duration_ms": 202_000 }));
        now.set_position(200_000);
        now.seek_guard = Some((200_000, Instant::now()));
        now
    }

    #[test]
    fn next_song_starts_at_zero_after_seeking_near_the_end() {
        let mut now = now_at_end("off");
        now.new_track("spotify:track:b");
        now.set_position(0);
        assert!(now.position() < 5_000, "{}", now.position());
    }

    #[test]
    fn repeated_song_starts_at_zero_after_seeking_near_the_end() {
        let mut now = now_at_end("track");
        now.set_position(0);
        assert!(now.position() < 5_000, "{}", now.position());
    }

    #[test]
    fn stale_position_after_seeking_is_still_ignored() {
        let mut now = now_at_end("off");
        now.new_track("spotify:track:a");
        now.set_position(10_000);
        assert!(now.position() >= 200_000);
    }

    #[test]
    fn shuffle_can_start_with_any_song() {
        let songs: Vec<String> = (0..50).map(|i| i.to_string()).collect();
        let firsts: std::collections::HashSet<String> = (0..40).map(|_| queue_from(songs.clone(), None, true)[0].clone()).collect();
        assert!(firsts.len() > 1);
        let picked = queue_from(songs.clone(), Some("30"), true);
        assert_eq!((picked[0].as_str(), picked.len()), ("30", 50));
        assert_eq!(queue_from(songs, Some("48"), false), vec!["48".to_string(), "49".to_string()]);
    }
}