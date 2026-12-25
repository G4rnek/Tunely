//! Strona ustawień i korektor (1:1 ze starym `settings.js`).

use super::data;
use super::i18n::Lang;
use super::theme::{self, icon, paint, serif};
use super::{Gui, widgets};
use crate::config::Preset;
use eframe::egui::{self, Align, Align2, CornerRadius, FontId, Layout, Rect, Sense, Stroke};
use serde_json::{Value, json};

/// Podpisy pasm (jak w starej aplikacji).
const BANDS: [&str; 10] = ["60", "170", "310", "600", "1K", "3K", "6K", "12K", "14K", "16K"];
const RANGE: f32 = 12.0;
const MAX_CUSTOM: usize = 5;

/// Preset autora: zawsze ostatni na liście.
const GARNEK: [f32; 10] = [12.0, 9.0, 5.0, 1.0, 0.0, -2.0, -2.0, 0.0, 0.0, 0.0];

const PRESETS: [(&str, [f32; 10]); 5] = [
    ("Flat", [0.0; 10]),
    ("Bass Booster", [8.8, 7.2, 5.6, 3.2, 0.8, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Treble Booster", [0.0, 0.0, 0.0, 0.0, 0.0, 0.8, 3.2, 5.6, 7.2, 8.8]),
    ("Vocal Booster", [-2.4, -4.8, -4.8, 1.6, 5.6, 5.6, 4.0, 1.6, 0.0, -2.4]),
    ("Rock", [8.0, 4.8, -5.6, -8.0, -3.2, 4.0, 8.8, 11.2, 11.2, 11.2]),
];

#[derive(Default)]
pub struct State {
    storage: Option<Value>,
    autostart: Option<String>,
    device_name: Option<String>,
    preset_name: String,
    /// Wklejany klucz Soloista i to, czy właśnie coś się z nim dzieje.
    soloist_key: String,
    soloist_busy: bool,
    /// Korektor zmienia się płynnie, a zapis idzie dopiero po puszczeniu suwaka.
    eq_dirty: bool,
    /// Czas otwarcia strony (animacja wejścia sekcji) i położenie sekcji do zakładek.
    opened: f64,
    seen: f64,
    tops: [f32; 6],
    jump: Option<usize>,
    locked: Option<usize>,
    /// Trwająca akcja przycisku (kółko zamiast tekstu) i wynik sprawdzania aktualizacji.
    busy: Option<&'static str>,
    update_msg: Option<String>,
    anim: Option<(f64, f32, f32, f64)>,
    tabs_rect: Option<Rect>,
}

/// Zmienia silnik odtwarzania (ustawienia i pytanie przy starcie).
pub fn set_engine(g: &mut Gui, engine: String) {
    g.config.engine = engine.clone();
    // poprzedni silnik milknie; następne odtworzenie rusza już w nowym
    if g.is_local() {
        let at = g.now.position();
        g.now.set_position(at);
        g.now.device = None;
        g.now.playing = false;
        g.now.loading = false;
    }
    g.call("engine", json!(engine), |g, r| {
        if let Err(e) = r {
            g.error(&e);
        }
    });
}

pub fn open(g: &mut Gui) {
    g.call("storage", Value::Null, |g, r| {
        if let (Ok(v), super::View::Settings(s)) = (r, &mut g.view) {
            s.storage = Some(v);
        }
    });
    g.call("soloistStatus", Value::Null, |g, r| {
        if let Ok(v) = r {
            g.soloist = v;
        }
    });
    g.call("autostartGet", Value::Null, |g, r| {
        if let (Ok(v), super::View::Settings(s)) = (r, &mut g.view) {
            s.autostart = v.as_str().map(str::to_string);
        }
    });
}

/// Sekcja: nagłówek (ikona akcentu + 24 px szeryf) i karta; wchodzi z lekkim podjazdem.
fn card(ui: &mut egui::Ui, p: &theme::Palette, title: &str, glyph: &str, rise: f32, body: impl FnOnce(&mut egui::Ui)) {
    ui.scope(|ui| {
        ui.set_opacity(rise);
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add_space(28.0 + 10.0 * (1.0 - rise));
        let (head, hr) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 36.0), Sense::hover());
        // ikona sekcji na „ciasteczku” Material 3, które obraca się po najechaniu na nagłówek
        let spin = ui.ctx().animate_bool_with_time_and_easing(hr.id.with("spin"), hr.hovered(), 0.8, widgets::spring);
        let c = egui::pos2(head.left() + 4.0 + 18.0, head.center().y);
        widgets::cookie(ui.painter(), c, 18.0, 9.0, 0.07, 0.9 * spin, p.sc);
        paint(ui.painter(), c, 19.0, glyph, p.on_sc);
        ui.painter().text(egui::pos2(head.left() + 4.0 + 36.0 + 12.0, head.center().y), Align2::LEFT_CENTER, title, FontId::new(22.0, serif()), p.text);
        ui.add_space(12.0);
        egui::Frame::new().fill(p.card).corner_radius(CornerRadius::same(theme::radius::XXL)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.set_width(ui.available_width());
            body(ui);
        });
    });
}

