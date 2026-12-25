//! Strona statystyk: profil, czas słuchania na tym komputerze i kalendarz dni.

use super::{Gui, View, data, theme, widgets};
use crate::stats::{self, Day, Summary};
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Layout, Rect, Sense, Stroke};
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// Otwarta strona odświeża liczby co tyle.
const REFRESH: Duration = Duration::from_secs(10);

#[derive(Default, Clone, Copy, PartialEq)]
enum Mode {
    #[default]
    Daily,
    Weekly,
    Cumulative,
}

#[derive(Default)]
pub struct State {
    days: Option<BTreeMap<i64, Day>>,
    mode: Mode,
    asked: Option<Instant>,
}

fn load(g: &mut Gui) {
    g.call("stats", Value::Null, |g, r| {
        if let (Ok(v), View::Stats(s)) = (r, &mut g.view) {
            let days: stats::Days = serde_json::from_value(v).unwrap_or_default();
            s.days = Some(days.into_iter().filter_map(|(date, day)| Some((stats::day_number(&date)?, day))).collect());
        }
    });
}

pub fn show(g: &mut Gui, ui: &mut egui::Ui, s: &mut State) {
    let p = g.p;
    if s.asked.is_none_or(|t| t.elapsed() >= REFRESH) {
        s.asked = Some(Instant::now());
        load(g);
    }
    ui.ctx().request_repaint_after(REFRESH);
    let Some(days) = &s.days else {
        profile(g, ui, "");
        ui.add_space(20.0);
        widgets::skeleton(ui, &p, 4);
        return;
    };
    let today = stats::day_number(&stats::today()).unwrap_or_default();
    let summary = stats::summary(days, today);
    let line = match summary.first {
        Some(first) => g.lang.f("Listening on this computer since {0}", &[&date(g, first)]),
        None => g.t("Nothing counted yet. Play something and it will show up here.").to_string(),
    };
    profile(g, ui, &line);
    ui.add_space(20.0);
    tiles(g, ui, &summary);
    calendar(g, ui, &mut s.mode, days, today, summary.total);
}

/// Zdjęcie i nazwa konta.
fn profile(g: &mut Gui, ui: &mut egui::Ui, line: &str) {
    let p = g.p;
    let me = g.me.clone().unwrap_or_default();
    let name = data::str_of(&me, "display_name");
    let name = if name.is_empty() { data::id(&me) } else { name };
    let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 88.0), Sense::hover());
    let face = Rect::from_min_size(egui::pos2(row.left(), row.center().y - 40.0), egui::vec2(80.0, 80.0));
    let url = data::image_url(&me["images"], 160);
    widgets::avatar(ui, &p, &mut g.images, url.as_deref(), name, face);
    let width = (row.right() - face.right() - 20.0).max(0.0);
    let title = widgets::elided(ui, name, FontId::new(32.0, theme::serif()), p.text, width);
    ui.painter().galley(egui::pos2(face.right() + 20.0, row.center().y - 32.0), title, p.text);
    let sub = widgets::elided(ui, line, FontId::proportional(13.5), p.muted, width);
    ui.painter().galley(egui::pos2(face.right() + 20.0, row.center().y + 12.0), sub, p.muted);
}

fn minutes(g: &Gui, ms: u64) -> String {
    g.lang.f("{0} min", &[&g.lang.number(ms / 60_000)])
}

fn date(g: &Gui, day: i64) -> String {
    let (y, m, d) = stats::civil(day);
    data::date(&format!("{y:04}-{m:02}-{d:02}"), g.lang.code() == "pl")
}

