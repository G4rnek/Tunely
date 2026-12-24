//! Okładki: pobierane w tle, zapisywane na dysku i dekodowane poza wątkiem okna.
//! Na wątku okna zostaje tylko przesłanie gotowych pikseli do karty graficznej.

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;

/// Przeważający kolor okładki: odcień 0–360 i nasycenie 0–1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoverColor {
    pub hue: f32,
    pub sat: f32,
    /// Średni kolor (żywe piksele ważą więcej): `--cover` w poprzedniej wersji.
    pub rgb: egui::Color32,
    /// Pięć głównych kolorów okładki (od najczęstszego), do płynnego tła.
    pub pal: [egui::Color32; 5],
}

/// Pięć głównych kolorów: proste k-średnich na miniaturze, potem lekko podbite, żeby nie były błotniste.
fn palette(small: &image::RgbaImage) -> [egui::Color32; 5] {
    let px: Vec<[f32; 3]> = small.pixels().map(|p| [p.0[0] as f32, p.0[1] as f32, p.0[2] as f32]).collect();
    if px.is_empty() {
        return [egui::Color32::from_rgb(60, 60, 70); 5];
    }
    let mut sorted = px.clone();
    sorted.sort_by(|a, b| (a[0] + a[1] + a[2]).total_cmp(&(b[0] + b[1] + b[2])));
    let mut c: Vec<[f32; 3]> = (0..5).map(|k| sorted[(k * 2 + 1) * sorted.len() / 10]).collect();
    let mut count = [0usize; 5];
    for _ in 0..8 {
        let mut sum = [[0.0f32; 3]; 5];
        count = [0; 5];
        for p in &px {
            let best = (0..5)
                .min_by(|&a, &b| {
                    let d = |q: &[f32; 3]| (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2);
                    d(&c[a]).total_cmp(&d(&c[b]))
                })
                .unwrap_or(0);
            for j in 0..3 {
                sum[best][j] += p[j];
            }
            count[best] += 1;
        }
        for k in 0..5 {
            if count[k] > 0 {
                c[k] = sum[k].map(|s| s / count[k] as f32);
            }
        }
    }
    let mut order: Vec<usize> = (0..5).collect();
    // żywe kolory przed szarymi: liczność ważona nasyceniem
    let weight = |k: usize| {
        let q = c[k];
        let sat = q[0].max(q[1]).max(q[2]) - q[0].min(q[1]).min(q[2]);
        count[k] as f32 * (0.35 + sat / 255.0)
    };
    order.sort_by(|&a, &b| weight(b).total_cmp(&weight(a)));
    let mut out = [egui::Color32::BLACK; 5];
    for (i, &k) in order.iter().enumerate() {
        let [r, g, b] = c[k];
        let mean = (r + g + b) / 3.0;
        // nasycenie ×1,35 i jasność co najmniej ~90, żeby tło było kolorowe, a nie czarne
        let s = |v: f32| (mean + (v - mean) * 1.35).clamp(0.0, 255.0);
        let (r, g, b) = (s(r), s(g), s(b));
        let lift = (90.0 / r.max(g).max(b).max(1.0)).max(1.0).min(3.0);
        out[i] = egui::Color32::from_rgb((r * lift).min(255.0) as u8, (g * lift).min(255.0) as u8, (b * lift).min(255.0) as u8);
    }
    out
}

enum Slot {
    Loading,
    Ready(TextureHandle, Instant),
    Failed(Instant),
}

struct Decoded {
    key: String,
    image: Option<ColorImage>,
    color: Option<CoverColor>,
}

pub struct Images {
    slots: HashMap<String, Slot>,
    colors: HashMap<String, CoverColor>,
    tx: Sender<Decoded>,
    rx: Receiver<Decoded>,
    http: reqwest::Client,
    limit: Arc<Semaphore>,
    rt: tokio::runtime::Handle,
    ctx: egui::Context,
    last_sweep: Instant,
}

fn disk_path(url: &str) -> PathBuf {
    let hash = Sha256::digest(url.as_bytes());
    let name: String = hash[..16].iter().map(|b| format!("{b:02x}")).collect();
    crate::storage::art_dir().join(name)
}

async fn fetch(http: &reqwest::Client, url: &str) -> Option<Vec<u8>> {
    let path = disk_path(url);
    if let Ok(bytes) = tokio::fs::read(&path).await {
        return Some(bytes);
    }
    // tylko serwery okładek Spotify; nic innego nie pobieramy
    if !(url.starts_with("https://i.scdn.co/") || url.contains(".spotifycdn.com/") || url.starts_with("https://mosaic.scdn.co/")
        || url.starts_with("https://image-cdn-") || url.contains(".scdn.co/"))
    {
        return None;
    }
    let bytes = http
        .get(url)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .bytes()
        .await
        .ok()?
        .to_vec();
    let _ = tokio::fs::create_dir_all(crate::storage::art_dir()).await;
    let _ = tokio::fs::write(&path, &bytes).await;
    Some(bytes)
}

