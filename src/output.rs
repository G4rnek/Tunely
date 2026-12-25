//! Wyjście dźwięku. Kolejność jak w Spotifast: korektor, limiter, przeliczenie częstotliwości,
//! a głośność dopiero przy samym urządzeniu, więc reaguje natychmiast.
//!
//! Urządzenie jest otwarte przez cały czas i gra jeden ciągły strumień. Pauza, przeskok i brak
//! danych wyciszają go płynnie, więc przy zmianie utworu nie ma trzasków ani czekania.

use crate::eq::Equalizer;
use crate::limiter::Limiter;
use crate::resample::Resampler;
use librespot_core::Error;
use librespot_playback::{
    NUM_CHANNELS, SAMPLE_RATE,
    audio_backend::{Sink, SinkError, SinkResult},
    convert::Converter,
    decoder::AudioPacket,
    mixer::{Mixer, MixerConfig},
};
use rodio::cpal::traits::{DeviceTrait, HostTrait};
use rodio::{OutputStream, OutputStreamBuilder, Source};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Ile dźwięku trzymamy w kolejce.
const QUEUE_AHEAD_MS: usize = 200;
/// Czas dojścia do nowej głośności.
const VOLUME_RAMP_MS: u32 = 30;
/// Wyciszanie i pogłaśnianie przy pauzie, przeskoku i braku danych.
const FADE_MS: u32 = 35;
const CHUNK: usize = 4096;

/// Poziomy tego, co faktycznie gra (bas, środek, góra; f32 jako bity), do animacji tła w interfejsie.
const BANDS: usize = 8;
static LEVELS: [AtomicU32; BANDS] = [const { AtomicU32::new(0) }; BANDS];

/// Poziomy mierzy wtedy nasłuch wyjścia systemu (gra Soloist), a nie nasz odtwarzacz.
static EXTERNAL: AtomicBool = AtomicBool::new(false);

/// Nasłuch tego, co gra domyślne wyjście Windows (WASAPI loopback). Soloist nie oddaje nam dźwięku,
/// więc fale i tło liczymy z tego. Upuszczenie kończy nasłuch.
pub struct Listener(Option<std::sync::mpsc::Sender<()>>);

impl Listener {
    pub fn start() -> Self {
        let (stop, stopped) = std::sync::mpsc::channel::<()>();
        EXTERNAL.store(true, Ordering::Relaxed);
        std::thread::spawn(move || listen(stopped));
        Self(Some(stop))
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        drop(self.0.take());
        EXTERNAL.store(false, Ordering::Relaxed);
    }
}

/// Licznik paczek z nasłuchu: gdy nic nie gra, Windows ich nie przysyła.
static HEARD: AtomicU64 = AtomicU64::new(0);

fn listen(stopped: std::sync::mpsc::Receiver<()>) {
    use rodio::cpal::traits::StreamTrait;
    use std::sync::mpsc::RecvTimeoutError;
    let mut open: Option<(rodio::cpal::Stream, Option<String>)> = None;
    let broken = Arc::new(AtomicBool::new(false));
    let (mut seen, mut ticks) = (0, 0u32);
    loop {
        // po zmianie domyślnego wyjścia albo błędzie otwieramy od nowa (sprawdzamy co sekundę)
        if ticks % 10 == 0 && (broken.swap(false, Ordering::Relaxed) || open.as_ref().is_none_or(|(_, name)| *name != default_device_name())) {
            open = capture(broken.clone()).map(|s| (s, default_device_name()));
            if let Some((stream, _)) = &open {
                let _ = stream.play();
            }
        }
        ticks = ticks.wrapping_add(1);
        if stopped.recv_timeout(Duration::from_millis(100)) != Err(RecvTimeoutError::Timeout) {
            break;
        }
        let heard = HEARD.load(Ordering::Relaxed);
        if heard == seen {
            for level in &LEVELS {
                level.store(0, Ordering::Relaxed);
            }
        }
        seen = heard;
    }
}

