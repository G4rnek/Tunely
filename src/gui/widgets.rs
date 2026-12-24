//! Własne kontrolki rysowane bezpośrednio: wyglądają jak w poprzedniej wersji, a nie jak
//! domyślne przyciski egui.

use super::images::Images;
use super::theme::{Palette, bold, icon, paint, serif};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Rect, Response, RichText, Sense, Stroke, Ui, Vec2, load::SizedTexture,
};

/// Płynne przejście po najechaniu (`transition: .15s`): 0 → 1.
pub fn hover_t(ui: &Ui, id: egui::Id, hovered: bool) -> f32 {
    ui.ctx().animate_bool_with_time(id.with("hov"), hovered, 0.15)
}

/// `.ib`: przycisk z samą ikoną; po najechaniu tło `hover` z rogami 9 px i jaśniejsza ikona,
/// po naciśnięciu lekko się zmniejsza, włączony ma kolor akcentu.
pub fn icon_button(ui: &mut Ui, p: &Palette, glyph: &str, size: f32, on: bool, tip: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size + 16.0), Sense::click());
    let t = hover_t(ui, response.id, response.hovered());
    // Material 3 Expressive: okrągła warstwa stanu, która przy naciśnięciu „spłaszcza się” w kwadrat
    // o zaokrąglonych rogach i sprężyście wraca do koła
    let press = press_k(ui, response.id, response.is_pointer_button_down_on());
    let rect = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.06 * press));
    if t > 0.0 || press > 0.01 {
        ui.painter().rect_filled(rect, morph_radius(rect, 10.0, press), p.text.gamma_multiply(0.09 * t.max(press.min(1.0))));
    }
    let color = if on { p.accent } else { lerp_color(p.muted, p.text, t) };
    paint(ui.painter(), rect.center(), size * (1.0 - 0.06 * press), glyph, color);
    hand(&response);
    if tip.is_empty() { response } else { response.on_hover_text(tip) }
}
/// Miękka poświata tekstu: kilka pierścieni lekko przesuniętych, przezroczystych kopii pod napisem.
pub fn glow_text(painter: &egui::Painter, pos: egui::Pos2, galley: &std::sync::Arc<egui::Galley>, color: Color32) {
    if !super::theme::glow_on(painter.ctx()) {
        return;
    }
    for (r, a) in [(3.0_f32, 0.03_f32), (1.8, 0.05), (0.9, 0.07)] {
        for k in 0..8 {
            let ang = k as f32 / 8.0 * std::f32::consts::TAU;
            painter.add(egui::Shape::galley_with_override_text_color(
                pos + egui::vec2(ang.cos(), ang.sin()) * r,
                galley.clone(),
                color.gamma_multiply(a),
            ));
        }
    }
}

/// Okrągły przycisk odtwarzania w kolorze akcentu.
pub fn play_button(ui: &mut Ui, p: &Palette, playing: bool, size: f32, tip: &str) -> Response {
    let fill = (p.accent, p.accent_h, p.on_accent);
    round_play(ui, playing, false, false, size, tip, fill, (p.text, p.bg))
}

/// Jak `play_button`, ale w trakcie ładowania kształt wraca do koła, żeby okrągły wskaźnik pasował.
pub fn play_button_busy(ui: &mut Ui, p: &Palette, playing: bool, busy: bool, size: f32, tip: &str) -> Response {
    // pasek odtwarzacza: po zatrzymaniu biała, miękko pofalowana plama z czarnym znakiem „play”
    // ładowanie wygląda jak zatrzymanie: bez kropek, biała plama z trójkątem
    round_play(ui, playing && !busy, false, true, size, tip, (p.accent, p.accent_h, p.on_accent), (p.text, p.bg))
}

fn round_play(ui: &mut Ui, playing: bool, busy: bool, blob: bool, size: f32, tip: &str, (fill, hover, glyph_color): (Color32, Color32, Color32), (rest_fill, rest_glyph): (Color32, Color32)) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let grow = if response.hovered() { 1.04 } else { 1.0 };
    // jak w Google: okrąg zmienia się w „stokrotkę” (zafalowany brzeg) i przy tym się obraca
    let m = ui.ctx().animate_bool_with_time_and_easing(response.id.with("morph"), playing && !busy, 0.5, ease);
    let color = if response.hovered() { hover } else { fill };
    // stan zatrzymany (tylko pasek): biała plama zamiast okręgu w kolorze akcentu
    let rest = if blob && !busy { ui.ctx().animate_bool_with_time(response.id.with("rest"), !playing, 0.35) } else { 0.0 };
    let (color, glyph_color) = if rest > 0.0 {
        (lerp_color(color, rest_fill, rest), lerp_color(glyph_color, rest_glyph, rest))
    } else {
        (color, glyph_color)
    };
    if super::theme::glow_on(ui.ctx()) {
        for (k, a) in [(1.36, 0.035), (1.2, 0.055), (1.08, 0.08)] {
            ui.painter().circle_filled(rect.center(), size / 2.0 * grow * k, color.gamma_multiply(a));
        }
    }
    // przyciski na stronach (nie pasek): w pauzie zaokrąglony kwadrat („squircle” z Pixela),
    // przy graniu sprężyście przechodzi w falujące koło
    let squircle = |a: f32| -> f32 { (a.cos().abs().powi(4) + a.sin().abs().powi(4)).powf(-0.25) * 0.9 };
    if !blob && !busy {
        const N: usize = 96;
        let k = ui.ctx().animate_bool_with_time_and_easing(response.id.with("sq"), playing, 0.6, spring);
        let press = press_k(ui, response.id, response.is_pointer_button_down_on());
        let base = size / 2.0 * grow * (1.0 - 0.05 * press);
        let spin_id = response.id.with("spin");
        let now = ui.input(|i| i.time);
        let (mut spin, last): (f32, f64) = ui.ctx().data(|d| d.get_temp(spin_id)).unwrap_or((0.0, now));
        if playing {
            spin += (now - last).clamp(0.0, 0.05) as f32 * 0.4;
            next_frame(ui.ctx());
        }
        ui.ctx().data_mut(|d| d.insert_temp(spin_id, (spin, now)));
        let points: Vec<egui::Pos2> = (0..N)
            .map(|i| {
                let a = i as f32 / N as f32 * std::f32::consts::TAU;
                let cookie = 0.96 + 0.04 * (9.0 * (a - spin)).cos();
                let r = base * (squircle(a) * (1.0 - k) + cookie * k);
                rect.center() + egui::vec2(a.cos(), a.sin()) * r
            })
            .collect();
        if k > 0.001 && k < 0.999 {
            ui.ctx().request_repaint();
        }
        gradient_fill(ui.painter(), &points, |_| color);
    } else if m <= 0.001 && rest <= 0.001 {
        ui.painter().circle_filled(rect.center(), size / 2.0 * grow, color);
    } else {
        const N: usize = 96;
        const PETALS: f32 = 8.0;
        let base = size / 2.0 * grow;
        // po wejściu obrót trwa, dopóki gra muzyka (kąt się kumuluje, więc bez skoków przy zatrzymaniu)
        let spin_id = response.id.with("spin");
        let now = ui.input(|i| i.time);
        let (mut spin, last): (f32, f64) = ui.ctx().data(|d| d.get_temp(spin_id)).unwrap_or((0.0, now));
        let dt = (now - last).clamp(0.0, 0.05) as f32;
        if playing && !busy {
            spin += dt * 0.5 * m;
            next_frame(ui.ctx());
        } else if spin.abs() > 0.0005 {
            // pauza: obrót płynnie wraca w drugą stronę
            spin *= (-dt * 5.0).exp();
            ui.ctx().request_repaint();
        } else {
            spin = 0.0;
        }
        ui.ctx().data_mut(|d| d.insert_temp(spin_id, (spin, now)));
        let turn = m * std::f32::consts::TAU / PETALS * 1.5 + spin;
        let points: Vec<egui::Pos2> = (0..N)
            .map(|i| {
                let a = i as f32 / N as f32 * std::f32::consts::TAU;
                let daisy = 1.0 - 0.07 + 0.07 * (PETALS * a - turn * PETALS).cos();
                // plama: pięć łagodnych, nieregularnych wypukłości
                let blobby = 0.96 + 0.035 * (5.0 * a + 0.6).cos() + 0.018 * (3.0 * a + 1.9).cos();
                let r = base * (blobby * rest.min(1.0 - m) + daisy * m + (1.0 - rest.min(1.0 - m) - m).max(0.0));
                rect.center() + egui::vec2(a.cos(), a.sin()) * r
            })
            .collect();
        ui.painter().add(egui::Shape::convex_polygon(points, color, egui::Stroke::NONE));
    }
    if busy {
        // ładowanie: trzy podskakujące kropki zamiast ikony
        let t = ui.input(|i| i.time) as f32;
        for k in 0..3 {
            let phase = (t * 3.2 - k as f32 * 0.45).rem_euclid(std::f32::consts::TAU);
            let lift = phase.sin().max(0.0);
            let c = rect.center() + egui::vec2((k as f32 - 1.0) * size * 0.2, -lift * size * 0.14);
            ui.painter().circle_filled(c, size * 0.065 * (1.0 + 0.25 * lift), glyph_color.gamma_multiply(0.55 + 0.45 * lift));
        }
        next_frame(ui.ctx());
    } else {
        let glyph = if playing { icon::PAUSE } else { icon::PLAY };
        paint(ui.painter(), rect.center() + egui::vec2(if playing { 0.0 } else { size * 0.02 }, 0.0), size * 0.42, glyph, glyph_color);
    }
    response.on_hover_text(tip)
}

