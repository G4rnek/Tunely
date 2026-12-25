//! Interfejs w egui (bez przeglądarki), jak w Spotifast.
//!
//! Zasada: wątek okna nigdy nie czeka. Wszystko, co trwa (sieć, dysk, odtwarzacz), dzieje się
//! w tokio, a wynik wraca jako domknięcie `FnOnce(&mut Gui)` wykonywane na początku klatki.

mod data;
mod devtest;
mod full;
mod i18n;
mod images;
mod library;
mod pages;
mod panel;
mod playback;
mod reveal;
mod settings;
mod setup;
mod snow;
mod statistics;
pub mod theme;
mod widgets;

use crate::app::App;
use crate::bus::Event;
use crate::config::Config;
use crate::media::{Media, NowPlaying};
use eframe::egui::{self, Align2, CornerRadius, RichText};
use i18n::Lang;
use images::Images;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use theme::{Palette, icon};

pub use library::Library;
pub use pages::{Page, View};
pub use playback::Now;

/// Wysokość paska nad ramką z treścią.
const TOPBAR: f32 = 60.0;

/// Zmiana stanu wykonywana na wątku okna.
pub type Apply = Box<dyn FnOnce(&mut Gui) + Send>;

/// Nadajnik zmian dla kodu działającego w tle.
#[derive(Clone)]
pub struct Sink {
    tx: Sender<Apply>,
    ctx: egui::Context,
}

impl Sink {
    pub fn apply(&self, f: impl FnOnce(&mut Gui) + Send + 'static) {
        let _ = self.tx.send(Box::new(f));
        self.ctx.request_repaint();
    }
}

pub struct Toast {
    text: String,
    error: bool,
    at: Instant,
}

pub enum Screen {
    /// Pierwsze sprawdzenie logowania.
    Boot,
    Setup(setup::Setup),
    Main,
}

pub enum Dialog {
    NewPlaylist(String),
    EditPlaylist { id: String, name: String },
    DeletePlaylist { id: String, uri: String, name: String },
    SignOut,
}

#[derive(Default)]
pub struct Update {
    pub latest: Option<String>,
    pub newer: bool,
    pub progress: Option<u64>,
    pub installing: bool,
    pub checked: Option<Instant>,
}

#[derive(Clone)]
pub struct Lyrics {
    pub synced: bool,
    pub lines: Vec<(u64, String)>,
    pub source: String,
    pub instrumental: bool,
}

pub enum LyricsState {
    Loading,
    Ready(Option<Lyrics>),
}

/// Dane strony startowej, wspólne ze stroną wyszukiwania (propozycje), ważne przez minutę.
#[derive(Default, Clone)]
pub struct Home {
    pub recent: Vec<Value>,
    pub recent_tracks: Vec<Value>,
    pub top_tracks: Vec<Value>,
    pub top_artists: Vec<Value>,
    pub history: Vec<Value>,
    pub loaded: Option<Instant>,
    pub loading: bool,
}

pub struct Gui {
    pub app: Arc<App>,
    pub rt: tokio::runtime::Handle,
    pub ctx: egui::Context,
    events: Receiver<Event>,
    tx: Sender<Apply>,
    rx: Receiver<Apply>,

    pub lang: Lang,
    pub p: Palette,
    pub config: Config,
    pub images: Images,
    media: Option<Media>,
    media_shown: Option<(String, bool, u64)>,
    pub toasts: Vec<Toast>,
    pub dialog: Option<Dialog>,
    pub update: Update,

    pub screen: Screen,
    pub me: Option<Value>,
    pub page: Page,
    past: Vec<Page>,
    future: Vec<Page>,
    /// Zmienia się przy każdym przejściu; spóźnione wyniki starej strony są pomijane.
    pub nav: u64,
    pub view: View,
    pub scroll_to_top: bool,
    /// Przewinięcie strony (pasek górny nabiera tła przez pierwsze 120 px) i kolor okładki strony.
    pub page_scroll: f32,
    pub page_cover: Option<egui::Color32>,
    window_title: String,
    pub search: String,
    /// Fraza sprzed wyjścia z wyszukiwarki: "wstecz" i "dalej" przywracają ją.
    left_query: String,
    pub lib: Library,
    pub home: Home,

    pub now: Now,
    pub player_running: bool,
    pub player_set_up: bool,
    pub starting_player: bool,
    /// Ostatnia zakładka prawego panelu: potrzebna, żeby panel mógł się płynnie zamknąć.
    pub panel_last: Option<panel::Tab>,
    /// Widok pełnoekranowy działa w oknie; prawdziwy pełny ekran systemu włącza się osobno.
    pub os_full: bool,
    /// Komunikat po udanym (ponownym) uruchomieniu odtwarzacza.
    pub ready_toast: Option<&'static str>,
    /// Stan Soloista (drugi silnik), zob. `Event::Soloist`.
    pub soloist: Value,
    pub panel: Option<panel::Tab>,
    pub panel_data: panel::PanelData,
    pub full: bool,
    pub full_epoch: u64,
    reveal: reveal::Reveal,
    snow: snow::Snow,
    /// Początek animacji wyjścia z pełnego ekranu i wejścia z powrotem do głównego widoku.
    pub full_leaving: Option<f64>,
    pub main_in: Option<f64>,

    pub likes: HashMap<String, bool>,
    likes_pending: HashSet<String>,
    /// Utwory czekające na wspólne zapytanie o polubienie i najwcześniejszy czas jego wysłania.
    likes_queue: Vec<String>,
    likes_next: Instant,
    pub meta: HashMap<String, Value>,
    meta_pending: HashSet<String>,
    pub lyrics: HashMap<String, LyricsState>,
    /// Nagłówki obiektów już pobranych: strona pokazuje się bez czekania na sieć.
    pub known: HashMap<String, Value>,
    /// Listy utworów w pamięci: klucz → (wersja, wiersze).
    pub memory: HashMap<String, (String, Arc<Vec<Value>>)>,
    last_poll: Instant,
    last_theme: Option<Palette>,
    /// Płynna zmiana kolorów (motyw, okładka): paleta wyjściowa, docelowa i czas startu.
    pal_anim: Option<(Palette, Palette, f64)>,
    test: devtest::Test,
    /// Właśnie się zalogowano na ekranie startowym.
    after_login: bool,
    /// „Zakończ” (menu, ikona, aktualizacja): wtedy zamknięcie nie chowa do zasobnika.
    quitting: bool,
}