fn capture(broken: Arc<AtomicBool>) -> Option<rodio::cpal::Stream> {
    use rodio::cpal::SampleFormat;
    let device = rodio::cpal::default_host().default_output_device()?;
    let config = device.default_output_config().ok()?;
    let (channels, rate) = (usize::from(config.channels()).max(1), config.sample_rate().0);
    let mut meter = Meter::default();
    let failed = move |_| broken.store(true, Ordering::Relaxed);
    // strumień wejściowy na urządzeniu wyjściowym to w WASAPI właśnie nasłuch
    match config.sample_format() {
        SampleFormat::F32 => device.build_input_stream(
            &config.config(),
            move |data: &[f32], _: &_| {
                HEARD.fetch_add(1, Ordering::Relaxed);
                data.chunks_exact(channels).for_each(|f| meter.push(f[0], rate, true));
            },
            failed,
            None,
        ),
        SampleFormat::I16 => device.build_input_stream(
            &config.config(),
            move |data: &[i16], _: &_| {
                HEARD.fetch_add(1, Ordering::Relaxed);
                data.chunks_exact(channels).for_each(|f| meter.push(f32::from(f[0]) / 32768.0, rate, true));
            },
            failed,
            None,
        ),
        _ => return None,
    }
    .ok()
}

/// Ostatnio zmierzone poziomy 8 pasm (RMS), od najniższego do najwyższego.
pub fn bands() -> [f32; BANDS] {
    std::array::from_fn(|i| f32::from_bits(LEVELS[i].load(Ordering::Relaxed)))
}

/// Ustawiane z zewnątrz: głośność i żądanie porzucenia dźwięku z kolejki.
#[derive(Default)]
pub struct Controls {
    volume: AtomicU16,
    flush: AtomicBool,
}

impl Controls {
    /// Porzuca (po wyciszeniu) to, co jeszcze czeka w kolejce.
    pub fn flush(&self) {
        self.flush.store(true, Ordering::Release);
    }
}

pub struct Volume(Arc<Controls>);

impl Volume {
    pub fn new(value: u16) -> Self {
        let controls = Controls::default();
        controls.volume.store(value, Ordering::Relaxed);
        Self(Arc::new(controls))
    }

    pub fn controls(&self) -> Arc<Controls> {
        self.0.clone()
    }
}

impl Mixer for Volume {
    fn open(_: MixerConfig) -> Result<Self, Error> {
        Ok(Self::new(u16::MAX / 2))
    }

    fn volume(&self) -> u16 {
        self.0.volume.load(Ordering::Relaxed)
    }

    fn set_volume(&self, volume: u16) {
        self.0.volume.store(volume, Ordering::Relaxed);
    }
}

/// Krzywa sześcienna librespot o zakresie 60 dB: w połowie suwaka około -16 dB.
fn amplitude(volume: u16) -> f32 {
    if volume == 0 {
        return 0.0;
    }
    let x = f32::from(volume) / f32::from(u16::MAX);
    (x * 0.9 + 0.1).powi(3)
}

/// Kolejka między dekoderem a urządzeniem.
struct Pipe {
    samples: Mutex<VecDeque<f32>>,
    paused: AtomicBool,
    /// Licznik pobranych próbek; stoi w miejscu, gdy urządzenie przestało działać.
    consumed: AtomicU64,
    controls: Arc<Controls>,
}

/// Niekończące się źródło dla miksera urządzenia.
struct Feed {
    pipe: Arc<Pipe>,
    rate: u32,
    local: VecDeque<f32>,
    fade: f32,
    gain: f32,
    target: f32,
    step: f32,
    remaining: u32,
    channel: u8,
    silent: bool,
    meter: Meter,
}

/// Prosty miernik pasm: dolnoprzepustowe filtry jednobiegunowe, energia liczona co ~16 ms.
#[derive(Default)]
struct Meter {
    lp: [f32; BANDS - 1],
    sum: [f32; BANDS],
    count: u32,
}

