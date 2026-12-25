//! Czas słuchania na tym komputerze: milisekundy i liczba utworów na każdy dzień w `stats.json`.
//! Liczy backend, a nie okno, więc działa też przy schowanym i zminimalizowanym oknie.

use crate::storage;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Co tyle doliczamy czas grającego utworu.
const TICK: Duration = Duration::from_secs(5);
/// Dłuższa przerwa między doliczeniami to uśpienie komputera, a nie słuchanie.
const MAX_STEP: Duration = Duration::from_secs(15);
/// W trakcie grania zapisujemy na dysk co tyle.
const SAVE_EVERY: Duration = Duration::from_secs(30);
/// Utwór liczy się po tylu sekundach słuchania (jak odtworzenie w Spotify).
const COUNTS_AFTER_MS: u64 = 30_000;

/// Który silnik gra na tym komputerze.
#[derive(Clone, Copy)]
pub enum Source {
    Builtin,
    Soloist,
}

#[derive(Clone, Copy, Default, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Day {
    pub ms: u64,
    pub songs: u32,
}

/// Dni jako `RRRR-MM-DD` czasu lokalnego.
pub type Days = BTreeMap<String, Day>;

struct State {
    days: Days,
    playing: [bool; 2],
    /// Do tej chwili czas jest już doliczony.
    mark: Instant,
    saved: Instant,
    dirty: bool,
    uri: String,
    /// Ile słuchano bieżącego utworu i czy już się policzył.
    heard: u64,
    counted: bool,
}

impl State {
    fn advance(&mut self, now: Instant, day: &str) {
        let step = now.saturating_duration_since(self.mark).min(MAX_STEP).as_millis() as u64;
        self.mark = now;
        if step == 0 || !self.playing.contains(&true) {
            return;
        }
        let today = self.days.entry(day.to_string()).or_default();
        today.ms += step;
        self.heard += step;
        if !self.counted && self.heard >= COUNTS_AFTER_MS {
            self.counted = true;
            today.songs += 1;
        }
        self.dirty = true;
    }
}

pub struct Meter {
    path: PathBuf,
    state: Mutex<State>,
}

impl Meter {
    fn load(path: PathBuf) -> Self {
        let days = match std::fs::read(&path) {
            Err(_) => Days::new(),
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
                // uszkodzonego pliku nie nadpisujemy: zostaje obok, żeby dało się odzyskać statystyki
                let _ = std::fs::rename(&path, path.with_extension("broken.json"));
                log::warn!("statistics file was damaged ({e}); kept it aside");
                Days::new()
            }),
        };
        let now = Instant::now();
        let state = State { days, playing: [false; 2], mark: now, saved: now, dirty: false, uri: String::new(), heard: 0, counted: false };
        Self { path, state: Mutex::new(state) }
    }

    /// Wczytuje zapisane dni i uruchamia wątek, który dolicza czas w trakcie grania.
    pub fn start(path: PathBuf) -> Arc<Self> {
        let meter = Arc::new(Self::load(path));
        let weak = Arc::downgrade(&meter);
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(TICK);
                let Some(meter) = weak.upgrade() else { break };
                meter.tick();
            }
        });
        meter
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, state: &mut State) {
        if !state.dirty {
            return;
        }
        let value = serde_json::to_value(&state.days).unwrap_or_default();
        match storage::write(&self.path, &value) {
            Ok(()) => state.dirty = false,
            Err(e) => log::warn!("could not save statistics: {e}"),
        }
        state.saved = Instant::now();
    }

    fn tick(&self) {
        let mut state = self.lock();
        state.advance(Instant::now(), &today());
        if state.saved.elapsed() >= SAVE_EVERY {
            self.save(&mut state);
        }
    }

    /// Zdarzenie odtwarzacza (`state` i `uri`, te same co dla interfejsu).
    pub fn event(&self, source: Source, kind: &str, uri: &str) {
        let playing = match kind {
            "playing" => true,
            "paused" | "stopped" | "loading" | "unavailable" => false,
            _ => return,
        };
        self.set(source, playing, uri, Instant::now(), &today());
    }

    fn set(&self, source: Source, playing: bool, uri: &str, now: Instant, day: &str) {
        let mut state = self.lock();
        state.advance(now, day);
        state.playing[source as usize] = playing;
        if playing && !uri.is_empty() && state.uri != uri {
            state.uri = uri.to_string();
            state.heard = 0;
            state.counted = false;
        }
        if !playing {
            self.save(&mut state);
        }
    }

    /// Silnik przestał działać (zatrzymany albo zerwane połączenie).
    pub fn stop(&self, source: Source) {
        self.set(source, false, "", Instant::now(), &today());
    }

    pub fn flush(&self) {
        let mut state = self.lock();
        state.advance(Instant::now(), &today());
        self.save(&mut state);
    }

    pub fn snapshot(&self) -> Days {
        let mut state = self.lock();
        state.advance(Instant::now(), &today());
        state.days.clone()
    }
}

/// Dzisiejsza data czasu lokalnego (przez Windows, bez dodatkowej biblioteki).
pub fn today() -> String {
    let t = unsafe {
        let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
        t
    };
    format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay)
}

// ── kalendarz i podsumowania ──