/// `.round`: okrągły przycisk 34 px na półprzezroczystym tle (wstecz / dalej); wyłączony ma 40% krycia.
pub fn round_button(ui: &mut Ui, p: &Palette, glyph: &str, tip: &str, enabled: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(34.0), if enabled { Sense::click() } else { Sense::hover() });
    let hovered = enabled && response.hovered();
    let t = hover_t(ui, response.id, hovered);
    let press = press_k(ui, response.id, enabled && response.is_pointer_button_down_on());
    let fade = if enabled { 1.0 } else { 0.38 };
    // tonalny okrągły przycisk Material 3; naciśnięty zmienia się w zaokrąglony kwadrat
    let r = Rect::from_center_size(rect.center(), Vec2::splat(34.0 * (1.0 - 0.05 * press)));
    ui.painter().rect_filled(r, morph_radius(r, 10.0, press), mix(p.text, 0.08 * t, p.card2).gamma_multiply(fade));
    paint(ui.painter(), rect.center(), 18.0, glyph, p.text.gamma_multiply(fade));
    if enabled {
        hand(&response);
        response.on_hover_text(tip)
    } else {
        response
    }
}

/// `.tb`: kwadratowy przycisk 34 px z ikoną (ustawienia); `on` = akcent.
pub fn tb_button(ui: &mut Ui, p: &Palette, glyph: &str, on: bool, tip: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
    let t = hover_t(ui, response.id, response.hovered());
    let press = press_k(ui, response.id, response.is_pointer_button_down_on());
    let lit = ui.ctx().animate_bool_with_time(response.id.with("on"), on, 0.25);
    if t > 0.0 || press > 0.01 || lit > 0.0 {
        let shape = morph_radius(rect, 10.0, press);
        ui.painter().rect_filled(rect, shape, p.sc.gamma_multiply(lit));
        ui.painter().rect_filled(rect, shape, p.text.gamma_multiply(0.09 * t.max(press.min(1.0))));
    }
    let color = lerp_color(lerp_color(p.muted, p.text, t), p.on_sc, lit);
    paint(ui.painter(), rect.center(), 18.0, glyph, color);
    hand(&response);
    response.on_hover_text(tip)
}

/// `.devpill`: „Odtwarzanie na …” w kolorze akcentu.
pub fn dev_pill(ui: &mut Ui, p: &Palette, text: &str) -> Response {
    let font = FontId::new(12.5, bold());
    let max_text = 230.0 - 24.0 - 18.0 - 7.0;
    let galley = elided(ui, text, font, p.accent, max_text);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(24.0 + 18.0 + 7.0 + galley.size().x, 30.0), Sense::click());
    let lift = if response.hovered() { 1.15 } else { 1.0 };
    let color = Color32::from_rgb(
        (p.accent.r() as f32 * lift).min(255.0) as u8,
        (p.accent.g() as f32 * lift).min(255.0) as u8,
        (p.accent.b() as f32 * lift).min(255.0) as u8,
    );
    ui.painter().rect_filled(rect, CornerRadius::same(15), p.accent_soft);
    paint(ui.painter(), rect.left_center() + egui::vec2(12.0 + 9.0, 0.0), 18.0, icon::SPEAKER, color);
    let at = egui::pos2(rect.left() + 12.0 + 18.0 + 7.0, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley_with_override_text_color(at, galley, color);
    hand(&response);
    response
}
pub fn paint_spark(ui: &Ui, p: &Palette, rect: Rect, hovered: bool) {
    // przy najechaniu obraca się o -8° i lekko rośnie (sprężyście, 0,45 s)
    let id = ui.scope_id().with(("spark", rect.min.x as i32, rect.min.y as i32));
    let t = ui.ctx().animate_bool_with_time_and_easing(id, hovered, 0.45, egui::emath::easing::back_out);
    let scale = 1.0 + 0.06 * t;
    let angle = -8f32.to_radians() * t;
    let c = rect.center();
    let s = rect.width() / 24.0 * scale;
    let (sin, cos) = angle.sin_cos();
    let at = |x: f32, y: f32| {
        let (dx, dy) = ((x - 12.0) * s, (y - 12.0) * s);
        egui::pos2(c.x + dx * cos - dy * sin, c.y + dx * sin + dy * cos)
    };
    let points = rounded_points(6.5, 24.0, &at);
    // wielokąt z wygładzonymi krawędziami (siatka gradientu była poszarpana)
    ui.painter().add(egui::Shape::convex_polygon(points, p.accent, Stroke::NONE));
    let ink = p.on_accent;
    let wave = Stroke::new(2.2 * s, ink);
    for (x, a, b) in [(6.5, 10.0, 14.0), (10.2, 6.5, 17.5), (13.9, 8.5, 15.5), (17.5, 10.8, 13.2)] {
        ui.painter().line_segment([at(x, a), at(x, b)], wave);
        for y in [a, b] {
            ui.painter().circle_filled(at(x, y), 1.1 * s, ink);
        }
    }
}

/// Obrys zaokrąglonego kwadratu `size`×`size` (w układzie 0..size), przeliczony przez `at`.
fn rounded_points(radius: f32, size: f32, at: &dyn Fn(f32, f32) -> egui::Pos2) -> Vec<egui::Pos2> {
    let corners = [(size - radius, radius, -90.0), (size - radius, size - radius, 0.0), (radius, size - radius, 90.0), (radius, radius, 180.0)];
    let mut points = Vec::new();
    for (cx, cy, start) in corners {
        for i in 0..=6 {
            let a = (start + 15.0 * i as f32).to_radians();
            points.push(at(cx + radius * a.cos(), cy + radius * a.sin()));
        }
    }
    points
}

/// Wypukły wielokąt wypełniony kolorem zależnym od położenia (gradient).
pub fn gradient_fill(painter: &egui::Painter, points: &[egui::Pos2], color: impl Fn(egui::Pos2) -> Color32) {
    if points.len() < 3 {
        return;
    }
    let mut mesh = egui::Mesh::default();
    let center = points.iter().fold(egui::Vec2::ZERO, |a, p| a + p.to_vec2()) / points.len() as f32;
    mesh.colored_vertex(center.to_pos2(), color(center.to_pos2()));
    for p in points {
        mesh.colored_vertex(*p, color(*p));
    }
    let n = points.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Zaokrąglony prostokąt z gradientem (kolor liczony dla każdego punktu obrysu).
pub fn gradient_rect(painter: &egui::Painter, rect: Rect, radius: f32, color: impl Fn(egui::Pos2) -> Color32) {
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let corners = [
        (rect.right() - r, rect.top() + r, -90.0),
        (rect.right() - r, rect.bottom() - r, 0.0),
        (rect.left() + r, rect.bottom() - r, 90.0),
        (rect.left() + r, rect.top() + r, 180.0),
    ];
    let mut points = Vec::new();
    for (cx, cy, start) in corners {
        for i in 0..=6 {
            let a = (start + 15.0 * i as f32).to_radians();
            points.push(egui::pos2(cx + r * a.cos(), cy + r * a.sin()));
        }
    }
    gradient_fill(painter, &points, color);
}

/// Zaokrąglony prostokąt z gradientem poziomym: `color(t)`, t od 0 (lewa) do 1 (prawa krawędź).
pub fn hgradient_rect(rect: Rect, radius: f32, color: impl Fn(f32) -> Color32) -> egui::Shape {
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0).max(0.0);
    let mut xs = Vec::new();
    for i in 0..=8 {
        xs.push(rect.left() + r * i as f32 / 8.0);
    }
    for i in 1..16 {
        xs.push(rect.left() + r + (rect.width() - 2.0 * r) * i as f32 / 16.0);
    }
    for i in 0..=8 {
        xs.push(rect.right() - r + r * i as f32 / 8.0);
    }
    let inset = |x: f32| {
        let d = if x < rect.left() + r {
            rect.left() + r - x
        } else if x > rect.right() - r {
            x - (rect.right() - r)
        } else {
            return 0.0;
        };
        r - (r * r - d * d).max(0.0).sqrt()
    };
    let mut mesh = egui::Mesh::default();
    for x in &xs {
        let c = color(((x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0));
        let dy = inset(*x);
        mesh.colored_vertex(egui::pos2(*x, rect.top() + dy), c);
        mesh.colored_vertex(egui::pos2(*x, rect.bottom() - dy), c);
    }
    for i in 0..xs.len() as u32 - 1 {
        let a = i * 2;
        mesh.add_triangle(a, a + 1, a + 2);
        mesh.add_triangle(a + 1, a + 3, a + 2);
    }
    egui::Shape::mesh(mesh)
}

/// Tekst w jednym wierszu ucinany wielokropkiem (`text-overflow: ellipsis`).
pub fn elided(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping { max_width: width.max(1.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    ui.painter().layout_job(job)
}

/// Linki w jednym wierszu (wykonawcy po przecinku), ucinane wielokropkiem; po najechaniu
/// podkreślone i jaśniejsze. Zwraca numer klikniętego.
#[allow(clippy::too_many_arguments)]
/// `.badge`: mała szara plakietka („E” przy utworach z wulgaryzmami), 16 px wysokości.
pub fn badge(ui: &Ui, p: &Palette, text: &str, left_center: egui::Pos2) -> f32 {
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::new(10.0, bold()), p.muted);
    let rect = Rect::from_min_size(egui::pos2(left_center.x, left_center.y - 8.0), egui::vec2(galley.size().x + 10.0, 16.0));
    ui.painter().rect_filled(rect, CornerRadius::same(4), p.card2);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, p.muted);
    rect.width()
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    // Color32 trzyma wartości przemnożone przez krycie, więc mieszamy je wprost (poprawnie także dla półprzezroczystych)
    Color32::from_rgba_premultiplied(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()), m(a.a(), b.a()))
}