impl Gui {
    pub fn new(cc: &eframe::CreationContext<'_>, app: Arc<App>, events: Receiver<Event>, rt: tokio::runtime::Handle) -> Self {
        let ctx = cc.egui_ctx.clone();
        theme::fonts(&ctx);
        theme::style(&ctx);
        let config = app.config();
        let dark = true;
        let p = if dark { Palette::DARK } else { Palette::LIGHT };
        theme::apply(&ctx, &p);
        let (tx, rx) = channel();
        let media = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            match cc.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(h)) => {
                    theme::backdrop(h.hwnd.get() as *mut std::ffi::c_void);
                    crate::handcursor::install(h.hwnd.get() as *mut std::ffi::c_void);
                    crate::instance::mark_window(h.hwnd.get() as *mut std::ffi::c_void);
                    crate::thumbbar::install(h.hwnd.get() as *mut std::ffi::c_void, app.bus.clone());
                    crate::tray::install(h.hwnd.get() as *mut std::ffi::c_void, app.bus.clone());
                    crate::tray::set_enabled(config.tray);
                    Media::new(h.hwnd.get() as *mut std::ffi::c_void, app.bus.clone())
                }
                _ => None,
            }
        };
        widgets::set_fps(config.fps);
        let images = Images::new(ctx.clone(), rt.clone(), app.http().clone());
        let mut gui = Self {
            lang: Lang::from_code(&config.lang),
            lib: Library::new(&config),
            config,
            app,
            rt,
            ctx,
            events,
            tx,
            rx,
            p,
            images,
            media,
            media_shown: None,
            toasts: Vec::new(),
            dialog: None,
            update: Update::default(),
            screen: Screen::Boot,
            me: None,
            page: Page::Home,
            past: Vec::new(),
            future: Vec::new(),
            nav: 0,
            view: View::None,
            scroll_to_top: false,
            page_scroll: 0.0,
            page_cover: None,
            window_title: String::new(),
            search: String::new(),
            left_query: String::new(),
            home: Home::default(),
            now: Now::default(),
            player_running: false,
            player_set_up: false,
            starting_player: false,
            panel_last: None,
            os_full: false,
            ready_toast: None,
            soloist: Value::Null,
            panel: None,
            panel_data: Default::default(),
            full: false,
            full_epoch: 0,
            reveal: Default::default(),
            snow: Default::default(),
            full_leaving: None,
            main_in: None,
            likes: HashMap::new(),
            likes_pending: HashSet::new(),
            likes_queue: Vec::new(),
            likes_next: Instant::now(),
            meta: HashMap::new(),
            meta_pending: HashSet::new(),
            lyrics: HashMap::new(),
            known: HashMap::new(),
            memory: HashMap::new(),
            last_poll: Instant::now(),
            last_theme: Some(p),
            pal_anim: None,
            test: devtest::Test::new(),
            after_login: false,
            quitting: false,
        };
        if std::env::args().any(|a| a == crate::startup::MINIMIZED) {
            gui.ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        gui.boot();
        gui
    }

    // ── zadania w tle ──

    pub fn sink(&self) -> Sink {
        Sink { tx: self.tx.clone(), ctx: self.ctx.clone() }
    }

    /// Uruchamia zadanie w tle; jego wynik (domknięcie) wykona się na wątku okna.
    pub fn spawn<F>(&self, fut: F)
    where
        F: Future<Output = Option<Apply>> + Send + 'static,
    {
        let sink = self.sink();
        self.rt.spawn(async move {
            if let Some(apply) = fut.await {
                let _ = sink.tx.send(apply);
                sink.ctx.request_repaint();
            }
        });
    }

    /// Polecenie backendu z obsługą wyniku na wątku okna.
    pub fn call(
        &self,
        cmd: &'static str,
        args: Value,
        then: impl FnOnce(&mut Gui, Result<Value, String>) + Send + 'static,
    ) {
        let app = self.app.clone();
        self.spawn(async move {
            let result = app.run(cmd, args).await;
            Some(Box::new(move |g: &mut Gui| {
                if let Err(e) = &result
                    && e.starts_with(crate::auth::LOGGED_OUT)
                {
                    g.show_setup(Some(e.clone()));
                }
                then(g, result)
            }) as Apply)
        });
    }

    /// Polecenie, którego wynik nas nie obchodzi (błąd pokazujemy jako komunikat, jeśli `loud`).
    pub fn fire(&self, cmd: &'static str, args: Value, loud: bool) {
        self.call(cmd, args, move |g, r| {
            if loud && let Err(e) = r {
                g.error(&e);
            }
        });
    }

    pub fn api(
        &self,
        method: &'static str,
        path: impl Into<String>,
        body: Option<Value>,
        then: impl FnOnce(&mut Gui, Result<Value, String>) + Send + 'static,
    ) {
        self.call("api", json!({ "method": method, "path": path.into(), "body": body }), then);
    }

    pub fn get(&self, path: impl Into<String>, then: impl FnOnce(&mut Gui, Result<Value, String>) + Send + 'static) {
        self.api("GET", path, None, then);
    }

    /// Zapisuje jedno ustawienie (kopia w interfejsie zmienia się od razu).
    pub fn save(&mut self, key: &'static str, value: Value) {
        self.fire("save", json!({ "key": key, "value": value }), true);
        self.config = {
            let mut c = self.config.clone();
            apply_setting(&mut c, key, &value);
            c
        };
    }

    // ── komunikaty ──

    pub fn toast(&mut self, text: impl Into<String>) {
        self.push_toast(text.into(), false);
    }

    pub fn error(&mut self, message: &str) {
        let text = self.lang.error(message);
        self.push_toast(text, true);
    }

    fn push_toast(&mut self, text: String, error: bool) {
        // ten sam komunikat nie pojawia się kilka razy naraz
        if self.toasts.iter().any(|t| t.text == text) {
            return;
        }
        self.toasts.push(Toast { text, error, at: Instant::now() });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    pub fn t(&self, key: &'static str) -> &'static str {
        self.lang.t(key)
    }

    // ── start i logowanie ──

    fn boot(&mut self) {
        storage_cleanup();
        self.check_update();
        if !self.app.logged_in() {
            self.show_setup(None);
            return;
        }
        self.player_set_up = self.app.player_set_up();
        // odtwarzacz rusza od razu: przez jego sesję idą odczyty biblioteki, playlist i profilu
        if self.player_set_up {
            self.start_player(true, false);
        }
        self.get("/me", |g, r| match r {
            Ok(me) => {
                g.fire("cachePut", json!({ "key": "profile", "data": { "version": "v1", "rows": [me.clone()] } }), false);
                g.signed_in(me, None);
            }
            Err(e) if e.starts_with("401") || e.starts_with("403") || e.starts_with(crate::auth::LOGGED_OUT) || e.contains("invalid_grant") => {
                let message = if e.starts_with("403") {
                    g.t("Spotify denied access (403). The app owner needs Premium and your account must be added in User Management.").to_string()
                } else {
                    e
                };
                g.show_setup(Some(message));
            }
            Err(e) => {
                // limit zapytań albo brak sieci: zostajemy zalogowani i pokazujemy to, co mamy zapisane
                g.call("cacheGet", json!({ "key": "profile" }), move |g, r| {
                    let profile = r.ok().and_then(|v| v["rows"][0].as_object().cloned()).map(Value::Object);
                    match profile {
                        Some(me) => g.signed_in(me, Some(e)),
                        None => g.show_setup(Some(e)),
                    }
                });
            }
        });
    }

    fn signed_in(&mut self, me: Value, offline: Option<String>) {
        self.me = Some(me);
        self.screen = Screen::Main;
        self.go(Page::Home);
        library::reload_all(self);
        self.restore_last();
        // po zalogowaniu z wybranym Soloistem, któremu brakuje programu albo klucza: od razu do ustawień
        if std::mem::take(&mut self.after_login) && self.config.soloist() {
            self.call("soloistStatus", Value::Null, |g, r| {
                if r.is_ok_and(|s| s["installed"] != true || s["key"] != true) {
                    g.go(Page::Settings);
                }
            });
        }
        if let Some(e) = offline {
            self.error(&e);
        }
        let sink = self.sink();
        self.rt.spawn(async move {
            tokio::time::sleep(Duration::from_millis(1500)).await;
            sink.apply(pages::prefetch);
        });
    }

    pub fn show_setup(&mut self, message: Option<String>) {
        if matches!(self.screen, Screen::Setup(_)) {
            if let (Screen::Setup(s), Some(m)) = (&mut self.screen, message) {
                s.message = Some((self.lang.error(&m), true));
                s.busy = false;
            }
            return;
        }
        self.me = None;
        self.full = false;
        self.panel = None;
        let mut s = setup::Setup::new(&self.config.client_id);
        s.message = message.map(|m| (self.lang.error(&m), true));
        self.screen = Screen::Setup(s);
        self.call("soloistStatus", Value::Null, |g, r| {
            if let Ok(v) = r {
                g.soloist = v;
            }
        });
    }

    pub fn sign_out(&mut self) {
        self.call("logout", Value::Null, |g, _| {
            g.me = None;
            g.now = Now::default();
            g.home = Home::default();
            g.memory.clear();
            g.known.clear();
            g.likes.clear();
            g.likes_queue.clear();
            g.likes_pending.clear();
            g.lib = Library::new(&g.config);
            g.past.clear();
            g.future.clear();
            g.search.clear();
            g.left_query.clear();
            g.player_running = false;
            g.player_set_up = false;
            g.show_setup(None);
        });
    }

    // ── nawigacja ──

    pub fn go(&mut self, page: Page) {
        if self.me.is_none() {
            return;
        }
        if page != self.page {
            self.past.push(std::mem::replace(&mut self.page, page.clone()));
            if self.past.len() > 50 {
                self.past.remove(0);
            }
            self.future.clear();
        }
        self.full = false;
        self.open_page();
    }

    pub fn back(&mut self) {
        if let Some(page) = self.past.pop() {
            self.future.push(std::mem::replace(&mut self.page, page));
            self.restore_query();
            self.open_page();
        }
    }

    pub fn forward(&mut self) {
        if let Some(page) = self.future.pop() {
            self.past.push(std::mem::replace(&mut self.page, page));
            self.restore_query();
            self.open_page();
        }
    }

    fn restore_query(&mut self) {
        if self.page == Page::Search && self.search.is_empty() {
            self.search = self.left_query.clone();
        }
    }

    /// Wczytuje bieżącą stronę od nowa (np. po zmianie).
    pub fn open_page(&mut self) {
        self.nav += 1;
        self.scroll_to_top = true;
        if self.page != Page::Search && !self.search.is_empty() {
            self.left_query = std::mem::take(&mut self.search);
        }
        pages::open(self);
    }

    // ── polubienia ──

    /// Sprawdza, które z podanych utworów są polubione. Adresy tylko trafiają do kolejki:
    /// przewijanie długiej listy nie może wysyłać osobnego zapytania na każdy nowy wiersz.
    pub fn check_likes(&mut self, uris: impl IntoIterator<Item = String>) {
        let was_empty = self.likes_queue.is_empty();
        for u in uris {
            if !u.is_empty() && !u.starts_with("spotify:local") && !self.likes.contains_key(&u) && self.likes_pending.insert(u.clone()) {
                self.likes_queue.push(u);
            }
        }
        if was_empty && !self.likes_queue.is_empty() {
            let gather = Duration::from_millis(150);
            self.likes_next = self.likes_next.max(Instant::now() + gather);
            self.ctx.request_repaint_after(gather);
        }
    }

    /// Wysyła zebrane adresy: najwyżej jedno zapytanie (40 utworów) na pół sekundy.
    fn flush_likes(&mut self) {
        if self.likes_queue.is_empty() {
            return;
        }
        let now = Instant::now();
        if now < self.likes_next {
            self.ctx.request_repaint_after(self.likes_next - now);
            return;
        }
        let gap = Duration::from_millis(500);
        self.likes_next = now + gap;
        let chunk: Vec<String> = self.likes_queue.drain(..self.likes_queue.len().min(40)).collect();
        if !self.likes_queue.is_empty() {
            self.ctx.request_repaint_after(gap);
        }
        let path = format!("/me/library/contains?uris={}", url_list(&chunk));
        self.get(path, move |g, r| match r {
            Ok(Value::Array(flags)) => {
                for (u, on) in chunk.into_iter().zip(flags) {
                    g.likes_pending.remove(&u);
                    g.likes.insert(u, on == true);
                }
            }
            // błędny adres: ponawianie nic nie da, zostaje „w toku”
            Err(e) if e.starts_with("400") => {}
            // limit zapytań albo brak sieci: spróbujemy ponownie za pół minuty
            _ => {
                let wait = Duration::from_secs(30);
                g.likes_queue.extend(chunk);
                g.likes_next = Instant::now() + wait;
                g.ctx.request_repaint_after(wait);
            }
        });
    }
    pub fn toggle_like(&mut self, uri: &str) {
        let on = !self.likes.get(uri).copied().unwrap_or(false);
        self.likes.insert(uri.to_string(), on);
        let uri = uri.to_string();
        let path = format!("/me/library?uris={}", url_list(std::slice::from_ref(&uri)));
        self.api(if on { "PUT" } else { "DELETE" }, path, None, move |g, r| match r {
            Ok(_) => {
                g.toast(g.t(if on { "Added to Liked Songs" } else { "Removed from Liked Songs" }));
                // lista polubionych się zmieniła: przy następnym otwarciu wczyta się od nowa
                g.memory.retain(|k, _| !k.starts_with("liked"));
            }
            Err(e) => {
                g.likes.insert(uri, !on);
                g.error(&e);
            }
        });
    }

    // ── szczegóły utworów (dla „teraz gra” i kolejki) ──

    /// Szczegóły utworów po adresach; brakujące są pobierane w tle przez sesję odtwarzacza.
    pub fn need_meta(&mut self, uris: &[String]) {
        let missing: Vec<String> = uris
            .iter()
            .filter(|u| u.starts_with("spotify:track:") || u.starts_with("spotify:episode:"))
            .filter(|u| !self.meta.contains_key(*u) && !self.meta_pending.contains(*u))
            .take(50)
            .cloned()
            .collect();
        if missing.is_empty() {
            return;
        }
        self.meta_pending.extend(missing.iter().cloned());
        self.call("tracks", json!({ "uris": missing.clone() }), move |g, r| {
            for u in &missing {
                g.meta_pending.remove(u);
            }
            if let Ok(found) = r {
                for t in found["tracks"].as_array().into_iter().flatten() {
                    if !data::uri(t).is_empty() {
                        g.meta.insert(data::uri(t).to_string(), data::slim(t));
                    }
                }
                g.meta_arrived();
            }
        });
    }

    pub fn remember_meta(&mut self, rows: &[Value]) {
        for r in rows {
            let u = data::uri(r);
            if !u.is_empty() && !self.meta.contains_key(u) {
                self.meta.insert(u.to_string(), r.clone());
            }
        }
    }

    // ── teksty ──

    pub fn need_lyrics(&mut self, item: &Value) {
        let uri = data::uri(item).to_string();
        if uri.is_empty() || self.lyrics.contains_key(&uri) {
            return;
        }
        self.lyrics.insert(uri.clone(), LyricsState::Loading);
        let args = json!({
            "uri": uri,
            "artist": item["artists"][0]["name"],
            "title": data::name(item),
            "album": item["album"]["name"],
            "duration": data::duration(item) / 1000,
        });
        self.call("lyrics", args, move |g, r| {
            if r.is_err() {
                // to nie „brak tekstu”, tylko brak sieci: za pół minuty zapytamy ponownie
                let (sink, uri) = (g.sink(), uri.clone());
                g.rt.spawn(async move {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    sink.apply(move |g| {
                        if matches!(g.lyrics.get(&uri), Some(LyricsState::Ready(None))) {
                            g.lyrics.remove(&uri);
                        }
                    });
                });
            }
            let lyrics = r.ok().filter(|v| !v.is_null()).and_then(|v| {
                let lines: Vec<(u64, String)> = v["lines"]
                    .as_array()?
                    .iter()
                    .map(|l| (l["at"].as_u64().unwrap_or(0), l["text"].as_str().unwrap_or_default().to_string()))
                    .collect();
                let instrumental = v["instrumental"] == true;
                // tekst bez synchronizacji z utworem traktujemy jak brak tekstu
                let synced = v["synced"] == true;
                ((synced && !lines.is_empty()) || instrumental).then(|| Lyrics {
                    synced: v["synced"] == true,
                    lines,
                    source: v["source"].as_str().unwrap_or("LRCLIB").to_string(),
                    instrumental,
                })
            });
            g.lyrics.insert(uri, LyricsState::Ready(lyrics));
        });
    }

    // ── aktualizacje ──

    pub fn check_update(&mut self) {
        if self.update.installing {
            return;
        }
        self.update.checked = Some(Instant::now());
        self.call("updateCheck", Value::Null, |g, r| {
            if let Ok(info) = r {
                g.update.latest = info["latest"].as_str().map(str::to_string);
                g.update.newer = info["newer"] == true;
            }
        });
    }

    pub fn install_update(&mut self) {
        if self.update.installing {
            return;
        }
        self.update.installing = true;
        self.update.progress = Some(0);
        self.call("updateInstall", Value::Null, |g, r| {
            if let Err(e) = r {
                g.update.installing = false;
                g.update.progress = None;
                let text = g.lang.f("Update failed: {0}", &[&g.lang.error(&e)]);
                g.push_toast(text, true);
            }
        });
    }

    // ── motyw ──

    pub fn dark(&self) -> bool {
        self.config.theme != "light"
    }

    /// Paleta: stała albo z okładki grającego utworu.
    fn refresh_palette(&mut self) {
        let dark = self.dark();
        let base = if dark { Palette::DARK } else { Palette::LIGHT };
        let mut p = base;
        if let Some((_, hue, sat)) = theme::PIXEL_COLORS.iter().find(|(n, _, _)| *n == self.config.palette) {
            // stały kolor motywu z Pixela
            p = Palette::from_cover(dark, *hue, *sat);
        } else if matches!(self.config.palette.as_str(), "dynamic" | "full")
            && let Some(url) = self.now.item.as_ref().and_then(|i| data::cover(i, 64))
            && let Some(c) = self.images.color(&url)
        {
            // Material You: cały schemat tonalny z okładki (tła lekko zabarwione, akcent wyraźny)
            p = Palette::from_cover(dark, c.hue, c.sat);
        }
        // `transition: background, color`: kolory okładki płynnie przechodzą (na pełnym kryciu),
        // a przezroczystość z suwaka nakładamy dopiero potem, od razu i bez restartu animacji
        let now = self.ctx.input(|i| i.time);
        let shown_id = egui::Id::unique("palette-opaque");
        let shown: Palette = self.ctx.data(|d| d.get_temp(shown_id)).unwrap_or(p);
        if self.last_theme != Some(p) {
            self.pal_anim = Some((shown, p, now));
            self.last_theme = Some(p);
        }
        let mut opaque = shown;
        if let Some((from, to, t0)) = self.pal_anim {
            let k = (((now - t0) / 0.6) as f32).clamp(0.0, 1.0);
            opaque = if k >= 1.0 { to } else { lerp_palette(&from, &to, widgets::ease(k)) };
            if k >= 1.0 {
                self.pal_anim = None;
            } else {
                self.ctx.request_repaint();
            }
        }
        self.ctx.data_mut(|d| d.insert_temp(shown_id, opaque));
        let mut out = opaque;
        // włączanie i wyłączanie Full Dynamic: powierzchnie i tło przechodzą płynnie, jak kolory motywów
        let mix = self.full_mix();
        if mix > 0.0 {
            // powierzchnie jak ramka za śpiewaną linią: jasna mgiełka, a przy białej okładce przyciemnienie
            let cover = self.now.item.as_ref().and_then(|i| data::cover(i, 64)).and_then(|u| self.images.color(&u));
            let pal = cover.map(|c| c.pal.map(|c| [f32::from(c.r()), f32::from(c.g()), f32::from(c.b())]));
            let white = self.ctx.animate_value_with_time(egui::Id::unique("mark-white"), full::whiteness(pal), 0.6);
            // ramka wokół treści: ta sama mgiełka, słabsza, bo karty leżą na niej
            out.pane = full::box_fill(white, 0.55);
            out.side = egui::Color32::from_black_alpha((45.0 * white) as u8);
            out.card = full::box_fill(white, 0.7);
            out.card2 = full::box_fill(white, 1.0);
            out.hover = egui::Color32::from_white_alpha(18);
            out.line = egui::Color32::from_white_alpha(30);
            out.sc = full::box_fill(white, 1.0);
            out.accent_soft = out.sc;
            // na jaśniejszym tle przygaszone napisy muszą być bliżej bieli
            out.muted = egui::Color32::from_white_alpha(200);
            out.faint = egui::Color32::from_white_alpha(150);
            out.on_sc = out.text;
            out = lerp_palette(&opaque, &out, mix);
        }
        if out != self.p {
            self.p = out;
            theme::apply(&self.ctx, &self.p);
        }
    }
    /// Jak bardzo włączony jest Full Dynamic (0–1); po zmianie motywu przechodzi przez 0,6 s.
    fn full_mix(&self) -> f32 {
        let to = if self.config.palette == "full" { 1.0 } else { 0.0 };
        widgets::ease(self.ctx.animate_value_with_time(egui::Id::unique("full-mix"), to, 0.6))
    }

    // ── zdarzenia ──

    fn pump(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Player(state) => self.engine_event(&state),
                Event::Connect(state) => self.connect_event(state),
                Event::PlayerStopped => self.player_stopped(),
                Event::Media(action) => self.media_action(action),
                Event::Soloist(status) => {
                    let error = status["error"].as_str().unwrap_or_default().to_string();
                    if !error.is_empty() && self.soloist["error"] != status["error"] {
                        self.error(&error);
                    }
                    if error.is_empty() && status["state"] == "ready" && self.soloist["state"] == "pair" {
                        self.toast(self.t("Soloist is ready"));
                    }
                    self.soloist = status;
                }
                Event::Update(percent) => {
                    self.update.installing = true;
                    self.update.progress = Some(percent);
                }
                Event::Quit => self.quit(),
                Event::Show => {
                    self.ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    self.ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
            }
        }
        while let Ok(apply) = self.rx.try_recv() {
            apply(self);
        }
        self.images.pump();
    }

    /// Panel „teraz odtwarzane” w Windows: tylko przy zmianie utworu, stanu lub po przewinięciu.
    fn sync_media(&mut self) {
        // miniatura na pasku zadań: przycisk odtwarzaj/pauza i tytuł okna = utwór
        crate::thumbbar::set_playing(self.now.playing);
        let title = self.now.item.as_ref().map_or_else(|| "Tunely".to_string(), |i| format!("{} - {}", data::artists(i), data::name(i)));
        if self.window_title != title {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
        crate::tray::update(&self.window_title, [self.t("Show Tunely"), self.t("Play / pause"), self.t("Next"), self.t("Previous"), self.t("Quit")]);
        let Some(media) = self.media.as_mut() else { return };
        let Some(item) = self.now.item.as_ref() else {
            media.clear();
            self.media_shown = None;
            return;
        };
        let position = self.now.position();
        let key = (data::uri(item).to_string(), self.now.playing, position / 1000);
        let expected = self.media_shown.as_ref().map(|(u, playing, at)| {
            let drift = if *playing { self.now.stamp.elapsed().as_secs() } else { 0 };
            (u.clone(), *playing, at + drift)
        });
        // przy zwykłym odtwarzaniu pozycja rośnie sama; wysyłamy dopiero przy skoku
        if let Some((u, playing, at)) = expected
            && u == key.0
            && playing == key.1
            && at.abs_diff(key.2) <= 2
        {
            return;
        }
        media.update(&NowPlaying {
            title: data::name(item).to_string(),
            artist: data::artists(item),
            album: data::str_of(&item["album"], "name").to_string(),
            cover: data::cover(item, 300),
            duration_ms: data::duration(item),
            position_ms: position,
            playing: self.now.playing,
        });
        self.media_shown = Some(key);
        self.now.stamp_media();
    }

    // ── rysowanie ──

    /// Okno bez systemowej belki: przeciąganie za górny pas, podwójne kliknięcie maksymalizuje.
    fn drag_strip(&mut self, ui: &mut egui::Ui) {
        let area = ui.max_rect();
        let strip = egui::Rect::from_min_size(area.min, egui::vec2(area.width(), 60.0));
        let r = ui.interact(strip, egui::Id::unique("drag-strip"), egui::Sense::click_and_drag());
        if r.double_clicked() {
            let max = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
        } else if r.drag_started_by(egui::PointerButton::Primary) {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
    }

    /// Śnieżynka (włącza i wyłącza zimę) oraz minimalizuj / maksymalizuj / zamknij: 38×28, 16 px od góry, 10 px od prawej.
    fn window_buttons(&mut self, ctx: &egui::Context) {
        let p = self.p;
        egui::Area::new(egui::Id::unique("window-buttons"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-10.0, 16.0))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(2.0, 0.0);
                let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
                // śnieg pada tylko w głównym widoku, więc i przycisk jest tylko tam
                let first = if matches!(self.screen, Screen::Main) && !self.full && self.full_leaving.is_none() { 0 } else { 1 };
                ui.horizontal(|ui| {
                    for kind in first..4 {
                        let (rect, r) = ui.allocate_exact_size(egui::vec2(38.0, 28.0), egui::Sense::click());
                        let hovered = r.hovered();
                        // Material 3: okrągła warstwa stanu, przy naciśnięciu spłaszcza się w zaokrąglony kwadrat;
                        // „zamknij” po najechaniu dostaje czerwone tło
                        let t = widgets::hover_t(ui, r.id, hovered);
                        let press = widgets::press_k(ui, r.id, r.is_pointer_button_down_on());
                        let rect = egui::Rect::from_center_size(rect.center(), egui::vec2(34.0, 28.0) * (1.0 - 0.06 * press));
                        if t > 0.0 || press > 0.01 {
                            let fill = if kind == 3 { egui::Color32::from_rgb(0xd9, 0x3f, 0x37).gamma_multiply(t) } else { p.text.gamma_multiply(0.1 * t.max(press.min(1.0))) };
                            ui.painter().rect_filled(rect, widgets::morph_radius(rect, 8.0, press), fill);
                        }
                        if hovered {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        let rest = if self.full { egui::Color32::WHITE } else { p.muted };
                        let color = widgets::lerp_color(rest, if kind == 3 { egui::Color32::WHITE } else { p.text }, t);
                        // rysunki z viewBox 14×14 w polu 16 px
                        let s = 16.0 / 14.0 * (1.0 - 0.1 * press);
                        let o = rect.center() - egui::vec2(7.0, 7.0) * s;
                        let at = |x: f32, y: f32| o + egui::vec2(x, y) * s;
                        let stroke = egui::Stroke::new(1.2 * s, color);
                        match kind {
                            0 => {
                                let on = self.config.winter;
                                // wyłączona: przygaszona i przekreślona
                                let stroke = egui::Stroke::new(stroke.width, if on { widgets::lerp_color(p.text, color, t) } else { color.gamma_multiply(0.5 + 0.25 * t) });
                                let c = at(7.0, 7.0);
                                for i in 0..6 {
                                    let arm = egui::Vec2::angled((i as f32 * 60.0 - 90.0).to_radians());
                                    ui.painter().line_segment([c, c + arm * 6.0 * s], stroke);
                                    for side in [-1.0, 1.0] {
                                        let twig = egui::Vec2::angled(arm.angle() + side * 0.85);
                                        let from = c + arm * 3.4 * s;
                                        ui.painter().line_segment([from, from + twig * 2.0 * s], stroke);
                                    }
                                }
                                if !on {
                                    // szczelina w kolorze tła, żeby kreska odcinała się od ramion
                                    let (a, b) = (at(1.4, 1.4), at(12.6, 12.6));
                                    ui.painter().line_segment([a, b], egui::Stroke::new(3.4 * s, p.bg));
                                    ui.painter().line_segment([a, b], egui::Stroke::new(1.3 * s, stroke.color));
                                }
                            }
                            1 => {
                                ui.painter().line_segment([at(3.0, 7.0), at(11.0, 7.0)], stroke);
                            }
                            2 => {
                                let _ = maximized;
                                let r = egui::Rect::from_min_max(at(3.0, 3.0), at(11.0, 11.0));
                                ui.painter().rect_stroke(r, egui::CornerRadius::same(1), stroke, egui::StrokeKind::Middle);
                            }
                            _ => {
                                ui.painter().line_segment([at(3.5, 3.5), at(10.5, 10.5)], stroke);
                                ui.painter().line_segment([at(10.5, 3.5), at(3.5, 10.5)], stroke);
                            }
                        }
                        let tip = [if self.config.winter { "Turn snow off" } else { "Turn snow on" }, "Minimize", "Maximize", "Close"][kind];
                        if r.on_hover_text(self.lang.t(tip)).clicked() {
                            let cmd = match kind {
                                0 => {
                                    let on = !self.config.winter;
                                    self.save("winter", serde_json::json!(on));
                                    continue;
                                }
                                1 => egui::ViewportCommand::Minimized(true),
                                2 => egui::ViewportCommand::Maximized(!maximized),
                                _ => egui::ViewportCommand::Close,
                            };
                            ctx.send_viewport_cmd(cmd);
                        }
                    }
                });
            });
    }
    /// Okno bez ramki: rozciąganie za krawędzie i rogi.
    fn resize_edges(&mut self, ui: &egui::Ui) {
        use egui::viewport::ResizeDirection as D;
        if self.os_full || ui.input(|i| i.viewport().maximized.unwrap_or(false)) {
            return;
        }
        let r = ui.ctx().content_rect();
        let Some(pos) = ui.input(|i| i.pointer.hover_pos()) else {
            return;
        };
        let m = 6.0;
        let left = pos.x - r.left() < m;
        let right = r.right() - pos.x < m;
        let top = pos.y - r.top() < m;
        let bottom = r.bottom() - pos.y < m;
        let (dir, cursor) = match (left, right, top, bottom) {
            (true, _, true, _) => (D::NorthWest, egui::CursorIcon::ResizeNorthWest),
            (_, true, true, _) => (D::NorthEast, egui::CursorIcon::ResizeNorthEast),
            (true, _, _, true) => (D::SouthWest, egui::CursorIcon::ResizeSouthWest),
            (_, true, _, true) => (D::SouthEast, egui::CursorIcon::ResizeSouthEast),
            (true, ..) => (D::West, egui::CursorIcon::ResizeWest),
            (_, true, ..) => (D::East, egui::CursorIcon::ResizeEast),
            (_, _, true, _) => (D::North, egui::CursorIcon::ResizeNorth),
            (_, _, _, true) => (D::South, egui::CursorIcon::ResizeSouth),
            _ => return,
        };
        ui.ctx().set_cursor_icon(cursor);
        if ui.input(|i| i.pointer.primary_pressed()) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
        }
    }

    fn draw(&mut self, ui: &mut egui::Ui) {
        if !self.full {
            self.drag_strip(ui);
        }
        match self.screen {
            Screen::Boot => {
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.centered_and_justified(|ui| widgets::spinner(ui, &self.p, 32.0));
                });
            }
            Screen::Setup(_) => setup::show(self, ui),
            Screen::Main if self.full => full::show(self, ui),
            Screen::Main if self.full_leaving.is_some() => {
                // wyjście: okładka, napisy i tekst wylatują (odwrotność wejścia), na końcu wraca główny widok
                let now = ui.input(|i| i.time);
                let k = ((now - self.full_leaving.unwrap_or(now)) / 0.5) as f32;
                // bez zasłony na całe okno (pasek by mrugał): gaśnie tylko środek, potem od razu główny widok,
                // tak jak przy wejściu główny widok od razu znika
                if k < 1.0 {
                    full::show(self, ui);
                    ui.ctx().request_repaint();
                } else {
                    self.full_leaving = None;
                    full::release(ui);
                    self.main(ui);
                }
            }
            Screen::Main => {
                // poza trybem z tekstem płynne tło nic nie liczy; jednorazowo zwalniamy jego teksturę
                if self.full_mix() <= 0.0 {
                    full::release(ui);
                }
                self.main(ui);
                if let Some(start) = self.main_in {
                    let now = ui.input(|i| i.time);
                    let k = ((now - start) / 0.25) as f32;
                    if k < 1.0 {
                        let screen = ui.ctx().content_rect();
                        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("main-in"));
                        ui.ctx().layer_painter(layer).rect_filled(screen, CornerRadius::ZERO, self.p.bg.gamma_multiply(1.0 - widgets::ease(k)));
                        ui.ctx().request_repaint();
                    } else {
                        self.main_in = None;
                    }
                }
            }
        }
        self.dialogs(ui);
        self.draw_toasts(ui);
        // przyciski okna zostają na tym samym miejscu także w pełnym ekranie z tekstem
        let ctx = ui.ctx().clone();
        self.window_buttons(&ctx);
        self.resize_edges(ui);
    }

    fn main(&mut self, ui: &mut egui::Ui) {
        let mut p = self.p;
        // Full Dynamic: tło okna to kolory okładki, panele go nie zakrywają
        let mix = self.full_mix();
        if mix > 0.0 {
            full::backdrop(self, ui);
            // jednolite tło paneli gaśnie (albo wraca), odsłaniając kolory pod spodem
            p.bg = p.bg.gamma_multiply(1.0 - mix);
        }
        egui::Panel::bottom("player")
            .exact_size(96.0)
            .frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin::symmetric(18, 0)))
            .show_separator_line(false)
            .show(ui, |ui| playback::bar(self, ui));
        // 304 px rozwinięty, 80 px zwinięty; szerokość i odstępy przechodzą płynnie (0,35 s)
        let k = library::collapse_progress(ui.ctx(), self.config.collapsed);
        let pad = (10.0 - 2.0 * k).round() as i8;
        egui::Panel::left("side")
            .exact_size(304.0 - 224.0 * k)
            .resizable(false)
            .frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin { left: pad, right: pad, top: 10, bottom: 0 }))
            .show_separator_line(false)
            .show(ui, |ui| library::show(self, ui));
        // prawy panel jak `.panel` w starej wersji: szerokość 0,4 s, a treść wjeżdża 36 px i jaśnieje
        if let Some(tab) = self.panel {
            self.panel_last = Some(tab);
        }
        let open = self.panel.is_some();
        let ctx = ui.ctx().clone();
        let kw = panel_anim(&ctx, "panel-open", open, 0.6);
        // o ile urośnie środek, gdy oba panele skończą animację (siatki kart liczą z tego liczbę kolumn,
        // więc nie przeskakują podczas przesuwania)
        let delta = 380.0 * (kw - f32::from(u8::from(open))) + 224.0 * (f32::from(u8::from(self.config.collapsed)) - k);
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique("layout-delta"), delta));
        if kw > 0.0 {
            let closing = !open;
            if closing {
                self.panel = self.panel_last;
            }
            egui::Panel::right("panel")
                .exact_size(380.0 * kw)
                .frame(egui::Frame::new().fill(p.bg))
                .show_separator_line(false)
                .show(ui, |ui| {
                    let fade = ctx.animate_bool_with_time(egui::Id::unique("panel-fade"), open, if open { 0.3 } else { 0.35 });
                    let slide = panel_anim(&ctx, "panel-slide", open, 0.75);
                    // Material 3: panel to osobna zaokrąglona powierzchnia, jak środek
                    let full = ui.max_rect();
                    // równo z ramką treści: nad obiema zostaje pasek (tu leżą przyciski okna)
                    let surface = egui::Rect::from_min_max(full.min + egui::vec2(0.0, TOPBAR), full.max - egui::vec2(8.0, 0.0));
                    if surface.width() > 1.0 {
                        ui.painter().rect_filled(surface, CornerRadius::same(theme::radius::XXL), p.pane);
                    }
                    let r = ui.max_rect();
                    let area = egui::Rect::from_min_size(
                        egui::pos2(r.left() + 12.0 + 36.0 * (1.0 - slide), r.top() + TOPBAR + 12.0),
                        egui::vec2(356.0, (r.height() - TOPBAR - 22.0).max(0.0)),
                    );
                    let mut inner = ui.new_child(egui::UiBuilder::new().id_salt("panel-in").max_rect(area));
                    inner.set_opacity(fade);
                    panel::show(self, &mut inner);
                });
            if closing {
                self.panel = None;
            }
        }
        // Material 3 (jak w Tweakly): treść leży w zaokrąglonej powierzchni oddzielonej od tła okna
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(p.bg))
            .show(ui, |ui| {
                let full = ui.max_rect();
                // nad ramką zostaje pusty pasek na cofanie, „dalej” i wyszukiwarkę
                let pane = egui::Rect::from_min_max(full.min + egui::vec2(0.0, TOPBAR), full.max - egui::vec2(8.0, 0.0));
                ui.painter().rect_filled(pane, CornerRadius::same(theme::radius::XXL), p.pane);
                let bar = egui::Rect::from_min_size(full.min, egui::vec2(pane.width(), TOPBAR));
                self.topbar(ui, bar);
                let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("pane").max_rect(pane));
                ui.set_clip_rect(pane);
                pages::show(self, &mut ui);
                if self.config.winter {
                    let (dark, blocked) = (self.dark(), self.dialog.is_some());
                    snow::show(&mut self.snow, &mut ui, pane, dark, blocked);
                }
            });
    }

    /// Pasek nad ramką z treścią: cofanie, „dalej” i wyszukiwarka. Pusta reszta przeciąga okno.
    fn topbar(&mut self, ui: &mut egui::Ui, bar: egui::Rect) {
        let p = self.p;
        let drag = ui.interact(bar, egui::Id::unique("topbar-drag"), egui::Sense::click_and_drag());
        self.drag_window(&drag);
        let panel_k = panel_anim(&self.ctx, "panel-open", self.panel.is_some(), 0.6);
        // po prawej miejsce na przyciski okna; przy otwartym panelu leżą one nad nim
        let right = 178.0 - 162.0 * panel_k;
        let inner = egui::Rect::from_min_max(bar.min + egui::vec2(8.0, 0.0), bar.max - egui::vec2(right, 0.0));
        let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("topbar").max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)));
        ui.spacing_mut().item_spacing = egui::vec2(10.0, 0.0);
        let back = self.t("Back").to_string();
        if widgets::round_button(&mut ui, &p, icon::LEFT, &back, !self.past.is_empty()).clicked() {
            self.back();
        }
        let forward = self.t("Forward").to_string();
        if widgets::round_button(&mut ui, &p, icon::RIGHT, &forward, !self.future.is_empty()).clicked() {
            self.forward();
        }
        let width = ui.available_width().clamp(120.0, 440.0);
        let before = self.search.clone();
        let hint = self.t("What do you want to play?").to_string();
        let response = widgets::searchbox(&mut ui, &p, &mut self.search, &hint, egui::vec2(width, 38.0), 20, true, "search-main");
        if self.search != before {
            // pisanie na innej stronie przenosi do wyników, a kursor zostaje w polu
            if self.page != Page::Search {
                self.go(Page::Search);
            }
            pages::search_changed(self);
        }
        if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            pages::remember_search(self);
        }
    }

    /// Przeciąganie okna za pasek (jak `-webkit-app-region: drag`); dwuklik maksymalizuje.
    fn drag_window(&self, r: &egui::Response) {
        if r.double_clicked() {
            let max = r.ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
        } else if r.drag_started_by(egui::PointerButton::Primary) {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
    }

    /// Naprawdę kończy aplikację (samo zamknięcie okna chowa ją do zasobnika).
    fn quit(&mut self) {
        self.quitting = true;
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    pub fn set_theme(&mut self, theme: &str) {
        self.save("theme", json!(theme));
        self.last_theme = None;
    }

    pub fn toggle_panel(&mut self, tab: panel::Tab) {
        self.panel = if self.panel == Some(tab) { None } else { Some(tab) };
        if let Some(tab) = self.panel {
            panel::opened(self, tab);
        }
    }

    fn draw_toasts(&mut self, ui: &mut egui::Ui) {
        self.toasts.retain(|t| t.at.elapsed() < Duration::from_millis(if t.error { 5000 } else { 2600 }));
        if self.toasts.is_empty() {
            return;
        }
        let p = self.p;
        let bottom = if matches!(self.screen, Screen::Main) && !self.full { 114.0 } else { 24.0 };
        // wyskakuje spod paska odtwarzacza, sprężyście zatrzymuje się nad przyciskami zmiany utworu
        let life = |t: &Toast| if t.error { 5.0 } else { 2.6 };
        let newest = self.toasts.last().map_or(1.0, |t| t.at.elapsed().as_secs_f32());
        let rise = 46.0 * (1.0 - widgets::float(newest / 0.7));
        egui::Area::new(egui::Id::unique("toasts"))
            .anchor(Align2::CENTER_BOTTOM, egui::vec2(0.0, -bottom + rise))
            .order(egui::Order::Tooltip)
            .interactable(false)
            .show(ui.ctx(), |ui| {
                for t in &self.toasts {
                    let age = t.at.elapsed().as_secs_f32();
                    let fade_in = widgets::ease(age / 0.25);
                    let fade_out = widgets::ease((life(t) - age) / 0.35);
                    ui.set_opacity(fade_in.min(fade_out));
                    egui::Frame::new()
                        .fill(p.text.to_opaque())
                        .corner_radius(CornerRadius::same(16))
                        .inner_margin(egui::Margin::symmetric(16, 10))
                        .show(ui, |ui| {
                            ui.set_max_width(520.0);
                            // `.toast i`: kropka 8 px, zielona albo czerwona przy błędzie
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 10.0;
                                let (dot, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                                let color = if t.error { egui::Color32::from_rgb(0xe0, 0x6c, 0x5a) } else { egui::Color32::from_rgb(0x8f, 0xb5, 0x73) };
                                ui.painter().circle_filled(dot.center(), 4.0, color);
                                ui.label(RichText::new(&t.text).font(egui::FontId::new(13.5, theme::medium())).color(egui::Color32::BLACK));
                            });
                        });
                    ui.add_space(6.0);
                }
            });
        ui.ctx().request_repaint();
    }

    fn dialogs(&mut self, ui: &mut egui::Ui) {
        let Some(dialog) = self.dialog.take() else { return };
        let p = self.p;
        let mut keep = true;
        let mut next: Option<Dialog> = None;
        let modal = egui::Modal::new(egui::Id::unique("dialog"))
            // okno dialogowe Material 3: kryjąca powierzchnia „container high”, rogi 28 px
            .frame(egui::Frame::new().fill(self.last_theme.unwrap_or(Palette::DARK).card2).corner_radius(CornerRadius::same(theme::radius::XXL)).inner_margin(24))
            .show(ui.ctx(), |ui| {
                ui.set_width(380.0);
                match dialog {
                    Dialog::NewPlaylist(mut name) => {
                        ui.label(widgets::strong(&p, self.t("New playlist")).size(22.0));
                        ui.add_space(10.0);
                        let r = ui.add(egui::TextEdit::singleline(&mut name).hint_text(self.t("Name")).char_limit(100).desired_width(f32::INFINITY));
                        r.request_focus();
                        ui.add_space(14.0);
                        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                        ui.horizontal(|ui| {
                            if (widgets::button(ui, &p, self.t("Create"), true).clicked() || enter)
                                && !name.trim().is_empty() {
                                    library::create_playlist(self, name.trim().to_string());
                                    keep = false;
                                }
                            if widgets::button(ui, &p, self.t("Cancel"), false).clicked() {
                                keep = false;
                            }
                        });
                        next = Some(Dialog::NewPlaylist(name));
                    }
                    Dialog::EditPlaylist { id, mut name } => {
                        ui.label(widgets::strong(&p, self.t("Edit details")).size(22.0));
                        ui.add_space(10.0);
                        ui.add(egui::TextEdit::singleline(&mut name).hint_text(self.t("Name")).char_limit(100).desired_width(f32::INFINITY));
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            if widgets::button(ui, &p, self.t("Save"), true).clicked() && !name.trim().is_empty() {
                                pages::rename_playlist(self, id.clone(), name.trim().to_string());
                                keep = false;
                            }
                            if widgets::button(ui, &p, self.t("Cancel"), false).clicked() {
                                keep = false;
                            }
                        });
                        next = Some(Dialog::EditPlaylist { id, name });
                    }
                    Dialog::DeletePlaylist { id, uri, name } => {
                        ui.label(widgets::strong(&p, self.t("Delete playlist?")).size(22.0));
                        ui.label(widgets::muted(&p, &name));
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            if widgets::button(ui, &p, self.t("Delete"), true).clicked() {
                                pages::delete_playlist(self, uri.clone());
                                keep = false;
                            }
                            if widgets::button(ui, &p, self.t("Cancel"), false).clicked() {
                                keep = false;
                            }
                        });
                        next = Some(Dialog::DeletePlaylist { id, uri, name });
                    }
                    Dialog::SignOut => {
                        ui.label(widgets::strong(&p, self.t("Sign out?")).size(22.0));
                        ui.label(widgets::muted(&p, self.t("The sign-in tokens will be removed from this computer.")));
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            if widgets::button(ui, &p, self.t("Sign out"), true).clicked() {
                                self.sign_out();
                                keep = false;
                            }
                            if widgets::button(ui, &p, self.t("Cancel"), false).clicked() {
                                keep = false;
                            }
                        });
                        next = Some(Dialog::SignOut);
                    }
                }
            });
        if modal.should_close() {
            keep = false;
        }
        if keep {
            self.dialog = next;
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if !matches!(self.screen, Screen::Main) {
            return;
        }
        let typing = ctx.memory(|m| m.focused().is_some());
        let (space, escape, back, fwd, f11) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Space),
                i.key_pressed(egui::Key::Escape),
                i.pointer.button_pressed(egui::PointerButton::Extra1) || (i.modifiers.alt && i.key_pressed(egui::Key::ArrowLeft)),
                i.pointer.button_pressed(egui::PointerButton::Extra2) || (i.modifiers.alt && i.key_pressed(egui::Key::ArrowRight)),
                i.key_pressed(egui::Key::F11),
            )
        });
        if space && !typing {
            self.toggle();
        }
        if escape && self.os_full {
            self.set_os_full(false);
        } else if escape && self.full {
            self.set_full(false);
        }
        if f11 {
            self.set_full(true);
            self.set_os_full(!self.os_full);
        }
        if back {
            self.back();
        }
        if fwd {
            self.forward();
        }
    }

    pub fn set_os_full(&mut self, on: bool) {
        if self.os_full != on {
            self.os_full = on;
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
        }
    }

    /// Wejście do widoku z tekstem i wyjście z niego, z animacją kształtu.
    pub fn set_full(&mut self, on: bool) {
        if self.full == on || self.reveal.busy() {
            return;
        }
        let ctx = self.ctx.clone();
        self.reveal.start(&ctx, on);
    }

    fn switch_full(&mut self, on: bool, revealed: bool) {
        self.full = on;
        if on {
            self.full_epoch += 1;
            self.full_leaving = None;
        } else {
            // z kształtem widok zmienia się od razu; bez zrzutu zostaje dawne wygaszanie
            self.full_leaving = (!revealed).then(|| self.ctx.input(|i| i.time));
            self.set_os_full(false);
        }
        if on && let Some(item) = self.now.item.clone() {
            self.need_lyrics(&item);
        }
    }
}