pub fn show(g: &mut Gui, ui: &mut egui::Ui, s: &mut State) {
    let p = g.p;
    let now = ui.input(|i| i.time);
    if s.opened == 0.0 || now - s.seen > 0.5 {
        s.opened = now;
    }
    s.seen = now;
    let rise = |i: usize| (((now - s.opened - i as f64 * 0.06) / 0.45) as f32).clamp(0.0, 1.0);
    let rises: [f32; 6] = std::array::from_fn(|i| 1.0 - (1.0 - rise(i)).powi(4));
    if rises[5] < 1.0 {
        ui.ctx().request_repaint();
    }
    ui.add_space(14.0);
    ui.vertical_centered(|ui| widgets::title(ui, &p, g.t("Settings"), 40.0));
    ui.add_space(14.0);
    // miejsce na zakładki; same zakładki rysujemy na końcu, żeby były nad treścią i przyklejały się u góry
    let (slot, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 50.0), Sense::hover());
    // zakładki wiszą nad przewijaną treścią; w szerokim oknie na wysokości paska górnego (obok cofania),
    // w wąskim tuż pod nim, żeby nie wchodziły na przyciski
    let wide = slot.width() >= s.tabs_rect.map_or(560.0, |r| r.width()) + 270.0;
    let stuck = if wide { 1.0 } else { 58.0 };
    let tabs_y = slot.min.y.max(ui.clip_rect().top() + stuck);
    let width = ui.available_width().min(860.0);
    let side = ((ui.available_width() - width) / 2.0).max(0.0);
    ui.horizontal_top(|ui| {
        ui.add_space(side);
        ui.allocate_ui_with_layout(egui::vec2(width, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            s.tops[0] = ui.cursor().top();
            playback(g, ui, s, rises[0]);
            s.tops[1] = ui.cursor().top();
            equalizer(g, ui, s, rises[1]);
            s.tops[2] = ui.cursor().top();
            appearance(g, ui, s, rises[2]);
            s.tops[3] = ui.cursor().top();
            account(g, ui, rises[3]);
            s.tops[4] = ui.cursor().top();
            storage(g, ui, s, rises[4]);
            s.tops[5] = ui.cursor().top();
            about(g, ui, s, rises[5]);
            ui.add_space(40.0);
        });
    });
    // zakładki: zostają u góry przy przewijaniu, kliknięcie skacze do sekcji
    let top = ui.clip_rect().top();
    // jak w starej wersji: po kliknięciu trzymamy wybraną zakładkę, aż ktoś sam przewinie
    if s.locked.is_some() {
        let scrolled = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::MouseWheel { .. })));
        let pressed = ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_none_or(|p| !s.tabs_rect.is_some_and(|r| r.contains(p))));
        if scrolled || pressed {
            s.locked = None;
        }
    }
    let line = top + 60.0 + 0.35 * (ui.clip_rect().height() - 60.0);
    let at_end = ui.min_rect().bottom() <= ui.clip_rect().bottom() + 4.0;
    let spy = if at_end { 5 } else { (0..6).rev().find(|i| s.tops[*i] != 0.0 && s.tops[*i] < line).unwrap_or(0) };
    let active = s.locked.unwrap_or(spy);
    let names = ["Playback", "Equalizer", "Appearance", "Account", "Storage", "About"];
    let options: Vec<(usize, String)> = names.iter().enumerate().map(|(i, n)| (i, g.t(n).to_string())).collect();
    let area = Rect::from_min_size(egui::pos2(slot.min.x, tabs_y), egui::vec2(slot.width(), 44.0));
    let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(Layout::top_down(Align::Center)));
    // sama pigułka kryjąca (pod nią przechodzi treść), bez pasa tła na całą szerokość
    let solid = theme::Palette { card: g.last_theme.unwrap_or(p).card2.to_opaque(), ..p };
    // klik w przerwę między zakładkami nie trafia w to, co pod spodem
    if let Some(r) = s.tabs_rect {
        ui.interact(r, egui::Id::unique("settings-tabs-block"), Sense::click());
    }
    if let Some(i) = widgets::set_tabs(&mut bar, &solid, &options, &active) {
        s.jump = Some(i);
    }
    s.tabs_rect = Some(bar.min_rect());
    // pasek górny nie może przeciągać okna w miejscu zakładek, bo zabrałby im kliknięcia
    if tabs_y < ui.clip_rect().top() + 60.0 {
        let rect = bar.min_rect();
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("topbar-hole"), Some(rect)));
    }
    // `scrollTo({ behavior: 'smooth' })`: powoli rusza, przyspiesza i zwalnia przed celem
    if let Some(i) = s.jump.take() {
        s.locked = Some(i);
        let from = g.page_scroll;
        let to = (from + s.tops[i] - top - stuck - 56.0).max(0.0);
        let secs = 0.35 + 0.35 * ((to - from).abs() / 3000.0).min(1.0) as f64;
        s.anim = Some((now, from, to, secs));
    }
    if let Some((t0, from, to, secs)) = s.anim {
        let k = (((now - t0) / secs) as f32).clamp(0.0, 1.0);
        let moved = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::MouseWheel { .. }))) || ui.input(|i| i.pointer.any_pressed() && !s.tabs_rect.is_some_and(|r| i.pointer.interact_pos().is_some_and(|q| r.contains(q))));
        if k >= 1.0 || moved {
            s.anim = None;
        } else {
            let e = widgets::bezier(k, (0.4, 0.0, 0.2, 1.0));
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("page-sbar-target"), from + (to - from) * e));
            ui.ctx().request_repaint();
        }
    }
}
fn playback(g: &mut Gui, ui: &mut egui::Ui, s: &mut State, rise: f32) {
    let p = g.p;
    card(ui, &p, g.t("Playback on this computer"), icon::COMPUTER, rise, |ui| {
        let (state, hint) = if g.player_running {
            (g.t("Ready"), g.t("This computer is a Spotify Connect device."))
        } else if g.player_set_up {
            (g.t("Stopped"), "")
        } else {
            (g.t("Not set up"), "")
        };
        let title = g.lang.f("Status: {0}", &[&state]);
        widgets::setting_row(ui, &p, &title, hint, |ui| {
            let label = if g.player_set_up { g.t("Reconnect") } else { g.t("Set up playback") };
            if g.starting_player {
                widgets::button_busy(ui, &p, label);
            } else if widgets::button(ui, &p, label, false).clicked() {
                g.connect_player();
            }
        });
        engine(g, ui, s);
        let name = s.device_name.get_or_insert_with(|| g.config.device_name.clone());
        let mut commit = false;
        widgets::setting_row(ui, &p, g.t("Device name"), g.t("How this computer appears in Spotify Connect."), |ui| {
            let r = widgets::input_box(ui, &p, name, "", egui::vec2(220.0, 40.0), 10, false, p.card2, "device-name");
            commit = r.lost_focus();
        });
        if commit && name.trim() != g.config.device_name && !name.trim().is_empty() {
            let v = name.trim().to_string();
            save_player(g, "deviceName", json!(v));
        }
        let bitrate = g.config.bitrate;
        widgets::setting_row(ui, &p, g.t("Audio quality"), g.t("Higher bitrates use more data."), |ui| {
            let options = [
                (96u16, format!("{} · 96", g.t("Normal"))),
                (160, format!("{} · 160", g.t("High"))),
                (320, format!("{} · 320", g.t("Very high"))),
            ];
            if let Some(v) = widgets::segmented(ui, &p, &options, &bitrate) {
                save_player(g, "bitrate", json!(v));
            }
        });
        let mut flags = [
            ("normalisation", g.config.normalisation, "Normalize volume", "Keep loud and quiet tracks at a similar level."),
            ("autoplay", g.config.autoplay, "Autoplay", "Keep playing similar songs when your music ends."),
            ("gapless", g.config.gapless, "Gapless playback", "Play tracks without silence between them."),
        ];
        for (key, on, title, text) in &mut flags {
            widgets::setting_row(ui, &p, g.t(title), g.t(text), |ui| {
                if widgets::switch(ui, &p, on) {
                    save_player(g, key, json!(*on));
                }
            });
        }
        {
            let mut tray = g.config.tray;
            widgets::setting_row(ui, &p, g.t("Keep playing in the tray"), g.t("Closing the window hides Tunely next to the clock instead of quitting."), |ui| {
                if widgets::switch(ui, &p, &mut tray) {
                    crate::tray::set_enabled(tray);
                    g.save("tray", json!(tray));
                }
            });
        }
        let autostart = s.autostart.clone();
        widgets::setting_row(ui, &p, g.t("Start with your computer"), g.t("Open Tunely when you sign in to Windows."), |ui| {
            let Some(current) = autostart else {
                widgets::spinner(ui, &p, 18.0);
                return;
            };
            let options = [
                ("off".to_string(), g.t("Off").to_string()),
                ("window".into(), g.t("With the window").into()),
                ("minimized".into(), g.t("Minimized").into()),
            ];
            if let Some(v) = widgets::segmented(ui, &p, &options, &current) {
                s.autostart = Some(v.clone());
                g.call("autostartSet", json!(v), |g, r| match r {
                    Ok(v) => {
                        if let super::View::Settings(s) = &mut g.view {
                            s.autostart = v.as_str().map(str::to_string);
                        }
                    }
                    Err(e) => g.error(&e),
                });
            }
        });
    });
}