/// `color-mix(in srgb, a k%, b)`.
pub fn mix(a: Color32, k: f32, b: Color32) -> Color32 {
    lerp_color(b, a, k)
}

/// Próbka koloru motywu (jak na Pixelu): koło z połówkami akcentu i kontenera; wybrana ma ✓
/// i sprężyście zmienia się w „ciasteczko”.
pub fn swatch(ui: &mut Ui, p: &Palette, accent: Color32, container: Color32, on: bool, tip: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
    let t = hover_t(ui, response.id, response.hovered());
    let k = ui.ctx().animate_bool_with_time_and_easing(response.id.with("on"), on, 0.5, spring);
    let press = press_k(ui, response.id, response.is_pointer_button_down_on());
    let r = 15.0 * (1.0 + 0.08 * t - 0.08 * press);
    let c = rect.center();
    if k > 0.01 {
        cookie(ui.painter(), c, 17.0 * k.min(1.1), 8.0, 0.06, 0.6 * k, p.text.gamma_multiply(0.18));
    }
    cookie(ui.painter(), c, r, 8.0, 0.0, 0.0, container);
    // prawa połowa w kolorze akcentu
    let points: Vec<egui::Pos2> = (0..=24)
        .map(|i| {
            let a = -std::f32::consts::FRAC_PI_2 + i as f32 / 24.0 * std::f32::consts::PI;
            c + egui::vec2(a.cos(), a.sin()) * r
        })
        .collect();
    gradient_fill(ui.painter(), &points, |_| accent);
    if k > 0.05 {
        let s = r / 15.0;
        ui.painter().circle_filled(c, 7.5 * s * k.min(1.0), p.bg);
        let check = Stroke::new(1.8, p.text.gamma_multiply(k.min(1.0)));
        ui.painter().line(vec![c + egui::vec2(-3.6, 0.2) * s, c + egui::vec2(-1.0, 2.8) * s, c + egui::vec2(3.8, -2.6) * s], check);
    }
    hand(&response);
    response.on_hover_text(tip)
}

/// Kształt „ciasteczka” Material 3 (koło z `lobes` łagodnymi wypukłościami), obrócony o `angle`.
pub fn cookie(painter: &egui::Painter, center: egui::Pos2, radius: f32, lobes: f32, depth: f32, angle: f32, color: Color32) {
    const N: usize = 96;
    let points: Vec<egui::Pos2> = (0..N)
        .map(|i| {
            let a = i as f32 / N as f32 * std::f32::consts::TAU;
            let r = radius * (1.0 - depth + depth * (lobes * a).cos());
            center + egui::vec2((a + angle).cos(), (a + angle).sin()) * r
        })
        .collect();
    gradient_fill(painter, &points, |_| color);
}

/// Falowana kreska oddzielająca sekcje (Material 3 Expressive, jak w Tweakly).
pub fn wavy_line(painter: &egui::Painter, x: egui::Rangef, y: f32, color: Color32) {
    let len = x.span().max(0.0);
    if len < 4.0 {
        return;
    }
    let steps = (len / 1.5) as usize;
    let pts: Vec<egui::Pos2> = (0..=steps)
        .map(|i| {
            let px = x.min + len * i as f32 / steps as f32;
            egui::pos2(px, y + 1.6 * ((px - x.min) / 14.0 * std::f32::consts::TAU).sin())
        })
        .collect();
    painter.add(egui::Shape::line(pts, Stroke::new(1.6, color)));
}

/// Kręcące się kółko (ładowanie).
pub fn spinner(ui: &mut Ui, p: &Palette, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    spinner_at(ui, p, rect);
}

pub fn spinner_at(ui: &Ui, p: &Palette, rect: Rect) {
    // wskaźnik ładowania Material 3 Expressive: kształt obraca się i sprężyście przechodzi
    // przez kolejne formy (ciasteczko, pięciokąt, pigułka, słoneczko…)
    const SHAPES: [(f32, f32); 6] = [(7.0, 0.10), (5.0, 0.13), (2.0, 0.16), (9.0, 0.07), (4.0, 0.14), (12.0, 0.05)];
    let t = ui.input(|i| i.time) as f32;
    let step = 0.65;
    let idx = (t / step) as usize;
    let k = spring((t / step).fract() / 0.7);
    let (n0, a0) = SHAPES[idx % SHAPES.len()];
    let (n1, a1) = SHAPES[(idx + 1) % SHAPES.len()];
    let size = rect.width().min(rect.height()) / 2.0;
    let base = size * (0.86 + 0.08 * (k * std::f32::consts::PI).sin());
    let spin = t * 2.4 + idx as f32 * 0.9 + k * 0.9;
    const N: usize = 72;
    let points: Vec<egui::Pos2> = (0..N)
        .map(|i| {
            let a = i as f32 / N as f32 * std::f32::consts::TAU;
            let r0 = 1.0 - a0 + a0 * (n0 * a).cos();
            let r1 = 1.0 - a1 + a1 * (n1 * a).cos();
            let r = base * (r0 + (r1 - r0) * k);
            rect.center() + egui::vec2((a + spin).cos(), (a + spin).sin()) * r
        })
        .collect();
    gradient_fill(ui.painter(), &points, |_| p.accent);
    next_frame(ui.ctx());
}

/// Okładka (albo zastępcza ikona, gdy jej nie ma lub jeszcze się wczytuje).
pub fn cover(
    ui: &mut Ui,
    p: &Palette,
    images: &mut Images,
    url: Option<&str>,
    size: f32,
    round: bool,
    glyph: &str,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    paint_cover(ui, p, images, url, rect, round, glyph);
    response
}

pub fn paint_cover(ui: &Ui, p: &Palette, images: &mut Images, url: Option<&str>, rect: Rect, round: bool, glyph: &str) {
    paint_art(ui, p, images, url, rect, (rect.width() * 0.08).clamp(4.0, 10.0), round, glyph);
}

/// Okładka z podanym zaokrągleniem rogów (`round` = koło, jak u wykonawców).
#[allow(clippy::too_many_arguments)]
pub fn paint_art(ui: &Ui, p: &Palette, images: &mut Images, url: Option<&str>, rect: Rect, radius: f32, round: bool, glyph: &str) {
    let radius = if round { (rect.width() / 2.0).min(255.0) as u8 } else { radius.round() as u8 };
    let pixels = (rect.width() * ui.ctx().pixels_per_point()).ceil() as u32;
    let texture = url.and_then(|u| images.get(u, pixels.clamp(64, 640)));
    // dopiero co pobrana okładka wyłania się z pustego pola; ta z pamięci jest widoczna od razu
    let shown = url.map_or(0.0, |u| ui.ctx().animate_bool_with_time(egui::Id::new(("art-fade", u)), texture.is_some(), 0.25));
    if shown < 1.0 {
        ui.painter().rect_filled(rect, CornerRadius::same(radius), p.card2);
        paint(ui.painter(), rect.center(), (rect.width() * 0.36).clamp(12.0, 64.0), glyph, p.faint.gamma_multiply(1.0 - shown));
    }
    if let Some(texture) = texture {
        egui::Image::from_texture(SizedTexture::new(texture.id(), rect.size()))
            .corner_radius(CornerRadius::same(radius))
            .tint(Color32::WHITE.gamma_multiply(shown))
            .paint_at(ui, rect);
    }
}

