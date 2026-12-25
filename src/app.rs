//! Backend: polecenia wywoływane z interfejsu. Interfejs wywołuje `run` w tle (tokio)
//! i dostaje odpowiedź w kształcie Web API, niezależnie od tego, skąd pochodzą dane.

use crate::auth::{self, Auth, PLAYER, PLAYER_CLIENT_ID, WEB};
use crate::bus::{Bus, Event};
use crate::config::{Config, Preset, data_dir, valid_client_id};
use crate::stats::{Meter, Source};
use crate::{api, eq, output, player, session_reads, soloist, startup, storage, update};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct App {
    config: Mutex<Config>,
    http: reqwest::Client,
    web: Auth,
    player_auth: Auth,
    player: tokio::sync::Mutex<PlayerSlot>,
    pub bus: Bus,
    eq: Arc<eq::Shared>,
    /// Numer ostatniej zmiany ustawień czekającej na zapis (zob. `save_soon`).
    unsaved: AtomicU64,
    /// Numer ostatniej zmiany głośności: do Spotify Connect wysyłamy dopiero po chwili spokoju.
    volume_mark: AtomicU64,
    soloist: tokio::sync::Mutex<Option<soloist::Engine>>,
    /// Stan Soloista dla ustawień: etap i ostatni błąd.
    soloist_note: Mutex<(String, String)>,
    /// Identyfikator Soloista w Spotify Connect.
    soloist_id: Mutex<Option<String>>,
    /// Liczy czas słuchania do strony statystyk.
    meter: Arc<Meter>,
}

#[derive(Default)]
struct PlayerSlot {
    running: Option<player::Running>,
    /// Zmienia się przy każdym starcie i zatrzymaniu.
    generation: u64,
}

fn text(args: &Value, key: &str) -> String {
    args[key].as_str().unwrap_or_default().to_string()
}

fn gain(value: &Value) -> f32 {
    (value.as_f64().unwrap_or(0.0) as f32).clamp(-eq::RANGE, eq::RANGE)
}

fn bands(value: &Value) -> Vec<f32> {
    (0..10).map(|i| gain(&value[i])).collect()
}

fn presets(value: &Value) -> Vec<Preset> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .take(5)
        .map(|p| Preset {
            name: text(p, "name").chars().take(30).collect(),
            preamp: gain(&p["preamp"]),
            bands: bands(&p["bands"]),
        })
        .filter(|p| !p.name.is_empty())
        .collect()
}

/// Lista adresów `spotify:` z biblioteki, ograniczona, żeby plik ustawień nie puchł.
fn uri_list(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|u| u.starts_with("spotify:") && u.len() <= 200)
        .take(3000)
        .map(str::to_string)
        .collect()
}

/// Stronę 100 utworów playlisty dzieli na dwa zapytania po 50.
fn halves(path: &str) -> Option<(String, String)> {
    if !path.starts_with("/playlists/") {
        return None;
    }
    let (head, offset) = path.split_once("limit=100&offset=")?;
    let offset: usize = offset.parse().ok()?;
    Some((format!("{head}limit=50&offset={offset}"), format!("{head}limit=50&offset={}", offset + 50)))
}

impl App {
    pub fn new(bus: Bus) -> Result<Self, String> {
        let config = Config::load();
        let equalizer = Arc::new(eq::Shared::default());
        equalizer.set(config.equalizer());
        Ok(Self {
            eq: equalizer,
            config: Mutex::new(config),
            http: reqwest::Client::builder()
                .user_agent(concat!("Tunely/", env!("CARGO_PKG_VERSION")))
                .timeout(Duration::from_secs(20))
                .build()
                .map_err(|e| e.to_string())?,
            web: Auth::new(&WEB),
            player_auth: Auth::new(&PLAYER),
            player: Default::default(),
            bus,
            unsaved: AtomicU64::new(0),
            volume_mark: AtomicU64::new(0),
            soloist: Default::default(),
            soloist_note: Mutex::new(("off".into(), String::new())),
            soloist_id: Default::default(),
            meter: Meter::start(data_dir().join("stats.json")),
        })
    }