fn equalizer(g: &mut Gui, ui: &mut egui::Ui, s: &mut State, rise: f32) {
    let p = g.p;
    card(ui, &p, g.t("Equalizer"), icon::SLIDERS, rise, |ui| {
        let mut on = g.config.eq_on;
        widgets::setting_row(
            ui,
            &p,
            g.t("Equalizer"),
            g.t("A ten-band equalizer for playback on this computer. It does not affect other devices."),
            |ui| {
                if widgets::switch(ui, &p, &mut on) {
                    g.save("eqOn", json!(on));
                }
            },
        );
        egui::Frame::new().inner_margin(egui::Margin { left: 18, right: 18, top: 0, bottom: 18 }).show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
            if !on {
                ui.set_opacity(0.5);
            }
            // presety
            let bands = g.config.eq_bands.clone();
            let same = |a: &[f32]| a.len() == bands.len() && a.iter().zip(&bands).all(|(x, y)| (x - y).abs() < 0.05);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                for (name, values) in PRESETS {
                    if eq_chip(ui, &p, g.t(name), same(&values) && g.config.eq_preamp == 0.0, false).0.clicked() {
                        set_eq(g, 0.0, values.to_vec(), true);
                    }
                }
                for (i, preset) in g.config.eq_presets.clone().iter().enumerate() {
                    let (r, removed) = eq_chip(ui, &p, &preset.name, same(&preset.bands) && (preset.preamp - g.config.eq_preamp).abs() < 0.05, true);
                    if removed {
                        let mut list = g.config.eq_presets.clone();
                        list.remove(i);
                        g.save("eqPresets", json!(list));
                    } else if r.clicked() {
                        set_eq(g, preset.preamp, preset.bands.clone(), true);
                    }
                }
                if eq_chip(ui, &p, "G4rnek's preset", same(&GARNEK) && g.config.eq_preamp == 0.0, false).0.clicked() {
                    set_eq(g, 0.0, GARNEK.to_vec(), true);
                }
            });
            ui.add_space(4.0);
            // zapis własnego ustawienia
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                widgets::input_box(ui, &p, &mut s.preset_name, g.t("Preset name"), egui::vec2(200.0, 34.0), 10, false, p.card2, "eq-name");
                if widgets::button_ext(ui, &p, Some(icon::PLUS), g.t("Save preset"), false, 34.0).clicked() {
                    let name = s.preset_name.trim().to_string();
                    if g.config.eq_presets.len() >= MAX_CUSTOM && !g.config.eq_presets.iter().any(|x| x.name == name) {
                        g.toast(g.t("You can save up to 5 presets."));
                    } else if !name.is_empty() {
                        let mut list = g.config.eq_presets.clone();
                        list.retain(|x| x.name != name);
                        list.push(Preset { name, preamp: g.config.eq_preamp, bands: g.config.eq_bands.clone() });
                        g.save("eqPresets", json!(list));
                        s.preset_name.clear();
                    }
                }
            });
            ui.add_space(4.0);
            ui.add_space(8.0);
            // suwaki: wzmocnienie wstępne i 10 pasm, 11 równych kolumn
            let mut preamp = g.config.eq_preamp;
            let mut bands = g.config.eq_bands.clone();
            bands.resize(10, 0.0);
            let mut changed = false;
            let mut released = false;
            let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 232.0), Sense::hover());
            let col = (row.width() - 10.0 * 8.0) / 11.0;
            for i in 0..11 {
                let rect = Rect::from_min_size(egui::pos2(row.left() + i as f32 * (col + 8.0), row.top()), egui::vec2(col, row.height()));
                let (value, label) = if i == 0 { (&mut preamp, g.t("Pre")) } else { (&mut bands[i - 1], BANDS[i - 1]) };
                slider(ui, &p, rect, value, label, on, &mut changed, &mut released);
                if i == 0 {
                    ui.painter().vline(rect.right() + 4.0, rect.y_range(), Stroke::new(1.5, p.line));
                }
            }
            if changed {
                set_eq(g, preamp, bands, false);
                s.eq_dirty = true;
                if !on {
                    g.save("eqOn", json!(true));
                }
            }
            if released && s.eq_dirty {
                s.eq_dirty = false;
                let (preamp, bands) = (g.config.eq_preamp, g.config.eq_bands.clone());
                set_eq(g, preamp, bands, true);
            }
        });
    });
}

