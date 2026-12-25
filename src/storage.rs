//! Pamięć playlist i historia odtwarzania na dysku.

use crate::config::data_dir;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const HISTORY_LIMIT: usize = 500;
static HISTORY_LOCK: Mutex<()> = Mutex::new(());

fn tracks_dir() -> PathBuf {
    data_dir().join("cache").join("tracks")
}

fn history_path() -> PathBuf {
    data_dir().join("history.json")
}

/// Okładki pobrane z i.scdn.co, po jednym pliku na adres.
pub fn art_dir() -> PathBuf {
    data_dir().join("cache").join("art")
}

fn audio_dir() -> PathBuf {
    data_dir().join("cache").join("audio")
}

fn remove_dir(path: &Path) -> Result<(), String> {
    match std::fs::remove_dir_all(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

pub fn clear_art() -> Result<(), String> {
    remove_dir(&art_dir())
}

/// Najwyżej tyle zajmują okładki na dysku.
const ART_LIMIT: u64 = 256 << 20;

/// Usuwa najdawniej pobrane okładki ponad limit (przy starcie aplikacji).
pub fn trim_art() {
    trim_dir(&art_dir(), ART_LIMIT);
}

fn trim_dir(dir: &Path, limit: u64) {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok().filter(|m| m.is_file())?;
            Some((meta.modified().ok()?, meta.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort();
    for (_, size, path) in files {
        if total <= limit {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total -= size;
        }
    }
}

/// Pamięć podręczna dźwięku. Czyszczona tylko przy zatrzymanym odtwarzaczu.
pub fn clear_audio() -> Result<(), String> {
    remove_dir(&audio_dir())
}

/// Starsze wersje trzymały przeglądarkę WebView2 w tym folderze; po przejściu na egui jest zbędna.
pub fn remove_old_webview() {
    let old = data_dir().join("WebView2");
    // remove_dir_all odmawia przy niektórych plikach WebView2 (błąd 4395); wtedy usuwamy plik po pliku
    if old.exists()
        && std::fs::remove_dir_all(&old).is_err()
        && let Err(e) = remove_tree(&old)
    {
        log::warn!("could not remove the old WebView2 folder: {e}");
    }
}

fn remove_tree(dir: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() && !kind.is_symlink() {
            remove_tree(&entry.path())?;
        } else if kind.is_dir() {
            std::fs::remove_dir(entry.path())?;
        } else {
            let path = entry.path();
            if let Ok(meta) = entry.metadata()
                && meta.permissions().readonly()
            {
                let mut perms = meta.permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                perms.set_readonly(false);
                let _ = std::fs::set_permissions(&path, perms);
            }
            std::fs::remove_file(path)?;
        }
    }
    std::fs::remove_dir(dir)
}

/// Klucz trafia do nazwy pliku, więc tylko litery i cyfry.
fn cache_file(key: &str) -> Result<PathBuf, String> {
    if key.is_empty() || key.len() > 64 || !key.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err("Invalid cache key".into());
    }
    Ok(tracks_dir().join(format!("{key}.json")))
}

pub fn write(path: &Path, value: &Value) -> Result<(), String> {
    let run = || -> std::io::Result<()> {
        std::fs::create_dir_all(path.parent().unwrap())?;
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec(value)?)?;
        std::fs::rename(&tmp, path)
    };
    run().map_err(|e| e.to_string())
}

fn read(path: &Path) -> Value {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null)
}

fn size(path: &Path) -> u64 {
    match std::fs::metadata(path) {
        Ok(m) if m.is_dir() => std::fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| size(&e.path()))
            .sum(),
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

pub fn cache_get(key: &str) -> Result<Value, String> {
    Ok(read(&cache_file(key)?))
}

/// Największa zapisywana lista (ok. 20 tys. utworów); większe po prostu nie trafiają na dysk.
const CACHE_LIMIT: usize = 16 << 20;

pub fn cache_put(key: &str, value: &Value) -> Result<(), String> {
    let path = cache_file(key)?;
    if value.to_string().len() > CACHE_LIMIT {
        return Ok(());
    }
    write(&path, value)
}

pub fn clear_tracks() -> Result<(), String> {
    remove_dir(&tracks_dir())
}

pub fn history() -> Value {
    match read(&history_path()) {
        Value::Array(items) => Value::Array(items),
        _ => json!([]),
    }
}

pub fn history_add(track: Value) -> Result<(), String> {
    let valid = track["uri"]
        .as_str()
        .is_some_and(|u| u.starts_with("spotify:"))
        && track.to_string().len() <= 8192;
    if !valid {
        return Ok(());
    }
    let _lock = HISTORY_LOCK.lock().unwrap();
    let mut items = history().as_array().cloned().unwrap_or_default();
    if items.first().is_some_and(|f| f["uri"] == track["uri"]) {
        return Ok(());
    }
    items.insert(0, track);
    items.truncate(HISTORY_LIMIT);
    write(&history_path(), &Value::Array(items))
}

pub fn clear_history() -> Result<(), String> {
    let _lock = HISTORY_LOCK.lock().unwrap();
    write(&history_path(), &json!([]))
}

fn last_path() -> PathBuf {
    data_dir().join("last.json")
}

/// Ostatnio grany utwór, żeby dało się do niego wrócić po ponownym uruchomieniu.
pub fn last_get() -> Value {
    read(&last_path())
}

pub fn last_set(value: &Value) -> Result<(), String> {
    if value.to_string().len() > 16 * 1024 {
        return Ok(());
    }
    write(&last_path(), value)
}

fn limit_path() -> PathBuf {
    data_dir().join("ratelimit.json")
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Zapamiętuje, do kiedy Spotify kazało czekać.
pub fn block_for(seconds: u64) {
    let _ = write(&limit_path(), &json!(now() + seconds));
}

pub fn blocked_for() -> u64 {
    read(&limit_path())
        .as_u64()
        .map_or(0, |until| until.saturating_sub(now()))
}

pub fn sizes() -> Value {
    json!({
        "tracks": size(&tracks_dir()),
        "history": size(&history_path()),
        "art": size(&art_dir()),
        "audio": size(&audio_dir()),
        "tracksPath": tracks_dir(),
        "historyPath": history_path(),
        "artPath": art_dir(),
        "audioPath": audio_dir(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oldest_files_go_first_when_over_the_limit() {
        let dir = std::env::temp_dir().join(format!("tunely-trim-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["old", "new"] {
            std::fs::write(dir.join(name), [0u8; 10]).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        trim_dir(&dir, 15);
        assert!(!dir.join("old").exists());
        assert!(dir.join("new").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cache_key_cannot_leave_the_folder() {
        assert!(cache_file("37i9dQZF1DXcBWIGoYBM5M").is_ok());
        for bad in ["", "..", "a/b", "a\\b", "c:x"] {
            assert!(cache_file(bad).is_err(), "{bad}");
        }
    }
}