/// Okładka „Polubionych”: gradient z sercem.
pub fn liked_cover(ui: &mut Ui, p: &Palette, size: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    paint_liked(ui.painter(), p, rect, (size * 0.08).clamp(4.0, 10.0));
    response
}

/// `.art.liked`: gradient 135° od akcentu do akcentu przyciemnionego o 45%, białe serce 40%.
pub fn paint_liked(painter: &egui::Painter, p: &Palette, rect: Rect, radius: f32) {
    let dark = mix(p.accent, 0.55, Color32::BLACK);
    let span = rect.width() + rect.height();
    gradient_rect(painter, rect, radius, |pos| {
        lerp_color(p.accent, dark, ((pos.x - rect.left() + pos.y - rect.top()) / span).clamp(0.0, 1.0))
    });
    paint(painter, rect.center(), rect.width() * 0.4, icon::HEART_FILL, Color32::WHITE);
}

/// Sprężysta krzywa Material 3 Expressive („spatial default”, lekki przelot ponad cel).
pub fn spring(t: f32) -> f32 {
    bezier(t.clamp(0.0, 1.0), (0.38, 1.21, 0.22, 1.0))
}

/// Szybsza i mocniej odbijająca sprężyna („spatial fast”).
pub fn spring_fast(t: f32) -> f32 {
    bezier(t.clamp(0.0, 1.0), (0.42, 1.67, 0.21, 0.90))
}

/// Stan naciśnięcia 0–1 do zmiany kształtu: wciśnięcie szybkie, powrót sprężysty.
pub fn press_k(ui: &Ui, id: egui::Id, down: bool) -> f32 {
    ui.ctx().animate_bool_with_time_and_easing(id.with("m3press"), down, if down { 0.14 } else { 0.5 }, spring)
}

/// Promień w trakcie „morfingu”: pigułka (pół wysokości) → zaokrąglony prostokąt przy naciśnięciu.
pub fn morph_radius(rect: Rect, pressed_radius: f32, k: f32) -> CornerRadius {
    let full = rect.height().min(rect.width()) / 2.0;
    let r = full + (pressed_radius - full) * k.clamp(0.0, 1.2);
    CornerRadius::same(r.clamp(0.0, 255.0) as u8)
}

/// Zaokrąglony przycisk z tekstem. `primary` używa koloru akcentu.
pub fn button(ui: &mut Ui, p: &Palette, text: &str, primary: bool) -> Response {
    button_ext(ui, p, None, text, primary, 38.0)
}

/// `.btn` (Material 3): pigułka bez obramowania, która przy naciśnięciu spłaszcza rogi.
/// `primary` = wypełniony akcentem, inaczej tonalny („secondary container”).
pub fn button_ext(ui: &mut Ui, p: &Palette, glyph: Option<&str>, text: &str, primary: bool, height: f32) -> Response {
    let font = FontId::new(13.5, bold());
    let galley = ui.painter().layout_no_wrap(text.to_string(), font.clone(), p.text);
    let lead = if glyph.is_some() { 24.0 } else { 0.0 };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(galley.size().x + 36.0 + lead, height), Sense::click());
    let t = hover_t(ui, response.id, response.hovered());
    let k = press_k(ui, response.id, response.is_pointer_button_down_on());
    let (base, color) = if primary { (p.accent, p.on_accent) } else { (p.sc, p.on_sc) };
    // warstwa stanu: kolor tekstu 8% po najechaniu, 12% przy naciśnięciu
    let fill = mix(color, 0.08 * t + 0.06 * k.min(1.0), base);
    ui.painter().rect_filled(rect, morph_radius(rect, 12.0, k), fill);
    if let Some(glyph) = glyph {
        paint(ui.painter(), egui::pos2(rect.left() + 18.0 + 8.0, rect.center().y), 17.0, glyph, color);
    }
    let at = egui::pos2(rect.left() + 18.0 + lead, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley_with_override_text_color(at, galley, color);
    hand(&response);
    response
}

/// `.btn.load`: przyciemniony, nieaktywny przycisk z kręcącym się kółkiem przed tekstem.
pub fn button_busy(ui: &mut Ui, p: &Palette, text: &str) {
    let font = FontId::new(13.5, bold());
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, p.on_sc);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(galley.size().x + 58.0, 38.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(theme_full()), p.sc.gamma_multiply(0.7));
    spinner_at(ui, p, Rect::from_center_size(egui::pos2(rect.left() + 26.0, rect.center().y), Vec2::splat(18.0)));
    ui.painter().galley(egui::pos2(rect.left() + 42.0, rect.center().y - galley.size().y / 2.0), galley, p.on_sc.gamma_multiply(0.8));
}

fn theme_full() -> u8 {
    super::theme::radius::FULL
}

/// Przycisk z ikoną i tekstem (Material 3: chip w kształcie pigułki; włączony = tonalny).
pub fn icon_text_button(ui: &mut Ui, p: &Palette, glyph: &str, text: &str, on: bool) -> Response {
    let font = FontId::new(13.5, super::theme::medium());
    let galley = ui.painter().layout_no_wrap(text.to_string(), font.clone(), p.text);
    let width = 14.0 + 16.0 + 8.0 + galley.size().x + 16.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 34.0), Sense::click());
    let t = hover_t(ui, response.id, response.hovered());
    let k = press_k(ui, response.id, response.is_pointer_button_down_on());
    let lit = ui.ctx().animate_bool_with_time(response.id.with("on"), on, 0.25);
    let base = lerp_color(p.card, p.sc, lit);
    let color = lerp_color(p.text, p.on_sc, lit);
    ui.painter().rect_filled(rect, morph_radius(rect, 10.0, k), mix(color, 0.08 * t, base));
    paint(ui.painter(), rect.left_center() + egui::vec2(22.0, 0.0), 15.0, glyph, color);
    ui.painter().text(rect.left_center() + egui::vec2(38.0, 0.0), Align2::LEFT_CENTER, text, font, color);
    hand(&response);
    response
}

/// Przełącznik segmentowy; zwraca nową wartość po kliknięciu.
pub fn segmented<T: PartialEq + Clone>(ui: &mut Ui, p: &Palette, options: &[(T, String)], value: &T) -> Option<T> {
    choice(ui, p, options, value, false, 13.0, 15.0)
}

/// Pasek zakładek ustawień: duża kapsuła z akcentowym znacznikiem.
pub fn set_tabs<T: PartialEq + Clone>(ui: &mut Ui, p: &Palette, options: &[(T, String)], value: &T) -> Option<T> {
    choice(ui, p, options, value, true, 13.0, 15.0)
}

/// Zakładki panelu bocznego: okrągła kapsuła, aktywna zakładka na ciemnym znaczniku.
pub fn pill_tabs<T: PartialEq + Clone>(ui: &mut Ui, p: &Palette, options: &[(T, String)], value: &T) -> Option<T> {
    choice(ui, p, options, value, false, 12.5, 13.0).or(None)
}

fn choice<T: PartialEq + Clone>(ui: &mut Ui, p: &Palette, options: &[(T, String)], value: &T, tabs: bool, size: f32, pad: f32) -> Option<T> {
    // „choice” z oryginału: ciemniejsza kapsuła i ślizgający się znacznik (0,38 s)
    let mut picked = None;
    let font = FontId::new(size, bold());
    let galleys: Vec<_> = options.iter().map(|(_, l)| ui.painter().layout_no_wrap(l.clone(), font.clone(), p.text)).collect();
    let widths: Vec<f32> = galleys.iter().map(|g| g.size().x + 2.0 * pad).collect();
    let inset = if tabs { 6.0 } else { 4.0 };
    let total = widths.iter().sum::<f32>() + 2.0 * (options.len().saturating_sub(1)) as f32 + 2.0 * inset;
    let base = ui.next_auto_id();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(total, 32.0 + 2.0 * inset), Sense::hover());
    // Material 3: tonalna pigułka, a w niej ślizgający się (sprężyście) znacznik „secondary container”
    let full = CornerRadius::same(super::theme::radius::FULL);
    ui.painter().rect_filled(rect, full, p.card);
    let mut x = rect.left() + inset;
    let mut rects = Vec::new();
    for w in &widths {
        rects.push(Rect::from_min_size(egui::pos2(x, rect.top() + inset), egui::vec2(*w, 32.0)));
        x += w + 2.0;
    }
    let (knob_fill, knob_text) = if tabs { (p.accent, p.on_accent) } else { (p.sc, p.on_sc) };
    if let Some(i) = options.iter().position(|(o, _)| o == value) {
        let [kx, kw] = glide_with(ui, base.with("knob"), [rects[i].left() - rect.left(), rects[i].width()], 0.6, spring);
        let knob = Rect::from_min_size(egui::pos2(rect.left() + kx, rects[i].top()), egui::vec2(kw, 32.0));
        ui.painter().rect_filled(knob, full, knob_fill);
    }
    for (i, ((option, _), galley)) in options.iter().zip(galleys).enumerate() {
        let response = ui.interact(rects[i], base.with(i), Sense::click());
        hand(&response);
        let on = option == value;
        if !on {
            let t = hover_t(ui, response.id, response.hovered());
            if t > 0.0 {
                ui.painter().rect_filled(rects[i], full, p.text.gamma_multiply(0.07 * t));
            }
        }
        let lit = ui.ctx().animate_bool_with_time(base.with(("c", i)), on, 0.25);
        let color = lerp_color(p.muted, knob_text, lit);
        ui.painter().galley_with_override_text_color(rects[i].center() - galley.size() / 2.0, galley, color);
        if response.clicked() && !on {
            picked = Some(option.clone());
        }
    }
    picked
}