/// Kapsuła presetu (`.eq .fchip`): własne mają dołączony przycisk „×”. Zwraca też, czy usunięto.
fn eq_chip(ui: &mut egui::Ui, p: &theme::Palette, text: &str, on: bool, removable: bool) -> (egui::Response, bool) {
    let font = FontId::new(12.5, theme::medium());
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, if on { p.on_accent } else { p.text });
    let cross = if removable { 26.0 } else { 0.0 };
    let size = egui::vec2(galley.size().x + 24.0 + cross, 30.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let body = Rect::from_min_max(rect.min, egui::pos2(rect.right() - cross, rect.bottom()));
    let x_rect = Rect::from_min_max(egui::pos2(rect.right() - cross, rect.top()), rect.max);
    let t = widgets::hover_t(ui, response.id, response.hovered());
    let fill = if on { widgets::lerp_color(p.accent, p.accent_h, t) } else { widgets::lerp_color(p.card2, p.hover, t) };
    ui.painter().rect_filled(rect, CornerRadius::same(15), fill);
    let color = if on { p.on_accent } else { p.text };
    ui.painter().galley_with_override_text_color(egui::pos2(rect.left() + 12.0, rect.center().y - galley.size().y / 2.0), galley, color);
    widgets::hand(&response);
    let mut removed = false;
    if removable {
        let r = ui.interact(x_rect, response.id.with("x"), Sense::click());
        let k = widgets::hover_t(ui, r.id, r.hovered());
        paint(ui.painter(), x_rect.center() - egui::vec2(2.0, 0.0), 12.0, icon::CLOSE, widgets::lerp_color(if on { p.on_accent } else { p.muted }, p.err, k));
        widgets::hand(&r);
        removed = r.clicked();
    }
    let _ = body;
    (response, removed)
}

