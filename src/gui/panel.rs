//! Panel po prawej: kolejka, ostatnio grane, tekst piosenki i urządzenia Spotify Connect.

use super::data::{self, slim};
use super::theme::{bold, icon};
use super::{Gui, LyricsState, Page, widgets};
use eframe::egui::{self, Align, Align2, CornerRadius, FontId, Layout, Rect, RichText, Sense};
use serde_json::Value;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Queue,
    Recent,
    Lyrics,
    Devices,
}

#[derive(Default)]
pub struct PanelData {
    /// Kolejka z Web API (gdy wbudowany odtwarzacz nie działa).
    queue: Option<Vec<Value>>,
    recent: Option<Vec<Value>>,
    /// Urządzenia z Web API (gdy nie ma stanu Spotify Connect).
    devices: Option<Vec<Value>>,
    devices_err: Option<String>,
    /// Wyjścia audio komputera: lista i domyślne.
    outputs: Option<(Vec<String>, Option<String>)>,
    loaded: Option<Instant>,
    lyrics_line: Option<usize>,
}

pub fn opened(g: &mut Gui, tab: Tab) {
    match tab {
        Tab::Queue => {
            if !g.player_running {
                g.get("/me/player/queue", |g, r| {
                    if let Ok(q) = r {
                        let rows: Vec<Value> = q["queue"].as_array().into_iter().flatten().map(slim).collect();
                        g.remember_meta(&rows);
                        g.panel_data.queue = Some(rows);
                    }
                });
            }
            let next: Vec<String> = g.now.next.iter().take(40).cloned().collect();
            g.need_meta(&next);
        }
        Tab::Recent => {
            g.get("/me/player/recently-played?limit=50", |g, r| match r {
                Ok(v) => {
                    let rows: Vec<Value> = v["items"].as_array().into_iter().flatten().map(|i| slim(&i["track"])).collect();
                    g.remember_meta(&rows);
                    g.panel_data.recent = Some(rows);
                }
                Err(e) => {
                    g.panel_data.recent = Some(Vec::new());
                    g.error(&e);
                }
            });
        }
        Tab::Lyrics => {
            if let Some(item) = g.now.item.clone() {
                g.need_lyrics(&item);
            }
            g.panel_data.lyrics_line = None;
        }
        Tab::Devices => {
            g.call("outputs", Value::Null, |g, r| {
                if let Ok(v) = r {
                    let list = v["devices"].as_array().into_iter().flatten().filter_map(|d| d.as_str().map(str::to_string)).collect();
                    g.panel_data.outputs = Some((list, v["default"].as_str().map(str::to_string)));
                }
            });
            if !g.now.connect_known {
                g.get("/me/player/devices", |g, r| match r {
                    Ok(v) => {
                        g.panel_data.devices_err = None;
                        g.panel_data.devices = Some(v["devices"].as_array().cloned().unwrap_or_default());
                    }
                    Err(e) => g.panel_data.devices_err = Some(e),
                });
            }
        }
    }
    g.panel_data.loaded = Some(Instant::now());
}

pub fn show(g: &mut Gui, ui: &mut egui::Ui) {
    let p = g.p;
    let Some(tab) = g.panel else { return };
    ui.horizontal(|ui| {
        let options: Vec<(Tab, String)> = [(Tab::Queue, "Queue"), (Tab::Recent, "Recent"), (Tab::Lyrics, "Lyrics"), (Tab::Devices, "Devices")]
            .iter()
            .map(|(t, l)| (*t, g.t(l).to_string()))
            .collect();
        if let Some(t) = widgets::pill_tabs(ui, &p, &options, &tab) {
            g.panel = Some(t);
            opened(g, t);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::icon_button(ui, &p, icon::CLOSE, 12.0, false, g.t("Close")).clicked() {
                g.panel = None;
            }
        });
    });
    ui.add_space(10.0);
    // odświeżanie co 30 s, dopóki panel jest otwarty
    if g.panel_data.loaded.is_some_and(|t| t.elapsed() > Duration::from_secs(30)) && tab != Tab::Lyrics {
        opened(g, tab);
    }
    // wiersze wjeżdżą z boku (`slideSwap`), gdy zakładka dopiero się pojawiła
    let now = ui.input(|i| i.time);
    let key = egui::Id::new("panel-fresh");
    let (last_tab, last_seen, opened_at): (u8, f64, f64) = ui.ctx().data(|d| d.get_temp(key)).unwrap_or((255, -10.0, now));
    // „wrócił” = między klatkami panelu była klatka bez niego (a nie zwykła bezczynność)
    let frame = ui.ctx().cumulative_frame_nr();
    let fkey = egui::Id::new("panel-frame");
    let last_frame: u64 = ui.ctx().data(|d| d.get_temp(fkey)).unwrap_or(0);
    ui.ctx().data_mut(|d| d.insert_temp(fkey, frame));
    let _ = last_seen;
    let opened_at = if last_tab != tab as u8 || frame > last_frame + 1 { now } else { opened_at };
    ui.ctx().data_mut(|d| {
        d.insert_temp(key, (tab as u8, now, opened_at));
        d.insert_temp(egui::Id::new("panel-row-n"), 0usize);
    });
    match tab {
        Tab::Queue => queue(g, ui),
        Tab::Recent => recent(g, ui),
        Tab::Lyrics => lyrics(g, ui, false),
        Tab::Devices => devices(g, ui),
    }
}

