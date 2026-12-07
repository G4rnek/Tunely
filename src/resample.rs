//! Przeliczanie częstotliwości próbkowania: wielofazowy filtr sinc z oknem Blackmana,
//! wzorowany na Spotifast (MIT). Stan przechodzi między porcjami, więc nie ma trzasków na łączeniach.

use std::f64::consts::PI;

const TAPS: usize = 64;
const HALF: usize = TAPS / 2;

pub struct Resampler {
    up: usize,
    down: usize,
    phases: Vec<[f32; TAPS]>,
    /// Próbki stereo z przeplotem czekające na przeliczenie.
    buffer: Vec<f32>,
    position: usize,
    phase: usize,
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

impl Resampler {
    /// `None`, gdy nic nie trzeba przeliczać.
    pub fn new(from: u32, to: u32) -> Option<Self> {
        if from == to {
            return None;
        }
        let divisor = gcd(from, to);
        let (up, down) = ((to / divisor) as usize, (from / divisor) as usize);
        let cutoff = 0.475 * (up as f64 / down as f64).min(1.0);
        let phases = (0..up)
            .map(|phase| {
                let raw: [f64; TAPS] = std::array::from_fn(|k| {
                    let u = k as f64 - (HALF - 1) as f64 - phase as f64 / up as f64;
                    let x = u / HALF as f64;
                    if x.abs() > 1.0 {
                        return 0.0;
                    }
                    let window = 0.42 + 0.5 * (PI * x).cos() + 0.08 * (2.0 * PI * x).cos();
                    let angle = 2.0 * PI * cutoff * u;
                    let sinc = if angle.abs() < 1e-12 {
                        1.0
                    } else {
                        angle.sin() / angle
                    };
                    2.0 * cutoff * sinc * window
                });
                let sum: f64 = raw.iter().sum();
                raw.map(|v| (v / sum) as f32)
            })
            .collect();
        Some(Self {
            up,
            down,
            phases,
            buffer: vec![0.0; (HALF - 1) * 2],
            position: HALF - 1,
            phase: 0,
        })
    }

    pub fn process(&mut self, input: &[f32]) -> Vec<f32> {
        self.buffer.extend_from_slice(input);
        let frames = self.buffer.len() / 2;
        let mut out = Vec::with_capacity(input.len() * self.up / self.down + 4);
        while self.position + HALF < frames {
            let start = (self.position + 1 - HALF) * 2;
            let (mut left, mut right) = (0.0f32, 0.0f32);
            for (tap, frame) in self.phases[self.phase]
                .iter()
                .zip(self.buffer[start..start + TAPS * 2].chunks_exact(2))
            {
                left += tap * frame[0];
                right += tap * frame[1];
            }
            out.push(left);
            out.push(right);
            self.phase += self.down;
            self.position += self.phase / self.up;
            self.phase %= self.up;
        }
        let used = (self.position + 1 - HALF).min(frames);
        self.buffer.drain(..used * 2);
        self.position -= used;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_44100_to_48000_accurately_across_chunks() {
        let tone = |n: usize, rate: f64| (0.5 * (2.0 * PI * 1000.0 * n as f64 / rate).sin()) as f32;
        let input: Vec<f32> = (0..44100)
            .flat_map(|n| [tone(n, 44100.0), tone(n, 44100.0)])
            .collect();
        let mut resampler = Resampler::new(44100, 48000).unwrap();
        let out: Vec<f32> = input
            .chunks(1234)
            .flat_map(|chunk| resampler.process(chunk))
            .collect();
        assert!(out.len() > 95_000);
        for (n, frame) in out.chunks_exact(2).enumerate().skip(200) {
            assert!((frame[0] - tone(n, 48000.0)).abs() < 0.005, "ramka {n}");
        }
        assert!(Resampler::new(44100, 44100).is_none());
    }
}