/// `cubic-bezier(x1, y1, x2, y2)` jak w CSS: dla czasu `t` (0–1) zwraca postęp.
pub fn bezier(t: f32, (x1, y1, x2, y2): (f32, f32, f32, f32)) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let at = |s: f32, a: f32, b: f32| 3.0 * (1.0 - s) * (1.0 - s) * s * a + 3.0 * (1.0 - s) * s * s * b + s * s * s;
    let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if at(mid, x1, x2) < t { lo = mid } else { hi = mid }
    }
    at((lo + hi) / 2.0, y1, y2)
}

/// `--ease`: `cubic-bezier(.2,.8,.2,1)`.
pub fn ease(t: f32) -> f32 {
    bezier(t.clamp(0.0, 1.0), (0.2, 0.8, 0.2, 1.0))
}

/// „Pływające” wygładzenie ruchu: tłumiona sprężyna (ζ ≈ 0,68), która lekko przelatuje cel
/// (ok. 5 %), cofa się i miękko osiada, jak coś unoszącego się na wodzie. f(0) = 0, f(1) = 1.
/// Tylko do ruchu i rozmiaru; przezroczystość zostaje na `ease` (bez przelotu ponad 1).
/// Mocniej odbijająca sprężyna (przelatuje ok. 25 % i kołysze się, jak na wodzie).
pub fn bounce(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t >= 1.0 {
        return 1.0;
    }
    const ZETA: f32 = 0.4;
    const OMEGA: f32 = 10.0;
    let wd = OMEGA * (1.0 - ZETA * ZETA).sqrt();
    let spring = |s: f32| 1.0 - (-ZETA * OMEGA * s).exp() * ((wd * s).cos() + ZETA * OMEGA / wd * (wd * s).sin());
    spring(t) + t * (1.0 - spring(1.0))
}

pub fn float(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t >= 1.0 {
        return 1.0;
    }
    const ZETA: f32 = 0.68;
    const OMEGA: f32 = 9.5;
    let wd = OMEGA * (1.0 - ZETA * ZETA).sqrt();
    let spring = |s: f32| 1.0 - (-ZETA * OMEGA * s).exp() * ((wd * s).cos() + ZETA * OMEGA / wd * (wd * s).sin());
    // drobna reszta przy t = 1 rozłożona liniowo, żeby koniec trafiał dokładnie w cel
    spring(t) + t * (1.0 - spring(1.0))
}

/// Ustawia stan `glide` od razu na `goal` (bez animacji), o ile ruch nie trwa z powodu zmiany celu.
pub fn snap<const N: usize>(ui: &Ui, id: egui::Id, goal: [f32; N]) {
    type S<const N: usize> = ([f32; N], [f32; N], f64);
    let now = ui.input(|i| i.time);
    let cur: Option<S<N>> = ui.ctx().data(|d| d.get_temp(id));
    // w trakcie trwającej sprężyny (zmiana liczby kolumn) nie ruszamy stanu
    let running = cur.is_some_and(|(_, _, t0)| now - t0 < 1.0);
    if !running {
        ui.ctx().data_mut(|d| d.insert_temp(id, (goal, goal, now - 10.0)));
    }
}

/// Jak `glide`, ale gładko bez odbicia (do układu stron, który nie może się „trząść”).
pub fn glide_smooth<const N: usize>(ui: &Ui, id: egui::Id, goal: [f32; N], secs: f32) -> [f32; N] {
    glide_with(ui, id, goal, secs, |t| {
        let t = t.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    })
}

fn glide_with<const N: usize>(ui: &Ui, id: egui::Id, goal: [f32; N], secs: f32, curve: fn(f32) -> f32) -> [f32; N] {
    type S<const N: usize> = ([f32; N], [f32; N], f64);
    let now = ui.input(|i| i.time);
    let ctx = ui.ctx();
    let (from, to, t0): S<N> = ctx.data(|d| d.get_temp(id)).unwrap_or((goal, goal, now - 10.0));
    let k = (((now - t0) as f32) / secs).clamp(0.0, 1.0);
    let shown: [f32; N] = std::array::from_fn(|i| from[i] + (to[i] - from[i]) * curve(k));
    let moved = goal.iter().zip(&to).any(|(a, b)| (a - b).abs() > 0.01);
    let state: S<N> = if moved { (shown, goal, now) } else { (from, to, t0) };
    if moved || k < 1.0 {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(id, state));
    if moved { shown } else { std::array::from_fn(|i| from[i] + (to[i] - from[i]) * curve(k)) }
}

/// `.lib-seg`: wybór na całą szerokość (Playlisty / Albumy / Wykonawcy).
pub fn lib_seg<T: PartialEq + Clone>(ui: &mut Ui, p: &Palette, options: &[(T, String)], value: &T) -> Option<T> {
    let base = ui.next_auto_id();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 40.0), Sense::hover());
    // Material 3: przycisk segmentowy jako pigułka, znacznik „secondary container” jedzie sprężyście
    let full = CornerRadius::same(super::theme::radius::FULL);
    ui.painter().rect_filled(rect, full, p.card);
    let n = options.len().max(1) as f32;
    let w = (rect.width() - 8.0 - 2.0 * (n - 1.0)) / n;
    let rects: Vec<Rect> =
        (0..options.len()).map(|i| Rect::from_min_size(rect.min + egui::vec2(4.0 + i as f32 * (w + 2.0), 4.0), egui::vec2(w, 32.0))).collect();
    if let Some(i) = options.iter().position(|(o, _)| o == value) {
        let [kx, kw] = glide_with(ui, base.with("knob"), [rects[i].left() - rect.left(), rects[i].width()], 0.6, spring);
        let knob = Rect::from_min_size(egui::pos2(rect.left() + kx, rects[i].top()), egui::vec2(kw, rects[i].height()));
        ui.painter().rect_filled(knob, full, p.sc);
    }
    let mut picked = None;
    for (i, (option, label)) in options.iter().enumerate() {
        let response = ui.interact(rects[i], base.with(i), Sense::click());
        hand(&response);
        let on = option == value;
        if !on {
            let t = hover_t(ui, response.id, response.hovered());
            if t > 0.0 {
                ui.painter().rect_filled(rects[i], full, p.text.gamma_multiply(0.07 * t));
            }
        }
        let lit = ui.ctx().animate_bool_with_time(base.with(("c", i)), on, 0.25);
        let color = lerp_color(p.muted, p.on_sc, lit);
        let galley = elided(ui, label, FontId::new(13.0, bold()), color, rects[i].width() - 8.0);
        ui.painter().galley(rects[i].center() - galley.size() / 2.0, galley, color);
        if response.clicked() && !on {
            picked = Some(option.clone());
        }
    }
    picked
}

/// `.lib-tools .fchip`: płaski przycisk 26 px (sortowanie, „Twoje”).
pub fn flat_chip(ui: &mut Ui, p: &Palette, glyph: Option<&str>, text: &str, on: bool) -> Response {
    let font = FontId::new(12.0, super::theme::medium());
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, p.text);
    let icon_w = if glyph.is_some() { 14.0 + 6.0 } else { 0.0 };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(18.0 + icon_w + galley.size().x, 28.0), Sense::click());
    let (fill, color) = if on {
        (p.sc, p.on_sc)
    } else if response.hovered() {
        (p.hover, p.text)
    } else {
        (Color32::TRANSPARENT, p.muted)
    };
    let k = press_k(ui, response.id, response.is_pointer_button_down_on());
    ui.painter().rect_filled(rect, morph_radius(rect, 8.0, k), fill);
    if let Some(g) = glyph {
        paint(ui.painter(), rect.left_center() + egui::vec2(15.0, 0.0), 14.0, g, color);
    }
    let at = egui::pos2(rect.left() + 8.0 + icon_w, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley_with_override_text_color(at, galley, color);
    hand(&response);
    response
}