impl Meter {
    fn push(&mut self, x: f32, rate: u32, heard: bool) {
        // filtry jednobiegunowe o rosnącej częstotliwości granicznej; pasmo = różnica sąsiednich
        const ALPHA: [f32; BANDS - 1] = [0.012, 0.03, 0.065, 0.12, 0.22, 0.4, 0.65];
        let mut prev = 0.0;
        let mut bands = [0.0; BANDS];
        for i in 0..BANDS - 1 {
            self.lp[i] += ALPHA[i] * (x - self.lp[i]);
            bands[i] = self.lp[i] - prev;
            prev = self.lp[i];
        }
        bands[BANDS - 1] = x - prev;
        for (s, b) in self.sum.iter_mut().zip(bands) {
            *s += b * b;
        }
        self.count += 1;
        if self.count >= rate / 60 {
            let n = self.count as f32;
            // gdy słucha nasłuch systemu, cisza naszego odtwarzacza nie może go nadpisywać
            let publish = heard == EXTERNAL.load(Ordering::Relaxed);
            for (i, s) in self.sum.iter_mut().enumerate() {
                if publish {
                    LEVELS[i].store((*s / n).sqrt().to_bits(), Ordering::Relaxed);
                }
                *s = 0.0;
            }
            self.count = 0;
        }
    }
}

impl Feed {
    fn new(pipe: Arc<Pipe>, rate: u32) -> Self {
        let gain = amplitude(pipe.controls.volume.load(Ordering::Relaxed));
        Self {
            pipe,
            rate,
            local: VecDeque::with_capacity(CHUNK * 4),
            fade: 0.0,
            gain,
            target: gain,
            step: 0.0,
            remaining: 0,
            channel: 0,
            silent: true,
            meter: Meter::default(),
        }
    }

    /// Raz na ramkę: obwiednia wyciszania i dochodzenie do głośności.
    fn frame(&mut self) {
        let fade_frames = (self.rate * FADE_MS / 1000).max(1);
        let needed = fade_frames as usize * usize::from(NUM_CHANNELS) * 2;
        // kolejkę blokujemy dopiero, gdy lokalny zapas spadnie, a nie przy każdej ramce
        if self.local.len() < needed {
            let mut queue = self.pipe.samples.lock().unwrap();
            let take = queue.len().min(needed + CHUNK - self.local.len());
            self.local.extend(queue.drain(..take));
        }
        let flushing = self.pipe.controls.flush.load(Ordering::Acquire);
        let paused = self.pipe.paused.load(Ordering::Relaxed);
        let starving = self.local.len() < needed;
        let wanted = if flushing || paused || starving {
            0.0
        } else {
            1.0
        };
        let step = 1.0 / fade_frames as f32;
        self.fade = if wanted > self.fade {
            (self.fade + step).min(1.0)
        } else {
            (self.fade - step).max(wanted)
        };
        if self.fade == 0.0 && flushing {
            self.local.clear();
            self.pipe.samples.lock().unwrap().clear();
            self.pipe.controls.flush.store(false, Ordering::Release);
        }
        // po wyciszeniu nie zużywamy próbek: zagrają, gdy będzie ich znów dość
        self.silent = self.fade == 0.0 || self.local.len() < usize::from(NUM_CHANNELS);

        let volume = amplitude(self.pipe.controls.volume.load(Ordering::Relaxed));
        if volume != self.target {
            self.target = volume;
            self.remaining = (self.rate * VOLUME_RAMP_MS / 1000).max(1);
            self.step = (volume - self.gain) / self.remaining as f32;
        }
        if self.remaining > 0 {
            self.remaining -= 1;
            self.gain = if self.remaining == 0 {
                self.target
            } else {
                self.gain + self.step
            };
        }
    }
}

impl Iterator for Feed {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        let first = self.channel == 0;
        if first {
            self.frame();
        }
        self.channel = (self.channel + 1) % NUM_CHANNELS;
        if self.silent {
            if first {
                self.meter.push(0.0, self.rate, false);
            }
            return Some(0.0);
        }
        let sample = self.local.pop_front().unwrap_or(0.0);
        self.pipe.consumed.fetch_add(1, Ordering::Relaxed);
        // poziom mierzymy przed regulacją głośności, żeby tło reagowało tak samo przy każdej głośności
        if first {
            self.meter.push(sample * self.fade, self.rate, false);
        }
        Some((sample * self.gain * self.fade).clamp(-1.0, 1.0))
    }
}

