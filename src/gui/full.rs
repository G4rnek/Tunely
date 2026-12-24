//! Pełny ekran, odwzorowany z pierwotnej wersji: rozmyte tło z płynną zmianą i winietą, okładka ze
//! sprężynującą zmianą utworu, tekst piosenki wsuwany z boku, linie z płynnym skalowaniem i przewijaniem.
//! Pasek odtwarzacza zostaje na dole, tak jak w oryginale (`inset: 0 0 var(--playerh)`).

#![allow(deprecated)] // Id::new: identyfikatory z tekstu są tu w pełni wystarczające

use super::theme::{icon, serif};
use super::{Gui, LyricsState, data, playback, widgets};
use eframe::egui::{self, Align, Color32, CornerRadius, FontId, Id, Layout, Mesh, Rect, RichText, Sense, pos2, vec2};

pub const BASE: Color32 = Color32::from_rgb(14, 13, 13);

#[derive(Clone, Default)]
struct State {
    entered: f64,
    seen: f64,
    epoch: u64,
    beat_last: f64,
    beat: [f32; 3],
    bnorm: [f32; 8],
    bpeak: [f32; 8],
    /// wspólny szczyt i poziomy do wykresu słupków (zachowują naturalny spadek od basu do wysokich)
    dpeak: f32,
    dbands: [f32; 8],
    bars: Vec<f32>,
    cc_prev: Option<super::images::CoverColor>,
    cc_cur: Option<super::images::CoverColor>,
    uri: String,
    swap: f64,
    bg_prev: Option<String>,
    bg_cur: Option<String>,
    bg_since: f64,
    key: String,
    tops: Vec<f32>,
    heights: Vec<f32>,
    line: Option<usize>,
    off_from: f32,
    off_to: f32,
    off_since: f64,
    /// postęp wjazdu tekstu 0–1
    lyr: f32,
    // płynne tło: czas pola, prędkość, „pęcznienie” z basem, bieżąca paleta (przechodzi płynnie), tekstura
    liq_t: f32,
    liq_speed: f32,
    liq_swell: f32,
    liq_pal: Option<[[f32; 3]; 5]>,
}

/// cubic-bezier(.2,.8,.2,1) w przybliżeniu
fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(4)
}

/// cubic-bezier(.34,1.4,.5,1): wyskok i powrót
fn spring(t: f32) -> f32 {
    let u = t.clamp(0.0, 1.0) - 1.0;
    1.0 + 2.70158 * u * u * u + 1.70158 * u * u
}

/// Obrazek z zaokrąglonymi rogami, obrócony o `angle` wokół środka (siatka: wachlarz od środka).
fn rounded_image(tex: egui::TextureId, rect: Rect, radius: f32, angle: f32, tint: Color32) -> egui::Shape {
    let r = radius.min(rect.width().min(rect.height()) / 2.0);
    let c = rect.center();
    let (sin, cos) = angle.sin_cos();
    let mut mesh = egui::Mesh::with_texture(tex);
    let mut push = |local: egui::Vec2| {
        let uv = egui::pos2(local.x / rect.width() + 0.5, local.y / rect.height() + 0.5);
        let rot = vec2(local.x * cos - local.y * sin, local.x * sin + local.y * cos);
        mesh.vertices.push(egui::epaint::Vertex { pos: c + rot, uv, color: tint });
    };
    push(vec2(0.0, 0.0));
    let (hw, hh) = (rect.width() / 2.0 - r, rect.height() / 2.0 - r);
    const STEPS: usize = 10;
    // rogi: prawy dolny, lewy dolny, lewy górny, prawy górny
    for (corner, (sx, sy)) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)].into_iter().enumerate() {
        let start = corner as f32 * std::f32::consts::FRAC_PI_2;
        for s in 0..=STEPS {
            let a = start + std::f32::consts::FRAC_PI_2 * s as f32 / STEPS as f32;
            push(vec2(sx * hw + r * a.cos(), sy * hh + r * a.sin()));
        }
    }
    let n = mesh.vertices.len() as u32;
    for i in 1..n {
        mesh.add_triangle(0, i, if i + 1 < n { i + 1 } else { 1 });
    }
    egui::Shape::mesh(mesh)
}

/// Kopia malarza przycięta dokładnie do `rect` (`with_clip_rect` tylko zawęża).
fn clipped(painter: &egui::Painter, rect: Rect) -> egui::Painter {
    let mut p = painter.clone();
    p.set_clip_rect(rect);
    p
}

fn progress(now: f64, since: f64, seconds: f64) -> f32 {
    (((now - since) / seconds) as f32).clamp(0.0, 1.0)
}

/// Poziomy z wyjścia audio, którymi porusza się płynne tło.
fn listen(st: &mut State, playing: bool, now: f64) {
    // tło i fala reagują na to, co gra: 8 pasm z wyjścia audio, normalizowanych do bieżącego szczytu
    // (cichy i głośny utwór reagują podobnie), z szybkim narastaniem i wolnym opadaniem
    let dt = ((now - st.beat_last) as f32).clamp(0.0, 0.05);
    st.beat_last = now;
    let raw = if playing { crate::output::bands() } else { [0.0; 8] };
    for i in 0..8 {
        st.bpeak[i] = raw[i].max(st.bpeak[i] * (1.0 - 0.15 * dt)).max(0.004);
        let n = (raw[i] / st.bpeak[i]).clamp(0.0, 1.0).powf(1.5);
        let tau = if n > st.bnorm[i] { 0.02 } else { 0.11 };
        st.bnorm[i] += (n - st.bnorm[i]) * (1.0 - (-dt / tau).exp());
    }
    // wykres: jedna wspólna normalizacja, więc bas po lewej jest najwyższy, a wysokie tony po prawej niższe
    const TILT: [f32; 8] = [1.0, 1.0, 1.2, 1.6, 2.0, 2.4, 2.8, 3.2];
    let top = raw.iter().zip(TILT).map(|(r, t)| r * t).fold(0.0f32, f32::max);
    st.dpeak = top.max(st.dpeak * (1.0 - 0.15 * dt)).max(0.004);
    for i in 0..8 {
        st.dbands[i] = (raw[i] * TILT[i] / st.dpeak).clamp(0.0, 1.0);
    }
    let bn = st.bnorm;
    let avg = |r: std::ops::Range<usize>| bn[r.clone()].iter().sum::<f32>() / r.len() as f32;
    st.beat = [avg(0..3), avg(3..6), avg(6..8)];
}

/// Motyw „Full Dynamic”: to samo tło co przy tekście, pod całym programem, ale nieruchome (nie obciąża
/// karty); rusza się dopiero w trybie z tekstem.
pub fn backdrop(g: &mut Gui, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let now = ui.input(|i| i.time);
    let id = Id::new("backdrop-state");
    let mut st: State = ctx.data_mut(|d| d.get_temp(id)).unwrap_or_default();
    let item = g.now.item.clone();
    let url = item.as_ref().and_then(|i| data::cover(i, 64));
    let pal = url.as_ref().and_then(|u| g.images.color(u)).map(|c| c.pal);
    // po zmianie utworu kolory przechodzą przez chwilę także na pauzie
    if url != st.bg_cur {
        st.bg_cur = url;
        st.swap = now;
    }
    let dt = ((now - st.beat_last) as f32).clamp(0.0, 0.05);
    st.beat_last = now;
    let screen = ctx.content_rect();
    let radius = CornerRadius::same(super::window_radius(&ctx));
    ui.painter().rect_filled(screen, radius, BASE);
    let flowing = liquid(ui, &mut st, pal, false, dt, screen, 1.0, 0.9, g.config.blur);
    ui.painter().add(flowing);
    ui.painter().add(vignette(screen));
    // przyciemniamy tylko przy białej okładce (jedna warstwa na całe okno); poza tym tło jest tak jasne
    // jak w trybie z tekstem
    let dim = (90.0 * whiteness(st.liq_pal)) as u8;
    ui.painter().rect_filled(screen, radius, Color32::from_black_alpha(dim));
    // klatki tylko na czas przejścia kolorów (nowy utwór albo dopiero co wczytana okładka)
    let changing = match (pal, st.liq_pal) {
        (Some(to), Some(at)) => (0..5).any(|i| (f32::from(to[i].r()) - at[i][0]).abs() + (f32::from(to[i].g()) - at[i][1]).abs() + (f32::from(to[i].b()) - at[i][2]).abs() > 3.0),
        _ => false,
    };
    if changing || now - st.swap < 2.0 {
        widgets::next_frame(&ctx);
    }
    ctx.data_mut(|d| d.insert_temp(id, st));
}

