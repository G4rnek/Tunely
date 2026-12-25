//! Przejście do widoku z tekstem i z powrotem: nowy widok pokazuje się w kształcie jak z Pixela
//! (kwiatek, ciasteczko, koniczyna…), który chwilę się obraca i rozrasta na całe okno.
//!
//! Przed zmianą widoku robimy zrzut okna. Przy wejściu rysujemy stary obraz *na zewnątrz* kształtu
//! (w środku widać żywy widok z tekstem), przy wyjściu *w środku* kurczącego się kształtu.

use eframe::egui::{self, Color32, Mesh, Pos2, Rect, pos2, vec2};
use std::f32::consts::TAU;
use std::sync::Arc;

const SECONDS: f32 = 0.6;
/// Obrót kształtu w radianach na sekundę (ok. 420°/s, zmierzone na wzorze).
const SPIN: f32 = 7.4;
/// Punkty obrysu.
const STEPS: usize = 360;
/// Gdy zrzut nie nadejdzie w tym czasie, widok zmienia się bez animacji.
const WAIT: f64 = 0.4;

/// (czas 0–1, średnica względem wysokości okna); ostatni etap dobiega do przykrycia całego okna.
const KEYS: [(f32, f32); 5] = [(0.0, 0.0), (0.18, 0.60), (0.32, 0.62), (0.66, 0.38), (0.73, 0.42)];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Shape {
    /// Zaokrąglone płatki z łagodnymi wcięciami.
    Flower(u8),
    /// Gładkie fale na brzegu koła: ciasteczko, słoneczko.
    Cookie(u8, f32),
    Clover,
    Squircle,
}

const SHAPES: [Shape; 8] = [
    Shape::Flower(5),
    Shape::Flower(6),
    Shape::Cookie(7, 0.07),
    Shape::Cookie(9, 0.06),
    Shape::Cookie(12, 0.05),
    Shape::Cookie(8, 0.11),
    Shape::Clover,
    Shape::Squircle,
];

/// Płatek 0–1: jak `|cos x|^sharp`, ale dno wcięcia jest zaokrąglone, bez ostrego szpica.
fn petal(x: f32, sharp: f32) -> f32 {
    const ROUND: f32 = 0.06;
    let c = x.cos();
    (((c * c + ROUND) / (1.0 + ROUND)).powf(sharp / 2.0) - (ROUND / (1.0 + ROUND)).powf(sharp / 2.0)) / (1.0 - (ROUND / (1.0 + ROUND)).powf(sharp / 2.0))
}

