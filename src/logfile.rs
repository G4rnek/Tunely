//! Ostrzeżenia i błędy (głównie z librespot) trafiają do `%LOCALAPPDATA%\Tunely\tunely.log`,
//! żeby dało się sprawdzić, dlaczego coś nie gra. Tokenów tam nie zapisujemy.

use crate::config::data_dir;
use log::{LevelFilter, Log, Metadata, Record};
use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const LIMIT: u64 = 512 * 1024;

struct Logger(Mutex<File>);

/// Ostatnie linie logu w pamięci, do skopiowania z ustawień bez szukania pliku.
static RECENT: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

pub fn path() -> PathBuf {
    data_dir().join("tunely.log")
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub fn recent() -> String {
    RECENT
        .lock()
        .map(|r| r.iter().cloned().collect::<Vec<_>>().join("\n"))
        .unwrap_or_default()
}

fn remember(line: &str) {
    // try_lock: zapis logu nigdy nie może zablokować wątku, nawet w trakcie paniki
    if let Ok(mut recent) = RECENT.try_lock() {
        if recent.len() >= 60 {
            recent.pop_front();
        }
        recent.push_back(line.chars().take(400).collect());
    }
}

impl Log for Logger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        // dekoder zasypuje log tysiącami ostrzeżeń, które niczego nie wyjaśniają
        metadata.level() <= log::Level::Warn && !metadata.target().starts_with("symphonia")
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = format!("{} {} {}: {}", now(), record.level(), record.target(), record.args());
        if let Ok(mut file) = self.0.try_lock() {
            let _ = writeln!(file, "{line}");
        }
        remember(&line);
    }

    fn flush(&self) {}
}

pub fn init() {
    let path = path();
    let _ = std::fs::create_dir_all(data_dir());
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > LIMIT) {
        // poprzedni log zostaje obok, żeby błąd sprzed restartu nie przepadł
        let _ = std::fs::rename(&path, path.with_extension("old.log"));
    }
    if let Ok(file) = OpenOptions::new().create(true).append(true).open(&path)
        && log::set_boxed_logger(Box::new(Logger(Mutex::new(file)))).is_ok()
    {
        log::set_max_level(LevelFilter::Warn);
    }
    log::warn!("Tunely {} started", env!("CARGO_PKG_VERSION"));
    // Panikę zapisujemy własnym uchwytem pliku, a nie przez logger: jeśli panika wybuchła
    // w trakcie zapisu logu, blokada loggera jest zajęta i hook by się na niej zawiesił.
    std::panic::set_hook(Box::new(|info| {
        let thread = std::thread::current();
        let line = format!(
            "{} ERROR PANIC in thread '{}': {info}\n{}",
            now(),
            thread.name().unwrap_or("?"),
            std::backtrace::Backtrace::force_capture()
        );
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(self::path()) {
            let _ = writeln!(file, "{line}");
        }
        remember(&line);
    }));
}