pub fn show(g: &mut Gui, ui: &mut egui::Ui) {
    let p = g.p;
    // miejsce na tło pod wszystkim (także pod paskiem odtwarzacza); wypełniamy je niżej
    let root = ui.painter().clone();
    let under = root.add(egui::Shape::Noop);
    let mist = root.add(egui::Shape::Noop);
    let foot = root.add(egui::Shape::Noop);
    let ctx = ui.ctx().clone();
    let now = ui.input(|i| i.time);

    // w zwykłym trybie z tekstem pasek jest jak dotąd; po włączeniu pełnego ekranu systemu znika,
    // a przycisk wyjścia z pełnego ekranu przenosi się do prawego dolnego rogu
    if !g.os_full || !g.full {
        egui::Panel::bottom("player")
            .exact_size(96.0)
            .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(18, 0)).corner_radius({
                // Linux: dolne rogi okna zaokrąglone jak reszta okna
                let r = super::window_radius(&ctx);
                CornerRadius { nw: 0, ne: 0, sw: r, se: r }
            }))
            .show_separator_line(false)
            .show(ui, |ui| playback::bar(g, ui));
    } else {
        let screen = ctx.content_rect();
        let at = Rect::from_min_size(pos2(screen.right() - 24.0 - 40.0, screen.bottom() - 24.0 - 40.0), vec2(40.0, 40.0));
        egui::Area::new(Id::new("full-os-exit")).order(egui::Order::Foreground).fixed_pos(at.min).show(&ctx, |ui| {
            let (rect, r) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::click());
            let hover = ctx.animate_bool_with_time(r.id.with("h"), r.hovered(), 0.15);
            ui.painter().circle_filled(rect.center(), 20.0, Color32::from_black_alpha((70.0 + 70.0 * hover) as u8));
            super::theme::paint(ui.painter(), rect.center(), 18.0, super::theme::icon::WINDOWED, Color32::WHITE.gamma_multiply(0.75 + 0.25 * hover));
            widgets::hand(&r);
            if r.on_hover_text(g.t("Exit full screen")).clicked() {
                g.set_os_full(false);
            }
        });
    }
    let leave = if g.full { 0.0 } else { g.full_leaving.map_or(0.0, |s| progress(now, s, 0.5)) };
    ctx.data_mut(|d| d.insert_temp(Id::new("full-leave"), leave));
    let sid = Id::new("full-state");
    let mut st: State = ctx.data_mut(|d| d.get_temp(sid)).unwrap_or_default();
    // nowe wejście w pełny ekran (a nie chwilowa bezczynność przy odświeżaniu) zaczyna animacje od nowa
    if st.epoch != g.full_epoch {
        st = State { entered: now, swap: now, epoch: g.full_epoch, ..State::default() };
    }
    st.seen = now;

    // krycie tła jak w reszcie aplikacji (suwak przezroczystości): pod spodem prześwituje akryl
    let glass = 1.0_f32;
    egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| {
        let screen = ui.max_rect();
        let painter = ui.painter_at(screen);
        let item = g.now.item.clone();
        let url = item.as_ref().and_then(|i| data::cover(i, 640));

        // ── tło: rozmyta okładka, nowa wyłania się na poprzedniej przez 1,1 s ──
        if url != st.bg_cur {
            st.bg_prev = st.bg_cur.take();
            st.cc_prev = st.cc_cur.take();
            st.bg_cur = url.clone();
            st.bg_since = f64::MAX;
        }
        let dt = ((now - st.beat_last) as f32).clamp(0.0, 0.05);
        listen(&mut st, g.now.playing, now);
        let bn = st.bnorm;
        // ciągłe odświeżanie, ale tylko tyle razy na sekundę, ile wybrano w ustawieniach
        // zminimalizowane okno: nic się nie odświeża (wróci samo po przywróceniu okna)
        if !ctx.input(|i| i.viewport().minimized.unwrap_or(false)) {
            widgets::next_frame(&ctx);
        }
        // tło jak w pierwotnej wersji: rozmyta okładka (płótno -15 % / -25 %, 130 % × 150 %),
        // nowa wyłania się na poprzedniej przez 1,1 s; bez ruchu
        // delikatne błyski w rytm (jak odległa błyskawica): jasność 0,78 → 1,0 z basu i środka
        let flash = (0.7 * st.beat[0] + 0.3 * st.beat[1]).clamp(0.0, 1.0);
        let dim = |k: f32| {
            let k = k * glass;
            let v = (k * (0.78 + 0.22 * flash) * 255.0) as u8;
            Color32::from_rgba_premultiplied(v, v, v, (k * 255.0) as u8)
        };
        // ── tło: płynna „woda” w kolorach okładki, pęcznieje z basem ──
        let pal = item
            .as_ref()
            .and_then(|i| data::cover(i, 64))
            .and_then(|u| g.images.color(&u))
            .map(|c| c.pal);
        let _ = dim;
        let window = ctx.content_rect();
        let flowing = liquid(ui, &mut st, pal, g.now.playing, dt, window, glass, 0.78 + 0.22 * flash, g.config.blur);
        let base = egui::Shape::rect_filled(window, CornerRadius::same(super::window_radius(&ctx)), BASE);
        root.set(under, egui::Shape::Vec(vec![base, flowing, vignette(window)]));


        // podpis trybu w lewym górnym rogu („Lyrics” / „Tekst”)
        {
            let leaving = if g.full { 0.0 } else { g.full_leaving.map_or(0.0, |s| progress(now, s, 0.5)) };
            let a = ease(progress(now, st.entered, 0.8)) * (1.0 - ease(leaving));
            painter.text(
                screen.min + vec2(40.0, 34.0),
                egui::Align2::LEFT_CENTER,
                g.t("Lyrics"),
                FontId::new(17.0, serif()),
                Color32::WHITE.gamma_multiply(0.85 * a),
            );
        }
        let Some(item) = item else {
            painter.text(screen.center(), egui::Align2::CENTER_CENTER, g.t("Nothing playing"), FontId::proportional(20.0), Color32::WHITE);
            finish(&ctx, ui, &painter, screen, now, &st, sid);
            return;
        };
        let uri = data::uri(&item).to_string();
        if st.uri.is_empty() {
            st.uri.clone_from(&uri);
        } else if st.uri != uri {
            st.uri.clone_from(&uri);
            st.swap = now;
        }

        let lyrics = match g.lyrics.get(&uri) {
            Some(LyricsState::Ready(Some(l))) if !l.lines.is_empty() => Some(l.clone()),
            Some(_) => None,
            None => {
                g.need_lyrics(&item);
                None
            }
        };
        let has = lyrics.is_some();

        // ── geometria ──
        let view = ctx.content_rect();
        let content = screen.shrink(40.0);
        let exit = if g.full { 0.0 } else { g.full_leaving.map_or(0.0, |s| progress(now, s, 0.5)) };
        let e = ease(exit);
        // własny licznik (zerowany przy każdym wejściu), żeby tekst wjeżdżał za każdym razem,
        // także gdy jest już w pamięci i gotowy od pierwszej klatki
        let dt = ui.input(|i| i.stable_dt).min(0.05);
        st.lyr = (st.lyr + (if has { dt } else { -dt }) / 0.6).clamp(0.0, 1.0);
        if st.lyr > 0.0 && st.lyr < 1.0 {
            ctx.request_repaint();
        }
        let open = ease(st.lyr) * (1.0 - e);
        let mut side_w = (0.52 * view.height()).min(0.40 * view.width());
        side_w = side_w.min((content.height() - 150.0).max(120.0));
        let lines_w = (0.46 * view.width()).min(760.0);
        let lw = lines_w * open;
        let margin = 0.06 * view.width() * open;
        let total = side_w + margin + lw;
        let left = content.center().x - total / 2.0;
        let side_x = left + side_w / 2.0;
        let lyr_rect = Rect::from_min_max(pos2(left + side_w + margin, content.top()), pos2(left + total, content.bottom()));

        // poświata dookoła ekranu: miękki blask w kolorze okładki przy krawędziach, gaśnie do środka
        {
            // mglista, czarna winieta: gładki gradient (siatka z kolorami wierzchołków), bez pasków
            let fade = 1.0 - e;
            let depth = 70.0;
            let corner = 8.0_f32;
            // przekrój jak cień wewnętrzny: ciemno przy samej krawędzi, wykładniczy, bardzo miękki zanik
            let prof: Vec<(f32, f32)> = (0..=10)
                .map(|i| {
                    let t = i as f32 / 10.0;
                    let a = 0.5 * ((-4.0 * t).exp() - (-4.0_f32).exp()) / (1.0 - (-4.0_f32).exp());
                    (t, a)
                })
                .collect();
            const ARC: usize = 16;
            let mut mesh = egui::Mesh::default();
            // równo zaokrąglony pierścień: łuki w narożnikach, promień maleje do środka
            let ring = |d: f32| -> Vec<egui::Pos2> {
                // całe okno, razem z miejscem pod paskiem: przyciemnienie kończy się dopiero na samym dole
                let r = ctx.content_rect().shrink(d);
                // jak liquid glass: im głębiej, tym bardziej zaokrąglony pierścień, więc rogi zanikają miękko, bez ukośnej kreski
                let lim = (r.width() / 2.0).min(r.height() / 2.0).max(1.0);
                let rad = (corner + 1.6 * d).min(lim);
                let centers = [
                    (pos2(r.left() + rad, r.top() + rad), std::f32::consts::PI, rad),
                    (pos2(r.right() - rad, r.top() + rad), 1.5 * std::f32::consts::PI, rad),
                    (pos2(r.right() - rad, r.bottom() - rad), 0.0, rad),
                    (pos2(r.left() + rad, r.bottom() - rad), 0.5 * std::f32::consts::PI, rad),
                ];
                let mut v = Vec::with_capacity(4 * (ARC + 1));
                for (c, a0, rad) in centers {
                    for k in 0..=ARC {
                        let a = a0 + k as f32 / ARC as f32 * std::f32::consts::FRAC_PI_2;
                        v.push(c + vec2(a.cos(), a.sin()) * rad);
                    }
                }
                v
            };
            let n = 4 * (ARC + 1);
            for &(d, a) in &prof {
                let col = Color32::from_black_alpha((a * fade * 255.0) as u8);
                for p in ring(d * depth) {
                    mesh.colored_vertex(p, col);
                }
            }
            for w in 0..prof.len() - 1 {
                let (o, i) = ((w * n) as u32, ((w + 1) * n) as u32);
                for s in 0..n as u32 {
                    let nx = (s + 1) % n as u32;
                    mesh.add_triangle(o + s, o + nx, i + s);
                    mesh.add_triangle(o + nx, i + nx, i + s);
                }
            }
            root.set(mist, egui::Shape::mesh(mesh));
        }

        // ── tekst piosenki ──
        if let Some(l) = &lyrics
            && lyr_rect.width() > 4.0
        {
            // przycięcie z zapasem po bokach, żeby poświata i tło nie były ucinane przy lewej krawędzi
            let lp = clipped(&ui.painter().clone(), lyr_rect.expand2(vec2(40.0, 0.0)).intersect(screen));
            if l.synced {
                synced(g, ui, &lp, lyr_rect, lines_w - 12.0, l, &uri, &mut st, now, open);
            } else {
                plain(ui, lyr_rect, l, view);
            }
        }
        // wygaszenie tekstu u góry i dołu (16 %)
        if open > 0.0 {
            let h = screen.height() * 0.13;
            let dark = Color32::from_rgba_unmultiplied(34, 32, 32, 120).gamma_multiply(open);
            let mut top = Mesh::default();
            let (a, b) = (Rect::from_min_size(screen.min, vec2(screen.width(), h)), Color32::TRANSPARENT);
            top.colored_vertex(a.left_top(), dark);
            top.colored_vertex(a.right_top(), dark);
            top.colored_vertex(a.right_bottom(), b);
            top.colored_vertex(a.left_bottom(), b);
            top.add_triangle(0, 1, 2);
            top.add_triangle(0, 2, 3);
            painter.add(top);
            // dolne wygaszenie kończy się dopiero na krawędzi okna: nad paskiem leży na tekście,
            // dalej (pod przyciskami paska) ciągnie się bez progu aż na sam dół
            let edge = ctx.content_rect().bottom();
            let from = screen.bottom() - h;
            let mid = dark.gamma_multiply(h / (edge - from));
            let band = |y0: f32, y1: f32, c0: Color32, c1: Color32| {
                let mut m = Mesh::default();
                m.colored_vertex(pos2(screen.left(), y0), c0);
                m.colored_vertex(pos2(screen.right(), y0), c0);
                m.colored_vertex(pos2(screen.right(), y1), c1);
                m.colored_vertex(pos2(screen.left(), y1), c1);
                m.add_triangle(0, 1, 2);
                m.add_triangle(0, 2, 3);
                m
            };
            painter.add(band(from, screen.bottom(), b, mid));
            root.set(foot, egui::Shape::mesh(band(screen.bottom(), edge, mid, dark)));
        }

        // ── kolumna z okładką ──
        let title_h = 34.0 * 1.35;
        let artist_h = 16.0 * 1.5;
        let wave_h = 64.0;
        let block = side_w + 16.0 + title_h + 6.0 + artist_h + 36.0 + wave_h;
        let top = content.center().y - block / 2.0;
        let art = Rect::from_min_size(pos2(side_x - side_w / 2.0, top), vec2(side_w, side_w));
        let t = progress(now, st.swap, 0.7);
        let (scale, alpha) = ((0.7 + 0.3 * spring(t)) * (1.0 - 0.3 * e), ease(t * 2.0) * (1.0 - e));
        let shown = Rect::from_center_size(art.center(), art.size() * scale);
        let radius = CornerRadius::same(18);
        painter.add(egui::epaint::Shadow { offset: [0, 24], blur: 32, spread: 0, color: Color32::from_black_alpha((150.0 * alpha) as u8) }.as_shape(shown, radius));
        match url.as_deref().and_then(|u| g.images.get(u, 640)) {
            Some(tex) => {
                // coverSwap: scale(.7) rotate(-6deg) → bez obrotu (przy wyjściu odwrotnie);
                // własna siatka z zaokrąglonymi rogami, więc okładka nigdy nie robi się kwadratowa
                let angle = if t < 1.0 || e > 0.0 { -6.0_f32.to_radians() * ((1.0 - spring(t)) + e) } else { 0.0 };
                painter.add(rounded_image(tex.id(), shown, f32::from(radius.nw), angle, Color32::from_white_alpha((alpha * 255.0) as u8)));
            }
            None => {
                painter.rect_filled(shown, radius, p.card2.gamma_multiply(alpha));
                super::theme::paint(&painter, shown.center(), shown.width() * 0.3, icon::MUSIC, p.faint.gamma_multiply(alpha));
            }
        }
        let rise = ease(progress(now, st.swap, 0.5)) * (1.0 - e);
        let lift = 12.0 * (1.0 - super::widgets::float(progress(now, st.swap, 0.8)) * (1.0 - e));
        let text_rect = |y: f32, h: f32| Rect::from_min_size(pos2(side_x - side_w / 2.0, y + lift), vec2(side_w, h));
        // ta sama mgła co za aktywną linią tekstu: miękka, jasna plama za tytułem i wykonawcą
        for (text, font, y, h) in [
            (data::name(&item).to_string(), FontId::new(34.0, serif()), art.bottom() + 16.0, title_h),
            (data::artists(&item), FontId::proportional(16.0), art.bottom() + 16.0 + title_h + 6.0, artist_h),
        ] {
            let width = painter.layout_no_wrap(text, font, Color32::WHITE).size().x.min(side_w);
            let line = Rect::from_center_size(text_rect(y, h).center(), vec2(width, h * 0.8));
            painter.add(fog(line, 44.0, 0.09 * rise));
        }
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(text_rect(art.bottom() + 16.0, title_h)).layout(Layout::top_down(Align::Center)),
            |ui| {
                ui.add(egui::Label::new(RichText::new(data::name(&item)).font(FontId::new(34.0, serif())).color(Color32::WHITE.gamma_multiply(rise))).truncate());
            },
        );
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(text_rect(art.bottom() + 16.0 + title_h + 6.0, artist_h)).layout(Layout::top_down(Align::Center)),
            |ui| {
                ui.add(egui::Label::new(RichText::new(data::artists(&item)).size(16.0).color(Color32::from_white_alpha(168).gamma_multiply(rise))).truncate());
            },
        );
        // fala pod okładką, dokładnie na jej szerokości
        let wave_rect = Rect::from_min_size(pos2(art.left(), art.bottom() + 16.0 + title_h + 6.0 + artist_h + 36.0 + lift), vec2(side_w, wave_h));
        bars(&painter, wave_rect, now as f32, &mut st.bars, bn, st.beat[0], dt, p.accent, rise);
        if rise < 1.0 || t < 1.0 || exit > 0.0 {
            ctx.request_repaint();
        }

        finish(&ctx, ui, &painter, screen, now, &st, sid);
    });
}