pub fn paint_rm(ui: &Ui, p: &Palette, rect: Rect, response: &Response, glyph: &str, on: bool) {
    let t = hover_t(ui, response.id, response.hovered());
    if t > 0.0 {
        ui.painter().rect_filled(rect, CornerRadius::same(super::theme::radius::FULL), p.card2.gamma_multiply(t));
    }
    let color = if on { p.accent } else { lerp_color(p.faint, p.accent, t) };
    paint(ui.painter(), rect.center(), 18.0, glyph, color);
    hand(response);
}

/// Przełącznik wł./wył.; zwraca `true`, gdy zmieniono.
pub fn switch(ui: &mut Ui, p: &Palette, on: &mut bool) -> bool {
    // przełącznik Material 3: tor 46×28, kciuk rośnie po włączeniu (12 → 20 px) i przy naciśnięciu (24 px),
    // a po włączeniu ma znaczek ✓
    let (rect, response) = ui.allocate_exact_size(egui::vec2(46.0, 28.0), Sense::click());
    if response.clicked() {
        *on = !*on;
    }
    hand(&response);
    let t = ui.ctx().animate_bool_with_time_and_easing(response.id, *on, 0.5, spring);
    let k = ui.ctx().animate_bool_with_time(response.id.with("c"), *on, 0.2);
    let press = press_k(ui, response.id, response.is_pointer_button_down_on());
    let hover = hover_t(ui, response.id, response.hovered());
    let full = CornerRadius::same(super::theme::radius::FULL);
    let fill = lerp_color(p.card2, p.accent, k);
    ui.painter().rect_filled(rect, full, fill);
    if k < 1.0 {
        ui.painter().rect_stroke(rect, full, Stroke::new(2.0, p.line2.gamma_multiply(1.0 - k)), egui::StrokeKind::Inside);
    }
    let d = (12.0 + 8.0 * t + (24.0 - 12.0 - 8.0 * t) * press.min(1.0)).max(8.0);
    let x = rect.left() + 14.0 + 18.0 * t;
    let c = egui::pos2(x, rect.center().y);
    if hover > 0.0 {
        ui.painter().circle_filled(c, 20.0, p.text.gamma_multiply(0.08 * hover));
    }
    let thumb = lerp_color(p.line2, p.on_accent, k);
    ui.painter().circle_filled(c, d / 2.0, thumb);
    if k > 0.05 {
        let s = d / 20.0;
        let check = Stroke::new(1.8, p.accent.gamma_multiply(k));
        ui.painter().line(vec![c + egui::vec2(-4.5, 0.2) * s, c + egui::vec2(-1.3, 3.3) * s, c + egui::vec2(4.6, -3.0) * s], check);
    }
    response.clicked()
}

/// Cienki suwak (pozycja, głośność). Zwraca nową wartość 0–1 w trakcie przeciągania
/// i `true` w drugim polu, gdy przeciąganie się skończyło (albo było to kliknięcie).
pub fn bar(ui: &mut Ui, p: &Palette, value: f32, width: f32) -> (Option<f32>, bool) {
    bar_impl(ui, p, value, width, None)
}

/// Suwak pozycji jak w Pixelu: wypełniona część faluje i płynie, gdy muzyka gra (`playing`), a po pauzie się prostuje.
pub fn wave_bar(ui: &mut Ui, p: &Palette, value: f32, width: f32, playing: bool) -> (Option<f32>, bool) {
    bar_impl(ui, p, value, width, Some(playing))
}

fn bar_impl(ui: &mut Ui, p: &Palette, value: f32, width: f32, wave: Option<bool>) -> (Option<f32>, bool) {
    // `input[type=range]`: ścieżka 5 px, wypełnienie akcentem, biały uchwyt 12 px po najechaniu
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 16.0), Sense::click_and_drag());
    let track = Rect::from_center_size(rect.center(), egui::vec2(rect.width(), 7.0));
    let t = ui.ctx().animate_bool_with_time(response.id.with("thumb"), response.hovered() || response.dragged(), 0.15);
    let press = ui.ctx().animate_bool_with_time(response.id.with("press"), response.dragged(), 0.12);
    let mut shown = value.clamp(0.0, 1.0);
    let mut out = None;
    if let Some(pos) = response.interact_pointer_pos()
        && (response.dragged() || response.clicked())
    {
        shown = ((pos.x - track.left()) / track.width()).clamp(0.0, 1.0);
        out = Some(shown);
    }
    // Material 3: aktywny tor i nieaktywny rozdzielone przerwą, a między nimi gruby pionowy uchwyt
    let x = track.left() + track.width() * shown;
    let handle_w = 4.0 - 1.0 * press;
    let gap = 3.0 + handle_w / 2.0;
    let big = CornerRadius::same(4);
    let small = CornerRadius::same(2);
    let left_end = (x - gap).max(track.left());
    let right_start = (x + gap).min(track.right());
    let amp = match wave {
        Some(playing) => ui.ctx().animate_bool_with_time_and_easing(response.id.with("wave"), playing && response.dragged() == false, 0.6, ease),
        None => 0.0,
    };
    if wave.is_some() && left_end > track.left() + 0.5 {
        // falująca linia o stałej grubości; faza płynie w prawo, gdy gra muzyka
        let phase_id = response.id.with("phase");
        let now = ui.input(|i| i.time);
        let (mut phase, last): (f32, f64) = ui.ctx().data(|d| d.get_temp(phase_id)).unwrap_or((0.0, now));
        phase += (now - last).clamp(0.0, 0.05) as f32 * 5.0 * amp;
        ui.ctx().data_mut(|d| d.insert_temp(phase_id, (phase, now)));
        if amp > 0.001 {
            next_frame(ui.ctx());
        }
        let start = track.left() + 2.5;
        let len = (left_end - start).max(0.0);
        let steps = ((len / 2.0) as usize).max(2);
        let wavelength = 40.0;
        let a = 3.0 * amp;
        // fala wygasza się tuż przy początku i uchwycie, żeby końce były równe
        let pts: Vec<egui::Pos2> = (0..=steps)
            .map(|i| {
                let u = i as f32 / steps as f32;
                let px = start + len * u;
                let edge = (u * len / 10.0).min(1.0).min(((1.0 - u) * len / 10.0).min(1.0));
                let y = track.center().y + a * edge * ((px - track.left()) / wavelength * std::f32::consts::TAU - phase).sin();
                egui::pos2(px, y)
            })
            .collect();
        if super::theme::glow_on(ui.ctx()) {
            ui.painter().add(egui::Shape::line(pts.clone(), Stroke::new(10.0, p.accent.gamma_multiply(0.045))));
            ui.painter().add(egui::Shape::line(pts.clone(), Stroke::new(7.0, p.accent.gamma_multiply(0.08))));
        }
        ui.painter().add(egui::Shape::line(pts, Stroke::new(4.0, p.accent)));
        ui.painter().circle_filled(egui::pos2(start, track.center().y), 2.0, p.accent);
    } else if left_end > track.left() + 0.5 {
        let r = CornerRadius { nw: big.nw, sw: big.sw, ne: small.ne, se: small.se };
        ui.painter().rect_filled(Rect::from_min_max(track.min, egui::pos2(left_end, track.max.y)), r, p.accent);
    }
    if right_start < track.right() - 0.5 {
        let r = CornerRadius { nw: small.nw, sw: small.sw, ne: big.ne, se: big.se };
        ui.painter().rect_filled(Rect::from_min_max(egui::pos2(right_start, track.min.y), track.max), r, track_color(p));
    }
    let h = 20.0 + 4.0 * t;
    let handle = Rect::from_center_size(egui::pos2(x.clamp(track.left() + 2.0, track.right() - 2.0), track.center().y), egui::vec2(handle_w, h));
    ui.painter().rect_filled(handle, CornerRadius::same(2), p.accent);
    hand(&response);
    (out, response.drag_stopped() || response.clicked())
}
/// Pionowy suwak korektora (−range…+range). Zwraca nową wartość; podwójne kliknięcie zeruje.
pub fn vslider(ui: &mut Ui, p: &Palette, value: f32, range: f32, height: f32, enabled: bool) -> Option<f32> {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(28.0, height), Sense::click_and_drag());
    let track = Rect::from_center_size(rect.center(), egui::vec2(6.0, rect.height() - 18.0));
    let to_y = |v: f32| egui::remap(v, range..=-range, track.top()..=track.bottom());
    let mut out = None;
    if response.double_clicked() {
        out = Some(0.0);
    } else if let Some(pos) = response.interact_pointer_pos()
        && (response.dragged() || response.clicked())
    {
        let v = egui::remap_clamp(pos.y, track.top()..=track.bottom(), range..=-range);
        out = Some((v * 10.0).round() / 10.0);
    }
    let v = out.unwrap_or(value);
    let color = if enabled { p.accent } else { p.faint };
    ui.painter().rect_filled(track, CornerRadius::same(3), track_color(p));
    let (a, b) = (to_y(0.0), to_y(v));
    ui.painter().rect_filled(Rect::from_x_y_ranges(track.x_range(), a.min(b)..=a.max(b)), CornerRadius::same(3), color);
    let knob = egui::pos2(track.center().x, b);
    let thumb = if p.bg.r() > 200 { p.accent } else { Color32::WHITE };
    ui.painter().circle_filled(knob + egui::vec2(0.0, 1.0), 9.0, Color32::from_black_alpha(80));
    ui.painter().circle_filled(knob, 9.0, thumb);
    out
}

