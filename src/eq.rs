//! Dziesięciopasmowy korektor według projektu Spotifast (MIT, (c) 2026 Carmine Paolino),
//! patrz THIRD-PARTY-NOTICES.md.
//!
//! Każde pasmo ma szerokość dopasowaną do odstępu od sąsiadów, a wzmocnienia filtrów są
//! wyliczane tak, żeby na częstotliwościach środkowych słychać było dokładnie to, co na suwakach.

use std::f64::consts::{LN_2, TAU};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub const BANDS: [f64; 10] = [
    60.0, 170.0, 310.0, 600.0, 1000.0, 3000.0, 6000.0, 12000.0, 14000.0, 16000.0,
];
const SAMPLE_RATE: f64 = 44100.0;
/// Zakres suwaków w decybelach.
pub const RANGE: f32 = 12.0;
/// Pasma bliskie zera nie są filtrowane.
const FLAT: f64 = 0.05;
const SOLVED_LIMIT: f64 = 36.0;

#[derive(Clone, Default)]
pub struct Settings {
    pub enabled: bool,
    pub preamp: f32,
    pub bands: Vec<f32>,
}

/// Wspólne dla interfejsu i wątku dźwięku; zmiany działają bez restartu odtwarzacza.
#[derive(Default)]
pub struct Shared {
    settings: Mutex<Settings>,
    version: AtomicU64,
}

impl Shared {
    pub fn set(&self, settings: Settings) {
        *self.settings.lock().unwrap() = settings;
        self.version.fetch_add(1, Ordering::Release);
    }
}

/// Szerokość każdego pasma w oktawach: od połowy drogi do jednego sąsiada po połowę do drugiego.
fn band_widths() -> [f64; 10] {
    let octaves = BANDS.map(f64::log2);
    std::array::from_fn(|i| {
        let below = i.checked_sub(1).map_or(octaves[i] - 3.0, |j| octaves[j]);
        let above = octaves.get(i + 1).copied().unwrap_or(octaves[i] + 1.0);
        (octaves[i] - below) / 2.0 + (above - octaves[i]) / 2.0
    })
}

/// Filtr peaking z "Audio EQ Cookbook", postać bezpośrednia I.
#[derive(Clone, Copy, Default)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    /// Na kanał: x1, x2, y1, y2.
    history: [[f64; 4]; 2],
}

impl Biquad {
    fn peaking(frequency: f64, gain_db: f64, width: f64) -> Self {
        let a = 10f64.powf(gain_db / 40.0);
        let w = TAU * frequency / SAMPLE_RATE;
        let (sin, cos) = w.sin_cos();
        let alpha = sin * ((LN_2 / 2.0) * width * w / sin).sinh();
        let a0 = 1.0 + alpha / a;
        Self {
            b: [
                (1.0 + alpha * a) / a0,
                -2.0 * cos / a0,
                (1.0 - alpha * a) / a0,
            ],
            a: [-2.0 * cos / a0, (1.0 - alpha / a) / a0],
            history: Default::default(),
        }
    }

    fn response_db(&self, frequency: f64) -> f64 {
        let w = TAU * frequency / SAMPLE_RATE;
        let power = |x: f64, y: f64, z: f64| {
            let re = x + y * w.cos() + z * (2.0 * w).cos();
            let im = y * w.sin() + z * (2.0 * w).sin();
            re * re + im * im
        };
        10.0 * (power(self.b[0], self.b[1], self.b[2]) / power(1.0, self.a[0], self.a[1])).log10()
    }

    #[inline]
    fn run(&mut self, channel: usize, x: f64) -> f64 {
        let h = &mut self.history[channel];
        let y = self.b[0] * x + self.b[1] * h[0] + self.b[2] * h[1]
            - self.a[0] * h[2]
            - self.a[1] * h[3];
        *h = [x, h[0], y, h[2]];
        y
    }
}

/// Eliminacja Gaussa z częściowym wyborem elementu głównego.
fn solve(mut m: [[f64; 10]; 10], mut v: [f64; 10]) -> [f64; 10] {
    for col in 0..10 {
        let pivot = (col..10)
            .max_by(|&a, &b| m[a][col].abs().total_cmp(&m[b][col].abs()))
            .unwrap_or(col);
        m.swap(col, pivot);
        v.swap(col, pivot);
        if m[col][col].abs() < 1e-12 {
            continue;
        }
        for row in col + 1..10 {
            let factor = m[row][col] / m[col][col];
            let source = m[col];
            for (target, value) in m[row].iter_mut().zip(source).skip(col) {
                *target -= factor * value;
            }
            v[row] -= factor * v[col];
        }
    }
    let mut out = [0.0; 10];
    for row in (0..10).rev() {
        let known: f64 = (row + 1..10).map(|k| m[row][k] * out[k]).sum();
        if m[row][row].abs() >= 1e-12 {
            out[row] = (v[row] - known) / m[row][row];
        }
    }
    out
}