/// Equalizer pod okładką: ~36 zaokrąglonych słupków na szerokość okładki, z 8 pasm dźwięku
/// (interpolacja + lekkie drżenie), z szybkim narastaniem i wolnym opadaniem.
#[allow(clippy::too_many_arguments)]
fn bars(painter: &egui::Painter, rect: Rect, t: f32, state: &mut Vec<f32>, bands: [f32; 8], bass: f32, dt: f32, color: Color32, alpha: f32) {
    const N: usize = 36;
    if state.len() != N {
        *state = vec![0.0; N];
    }
    let gap = 3.0;
    let w = (rect.width() - gap * (N as f32 - 1.0)) / N as f32;
    for i in 0..N {
        // niskie pasma po lewej, wysokie po prawej
        let pos = i as f32 / (N - 1) as f32 * 7.0;
        let (lo, f) = (pos.floor() as usize, pos.fract());
        let v = bands[lo] * (1.0 - f) + bands[(lo + 1).min(7)] * f;
        let wobble = 0.82 + 0.18 * (t * 7.0 + i as f32 * 1.37).sin();
        let target = (v * wobble * (0.85 + 0.15 * (i as f32 * 0.9).cos())).clamp(0.0, 1.0).powf(1.3);
        let tau = if target > state[i] { 0.008 } else { 0.06 };
        state[i] += (target - state[i]) * (1.0 - (-dt / tau).exp());
        // słupki rosną w obie strony od środkowej linii; całość „pompuje” razem z basem
        let pump = 0.7 + 1.0 * bass;
        let half = ((1.5 + state[i] * (rect.height() / 2.0 - 2.0)) * pump).max(2.0);
        let x = rect.left() + i as f32 * (w + gap);
        let bar = Rect::from_min_max(pos2(x, rect.center().y - half), pos2(x + w, rect.center().y + half));
        let strength = alpha * (0.55 + 0.45 * state[i]);
        // poświata: powiększone, bardzo przezroczyste kopie słupka
        for (grow, a) in [(7.0_f32, 0.03_f32), (4.5, 0.05), (2.5, 0.08)] {
            let g = bar.expand2(vec2(grow * 0.6, grow));
            painter.rect_filled(g, CornerRadius::same(((w / 2.0) + grow * 0.6).min(255.0) as u8), color.gamma_multiply(strength * a));
        }
        painter.rect_filled(bar, CornerRadius::same((w / 2.0).min(255.0) as u8), color.gamma_multiply(strength));
    }
}