/// Duży nagłówek szeryfowy (jak tytuły w poprzedniej wersji).
pub fn title(ui: &mut Ui, p: &Palette, text: &str, size: f32) {
    ui.add(egui::Label::new(RichText::new(text).font(FontId::new(size, serif())).color(p.text)).truncate());
}

/// `h2`: 24 px Source Serif, wysokość wiersza 1,2, odstępy 24 nad i 12 pod.
pub fn section(ui: &mut Ui, p: &Palette, text: &str) {
    ui.add_space(24.0);
    text_line(ui, text, FontId::new(24.0, serif()), p.text, 28.8);
    ui.add_space(12.0);
}

/// Jeden wiersz tekstu w polu o wysokości `line` (jak `line-height` w CSS), ucięty wielokropkiem.
pub fn text_line(ui: &mut Ui, text: &str, font: FontId, color: Color32, line: f32) -> Response {
    let width = ui.available_width();
    let galley = elided(ui, text, font, color, width);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(galley.size().x.min(width), line), Sense::hover());
    ui.painter().galley(egui::pos2(rect.left(), rect.center().y - galley.size().y / 2.0), galley, color);
    response
}

pub fn muted(p: &Palette, text: impl Into<String>) -> RichText {
    RichText::new(text).color(p.muted)
}

pub fn strong(p: &Palette, text: impl Into<String>) -> RichText {
    RichText::new(text).color(p.text).family(bold())
}

/// Wiersz klikalnych nazw oddzielonych przecinkami (wykonawcy, album), ucięty do `max_width`.
/// Zwraca indeks klikniętej nazwy.
pub fn link_row(ui: &Ui, id: egui::Id, names: &[String], font: FontId, color: Color32, hover: Color32, left_center: egui::Pos2, max_width: f32) -> Option<usize> {
    let mut x = left_center.x;
    let right = left_center.x + max_width;
    let mut clicked = None;
    for (i, name) in names.iter().enumerate() {
        if i > 0 {
            let comma = ui.painter().layout_no_wrap(", ".into(), font.clone(), color);
            if x + comma.size().x > right {
                break;
            }
            ui.painter().galley(egui::pos2(x, left_center.y - comma.size().y / 2.0), comma.clone(), color);
            x += comma.size().x;
        }
        let galley = ui.painter().layout_no_wrap(name.clone(), font.clone(), color);
        let width = galley.size().x.min((right - x).max(0.0));
        if width < 4.0 {
            break;
        }
        let rect = Rect::from_min_size(egui::pos2(x, left_center.y - galley.size().y / 2.0), egui::vec2(width, galley.size().y));
        let response = ui.interact(rect, id.with(i), Sense::click());
        let shown = if galley.size().x > width {
            ui.painter().layout(name.clone(), font.clone(), color, width)
        } else {
            galley
        };
        let c = if response.hovered() { hover } else { color };
        ui.painter().with_clip_rect(rect).galley(rect.min, shown, c);
        if response.hovered() {
            ui.painter().hline(rect.x_range(), rect.bottom() - 1.0, Stroke::new(1.0, c));
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if response.clicked() {
            clicked = Some(i);
        }
        x += width;
    }
    clicked
}

pub fn empty(ui: &mut Ui, p: &Palette, text: &str) {
    // `.empty`: 40 px odstępu, tekst wyśrodkowany, przygaszony
    ui.add_space(40.0);
    ui.vertical_centered(|ui| {
        let galley = ui.painter().layout(text.to_string(), FontId::proportional(14.0), p.muted, ui.available_width() - 80.0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(galley.size().x, 21.0 * galley.rows.len() as f32), Sense::hover());
        ui.painter().galley(egui::pos2(rect.left(), rect.center().y - galley.size().y / 2.0), galley, p.muted);
    });
    ui.add_space(40.0);
}

/// Puste kafelki na czas ładowania: nagłówek i karty dokładnie tam, gdzie pojawią się prawdziwe
/// (te same wymiary co `grid`), więc po wczytaniu nic nie przeskakuje.
pub fn skeleton_grid(ui: &mut Ui, p: &Palette, rows: usize) {
    let phase = (ui.input(|i| i.time) as f32 / 1.4).fract();
    let width = ui.available_width();
    let gap = 14.0;
    let cols = ((width.max(160.0) + gap) / (160.0 + gap)).floor().max(1.0) as usize;
    let size = (width.max(160.0) - gap * (cols as f32 - 1.0)) / cols as f32;
    let card_h = size + 49.75;
    // połysk przesuwa się po całej stronie naraz (jeden wspólny, a nie osobny w każdym kafelku)
    let left = ui.cursor().left();
    let shim = |r: Rect, radius: f32| -> egui::Shape {
        hgradient_rect(r, radius, |u| {
            let x = (r.left() + u * r.width() - left) / width.max(1.0);
            let near = 1.0 - ((x - (phase * 1.6 - 0.3)).abs() / 0.3).min(1.0);
            lerp_color(p.card2, p.hover, ease(near))
        })
    };
    ui.add_space(24.0);
    let (head, _) = ui.allocate_exact_size(egui::vec2(width, 28.8), Sense::hover());
    ui.painter().add(shim(Rect::from_min_size(head.min + egui::vec2(0.0, 4.0), egui::vec2(190.0, 21.0)), 10.0));
    ui.add_space(12.0);
    let (area, _) = ui.allocate_exact_size(egui::vec2(width, rows as f32 * card_h + rows.saturating_sub(1) as f32 * gap), Sense::hover());
    for i in 0..rows * cols {
        let at = area.min + egui::vec2((i % cols) as f32 * (size + gap), (i / cols) as f32 * (card_h + gap));
        let card = Rect::from_min_size(at, egui::vec2(size, card_h));
        if !ui.is_rect_visible(card) {
            continue;
        }
        ui.painter().rect_filled(card, CornerRadius::same(super::theme::radius::XL), p.card);
        let art = size - 26.0;
        let cover = Rect::from_min_size(card.min + egui::vec2(13.0, 13.0), egui::vec2(art, art));
        ui.painter().add(shim(cover, 14.0));
        ui.painter().add(shim(Rect::from_min_size(egui::pos2(cover.left(), cover.bottom() + 14.0), egui::vec2(art * 0.72, 12.0)), 6.0));
        ui.painter().add(shim(Rect::from_min_size(egui::pos2(cover.left(), cover.bottom() + 34.0), egui::vec2(art * 0.45, 10.0)), 5.0));
    }
    next_frame(ui.ctx());
}

/// `.list.loading`: karta z pięcioma wierszami-szkieletami (kwadrat 40 px i dwa paski
/// z przesuwającym się połyskiem).
pub fn skeleton(ui: &mut Ui, p: &Palette, rows: usize) {
    let t = ui.input(|i| i.time) as f32;
    let widths = [0.60, 0.45, 0.70, 0.52, 0.66];
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 2.0 + 58.0 * rows as f32 + (rows.max(1) - 1) as f32), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(super::theme::radius::XL), p.card);
    // połysk: gradient card2 → hover → card2 o szerokości 200%, cykl 1,2 s
    let phase = (t / 1.2).fract();
    let shim = |r: Rect, radius: f32| -> egui::Shape {
        let span = r.width() * 2.0;
        let offset = span * (1.0 - phase);
        hgradient_rect(r, radius, |u| {
            let x = (u * r.width() + offset) / span;
            let w = (x * 2.0).fract();
            lerp_color(p.card2, p.hover, 1.0 - (w * 2.0 - 1.0).abs())
        })
    };
    for i in 0..rows {
        let top = rect.top() + 1.0 + i as f32 * 59.0;
        let row =Rect::from_min_size(egui::pos2(rect.left() + 1.0, top), egui::vec2(rect.width() - 2.0, 58.0));
        let sq = Rect::from_min_size(row.min + egui::vec2(16.0, 9.0), egui::vec2(40.0, 40.0));
        ui.painter().add(shim(sq, 7.0));
        let text_w = row.width() - 16.0 - 40.0 - 14.0 - 16.0;
        let w = widths[i % widths.len()];
        let line1 = Rect::from_min_size(egui::pos2(sq.right() + 14.0, row.center().y - 15.0), egui::vec2(text_w * w, 12.0));
        let line2 = Rect::from_min_size(egui::pos2(sq.right() + 14.0, row.center().y + 3.0), egui::vec2(text_w * w / 2.0, 12.0));
        ui.painter().add(shim(line1, 6.0));
        ui.painter().add(shim(line2, 6.0));
    }
    next_frame(ui.ctx());
}
/// Pole tekstowe w zaokrąglonej ramce z ikoną lupy.
pub fn search_field(ui: &mut Ui, p: &Palette, text: &mut String, hint: &str, width: f32, id: &str) -> Response {
    searchbox(ui, p, text, hint, egui::vec2(width, 38.0), 20, true, id)
}