/// Wzmocnienia filtrów, przy których suma wszystkich pasm trafia w ustawienia suwaków.
fn solve_gains(targets: [f64; 10]) -> [f64; 10] {
    let widths = band_widths();
    let unit: [[f64; 10]; 10] = std::array::from_fn(|at| {
        std::array::from_fn(|band| {
            Biquad::peaking(BANDS[band], 1.0, widths[band]).response_db(BANDS[at])
        })
    });
    let mut gains = solve(unit, targets);
    for _ in 0..6 {
        let chain: [Biquad; 10] =
            std::array::from_fn(|i| Biquad::peaking(BANDS[i], gains[i], widths[i]));
        let residual: [f64; 10] = std::array::from_fn(|at| {
            targets[at] - chain.iter().map(|f| f.response_db(BANDS[at])).sum::<f64>()
        });
        if residual.iter().all(|r| r.abs() < 0.01) {
            break;
        }
        let step = solve(unit, residual);
        for (gain, delta) in gains.iter_mut().zip(step) {
            *gain = (*gain + delta).clamp(-SOLVED_LIMIT, SOLVED_LIMIT);
        }
    }
    gains
}

pub struct Equalizer {
    shared: Arc<Shared>,
    seen: u64,
    enabled: bool,
    preamp: f64,
    filters: [Option<Biquad>; 10],
}

impl Equalizer {
    pub fn new(shared: Arc<Shared>) -> Self {
        Self {
            shared,
            seen: u64::MAX,
            enabled: false,
            preamp: 1.0,
            filters: [None; 10],
        }
    }

    fn reload(&mut self) {
        let version = self.shared.version.load(Ordering::Acquire);
        if version == self.seen {
            return;
        }
        self.seen = version;
        let settings = self.shared.settings.lock().unwrap().clone();
        self.enabled = settings.enabled;
        let clamp = |v: f32| f64::from(v.clamp(-RANGE, RANGE));
        self.preamp = 10f64.powf(clamp(settings.preamp) / 20.0);
        let targets: [f64; 10] =
            std::array::from_fn(|i| clamp(settings.bands.get(i).copied().unwrap_or(0.0)));
        if targets.iter().all(|t| t.abs() <= FLAT) {
            self.filters = [None; 10];
            return;
        }
        let gains = solve_gains(targets);
        let widths = band_widths();
        for (i, slot) in self.filters.iter_mut().enumerate() {
            *slot = (gains[i].abs() > FLAT).then(|| {
                let mut filter = Biquad::peaking(BANDS[i], gains[i], widths[i]);
                // zachowana historia filtra zapobiega trzaskom przy przesuwaniu suwaka
                if let Some(old) = slot {
                    filter.history = old.history;
                }
                filter
            });
        }
    }

    /// Próbki stereo z przeplotem. Zwraca `true`, gdy sygnał został zmieniony.
    pub fn process(&mut self, samples: &mut [f64]) -> bool {
        self.reload();
        if !self.enabled {
            return false;
        }
        for (i, sample) in samples.iter_mut().enumerate() {
            let mut value = *sample * self.preamp;
            for filter in self.filters.iter_mut().flatten() {
                value = filter.run(i % 2, value);
            }
            *sample = value;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measure(bands: [f32; 10], frequency: f64) -> f64 {
        let shared = Arc::new(Shared::default());
        shared.set(Settings {
            enabled: true,
            preamp: 0.0,
            bands: bands.to_vec(),
        });
        let mut samples: Vec<f64> = (0..44100)
            .flat_map(|n| {
                let v = 0.01 * (TAU * frequency * n as f64 / SAMPLE_RATE).sin();
                [v, v]
            })
            .collect();
        Equalizer::new(shared).process(&mut samples);
        let rms = (samples[44100..].iter().map(|s| s * s).sum::<f64>() / 44100.0).sqrt();
        20.0 * (rms / (0.01 / 2f64.sqrt())).log10()
    }

    #[test]
    fn every_band_plays_what_its_slider_shows() {
        // Bass Booster i Rock: sąsiednie pasma nie mogą się sumować
        for bands in [
            [8.8, 7.2, 5.6, 3.2, 0.8, 0.0, 0.0, 0.0, 0.0, 0.0],
            [8.0, 4.8, -5.6, -8.0, -3.2, 4.0, 8.8, 11.2, 11.2, 11.2],
        ] {
            for (i, &frequency) in BANDS.iter().enumerate() {
                let heard = measure(bands, frequency);
                assert!(
                    (heard - f64::from(bands[i])).abs() < 0.3,
                    "{frequency} Hz: {heard} zamiast {}",
                    bands[i]
                );
            }
        }
    }

    #[test]
    fn disabled_equalizer_leaves_audio_untouched() {
        let mut samples = vec![0.5, -0.25, 1.0, -1.0];
        let changed = Equalizer::new(Arc::new(Shared::default())).process(&mut samples);
        assert!(!changed);
        assert_eq!(samples, [0.5, -0.25, 1.0, -1.0]);
    }
}