fn small_row(g: &mut Gui, ui: &mut egui::Ui, item: &Value, current: bool) -> egui::Response {
    let p = g.p;
    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 54.0), Sense::click());
    if !ui.is_rect_visible(rect) {
        return r;
    }
    let (dx, alpha) = fresh(ui);
    let hit = rect;
    let rect = rect.translate(egui::vec2(dx, 0.0));
    let before = ui.opacity();
    ui.set_opacity(before * alpha);
    if current {
        ui.painter().rect_filled(rect, CornerRadius::same(super::theme::radius::LARGE), p.accent_soft);
    }
    if r.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(super::theme::radius::LARGE), p.hover);
    }
    let art = Rect::from_min_size(rect.min + egui::vec2(6.0, 7.0), egui::vec2(40.0, 40.0));
    if alpha > 0.02 {
        widgets::paint_cover(ui, &p, &mut g.images, data::cover(item, 64).as_deref(), art, false, icon::MUSIC);
    }
    let clip = Rect::from_min_max(egui::pos2(art.right() + 10.0, rect.top()), rect.max - egui::vec2(8.0, 0.0));
    let painter = ui.painter().with_clip_rect(clip);
    let color = if current { p.accent } else { p.text };
    painter.text(egui::pos2(clip.left(), rect.center().y - 9.0), Align2::LEFT_CENTER, data::name(item), FontId::new(13.5, bold()), color);
    painter.text(egui::pos2(clip.left(), rect.center().y + 10.0), Align2::LEFT_CENTER, data::artists(item), FontId::proportional(12.0), p.muted);
    widgets::hand(&r);
    ui.set_opacity(before);
    let _ = hit;
    r
}

/// `slideSwap`: element wjeżdża 18 px z prawej i jaśnieje (0,35 s), kolejne z opóźnieniem do 140 ms.
/// Odliczanie rusza od chwili, gdy elementy znów się pojawiły (po wczytaniu danych albo zmianie zakładki),
/// dlatego działa tak samo w każdej liście.
fn fresh(ui: &egui::Ui) -> (f32, f32) {
    let now = ui.input(|i| i.time);
    let ctx = ui.ctx();
    let tab_opened = ctx.data(|d| d.get_temp::<(u8, f64, f64)>(egui::Id::new("panel-fresh"))).map_or(now, |v| v.2);
    let n = ctx.data_mut(|d| {
        let c = d.get_temp_mut_or(egui::Id::new("panel-row-n"), 0usize);
        *c += 1;
        *c - 1
    });
    let key = egui::Id::new("panel-rows");
    let (mut start, last): (f64, f64) = ctx.data(|d| d.get_temp(key)).unwrap_or((now, -10.0));
    let frame = ctx.cumulative_frame_nr();
    let rkey = egui::Id::new("panel-rows-frame");
    let last_frame: u64 = ctx.data(|d| d.get_temp(rkey)).unwrap_or(0);
    let _ = last;
    if n == 0 && (frame > last_frame + 1 || tab_opened > start) {
        start = now.max(tab_opened);
    }
    if n == 0 {
        ctx.data_mut(|d| d.insert_temp(rkey, frame));
    }
    ctx.data_mut(|d| d.insert_temp(key, (start, now)));
    let delay = [0.0, 0.03, 0.06, 0.09, 0.12][n.min(4)] + if n >= 5 { 0.02 } else { 0.0 };
    let t = (((now - start) - delay) / 0.35) as f32;
    let s = (((now - start) - delay) / 0.6) as f32;
    if s < 1.0 {
        ctx.request_repaint();
    }
    // jasnienie bez odbicia, przesunięcie sprężyste (lekko przelatuje i wraca)
    let e = widgets::ease(t.clamp(0.0, 1.0));
    (22.0 * (1.0 - widgets::float(s)), e)
}