/// Ta sama zmiana co w backendzie, żeby kopia ustawień w interfejsie była od razu aktualna.
fn apply_setting(c: &mut Config, key: &str, value: &Value) {
    let flag = |d: bool| value.as_bool().unwrap_or(d);
    match key {
        "lang" => c.lang = value.as_str().unwrap_or("en").into(),
        "deviceName" => c.device_name = value.as_str().unwrap_or(&c.device_name).trim().into(),
        "autoplay" => c.autoplay = flag(true),
        "gapless" => c.gapless = flag(true),
        "eqOn" => c.eq_on = flag(false),
        "eqPreamp" => c.eq_preamp = value.as_f64().unwrap_or(0.0) as f32,
        "eqBands" => {
            c.eq_bands = value.as_array().map(|a| a.iter().map(|v| v.as_f64().unwrap_or(0.0) as f32).collect()).unwrap_or_default()
        }
        "eqPresets" => c.eq_presets = serde_json::from_value(value.clone()).unwrap_or_default(),
        "searches" => c.searches = serde_json::from_value(value.clone()).unwrap_or_default(),
        "theme" => c.theme = value.as_str().unwrap_or("dark").into(),
        "bitrate" => c.bitrate = value.as_u64().unwrap_or(320) as u16,
        "normalisation" => c.normalisation = flag(false),
        "pinned" => c.pinned = serde_json::from_value(value.clone()).unwrap_or_default(),
        "order" => c.order = serde_json::from_value(value.clone()).unwrap_or_default(),
        "sort" => c.sort = value.as_str().unwrap_or("custom").into(),
        "collapsed" => c.collapsed = flag(false),
        "winter" => c.winter = flag(false),
        "outputDevice" => c.output_device = value.as_str().unwrap_or_default().into(),
        "palette" => c.palette = crate::config::palette_name(value.as_str().unwrap_or("dynamic")).into(),
        "grain" => c.grain = value.as_f64().unwrap_or(0.1).clamp(0.0, 1.0) as f32,
        "blur" => c.blur = value.as_f64().unwrap_or(0.25).clamp(0.0, 1.0) as f32,
        "fps" => c.fps = value.as_u64().unwrap_or(60) as u16,
        "tray" => c.tray = flag(true),
        _ => {}
    }
}