/// Jedna kolumna korektora: wartość u góry, suwak 180 px, podpis pod spodem.
#[allow(clippy::too_many_arguments)]
fn slider(ui: &mut egui::Ui, p: &theme::Palette, rect: Rect, value: &mut f32, label: &str, on: bool, changed: &mut bool, released: &mut bool) {
    let zero = value.abs() < 0.05;
    let shown = (*value * 10.0).round() / 10.0;
    let text = if zero { "0".to_string() } else { format!("{shown:+}") };
    ui.painter().text(
        egui::pos2(rect.center().x, rect.top() + 9.0),
        Align2::CENTER_CENTER,
        text,
        FontId::new(12.0, theme::bold()),
        if zero { p.faint } else { p.text },
    );
    let area = Rect::from_min_size(egui::pos2(rect.left(), rect.top() + 24.0), egui::vec2(rect.width(), 180.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(Layout::top_down(Align::Center)));
    if let Some(v) = widgets::vslider(&mut child, p, *value, RANGE, 180.0, on)
        && (v - *value).abs() > f32::EPSILON
    {
        *value = v;
        *changed = true;
    }
    if ui.input(|i| i.pointer.any_released()) {
        *released = true;
    }
    ui.painter().text(egui::pos2(rect.center().x, rect.top() + 24.0 + 180.0 + 14.0), Align2::CENTER_CENTER, label, FontId::proportional(11.5), p.muted);
}

/// Wybór silnika: wbudowany albo Spotify Soloist z konfiguracją krok po kroku.
pub fn engine(g: &mut Gui, ui: &mut egui::Ui, s: &mut State) {
    let p = g.p;
    let current = g.config.engine.clone();
    widgets::setting_row(ui, &p, g.t("Playback engine"), g.t("Soloist is Spotify's own player. Choose it if songs do not play with the built-in one. Requires Premium."), |ui| {
        let options = [("builtin".to_string(), g.t("Built-in").to_string()), ("soloist".into(), "Soloist".into())];
        if let Some(v) = widgets::segmented(ui, &p, &options, &current) {
            set_engine(g, v);
        }
    });
    if current != "soloist" {
        return;
    }
    let status = g.soloist.clone();
    let (installed, key) = (status["installed"] == true, status["key"] == true);
    let state = status["state"].as_str().unwrap_or("off").to_string();
    let percent = state.strip_prefix("downloading ").map(str::to_string);
    let run = |g: &mut Gui, s: &mut State, cmd: &'static str, args: Value| {
        s.soloist_busy = true;
        g.call(cmd, args, |g, r| {
            // te same pola są w ustawieniach i na ekranie logowania
            if let super::View::Settings(s) = &mut g.view {
                s.soloist_busy = false;
            }
            if let super::Screen::Setup(setup) = &mut g.screen {
                setup.soloist.soloist_busy = false;
            }
            if let Err(e) = r {
                g.error(&e);
            }
        });
    };

    widgets::setting_row(ui, &p, g.t("1. Soloist program"), g.t("Downloaded straight from Spotify. By using it you accept Spotify's terms. Each version works for 90 days, then download it again."), |ui| {
        if let Some(percent) = &percent {
            widgets::button_busy(ui, &p, &format!("{percent}%"));
        } else if widgets::button(ui, &p, g.t(if installed { "Download again" } else { "Download" }), !installed).clicked() && !s.soloist_busy {
            run(g, s, "soloistDownload", Value::Null);
        }
    });
    if !installed {
        return;
    }
    widgets::setting_row(ui, &p, g.t("2. Your Soloist key"), g.t(if key { "Saved. Paste a new one to replace it." } else { "Create it on Spotify's page and paste it here. Do not share it with anyone." }), |ui| {
        // wiersz układa się od prawej
        if s.soloist_busy {
            widgets::button_busy(ui, &p, g.t("Save"));
        } else if widgets::button(ui, &p, g.t("Save"), !key).clicked() && !s.soloist_key.trim().is_empty() {
            let value = json!(std::mem::take(&mut s.soloist_key));
            run(g, s, "soloistKey", value);
        }
        widgets::secret_box(ui, &p, &mut s.soloist_key, g.t("Soloist key"), 180.0, "soloist-key");
        if widgets::button(ui, &p, g.t("Get a key"), false).clicked() {
            let _ = open::that(crate::soloist::KEY_PAGE);
        }
    });
    if !key {
        return;
    }
    let (label, hint) = match state.as_str() {
        "ready" => (g.t("Ready"), g.t("Music plays through Soloist. The equalizer, output choice and audio quality work only with the built-in player.").to_string()),
        "pair" => (g.t("Waiting for pairing"), g.lang.f("Open the Spotify app on this network, tap the devices icon and choose \"{0}\". You do this once.", &[&crate::soloist::device_name(&g.config.device_name)])),
        "starting" => (g.t("Starting…"), String::new()),
        _ => (g.t("Stopped"), status["error"].as_str().map(|e| g.lang.error(e)).unwrap_or_default()),
    };
    let title = g.lang.f("3. Pairing: {0}", &[&label]);
    widgets::setting_row(ui, &p, &title, &hint, |ui| {
        if s.soloist_busy || state == "starting" {
            widgets::button_busy(ui, &p, g.t("Restart"));
        } else if widgets::button(ui, &p, g.t("Restart"), false).clicked() {
            run(g, s, "soloistStart", Value::Null);
        }
    });
}