/// Blok rysowany z tym samym wjazdem (tylko jasnienie), np. nagłówki.
fn fade_in<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let (_, alpha) = fresh(ui);
    let before = ui.opacity();
    ui.set_opacity(before * alpha);
    let out = add(ui);
    ui.set_opacity(before);
    out
}
fn queue(g: &mut Gui, ui: &mut egui::Ui) {
    let p = g.p;
    let Some(now) = g.now.item.clone() else {
        widgets::empty(ui, &p, g.t("Nothing playing"));
        return;
    };
    let next: Vec<Value> = if g.player_running && g.now.connect_known {
        g.now.next.iter().filter_map(|u| g.meta.get(u).cloned()).collect()
    } else {
        g.panel_data.queue.clone().unwrap_or_default()
    };
    egui::ScrollArea::vertical().id_salt("queue").auto_shrink([false, false]).show(ui, |ui| {
        fade_in(ui, |ui| ui.label(widgets::strong(&p, g.t("Now playing"))));
        ui.add_space(4.0);
        small_row(g, ui, &now, true);
        ui.add_space(12.0);
        fade_in(ui, |ui| ui.label(widgets::strong(&p, g.t("Next up"))));
        ui.add_space(4.0);
        if next.is_empty() {
            fade_in(ui, |ui| ui.label(widgets::muted(&p, g.t("The queue is empty."))));
        }
        for item in &next {
            let r = small_row(g, ui, item, false);
            if r.double_clicked() {
                // przeskok do utworu z kolejki: od niego dalej
                let uri = data::uri(item).to_string();
                let rest: Vec<String> = next.iter().skip_while(|x| data::uri(x) != uri).map(|x| data::uri(x).to_string()).take(100).collect();
                g.play_tracks(rest, Some(item.clone()));
            }
            r.context_menu(|ui| { super::theme::menu_look(ui);
                if let Some(id) = item["album"]["id"].as_str()
                    && ui.button(g.t("Go to album")).clicked()
                {
                    g.go(Page::Album(id.to_string()));
                }
                if let Some((id, _)) = data::first_artist(item)
                    && ui.button(g.t("Go to artist")).clicked()
                {
                    g.go(Page::Artist(id.to_string()));
                }
            });
        }
    });
}

fn recent(g: &mut Gui, ui: &mut egui::Ui) {
    let p = g.p;
    let Some(rows) = g.panel_data.recent.clone() else {
        widgets::skeleton(ui, &p, 6);
        return;
    };
    if rows.is_empty() {
        widgets::empty(ui, &p, g.t("Nothing here."));
        return;
    }
    egui::ScrollArea::vertical().id_salt("recent").auto_shrink([false, false]).show(ui, |ui| {
        for item in &rows {
            let current = g.now.uri() == data::uri(item);
            let r = small_row(g, ui, item, current);
            if r.double_clicked() {
                g.play_tracks(vec![data::uri(item).to_string()], Some(item.clone()));
            }
        }
    });
}