impl Source for Feed {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        u16::from(NUM_CHANNELS)
    }

    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

struct Device {
    _stream: OutputStream,
    pipe: Arc<Pipe>,
    rate: u32,
    name: Option<String>,
}

pub struct Output {
    device: Option<Device>,
    resampler: Option<Resampler>,
    controls: Arc<Controls>,
    eq: Equalizer,
    limiter: Limiter,
    output_name: String,
}

fn default_device_name() -> Option<String> {
    rodio::cpal::default_host()
        .default_output_device()?
        .name()
        .ok()
}

/// Nazwy wyjść audio w systemie oraz to domyślne.
pub fn outputs() -> (Vec<String>, Option<String>) {
    let host = rodio::cpal::default_host();
    let mut names: Vec<String> = host
        .output_devices()
        .into_iter()
        .flatten()
        .filter_map(|d| d.name().ok())
        .collect();
    names.dedup();
    (names, default_device_name())
}

/// Wybrane wyjście (puste oznacza domyślne). Najpierw 44,1 kHz bez przeliczania, inaczej to,
/// co proponuje urządzenie.
fn open_stream(name: &str) -> Result<OutputStream, rodio::StreamError> {
    let chosen = (!name.is_empty())
        .then(|| {
            rodio::cpal::default_host()
                .output_devices()
                .ok()?
                .find(|d| d.name().ok().as_deref() == Some(name))
        })
        .flatten();
    let builder = match chosen {
        Some(device) => OutputStreamBuilder::from_device(device),
        None => OutputStreamBuilder::from_default_device(),
    };
    builder
        .and_then(|builder| {
            builder
                .with_sample_rate(SAMPLE_RATE)
                .with_channels(u16::from(NUM_CHANNELS))
                .open_stream()
        })
        .or_else(|_| OutputStreamBuilder::open_default_stream())
}

impl Output {
    pub fn new(controls: Arc<Controls>, eq: Equalizer, output_name: String) -> Self {
        Self {
            device: None,
            resampler: None,
            controls,
            eq,
            limiter: Limiter::new(f64::from(SAMPLE_RATE)),
            output_name,
        }
    }

    fn device(&mut self) -> SinkResult<&Device> {
        if self.device.is_none() {
            let mut stream =
                open_stream(&self.output_name).map_err(|e| SinkError::ConnectionRefused(e.to_string()))?;
            stream.log_on_drop(false);
            let rate = stream.config().sample_rate();
            self.resampler = Resampler::new(SAMPLE_RATE, rate);
            let pipe = Arc::new(Pipe {
                samples: Mutex::new(VecDeque::new()),
                paused: AtomicBool::new(false),
                consumed: AtomicU64::new(0),
                controls: self.controls.clone(),
            });
            stream.mixer().add(Feed::new(pipe.clone(), rate));
            self.device = Some(Device {
                _stream: stream,
                pipe,
                rate,
                name: default_device_name(),
            });
        }
        Ok(self.device.as_ref().unwrap())
    }
}

impl Sink for Output {
    fn start(&mut self) -> SinkResult<()> {
        // po zmianie domyślnego urządzenia w Windows przechodzimy na nowe
        if self.output_name.is_empty()
            && self
                .device
                .as_ref()
                .is_some_and(|d| d.name != default_device_name())
        {
            self.device = None;
        }
        self.device()?.pipe.paused.store(false, Ordering::Relaxed);
        Ok(())
    }

    fn stop(&mut self) -> SinkResult<()> {
        // urządzenie zostaje otwarte; dźwięk tylko płynnie cichnie
        if let Some(device) = &self.device {
            device.pipe.paused.store(true, Ordering::Relaxed);
        }
        Ok(())
    }