/// Adresy `spotify:` w zapytaniu, z kodowaniem znaków.
pub fn url_list(uris: &[String]) -> String {
    url::form_urlencoded::byte_serialize(uris.join(",").as_bytes()).collect()
}

pub fn query(pairs: &[(&str, &str)]) -> String {
    let mut s = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        s.append_pair(k, v);
    }
    s.finish()
}

fn storage_cleanup() {
    std::thread::spawn(|| {
        crate::storage::remove_old_webview();
        crate::storage::trim_art();
    });
}

impl eframe::App for Gui {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.pump();
        playback::tick(self);
        self.flush_likes();
        self.sync_media();
        self.refresh_palette();
        if self.update.checked.is_some_and(|t| t.elapsed() > Duration::from_secs(6 * 3600)) {
            self.check_update();
        }
        // zamknięcie okna: najpierw je chowamy, a odtwarzacz zatrzymuje się już bez widocznego okna
        if ctx.input(|i| i.viewport().close_requested()) {
            // ekran logowania zamyka się zwyczajnie: nie ma czego grać w tle
            if self.config.tray && !self.quitting && matches!(self.screen, Screen::Main) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        self.shortcuts(ctx);
        devtest::tick(self, ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        crate::handcursor::clear();
        let ctx = ui.ctx().clone();
        if let Some((on, revealed)) = self.reveal.poll(&ctx) {
            self.switch_full(on, revealed);
        }
        self.draw(ui);
        self.reveal.paint(&ctx);
        grain(ui.ctx(), self.config.grain);
    }

    /// Okno jest przezroczyste: przez tła o obniżonym kryciu widać akryl Windows (rozmyty pulpit).
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        devtest::inject(self, raw_input);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        crate::tray::set_enabled(false);
        self.app.flush();
        let app = self.app.clone();
        let _ = self.rt.block_on(async move {
            tokio::time::timeout(Duration::from_secs(5), async {
                app.stop_player().await;
            })
            .await
        });
    }
}