    pub fn config(&self) -> Config {
        self.config.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    fn update_config(&self, change: impl FnOnce(&mut Config)) -> Result<(), String> {
        let mut config = self.config.lock().unwrap_or_else(|e| e.into_inner());
        change(&mut config);
        self.unsaved.store(0, Ordering::SeqCst);
        config.save()
    }

    /// Zmiana zapisywana na dysk dopiero po chwili spokoju. Suwak głośności zmienia się
    /// kilkadziesiąt razy na sekundę; wcześniej każda zmiana zapisywała cały plik.
    fn save_soon(self: &Arc<Self>, change: impl FnOnce(&mut Config)) {
        change(&mut self.config.lock().unwrap_or_else(|e| e.into_inner()));
        let mark = self.unsaved.fetch_add(1, Ordering::SeqCst) + 1;
        let app = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(800)).await;
            if app.unsaved.load(Ordering::SeqCst) == mark {
                app.flush();
            }
        });
    }

    /// Korektor w trakcie przesuwania suwaka: od razu słychać, zapis przychodzi po puszczeniu.
    pub fn preview_eq(&self, settings: eq::Settings) {
        self.eq.set(settings);
    }

    /// Zapisuje odłożone zmiany (wywoływane też przy zamykaniu).
    pub fn flush(&self) {
        self.meter.flush();
        if self.unsaved.swap(0, Ordering::SeqCst) != 0 {
            let _ = self.config().save();
        }
    }

    pub fn logged_in(&self) -> bool {
        !self.config().client_id.is_empty() && self.web.has_login()
    }

    pub fn player_set_up(&self) -> bool {
        self.player_auth.has_login()
    }

    pub async fn player_running(&self) -> bool {
        self.player.lock().await.running.is_some()
    }

    pub async fn run(self: Arc<Self>, cmd: &str, args: Value) -> Result<Value, String> {
        let client_id = self.config().client_id;
        match cmd {
            "login" => {
                let id = text(&args, "clientId").trim().to_string();
                if !valid_client_id(&id) {
                    return Err("Client ID has 32 characters (digits and letters a-f).".into());
                }
                if id != client_id {
                    // token należy do poprzedniej aplikacji
                    self.web.logout().await;
                    self.update_config(|c| c.client_id = id.clone())?;
                }
                self.web.login(&self.http, &id).await?;
                Ok(Value::Null)
            }
            "cancelLogin" => {
                auth::cancel_login();
                Ok(Value::Null)
            }
            "logout" => {
                auth::cancel_login();
                self.stop_soloist().await;
                self.stop_player().await;
                self.web.logout().await;
                self.player_auth.logout().await;
                Ok(Value::Null)
            }
            "api" => {
                let (method, path) = (text(&args, "method"), text(&args, "path"));
                let body = args.get("body").filter(|b| !b.is_null());
                // Katalog (biblioteka, playlisty, albumy, wykonawcy) czytamy przez sesję odtwarzacza,
                // bez limitów Web API. Web API zostaje dla reszty: wyszukiwania, zapisów, urządzeń.
                if method == "GET"
                    && let Some(reply) = self.session_read(&path).await
                {
                    match reply {
                        Ok(value) => return Ok(value),
                        Err(e) if e.starts_with("404") || e.starts_with("403") => return Err(e),
                        Err(e) => log::warn!("session read failed, asking the Web API instead: {e}"),
                    }
                }
                if method == "GET"
                    && let Some((first, second)) = halves(&path)
                {
                    let mut page = api::call(&self.http, &self.web, &client_id, "GET", &first, None).await?;
                    if page["next"].is_string() {
                        let more = api::call(&self.http, &self.web, &client_id, "GET", &second, None).await?;
                        if let (Some(all), Some(items)) = (page["items"].as_array_mut(), more["items"].as_array()) {
                            all.extend(items.iter().cloned());
                        }
                        page["next"] = more["next"].clone();
                    }
                    return Ok(page);
                }
                api::call(&self.http, &self.web, &client_id, &method, &path, body).await
            }
            "tracks" => {
                let uris: Vec<String> = args["uris"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .take(100)
                    .map(str::to_string)
                    .collect();
                if let Some(session) = self.session_now().await
                    && let Ok(found) = session_reads::tracks(&session, &uris).await
                {
                    return Ok(found);
                }
                let ids: Vec<&str> = uris
                    .iter()
                    .filter_map(|u| u.strip_prefix("spotify:track:"))
                    .take(50)
                    .collect();
                if ids.is_empty() {
                    return Ok(json!({ "tracks": [] }));
                }
                let path = format!("/tracks?ids={}", ids.join(","));
                api::call(&self.http, &self.web, &client_id, "GET", &path, None).await
            }
            "lyrics" => {
                // najpierw teksty Spotify (dokładniej zsynchronizowane), potem otwarta baza LRCLIB
                if let Some(session) = self.session_now().await
                    && let Some(found) = session_reads::lyrics(&session, &text(&args, "uri")).await
                    && found["synced"] == true
                {
                    return Ok(found);
                }
                // tekst bez synchronizacji nie jest pokazywany, więc szukamy zsynchronizowanego w LRCLIB
                api::lyrics(
                    &self.http,
                    &text(&args, "artist"),
                    &text(&args, "title"),
                    &text(&args, "album"),
                    args["duration"].as_u64().unwrap_or(0),
                )
                .await
            }
            // słuchacze i liczby odtworzeń: osobno, żeby strona wykonawcy na nie nie czekała
            "artistStats" => {
                let id = text(&args, "id");
                Ok(match self.session().await {
                    Some(session) => session_reads::artist_stats(&session, &self.http, &id).await.unwrap_or(Value::Null),
                    None => Value::Null,
                })
            }
            "playerSetup" => {
                self.player_auth.login(&self.http, PLAYER_CLIENT_ID).await?;
                self.clone().start_player().await?;
                Ok(json!(self.config().device_id))
            }
            "playerStart" => {
                self.clone().start_player().await?;
                Ok(json!(self.config().device_id))
            }
            "cacheGet" => storage::cache_get(&text(&args, "key")),
            "cachePut" => {
                storage::cache_put(&text(&args, "key"), &args["data"])?;
                Ok(Value::Null)
            }
            "volume" => {
                let percent = args.as_u64().unwrap_or(70).min(100) as u8;
                if self.config().soloist() {
                    if let Ok(slot) = self.soloist.try_lock()
                        && let Some(engine) = slot.as_ref()
                    {
                        let _ = engine.send(soloist::commands(&json!({ "action": "volume", "percent": percent }))?);
                    }
                    self.save_soon(|c| c.volume = percent);
                    return Ok(Value::Null);
                }
                // w trakcie łączenia odtwarzacz i tak dostanie głośność z ustawień
                if let Ok(slot) = self.player.try_lock()
                    && let Some(running) = &slot.running
                {
                    running.set_volume(percent);
                }
                self.save_soon(|c| c.volume = percent);
                // suwak zmienia się dziesiątki razy na sekundę; Spotify odpowiadało na to błędem 429
                let mark = self.volume_mark.fetch_add(1, Ordering::SeqCst) + 1;
                let app = self.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(600)).await;
                    if app.volume_mark.load(Ordering::SeqCst) == mark
                        && let Some(running) = &app.player.lock().await.running
                    {
                        running.publish_volume(percent);
                    }
                });
                Ok(Value::Null)
            }
            "local" if self.config().soloist() => self.soloist_command(&client_id, &args).await,
            "engine" => {
                let on = args == "soloist";
                self.update_config(|c| c.engine = if on { "soloist" } else { "builtin" }.into())?;
                if on {
                    // dwa silniki nie mogą grać naraz
                    if let Some(running) = &self.player.lock().await.running {
                        let _ = running.command(&json!({ "action": "pause" }));
                    }
                    if soloist::installed() && self.config().soloist_key {
                        self.start_soloist().await?;
                    }
                } else {
                    self.stop_soloist().await;
                }
                Ok(Value::Null)
            }
            "soloistStatus" => Ok(self.soloist_status()),
            "soloistStart" => {
                self.stop_soloist().await;
                self.start_soloist().await.map(|()| Value::Null)
            }
            "soloistDownload" => {
                self.stop_soloist().await;
                self.note_soloist("downloading 0", "");
                let result = soloist::download(&self.http, |percent| self.note_soloist(&format!("downloading {percent}"), "")).await;
                self.note_soloist("off", result.as_ref().err().map_or("", String::as_str));
                result?;
                if self.config().soloist() && self.config().soloist_key {
                    self.start_soloist().await?;
                }
                Ok(Value::Null)
            }
            "soloistKey" => {
                let key = args.as_str().unwrap_or_default().trim().to_string();
                if !soloist::valid_key(&key) {
                    return Err("Paste the key exactly as Spotify shows it.".into());
                }
                if !soloist::installed() {
                    return Err("Download Soloist first.".into());
                }
                self.stop_soloist().await;
                tokio::task::spawn_blocking(move || soloist::save_key(&key)).await.map_err(|e| e.to_string())??;
                self.update_config(|c| c.soloist_key = true)?;
                self.start_soloist().await.map(|()| Value::Null)
            }
            "local" => {
                let mut slot = self.player.lock().await;
                match &slot.running {
                    Some(running) if running.alive() => running.command(&args).map(|()| Value::Null),
                    Some(_) => {
                        // zawieszony odtwarzacz zamykamy; interfejs uruchomi go od nowa
                        slot.generation += 1;
                        slot.running = None;
                        self.meter.stop(Source::Builtin);
                        self.bus.send(Event::PlayerStopped);
                        Err("The player is restarting".into())
                    }
                    None => Err("The player is not running".into()),
                }
            }
            "lastGet" => Ok(storage::last_get()),
            "lastSave" => {
                storage::last_set(&args)?;
                Ok(Value::Null)
            }
            "outputs" => {
                let (devices, default) = output::outputs();
                Ok(json!({ "devices": devices, "default": default }))
            }
            "diagnostics" => {
                let config = self.config();
                let (account, alive) = match self.player.lock().await.running.as_ref() {
                    Some(r) => (r.account(), r.alive()),
                    None => ("player not running".into(), false),
                };
                Ok(json!(format!(
                    "Tunely {}\nWindows build: {}\nAccount type: {account}\nPlayer alive: {alive}\nEngine: {}\nBitrate: {}  Normalisation: {}  EQ: {}  Output: {}\nBlocked by rate limit for: {} s\n\nLog:\n{}",
                    env!("CARGO_PKG_VERSION"),
                    std::env::var("OS").unwrap_or_default(),
                    config.engine,
                    config.bitrate,
                    config.normalisation,
                    config.eq_on,
                    if config.output_device.is_empty() { "system default" } else { &config.output_device },
                    storage::blocked_for(),
                    crate::logfile::recent()
                )))
            }
            "updateCheck" => update::check(&self.http).await,
            "updateInstall" => {
                update::install(&self.http, &self.bus).await?;
                self.bus.send(Event::Quit);
                Ok(Value::Null)
            }
            "stats" => serde_json::to_value(self.meter.snapshot()).map_err(|e| e.to_string()),
            "history" => Ok(storage::history()),
            "historyAdd" => {
                storage::history_add(args)?;
                Ok(Value::Null)
            }
            "storage" => Ok(storage::sizes()),
            "clearTracks" => {
                storage::clear_tracks()?;
                Ok(Value::Null)
            }
            "clearHistory" => {
                storage::clear_history()?;
                Ok(Value::Null)
            }
            "clearArt" => {
                storage::clear_art()?;
                Ok(Value::Null)
            }
            "clearAudio" => {
                // pliki są otwarte przez działający odtwarzacz: zatrzymujemy go na czas czyszczenia
                let was_running = self.player_running().await;
                self.stop_player().await;
                let result = storage::clear_audio();
                if was_running {
                    self.clone().start_player().await?;
                }
                result.map(|()| Value::Null)
            }
            "autostartGet" => Ok(json!(startup::get())),
            "autostartSet" => {
                startup::set(args.as_str().unwrap_or("off"))?;
                Ok(json!(startup::get()))
            }
            "save" => {
                let value = &args["value"];
                self.update_config(|c| match text(&args, "key").as_str() {
                    "lang" if value == "en" || value == "pl" => {
                        c.lang = value.as_str().unwrap_or("en").into()
                    }
                    "deviceName" => {
                        let name = value.as_str().unwrap_or_default().trim();
                        let name: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
                        if !name.is_empty() {
                            c.device_name = name;
                        }
                    }
                    "autoplay" => c.autoplay = value.as_bool().unwrap_or(true),
                    "gapless" => c.gapless = value.as_bool().unwrap_or(true),
                    "eqOn" => c.eq_on = value.as_bool().unwrap_or(false),
                    "eqPreamp" => c.eq_preamp = gain(value),
                    "searches" => {
                        c.searches = value
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                            .map(|s| s.chars().take(80).collect())
                            .take(10)
                            .collect()
                    }
                    "eqBands" => c.eq_bands = bands(value),
                    "eqPresets" => c.eq_presets = presets(value),
                    "theme" if value == "light" || value == "dark" => c.theme = value.as_str().unwrap_or("dark").into(),
                    "palette" => c.palette = crate::config::palette_name(value.as_str().unwrap_or("dynamic")).chars().take(20).collect(),
                    "bitrate" => {
                        if let Some(v @ (96 | 160 | 320)) = value.as_u64() {
                            c.bitrate = v as u16;
                        }
                    }
                    "normalisation" => c.normalisation = value.as_bool().unwrap_or(false),
                    "pinned" => c.pinned = uri_list(value),
                    "order" => c.order = uri_list(value),
                    "sort" => {
                        if let Some(v @ ("custom" | "recent" | "name" | "creator")) = value.as_str() {
                            c.sort = v.into();
                        }
                    }
                    "collapsed" => c.collapsed = value.as_bool().unwrap_or(false),
                    "winter" => c.winter = value.as_bool().unwrap_or(false),
                    "outputDevice" => {
                        c.output_device = value.as_str().unwrap_or_default().chars().take(200).collect()
                    }
                    "grain" => c.grain = value.as_f64().unwrap_or(0.1).clamp(0.0, 1.0) as f32,
                    "blur" => c.blur = value.as_f64().unwrap_or(0.25).clamp(0.0, 1.0) as f32,
                    "tray" => c.tray = value.as_bool().unwrap_or(true),
                    "fps" => {
                        if let Some(v @ (30 | 60 | 120)) = value.as_u64() {
                            c.fps = v as u16;
                        }
                    }
                    _ => {}
                })?;
                if text(&args, "key").starts_with("eq") {
                    self.eq.set(self.config().equalizer());
                }
                Ok(Value::Null)
            }
            _ => Err(format!("Unknown command: {cmd}")),
        }
    }

    /// Sesja działającego odtwarzacza, bez czekania.
    async fn session_now(&self) -> Option<librespot_core::Session> {
        self.player.lock().await.running.as_ref().map(|r| r.session())
    }

    /// Sesja działającego odtwarzacza. Tuż po starcie aplikacji chwilę na nią czekamy,
    /// bo odtwarzacz rusza równolegle z pierwszymi odczytami.
    async fn session(&self) -> Option<librespot_core::Session> {
        if !self.player_auth.has_login() {
            return None;
        }
        for i in 0..50 {
            // zajęta blokada oznacza, że odtwarzacz właśnie się łączy
            if let Ok(slot) = self.player.try_lock() {
                if let Some(running) = &slot.running {
                    return Some(running.session());
                }
                // nikt go nie uruchamia: sekunda zapasu na start aplikacji i od razu Web API
                if i >= 5 {
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        None
    }

    /// Zamienia ścieżkę Web API na odczyt przez sesję; `None`, gdy to nie jest odczyt katalogu.
    async fn session_read(&self, path: &str) -> Option<Result<Value, String>> {
        let url = url::Url::parse(&format!("https://x{path}")).ok()?;
        let parts: Vec<&str> = url.path().trim_matches('/').split('/').collect();
        let number = |key: &str, default: usize| {
            url.query_pairs()
                .find(|(k, _)| k == key)
                .and_then(|(_, v)| v.parse::<usize>().ok())
                .unwrap_or(default)
        };
        let (offset, limit) = (number("offset", 0), number("limit", 50).clamp(1, 100));
        let known = matches!(
            parts.as_slice(),
            ["me"] | ["me", "playlists"] | ["playlists", _] | ["playlists", _, "items"] | ["albums", _]
                | ["albums", _, "tracks"] | ["artists", _] | ["artists", _, "top-tracks"] | ["artists", _, "albums"]
        );
        if !known {
            return None;
        }
        let session = self.session().await?;
        Some(match parts.as_slice() {
            ["me"] => session_reads::me(&session).await,
            ["me", "playlists"] => session_reads::library(&session).await,
            ["playlists", id] => session_reads::playlist(&session, id).await,
            ["playlists", id, "items"] => session_reads::playlist_items(&session, id, offset, limit).await,
            ["albums", id] => session_reads::album(&session, id).await,
            ["albums", id, "tracks"] => session_reads::album_tracks(&session, id, offset, limit).await,
            ["artists", id] => session_reads::artist(&session, id).await,
            ["artists", id, "top-tracks"] => session_reads::artist_top_tracks(&session, id).await,            ["artists", id, "albums"] => session_reads::artist_albums(&session, id, offset, limit.min(50)).await,
            _ => return None,
        })
    }

    fn soloist_status(&self) -> Value {
        let (state, error) = self.soloist_note.lock().unwrap_or_else(|e| e.into_inner()).clone();
        json!({ "installed": soloist::installed(), "key": self.config().soloist_key, "state": state, "error": error })
    }

    fn note_soloist(&self, state: &str, error: &str) {
        *self.soloist_note.lock().unwrap_or_else(|e| e.into_inner()) = (state.into(), error.into());
        self.bus.send(Event::Soloist(self.soloist_status()));
    }

    async fn stop_soloist(&self) {
        if let Some(engine) = self.soloist.lock().await.take() {
            engine.stop().await;
        }
        self.meter.stop(Source::Soloist);
        self.note_soloist("off", "");
    }

    /// Uruchamia Soloista, jeśli nie działa albo zmieniły się jego ustawienia.
    async fn start_soloist(self: &Arc<Self>) -> Result<(), String> {
        let mut slot = self.soloist.lock().await;
        let config = self.config();
        if !config.soloist() {
            return Ok(());
        }
        let launch = (config.device_name.clone(), config.normalisation);
        if slot.as_ref().is_some_and(|e| e.alive() && e.launch == launch) {
            return Ok(());
        }
        if !soloist::installed() {
            return Err("Download Soloist first.".into());
        }
        if !config.soloist_key {
            return Err("Add your Soloist key in Settings first.".into());
        }
        if let Some(old) = slot.take() {
            old.stop().await;
        }
        self.note_soloist("starting", "");
        let me = Arc::downgrade(self);
        let note = move |note: soloist::Note| {
            let Some(app) = me.upgrade() else { return };
            match note {
                soloist::Note::Player(state) => {
                    app.meter.event(Source::Soloist, state["state"].as_str().unwrap_or_default(), state["uri"].as_str().unwrap_or_default());
                    app.bus.send(Event::Player(state));
                }
                soloist::Note::LoggedIn(on) => app.note_soloist(if on { "ready" } else { "pair" }, ""),
                soloist::Note::Error(e) => {
                    log::warn!("{e}");
                    let state = app.soloist_note.lock().unwrap_or_else(|e| e.into_inner()).0.clone();
                    app.note_soloist(&state, &e);
                }
                soloist::Note::Ended(e) => {
                    log::warn!("{e}");
                    app.meter.stop(Source::Soloist);
                    app.note_soloist("off", &e);
                }
            }
        };
        match soloist::start(launch.0, launch.1, config.volume, note).await {
            Ok(engine) => {
                *slot = Some(engine);
                Ok(())
            }
            Err(e) => {
                self.note_soloist("off", &e);
                Err(e)
            }
        }
    }

    async fn soloist_command(self: &Arc<Self>, client_id: &str, args: &Value) -> Result<Value, String> {
        if args["action"] != "load" {
            let slot = self.soloist.lock().await;
            let engine = slot.as_ref().filter(|e| e.alive()).ok_or("Soloist is not running.")?;
            return engine.send(soloist::commands(args)?).map(|()| Value::Null);
        }
        let body = soloist::load_body(args)?;
        self.start_soloist().await?;
        // tuż po starcie program jeszcze się loguje, a potem pojawia się wśród urządzeń
        for i in 0.. {
            if self.soloist.lock().await.as_ref().is_some_and(soloist::Engine::logged_in) {
                break;
            }
            if i >= 15 {
                return Err("Soloist is not paired yet. Finish the setup in Settings.".into());
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        let id = self.soloist_device(client_id).await?;
        let path = format!("/me/player/play?device_id={id}");
        let play = async |body: Value| api::call(&self.http, &self.web, client_id, "PUT", &path, Some(&body)).await;
        match (play(body).await, args["track"].as_str()) {
            // lista nie dała się wczytać: gramy sam utwór
            (Err(e), Some(track)) if !e.starts_with("429") => play(json!({ "uris": [track], "position_ms": args["position"].as_u64().unwrap_or(0) })).await,
            (result, _) => result,
        }
    }

    async fn soloist_device(&self, client_id: &str) -> Result<String, String> {
        for _ in 0..15 {
            if let Some(id) = self.soloist_id.lock().unwrap_or_else(|e| e.into_inner()).clone() {
                return Ok(id);
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        let name = soloist::device_name(&self.config().device_name);
        let found = api::call(&self.http, &self.web, client_id, "GET", "/me/player/devices", None).await?;
        found["devices"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|d| d["name"] == name.as_str())
            .and_then(|d| d["id"].as_str().map(str::to_string))
            .ok_or_else(|| "Spotify does not see Soloist yet. Try again in a moment.".into())
    }

    pub async fn stop_player(&self) {
        let mut slot = self.player.lock().await;
        slot.generation += 1;
        if let Some(running) = slot.running.take() {
            running.stop().await;
        }
        self.meter.stop(Source::Builtin);
    }

    async fn start_player(self: Arc<Self>) -> Result<(), String> {
        let mut slot = self.player.lock().await;
        slot.generation += 1;
        let generation = slot.generation;
        // stary odtwarzacz musi zdążyć się wyrejestrować, inaczej Spotify gubi urządzenie
        if let Some(running) = slot.running.take() {
            running.stop().await;
        }
        self.meter.stop(Source::Builtin);
        let token = self.player_auth.token(&self.http, PLAYER_CLIENT_ID).await?;
        let bus = self.bus.clone();
        let meter = self.meter.clone();
        let on_event = move |state: Value| {
            meter.event(Source::Builtin, state["state"].as_str().unwrap_or_default(), state["uri"].as_str().unwrap_or_default());
            bus.send(Event::Player(state));
        };
        let bus = self.bus.clone();
        let config = self.config();
        let me = Arc::downgrade(&self);
        let on_connect = move |state: Value| {
            let Some(app) = me.upgrade() else { return };
            let config = app.config();
            if !config.soloist() {
                bus.send(Event::Connect(state));
                return;
            }
            let (state, id) = soloist::adapt(state, &soloist::device_name(&config.device_name), &config.device_id);
            *app.soloist_id.lock().unwrap_or_else(|e| e.into_inner()) = id;
            bus.send(Event::Connect(state));
        };
        if config.soloist() && config.soloist_key && soloist::installed() {
            // osobno: gdyby Soloist nie ruszył, biblioteka i tak ma działać (błąd pokażą ustawienia)
            let app = self.clone();
            tokio::spawn(async move {
                let _ = app.start_soloist().await;
            });
        }
        let (running, task) = tokio::time::timeout(
            Duration::from_secs(30),
            player::start(&config, token, self.eq.clone(), on_event, on_connect),
        )
        .await
        .map_err(|_| "The player did not respond within 30 s.".to_string())??;
        let (running, done) = running;
        slot.running = Some(running);

        let app = self.clone();
        tokio::spawn(async move {
            task.await;
            let _ = done.send(());
            let mut slot = app.player.lock().await;
            // zakończenie bez naszego udziału oznacza zerwane połączenie
            if slot.generation == generation {
                slot.running = None;
                app.meter.stop(Source::Builtin);
                app.bus.send(Event::PlayerStopped);
            }
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::halves;

    #[test]
    fn big_playlist_page_is_split_for_the_web_api() {
        let (a, b) = halves("/playlists/x/items?additional_types=track&limit=100&offset=200").unwrap();
        assert!(a.ends_with("limit=50&offset=200"));
        assert!(b.ends_with("limit=50&offset=250"));
        assert!(halves("/me/tracks?limit=50&offset=0").is_none());
    }
}