/// Zapis stanu i wejście całego widoku (0,3 s) przez rozjaśnienie z tła.
fn finish(ctx: &egui::Context, ui: &egui::Ui, painter: &egui::Painter, screen: Rect, now: f64, st: &State, sid: Id) {
    let k = progress(now, st.entered, 0.3);
    // wyjście to odwrotność wejścia: pod koniec widok gaśnie do tła (tylko środek, pasek zostaje)
    let leave: f32 = ctx.data(|d| d.get_temp(Id::new("full-leave"))).unwrap_or(0.0);
    let cover = (1.0 - ease(k)).max(ease(((leave - 0.4) / 0.6).clamp(0.0, 1.0)));
    if cover > 0.0 {
        painter.rect_filled(screen, CornerRadius::ZERO, BASE.gamma_multiply(cover));
        ctx.request_repaint();
    }
    let _ = ui;
    ctx.data_mut(|d| d.insert_temp(sid, st.clone()));
}

/// Radialna winieta: przezroczysta w środku, 55 % czerni na brzegach.
fn vignette(r: Rect) -> egui::Shape {
    const N: usize = 56;
    const RINGS: usize = 8;
    let c = pos2(r.left() + r.width() * 0.5, r.top() + r.height() * 0.4);
    let rx = (c.x - r.left()).max(r.right() - c.x) * std::f32::consts::SQRT_2;
    let ry = (c.y - r.top()).max(r.bottom() - c.y) * std::f32::consts::SQRT_2;
    let mut mesh = Mesh::default();
    for k in 0..=RINGS {
        let f = 0.3 + 0.7 * k as f32 / RINGS as f32;
        let a = 80.0 * (f - 0.3) / 0.7;
        for i in 0..N {
            let ang = i as f32 / N as f32 * std::f32::consts::TAU;
            mesh.colored_vertex(pos2(c.x + rx * f * ang.cos(), c.y + ry * f * ang.sin()), Color32::from_black_alpha(a as u8));
        }
    }
    for k in 0..RINGS {
        for i in 0..N {
            let (a, b) = ((k * N + i) as u32, (k * N + (i + 1) % N) as u32);
            let (c2, d) = (a + N as u32, b + N as u32);
            mesh.add_triangle(a, b, c2);
            mesh.add_triangle(b, d, c2);
        }
    }
    egui::Shape::mesh(mesh)
}