fn lerp_palette(a: &Palette, b: &Palette, k: f32) -> Palette {
    let m = |x: egui::Color32, y: egui::Color32| widgets::lerp_color(x, y, k);
    Palette {
        dark: b.dark,
        bg: m(a.bg, b.bg),
        side: m(a.side, b.side),
        card: m(a.card, b.card),
        card2: m(a.card2, b.card2),
        hover: m(a.hover, b.hover),
        line: m(a.line, b.line),
        line2: m(a.line2, b.line2),
        text: m(a.text, b.text),
        muted: m(a.muted, b.muted),
        faint: m(a.faint, b.faint),
        accent: m(a.accent, b.accent),
        accent_h: m(a.accent_h, b.accent_h),
        accent_soft: m(a.accent_soft, b.accent_soft),
        on_accent: m(a.on_accent, b.on_accent),
        err: m(a.err, b.err),
        pane: m(a.pane, b.pane),
        sc: m(a.sc, b.sc),
        on_sc: m(a.on_sc, b.on_sc),
    }
}


/// Animacja panelu bocznego: otwieranie sprężyste (z odbiciem). Zamykanie nie może przelecieć
/// poniżej zera (szerokość nie jest ujemna), więc trwa dłużej i jedzie łagodnie do końca,
/// żeby tempo wyglądało tak samo jak przy otwieraniu.
fn panel_anim(ctx: &egui::Context, id: &str, open: bool, _secs: f32) -> f32 {
    let t = ctx.animate_bool_with_time(egui::Id::unique(id), open, if open { 0.55 } else { 0.4 });
    // zamykanie: szybki lot i miękkie wyhamowanie (jak pierwsza część otwierania, bez odbicia poniżej zera)
    if open { widgets::float(t) } else { t * t * t }
}