    fn write(&mut self, packet: AudioPacket, converter: &mut Converter) -> SinkResult<()> {
        let mut samples = match packet {
            AudioPacket::Samples(samples) => samples,
            AudioPacket::Raw(_) => return Err(SinkError::InvalidParams("raw audio".into())),
        };
        // bez korektora sygnał przechodzi nietknięty
        if self.eq.process(&mut samples) {
            let gain = amplitude(self.controls.volume.load(Ordering::Relaxed));
            if gain > f32::EPSILON {
                self.limiter.process(&mut samples, 1.0 / f64::from(gain));
            }
        }
        let samples = converter.f64_to_f32(&samples);
        let rate = self.device()?.rate;
        let samples = match &mut self.resampler {
            Some(resampler) => resampler.process(&samples),
            None => samples,
        };
        let pipe = self.device()?.pipe.clone();
        pipe.samples.lock().unwrap().extend(samples);

        let limit = rate as usize * usize::from(NUM_CHANNELS) * QUEUE_AHEAD_MS / 1000;
        let mut progress = (pipe.consumed.load(Ordering::Relaxed), Instant::now());
        while pipe.samples.lock().unwrap().len() > limit && !pipe.paused.load(Ordering::Relaxed) {
            let consumed = pipe.consumed.load(Ordering::Relaxed);
            if consumed != progress.0 {
                progress = (consumed, Instant::now());
            } else if progress.1.elapsed() > Duration::from_secs(2) {
                // urządzenie przestało pobierać dźwięk (np. odłączone): otworzymy je od nowa
                self.device = None;
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(volume: u16) -> (Arc<Pipe>, Feed) {
        let mixer = Volume::new(volume);
        let pipe = Arc::new(Pipe {
            samples: Mutex::new(VecDeque::new()),
            paused: AtomicBool::new(false),
            consumed: AtomicU64::new(0),
            controls: mixer.controls(),
        });
        (pipe.clone(), Feed::new(pipe, 44100))
    }

    /// Największy skok między sąsiednimi próbkami lewego kanału: trzask to właśnie duży skok.
    fn largest_step(samples: &[f32]) -> f32 {
        samples
            .chunks_exact(2)
            .map(|f| f[0])
            .collect::<Vec<_>>()
            .windows(2)
            .fold(0.0, |m, w| m.max((w[1] - w[0]).abs()))
    }

    #[test]
    fn pause_skip_and_running_dry_never_click() {
        let (pipe, mut feed) = feed(u16::MAX);
        let push = |n: usize| pipe.samples.lock().unwrap().extend(std::iter::repeat_n(0.8f32, n));
        let mut take = |n: usize| (&mut feed).take(n).collect::<Vec<_>>();
        let mut heard = Vec::new();

        push(20_000);
        heard.extend(take(8_000));
        assert!(heard.last().unwrap() > &0.79);
        pipe.paused.store(true, Ordering::Relaxed);
        heard.extend(take(6_000));
        assert_eq!(*heard.last().unwrap(), 0.0);
        pipe.paused.store(false, Ordering::Relaxed);
        heard.extend(take(6_000));
        pipe.controls.flush();
        heard.extend(take(6_000));
        assert!(pipe.samples.lock().unwrap().is_empty());
        push(10_000);
        heard.extend(take(20_000)); // kończy się brakiem danych
        assert_eq!(*heard.last().unwrap(), 0.0);
        assert!(largest_step(&heard) < 0.002, "{}", largest_step(&heard));
    }

    /// Wymaga karty dźwiękowej, więc tylko ręcznie: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn system_output_is_heard() {
        let _ear = Listener::start();
        let mut stream = OutputStreamBuilder::open_default_stream().unwrap();
        stream.log_on_drop(false);
        // bardzo cichy ton (ok. -50 dB)
        stream.mixer().add(rodio::source::SineWave::new(220.0).amplify(0.003).take_duration(Duration::from_millis(1500)));
        std::thread::sleep(Duration::from_millis(1000));
        assert!(bands().iter().any(|l| *l > 0.0), "{:?}", bands());
    }
}
