//! Limiter z wyprzedzeniem i miękkim kolanem, wzorowany na Spotifast (MIT).
//! Zamiast obcinać szczyty po wzmocnieniu w korektorze, płynnie ścisza je, zanim nadejdą.

use std::collections::VecDeque;

const THRESHOLD_DB: f64 = -1.0;
const KNEE_DB: f64 = 2.0;
const ATTACK_MS: f64 = 1.5;
const RELEASE_MS: f64 = 100.0;
const LOOKAHEAD_MS: f64 = 8.0;

pub struct Limiter {
    delay: usize,
    attack: f64,
    release: f64,
    gain: f64,
    frame: u64,
    held: VecDeque<[f64; 2]>,
    /// Malejąca kolejka (numer ramki, szczyt) dla maksimum w oknie wyprzedzenia.
    peaks: VecDeque<(u64, f64)>,
}

impl Limiter {
    pub fn new(sample_rate: f64) -> Self {
        let coefficient = |ms: f64| 1.0 - (-1.0 / (ms / 1000.0 * sample_rate)).exp();
        let delay = (LOOKAHEAD_MS / 1000.0 * sample_rate).round() as usize;
        Self {
            delay,
            attack: coefficient(ATTACK_MS),
            release: coefficient(RELEASE_MS),
            gain: 1.0,
            frame: 0,
            held: std::iter::repeat_n([0.0; 2], delay).collect(),
            peaks: VecDeque::new(),
        }
    }

    /// `ceiling` to najwyższa dozwolona amplituda (odwrotność głośności, która dojdzie później).
    pub fn process(&mut self, samples: &mut [f64], ceiling: f64) {
        let threshold = 20.0 * ceiling.log10() + THRESHOLD_DB;
        for pair in samples.as_chunks_mut::<2>().0 {
            let incoming = [pair[0], pair[1]];
            let level = incoming[0].abs().max(incoming[1].abs());
            while self.peaks.back().is_some_and(|&(_, p)| p <= level) {
                self.peaks.pop_back();
            }
            self.peaks.push_back((self.frame, level));
            while self
                .peaks
                .front()
                .is_some_and(|&(f, _)| f + (self.delay as u64) < self.frame)
            {
                self.peaks.pop_front();
            }
            self.frame += 1;

            let peak = self.peaks.front().map_or(0.0, |&(_, p)| p);
            let over = 20.0 * peak.max(1e-12).log10() - threshold;
            let reduction = if over <= -KNEE_DB / 2.0 {
                0.0
            } else if over >= KNEE_DB / 2.0 {
                over
            } else {
                let above = over + KNEE_DB / 2.0;
                above * above / (2.0 * KNEE_DB)
            };
            let target = 10f64.powf(-reduction / 20.0);
            let speed = if target < self.gain {
                self.attack
            } else {
                self.release
            };
            self.gain += (target - self.gain) * speed;

            self.held.push_back(incoming);
            let out = self.held.pop_front().unwrap_or_default();
            pair[0] = (out[0] * self.gain).clamp(-ceiling, ceiling);
            pair[1] = (out[1] * self.gain).clamp(-ceiling, ceiling);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_loud_audio_under_the_ceiling_and_leaves_quiet_alone() {
        let wave = |level: f64| -> Vec<f64> {
            (0..8820)
                .flat_map(|n| {
                    let v = level * (std::f64::consts::TAU * 100.0 * n as f64 / 44100.0).sin();
                    [v, v]
                })
                .collect()
        };
        let mut loud = wave(2.5);
        Limiter::new(44100.0).process(&mut loud, 1.0);
        assert!(loud.iter().all(|s| s.abs() <= 1.0));
        // po ustabilizowaniu szczyt siedzi tuż pod progiem, bez płaskiego obcięcia
        let peak = loud[8820..].iter().fold(0.0f64, |m, s| m.max(s.abs()));
        assert!(peak > 0.8 && peak < 0.92, "{peak}");

        let original = wave(0.3);
        let mut quiet = original.clone();
        Limiter::new(44100.0).process(&mut quiet, 1.0);
        assert_eq!(&quiet[706..], &original[..original.len() - 706]);
    }
}
