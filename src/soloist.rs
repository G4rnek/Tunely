//! Drugi silnik odtwarzania: Spotify Soloist, oficjalny odtwarzacz Spotify bez okna.
//!
//! Dla kont, którym Spotify odmawia kluczy do dźwięku we wbudowanym odtwarzaczu. Dźwięk gra osobny
//! program, a my sterujemy nim przez lokalny WebSocket. Programu nie dołączamy do Tunely (warunki
//! Spotify): pobiera go użytkownik jednym przyciskiem prosto ze Spotify i podaje własny klucz.

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

pub const KEY_PAGE: &str = "https://developer.spotify.com/dashboard/soloist";
const URL: &str = "https://soloist-builds.spotifycdn.com/soloist_release_windows_x86_64.zip";
const EXE: &str = "soloist.exe";
const MAX_SIZE: u64 = 300 << 20;
/// Kod wyjścia Soloista: wersja wygasła (każda działa 90 dni od wydania).
const EXPIRED: i32 = 10;

fn root() -> PathBuf {
    crate::config::data_dir().join("soloist")
}

fn exe() -> PathBuf {
    root().join("bin").join(EXE)
}

fn data() -> PathBuf {
    root().join("data")
}

pub fn installed() -> bool {
    exe().is_file()
}

/// Nazwa w Spotify Connect; musi się różnić od wbudowanego odtwarzacza, który zostaje do czytania biblioteki.
pub fn device_name(name: &str) -> String {
    format!("{name} Soloist")
}

fn quiet(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut c = Command::new(program);
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

// ── instalacja ──

/// Pobiera program ze Spotify i podmienia poprzedni. Silnik musi być zatrzymany.
pub async fn download(http: &reqwest::Client, progress: impl Fn(u64)) -> Result<(), String> {
    let (dir, fresh) = (root(), root().join("new"));
    let archive = dir.join("download.tmp");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let result = fetch(http, &archive, progress).await;
    let result = match result {
        Ok(()) => {
            let (archive, fresh) = (archive.clone(), fresh.clone());
            tokio::task::spawn_blocking(move || unpack(&archive, &fresh)).await.map_err(|e| e.to_string())?
        }
        Err(e) => Err(e),
    };
    let _ = std::fs::remove_file(&archive);
    let _ = std::fs::remove_dir_all(&fresh);
    result
}

async fn fetch(http: &reqwest::Client, path: &Path, progress: impl Fn(u64)) -> Result<(), String> {
    use std::io::Write;
    let failed = |e: reqwest::Error| format!("Could not download Soloist: {e}");
    let mut response = http
        .get(URL)
        .timeout(Duration::from_secs(600))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(failed)?;
    let size = response.content_length().unwrap_or(0);
    let mut file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let (mut got, mut shown) = (0u64, 0u64);
    while let Some(chunk) = response.chunk().await.map_err(failed)? {
        got += chunk.len() as u64;
        if got > MAX_SIZE {
            return Err("Could not download Soloist: the file is too large".into());
        }
        file.write_all(&chunk).map_err(|e| e.to_string())?;
        if let Some(percent) = (got * 100).checked_div(size)
            && percent != shown
        {
            shown = percent;
            progress(percent.min(100));
        }
    }
    if size > 0 && got != size {
        return Err("Could not download Soloist: the file is incomplete".into());
    }
    Ok(())
}

fn unpack(archive: &Path, fresh: &Path) -> Result<(), String> {
    let _ = std::fs::remove_dir_all(fresh);
    std::fs::create_dir_all(fresh).map_err(|e| e.to_string())?;
    // tar z Windows (od 10) rozpakowuje też ZIP; pełna ścieżka, żeby nie trafić na inny program
    let tar = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into())).join("System32").join("tar.exe");
    let done = quiet(tar).arg("-xf").arg(archive).arg("-C").arg(fresh).output().map_err(|e| format!("Could not unpack Soloist: {e}"))?;
    if !done.status.success() {
        return Err(format!("Could not unpack Soloist: {}", String::from_utf8_lossy(&done.stderr).trim()));
    }
    let found = find(fresh, 3).ok_or("Could not unpack Soloist: the program is missing")?;
    let bin = root().join("bin");
    if bin.exists() {
        std::fs::remove_dir_all(&bin).map_err(|e| format!("Could not replace Soloist: {e}"))?;
    }
    let folder = found.parent().unwrap_or(fresh);
    std::fs::rename(folder, &bin).map_err(|e| format!("Could not replace Soloist: {e}"))
}