/// Ziarno jak w motywach Zena: drobny szum na całym oknie (suwak 0–100 % → siła 25–100 %).
fn grain(ctx: &egui::Context, amount: f32) {
    const SIZE: usize = 256;
    let id = egui::Id::unique("grain-texture");
    let tex = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)).unwrap_or_else(|| {
        let mut px = Vec::with_capacity(SIZE * SIZE);
        let mut seed: u32 = 0x9e37_79b9;
        for _ in 0..SIZE * SIZE {
            // xorshift: jasne i ciemne kropki o losowej sile, średnio nie zmieniają jasności
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let a = (seed & 0xff) as u8;
            let v = if seed & 0x100 == 0 { 255 } else { 0 };
            px.push(egui::Color32::from_rgba_unmultiplied(v, v, v, a));
        }
        let image = egui::ColorImage::new([SIZE, SIZE], px);
        let opts = egui::TextureOptions { wrap_mode: egui::TextureWrapMode::Repeat, ..egui::TextureOptions::NEAREST };
        let t = ctx.load_texture("grain", image, opts);
        ctx.data_mut(|d| d.insert_temp(id, t.clone()));
        t
    });
    // 0 % wyłącza ziarno całkiem
    let strength = amount.clamp(0.0, 1.0);
    if strength < 0.005 {
        return;
    }
    let screen = ctx.content_rect();
    let ppp = ctx.pixels_per_point();
    let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(screen.width() * ppp / SIZE as f32, screen.height() * ppp / SIZE as f32));
    let layer = egui::LayerId::new(egui::Order::Debug, egui::Id::unique("grain"));
    // prostokąt z teksturą i rogami okna: na Linuksie ziarno nie wychodzi poza zaokrąglone rogi
    let shape = egui::epaint::RectShape::filled(screen, CornerRadius::ZERO, egui::Color32::from_white_alpha((strength * 0.13 * 255.0) as u8))
        .with_texture(tex.id(), uv);
    ctx.layer_painter(layer).add(shape);
}