/// Tekst z czasami: aktywna linia rośnie i jaśnieje, a cała kolumna płynnie jedzie tak,
/// żeby aktywna linia była na 45 % wysokości.
#[allow(clippy::too_many_arguments)]
fn synced(g: &mut Gui, ui: &mut egui::Ui, painter: &egui::Painter, rect: Rect, wrap: f32, l: &super::Lyrics, uri: &str, st: &mut State, now: f64, open: f32) {
    let view = ui.ctx().content_rect();
    let fs = (0.03 * view.width()).clamp(24.0, 42.0);
    let key = format!("{uri}|{}|{}", wrap as i32, fs as i32);
    let font = FontId::new(fs, serif());
    if st.key != key {
        st.key = key;
        st.heights = l
            .lines
            .iter()
            .map(|(_, text)| painter.layout(line_text(text).to_string(), font.clone(), Color32::WHITE, wrap).size().y + 20.0)
            .collect();
        let mut y = 0.0;
        st.tops = st.heights.iter().map(|h| { let t = y; y += h; t }).collect();
        st.line = Some(usize::MAX);
    }
    let position = g.now.position();
    let current = l.lines.iter().rposition(|(at, _)| *at <= position);
    let center = current.unwrap_or(0).min(l.lines.len().saturating_sub(1));
    let target = rect.height() * 0.45 - (st.tops[center] + st.heights[center] / 2.0);
    if st.line == Some(usize::MAX) {
        st.off_from = target;
        st.off_to = target;
        st.off_since = now - 10.0;
        st.line = current;
    } else if st.line != current {
        st.off_from = st.off_from + (st.off_to - st.off_from) * ease(progress(now, st.off_since, 0.9));
        st.off_to = target;
        st.off_since = now;
        st.line = current;
    }
    let k = progress(now, st.off_since, 0.9);
    if k < 1.0 {
        ui.ctx().request_repaint();
    }
    if g.now.playing {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
    }
    let mut seek = None;
    for (i, (at, text)) in l.lines.iter().enumerate() {
        // przesuwanie jak fala: linie bliżej aktywnej ruszają pierwsze, dalsze z opóźnieniem
        let lag = (i as f32 - center as f32).abs().min(4.0) / 4.0;
        let local = ((k - 0.15 * lag) / 0.85).clamp(0.0, 1.0);
        let local = local * local * (3.0 - 2.0 * local);
        let offset = st.off_from + (st.off_to - st.off_from) * (0.5 * ease(local) + 0.5 * local);
        let y = rect.top() + offset + st.tops[i];
        let h = st.heights[i];
        if y + h < rect.top() - 4.0 || y > rect.bottom() + 4.0 {
            continue;
        }
        let row = Rect::from_min_size(pos2(rect.left(), y), vec2(wrap, h)).intersect(rect);
        let mut on = ui.ctx().animate_value_with_time(Id::new(("full-line", uri, i)), if current == Some(i) { 1.0 } else { 0.0 }, 0.45);
        on = ease(on);
        // fala: linie wypływają kolejno, im dalej od aktywnej, tym później i z większym przesunięciem
        let dist = (i as f32 - center as f32).abs().min(7.0) / 7.0;
        let wave = ease(((open - 0.55 * dist) / 0.45).clamp(0.0, 1.0));
        let mut opacity = (0.28 + 0.72 * on) * wave;
        if row.width() > 0.0 && row.height() > 0.0 {
            let r = ui.interact(row, Id::new(("full-line-hit", i)), Sense::click());
            if r.hovered() && current != Some(i) {
                opacity = opacity.max(0.65 * wave);
                widgets::hand(&r);
            }
            if r.clicked() {
                seek = Some(*at);
            }
        }
        // jeden układ tekstu w stałym rozmiarze; skalowanie robi transformacja (bez przeliczania glifów co klatkę)
        let scale = 0.94 + 0.06 * on;
        let galley = painter.layout(line_text(text).to_string(), font.clone(), Color32::PLACEHOLDER, wrap);
        let drop = 26.0 * (1.0 - wave);
        let pos = pos2(rect.left(), y + 10.0 + (h - 20.0 - galley.size().y) / 2.0 + drop);
        let origin = pos2(rect.left(), pos.y + h / 2.0 - 10.0);
        let xf = egui::emath::TSTransform::new(origin.to_vec2() * (1.0 - scale), scale);
        // przy górnej i dolnej krawędzi listy linia gaśnie cała, zanim cokolwiek zdąży ją przeciąć
        let edge = edge_fade(rect, pos.y, pos.y + galley.size().y);
        opacity *= edge;
        // tło z falistą obwódką za całą śpiewaną linią, plus delikatna, ciasna aureola przy samych literach
        let glow = opacity * on;
        // ramka ma własne, szybsze wygaszanie: po zmianie wersu nie mogą świecić dwie naraz
        let active = current == Some(i);
        let boxed = edge * wave * ui.ctx().animate_value_with_time(Id::new(("full-box", uri, i)), if active { 1.0 } else { 0.0 }, if active { 0.22 } else { 0.08 });
        if boxed > 0.02 {
            let text_area = galley.rows.iter().fold(Rect::NOTHING, |all, row| all.union(row.rect()));
            let mut s = scalloped(text_area.translate(pos.to_vec2()).expand2(vec2(20.0, 9.0)), boxed, whiteness(st.liq_pal));
            s.transform(xf);
            painter.add(s);
        }
        if glow > 0.02 {
            for k in 0..8 {
                let ang = k as f32 / 8.0 * std::f32::consts::TAU;
                let mut s = egui::Shape::galley(pos + vec2(ang.cos(), ang.sin()) * 1.4, galley.clone(), Color32::WHITE.gamma_multiply(glow * 0.05));
                s.transform(xf);
                painter.add(s);
            }
        }
        let mut shape = egui::Shape::galley(pos, galley, Color32::WHITE.gamma_multiply(opacity));
        shape.transform(xf);
        painter.add(shape);
    }
    if let Some(at) = seek {
        g.seek(at);
    }
}

/// Krycie linii tekstu zależnie od odległości od krawędzi listy: 0, gdy jej dotyka, 1 od 70 px w głąb.
fn edge_fade(list: Rect, top: f32, bottom: f32) -> f32 {
    ease(((top - list.top()).min(list.bottom() - bottom) / 70.0).clamp(0.0, 1.0))
}

/// Miękka plama światła wokół prostokąta: zaokrąglony prostokąt, którego krycie spada gładko do zera
/// na odległości `spread` (siatka z kolorami wierzchołków, więc bez schodków i bez dublowania tekstu).
fn fog(rect: Rect, spread: f32, alpha: f32) -> egui::Shape {
    const ARC: usize = 10;
    // (odsunięcie od prostokąta 0–1, krycie względne): łagodny, wykładniczy zanik
    const PROFILE: [(f32, f32); 6] = [(0.0, 1.0), (0.2, 0.62), (0.4, 0.34), (0.6, 0.15), (0.8, 0.04), (1.0, 0.0)];
    let core = rect.shrink2(vec2(0.0, rect.height() * 0.15));
    let ring = |d: f32| -> Vec<egui::Pos2> {
        let r = core.expand(d);
        let rad = (core.height() / 2.0 + d).min(r.width() / 2.0).min(r.height() / 2.0);
        let centers = [
            (pos2(r.left() + rad, r.top() + rad), std::f32::consts::PI),
            (pos2(r.right() - rad, r.top() + rad), 1.5 * std::f32::consts::PI),
            (pos2(r.right() - rad, r.bottom() - rad), 0.0),
            (pos2(r.left() + rad, r.bottom() - rad), 0.5 * std::f32::consts::PI),
        ];
        let mut v = Vec::with_capacity(4 * (ARC + 1));
        for (c, a0) in centers {
            for k in 0..=ARC {
                let a = a0 + k as f32 / ARC as f32 * std::f32::consts::FRAC_PI_2;
                v.push(c + vec2(a.cos(), a.sin()) * rad);
            }
        }
        v
    };
    let n = 4 * (ARC + 1);
    let mut mesh = Mesh::default();
    for (t, k) in PROFILE {
        let color = Color32::from_white_alpha((alpha.clamp(0.0, 1.0) * k * 255.0) as u8);
        for p in ring(t * spread) {
            mesh.colored_vertex(p, color);
        }
    }
    // wypełnienie środka (pierścień o odsunięciu 0 jest wypukły)
    for i in 1..(n as u32 - 1) {
        mesh.add_triangle(0, i, i + 1);
    }
    for w in 0..PROFILE.len() - 1 {
        let (o, i) = ((w * n) as u32, ((w + 1) * n) as u32);
        for s in 0..n as u32 {
            let nx = (s + 1) % n as u32;
            mesh.add_triangle(o + s, o + nx, i + s);
            mesh.add_triangle(o + nx, i + nx, i + s);
        }
    }
    egui::Shape::mesh(mesh)
}