/// Promień (najwyżej 1) w kierunku `a`.
fn radius(shape: Shape, a: f32) -> f32 {
    match shape {
        Shape::Flower(n) => 0.66 + 0.34 * petal(a * f32::from(n) / 2.0, 0.55),
        Shape::Cookie(n, depth) => 1.0 - depth + depth * (a * f32::from(n)).cos(),
        Shape::Clover => 0.62 + 0.38 * petal(a * 2.0, 0.6),
        Shape::Squircle => (a.cos().powi(4) + a.sin().powi(4)).powf(-0.25) / 2.0_f32.powf(0.25),
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Średnica w chwili `t` (0–1); `cover` to średnica, przy której kształt przykrywa całe okno.
fn size(t: f32, cover: f32) -> f32 {
    let last = KEYS[KEYS.len() - 1];
    if t >= last.0 {
        let k = ((t - last.0) / (1.0 - last.0)).clamp(0.0, 1.0);
        return last.1 + (cover - last.1) * k * k;
    }
    let i = KEYS.iter().rposition(|key| key.0 <= t).unwrap_or(0);
    let (a, b) = (KEYS[i], KEYS[i + 1]);
    a.1 + (b.1 - a.1) * smooth((t - a.0) / (b.0 - a.0))
}

/// Obraz `tex` rozciągnięty na `screen`, widoczny tylko w kształcie (`inside`) albo tylko poza nim.
#[allow(clippy::too_many_arguments)]
fn mesh(tex: egui::TextureId, screen: Rect, shape: Shape, r: f32, turn: f32, inside: bool) -> Mesh {
    let mut mesh = Mesh::with_texture(tex);
    let center = screen.center();
    let far = screen.size().length() * 2.0;
    let mut push = |at: Pos2, color: Color32| {
        let uv = pos2((at.x - screen.left()) / screen.width(), (at.y - screen.top()) / screen.height());
        mesh.vertices.push(egui::epaint::Vertex { pos: at, uv, color });
    };
    if inside {
        push(center, Color32::WHITE);
    }
    for i in 0..STEPS {
        let a = i as f32 / STEPS as f32 * TAU;
        let dir = vec2((a + turn).cos(), (a + turn).sin());
        let edge = r * radius(shape, a);
        // dwa pierścienie co 1 px dają wygładzony brzeg
        if inside {
            push(center + dir * edge, Color32::WHITE);
            push(center + dir * (edge + 1.0), Color32::TRANSPARENT);
        } else {
            push(center + dir * edge, Color32::TRANSPARENT);
            push(center + dir * (edge + 1.0), Color32::WHITE);
            push(center + dir * far, Color32::WHITE);
        }
    }
    let n = STEPS as u32;
    for i in 0..n {
        let j = (i + 1) % n;
        let (first, per) = if inside { (1, 2) } else { (0, 3) };
        let at = |k: u32, ring: u32| first + k * per + ring;
        if inside {
            mesh.indices.extend([0, at(i, 0), at(j, 0)]);
        }
        for ring in 0..per - 1 {
            mesh.indices.extend([at(i, ring), at(i, ring + 1), at(j, ring + 1)]);
            mesh.indices.extend([at(i, ring), at(j, ring + 1), at(j, ring)]);
        }
    }
    mesh
}

struct Running {
    shot: egui::TextureHandle,
    entering: bool,
    shape: Shape,
    /// Postęp 0–1; liczony klatkami, żeby wolna pierwsza klatka nie zjadła animacji.
    t: f32,
}

#[derive(Default)]
pub struct Reveal {
    /// Zamówiona zmiana widoku (czy wejście, kiedy): czeka na zrzut.
    waiting: Option<(bool, f64)>,
    /// Tu egui odkłada zamówiony zrzut.
    shot: Arc<egui::mutex::Mutex<Option<Arc<egui::ColorImage>>>>,
    running: Option<Running>,
    last: Option<Shape>,
}

impl Reveal {
    pub fn busy(&self) -> bool {
        self.waiting.is_some()
    }

    fn pick(&mut self) -> Shape {
        let mut shape = SHAPES[rand::random::<u32>() as usize % SHAPES.len()];
        if Some(shape) == self.last {
            shape = SHAPES[(SHAPES.iter().position(|s| *s == shape).unwrap_or(0) + 1) % SHAPES.len()];
        }
        self.last = Some(shape);
        shape
    }

    /// Zamawia zrzut; zmianę widoku trzeba zrobić, gdy `poll` ją odda.
    pub fn start(&mut self, ctx: &egui::Context, entering: bool) {
        self.running = None;
        self.waiting = Some((entering, ctx.input(|i| i.time)));
        // nowe miejsce przy każdym zamówieniu: spóźniony zrzut z poprzedniego nie może się tu dostać
        self.shot = Arc::default();
        let (slot, wake) = (self.shot.clone(), ctx.clone());
        ctx.request_screenshot(move |image| {
            *slot.lock() = Some(image);
            wake.request_repaint();
        });
        ctx.request_repaint();
    }

    /// Przed rysowaniem klatki. `Some((wejście, z animacją))`: teraz zmień widok.
    pub fn poll(&mut self, ctx: &egui::Context) -> Option<(bool, bool)> {
        let (entering, asked) = self.waiting?;
        let shot = self.shot.lock().take();
        if let Some(image) = shot {
            self.waiting = None;
            let shape = self.pick();
            let shot = ctx.load_texture("reveal", image, egui::TextureOptions::LINEAR);
            self.running = Some(Running { shot, entering, shape, t: 0.0 });
            return Some((entering, true));
        }
        if ctx.input(|i| i.time) - asked > WAIT {
            self.waiting = None;
            return Some((entering, false));
        }
        ctx.request_repaint();
        None
    }

    /// Po narysowaniu klatki: stary obraz na wierzchu, przycięty kształtem.
    pub fn paint(&mut self, ctx: &egui::Context) {
        let Some(run) = self.running.as_mut() else { return };
        // wyjście to to samo od końca
        let t = if run.entering { run.t } else { 1.0 - run.t };
        let screen = ctx.content_rect();
        let smallest = (0..STEPS).map(|i| radius(run.shape, i as f32 / STEPS as f32 * TAU)).fold(1.0f32, f32::min);
        let cover = screen.size().length() / smallest / screen.height();
        let r = size(t, cover) * screen.height() / 2.0;
        let turn = t * SECONDS * SPIN;
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("reveal")));
        painter.add(egui::Shape::mesh(mesh(run.shot.id(), screen, run.shape, r, turn, !run.entering)));
        run.t += ctx.input(|i| i.stable_dt).min(1.0 / 30.0) / SECONDS;
        if run.t >= 1.0 {
            self.running = None;
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_stay_within_bounds() {
        for shape in SHAPES {
            for i in 0..STEPS {
                let r = radius(shape, i as f32 / STEPS as f32 * TAU);
                assert!((0.4..=1.001).contains(&r), "{shape:?}: {r}");
            }
        }
    }

    #[test]
    fn size_starts_at_zero_and_ends_covering_the_window() {
        assert_eq!(size(0.0, 3.0), 0.0);
        assert!((size(1.0, 3.0) - 3.0).abs() < 1e-5);
    }

    #[test]
    fn meshes_do_not_overlap_themselves() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        for shape in SHAPES {
            for inside in [true, false] {
                let m = mesh(egui::TextureId::default(), screen, shape, 150.0, 0.4, inside);
                // wszystkie trójkąty skręcają w tę samą stronę
                let areas: Vec<f32> = m
                    .indices
                    .chunks(3)
                    .map(|t| {
                        let [a, b, c] = [0, 1, 2].map(|k| m.vertices[t[k] as usize].pos);
                        (b - a).x * (c - a).y - (b - a).y * (c - a).x
                    })
                    .collect();
                assert!(areas.iter().all(|a| *a >= -0.05) || areas.iter().all(|a| *a <= 0.05), "{shape:?} {inside}");
            }
        }
    }
}