fn tiles(g: &mut Gui, ui: &mut egui::Ui, s: &Summary) {
    let p = g.p;
    // godziny pod spodem, gdy same minuty robią się nieczytelne
    let hours = |ms: u64| {
        if ms < 3_600_000 {
            return String::new();
        }
        g.lang.f("{0} hr {1} min", &[&g.lang.number(ms / 3_600_000), &(ms / 60_000 % 60)])
    };
    let days = |n: u64| g.t(if n == 1 { "day" } else { "days" }).to_string();
    let listened = [("Today", s.today), ("Last 7 days", s.week), ("Last 30 days", s.month), ("Last 12 months", s.year), ("All time", s.total)];
    let mut tiles: Vec<(&'static str, String, String)> =
        listened.into_iter().map(|(label, ms)| (label, minutes(g, ms), hours(ms))).collect();
    tiles.push(("Average per day", minutes(g, s.average), String::new()));
    let (best, when) = s.best.map_or((0, String::new()), |(day, ms)| (ms, date(g, day)));
    tiles.push(("Best day", minutes(g, best), when));
    tiles.push(("Current streak", g.lang.number(s.streak), days(s.streak)));
    tiles.push(("Longest streak", g.lang.number(s.longest_streak), days(s.longest_streak)));
    tiles.push(("Songs played", g.lang.number(s.songs), g.t("Heard for at least 30 s").to_string()));

    let gap = 12.0;
    let width = ui.available_width();
    let cols = (((width + gap) / (150.0 + gap)).floor() as usize).clamp(1, 5);
    let tile = egui::vec2((width - gap * (cols as f32 - 1.0)) / cols as f32, 92.0);
    let rows = tiles.len().div_ceil(cols);
    let (area, _) = ui.allocate_exact_size(egui::vec2(width, rows as f32 * (tile.y + gap) - gap), Sense::hover());
    for (i, (label, value, sub)) in tiles.into_iter().enumerate() {
        let at = egui::vec2((i % cols) as f32 * (tile.x + gap), (i / cols) as f32 * (tile.y + gap));
        let rect = Rect::from_min_size(area.min + at, tile);
        ui.painter().rect_filled(rect, CornerRadius::same(theme::radius::LARGE + 4), p.card);
        let line = |ui: &egui::Ui, text: &str, font: FontId, color: Color32, y: f32| {
            let galley = widgets::elided(ui, text, font, color, rect.width() - 28.0);
            ui.painter().galley(egui::pos2(rect.left() + 16.0, rect.top() + y - galley.size().y / 2.0), galley, color);
        };
        line(ui, g.t(label), FontId::new(12.5, theme::medium()), p.muted, 21.0);
        line(ui, &value, FontId::new(24.0, theme::bold()), p.text, 48.0);
        line(ui, &sub, FontId::proportional(12.0), p.faint, 74.0);
    }
}

/// Kolor kratki: 0 to pusta, 1–4 coraz mocniejszy akcent.
fn shade(p: &theme::Palette, level: usize) -> Color32 {
    match level {
        0 => p.card2,
        n => widgets::lerp_color(p.card2, p.accent, [0.35, 0.55, 0.78, 1.0][n.min(4) - 1]),
    }
}

/// Kalendarz ostatniego roku: kolumna to tydzień. „Dziennie” barwi każdy dzień osobno,
/// „Tygodniowo” i „Narastająco” to słupki z kratek.
fn calendar(g: &mut Gui, ui: &mut egui::Ui, mode: &mut Mode, days: &BTreeMap<i64, Day>, today: i64, total: u64) {
    let p = g.p;
    ui.add_space(24.0);
    let (head, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 40.0), Sense::hover());
    ui.painter().text(head.left_center(), Align2::LEFT_CENTER, g.t("Listening time"), FontId::new(20.0, theme::serif()), p.text);
    let options = [(Mode::Daily, "Daily"), (Mode::Weekly, "Weekly"), (Mode::Cumulative, "Cumulative")];
    let options: Vec<(Mode, String)> = options.into_iter().map(|(m, label)| (m, g.t(label).to_string())).collect();
    let mut bar = ui.new_child(egui::UiBuilder::new().id_salt("stats-mode").max_rect(head).layout(Layout::right_to_left(egui::Align::Center)));
    if let Some(picked) = widgets::segmented(&mut bar, &p, &options, mode) {
        *mode = picked;
    }
    ui.add_space(12.0);

    egui::Frame::new().fill(p.card).corner_radius(CornerRadius::same(theme::radius::XL)).inner_margin(20).show(ui, |ui| {
        let width = ui.available_width();
        // wąskie okno pokazuje mniej tygodni zamiast drobnych kratek
        let weeks = (((width + 3.0) / 11.0).floor() as i64).clamp(1, 53);
        let pitch = ((width + 3.0) / weeks as f32).min(20.0);
        let gap = (pitch * 0.22).max(2.5);
        let cell = pitch - gap;
        let grid = egui::vec2(weeks as f32 * pitch - gap, 7.0 * pitch - gap);
        let (rect, response) = ui.allocate_exact_size(egui::vec2(width, grid.y + 24.0), Sense::hover());
        let origin = egui::pos2(rect.left() + ((width - grid.x) / 2.0).max(0.0), rect.top());
        let monday = today - stats::weekday(today);
        let first = monday - 7 * (weeks - 1);
        let listened = |from: i64, to: i64| days.range(from..=to).map(|(_, d)| d.ms).sum::<u64>();
        let columns: Vec<u64> = (0..weeks)
            .map(|w| {
                let end = first + 7 * w + 6;
                match mode {
                    Mode::Cumulative => listened(i64::MIN, end),
                    _ => listened(end - 6, end),
                }
            })
            .collect();
        let best_day = days.range(first..=today).map(|(_, d)| d.ms).max().unwrap_or(0);
        let best_week = columns.iter().copied().max().unwrap_or(0);
        let hovered = response.hover_pos().and_then(|at| {
            let (w, d) = (((at.x - origin.x) / pitch).floor() as i64, ((at.y - origin.y) / pitch).floor() as i64);
            let inside = (0..weeks).contains(&w) && (0..7).contains(&d);
            (inside && (*mode != Mode::Daily || first + 7 * w + d <= today)).then_some((w, d))
        });
        let mut tip = None;
        for (w, column) in columns.iter().enumerate() {
            let w = w as i64;
            // wysokość słupka w kratkach (0–7)
            let height = match mode {
                Mode::Daily => 0,
                Mode::Weekly => (column * 7).div_ceil(best_week.max(1)),
                Mode::Cumulative => (column * 7).div_ceil(total.max(1)),
            };
            for d in 0..7 {
                let day = first + 7 * w + d;
                let level = match mode {
                    Mode::Daily if day > today => continue,
                    Mode::Daily => {
                        let ms = days.get(&day).map_or(0, |d| d.ms);
                        // nawet kilka sekund widać: poziomy 1–4 względem najlepszego dnia
                        (ms * 4).div_ceil(best_day.max(1)) as usize
                    }
                    _ if (6 - d) < height as i64 => 4,
                    _ => 0,
                };
                let at = origin + egui::vec2(w as f32 * pitch, d as f32 * pitch);
                let square = Rect::from_min_size(at, egui::vec2(cell, cell));
                let corner = CornerRadius::same((cell * 0.28) as u8);
                ui.painter().rect_filled(square, corner, shade(&p, level));
                if hovered == Some((w, d)) {
                    ui.painter().rect_stroke(square, corner, Stroke::new(1.5, p.text), egui::StrokeKind::Outside);
                    let text = match mode {
                        Mode::Daily => format!("{} · {}", date(g, day), minutes(g, days.get(&day).map_or(0, |d| d.ms))),
                        Mode::Weekly => format!("{} · {}", g.lang.f("Week of {0}", &[&date(g, first + 7 * w)]), minutes(g, *column)),
                        Mode::Cumulative => {
                            let end = (first + 7 * w + 6).min(today);
                            format!("{} · {}", g.lang.f("Total up to {0}", &[&date(g, end)]), minutes(g, *column))
                        }
                    };
                    tip = Some(text);
                }
            }
        }
        // nazwy miesięcy pod kolumną, w której miesiąc się zaczyna
        let month = |w: i64| stats::civil(first + 7 * w).1;
        for w in 0..weeks {
            let starts = if w == 0 { month(0) == month(2) } else { month(w) != month(w - 1) };
            let x = origin.x + w as f32 * pitch;
            if starts && x + 24.0 <= origin.x + grid.x {
                let name = data::month(month(w) as usize, g.lang.code() == "pl");
                ui.painter().text(egui::pos2(x, origin.y + grid.y + 16.0), Align2::LEFT_CENTER, name, FontId::proportional(12.0), p.faint);
            }
        }
        if let Some(text) = tip {
            response.on_hover_text_at_pointer(text);
        }
    });
}