/// Ile bieli jest w tle (0–1): po najjaśniejszym z kolorów, z których liczone jest płynne tło.
pub fn whiteness(pal: Option<[[f32; 3]; 5]>) -> f32 {
    let lightest = pal.iter().flatten().map(|c| (0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]) / 255.0).fold(0.0, f32::max);
    ((lightest - 0.55) / 0.2).clamp(0.0, 1.0)
}

/// Kolor podświetlenia: od jasnej mgiełki (biel o kryciu 46) do przyciemnienia przy białym tle
/// (czerń o kryciu 130). Ten sam za śpiewaną linią i, w motywie Full Dynamic, pod zaznaczeniami.
pub fn box_fill(white: f32, k: f32) -> Color32 {
    let light = (46.0 * (1.0 - white) * k) as u8;
    Color32::from_rgba_premultiplied(light, light, light, ((46.0 + 84.0 * white) * k) as u8)
}

/// Zaokrąglony prostokąt z drobnymi falkami na brzegu, w jednym kolorze: jasnym,
/// a przy białych okładkach ciemnym (`white` 0–1), żeby biały tekst było widać.
fn scalloped(rect: Rect, alpha: f32, white: f32) -> egui::Shape {
    const BUMP: f32 = 2.5;
    const PERIOD: f32 = 14.0;
    let radius = 26.0_f32.min(rect.height() / 2.0).min(rect.width() / 2.0);
    let (w, h) = (rect.width() - 2.0 * radius, rect.height() - 2.0 * radius);
    let quarter = std::f32::consts::FRAC_PI_2 * radius;
    let length = 2.0 * (w + h) + 4.0 * quarter;
    // całkowita liczba falek, żeby obwódka domknęła się bez szwu
    let waves = (length / PERIOD).round().max(1.0);
    let count = (waves * 8.0) as usize;
    let mut points = Vec::with_capacity(count);
    for i in 0..count {
        let mut s = i as f32 / count as f32 * length;
        // boki i rogi po kolei: góra, prawy górny, prawy, prawy dolny, dół, lewy dolny, lewy, lewy górny
        let sides = [w, quarter, h, quarter, w, quarter, h, quarter];
        let mut part = 0;
        while part < 7 && s > sides[part] {
            s -= sides[part];
            part += 1;
        }
        let corner = |cx: f32, cy: f32, from: f32| {
            let a = from + s / radius.max(1.0);
            let normal = vec2(a.cos(), a.sin());
            (pos2(cx, cy) + normal * radius, normal)
        };
        use std::f32::consts::{FRAC_PI_2, PI};
        let (at, normal) = match part {
            0 => (pos2(rect.left() + radius + s, rect.top()), vec2(0.0, -1.0)),
            1 => corner(rect.right() - radius, rect.top() + radius, -FRAC_PI_2),
            2 => (pos2(rect.right(), rect.top() + radius + s), vec2(1.0, 0.0)),
            3 => corner(rect.right() - radius, rect.bottom() - radius, 0.0),
            4 => (pos2(rect.right() - radius - s, rect.bottom()), vec2(0.0, 1.0)),
            5 => corner(rect.left() + radius, rect.bottom() - radius, FRAC_PI_2),
            6 => (pos2(rect.left(), rect.bottom() - radius - s), vec2(-1.0, 0.0)),
            _ => corner(rect.left() + radius, rect.top() + radius, PI),
        };
        let phase = i as f32 / count as f32 * waves * PI;
        // gładka fala (bez ostrych dołków)
        points.push((at, BUMP * phase.sin().powi(2), normal));
    }
    // jedna siatka bez nakładających się kawałków: jednolite wypełnienie (bez obwódki) i wygładzony brzeg.
    // Kreska z `closed_line` na tak drobnej fali wyrzucała ostre kolce w głąb ramki (prążki).
    let k = alpha.clamp(0.0, 1.0);
    let fill = box_fill(white, k);
    // (odsunięcie od brzegu, kolor) kolejnych pierścieni
    let rings = [(None, fill), (Some(-0.5), fill), (Some(0.5), Color32::TRANSPARENT)];
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.center(), fill);
    for (offset, color) in rings {
        for (base, wave, normal) in &points {
            // `None`: bez fali, żeby środek był wypukły (wachlarz po fali nakładał trójkąty na siebie)
            let out = offset.map_or(-4.0, |o| *wave + o);
            mesh.colored_vertex(*base + *normal * out, color);
        }
    }
    let n = count as u32;
    for i in 0..n {
        let j = (i + 1) % n;
        mesh.add_triangle(0, 1 + i, 1 + j);
        for ring in 0..rings.len() as u32 - 1 {
            let (a, b) = (1 + ring * n, 1 + (ring + 1) * n);
            mesh.add_triangle(a + i, b + i, b + j);
            mesh.add_triangle(a + i, b + j, a + j);
        }
    }
    egui::Shape::mesh(mesh)
}

fn line_text(text: &str) -> &str {
    if text.trim().is_empty() { "♪" } else { text }
}

/// Tekst bez czasów: zwykłe przewijanie, równa jasność.
fn plain(ui: &mut egui::Ui, rect: Rect, l: &super::Lyrics, view: Rect) {
    let size = (0.02 * view.width()).clamp(20.0, 28.0);
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        egui::ScrollArea::vertical().id_salt("full-plain").auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(view.height() * 0.30);
            for (_, text) in &l.lines {
                ui.add(egui::Label::new(RichText::new(line_text(text)).font(FontId::new(size, serif())).color(Color32::WHITE.gamma_multiply(0.9))).wrap());
                ui.add_space(8.0);
            }
            ui.add_space(view.height() * 0.30);
        });
    });
}