/// Tekst piosenki; w trybie pełnoekranowym większy i wyśrodkowany.
pub fn lyrics(g: &mut Gui, ui: &mut egui::Ui, big: bool) {
    let p = g.p;
    let Some(item) = g.now.item.clone() else {
        widgets::empty(ui, &p, g.t("Nothing playing"));
        return;
    };
    let uri = data::uri(&item).to_string();
    let lyrics = match g.lyrics.get(&uri) {
        None => {
            g.need_lyrics(&item);
            widgets::skeleton(ui, &p, 4);
            return;
        }
        Some(LyricsState::Loading) => {
            widgets::skeleton(ui, &p, 4);
            return;
        }
        Some(LyricsState::Ready(None)) => {
            widgets::empty(ui, &p, g.t("No lyrics for this song."));
            return;
        }
        Some(LyricsState::Ready(Some(l))) => l.clone(),
    };
    if lyrics.instrumental && lyrics.lines.is_empty() {
        widgets::empty(ui, &p, g.t("Instrumental"));
        return;
    }
    let position = g.now.position();
    // bieżąca linia: ostatnia, której czas już minął
    let current = if lyrics.synced { lyrics.lines.iter().rposition(|(at, _)| *at <= position + 300) } else { None };
    let size = if big { 30.0 } else { 19.0 };
    let changed = current != g.panel_data.lyrics_line;
    g.panel_data.lyrics_line = current;
    let mut seek = None;
    egui::ScrollArea::vertical().id_salt(("lyrics", big)).auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(if big { 120.0 } else { 8.0 });
        for (i, (at, text)) in lyrics.lines.iter().enumerate() {
            let past = current.is_some_and(|c| i < c);
            let on = current == Some(i);
            let color = if !lyrics.synced || on { p.text } else if past { p.muted } else { p.faint };
            let text = if text.trim().is_empty() { "♪" } else { text.as_str() };
            let galley = ui.painter().layout(text.to_string(), FontId::new(size, bold()), color, ui.available_width());
            let (rect, r) = ui.allocate_exact_size(galley.size().max(egui::vec2(ui.available_width(), 0.0)), Sense::click());
            if ui.is_rect_visible(rect) {
                let (dx, alpha) = fresh(ui);
                ui.painter().galley(rect.min + egui::vec2(dx, 0.0), galley, color.gamma_multiply(alpha));
            }
            if lyrics.synced {
                widgets::hand(&r);
                if r.clicked() {
                    seek = Some(*at);
                }
            }            if on && changed {
                r.scroll_to_me(Some(Align::Center));
            }
            ui.add_space(if big { 14.0 } else { 8.0 });
        }
        ui.add_space(16.0);
        ui.label(widgets::muted(&p, g.lang.f("Lyrics: {0}", &[&lyrics.source])).size(11.5));
        ui.add_space(if big { 200.0 } else { 20.0 });
    });
    if let Some(at) = seek {
        g.seek(at);
    }
    if lyrics.synced && g.now.playing {
        ui.ctx().request_repaint_after(Duration::from_millis(200));
    }
}

fn device_glyph(kind: &str) -> &'static str {
    match kind.to_lowercase().as_str() {
        "smartphone" | "tablet" => icon::PHONE,
        "computer" => icon::COMPUTER,
        _ => icon::SPEAKER,
    }
}

fn devices(g: &mut Gui, ui: &mut egui::Ui) {
    let p = g.p;
    let local = g.config.device_id.clone();
    let mut list: Vec<Value> = if g.now.connect_known { g.now.devices.clone() } else { g.panel_data.devices.clone().unwrap_or_default() };
    // ten komputer zawsze na górze, także gdy odtwarzacz jeszcze nie działa
    list.sort_by_key(|d| d["id"] != local.as_str());
    let here = list.iter().any(|d| d["id"] == local.as_str());
    egui::ScrollArea::vertical().id_salt("devices").auto_shrink([false, false]).show(ui, |ui| {
        output_section(g, ui);
        ui.add_space(14.0);
        fade_in(ui, |ui| ui.label(RichText::new(g.t("Available devices")).font(FontId::new(19.0, super::theme::serif())).color(p.text)));
        ui.add_space(10.0);
        if list.is_empty()
            && let Some(e) = g.panel_data.devices_err.clone()
        {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| ui.add(egui::Label::new(widgets::muted(&p, e).size(13.5)).wrap()));
            return;
        }
        if !here {
            device_row(g, ui, None, &local);
        }
        for d in &list {
            device_row(g, ui, Some(d), &local);
        }
        if list.is_empty() && here {
            ui.label(widgets::muted(&p, g.t("No other devices found. Open Spotify on your phone or speaker.")));
        }
        ui.add_space(12.0);
        ui.label(widgets::muted(&p, g.t("Devices appear here when Spotify is open on them.")).size(12.0));
    });
}