/// `RRRR-MM-DD` → numer dnia od 1970-01-01.
pub fn day_number(date: &str) -> Option<i64> {
    let mut parts = date.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // algorytm Howarda Hinnanta `days_from_civil`: rok liczony od marca
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

/// Numer dnia → (rok, miesiąc, dzień).
pub fn civil(day: i64) -> (i64, u32, u32) {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// 0 = poniedziałek.
pub fn weekday(day: i64) -> i64 {
    // 1970-01-01 to czwartek
    (day + 3).rem_euclid(7)
}

/// Dzień liczy się do serii od minuty słuchania.
const ACTIVE_MS: u64 = 60_000;

#[derive(Default, PartialEq, Debug)]
pub struct Summary {
    pub today: u64,
    pub week: u64,
    pub month: u64,
    pub year: u64,
    pub total: u64,
    pub songs: u64,
    /// Średnio na dzień od pierwszego zapisanego.
    pub average: u64,
    /// Dzień i czas.
    pub best: Option<(i64, u64)>,
    pub streak: u64,
    pub longest_streak: u64,
    pub first: Option<i64>,
}

pub fn summary(days: &BTreeMap<i64, Day>, today: i64) -> Summary {
    let last = |n: i64| days.range(today - n + 1..=today).map(|(_, d)| d.ms).sum::<u64>();
    let mut out = Summary {
        today: last(1),
        week: last(7),
        month: last(30),
        year: last(365),
        total: days.values().map(|d| d.ms).sum(),
        songs: days.values().map(|d| u64::from(d.songs)).sum(),
        first: days.keys().next().copied(),
        best: days.iter().max_by_key(|(_, d)| d.ms).map(|(n, d)| (*n, d.ms)),
        ..Summary::default()
    };
    if let Some(first) = out.first {
        out.average = out.total / (today - first + 1).max(1) as u64;
    }
    let (mut run, mut previous) = (0u64, None);
    for (&n, _) in days.iter().filter(|(_, d)| d.ms >= ACTIVE_MS) {
        run = if previous == Some(n - 1) { run + 1 } else { 1 };
        previous = Some(n);
        out.longest_streak = out.longest_streak.max(run);
    }
    // seria trwa, jeśli ostatni aktywny dzień to dziś albo wczoraj (dziś można jeszcze posłuchać)
    if previous.is_some_and(|n| n >= today - 1) {
        out.streak = run;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meter(name: &str) -> Meter {
        let path = std::env::temp_dir().join(format!("tunely-stats-{name}-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        Meter::load(path)
    }

    #[test]
    fn only_playing_time_is_counted() {
        let m = meter("count");
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        m.set(Source::Builtin, true, "a", at(0), "2026-01-01");
        for s in [10, 20, 30] {
            m.set(Source::Builtin, true, "a", at(s), "2026-01-01");
        }
        m.set(Source::Builtin, false, "", at(40), "2026-01-01");
        // pauza i uśpienie komputera nie dodają czasu ponad limit kroku
        m.set(Source::Builtin, true, "b", at(1000), "2026-01-01");
        m.set(Source::Builtin, false, "", at(5000), "2026-01-01");
        let days = m.lock().days.clone();
        assert_eq!(days["2026-01-01"], Day { ms: 55_000, songs: 1 });
        // zapisane na dysku wraca po ponownym uruchomieniu
        assert_eq!(Meter::load(m.path.clone()).lock().days, days);
        std::fs::remove_file(&m.path).unwrap();
    }

    #[test]
    fn stopping_one_engine_keeps_the_other_counting() {
        let m = meter("engines");
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        m.set(Source::Soloist, true, "a", at(0), "2026-01-01");
        m.set(Source::Builtin, false, "", at(5), "2026-01-01");
        m.set(Source::Soloist, false, "", at(10), "2026-01-01");
        assert_eq!(m.lock().days["2026-01-01"].ms, 10_000);
        std::fs::remove_file(&m.path).unwrap();
    }

    #[test]
    fn calendar_round_trip() {
        assert_eq!(day_number("1970-01-01"), Some(0));
        assert_eq!(day_number("2000-03-01"), Some(11_017));
        assert_eq!(civil(11_016), (2000, 2, 29));
        for n in -1000..40_000 {
            let (y, m, d) = civil(n);
            assert_eq!(day_number(&format!("{y:04}-{m:02}-{d:02}")), Some(n));
        }
        // 25 grudnia 2026 to piątek
        assert_eq!(weekday(day_number("2026-12-25").unwrap()), 4);
        assert_eq!(day_number("nonsense"), None);
    }

    #[test]
    fn totals_and_streaks() {
        let day = |ms| Day { ms, songs: 2 };
        let days: BTreeMap<i64, Day> = [(100, day(600_000)), (101, day(60_000)), (102, day(120_000)), (500, day(180_000)), (501, day(240_000))].into();
        let s = summary(&days, 502);
        assert_eq!((s.today, s.week, s.year, s.total), (0, 420_000, 420_000, 1_200_000));
        assert_eq!((s.streak, s.longest_streak, s.songs), (2, 3, 10));
        assert_eq!(s.best, Some((100, 600_000)));
        assert_eq!(s.average, 1_200_000 / 403);
        assert_eq!(summary(&days, 503).streak, 0);
        assert_eq!(summary(&BTreeMap::new(), 503), Summary::default());
    }
}