/// Program bywa w podfolderze archiwum.
fn find(dir: &Path, depth: u8) -> Option<PathBuf> {
    let direct = dir.join(EXE);
    if direct.is_file() {
        return Some(direct);
    }
    if depth == 0 {
        return None;
    }
    std::fs::read_dir(dir).ok()?.flatten().filter(|e| e.path().is_dir()).find_map(|e| find(&e.path(), depth - 1))
}

pub fn valid_key(key: &str) -> bool {
    (1..=4096).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_graphic())
}

/// Klucz zapisuje sam Soloist. Podajemy go przez wejście programu, a nie w poleceniu,
/// więc nie widać go na liście procesów.
pub fn save_key(key: &str) -> Result<(), String> {
    use std::io::Write;
    std::fs::create_dir_all(data()).map_err(|e| e.to_string())?;
    let mut child = quiet(exe())
        .arg("setup-api-key")
        .arg("-D")
        .arg(data())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Could not start Soloist: {e}"))?;
    if let Some(mut input) = child.stdin.take() {
        let _ = writeln!(input, "{key}");
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if status.code() == Some(EXPIRED) {
        return Err(expired());
    }
    if status.success() { Ok(()) } else { Err("Soloist did not accept the key.".into()) }
}

fn expired() -> String {
    "This Soloist version has expired. Download it again in Settings.".into()
}

// ── działający program ──

/// Zamyka Soloista razem z Tunely, także po awarii.
fn tie(child: &Child) {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::JobObjects::*;
    static JOB: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    // SAFETY: wywołania systemowe na własnych uchwytach; uchwyt grupy żyje do końca programu
    unsafe {
        let job = *JOB.get_or_init(|| {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            job as usize
        });
        AssignProcessToJobObject(job as _, child.as_raw_handle() as _);
    }
}

/// Proces, który nie przeżyje swojego uchwytu.
struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub struct Engine {
    tx: mpsc::UnboundedSender<Value>,
    logged_in: Arc<Mutex<bool>>,
    task: tokio::task::JoinHandle<()>,
    /// Ustawienia, z którymi wystartował; po ich zmianie trzeba go uruchomić ponownie.
    pub launch: (String, bool),
    /// Fale i tło w rytm muzyki; żyje tak długo jak silnik.
    _ear: crate::output::Listener,
}

impl Engine {
    pub fn alive(&self) -> bool {
        !self.task.is_finished()
    }

    pub fn logged_in(&self) -> bool {
        *self.logged_in.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn send(&self, commands: Vec<Value>) -> Result<(), String> {
        for c in commands {
            self.tx.send(c).map_err(|_| "Soloist is not running.".to_string())?;
        }
        Ok(())
    }

    pub async fn stop(self) {
        drop(self.tx);
        let _ = tokio::time::timeout(Duration::from_secs(4), self.task).await;
    }
}

/// Co silnik mówi aplikacji.
pub enum Note {
    /// Zdarzenie w kształcie wbudowanego odtwarzacza (`state`, `uri`, `position`).
    Player(Value),
    LoggedIn(bool),
    Error(String),
    /// Program skończył pracę bez naszego udziału.
    Ended(String),
}

/// Ostatni wiersz dziennika programu: jedyne wyjaśnienie, gdy nie wystartuje.
fn last_line(log: &Path) -> String {
    let bytes = std::fs::read(log).unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes);
    text.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default().chars().take(200).collect()
}

fn why(code: Option<i32>, log: &Path) -> String {
    if code == Some(EXPIRED) {
        return expired();
    }
    format!("Soloist stopped: {}", last_line(log))
}

pub async fn start(name: String, normalisation: bool, volume: u8, note: impl Fn(Note) + Send + 'static) -> Result<Engine, String> {
    let (dir, log) = (data(), root().join("output.log"));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // port po poprzednim, zabitym procesie wskazywałby donikąd
    let port_file = dir.join("ws.port");
    let _ = std::fs::remove_file(&port_file);
    let out = std::fs::File::create(&log).map_err(|e| e.to_string())?;
    let err = out.try_clone().map_err(|e| e.to_string())?;
    let child = quiet(exe())
        .arg("-n")
        .arg(device_name(&name))
        .arg("-D")
        .arg(&dir)
        .arg("-C")
        .arg(root().join("cache"))
        .args(["-z", "1024", "--ws", "127.0.0.1:0", "--verbose", "-i", &volume.min(100).to_string()])
        .args(["--volume-normalization", if normalisation { "normal" } else { "off" }])
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err)
        .spawn()
        .map_err(|e| format!("Could not start Soloist: {e}"))?;
    tie(&child);
    let mut process = Process(child);

    let mut socket = None;
    for _ in 0..75 {
        tokio::time::sleep(Duration::from_millis(200)).await;
        if let Ok(Some(status)) = process.0.try_wait() {
            return Err(why(status.code(), &log));
        }
        let Some(port) = std::fs::read_to_string(&port_file).ok().and_then(|t| t.trim().parse::<u16>().ok()) else { continue };
        if let Ok((ws, _)) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}")).await {
            socket = Some(ws);
            break;
        }
    }
    let mut socket = socket.ok_or("Soloist did not respond within 15 s.")?;

    let (tx, mut rx) = mpsc::unbounded_channel::<Value>();
    let logged_in = Arc::new(Mutex::new(false));
    let shared = logged_in.clone();
    let task = tokio::spawn(async move {
        let mut player = Track::default();
        let mut told = false;
        // po sparowaniu program nie musi sam zgłosić zalogowania, więc do tego czasu dopytujemy
        let mut ask = tokio::time::interval(Duration::from_secs(2));
        loop {
            tokio::select! {
                _ = ask.tick() => {
                    if !*shared.lock().unwrap_or_else(|e| e.into_inner())
                        && socket.send(Message::text(json!({ "type": "command", "command": "get_auth_state" }).to_string())).await.is_err()
                    {
                        break;
                    }
                }
                message = socket.next() => {
                    let text = match message {
                        Some(Ok(Message::Text(text))) => text,
                        Some(Ok(_)) => continue,
                        _ => break,
                    };
                    let Ok(event) = serde_json::from_str::<Value>(text.as_str()) else { continue };
                    match event["type"].as_str().unwrap_or_default() {
                        "auth_state" => {
                            let on = event["logged_in"] == true;
                            let before = std::mem::replace(&mut *shared.lock().unwrap_or_else(|e| e.into_inner()), on);
                            // odpowiedzi na dopytywanie nie zmieniają nic, dopóki stan jest ten sam
                            if before != on || !told {
                                told = true;
                                note(Note::LoggedIn(on));
                            }
                        }
                        "error" => note(Note::Error(format!("Soloist: {}", event["message"].as_str().unwrap_or_default()))),
                        _ => {}
                    }
                    if let Some(state) = player.apply(&event, epoch_ms()) {
                        note(Note::Player(state));
                    }
                }
                command = rx.recv() => match command {
                    Some(c) => if socket.send(Message::text(c.to_string())).await.is_err() { break },
                    // zatrzymaliśmy go sami: `process` zamknie program
                    None => return,
                }
            }
        }
        let mut code = None;
        for _ in 0..10 {
            if let Ok(Some(status)) = process.0.try_wait() {
                code = status.code();
                break;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        note(Note::Ended(why(code, &log)));
    });
    Ok(Engine {
        tx,
        logged_in,
        task,
        launch: (name, normalisation),
        _ear: crate::output::Listener::start(),
    })
}

fn epoch_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

// ── tłumaczenie protokołu ──

/// Co gra w Soloiście, złożone z kolejnych zdarzeń.
#[derive(Default)]
struct Track {
    uri: String,
    status: String,
    active: bool,
    /// pozycja w ms, kiedy zmierzona (epoka, ms) i tempo upływu
    at: (i64, i64, f64),
}

impl Track {
    /// Uwzględnia zdarzenie i zwraca stan w kształcie wbudowanego odtwarzacza.
    fn apply(&mut self, e: &Value, now: i64) -> Option<Value> {
        let place = |p: &Value| (p["position_ms"].as_i64().unwrap_or(0), p["timestamp_ms"].as_i64().unwrap_or(now), p["speed"].as_f64().unwrap_or(0.0));
        match e["type"].as_str()? {
            "playback_state" => {
                self.uri = e["item"]["uri"].as_str().unwrap_or_default().into();
                self.status = e["status"].as_str().unwrap_or_default().into();
                self.active = e["is_active"] == true;
                self.at = place(&e["position"]);
            }
            "track_changed" => {
                self.uri = e["item"]["uri"].as_str().unwrap_or_default().into();
                self.at = (0, now, if self.status == "playing" { 1.0 } else { 0.0 });
            }
            "playback_changed" => {
                self.status = e["status"].as_str().unwrap_or_default().into();
                self.at = (self.position(now), now, if self.status == "playing" { 1.0 } else { 0.0 });
            }
            "position_sync" => self.at = place(&e["position"]),
            "device_changed" => {
                self.active = e["is_active"] == true;
                return None;
            }
            _ => return None,
        }
        // gdy gra inne urządzenie, stan przychodzi ze Spotify Connect
        let known = self.uri.starts_with("spotify:track:") || self.uri.starts_with("spotify:episode:");
        if !self.active || !known {
            return None;
        }
        let state = match self.status.as_str() {
            "playing" => "playing",
            "buffering" => "loading",
            _ => "paused",
        };
        Some(json!({ "state": state, "uri": self.uri, "position": self.position(now) }))
    }

    fn position(&self, now: i64) -> i64 {
        let (ms, stamp, speed) = self.at;
        (ms + ((now - stamp).clamp(0, 600_000) as f64 * speed) as i64).max(0)
    }
}

/// Polecenie interfejsu jako polecenia Soloista (wczytywanie muzyki idzie przez Web API).
pub fn commands(args: &Value) -> Result<Vec<Value>, String> {
    let simple = |name: &str| json!({ "type": "command", "command": name });
    let with = |name: &str, key: &str, value: Value| json!({ "type": "command", "command": name, key: value });
    Ok(match args["action"].as_str().unwrap_or_default() {
        "play" => vec![simple("play")],
        "pause" => vec![simple("pause")],
        "next" => vec![simple("skip_next")],
        "prev" => vec![simple("skip_prev")],
        "seek" => vec![with("seek", "position_ms", json!(args["position"].as_u64().unwrap_or(0)))],
        "shuffle" => vec![with("set_shuffle", "enabled", json!(args["on"] == true))],
        "volume" => vec![with("set_volume", "volume", json!(args["percent"].as_u64().unwrap_or(0).min(100)))],
        "queue" => vec![with("add_to_queue", "uri", args["uri"].clone())],
        "repeat" => {
            let (context, track) = ("set_repeat_context", "set_repeat_track");
            match args["mode"].as_str().unwrap_or("off") {
                "track" => vec![with(context, "enabled", json!(false)), with(track, "enabled", json!(true))],
                "context" => vec![with(track, "enabled", json!(false)), with(context, "enabled", json!(true))],
                _ => vec![with(track, "enabled", json!(false)), with(context, "enabled", json!(false))],
            }
        }
        other => return Err(format!("Unknown action: {other}")),
    })
}

/// Treść żądania Web API, które wczytuje muzykę na urządzeniu Soloista.
pub fn load_body(args: &Value) -> Result<Value, String> {
    let mut body = json!({ "position_ms": args["position"].as_u64().unwrap_or(0) });
    if let Some(context) = args["context"].as_str() {
        body["context_uri"] = json!(context);
        if let Some(track) = args["track"].as_str() {
            body["offset"] = json!({ "uri": track });
        }
        return Ok(body);
    }
    let uris: Vec<&str> = args["uris"].as_array().into_iter().flatten().filter_map(Value::as_str).take(200).collect();
    if uris.is_empty() {
        return Err("Nothing to play".into());
    }
    body["uris"] = json!(uris);
    Ok(body)
}

/// Stan Connect widziany z komputera, na którym gra Soloist: to on jest „tym komputerem”,
/// a wbudowany odtwarzacz znika z listy. Zwraca też identyfikator Soloista.
pub fn adapt(mut state: Value, name: &str, own_id: &str) -> (Value, Option<String>) {
    let mine = |d: &Value| d["name"] == name;
    let mut id = None;
    if let Some(devices) = state["devices"].as_array_mut() {
        devices.retain(|d| d["id"] != own_id || d["is_active"] == true);
        for d in devices {
            d["is_local"] = json!(mine(d));
            if mine(d) {
                id = d["id"].as_str().map(str::to_string);
            }
        }
    }
    if state["device"].is_object() {
        let local = mine(&state["device"]);
        state["device"]["is_local"] = json!(local);
    }
    (state, id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(status: &str, active: bool) -> Value {
        json!({ "type": "playback_state", "status": status, "is_active": active, "item": { "uri": "spotify:track:a" },
            "position": { "position_ms": 1000, "timestamp_ms": 5000, "speed": 1.0 } })
    }

    #[test]
    fn events_look_like_the_built_in_player() {
        let mut t = Track::default();
        assert_eq!(t.apply(&state("playing", true), 5500), Some(json!({ "state": "playing", "uri": "spotify:track:a", "position": 1500 })));
        assert_eq!(t.apply(&json!({ "type": "playback_changed", "status": "paused" }), 6000), Some(json!({ "state": "paused", "uri": "spotify:track:a", "position": 2000 })));
        // na pauzie czas stoi
        assert_eq!(t.position(9000), 2000);
        assert_eq!(t.apply(&json!({ "type": "track_changed", "item": { "uri": "spotify:track:b" } }), 9000).unwrap()["position"], 0);
    }

    #[test]
    fn another_active_device_is_left_alone() {
        assert_eq!(Track::default().apply(&state("playing", false), 5000), None);
    }

    #[test]
    fn repeat_modes_use_two_switches() {
        let c = commands(&json!({ "action": "repeat", "mode": "context" })).unwrap();
        assert_eq!((c[0]["command"].as_str(), &c[0]["enabled"]), (Some("set_repeat_track"), &json!(false)));
        assert_eq!((c[1]["command"].as_str(), &c[1]["enabled"]), (Some("set_repeat_context"), &json!(true)));
        assert!(commands(&json!({ "action": "load" })).is_err());
    }

    #[test]
    fn soloist_becomes_this_computer() {
        let raw = json!({
            "devices": [{ "id": "own", "name": "Tunely", "is_active": false, "is_local": true }, { "id": "s", "name": "Tunely Soloist", "is_active": true, "is_local": false }],
            "device": { "id": "s", "name": "Tunely Soloist", "is_local": false },
        });
        let (seen, id) = adapt(raw, "Tunely Soloist", "own");
        assert_eq!(id.as_deref(), Some("s"));
        assert_eq!(seen["devices"].as_array().unwrap().len(), 1);
        assert_eq!(seen["device"]["is_local"], true);
        // bez aktywnego urządzenia nie wymyślamy go
        assert!(adapt(json!({ "devices": [], "device": null }), "x", "own").0["device"].is_null());
    }

    #[test]
    fn keys_with_spaces_are_refused() {
        assert!(valid_key("abc-123"));
        assert!(!valid_key("abc 123") && !valid_key(""));
    }
}