/// „Audio output”: wybór wyjścia dźwięku komputera (domyślne systemowe albo konkretne).
fn output_section(g: &mut Gui, ui: &mut egui::Ui) {
    let p = g.p;
    fade_in(ui, |ui| ui.label(RichText::new(g.t("Audio output")).font(FontId::new(19.0, super::theme::serif())).color(p.text)));
    ui.add_space(8.0);
    let Some((list, default)) = g.panel_data.outputs.clone() else {
        widgets::spinner(ui, &p, 18.0);
        return;
    };
    let current = g.config.output_device.clone();
    let mut rows: Vec<(String, Option<String>, bool, String)> = Vec::new();
    rows.push((g.t("System default").to_string(), default, current.is_empty(), String::new()));
    for d in &list {
        rows.push((d.clone(), None, *d == current, d.clone()));
    }
    for (name, sub, on, value) in rows {
        let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), if sub.is_some() { 52.0 } else { 44.0 }), Sense::click());
        let (dx, alpha) = fresh(ui);
        let rect = rect.translate(egui::vec2(dx, 0.0));
        let before = ui.opacity();
        ui.set_opacity(before * alpha);
        if r.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(16), p.hover);
        }
        let color = if on { p.accent } else { p.text };
        super::theme::paint(ui.painter(), rect.left_center() + egui::vec2(18.0, 0.0), 16.0, if on { icon::CHECK } else { icon::SPEAKER }, if on { p.accent } else { p.muted });
        let painter = ui.painter().with_clip_rect(rect.shrink2(egui::vec2(6.0, 0.0)));
        let x = rect.left() + 42.0;
        if let Some(sub) = sub {
            painter.text(egui::pos2(x, rect.center().y - 9.0), Align2::LEFT_CENTER, &name, FontId::new(15.0, bold()), color);
            painter.text(egui::pos2(x, rect.center().y + 11.0), Align2::LEFT_CENTER, sub, FontId::proportional(12.5), p.muted);
        } else {
            painter.text(egui::pos2(x, rect.center().y), Align2::LEFT_CENTER, &name, FontId::new(15.0, bold()), color);
        }
        ui.set_opacity(before);
        widgets::hand(&r);
        if r.clicked() && !on {
            g.save("outputDevice", serde_json::json!(value));
            g.toast(g.t("Takes effect after reconnecting."));
        }
    }
}

fn device_row(g: &mut Gui, ui: &mut egui::Ui, device: Option<&Value>, local: &str) {
    let p = g.p;
    let is_local = device.is_none_or(|d| d["id"] == local);
    let name = match device {
        Some(d) => data::name(d).to_string(),
        None => g.config.device_name.clone(),
    };
    let active = device.is_some_and(|d| d["is_active"] == true) || (is_local && g.is_local() && g.now.device.is_some());
    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 58.0), Sense::click());
    let (dx, alpha) = fresh(ui);
    let rect = rect.translate(egui::vec2(dx, 0.0));
    let before = ui.opacity();
    ui.set_opacity(before * alpha);
    ui.painter().rect_filled(rect, CornerRadius::same(16), if active { p.accent_soft } else if r.hovered() { p.hover } else { p.card });
    let glyph = if is_local { icon::COMPUTER } else { device_glyph(device.map_or("", |d| data::str_of(d, "type"))) };
    let color = if active { p.accent } else { p.text };
    super::theme::paint(ui.painter(), rect.left_center() + egui::vec2(24.0, 0.0), 20.0, glyph, color);
    let painter = ui.painter().with_clip_rect(rect.shrink(8.0));
    painter.text(rect.left_center() + egui::vec2(50.0, -9.0), Align2::LEFT_CENTER, &name, FontId::new(14.0, bold()), color);
    let sub = if is_local {
        if g.player_running {
            g.t("This computer")
        } else if g.starting_player {
            g.t("Connecting…")
        } else if g.player_set_up {
            g.t("This computer · not connected")
        } else {
            g.t("This computer · playback not set up")
        }
    } else if active {
        g.t("Playing")
    } else {
        g.t("Spotify Connect")
    };
    painter.text(rect.left_center() + egui::vec2(50.0, 10.0), Align2::LEFT_CENTER, sub, FontId::proportional(12.0), p.muted);
    if let Some(v) = device.and_then(|d| d["volume_percent"].as_u64())
        && !is_local
    {
        painter.text(rect.right_center() - egui::vec2(14.0, 0.0), Align2::RIGHT_CENTER, format!("{v}%"), FontId::proportional(12.0), p.muted);
    }
    ui.set_opacity(before);
    widgets::hand(&r);
    if r.clicked() {
        if is_local && !g.player_running {
            g.connect_player();
        } else if !active {
            match device {
                Some(d) => g.transfer(d),
                None => g.connect_player(),
            }
        }
    }
    ui.add_space(6.0);
}