/// Płynne tło („marmur”): kolory okładki rozlane w wolno płynącym, wielokrotnie zawiniętym szumie,
/// liczone na karcie graficznej (własny shader GLSL). Bas przyspiesza przepływ, mocniej zawija
/// smugi i rozjaśnia pole; na pauzie ruch łagodnie zamiera.
#[allow(clippy::too_many_arguments)]
fn liquid(ui: &egui::Ui, st: &mut State, pal: Option<[Color32; 5]>, playing: bool, dt: f32, rect: Rect, alpha: f32, flash: f32, blur: f32) -> egui::Shape {
    // paleta przechodzi do nowej okładki przez ~1 s
    let target: [[f32; 3]; 5] = pal.map_or([[38.0, 38.0, 46.0]; 5], |p| p.map(|c| [c.r() as f32, c.g() as f32, c.b() as f32]));
    let cur = st.liq_pal.get_or_insert(target);
    let k = 1.0 - (-dt / 0.35).exp();
    for i in 0..5 {
        for j in 0..3 {
            cur[i][j] += (target[i][j] - cur[i][j]) * k;
        }
    }
    let mut colors = [0.0f32; 15];
    for i in 0..5 {
        for j in 0..3 {
            colors[i * 3 + j] = cur[i][j] / 255.0;
        }
    }
    // bas: szybkie narastanie, wolny powrót
    let bass = if playing { st.beat[0] } else { 0.0 };
    let tau = if bass > st.liq_swell { 0.07 } else { 0.4 };
    st.liq_swell += (bass - st.liq_swell) * (1.0 - (-dt / tau).exp());
    let speed_target = if playing { 0.35 + 0.9 * st.liq_swell } else { 0.0 };
    st.liq_speed += (speed_target - st.liq_speed) * (1.0 - (-dt / 0.6).exp());
    st.liq_t += dt * st.liq_speed;
    let u = LiquidUniforms { time: st.liq_t, bass: st.liq_swell, colors, alpha, flash, blur, now: ui.input(|i| i.time) };
    let callback = eframe::egui_glow::CallbackFn::new(move |info, painter| draw_liquid(painter.gl(), info, &u));
    egui::Shape::Callback(egui::PaintCallback { rect, callback: std::sync::Arc::new(callback) })
}

#[derive(Clone, Copy)]
struct LiquidUniforms {
    time: f32,
    bass: f32,
    colors: [f32; 15],
    alpha: f32,
    flash: f32,
    blur: f32,
    now: f64,
}

/// Zasoby GL płynnego tła. Pole liczymy do małej tekstury (połowa rozdzielczości, ~30 kl./s),
/// a co klatkę tylko ją rozciągamy na ekran: to drugie prawie nic nie kosztuje.
struct LiquidGl {
    field: eframe::glow::Program,
    blit: eframe::glow::Program,
    vao: eframe::glow::VertexArray,
    target: Option<(eframe::glow::Framebuffer, eframe::glow::Texture, i32, i32)>,
    last: f64,
    /// Z czego policzono obecną teksturę (czas, bas, rozmycie, kolory): bez zmian nie liczymy od nowa.
    drawn: [f32; 18],
}

// SAFETY: obiekty GL to tylko numery; używamy ich wyłącznie na wątku okna, w wywołaniu rysowania
unsafe impl Send for LiquidGl {}

/// Czy tekstura pola jest zajęta (żeby zwalniać ją tylko raz po wyjściu z trybu).
static LIQUID_LIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Wywoływane w zwykłym widoku: jeśli tekstura płynnego tła jeszcze istnieje, zwalnia ją przy najbliższym rysowaniu.
pub fn release(ui: &egui::Ui) {
    use std::sync::atomic::Ordering;
    if !LIQUID_LIVE.swap(false, Ordering::Relaxed) {
        return;
    }
    let callback = eframe::egui_glow::CallbackFn::new(|_, painter| {
        use eframe::glow::HasContext as _;
        let gl = painter.gl();
        let mut guard = LIQUID.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(Some(res)) = guard.as_mut()
            && let Some((fb, tex, _, _)) = res.target.take()
        {
            unsafe {
                gl.delete_framebuffer(fb);
                gl.delete_texture(tex);
            }
        }
    });
    let rect = Rect::from_min_size(ui.max_rect().min, vec2(1.0, 1.0));
    ui.painter().add(egui::PaintCallback { rect, callback: std::sync::Arc::new(callback) });
}

/// Tworzone raz, przy pierwszym rysowaniu (None w środku = nie udało się, nie próbujemy ponownie).
static LIQUID: std::sync::Mutex<Option<Option<LiquidGl>>> = std::sync::Mutex::new(None);

/// Skala tekstury pola względem ekranu: bez rozmycia i przy pełnym rozmyciu (mniej pikseli do policzenia).
const LIQUID_SCALE: f32 = 0.45;
const LIQUID_SCALE_BLURRED: f32 = 0.07;