/// `.searchbox` / `.search`: pole z ramką `line2` (akcent, gdy aktywne), opcjonalnie z lupą 18 px.
#[allow(clippy::too_many_arguments)]
pub fn searchbox(ui: &mut Ui, p: &Palette, text: &mut String, hint: &str, size: Vec2, radius: u8, glyph: bool, id: &str) -> Response {
    // Material 3 „search bar”: pełna pigułka w kolorze powierzchni
    let _ = radius;
    input_box(ui, p, text, hint, size, super::theme::radius::FULL, glyph, p.card, id)
}

/// Pole tekstowe z podanym tłem (`.field`: tło card2, 40 px).
#[allow(clippy::too_many_arguments)]
pub fn input_box(ui: &mut Ui, p: &Palette, text: &mut String, hint: &str, size: Vec2, radius: u8, glyph: bool, fill: Color32, id: &str) -> Response {
    text_box(ui, p, text, hint, size, radius, glyph, fill, id, false)
}

/// Pole na tajną wartość (kropki zamiast znaków), w kształcie przycisków obok.
pub fn secret_box(ui: &mut Ui, p: &Palette, text: &mut String, hint: &str, width: f32, id: &str) -> Response {
    text_box(ui, p, text, hint, egui::vec2(width, 38.0), super::theme::radius::FULL, false, p.card2, id, true)
}

#[allow(clippy::too_many_arguments)]
fn text_box(ui: &mut Ui, p: &Palette, text: &mut String, hint: &str, size: Vec2, radius: u8, glyph: bool, fill: Color32, id: &str, secret: bool) -> Response {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let edit_id = ui.make_persistent_id(id);
    let focused = ui.memory(|m| m.has_focus(edit_id));
    // kliknięcie w ramkę (poza tekstem) też ustawia kursor w polu, jak `<label>`; pole leży wyżej
    let whole = ui.interact(rect, edit_id.with("box"), Sense::click());
    // bez kreski; po najechaniu warstwa stanu, aktywne pole dostaje sprężyście pojawiający się pierścień akcentu
    let hov = hover_t(ui, whole.id, whole.hovered());
    let ring = ui.ctx().animate_bool_with_time_and_easing(edit_id.with("ring"), focused, 0.35, spring);
    ui.painter().rect_filled(rect, CornerRadius::same(radius), mix(p.text, 0.05 * hov, fill));
    if ring > 0.01 {
        ui.painter().rect_stroke(rect, CornerRadius::same(radius), Stroke::new(2.0 * ring.min(1.2), p.accent), egui::StrokeKind::Inside);
    }
    let mut left = rect.left() + 17.0;
    if glyph {
        paint(ui.painter(), egui::pos2(left + 9.0, rect.center().y), 18.0, icon::SEARCH, lerp_color(p.muted, p.accent, ring.min(1.0)));
        left += 30.0;
    }
    if whole.clicked() {
        ui.memory_mut(|m| m.request_focus(edit_id));
    }
    if whole.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
    }
    let font = FontId::proportional(14.0);
    let row = ui.fonts_mut(|f| f.row_height(&font));
    let field = Rect::from_min_max(egui::pos2(left, rect.center().y - row / 2.0), egui::pos2(rect.right() - 14.0, rect.center().y + row / 2.0));
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(field));
    let response = inner.add(
        egui::TextEdit::singleline(text)
            .id(edit_id)
            .password(secret)
            .hint_text(RichText::new(hint).color(p.muted).font(font.clone()))
            .font(font)
            .text_color(p.text)
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .desired_width(field.width()),
    );
    response

}
/// `.settings .row`: odstępy 14/18, tytuł (500) i opis 12,5 px po lewej, kontrolka po prawej,
/// między wierszami cienka kreska. Szerokość kontrolki pamiętamy z poprzedniej klatki.
pub fn setting_row(ui: &mut Ui, p: &Palette, title: &str, text: &str, control: impl FnOnce(&mut Ui)) {
    setting_row_lead(ui, p, 0.0, title, text, control);
}

/// To samo, ale z miejscem po lewej (`lead` px) na awatar albo znak; zwraca prostokąt wiersza.
pub fn setting_row_lead(ui: &mut Ui, p: &Palette, lead: f32, title: &str, text: &str, control: impl FnOnce(&mut Ui)) -> Rect {
    let id = ui.make_persistent_id(("setting-row", title));
    let width = ui.available_width();
    let known: Option<f32> = ui.ctx().data(|d| d.get_temp(id));
    let cw = known.unwrap_or(0.0);
    let lead_w = if lead > 0.0 { lead + 14.0 } else { 0.0 };
    let text_w = (width - 36.0 - lead_w - cw - if cw > 0.0 { 20.0 } else { 0.0 }).max(80.0);
    let t_galley = ui.painter().layout(title.to_string(), FontId::new(14.0, super::theme::medium()), p.text, text_w);
    let d_galley = (!text.is_empty()).then(|| ui.painter().layout(text.to_string(), FontId::proportional(12.5), p.muted, text_w));
    let text_h = 21.0 + d_galley.as_ref().map_or(0.0, |g| g.size().y + 1.0);
    let height = text_h.max(40.0).max(lead) + 28.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
    if rect.top() > ui.min_rect().top() + 1.0 {
        ui.painter().hline(rect.shrink2(egui::vec2(18.0, 0.0)).x_range(), rect.top() + 0.5, Stroke::new(1.0, p.line));
    }
    let text_top = rect.center().y - text_h / 2.0;
    let left = rect.left() + 18.0 + lead_w;
    ui.painter().galley(egui::pos2(left, text_top + 10.5 - t_galley.size().y / 2.0), t_galley, p.text);
    if let Some(g) = d_galley {
        ui.painter().galley(egui::pos2(left, text_top + 22.0), g, p.muted);
    }
    let inner = Rect::from_min_max(egui::pos2(rect.left() + 18.0, rect.top()), egui::pos2(rect.right() - 18.0, rect.bottom()));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::right_to_left(egui::Align::Center)));
    child.spacing_mut().item_spacing.x = 8.0;
    control(&mut child);
    let used = child.min_rect().width();
    if (used - cw).abs() > 0.5 {
        ui.ctx().data_mut(|d| d.insert_temp(id, used));
        ui.ctx().request_repaint();
    }
    rect
}
/// Kursor dłoni nad elementem, który da się kliknąć.
pub fn hand(response: &Response) {
    if response.hovered() {
        response.ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
}

/// Ikona jako element układu (obok tekstu).
pub fn icon_label(ui: &mut Ui, glyph: &str, size: f32, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size + 4.0), Sense::hover());
    paint(ui.painter(), rect.center(), size, glyph, color);
    response
}
/// Nieaktywna część toru suwaka: wyraźnie jaśniejsza od tła.
pub fn track_color(p: &Palette) -> Color32 {
    p.text.gamma_multiply(0.22)
}

static FPS: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(60);

pub fn set_fps(value: u16) {
    FPS.store(value.clamp(30, 120), std::sync::atomic::Ordering::Relaxed);
}

pub fn fps() -> u16 {
    FPS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Następna klatka animacji, która trwa, dopóki gra muzyka lub coś się wczytuje: tyle na sekundę,
/// ile wybrano w ustawieniach, a nie tyle, ile odświeża monitor.
pub fn next_frame(ctx: &egui::Context) {
    // o 2 ms krócej: resztę i tak doczeka synchronizacja z monitorem
    ctx.request_repaint_after(std::time::Duration::from_millis(1000 / u64::from(fps()) - 2));
}