/// Odcień i nasycenie motywu z tych samych pięciu kolorów, z których powstaje płynne tło
/// (inaczej tło było np. zielone, a motyw szaro-pomarańczowy).
fn tone(pal: &[egui::Color32; 5]) -> (f32, f32) {
    // pierwsze kolory zajmują w tle najwięcej miejsca
    const SHARE: [f32; 5] = [1.0, 0.8, 0.55, 0.4, 0.3];
    let colors: [(f32, f32, f32); 5] = std::array::from_fn(|i| {
        let [r, g, b] = [pal[i].r(), pal[i].g(), pal[i].b()].map(f32::from);
        let max = r.max(g).max(b);
        let chroma = max - r.min(g).min(b);
        if chroma < 1.0 {
            return (0.0, 0.0, 0.0);
        }
        let turn = if max == r {
            (g - b) / chroma
        } else if max == g {
            2.0 + (b - r) / chroma
        } else {
            4.0 + (r - g) / chroma
        };
        ((turn * 60.0 + 360.0) % 360.0, chroma / max, SHARE[i] * chroma / 255.0)
    });
    let best = colors.iter().copied().fold((0.0, 0.0, 0.0), |a, c| if c.2 > a.2 { c } else { a });
    // same szarości: motyw prawie neutralny
    if best.2 < 0.04 {
        return (25.0, 0.05);
    }
    // uśredniamy z kolorami o podobnym odcieniu
    let (mut x, mut y, mut sat, mut sum) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for (hue, s, weight) in colors {
        let apart = ((hue - best.0 + 540.0) % 360.0 - 180.0).abs();
        if apart <= 35.0 {
            x += hue.to_radians().cos() * weight;
            y += hue.to_radians().sin() * weight;
            sat += s * weight;
            sum += weight;
        }
    }
    // lekko podbite nasycenie, żeby przygaszone okładki też wyraźnie barwiły motyw
    ((y.atan2(x).to_degrees() + 360.0) % 360.0, (sat / sum * 1.4).clamp(0.35, 1.0))
}

fn dominant(small: &image::RgbaImage) -> CoverColor {
    let mut avg = [0.0f32; 4];
    for p in small.pixels() {
        let [r, g, b, _] = p.0.map(f32::from);
        let sat = r.max(g).max(b) - r.min(g).min(b);
        let k = 1.0 + sat * sat / 800.0;
        avg[0] += r * k;
        avg[1] += g * k;
        avg[2] += b * k;
        avg[3] += k;
    }
    let w = avg[3].max(1.0);
    let rgb = egui::Color32::from_rgb((avg[0] / w).round() as u8, (avg[1] / w).round() as u8, (avg[2] / w).round() as u8);
    let pal = palette(small);
    let (hue, sat) = tone(&pal);
    CoverColor { hue, sat, rgb, pal }
}

#[cfg(test)]
mod tone_tests {
    use super::*;

    #[test]
    fn theme_follows_the_background_colors() {
        let gray = egui::Color32::from_rgb(120, 118, 116);
        let green = egui::Color32::from_rgb(90, 130, 100);
        let (hue, sat) = tone(&[green, gray, green, gray, gray]);
        assert!((120.0..150.0).contains(&hue) && sat >= 0.35, "{hue} {sat}");
        assert_eq!(tone(&[gray; 5]), (25.0, 0.05));
    }
}
fn to_color_image(img: &image::RgbaImage) -> ColorImage {
    ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw())
}

/// Dekodowanie i przygotowanie obrazka (na wątku roboczym).
fn decode(bytes: &[u8], max: u32, blur: bool) -> Option<(ColorImage, CoverColor)> {
    let img = image::load_from_memory(bytes).ok()?;
    let small = img.thumbnail_exact(20, 20).to_rgba8();
    let color = dominant(&small);
    if blur {
        // rozmyte tło liczymy raz, na małym obrazku; karta graficzna tylko je rozciąga
        let base = img.thumbnail(96, 96).to_rgba8();
        let mut blurred = image::imageops::blur(&base, 7.0);
        // `blur(7px) saturate(1.5) brightness(.5)` z pierwotnej wersji
        for p in blurred.pixels_mut() {
            let [r, g, b] = [f32::from(p.0[0]), f32::from(p.0[1]), f32::from(p.0[2])];
            let lum = 0.213 * r + 0.715 * g + 0.072 * b;
            for (c, v) in p.0[..3].iter_mut().zip([r, g, b]) {
                *c = ((lum + (v - lum) * 1.5).clamp(0.0, 255.0) * 0.82) as u8;
            }
        }
        return Some((to_color_image(&blurred), color));
    }
    let img = if img.width() > max { img.thumbnail(max, max) } else { img };
    Some((to_color_image(&img.to_rgba8()), color))
}