/// Zmiany odtwarzacza wymagają jego ponownego uruchomienia; muzyka wraca sama.
fn save_player(g: &mut Gui, key: &'static str, value: Value) {
    g.save(key, value);
    if g.player_running && !g.starting_player {
        g.ready_toast = Some("Playback settings applied.");
        g.start_player(false, true);
    }
}

/// Zmiana korektora: od razu w odtwarzaczu, zapis na dysk tylko przy `save`.
fn set_eq(g: &mut Gui, preamp: f32, bands: Vec<f32>, save: bool) {
    g.config.eq_preamp = preamp;
    g.config.eq_bands = bands.clone();
    if save {
        g.save("eqPreamp", json!(preamp));
        g.save("eqBands", json!(bands));
    } else {
        g.app.preview_eq(g.config.equalizer());
    }
}

fn appearance(g: &mut Gui, ui: &mut egui::Ui, _s: &mut State, rise: f32) {
    let p = g.p;
    card(ui, &p, g.t("Appearance"), icon::SUN, rise, |ui| {
        let lang = g.lang;
        widgets::setting_row(ui, &p, g.t("Language"), g.t("Language of the interface."), |ui| {
            let options = [(Lang::En, "English".to_string()), (Lang::Pl, "Polski".to_string())];
            if let Some(v) = widgets::segmented(ui, &p, &options, &lang) {
                g.lang = v;
                g.save("lang", json!(v.code()));
            }
        });
        // motyw jak na Pixelu: jasny / ciemny i kolor (z okładki albo jeden z kolorów Pixela)
        let dark = g.dark();
        let current = g.config.palette.clone();
        let mode = if current == "dynamic" { "dynamic" } else if current == "full" { "full" } else if dark { "dark" } else { "light" };
        widgets::setting_row(ui, &p, g.t("Theme"), g.t("Dynamic follows the cover of the playing song."), |ui| {
            let options = [("dynamic", g.t("Dynamic").to_string()), ("full", "Full Dynamic".to_string()), ("dark", g.t("Dark").to_string()), ("light", g.t("Light").to_string())];
            if let Some(v) = widgets::segmented(ui, &p, &options, &mode) {
                if v == "dynamic" || v == "full" {
                    g.config.palette = v.into();
                    g.save("palette", json!(v));
                    g.set_theme("dark");
                } else {
                    if current == "dynamic" || current == "full" {
                        g.config.palette = "gray".into();
                        g.save("palette", json!("gray"));
                    }
                    g.set_theme(v);
                }
            }
        });
        widgets::setting_row(ui, &p, g.t("Colors"), g.t("Accent color of the dark or light theme."), |ui| {
            let mut picked = None;
            // od prawej: ostatni kolor pierwszy, więc idziemy listą od końca
            for (name, hue, sat) in theme::PIXEL_COLORS.iter().rev() {
                let swatch = theme::Palette::from_cover(dark, *hue, *sat);
                if widgets::swatch(ui, &p, swatch.accent, swatch.sc, current == *name, g.t(color_label(name))).clicked() {
                    picked = Some(name.to_string());
                }
            }
            if let Some(name) = picked {
                g.config.palette = name.clone();
                g.save("palette", json!(name));
            }
        });
        let fps = g.config.fps;
        widgets::setting_row(ui, &p, g.t("Animation frame rate"), g.t("How smoothly the waves move with the music. Fewer frames use less power."), |ui| {
            let options = [(30u16, "30".to_string()), (60, "60".to_string()), (120, "120".to_string())];
            if let Some(v) = widgets::segmented(ui, &p, &options, &fps) {
                widgets::set_fps(v);
                g.save("fps", json!(v));
            }
        });
        let blur = g.config.blur;
        widgets::setting_row(ui, &p, g.t("Background blur"), g.t("Blur of the flowing background in the lyrics view. More blur is easier on the graphics card."), |ui| {
            if let Some(v) = percent_slider(ui, &p, blur) {
                g.config.blur = v;
            }
        });
        let blur_id = egui::Id::new("blur-saved");
        let blur_saved: f32 = ui.ctx().data(|d| d.get_temp(blur_id)).unwrap_or(g.config.blur);
        let blur_now = g.config.blur;
        if !ui.input(|i| i.pointer.any_down()) {
            if blur_now != blur_saved {
                g.save("blur", json!(blur_now));
            }
            ui.ctx().data_mut(|d| d.insert_temp(blur_id, blur_now));
        }
        let grain = g.config.grain;
        widgets::setting_row(ui, &p, g.t("Grain"), g.t("How rough the background surface looks."), |ui| {
            if let Some(v) = percent_slider(ui, &p, grain) {
                g.config.grain = v;
            }
        });
        let id = egui::Id::new("look-saved");
        let saved: f32 = ui.ctx().data(|d| d.get_temp(id)).unwrap_or(g.config.grain);
        let now = g.config.grain;
        if now != saved && !ui.input(|i| i.pointer.any_down()) {
            g.save("grain", json!(now));
        }
        if !ui.input(|i| i.pointer.any_down()) {
            ui.ctx().data_mut(|d| d.insert_temp(id, now));
        }
    });
}

