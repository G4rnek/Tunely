//! Backend: polecenia wywoływane z interfejsu. Interfejs wywołuje `run` w tle (tokio)
//! i dostaje odpowiedź w kształcie Web API, niezależnie od tego, skąd pochodzą dane.

use crate::auth::{self, Auth, PLAYER, PLAYER_CLIENT_ID, WEB};
use crate::bus::{Bus, Event};
use crate::config::{Config, Preset, valid_client_id};
use crate::{api, eq, output, player, session_reads, startup, storage, update};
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

    /// Zapisuje odłożone zmiany (wywoływane też przy zamykaniu).
    pub fn flush(&self) {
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
                // w trakcie łączenia odtwarzacz i tak dostanie głośność z ustawień
                if let Ok(slot) = self.player.try_lock()
                    && let Some(running) = &slot.running
                {
                    running.set_volume(percent);
                }
                self.save_soon(|c| c.volume = percent);
                Ok(Value::Null)
            }
            "local" => {
                let mut slot = self.player.lock().await;
                match &slot.running {
                    Some(running) if running.alive() => running.command(&args).map(|()| Value::Null),
                    Some(_) => {
                        // zawieszony odtwarzacz zamykamy; interfejs uruchomi go od nowa
                        slot.generation += 1;
                        slot.running = None;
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
                    "Tunely {}\nWindows build: {}\nAccount type: {account}\nPlayer alive: {alive}\nBitrate: {}  Normalisation: {}  EQ: {}  Output: {}\nBlocked by rate limit for: {} s\n\nLog:\n{}",
                    env!("CARGO_PKG_VERSION"),
                    std::env::var("OS").unwrap_or_default(),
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
            "playerStop" => {
                self.stop_player().await;
                Ok(Value::Null)
            }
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
                    "palette" => c.palette = value.as_str().unwrap_or("dynamic").chars().take(20).collect(),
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
                    "adaptive" => c.adaptive = value.as_bool().unwrap_or(true),
                    "outputDevice" => {
                        c.output_device = value.as_str().unwrap_or_default().chars().take(200).collect()
                    }
                    "grid" => c.grid = value.as_bool().unwrap_or(false),
                    "grain" => c.grain = value.as_f64().unwrap_or(0.1).clamp(0.0, 1.0) as f32,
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
        for _ in 0..50 {
            if let Some(session) = self.session_now().await {
                return Some(session);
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
            ["artists", id] => {
                let mut artist = session_reads::artist(&session, id).await;
                if let Ok(value) = artist.as_mut()
                    && let Some(stats) = session_reads::artist_stats(&session, &self.http, id).await
                {
                    if let Some(n) = stats["monthly_listeners"].as_u64() {
                        value["monthly_listeners"] = json!(n);
                    }
                    if let Some(n) = stats["followers"].as_u64() {
                        value["followers"] = json!({ "total": n });
                    }
                }
                artist
            }
            ["artists", id, "top-tracks"] => {
                let mut top = session_reads::artist_top_tracks(&session, id).await;
                // liczba odtworzeń każdego utworu (z tego samego zapytania co słuchacze)
                if let Ok(value) = top.as_mut()
                    && let Some(stats) = session_reads::artist_stats(&session, &self.http, id).await
                    && let Some(tracks) = value["tracks"].as_array_mut()
                {
                    for track in tracks {
                        let uri = track["uri"].as_str().unwrap_or_default().to_string();
                        if let Some(n) = stats["playcounts"][&uri].as_u64() {
                            track["playcount"] = json!(n);
                        }
                    }
                }
                top
            }
            ["artists", id, "albums"] => session_reads::artist_albums(&session, id, offset, limit.min(50)).await,
            _ => return None,
        })
    }

    pub async fn stop_player(&self) {
        let mut slot = self.player.lock().await;
        slot.generation += 1;
        if let Some(running) = slot.running.take() {
            running.stop().await;
        }
    }

    async fn start_player(self: Arc<Self>) -> Result<(), String> {
        let mut slot = self.player.lock().await;
        slot.generation += 1;
        let generation = slot.generation;
        // stary odtwarzacz musi zdążyć się wyrejestrować, inaczej Spotify gubi urządzenie
        if let Some(running) = slot.running.take() {
            running.stop().await;
        }
        let token = self.player_auth.token(&self.http, PLAYER_CLIENT_ID).await?;
        let bus = self.bus.clone();
        let on_event = move |state: Value| bus.send(Event::Player(state));
        let bus = self.bus.clone();
        let on_connect = move |state: Value| bus.send(Event::Connect(state));
        let config = self.config();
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
                app.bus.send(Event::PlayerStopped);
            }
        });
        Ok(())
    }
}