impl Images {
    pub fn new(ctx: egui::Context, rt: tokio::runtime::Handle, http: reqwest::Client) -> Self {
        let (tx, rx) = channel();
        Self {
            slots: HashMap::new(),
            colors: HashMap::new(),
            tx,
            rx,
            http,
            limit: Arc::new(Semaphore::new(6)),
            rt,
            ctx,
            last_sweep: Instant::now(),
        }
    }

    /// Odbiera gotowe obrazki; wywoływane raz na klatkę.
    pub fn pump(&mut self) {
        while let Ok(done) = self.rx.try_recv() {
            let slot = match done.image {
                Some(image) => {
                    let texture = self.ctx.load_texture(&done.key, image, TextureOptions::LINEAR);
                    Slot::Ready(texture, Instant::now())
                }
                None => Slot::Failed(Instant::now()),
            };
            if let Some(color) = done.color {
                let url = done.key.strip_prefix("blur:").unwrap_or(&done.key).split('\u{1}').next().unwrap_or_default().to_string();
                self.colors.insert(url, color);
            }
            self.slots.insert(done.key, slot);
        }
        // okładek nieoglądanych od kilku minut nie trzymamy w pamięci karty
        if self.last_sweep.elapsed() > Duration::from_secs(60) {
            self.last_sweep = Instant::now();
            self.slots.retain(|_, slot| match slot {
                Slot::Ready(_, used) => used.elapsed() < Duration::from_secs(300),
                Slot::Failed(at) => at.elapsed() < Duration::from_secs(60),
                Slot::Loading => true,
            });
        }
    }

    fn request(&mut self, key: String, url: String, max: u32, blur: bool) {
        self.slots.insert(key.clone(), Slot::Loading);
        let (http, tx, limit, ctx) = (self.http.clone(), self.tx.clone(), self.limit.clone(), self.ctx.clone());
        self.rt.spawn(async move {
            let _permit = limit.acquire_owned().await;
            let bytes = fetch(&http, &url).await;
            let decoded = match bytes {
                Some(bytes) => {
                    let decoded = tokio::task::spawn_blocking(move || decode(&bytes, max, blur)).await.ok().flatten();
                    if decoded.is_none() {
                        // uszkodzony plik pobierzemy od nowa przy następnej próbie
                        let _ = tokio::fs::remove_file(disk_path(&url)).await;
                    }
                    decoded
                }
                None => None,
            };
            let (image, color) = match decoded {
                Some((image, color)) => (Some(image), Some(color)),
                None => (None, None),
            };
            let _ = tx.send(Decoded { key, image, color });
            ctx.request_repaint();
        });
    }

    fn lookup(&mut self, key: &str, url: &str, max: u32, blur: bool) -> Option<TextureHandle> {
        match self.slots.get_mut(key) {
            Some(Slot::Ready(texture, used)) => {
                *used = Instant::now();
                Some(texture.clone())
            }
            Some(Slot::Loading) => None,
            Some(Slot::Failed(at)) => {
                // nieudane pobranie ponawiamy dopiero po chwili
                if at.elapsed() > Duration::from_secs(30) {
                    self.request(key.to_string(), url.to_string(), max, blur);
                }
                None
            }
            None => {
                self.request(key.to_string(), url.to_string(), max, blur);
                None
            }
        }
    }

    /// Tekstura okładki (pobierana przy pierwszym użyciu). `max` to największy bok w pikselach.
    pub fn get(&mut self, url: &str, max: u32) -> Option<TextureHandle> {
        // osobna tekstura na każdy rozmiar: miniatura 64 px nie może zastąpić dużej okładki
        let max = [64, 128, 256, 384, 640].into_iter().find(|b| *b >= max).unwrap_or(640);
        self.lookup(&format!("{url}\u{1}{max}"), url, max, false)
    }

    /// Kolor okładki, gdy już ją pobrano (inaczej zleca pobranie).
    pub fn color(&mut self, url: &str) -> Option<CoverColor> {
        if let Some(c) = self.colors.get(url) {
            return Some(*c);
        }
        self.get(url, 64);
        None
    }

    /// Pobiera z wyprzedzeniem (np. okładkę następnego utworu).
    pub fn warm(&mut self, url: &str, max: u32) {
        let _ = self.get(url, max);
    }

    pub fn clear(&mut self) {
        self.slots.clear();
        self.colors.clear();
    }
}