/// Angielska nazwa koloru motywu (klucz tłumaczenia).
fn color_label(name: &str) -> &'static str {
    match name {
        "gray" => "Gray",
        "blue" => "Blue",
        "sky" => "Sky",
        "teal" => "Teal",
        "mint" => "Mint",
        "lemon" => "Lemon",
        "peach" => "Peach",
        "cherry" => "Cherry",
        "rose" => "Rose",
        _ => "Lavender",
    }
}

/// Suwak 0–100 % z podpisem wartości (po prawej).
fn percent_slider(ui: &mut egui::Ui, p: &theme::Palette, value: f32) -> Option<f32> {
    ui.add_sized(egui::vec2(40.0, 20.0), egui::Label::new(egui::RichText::new(format!("{:.0}%", value * 100.0)).color(p.muted).size(12.5)));
    let (v, _) = widgets::bar(ui, p, value, 180.0);
    v
}
fn account(g: &mut Gui, ui: &mut egui::Ui, rise: f32) {
    let p = g.p;
    let me = g.me.clone().unwrap_or_default();
    card(ui, &p, g.t("Account"), icon::USER, rise, |ui| {
        let name = data::str_of(&me, "display_name");
        let id = data::id(&me);
        let title = if name.is_empty() { id.to_string() } else { name.to_string() };
        let line = g.lang.f("Signed in as {0}", &[&id]);
        let url = data::image_url(&me["images"], 64);
        let row = widgets::setting_row_lead(ui, &p, 56.0, &title, &line, |ui| {
            if widgets::button(ui, &p, g.t("Sign out"), false).clicked() {
                g.dialog = Some(super::Dialog::SignOut);
            }
        });
        let face = Rect::from_min_size(egui::pos2(row.left() + 18.0, row.center().y - 28.0), egui::vec2(56.0, 56.0));
        match url.as_deref().and_then(|u| g.images.get(u, 112)) {
            Some(texture) => {
                egui::Image::from_texture(egui::load::SizedTexture::new(texture.id(), face.size())).corner_radius(28).paint_at(ui, face);
            }
            None => {
                ui.painter().circle_filled(face.center(), 28.0, p.card2);
                let letter: String = title.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
                ui.painter().text(face.center(), Align2::CENTER_CENTER, letter, FontId::new(22.0, theme::bold()), p.text);
            }
        }
        let client = g.config.client_id.clone();
        widgets::setting_row(ui, &p, g.t("Spotify registration"), g.t("Tunely connects with the Client ID you registered with Spotify."), |ui| {
            let font = FontId::proportional(12.5);
            let galley = ui.painter().layout_no_wrap(client.clone(), font, p.muted);
            let (rect, _) = ui.allocate_exact_size(galley.size() + egui::vec2(24.0, 16.0), Sense::hover());
            ui.painter().rect_filled(rect, CornerRadius::same(14), p.card2);
            ui.painter().galley(rect.center() - galley.size() / 2.0, galley, p.muted);
        });
    });
}

