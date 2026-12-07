//! Aktualizacja aplikacji z wydań na GitHubie.
//!
//! Wersję, rozmiar i sumę SHA-256 bierzemy z odpowiedzi API, ale adres pobierania budujemy sami,
//! więc plik zawsze pochodzi z wydań tego repozytorium. Pobrany plik musi się zgadzać z sumą
//! podaną przez GitHub, inaczej nie zostaje podmieniony.

use crate::bus::{Bus, Event};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

const REPO: &str = "G4rnek/Tunely";
#[cfg(windows)]
const ASSET: &str = "Tunely.exe";
/// Linux: jeden plik wykonywalny x86_64 w wydaniu.
#[cfg(not(windows))]
const ASSET: &str = "Tunely-linux-x86_64";
const MAX_SIZE: u64 = 300 << 20;

pub struct Release {
    version: (u64, u64, u64),
    tag: String,
    size: u64,
    sha256: String,
}

fn parse(text: &str) -> Option<(u64, u64, u64)> {
    let mut parts = text.trim_start_matches(['v', 'V']).split('.');
    let mut next = || parts.next().map(|p| p.parse::<u64>().ok()).unwrap_or(Some(0));
    Some((next()?, next()?, next()?))
}

fn current() -> (u64, u64, u64) {
    parse(env!("CARGO_PKG_VERSION")).unwrap_or_default()
}

fn show(v: (u64, u64, u64)) -> String {
    format!("{}.{}.{}", v.0, v.1, v.2)
}

async fn fetch(http: &reqwest::Client) -> Result<Release, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let response = http
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Cannot check for updates: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("Cannot check for updates: {}", response.status()));
    }
    let json: Value = response.json().await.map_err(|e| e.to_string())?;
    let tag = json["tag_name"].as_str().unwrap_or_default().to_string();
    let version = parse(&tag).ok_or("Cannot check for updates: bad version")?;
    let asset = json["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|a| a["name"] == ASSET);
    let (size, sha256) = asset.map_or((0, String::new()), |a| {
        (
            a["size"].as_u64().unwrap_or(0),
            a["digest"]
                .as_str()
                .and_then(|d| d.strip_prefix("sha256:"))
                .unwrap_or_default()
                .to_string(),
        )
    });
    Ok(Release { version, tag, size, sha256 })
}

pub async fn check(http: &reqwest::Client) -> Result<Value, String> {
    let latest = fetch(http).await?;
    Ok(json!({
        "current": show(current()),
        "latest": show(latest.version),
        "newer": latest.version > current(),
    }))
}

fn exe() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|e| e.to_string())
}

/// Sprząta po poprzedniej aktualizacji.
pub fn cleanup() {
    if let Ok(exe) = exe() {
        let _ = std::fs::remove_file(exe.with_extension("old"));
        let _ = std::fs::remove_file(exe.with_extension("new"));
    }
}

/// Pobiera nową wersję obok obecnej, sprawdza ją, podmienia plik i uruchamia aplikację ponownie.
/// Zwraca `Ok`, gdy nowy proces jest już zaplanowany i aplikacja może się zamknąć.
pub async fn install(http: &reqwest::Client, ui: &Bus) -> Result<(), String> {
    let release = fetch(http).await?;
    if release.version <= current() {
        return Err("You have the latest version".into());
    }
    if release.sha256.len() != 64 || release.size == 0 || release.size > MAX_SIZE {
        return Err("This release has no verifiable file".into());
    }
    let exe = exe()?;
    let new = exe.with_extension("new");
    let old = exe.with_extension("old");
    let url = format!(
        "https://github.com/{REPO}/releases/download/{}/{ASSET}",
        release.tag
    );
    let progress = |percent: u64| ui.send(Event::Update(percent));
    let result = download(http, &url, &new, &release, &progress).await;
    if let Err(e) = result {
        let _ = std::fs::remove_file(&new);
        return Err(e);
    }
    // działającego pliku nie da się nadpisać, ale można go przemianować
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&exe, &old).map_err(|e| format!("Cannot replace the app: {e}"))?;
    if let Err(e) = std::fs::rename(&new, &exe) {
        let _ = std::fs::rename(&old, &exe);
        return Err(format!("Cannot replace the app: {e}"));
    }
    if let Err(e) = relaunch(&exe) {
        // nowa wersja nie wystartowała: wracamy do starej, żeby nie zostać bez działającego programu
        let _ = std::fs::rename(&exe, &new);
        let _ = std::fs::rename(&old, &exe);
        return Err(e);
    }
    Ok(())
}

async fn download(
    http: &reqwest::Client,
    url: &str,
    path: &PathBuf,
    release: &Release,
    progress: &(dyn Fn(u64) + Sync),
) -> Result<(), String> {
    use std::io::Write;
    let mut response = http
        .get(url)
        .timeout(std::time::Duration::from_secs(600))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Download failed: {e}"))?;
    let mut file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut hash = Sha256::new();
    let (mut got, mut shown) = (0u64, 0u64);
    while let Some(chunk) = response.chunk().await.map_err(|e| format!("Download failed: {e}"))? {
        got += chunk.len() as u64;
        if got > release.size {
            return Err("The downloaded file is larger than expected".into());
        }
        hash.update(&chunk);
        file.write_all(&chunk).map_err(|e| e.to_string())?;
        let percent = got * 100 / release.size;
        if percent != shown {
            shown = percent;
            progress(percent);
        }
    }
    drop(file);
    let sum: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if got != release.size || !sum.eq_ignore_ascii_case(&release.sha256) {
        return Err("The downloaded file failed verification".into());
    }
    let mut head = [0u8; 4];
    std::io::Read::read_exact(&mut std::fs::File::open(path).map_err(|e| e.to_string())?, &mut head)
        .map_err(|e| e.to_string())?;
    #[cfg(windows)]
    if &head[..2] != b"MZ" {
        return Err("The downloaded file is not a Windows program".into());
    }
    #[cfg(not(windows))]
    {
        if &head != b"\x7fELF" {
            return Err("The downloaded file is not a Linux program".into());
        }
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Uruchamia nową wersję od razu. Dostaje numer tego procesu i czeka, aż się zamknie
/// (zob. `instance::wait_for_previous`), więc nie ma zgadywania, ile sekund odczekać.
fn relaunch(exe: &PathBuf) -> Result<(), String> {
    std::process::Command::new(exe)
        .arg(format!("{}{}", crate::instance::AFTER_UPDATE, std::process::id()))
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Cannot start the new version: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_numerically() {
        assert_eq!(parse("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse("1.10"), Some((1, 10, 0)));
        assert!(parse("v1.10.0") > parse("v1.9.9"));
        assert_eq!(parse("nightly"), None);
    }
}