const LIQUID_VS: &str = r#"
const vec2 V[3] = vec2[3](vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
out vec2 v_uv;
void main() {
    vec2 p = V[gl_VertexID];
    v_uv = p * 0.5 + 0.5;
    gl_Position = vec4(p, 0.0, 1.0);
}
"#;

const LIQUID_FS: &str = r#"
#ifdef GL_ES
precision highp float;
#endif
in vec2 v_uv;
out vec4 o_col;
uniform vec2 u_res;
uniform float u_time;
uniform float u_bass;
uniform vec3 u_pal[5];
uniform float u_blur;

float hash(vec2 p) {
    p = fract(p * vec2(127.1, 311.7));
    p += dot(p, p + 34.23);
    return fract(p.x * p.y);
}
float noise(vec2 p) {
    vec2 i = floor(p);
    vec2 f = fract(p);
    vec2 w = f * f * (3.0 - 2.0 * f);
    float a = hash(i);
    float b = hash(i + vec2(1.0, 0.0));
    float c = hash(i + vec2(0.0, 1.0));
    float d = hash(i + vec2(1.0, 1.0));
    return mix(mix(a, b, w.x), mix(c, d, w.x), w.y);
}
float fbm(vec2 p) {
    float v = 0.0;
    float amp = 0.5;
    mat2 rot = mat2(1.6, 1.2, -1.2, 1.6);
    for (int i = 0; i < 3; i++) {
        // rozmycie gasi drobne oktawy szumu (zostaje ich średnia, więc jasność się nie zmienia)
        v += amp * mix(noise(p), 0.5, i == 0 ? 0.0 : u_blur);
        p = rot * p;
        amp *= 0.5;
    }
    return v;
}
void main() {
    vec2 p = (v_uv - 0.5) * vec2(u_res.x / max(u_res.y, 1.0), 1.0) * 2.2;
    float t = u_time;
    // dwa poziomy zawinięcia: pole płynie po samym sobie, stąd marmurowe smugi
    vec2 q = vec2(fbm(p + 0.06 * t), fbm(p + vec2(5.2, 1.3) - 0.05 * t));
    float warp = (3.6 + 1.6 * u_bass) * (1.0 - 0.4 * u_blur);
    vec2 r = vec2(fbm(p + warp * q + vec2(1.7, 9.2) + 0.15 * t), fbm(p + warp * q + vec2(8.3, 2.8) + 0.126 * t));
    float f = fbm(p + warp * r + 0.08 * t);

    vec3 col = mix(u_pal[0], u_pal[1], clamp(f * f * 2.4, 0.0, 1.0));
    col = mix(col, u_pal[2], clamp(length(q) - 0.35, 0.0, 1.0) * 0.7);
    col = mix(col, u_pal[3], clamp(r.x * r.x * 1.6 - 0.25, 0.0, 1.0) * 0.8);
    col = mix(col, u_pal[4], smoothstep(0.62, 0.95, f) * 0.55);
    // światło i cień smug; bas rozjaśnia całość
    float shade = f * f * f + 0.6 * f * f + 0.5 * f;
    col *= (0.12 + 1.55 * shade) * (0.85 + 0.35 * u_bass);
    // jasne grzbiety smug, jak w marmurze
    col += u_pal[1] * smoothstep(0.68, 0.98, f) * 0.35;
    o_col =vec4(clamp(col, 0.0, 1.0), 1.0);
}
"#;

/// Rozciągnięcie gotowego pola na ekran (filtr liniowy), z kryciem i błyskiem w rytm.
const BLIT_FS: &str = r#"
#ifdef GL_ES
precision mediump float;
#endif
in vec2 v_uv;
out vec4 o_col;
uniform sampler2D u_tex;
uniform float u_alpha;
uniform float u_flash;
void main() {
    vec3 c = texture(u_tex, v_uv).rgb * u_flash;
    o_col = vec4(c * u_alpha, u_alpha);
}
"#;

fn draw_liquid(gl: &eframe::glow::Context, info: egui::PaintCallbackInfo, u: &LiquidUniforms) {
    use eframe::glow::{self, HasContext as _};
    let mut guard = LIQUID.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        *guard = Some(build_liquid(gl));
    }
    let Some(Some(res)) = guard.as_mut() else { return };
    let vp = info.viewport_in_pixels();
    let scale = LIQUID_SCALE + (LIQUID_SCALE_BLURRED - LIQUID_SCALE) * u.blur;
    let (sw, sh) = (((vp.width_px as f32) * scale).max(1.0) as i32, ((vp.height_px as f32) * scale).max(1.0) as i32);
    unsafe {
        // tekstura docelowa (od nowa przy zmianie rozmiaru okna)
        let mut fresh = false;
        if res.target.is_none_or(|(_, _, w, h)| w != sw || h != sh) {
            if let Some((fb, tex, _, _)) = res.target.take() {
                gl.delete_framebuffer(fb);
                gl.delete_texture(tex);
            }
            let Ok(tex) = gl.create_texture() else { return };
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, sw, sh, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
            let Ok(fb) = gl.create_framebuffer() else { return };
            let prev = gl.get_parameter_i32(glow::FRAMEBUFFER_BINDING);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fb));
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
            gl.bind_framebuffer(glow::FRAMEBUFFER, std::num::NonZeroU32::new(prev as u32).map(glow::NativeFramebuffer));
            res.target = Some((fb, tex, sw, sh));
            LIQUID_LIVE.store(true, std::sync::atomic::Ordering::Relaxed);
            fresh = true;
        }
        let Some((fb, tex, _, _)) = res.target else { return };
        gl.bind_vertex_array(Some(res.vao));

        // pole: najwyżej 60 razy na sekundę (mniej, gdy tak ustawiono), w zmniejszonej rozdzielczości
        let hz = f64::from(widgets::fps().min(60));
        let mut inputs = [u.time; 18];
        inputs[1] = u.bass;
        inputs[2] = u.blur;
        inputs[3..].copy_from_slice(&u.colors);
        if fresh || (inputs != res.drawn && (u.now - res.last >= 0.85 / hz || u.now < res.last)) {
            res.last = u.now;
            res.drawn = inputs;
            let prev = gl.get_parameter_i32(glow::FRAMEBUFFER_BINDING);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fb));
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::BLEND);
            gl.viewport(0, 0, sw, sh);
            gl.use_program(Some(res.field));
            let loc = |name: &str| gl.get_uniform_location(res.field, name);
            gl.uniform_2_f32(loc("u_res").as_ref(), sw as f32, sh as f32);
            gl.uniform_1_f32(loc("u_time").as_ref(), u.time);
            gl.uniform_1_f32(loc("u_bass").as_ref(), u.bass);
            gl.uniform_3_f32_slice(loc("u_pal").as_ref(), &u.colors);
            gl.uniform_1_f32(loc("u_blur").as_ref(), u.blur);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            // przywrócenie stanu, w którym egui rysuje
            gl.bind_framebuffer(glow::FRAMEBUFFER, std::num::NonZeroU32::new(prev as u32).map(glow::NativeFramebuffer));
            gl.enable(glow::BLEND);
            gl.enable(glow::SCISSOR_TEST);
            gl.viewport(vp.left_px, vp.from_bottom_px, vp.width_px, vp.height_px);
        }

        // rozciągnięcie na ekran
        gl.use_program(Some(res.blit));
        let loc = |name: &str| gl.get_uniform_location(res.blit, name);
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.uniform_1_i32(loc("u_tex").as_ref(), 0);
        gl.uniform_1_f32(loc("u_alpha").as_ref(), u.alpha);
        gl.uniform_1_f32(loc("u_flash").as_ref(), u.flash);
        gl.draw_arrays(glow::TRIANGLES, 0, 3);
        gl.bind_vertex_array(None);
    }
}

fn compile(gl: &eframe::glow::Context, fs: &str) -> Option<eframe::glow::Program> {
    use eframe::glow::HasContext as _;
    let version = eframe::egui_glow::ShaderVersion::get(gl);
    unsafe {
        let program = gl.create_program().ok()?;
        let mut shaders = Vec::new();
        for (kind, src) in [(eframe::glow::VERTEX_SHADER, LIQUID_VS), (eframe::glow::FRAGMENT_SHADER, fs)] {
            let shader = gl.create_shader(kind).ok()?;
            gl.shader_source(shader, &format!("{}\n{}", version.version_declaration(), src));
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                eprintln!("liquid backdrop shader: {}", gl.get_shader_info_log(shader));
                return None;
            }
            gl.attach_shader(program, shader);
            shaders.push(shader);
        }
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            eprintln!("liquid backdrop link: {}", gl.get_program_info_log(program));
            return None;
        }
        for s in shaders {
            gl.detach_shader(program, s);
            gl.delete_shader(s);
        }
        Some(program)
    }
}

fn build_liquid(gl: &eframe::glow::Context) -> Option<LiquidGl> {
    use eframe::glow::HasContext as _;
    if !eframe::egui_glow::ShaderVersion::get(gl).is_new_shader_interface() {
        eprintln!("liquid backdrop: GLSL too old");
        return None;
    }
    let field = compile(gl, LIQUID_FS)?;
    let blit = compile(gl, BLIT_FS)?;
    let vao = unsafe { gl.create_vertex_array().ok()? };
    Some(LiquidGl { field, blit, vao, target: None, last: f64::MIN, drawn: [f32::NAN; 18] })
}

#[cfg(test)]
mod frame_tests {
    use super::*;

    #[test]
    fn frame_darkens_only_for_white_covers() {
        assert_eq!(whiteness(Some([[120.0, 40.0, 60.0]; 5])), 0.0);
        let mut pal = [[120.0, 40.0, 60.0]; 5];
        pal[2] = [240.0, 240.0, 240.0];
        assert_eq!(whiteness(Some(pal)), 1.0);
    }

    fn mesh() -> Mesh {
        match scalloped(Rect::from_min_size(pos2(10.0, 10.0), vec2(500.0, 62.0)), 1.0, 0.0) {
            egui::Shape::Mesh(m) => (*m).clone(),
            _ => panic!("expected a mesh"),
        }
    }

    /// Trójkąt odwrócony względem pozostałych leży na innym: przezroczystość się sumuje i widać prążki.
    #[test]
    fn lines_vanish_before_they_are_cut() {
        let list = Rect::from_min_max(pos2(0.0, 100.0), pos2(400.0, 700.0));
        assert_eq!(edge_fade(list, 660.0, 720.0), 0.0);
        assert_eq!(edge_fade(list, 90.0, 150.0), 0.0);
        assert_eq!(edge_fade(list, 640.0, 700.0), 0.0);
        assert_eq!(edge_fade(list, 300.0, 400.0), 1.0);
    }

    #[test]
    fn frame_has_no_overlapping_triangles() {
        let m = mesh();
        let flipped = m.indices.chunks(3).filter(|t| {
            let [a, b, c] = [0, 1, 2].map(|k| m.vertices[t[k] as usize].pos);
            (b - a).x * (c - a).y - (b - a).y * (c - a).x < -0.01
        });
        assert_eq!(flipped.count(), 0);
    }
}