fn storage(g: &mut Gui, ui: &mut egui::Ui, s: &mut State, rise: f32) {
    let p = g.p;
    card(ui, &p, g.t("Storage"), icon::DISC, rise, |ui| {
        let sizes = s.storage.clone().unwrap_or(Value::Null);
        let size = |k: &str| data::size(sizes[k].as_u64().unwrap_or(0));
        type Row = (&'static str, &'static str, String, &'static str, &'static str, &'static str);
        let rows: [Row; 4] = [
            ("Artwork cache · {0}", "Clear artwork", size("art"), "clearArt", "artPath", "Stored in {0}"),
            ("Playlist cache · {0}", "Clear playlists", size("tracks"), "clearTracks", "tracksPath", "Stored in {0}"),
            ("Audio cache · {0}", "Clear audio", size("audio"), "clearAudio", "audioPath", "Stored in {0}"),
            (
                "Play history · {0}",
                "Clear history",
                size("history"),
                "clearHistory",
                "historyPath",
                "Songs played here are stored in {0}. This file is never uploaded.",
            ),
        ];
        for (title, button, amount, cmd, path, desc) in rows {
            let folder = sizes[path].as_str().unwrap_or_default().to_string();
            let heading = g.lang.f(title, &[&amount]);
            let text = if desc.is_empty() || folder.is_empty() { String::new() } else { g.lang.f(desc, &[&folder]) };
            widgets::setting_row(ui, &p, &heading, &text, |ui| {
                if s.busy == Some(cmd) {
                    widgets::button_busy(ui, &p, g.t(button));
                } else if widgets::button(ui, &p, g.t(button), false).clicked() {
                    s.busy = Some(cmd);
                    if cmd == "clearArt" {
                        g.images.clear();
                    }
                    if cmd == "clearTracks" {
                        g.memory.clear();
                    }
                    g.call(cmd, Value::Null, |g, r| match r {
                        Ok(_) => {
                            if let super::View::Settings(s) = &mut g.view {
                                s.busy = None;
                            }
                            g.toast(g.t("Cleared"));
                            g.call("storage", Value::Null, |g, r| {
                                if let (Ok(v), super::View::Settings(s)) = (r, &mut g.view) {
                                    s.storage = Some(v);
                                }
                            });
                        }
                        Err(e) => {
                            if let super::View::Settings(s) = &mut g.view {
                                s.busy = None;
                            }
                            g.error(&e)
                        }
                    });
                }
            });
        }
        widgets::setting_row(ui, &p, g.t("Sign-in"), g.t("Sign-ins are saved in the Windows Credential Manager."), |_| {});
    });
}

fn about(g: &mut Gui, ui: &mut egui::Ui, s: &mut State, rise: f32) {
    let p = g.p;
    card(ui, &p, g.t("About"), icon::LIBRARY, rise, |ui| {
        let version = format!("Tunely {}", env!("CARGO_PKG_VERSION"));
        let row = widgets::setting_row_lead(ui, &p, 40.0, &version, g.t("Built with Rust, egui and librespot. Not affiliated with Spotify."), |_| {});
        widgets::paint_spark(ui, &p, Rect::from_min_size(egui::pos2(row.left() + 18.0, row.center().y - 20.0), egui::vec2(40.0, 40.0)), false);
        let status = match (&s.update_msg, &g.update.latest) {
            (Some(m), _) => m.clone(),
            (None, Some(v)) if g.update.newer => g.lang.f("Version {0} is available.", &[v]),
            _ => g.lang.f("Version {0}", &[&env!("CARGO_PKG_VERSION")]),
        };
        widgets::setting_row(ui, &p, g.t("Updates"), &status, |ui| {
            if g.update.newer && s.update_msg.is_none() {
                if widgets::button(ui, &p, g.t("Update"), true).clicked() {
                    g.install_update();
                }
            } else if s.busy == Some("update") {
                widgets::button_busy(ui, &p, g.t("Check for updates"));
            } else if widgets::button(ui, &p, g.t("Check for updates"), false).clicked() {
                s.busy = Some("update");
                s.update_msg = None;
                g.update.checked = Some(std::time::Instant::now());
                g.call("updateCheck", Value::Null, |g, r| {
                    let msg = match r {
                        Ok(info) => {
                            g.update.latest = info["latest"].as_str().map(str::to_string);
                            g.update.newer = info["newer"] == true;
                            match (&g.update.latest, g.update.newer) {
                                (Some(v), true) => g.lang.f("Version {0} is available.", &[v]),
                                _ => g.t("You have the latest version.").to_string(),
                            }
                        }
                        Err(_) => g.t("Cannot check for updates now.").to_string(),
                    };
                    if let super::View::Settings(s) = &mut g.view {
                        s.busy = None;
                        s.update_msg = Some(msg);
                    }
                });
            }
        });
        widgets::setting_row(
            ui,
            &p,
            g.t("Diagnostics"),
            g.t("Version, account type and the latest log lines, without any tokens. Send them when something does not play."),
            |ui| {
                if s.busy == Some("diag") {
                    widgets::button_busy(ui, &p, g.t("Copy diagnostics"));
                } else if widgets::button(ui, &p, g.t("Copy diagnostics"), false).clicked() {
                    s.busy = Some("diag");
                    g.call("diagnostics", Value::Null, |g, r| {
                        if let super::View::Settings(s) = &mut g.view {
                            s.busy = None;
                        }
                        match r {
                            Ok(text) => {
                                g.ctx.copy_text(text.as_str().unwrap_or_default().to_string());
                                g.toast(g.t("Diagnostics copied. Paste them into a message."));
                            }
                            Err(e) => g.error(&e),
                        }
                    });
                }
            },
        );        let made = g.lang.f("Made by {0}", &[&"G4rnek"]);
        widgets::setting_row(ui, &p, &made, "", |_| {});
    });
}
