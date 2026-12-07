//! Strony w środkowej części okna i wspólna tabela utworów.
//!
//! Długie listy (tysiące utworów) są rysowane tylko w widocznej części: niezależnie od długości
//! listy jedna klatka kosztuje tyle samo.

use super::data::{self, slim};
use super::library::{self, Kind};
use super::theme::{Palette, bold, icon, serif};
use super::{Gui, Sink, settings, widgets};
use crate::app::App;
use eframe::egui::{self, Align, Align2, Color32, CornerRadius, FontId, Layout, Rect, RichText, Sense, Stroke, UiBuilder};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, PartialEq, Debug)]
pub enum Page {
    Home,
    Search,
    Liked,
    Playlist(String),
    Album(String),
    Artist(String),
    Settings,
}

// ── tabela utworów ──

#[derive(Clone, Copy, PartialEq)]
enum Col {
    Title,
    Album,
    Added,
    Length,
}

pub struct TrackList {
    pub rows: Arc<Vec<Value>>,
    pub context: Option<String>,
    pub own_playlist: Option<String>,
    covers: bool,
    album: bool,
    date: bool,
    /// kolumna z liczbą odtworzeń (strona wykonawcy)
    plays: bool,
    numbers: bool,
    pub progress: Option<(usize, usize)>,
    pub loaded: bool,
    pub error: Option<String>,
    pub filter: String,
    sort: Option<(Col, bool)>,
    shown: Vec<usize>,
    dirty: bool,
}

impl TrackList {
    fn new(context: Option<String>) -> Self {
        Self {
            rows: Arc::new(Vec::new()),
            context,
            own_playlist: None,
            covers: true,
            album: true,
            date: false,
            plays: false,
            numbers: true,
            progress: None,
            loaded: false,
            error: None,
            filter: String::new(),
            sort: None,
            shown: Vec::new(),
            dirty: true,
        }
    }

    fn simple(rows: Vec<Value>) -> Self {
        let mut list = Self::new(None);
        list.rows = Arc::new(rows);
        list.loaded = true;
        list.date = false;
        list
    }

    fn set_rows(&mut self, rows: Arc<Vec<Value>>) {
        self.rows = rows;
        self.dirty = true;
    }

    fn append(&mut self, rows: Vec<Value>) {
        Arc::make_mut(&mut self.rows).extend(rows);
        self.dirty = true;
    }

    /// Kolejność wierszy po filtrze i sortowaniu (liczona tylko po zmianie).
    fn refresh(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let filter = self.filter.trim().to_lowercase();
        let rows = &self.rows;
        let mut shown: Vec<usize> = (0..rows.len())
            .filter(|i| {
                filter.is_empty() || {
                    let r = &rows[*i];
                    format!("{} {} {}", data::name(r), data::artists(r), data::str_of(&r["album"], "name"))
                        .to_lowercase()
                        .contains(&filter)
                }
            })
            .collect();
        if let Some((col, asc)) = self.sort {
            let key = |i: &usize| -> String {
                let r = &rows[*i];
                match col {
                    Col::Title => data::name(r).to_lowercase(),
                    Col::Album => data::str_of(&r["album"], "name").to_lowercase(),
                    Col::Added => data::str_of(r, "added").to_string(),
                    Col::Length => format!("{:012}", data::duration(r)),
                }
            };
            shown.sort_by_cached_key(key);
            if !asc {
                shown.reverse();
            }
        }
        self.shown = shown;
    }

    fn total_ms(&self) -> u64 {
        self.rows.iter().map(data::duration).sum()
    }
}

enum RowAction {
    Play(usize),
    Like(String),
    Queue(String),
    AddTo(String, String, String),
    Remove(String),
    Open(Page),
    Copy(String),
}

const ROW: f32 = 56.0;

fn summary(g: &Gui, list: &TrackList) -> String {
    let ms = list.total_ms();
    let (h, m) = (ms / 3_600_000, ms / 60_000 % 60);
    let long = if h > 0 { format!("{h} h {m} min") } else { format!("{m} min {} s", ms / 1000 % 60) };
    g.lang.f("{0} songs, {1}", &[&list.rows.len(), &long])
}

/// `.list`: tabela utworów w karcie z ramką; rysujemy tylko widoczne wiersze, a nagłówek
/// przykleja się pod paskiem górnym (`position: sticky`).
/// Odstęp między nagłówkiem tabeli a pierwszym wierszem, żeby podświetlenie nie dotykało falki.
const HEAD_GAP: f32 = 8.0;

fn table(g: &mut Gui, ui: &mut egui::Ui, list: &mut TrackList) {
    list.refresh();
    let p = g.p;
    let width = ui.available_width();
    let count = list.shown.len();
    let height = 2.0 + 38.0 + HEAD_GAP + count as f32 * ROW;
    let (frame, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
    if !ui.is_rect_visible(frame) {
        return;
    }
    // w trakcie rozwijania („See more”) tło ma animowaną wysokość, więc rogi zostają zaokrąglone
    let bg_h: Option<f32> = ui.ctx().data_mut(|d| d.remove_temp(egui::Id::new("table-bg-h")));
    let bg = bg_h.map_or(frame, |h| Rect::from_min_size(frame.min, egui::vec2(frame.width(), h)));
    ui.painter().with_clip_rect(ui.clip_rect().union(bg)).rect_filled(bg, CornerRadius::same(super::theme::radius::XL), p.card);
    let inner = frame.shrink(1.0);
    let cols = Columns::new(inner.width(), list);
    let body_top = inner.top() + 38.0 + HEAD_GAP;
    let clip = ui.clip_rect();
    let first = (((clip.top() - body_top) / ROW).floor().max(0.0)) as usize;
    let last = ((((clip.bottom() - body_top) / ROW).ceil().max(0.0)) as usize + 1).min(count);
    let mut actions = Vec::new();
    let mut visible = Vec::new();
    let rows = list.rows.clone();
    for pos in first..last {
        let index = list.shown[pos];
        let row = &rows[index];
        let rect = Rect::from_min_size(egui::pos2(inner.left(), body_top + pos as f32 * ROW), egui::vec2(inner.width(), ROW));
        visible.push(data::uri(row).to_string());
        track_row(g, ui, list, &cols, row, index, pos, rect, pos + 1 == count, &mut actions);
    }
    // nagłówek na końcu: leży nad wierszami, gdy jest przyklejony
    let sticky = (clip.top() + 68.0).min(frame.bottom() - 38.0);
    let head_top = inner.top().max(sticky);
    let stuck = head_top > inner.top();
    let head = Rect::from_min_size(egui::pos2(inner.left(), head_top), egui::vec2(inner.width(), 38.0));
    table_head(g, ui, list, &cols, head, stuck);
    g.check_likes(visible);
    for a in actions {
        match a {
            RowAction::Play(index) => {
                let row = rows[index].clone();
                // w kolejności ze Spotify gramy cały kontekst, po sortowaniu lub filtrze widoczne pozycje
                let natural = list.sort.is_none() && list.filter.trim().is_empty();
                match list.context.clone() {
                    Some(ctx) if natural => g.play_context(&ctx, Some(&row)),
                    _ => {
                        let start = list.shown.iter().position(|i| *i == index).unwrap_or(0);
                        let uris: Vec<String> = list.shown[start..]
                            .iter()
                            .map(|i| &rows[*i])
                            .filter(|r| data::playable(r))
                            .take(100)
                            .map(|r| data::uri(r).to_string())
                            .collect();
                        g.play_tracks(uris, Some(row));
                    }
                }
            }
            RowAction::Like(uri) => g.toggle_like(&uri),
            RowAction::Queue(uri) => g.queue_add(&uri),
            RowAction::AddTo(id, name, uri) => add_to_playlist(g, id, name, uri),
            RowAction::Remove(uri) => {
                if let Some(id) = list.own_playlist.clone() {
                    remove_from_playlist(g, id, uri);
                }
            }
            RowAction::Open(page) => g.go(page),
            RowAction::Copy(uri) => copy_link(g, &uri),
        }
    }
}

/// `.thead`: 38 px, tło karty, kreska `line2` pod spodem, napisy 11,5 px wersalikami.
fn table_head(g: &mut Gui, ui: &mut egui::Ui, list: &mut TrackList, cols: &Columns, head: Rect, stuck: bool) {
    let p = g.p;
    // przyklejony nagłówek: lekki odstęp od paska, zaokrąglone rogi, kryjące tło (wiersze pod spodem nie prześwitują)
    // Material 3: przyklejony nagłówek to kryjąca pigułka w kolorze kontenera; w spoczynku sama kreska
    if stuck {
        let base = g.last_theme.unwrap_or(p);
        ui.painter().rect_filled(head, CornerRadius::same(super::theme::radius::FULL), widgets::lerp_color(base.card2, base.sc, 0.35));
    } else {
        widgets::wavy_line(ui.painter(), head.shrink2(egui::vec2(14.0, 0.0)).x_range(), head.bottom() - 0.5, p.line2.gamma_multiply(0.6));
    }
    // blokuje kliknięcia w wiersze pod przyklejonym nagłówkiem
    ui.interact(head, ui.scope_id().with(("thead", head.left() as i32)), Sense::hover());
    let font = FontId::new(11.5, bold());
    let mut cells: Vec<(Rect, String, Option<Col>, u8)> = vec![(cols.at(head, cols.n), "#".into(), None, 1)];
    cells.push((cols.at(head, cols.title), g.t("Title").to_uppercase(), Some(Col::Title), 0));
    if let Some(a) = cols.album {
        cells.push((cols.at(head, a), g.t("Album").to_uppercase(), Some(Col::Album), 0));
    }
    if let Some(d) = cols.date {
        cells.push((cols.at(head, d), g.t("Date added").to_uppercase(), Some(Col::Added), 0));
    }
    if let Some(c) = cols.plays {
        cells.push((cols.at(head, c), g.t("Plays").to_uppercase(), None, 0));
    }
    cells.push((cols.at(head, cols.tail), String::new(), Some(Col::Length), 2));
    for (rect, label, col, align) in cells {
        let r = ui.interact(rect, ui.scope_id().with(("sort", rect.left() as i32)), Sense::click());
        let on = list.sort.map(|s| s.0) == col;
        let color = if on { p.accent } else if r.hovered() { p.text } else { p.muted };
        let dir = match list.sort {
            Some((_, false)) if on => " ▼",
            _ if on => " ▲",
            _ => "",
        };
        let mut job = egui::text::LayoutJob::default();
        let format = egui::TextFormat { font_id: font.clone(), color, extra_letter_spacing: 0.46, ..Default::default() };
        job.append(&label, 0.0, format.clone());
        if !dir.is_empty() {
            job.append(dir, 0.0, egui::TextFormat { extra_letter_spacing: 0.0, ..format });
        }
        let galley = ui.painter().layout_job(job);
        match align {
            1 => {
                ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
            }
            2 => {
                // zegar przy prawej krawędzi, 40 px odstępu (nad czasem trwania)
                let right = rect.right() - 40.0 - if dir.is_empty() { 0.0 } else { galley.size().x + 5.0 };
                super::theme::paint(ui.painter(), egui::pos2(right - 7.5, rect.center().y), 15.0, icon::CLOCK, color);
                if !dir.is_empty() {
                    ui.painter().galley(egui::pos2(right + 5.0, rect.center().y - galley.size().y / 2.0), galley, color);
                }
            }
            _ => {
                ui.painter().with_clip_rect(rect).galley(egui::pos2(rect.left(), rect.center().y - galley.size().y / 2.0), galley, color);
            }
        }
        let r = r.on_hover_text(g.t(if col.is_some() { "Sort" } else { "Default order" }));
        widgets::hand(&r);
        if r.clicked() {
            // trzeci klik w tę samą kolumnę przywraca kolejność domyślną
            list.sort = match (col, list.sort) {
                (None, _) => None,
                (Some(c), Some((s, true))) if s == c => Some((c, false)),
                (Some(c), Some((s, false))) if s == c => None,
                (Some(c), _) => Some((c, true)),
            };
            list.dirty = true;
        }
    }
}

/// Kolumny `.tgrid`: 34 px, 5fr, 3fr, (1,6fr), 130 px; odstęp 14, po bokach 14.
struct Columns {
    n: (f32, f32),
    title: (f32, f32),
    album: Option<(f32, f32)>,
    date: Option<(f32, f32)>,
    plays: Option<(f32, f32)>,
    tail: (f32, f32),
}

impl Columns {
    fn new(width: f32, list: &TrackList) -> Self {
        let album = list.album;
        let date = list.date && album;
        let parts: Vec<f32> = [Some(if album { 5.0 } else { 1.0 }), album.then_some(3.0), date.then_some(1.6)].into_iter().flatten().collect();
        let plays = list.plays;
        let gaps = 14.0 * (parts.len() + 1 + usize::from(plays)) as f32;
        let unit = ((width - 28.0 - 34.0 - 130.0 - if plays { 110.0 } else { 0.0 } - gaps) / parts.iter().sum::<f32>()).max(0.0);
        let mut x = 14.0;
        let mut take = |w: f32| {
            let c = (x, w);
            x += w + 14.0;
            c
        };
        let n = take(34.0);
        let title = take(parts[0] * unit);
        let album_col = album.then(|| take(3.0 * unit));
        let date_col = date.then(|| take(1.6 * unit));
        let plays_col = plays.then(|| take(110.0));
        let tail = take(130.0);
        Self { n, title, album: album_col, date: date_col, plays: plays_col, tail }
    }

    fn at(&self, rect: Rect, col: (f32, f32)) -> Rect {
        Rect::from_min_size(egui::pos2(rect.left() + col.0, rect.top()), egui::vec2(col.1, rect.height()))
    }
}

#[allow(clippy::too_many_arguments)]
fn track_row(
    g: &mut Gui,
    ui: &mut egui::Ui,
    list: &TrackList,
    cols: &Columns,
    row: &Value,
    index: usize,
    pos: usize,
    rect: Rect,
    last: bool,
    actions: &mut Vec<RowAction>,
) {
    let p = g.p;
    let uri = data::uri(row).to_string();
    let id = ui.scope_id().with(("row", index));
    let response = ui.interact(rect, id, Sense::click());
    let current = !uri.is_empty() && g.now.uri() == uri;
    let playable = data::playable(row);
    let hovered = response.contains_pointer() || response.context_menu_opened();
    // `.track.off`: utwór niedostępny jest przygaszony
    let mut row_ui = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(("track", index)));
    if !playable {
        row_ui.set_opacity(0.45);
    }
    let ui = &mut row_ui;
    // Material 3: bez kresek między wierszami; najechany i grający wiersz to zaokrąglona plakietka
    let _ = (pos, last);
    let tile = rect.shrink2(egui::vec2(6.0, 2.0));
    if current {
        ui.painter().rect_filled(tile, CornerRadius::same(super::theme::radius::LARGE), p.accent_soft);
    }
    if hovered {
        ui.painter().rect_filled(tile, CornerRadius::same(super::theme::radius::LARGE), p.hover);
    }
    // numer, wskaźnik grania albo przycisk odtwarzania
    let n = cols.at(rect, cols.n);
    let center = n.center();
    let play_rect = Rect::from_center_size(center, egui::vec2(30.0, 30.0));
    let b = ui.interact(play_rect, id.with("play"), Sense::click());
    if current {
        bars(ui, &p, center, g.now.playing && !g.now.loading, g.now.loading);
    } else if hovered && playable {
        super::theme::paint(ui.painter(), center, 15.0, icon::PLAY, p.text);
    } else {
        ui.painter().text(center, Align2::CENTER_CENTER, (pos + 1).to_string(), FontId::proportional(13.0), p.muted);
    }
    if b.clicked() {
        if current { g.toggle() } else if playable { actions.push(RowAction::Play(index)) } else { g.toast(g.t("This song cannot be played here.")) }
    }
    // okładka 40 px, nazwa (500) i wiersz z plakietką „E” i wykonawcami
    let title = cols.at(rect, cols.title);
    let mut text_left = title.left();
    if list.covers {
        let art = Rect::from_min_size(egui::pos2(title.left(), rect.center().y - 20.0), egui::vec2(40.0, 40.0));
        let url = data::cover(row, 64);
        widgets::paint_art(ui, &p, &mut g.images, url.as_deref(), art, 7.0, false, icon::MUSIC);
        text_left = art.right() + 12.0;
    }
    let text_w = (title.right() - text_left).max(10.0);
    let name = widgets::elided(ui, data::name(row), FontId::new(14.0, super::theme::medium()), if current { p.accent } else { p.text }, text_w);
    ui.painter().galley(egui::pos2(text_left, rect.center().y - 9.8 - name.size().y / 2.0), name, p.text);
    let sub_y = rect.center().y + 11.1;
    let mut x = text_left;
    if row["explicit"] == true {
        x += widgets::badge(ui, &p, "E", egui::pos2(x, sub_y)) + 6.0;
    }
    let artists: Vec<(String, String)> = row["artists"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| (data::name(a).to_string(), data::id(a).to_string()))
        .collect();
    let names: Vec<String> = if artists.is_empty() { vec![data::artists(row)] } else { artists.iter().map(|a| a.0.clone()).collect() };
    let font = FontId::proportional(12.5);
    if let Some(i) = widgets::link_row(ui, id.with("artists"), &names, font, p.muted, p.text, egui::pos2(x, sub_y), title.right() - x)
        && let Some((_, aid)) = artists.get(i)
        && !aid.is_empty()
    {
        actions.push(RowAction::Open(Page::Artist(aid.clone())));
    }
    // album (link 13 px)
    if let Some(col) = cols.album {
        let r = cols.at(rect, col);
        let album = data::str_of(&row["album"], "name").to_string();
        if !album.is_empty()
            && widgets::link_row(ui, id.with("album"), &[album], FontId::proportional(13.0), p.muted, p.text, r.left_center(), r.width()).is_some()
            && let Some(aid) = row["album"]["id"].as_str()
        {
            actions.push(RowAction::Open(Page::Album(aid.to_string())));
        }
    }
    if let Some(col) = cols.date {
        let r = cols.at(rect, col);
        let text = data::date(data::str_of(row, "added"), g.lang == super::i18n::Lang::Pl);
        let galley = widgets::elided(ui, &text, FontId::proportional(13.0), p.muted, r.width());
        ui.painter().galley(egui::pos2(r.left(), r.center().y - galley.size().y / 2.0), galley, p.muted);
    }
    if let Some(col) = cols.plays {
        let r = cols.at(rect, col);
        if let Some(n) = row["playcount"].as_u64() {
            let text = g.lang.number(n);
            let galley = widgets::elided(ui, &text, FontId::proportional(13.0), p.muted, r.width());
            ui.painter().galley(egui::pos2(r.left(), r.center().y - galley.size().y / 2.0), galley, p.muted);
        }
    }
    // `.tail`: serce, czas (min. 46 px, do prawej) i „więcej”; przyciski widać po najechaniu
    let tail = cols.at(rect, cols.tail);
    let more = Rect::from_min_size(egui::pos2(tail.right() - 30.0, rect.center().y - 15.0), egui::vec2(30.0, 30.0));
    let time_right = more.left() - 4.0;
    let time = widgets::elided(ui, &data::time(data::duration(row)), FontId::proportional(13.0), p.muted, 80.0);
    ui.painter().galley(egui::pos2(time_right - time.size().x, rect.center().y - time.size().y / 2.0), time, p.muted);
    let like = Rect::from_min_size(egui::pos2(time_right - 46.0 - 4.0 - 30.0, rect.center().y - 15.0), egui::vec2(30.0, 30.0));
    let liked = g.likes.get(&uri).copied().unwrap_or(false);
    if !uri.starts_with("spotify:local") && (hovered || liked) {
        let r = ui.interact(like, id.with("like"), Sense::click());
        widgets::paint_rm(ui, &p, like, &r, if liked { icon::HEART_FILL } else { icon::HEART }, liked);
        let tip = g.t("Like").to_string();
        if r.on_hover_text(tip).clicked() {
            actions.push(RowAction::Like(uri.clone()));
        }
    }
    let mut more_r = None;
    let more_id = id.with("more");
    if hovered || egui::Popup::is_id_open(ui.ctx(), more_id.with("popup")) {
        let r = ui.interact(more, more_id, Sense::click());
        widgets::paint_rm(ui, &p, more, &r, icon::MORE, false);
        let tip = g.t("More").to_string();
        more_r = Some(r.on_hover_text(tip));
    }
    if response.double_clicked() {
        if playable { actions.push(RowAction::Play(index)) } else { g.toast(g.t("This song cannot be played here.")) }
    }
    response.context_menu(|ui| { super::theme::menu_look(ui); row_menu(g, ui, list, row, index, &uri, playable, actions) });
    if let Some(r) = more_r {
        egui::Popup::menu(&r).show(|ui| { super::theme::menu_look(ui); row_menu(g, ui, list, row, index, &uri, playable, actions) });
    }
}

#[allow(clippy::too_many_arguments)]
fn row_menu(g: &mut Gui, ui: &mut egui::Ui, list: &TrackList, row: &Value, index: usize, uri: &str, playable: bool, actions: &mut Vec<RowAction>) {
    let uri = uri.to_string();
    ui.set_min_width(200.0);
    let _ = index;
    if playable && ui.button(g.t("Add to queue")).clicked() {
        actions.push(RowAction::Queue(uri.clone()));
    }
    if !uri.starts_with("spotify:local") {
        let on = g.likes.get(&uri).copied().unwrap_or(false);
        if ui.button(g.t(if on { "Remove from Liked Songs" } else { "Add to Liked Songs" })).clicked() {
            actions.push(RowAction::Like(uri.clone()));
        }
    }
    let me = g.me.as_ref().map(|m| data::id(m).to_string()).unwrap_or_default();
    let own = g.lib.own_playlists(&me);
    if !own.is_empty() && !uri.starts_with("spotify:local") {
        ui.menu_button(g.t("Add to playlist…"), |ui| { super::theme::menu_look(ui);
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for pl in &own {
                    if ui.button(data::name(pl)).clicked() {
                        actions.push(RowAction::AddTo(data::id(pl).to_string(), data::name(pl).to_string(), uri.clone()));
                    }
                }
            });
        });
    }
    if list.own_playlist.is_some() && ui.button(g.t("Remove from this playlist")).clicked() {
        actions.push(RowAction::Remove(uri.clone()));
    }
    if let Some(id) = row["album"]["id"].as_str()
        && ui.button(g.t("Go to album")).clicked()
    {
        actions.push(RowAction::Open(Page::Album(id.to_string())));
    }
    if let Some((id, _)) = data::first_artist(row)
        && ui.button(g.t("Go to artist")).clicked()
    {
        actions.push(RowAction::Open(Page::Artist(id.to_string())));
    }
    if uri.starts_with("spotify:track:") && ui.button(g.t("Copy link")).clicked() {
        actions.push(RowAction::Copy(uri.clone()));
    }
}

/// Cztery paski przy grającym utworze (`.bars`): skaczą, gdy gra; stoją na 35% w pauzie;
/// podczas ładowania kręci się kółko.
fn bars(ui: &egui::Ui, p: &Palette, center: egui::Pos2, live: bool, busy: bool) {
    if busy {
        let t = ui.input(|i| i.time) as f32;
        let ring = egui::epaint::CircleShape::stroke(center, 6.75, Stroke::new(2.5, p.accent.gamma_multiply(0.3)));
        ui.painter().add(ring);
        let start = t / 0.7 * std::f32::consts::TAU;
        let points: Vec<egui::Pos2> = (0..=12)
            .map(|i| {
                let a = start + i as f32 / 12.0 * std::f32::consts::FRAC_PI_2;
                center + 6.75 * egui::vec2(a.cos(), a.sin())
            })
            .collect();
        ui.painter().add(egui::Shape::line(points, Stroke::new(2.5, p.accent)));
        ui.ctx().request_repaint();
        return;
    }
    let t = ui.input(|i| i.time) as f32;
    let bottom = center.y + 7.0;
    for (i, delay) in [0.0f32, -0.4, -0.7, -0.2].iter().enumerate() {
        let h = if live {
            // `bounce .9s ease-in-out infinite alternate`: od 25% do 100% wysokości
            let phase = ((t - delay) / 0.9).rem_euclid(2.0);
            let u = if phase > 1.0 { 2.0 - phase } else { phase };
            let eased = u * u * (3.0 - 2.0 * u);
            14.0 * (0.25 + 0.75 * eased)
        } else {
            14.0 * 0.35
        };
        let x = center.x - 9.0 + i as f32 * 5.0;
        ui.painter().rect_filled(Rect::from_min_max(egui::pos2(x, bottom - h), egui::pos2(x + 3.0, bottom)), CornerRadius::same(1), p.accent);
    }
    if live {
        ui.ctx().request_repaint();
    }
}
fn add_to_playlist(g: &mut Gui, id: String, name: String, uri: String) {
    g.api("POST", format!("/playlists/{id}/items"), Some(json!({ "uris": [uri] })), move |g, r| match r {
        Ok(_) => {
            g.memory.remove(&id);
            let text = g.lang.f("Added to: {0}", &[&name]);
            g.toast(text);
            library::reload(g, Kind::Playlist);
        }
        Err(e) => g.error(&e),
    });
}

fn remove_from_playlist(g: &mut Gui, id: String, uri: String) {
    g.api("DELETE", format!("/playlists/{id}/items"), Some(json!({ "items": [{ "uri": uri }] })), move |g, r| match r {
        Ok(_) => {
            g.memory.remove(&id);
            g.toast(g.t("Removed from playlist"));
            library::reload(g, Kind::Playlist);
            if g.page == Page::Playlist(id) {
                g.open_page();
            }
        }
        Err(e) => g.error(&e),
    });
}

pub fn copy_link(g: &mut Gui, uri: &str) {
    if let Some((kind, id)) = data::split_uri(uri) {
        g.ctx.copy_text(format!("https://open.spotify.com/{kind}/{id}"));
        g.toast(g.t("Link copied"));
    }
}

// ── pobieranie ──

/// Jedno zapytanie do Web API, bez ponawiania (strona główna i biblioteka: przy limicie
/// pokazują od razu to, co już jest, jak w poprzedniej wersji).
pub async fn get_once(app: &Arc<App>, path: String) -> Result<Value, String> {
    app.clone().run("api", json!({ "method": "GET", "path": path })).await
}

/// Zapytanie do Web API, ponawiane przy limicie zapytań (429).
pub async fn get_patient(app: &Arc<App>, path: String) -> Result<Value, String> {
    let mut attempt = 0;
    loop {
        match app.clone().run("api", json!({ "method": "GET", "path": path })).await {
            Err(e) if e.starts_with("429") && attempt < 5 => {
                attempt += 1;
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
            other => return other,
        }
    }
}

fn page_url(path: &str, offset: usize) -> String {
    let sep = if path.contains('?') { '&' } else { '?' };
    format!("{path}{sep}limit=50&offset={offset}")
}

#[derive(Clone)]
enum Pick {
    WithDate,
    Album(Value),
}

fn to_rows(page: &Value, pick: &Pick) -> Vec<Value> {
    page["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| match pick {
            Pick::WithDate => data::with_date(i),
            Pick::Album(album) => {
                if data::uri(i).is_empty() {
                    return None;
                }
                let mut row = slim(i);
                row["album"] = album.clone();
                Some(row)
            }
        })
        .collect()
}

/// Wszystkie strony listy: pobierane równolegle, oddawane po kolei, gdy tylko dotrą.
async fn fetch_rows(
    app: &Arc<App>,
    path: &str,
    pick: &Pick,
    first: Option<Value>,
    parallel: usize,
    on_page: impl Fn(Vec<Value>, usize, usize),
) -> Result<Vec<Value>, String> {
    let head = match first {
        Some(f) => f,
        None => get_patient(app, page_url(path, 0)).await?,
    };
    let total = head["total"]
        .as_u64()
        .map(|t| t as usize)
        .unwrap_or_else(|| head["items"].as_array().map_or(0, Vec::len))
        .min(10_000);
    let mut all = to_rows(&head, pick);
    on_page(all.clone(), all.len(), total);
    let limit = Arc::new(tokio::sync::Semaphore::new(parallel));
    let mut set = tokio::task::JoinSet::new();
    for i in 1..total.div_ceil(50) {
        let (app, url, limit) = (app.clone(), page_url(path, i * 50), limit.clone());
        set.spawn(async move {
            let _permit = limit.acquire_owned().await;
            (i, get_patient(&app, url).await)
        });
    }
    let mut ready: HashMap<usize, Vec<Value>> = HashMap::new();
    let mut next = 1;
    while let Some(done) = set.join_next().await {
        let (i, page) = done.map_err(|e| e.to_string())?;
        ready.insert(i, to_rows(&page?, pick));
        while let Some(rows) = ready.remove(&next) {
            all.extend(rows.iter().cloned());
            on_page(rows, all.len(), total);
            next += 1;
        }
    }
    Ok(all)
}

pub fn liked_key(g: &Gui) -> String {
    let id = g.me.as_ref().map(|m| data::id(m).to_string()).unwrap_or_default();
    let clean: String = id.chars().filter(char::is_ascii_alphanumeric).take(50).collect();
    format!("liked{clean}")
}

fn liked_version(first: &Value) -> String {
    let head = &first["items"][0];
    let track = if head["track"].is_object() { &head["track"] } else { &head["item"] };
    format!("{}:{}{}", first["total"], data::str_of(head, "added_at"), data::uri(track))
}

enum Version {
    Known(String),
    Liked,
}

struct Source {
    key: String,
    path: String,
    pick: Pick,
    version: Version,
}

impl super::View {
    fn list_mut(&mut self) -> Option<&mut TrackList> {
        match self {
            View::Liked(list) | View::Album { list, .. } | View::Playlist { list, .. } => Some(list),
            _ => None,
        }
    }
}

/// Najpierw zapisana kopia (od razu), potem sprawdzenie wersji i w razie zmian pobranie od nowa.
fn load_tracks(g: &mut Gui, src: Source) {
    let nav = g.nav;
    let stored = g.memory.get(&src.key).cloned();
    let liked = matches!(src.version, Version::Liked);
    if let Some((_, rows)) = &stored
        && let Some(list) = g.view.list_mut()
    {
        list.set_rows(rows.clone());
        if liked {
            for r in rows.iter() {
                g.likes.insert(data::uri(r).to_string(), true);
            }
        }
    }
    let (app, sink) = (g.app.clone(), g.sink());
    g.rt.spawn(async move {
        let Source { key, path, pick, version } = src;
        let mut stored = stored;
        if stored.is_none()
            && let Ok(v) = app.clone().run("cacheGet", json!({ "key": key })).await
            && let Some(rows) = v["rows"].as_array()
        {
            let rows = Arc::new(rows.clone());
            let version = v["version"].as_str().unwrap_or_default().to_string();
            stored = Some((version.clone(), rows.clone()));
            let key = key.clone();
            sink.apply(move |g| {
                g.memory.insert(key, (version, rows.clone()));
                if g.nav == nav
                    && let Some(list) = g.view.list_mut()
                {
                    list.set_rows(rows.clone());
                }
                if liked {
                    for r in rows.iter() {
                        g.likes.insert(data::uri(r).to_string(), true);
                    }
                }
            });
        }
        let (version, first) = match version {
            Version::Known(v) => (v, None),
            Version::Liked => match get_patient(&app, page_url(&path, 0)).await {
                Ok(first) => (liked_version(&first), Some(first)),
                Err(e) => {
                    fail(&sink, nav, e);
                    return;
                }
            },
        };
        if stored.as_ref().is_some_and(|(v, _)| *v == version) {
            sink.apply(move |g| {
                if g.nav == nav
                    && let Some(list) = g.view.list_mut()
                {
                    list.loaded = true;
                }
            });
            return;
        }
        let has_stored = stored.is_some();
        let progress = sink.clone();
        let result = fetch_rows(&app, &path, &pick, first, 6, move |page, done, total| {
            progress.apply(move |g| {
                if g.nav == nav
                    && let Some(list) = g.view.list_mut()
                {
                    list.progress = Some((done, total));
                    if !has_stored {
                        list.append(page);
                    }
                }
            });
        })
        .await;
        match result {
            Ok(rows) => {
                let rows = Arc::new(rows);
                let _ = app.clone().run("cachePut", json!({ "key": key, "data": { "version": version, "rows": *rows } })).await;
                sink.apply(move |g| {
                    if liked {
                        for r in rows.iter() {
                            g.likes.insert(data::uri(r).to_string(), true);
                        }
                    }
                    g.remember_meta(&rows);
                    g.memory.insert(key, (version, rows.clone()));
                    if g.nav == nav
                        && let Some(list) = g.view.list_mut()
                    {
                        list.set_rows(rows);
                        list.loaded = true;
                        list.progress = None;
                    }
                });
            }
            Err(e) => fail(&sink, nav, e),
        }
    });
}

fn fail(sink: &Sink, nav: u64, e: String) {
    sink.apply(move |g| {
        if g.nav == nav
            && let Some(list) = g.view.list_mut()
        {
            list.progress = None;
            list.loaded = true;
            if list.rows.is_empty() {
                list.error = Some(e);
                return;
            }
        }
        if !e.starts_with("403") {
            g.error(&e);
        }
    });
}

/// „Polubione” jako lista adresów do odtworzenia: z pamięci, z dysku albo pobrane.
pub fn load_liked_then(g: &mut Gui, then: impl FnOnce(&mut Gui) + Send + 'static) {
    let key = liked_key(g);
    if g.memory.contains_key(&key) {
        then(g);
        return;
    }
    g.toast(g.t("Loading songs"));
    let app = g.app.clone();
    g.spawn(async move {
        let mut found: Option<(String, Vec<Value>)> = None;
        if let Ok(v) = app.clone().run("cacheGet", json!({ "key": key })).await
            && let Some(rows) = v["rows"].as_array()
        {
            found = Some((v["version"].as_str().unwrap_or_default().to_string(), rows.clone()));
        }
        if found.is_none() {
            let result = async {
                let first = get_patient(&app, page_url("/me/tracks", 0)).await?;
                let version = liked_version(&first);
                let rows = fetch_rows(&app, "/me/tracks", &Pick::WithDate, Some(first), 6, |_, _, _| {}).await?;
                Ok::<_, String>((version, rows))
            }
            .await;
            match result {
                Ok((version, rows)) => {
                    let _ = app.clone().run("cachePut", json!({ "key": key, "data": { "version": version, "rows": rows } })).await;
                    found = Some((version, rows));
                }
                Err(e) => return Some(Box::new(move |g: &mut Gui| g.error(&e)) as super::Apply),
            }
        }
        let (version, rows) = found?;
        Some(Box::new(move |g: &mut Gui| {
            g.memory.insert(key, (version, Arc::new(rows)));
            then(g);
        }) as super::Apply)
    });
}

/// Po starcie pobiera w tle własne playlisty i polubione, żeby otwierały się od razu.
pub fn prefetch(g: &mut Gui) {
    let Some(me) = g.me.as_ref().map(|m| data::id(m).to_string()) else { return };
    let mine: Vec<(String, String)> = g
        .lib
        .playlists()
        .iter()
        .filter(|p| p["snapshot_id"].is_string() && (p["collaborative"] == true || p["owner"]["id"] == me.as_str()))
        .take(25)
        .map(|p| (data::id(p).to_string(), data::str_of(p, "snapshot_id").to_string()))
        .collect();
    let liked = liked_key(g);
    let app = g.app.clone();
    g.rt.spawn(async move {
        for (id, snapshot) in mine {
            let stored = app.clone().run("cacheGet", json!({ "key": id })).await;
            if stored.as_ref().is_ok_and(|s| s["version"] == snapshot.as_str()) {
                continue;
            }
            let path = format!("/playlists/{id}/items?additional_types=track,episode");
            let Ok(rows) = fetch_rows(&app, &path, &Pick::WithDate, None, 3, |_, _, _| {}).await else { return };
            let _ = app.clone().run("cachePut", json!({ "key": id, "data": { "version": snapshot, "rows": rows } })).await;
        }
        // jak w Spotifast: świeże (do 15 minut) polubione nie wymagają żadnego zapytania
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let stored = app.clone().run("cacheGet", json!({ "key": liked })).await;
        if let Ok(s) = &stored
            && now.saturating_sub(s["at"].as_u64().unwrap_or(0)) < 900
        {
            return;
        }
        let Ok(first) = get_patient(&app, page_url("/me/tracks", 0)).await else { return };
        let version = liked_version(&first);
        if let Ok(s) = &stored
            && s["version"] == version.as_str()
        {
            let _ = app.clone().run("cachePut", json!({ "key": liked, "data": { "version": version, "rows": s["rows"], "at": now } })).await;
            return;
        }
        if let Ok(rows) = fetch_rows(&app, "/me/tracks", &Pick::WithDate, Some(first), 3, |_, _, _| {}).await {
            let _ = app.clone().run("cachePut", json!({ "key": liked, "data": { "version": version, "rows": rows, "at": now } })).await;
        }
    });
}

// ── widoki stron ──

#[derive(Default)]
pub struct Search {
    kind: &'static str,
    ran: String,
    due: Option<Instant>,
    remember_at: Option<Instant>,
    loading: bool,
    error: Option<String>,
    result: Option<Value>,
    items: Vec<Value>,
    offset: usize,
    more: bool,
    busy: bool,
    version: u64,
}

#[derive(Default)]
pub struct Artist {
    head: Option<Value>,
    top: Vec<Value>,
    all: bool,
    following: Option<bool>,
    releases: Vec<Value>,
    offset: usize,
    more: bool,
    busy: bool,
    error: Option<String>,
}

pub enum View {
    None,
    Home,
    Search(Search),
    Liked(TrackList),
    Album { head: Option<Value>, saved: Option<bool>, list: TrackList },
    Playlist { head: Option<Value>, saved: Option<bool>, followers: Option<u64>, list: TrackList },
    Artist(Artist),
    Settings(settings::State),
}

/// Czy obiekt jest w bibliotece (zapisany album, obserwowany wykonawca, zapisana playlista).
fn check_saved(g: &mut Gui, uri: String) {
    let nav = g.nav;
    let path = format!("/me/library/contains?uris={}", super::url_list(std::slice::from_ref(&uri)));
    g.get(path, move |g, r| {
        if g.nav != nav {
            return;
        }
        let on = r.ok().and_then(|v| v[0].as_bool());
        match &mut g.view {
            View::Album { saved, .. } | View::Playlist { saved, .. } => *saved = on,
            View::Artist(a) => a.following = on,
            _ => {}
        }
    });
}

fn set_saved(g: &mut Gui, uri: String, on: bool, kind: Kind) {
    let path = format!("/me/library?uris={}", super::url_list(std::slice::from_ref(&uri)));
    let nav = g.nav;
    match &mut g.view {
        View::Album { saved, .. } | View::Playlist { saved, .. } => *saved = Some(on),
        View::Artist(a) => a.following = Some(on),
        _ => {}
    }
    g.api(if on { "PUT" } else { "DELETE" }, path, None, move |g, r| match r {
        Ok(_) => {
            g.toast(g.t(if on { "Saved to library" } else { "Removed from library" }));
            let sink = g.sink();
            g.rt.spawn(async move {
                tokio::time::sleep(Duration::from_millis(800)).await;
                sink.apply(move |g| library::reload(g, kind));
            });
        }
        Err(e) => {
            if g.nav == nav {
                match &mut g.view {
                    View::Album { saved, .. } | View::Playlist { saved, .. } => *saved = Some(!on),
                    View::Artist(a) => a.following = Some(!on),
                    _ => {}
                }
            }
            g.error(&e);
        }
    });
}

pub fn open(g: &mut Gui) {
    let nav = g.nav;
    match g.page.clone() {
        Page::Home => {
            g.view = View::Home;
            load_home(g);
        }
        Page::Search => {
            let mut s = Search { kind: "all", ..Default::default() };
            if !g.search.trim().is_empty() {
                s.due = Some(Instant::now());
            }
            g.view = View::Search(s);
            load_home(g);
        }
        Page::Liked => {
            let mut list = TrackList::new(Some(library::liked_uri(g)));
            list.date = true;
            g.view = View::Liked(list);
            let key = liked_key(g);
            load_tracks(g, Source { key, path: "/me/tracks".into(), pick: Pick::WithDate, version: Version::Liked });
        }
        Page::Album(id) => {
            let head = g.known.get(&id).filter(|a| a["total_tracks"].is_number()).cloned();
            let mut list = TrackList::new(Some(format!("spotify:album:{id}")));
            list.covers = false;
            list.album = false;
            g.view = View::Album { head: head.clone(), saved: None, list };
            check_saved(g, format!("spotify:album:{id}"));
            let start = move |g: &mut Gui, a: &Value| {
                let album = json!({ "id": a["id"], "name": a["name"], "images": a["images"] });
                let src = Source {
                    key: data::id(a).to_string(),
                    path: format!("/albums/{}/tracks", data::id(a)),
                    pick: Pick::Album(album),
                    version: Version::Known(format!("album{}", a["total_tracks"])),
                };
                load_tracks(g, src);
            };
            match head {
                Some(a) => start(g, &a),
                None => g.get(format!("/albums/{id}"), move |g, r| {
                    if g.nav != nav {
                        return;
                    }
                    match r {
                        Ok(a) => {
                            g.known.insert(data::id(&a).to_string(), a.clone());
                            if let View::Album { head, .. } = &mut g.view {
                                *head = Some(a.clone());
                            }
                            start(g, &a);
                        }
                        Err(e) => {
                            if let View::Album { list, .. } = &mut g.view {
                                list.error = Some(e);
                                list.loaded = true;
                            }
                        }
                    }
                }),
            }
        }
        Page::Playlist(id) => {
            let head = g.known.get(&id).filter(|p| p["owner"].is_object()).cloned();
            let mut list = TrackList::new(Some(format!("spotify:playlist:{id}")));
            list.date = true;
            let me = g.me.as_ref().map(|m| data::id(m).to_string()).unwrap_or_default();
            if head.as_ref().is_some_and(|h| h["owner"]["id"] == me.as_str()) {
                list.own_playlist = Some(id.clone());
            }
            g.view = View::Playlist { head, saved: None, followers: None, list };
            let cached = g.memory.get(&id).cloned();
            let path = format!("/playlists/{id}?{}", super::query(&[("fields", "id,name,uri,snapshot_id,owner(id,display_name),images,followers(total),items(total),collaborative")]));
            g.get(path, move |g, r| {
                if g.nav != nav {
                    return;
                }
                match r {
                    Ok(p) => {
                        let own = p["owner"]["id"] == me.as_str();
                        if !own {
                            check_saved(g, format!("spotify:playlist:{id}"));
                        }
                        if let View::Playlist { head, followers, list, .. } = &mut g.view {
                            *followers = p["followers"]["total"].as_u64().filter(|n| *n > 0);
                            if own {
                                list.own_playlist = Some(id.clone());
                            }
                            *head = Some(p.clone());
                        }
                        let src = Source {
                            key: id.clone(),
                            path: format!("/playlists/{id}/items?additional_types=track,episode"),
                            pick: Pick::WithDate,
                            version: Version::Known(data::str_of(&p, "snapshot_id").to_string()),
                        };
                        load_tracks(g, src);
                    }
                    Err(e) => {
                        if let View::Playlist { list, .. } = &mut g.view {
                            list.error = Some(e);
                            list.loaded = true;
                        }
                    }
                }
            });
            // zapisane wiersze pokazujemy od razu, zanim przyjdzie nagłówek
            if let Some((_, rows)) = cached
                && let Some(list) = g.view.list_mut()
            {
                list.set_rows(rows);
            }
        }
        Page::Artist(id) => {
            g.view = View::Artist(Artist::default());
            let id2 = id.clone();
            g.get(format!("/artists/{id}"), move |g, r| {
                if g.nav != nav {
                    return;
                }
                if let View::Artist(a) = &mut g.view {
                    match r {
                        Ok(head) => {
                            let missing = !head["followers"]["total"].is_number();
                            a.head = Some(head);
                            if missing {
                                // sesja nie podaje obserwujących: bierzemy je z oficjalnego Web API
                                // (adres z `ids`, żeby zapytanie poszło do Web API, a nie przez sesję)
                                g.get(format!("/artists?ids={id2}"), move |g, r| {
                                    if g.nav != nav {
                                        return;
                                    }
                                    let total = r.ok().and_then(|v| v["artists"][0]["followers"]["total"].as_u64());
                                    if let (Some(n), View::Artist(a)) = (total, &mut g.view)
                                        && let Some(head) = a.head.as_mut()
                                    {
                                        head["followers"] = json!({ "total": n });
                                    }
                                });
                            }
                        }
                        Err(e) => a.error = Some(e),
                    }
                }
            });
            g.get(format!("/artists/{id}/top-tracks"), move |g, r| {
                if g.nav != nav {
                    return;
                }
                let top: Vec<Value> = r.ok().and_then(|v| v["tracks"].as_array().cloned()).unwrap_or_default();
                g.remember_meta(&top);
                if let View::Artist(a) = &mut g.view {
                    a.top = top;
                }
            });
            check_saved(g, format!("spotify:artist:{id}"));
            more_releases(g, id);
        }
        Page::Settings => {
            g.view = View::Settings(settings::State::default());
            settings::open(g);
        }
    }
}

fn more_releases(g: &mut Gui, id: String) {
    let nav = g.nav;
    let offset = match &mut g.view {
        View::Artist(a) if !a.busy => {
            a.busy = true;
            a.offset
        }
        _ => return,
    };
    let path = format!("/artists/{id}/albums?{}", super::query(&[("include_groups", "album,single"), ("limit", "10"), ("offset", &offset.to_string())]));
    g.get(path, move |g, r| {
        if g.nav != nav {
            return;
        }
        let View::Artist(a) = &mut g.view else { return };
        a.busy = false;
        match r {
            Ok(page) => {
                let items: Vec<Value> = page["items"].as_array().cloned().unwrap_or_default();
                a.offset += items.len();
                a.more = page["next"].is_string() && !items.is_empty();
                a.releases.extend(items.iter().cloned());
                for x in items {
                    if x["total_tracks"].is_number() {
                        g.known.insert(data::id(&x).to_string(), x);
                    }
                }
            }
            Err(e) => {
                a.more = false;
                g.error(&e);
            }
        }
    });
}

fn load_home(g: &mut Gui) {
    if g.home.loading || g.home.loaded.is_some_and(|t| t.elapsed() < Duration::from_secs(60)) {
        return;
    }
    g.home.loading = true;
    let app = g.app.clone();
    g.spawn(async move {
        let (recent, tracks, artists, history) = tokio::join!(
            get_once(&app, "/me/player/recently-played?limit=50".into()),
            get_once(&app, "/me/top/tracks?limit=10&time_range=short_term".into()),
            get_once(&app, "/me/top/artists?limit=12&time_range=short_term".into()),
            app.clone().run("history", Value::Null),
        );
        Some(Box::new(move |g: &mut Gui| {
            g.home.loading = false;
            g.home.loaded = Some(Instant::now());
            let error = [&recent, &tracks, &artists].iter().find_map(|r| r.as_ref().err().cloned());
            if let Ok(r) = recent {
                let mut seen = std::collections::HashSet::new();
                g.home.recent = r["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|i| &i["track"]["album"])
                    .filter(|a| !data::id(a).is_empty() && seen.insert(data::id(a).to_string()))
                    .cloned()
                    .collect();
                g.home.recent_tracks = r["items"].as_array().into_iter().flatten().map(|i| slim(&i["track"])).collect();
            }
            if let Ok(t) = tracks {
                g.home.top_tracks = t["items"].as_array().into_iter().flatten().map(slim).collect();
            }
            if let Ok(a) = artists {
                g.home.top_artists = a["items"].as_array().cloned().unwrap_or_default();
            }
            if let Ok(h) = history {
                g.home.history = h.as_array().into_iter().flatten().take(20).cloned().collect();
            }
            let rows: Vec<Value> = g.home.top_tracks.iter().chain(&g.home.history).cloned().collect();
            g.remember_meta(&rows);
            if let Some(e) = error {
                g.error(&e);
            }
        }) as super::Apply)
    });
}

pub fn search_changed(g: &mut Gui) {
    if let View::Search(s) = &mut g.view {
        s.due = Some(Instant::now() + Duration::from_millis(120));
        s.remember_at = None;
    }
}

pub fn remember_search(g: &mut Gui) {
    let q = g.search.trim().to_string();
    if q.chars().count() < 2 || g.config.searches.first() == Some(&q) {
        return;
    }
    let lower = q.to_lowercase();
    let mut list = vec![q];
    list.extend(g.config.searches.iter().filter(|x| x.to_lowercase() != lower).cloned());
    list.truncate(10);
    g.save("searches", json!(list));
}

fn run_search(g: &mut Gui) {
    let nav = g.nav;
    let q = g.search.trim().to_string();
    let View::Search(s) = &mut g.view else { return };
    s.version += 1;
    s.due = None;
    s.ran = q.clone();
    s.result = None;
    s.items.clear();
    s.error = None;
    s.more = false;
    s.offset = 0;
    if q.is_empty() {
        s.loading = false;
        return;
    }
    s.loading = true;
    let (version, kind) = (s.version, s.kind);
    let kinds = if kind == "all" { "track,album,artist,playlist" } else { kind };
    // „Wszystko” pokazuje po kilka wyników z każdej grupy, więc mniejszy limit = szybsza odpowiedź
    let limit = if kind == "all" { "6" } else { "10" };
    let path = format!("/search?{}", super::query(&[("q", &q), ("type", kinds), ("limit", limit)]));
    g.get(path, move |g, r| {
        if g.nav != nav {
            return;
        }
        let View::Search(s) = &mut g.view else { return };
        if s.version != version {
            return;
        }
        s.loading = false;
        match r {
            Ok(r) => {
                let tracks: Vec<String> = found(&r, "track").iter().map(|t| data::uri(t).to_string()).collect();
                if kind != "all" {
                    s.items = found(&r, kind);
                    s.offset = 10;
                    s.more = r[format!("{kind}s")]["next"].is_string();
                }
                s.result = Some(r);
                s.remember_at = Some(Instant::now() + Duration::from_millis(2500));
                g.check_likes(tracks);
            }
            Err(e) => s.error = Some(e),
        }
    });
}

fn search_more(g: &mut Gui) {
    let nav = g.nav;
    let View::Search(s) = &mut g.view else { return };
    if s.busy || !s.more {
        return;
    }
    s.busy = true;
    let (version, kind, offset, q) = (s.version, s.kind, s.offset, s.ran.clone());
    let path = format!("/search?{}", super::query(&[("q", &q), ("type", kind), ("limit", "10"), ("offset", &offset.to_string())]));
    g.get(path, move |g, r| {
        if g.nav != nav {
            return;
        }
        let View::Search(s) = &mut g.view else { return };
        if s.version != version {
            return;
        }
        s.busy = false;
        match r {
            Ok(r) => {
                let items = found(&r, kind);
                s.offset += 10;
                s.more = r[format!("{kind}s")]["next"].is_string() && s.offset < 1000;
                let tracks: Vec<String> = items.iter().map(|t| data::uri(t).to_string()).collect();
                s.items.extend(items);
                g.check_likes(tracks);
            }
            Err(e) => {
                s.more = false;
                g.error(&e);
            }
        }
    });
}

fn found(r: &Value, key: &str) -> Vec<Value> {
    r[format!("{key}s")]["items"].as_array().into_iter().flatten().filter(|x| x.is_object()).cloned().collect()
}

pub fn rename_playlist(g: &mut Gui, id: String, name: String) {
    g.api("PUT", format!("/playlists/{id}"), Some(json!({ "name": name })), move |g, r| match r {
        Ok(_) => {
            if let Some(k) = g.known.get_mut(&id) {
                k["name"] = json!(name);
            }
            library::reload(g, Kind::Playlist);
            if g.page == Page::Playlist(id) {
                g.open_page();
            }
        }
        Err(e) => g.error(&e),
    });
}

pub fn delete_playlist(g: &mut Gui, uri: String) {
    let path = format!("/me/library?uris={}", super::url_list(std::slice::from_ref(&uri)));
    g.api("DELETE", path, None, |g, r| match r {
        Ok(_) => {
            g.toast(g.t("Playlist deleted"));
            let sink = g.sink();
            g.rt.spawn(async move {
                tokio::time::sleep(Duration::from_millis(600)).await;
                sink.apply(|g| {
                    library::reload(g, Kind::Playlist);
                    g.go(Page::Home);
                });
            });
        }
        Err(e) => g.error(&e),
    });
}

// ── rysowanie ──

pub fn show(g: &mut Gui, ui: &mut egui::Ui) {
    // wyszukiwanie z opóźnieniem (po ostatnim znaku) i zapamiętanie zapytania
    if let View::Search(s) = &g.view {
        if s.due.is_some_and(|t| t <= Instant::now()) {
            run_search(g);
        } else if let Some(t) = s.due {
            ui.ctx().request_repaint_after(t.saturating_duration_since(Instant::now()));
        }
        if let View::Search(s) = &mut g.view
            && s.remember_at.is_some_and(|t| t <= Instant::now())
        {
            s.remember_at = None;
            remember_search(g);
        }
    }
    let nav = g.nav;
    let mut view = std::mem::replace(&mut g.view, View::None);
    let cover = cover_color(g, &view);
    g.page_cover = cover;
    let mut scroll = egui::ScrollArea::vertical()
        .id_salt(("page", nav))
        .auto_shrink([false, false])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
    let target_id = egui::Id::new("page-sbar-target");
    if let Some(v) = ui.ctx().data_mut(|d| d.remove_temp::<f32>(target_id)) {
        scroll = scroll.vertical_scroll_offset(v);
    }
    if g.scroll_to_top {
        g.scroll_to_top = false;
        scroll = scroll.vertical_scroll_offset(0.0);
    }
    // `.page.show { animation: fade .3s }`: każda nowa strona (też powrót na Home) jasnieje, nie przeskakuje
    let now = ui.input(|i| i.time);
    let fade_key = egui::Id::new("page-fade");
    // (strona, początek animacji, czy treść już się wczytała)
    let (seen_nav, started, ready): (u64, f64, bool) = ui.ctx().data(|d| d.get_temp(fade_key)).unwrap_or((u64::MAX, now, false));
    let (started, ready) = if seen_nav != nav as u64 { (now, false) } else { (started, ready) };
    let fade = widgets::ease(((now - started) / 0.3) as f32);
    // elementy strony wpływają od dołu po kolei (okładka, tytuł, lista…) i kołyszą się jak na wodzie
    const STAGGER: f64 = 0.4;
    const FLY: f64 = 1.0;
    let age = now - started;
    if age < STAGGER + FLY {
        ui.ctx().request_repaint();
    }
    // treść, która dochodzi później (lista utworów, albumy wykonawcy…), dostaje własny wjazd
    let grow_key = egui::Id::new("page-grow");
    let (gnav, seen_h, from_h, grow_at): (u64, f32, f32, f64) =
        ui.ctx().data(|d| d.get_temp(grow_key)).unwrap_or((u64::MAX, 0.0, f32::MAX, 0.0));
    let (seen_h, from_h, grow_at) = if gnav != nav as u64 { (0.0, f32::MAX, 0.0) } else { (seen_h, from_h, grow_at) };
    let growing = from_h < f32::MAX && now - grow_at < STAGGER + FLY;
    if growing {
        ui.ctx().request_repaint();
    }
    // „See more” w środku strony: (czas kliknięcia, wysokość ekranu, od której leci nowa treść)
    let more: Option<(f64, f32)> = ui.ctx().data(|d| d.get_temp(egui::Id::new("more-anim"))).filter(|(at, _): &(f64, f32)| now - at < STAGGER + FLY);
    if more.is_some() {
        ui.ctx().request_repaint();
    }
    let out = scroll.show(ui, |ui| {
        ui.set_opacity(fade);
        let origin = ui.min_rect().top();
        let layer = ui.layer_id();
        let first = ui.ctx().graphics(|gr| gr.get(layer).map_or(0, |l| l.next_idx().0));
        let view_rect = ui.clip_rect();
        // `.page`: odstęp na pasek górny (60 + 12), po bokach 24, na dole 32
        egui::Frame::new().inner_margin(egui::Margin { left: 24, right: 24, top: 72, bottom: 32 }).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            match &mut view {
                View::None => {}
                View::Home => home(g, ui),
                View::Search(s) => search(g, ui, s),
                View::Liked(list) => liked(g, ui, list),
                View::Album { head, saved, list } => album(g, ui, head.as_ref(), *saved, list),
                View::Playlist { head, saved, followers, list } => playlist(g, ui, head.as_ref(), *saved, *followers, list),
                View::Artist(a) => artist(g, ui, a),
                View::Settings(s) => settings::show(g, ui, s),
            }
        });
        if age < STAGGER + FLY || growing || more.is_some() {
            // każdy kształt przesunięty osobno; im niżej leży, tym później rusza
            ui.ctx().graphics_mut(|gr| {
                let Some(list) = gr.get_mut(layer) else { return };
                let last = list.next_idx().0;
                // tła kart: wszystko, co leży w karcie, rusza razem z nią (napis nie zostaje za kartą)
                let boxes: Vec<egui::Rect> = list
                    .all_entries()
                    .skip(first)
                    .map(|c| c.shape.visual_bounding_rect())
                    .filter(|r| r.is_finite() && r.width() >= 60.0 && r.height() >= 60.0 && r.width() < view_rect.width() * 0.6)
                    .collect();
                for i in first..last {
                    list.mutate_shape(egui::layers::ShapeIdx(i), |c| {
                        let r = c.shape.visual_bounding_rect();
                        if !r.is_finite() || !r.intersects(view_rect.expand(60.0)) {
                            return;
                        }
                        let top = boxes.iter().filter(|b| b.contains(r.center())).map(|b| b.top()).fold(r.top(), f32::min);
                        let rel = top - origin;
                        let t = if let Some((at, y0)) = more.filter(|(_, y0)| top >= y0 - 2.0) {
                            let f = ((top - y0) / 600.0).clamp(0.0, 1.0);
                            ((now - at - f64::from(f) * STAGGER) / FLY) as f32
                        } else if growing && rel >= from_h - 2.0 {
                            // nowa część strony: rusza od chwili pojawienia się, kolejne rzędy po kolei
                            let f = ((rel - from_h) / 600.0).clamp(0.0, 1.0);
                            ((now - grow_at - f64::from(f) * STAGGER) / FLY) as f32
                        } else {
                            let y = ((top - view_rect.top()) / view_rect.height().max(1.0)).clamp(0.0, 1.0);
                            ((age - f64::from(y) * STAGGER) / FLY) as f32
                        };
                        let dy = 48.0 * (1.0 - widgets::bounce(t));
                        if dy.abs() > 0.01 {
                            c.shape.transform(egui::emath::TSTransform::from_translation(egui::vec2(0.0, dy)));
                            // własne, małe przycięcie (np. komórka nagłówka tabeli) jedzie razem z kształtem,
                            // inaczej napis wyjeżdża poza nie i znika do końca animacji
                            if c.clip_rect.height() < view_rect.height() - 1.0 {
                                c.clip_rect = c.clip_rect.translate(egui::vec2(0.0, dy));
                            }
                        }
                    });
                }
            });
        }
    });
    g.page_scroll = out.state.offset().y;
    // treść doszła z sieci dopiero po wejściu: wtedy animacja wjazdu rusza od nowa razem z nią
    let filled = out.content_size.y > 520.0;
    let started = if !ready && filled && now - started > 0.12 { now } else { started };
    ui.ctx().data_mut(|d| d.insert_temp(fade_key, (nav as u64, started, ready || filled)));
    let h = out.content_size.y;
    let (seen_h, from_h, grow_at) = if seen_h > 0.0 && h > seen_h + 60.0 && now - started > 0.1 { (h, seen_h, now) } else { (h, from_h, grow_at) };
    ui.ctx().data_mut(|d| d.insert_temp(grow_key, (nav as u64, seen_h, from_h, grow_at)));
    overlay_bar(ui, &g.p, out.inner_rect, out.content_size.y, out.state.offset().y, nav);
    // w trakcie rysowania można było przejść na inną stronę: wtedy stary widok przepada
    if g.nav == nav && matches!(g.view, View::None) {
        g.view = view;
    }
    // reszta zmian (np. „załaduj więcej”) po oddaniu widoku
    if let View::Search(s) = &g.view
        && s.more
        && !s.busy
        && ui.ctx().data(|d| d.get_temp::<bool>(egui::Id::unique("search-more")).unwrap_or(false))
    {
        ui.ctx().data_mut(|d| d.remove::<bool>(egui::Id::unique("search-more")));
        search_more(g);
    }
    if let View::Artist(a) = &g.view
        && a.more
        && !a.busy
        && ui.ctx().data(|d| d.get_temp::<bool>(egui::Id::unique("artist-more")).unwrap_or(false))
    {
        ui.ctx().data_mut(|d| d.remove::<bool>(egui::Id::unique("artist-more")));
        if let Page::Artist(id) = g.page.clone() {
            more_releases(g, id);
        }
    }
}

/// `--cover`: średni kolor okładki strony albumu, playlisty lub wykonawcy.
fn cover_color(g: &mut Gui, view: &View) -> Option<Color32> {
    // tak jak na Home: tło strony bierze kolor z okładki grającego utworu (akcent), a nie z okładki playlisty
    if true {
        let _ = (&g, view);
        return None;
    }
    let images = match view {
        View::Album { head: Some(h), .. } | View::Playlist { head: Some(h), .. } => &h["images"],
        View::Artist(Artist { head: Some(h), .. }) => &h["images"],
        _ => return None,
    };
    let url = data::image_url(images, 64)?;
    g.images.color(&url).map(|c| c.rgb)
}

/// Nagłówek strony: okładka, rodzaj, duży tytuł i opis.
fn hero(g: &mut Gui, ui: &mut egui::Ui, eyebrow: &str, title: &str, cover: Option<String>, round: bool, liked: bool, meta: impl FnOnce(&mut Gui, &mut egui::Ui)) {
    let p = g.p;
    ui.add_space(16.0);
    ui.horizontal(|ui| {
        // płynnie zamiast skoku 160 → 210 px, gdy panel boczny się zwija lub rozwija
        let size = 160.0 + 50.0 * ((ui.available_width() - 720.0) / 160.0).clamp(0.0, 1.0);
        if liked {
            widgets::liked_cover(ui, &p, size);
        } else {
            let glyph = if round { icon::USER } else { icon::DISC };
            widgets::cover(ui, &p, &mut g.images, cover.as_deref(), size, round, glyph);
        }
        ui.add_space(20.0);
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), size), Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| meta(g, ui));
            ui.add_space(6.0);
            let chars = title.chars().count();
            let font = if chars > 28 { 36.0 } else if chars > 16 { 48.0 } else { 64.0 };
            ui.add(egui::Label::new(RichText::new(title).font(FontId::new(font, serif())).color(p.text)).truncate());
            ui.label(RichText::new(eyebrow).color(p.text).size(13.0));
        });
    });
    ui.add_space(20.0);
}

/// Duży przycisk odtwarzania kontekstu, losowanie i dodatkowe przyciski.
fn actions(g: &mut Gui, ui: &mut egui::Ui, uri: &str, filter: Option<&mut TrackList>, extra: impl FnOnce(&mut Gui, &mut egui::Ui)) {
    let p = g.p;
    ui.horizontal(|ui| {
        let this = g.now.context.as_deref() == Some(uri) || (uri.ends_with(":collection") && g.now.context.as_deref().is_some_and(|c| c.ends_with(":collection")));
        let playing = this && (g.now.playing || g.now.loading);
        if widgets::play_button_busy(ui, &p, playing, g.now.loading && this, 54.0, g.t("Play")).clicked() {
            if this { g.toggle() } else { g.play_context(uri, None) }
        }
        ui.add_space(8.0);
        if widgets::icon_button(ui, &p, icon::SHUFFLE, 20.0, g.now.shuffle, g.t("Shuffle")).clicked() {
            g.toggle_shuffle();
        }
        extra(g, ui);
        if let Some(list) = filter {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let before = list.filter.clone();
                widgets::search_field(ui, &p, &mut list.filter, g.t("Filter"), 220.0, "list-filter");
                if list.filter != before {
                    list.dirty = true;
                }
            });
        }
    });
    ui.add_space(14.0);
}

fn heart_button(g: &mut Gui, ui: &mut egui::Ui, saved: Option<bool>) -> bool {
    let Some(on) = saved else { return false };
    let p = g.p;
    let tip = g.t(if on { "Remove from library" } else { "Save to library" });
    widgets::icon_button(ui, &p, if on { icon::HEART_FILL } else { icon::HEART }, 20.0, on, tip).clicked()
}

fn list_body(g: &mut Gui, ui: &mut egui::Ui, list: &mut TrackList, empty: &str) {
    let p = g.p;
    if let Some((done, total)) = list.progress
        && total > 50
    {
        ui.horizontal(|ui| {
            ui.label(widgets::muted(&p, format!("{} {} / {}", g.t("Loading songs"), done.min(total), total)));
        });
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 4.0), Sense::hover());
        ui.painter().rect_filled(rect, CornerRadius::same(2), p.card2);
        let fill = Rect::from_min_size(rect.min, egui::vec2(rect.width() * done as f32 / total.max(1) as f32, 4.0));
        ui.painter().rect_filled(fill, CornerRadius::same(2), p.accent);
        ui.add_space(10.0);
    }
    if let Some(e) = &list.error {
        let text = if e.starts_with("403") {
            g.t("Spotify does not share the songs of other people’s playlists with apps in development mode. You can still play it.").to_string()
        } else {
            g.lang.error(e)
        };
        widgets::empty(ui, &p, &text);
        return;
    }
    if list.rows.is_empty() {
        if list.loaded {
            widgets::empty(ui, &p, empty);
        } else {
            widgets::skeleton(ui, &p, 6);
        }
        return;
    }
    table(g, ui, list);
}

fn liked(g: &mut Gui, ui: &mut egui::Ui, list: &mut TrackList) {
    let me = g.me.clone().unwrap_or_default();
    let owner = data::str_of(&me, "display_name").to_string();
    let total = if list.loaded { summary(g, list) } else { "…".into() };
    let p = g.p;
    hero(g, ui, g.t("Playlist"), g.t("Liked Songs"), None, false, true, |_, ui| {
        ui.label(widgets::strong(&p, owner));
        ui.label(widgets::muted(&p, format!("•  {total}")));
    });
    let uri = library::liked_uri(g);
    actions(g, ui, &uri, Some(list), |_, _| {});
    list_body(g, ui, list, g.t("You have no liked songs yet."));
}

fn album(g: &mut Gui, ui: &mut egui::Ui, head: Option<&Value>, saved: Option<bool>, list: &mut TrackList) {
    let Some(a) = head.cloned() else {
        if let Some(e) = &list.error {
            let text = g.lang.error(e);
            widgets::empty(ui, &g.p.clone(), &text);
        } else {
            widgets::skeleton(ui, &g.p.clone(), 8);
        }
        return;
    };
    let p = g.p;
    let year = data::str_of(&a, "release_date").chars().take(4).collect::<String>();
    let total = if list.loaded && !list.rows.is_empty() { summary(g, list) } else { g.lang.f("{0} songs", &[&a["total_tracks"]]) };
    let eyebrow = g.t(if a["album_type"] == "single" { "Single" } else { "Album" });
    hero(g, ui, eyebrow, data::name(&a), data::image_url(&a["images"], 640), false, false, |g, ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        if let Some(list) = a["artists"].as_array() {
            for (i, artist) in list.iter().enumerate() {
                if i > 0 {
                    ui.label(widgets::strong(&p, ", "));
                }
                let r = ui.add(egui::Label::new(widgets::strong(&p, data::name(artist))).sense(Sense::click()));
                widgets::hand(&r);
                if r.clicked() && !data::id(artist).is_empty() {
                    g.go(Page::Artist(data::id(artist).to_string()));
                }
            }
        }
        ui.label(widgets::muted(&p, format!("  •  {year}  •  {total}")));
    });
    let uri = data::uri(&a).to_string();
    actions(g, ui, &uri, Some(list), |g, ui| {
        if heart_button(g, ui, saved) {
            set_saved(g, uri.clone(), !saved.unwrap_or(false), Kind::Album);
        }
        more_menu(g, ui, &uri, None);
    });
    list_body(g, ui, list, g.t("Nothing here."));
}

fn more_menu(g: &mut Gui, ui: &mut egui::Ui, uri: &str, own: Option<(String, String)>) {
    let p = g.p;
    let r = widgets::icon_button(ui, &p, icon::MORE, 18.0, false, g.t("More"));
    egui::Popup::menu(&r).show(|ui| { super::theme::menu_look(ui);
        ui.set_min_width(200.0);
        if ui.button(g.t("Play")).clicked() {
            g.play_context(uri, None);
        }
        if uri.starts_with("spotify:playlist:") && ui.button(g.t("Pin or unpin in library")).clicked() {
            library::toggle_pin(g, uri);
        }
        if let Some((id, name)) = &own {
            if ui.button(g.t("Edit details")).clicked() {
                g.dialog = Some(super::Dialog::EditPlaylist { id: id.clone(), name: name.clone() });
            }
            if ui.button(g.t("Delete playlist")).clicked() {
                g.dialog = Some(super::Dialog::DeletePlaylist { id: id.clone(), uri: uri.to_string(), name: name.clone() });
            }
        }
        if ui.button(g.t("Copy link")).clicked() {
            copy_link(g, uri);
        }
        if ui.button(g.t("Refresh")).clicked() {
            if let Some((_, id)) = data::split_uri(uri) {
                g.memory.remove(id);
            }
            g.open_page();
        }
    });
}

fn playlist(g: &mut Gui, ui: &mut egui::Ui, head: Option<&Value>, saved: Option<bool>, followers: Option<u64>, list: &mut TrackList) {
    let Some(pl) = head.cloned() else {
        let p = g.p;
        if let Some(e) = &list.error {
            let text = g.lang.error(e);
            widgets::empty(ui, &p, &text);
        } else {
            widgets::skeleton(ui, &p, 8);
        }
        return;
    };
    let p = g.p;
    let owner = data::str_of(&pl["owner"], "display_name").to_string();
    let count = pl["items"]["total"].as_u64().or(pl["tracks"]["total"].as_u64());
    let total = if list.loaded && !list.rows.is_empty() {
        summary(g, list)
    } else {
        count.map(|c| g.lang.f("{0} songs", &[&c])).unwrap_or_default()
    };
    let saves = followers.map(|n| g.lang.f("Saves: {0}", &[&g.lang.number(n)]));
    hero(g, ui, g.t("Playlist"), data::name(&pl), data::image_url(&pl["images"], 640), false, false, |_, ui| {
        ui.label(widgets::strong(&p, owner));
        if let Some(s) = saves {
            ui.label(widgets::muted(&p, format!("•  {s}")));
        }
        ui.label(widgets::muted(&p, format!("•  {total}")));
    });
    let uri = data::uri(&pl).to_string();
    let uri = if uri.is_empty() { format!("spotify:playlist:{}", data::id(&pl)) } else { uri };
    let own = list.own_playlist.clone().map(|id| (id, data::name(&pl).to_string()));
    actions(g, ui, &uri, Some(list), |g, ui| {
        if own.is_none() && heart_button(g, ui, saved) {
            set_saved(g, uri.clone(), !saved.unwrap_or(false), Kind::Playlist);
        }
        more_menu(g, ui, &uri, own.clone());
    });
    list_body(g, ui, list, g.t("This playlist is empty."));
}

fn artist(g: &mut Gui, ui: &mut egui::Ui, a: &mut Artist) {
    let p = g.p;
    let Some(head) = a.head.clone() else {
        if let Some(e) = &a.error {
            let text = g.lang.error(e);
            widgets::empty(ui, &p, &text);
        } else {
            widgets::skeleton(ui, &p, 6);
        }
        return;
    };
    // słuchacze miesięczni i obserwujący obok siebie (jeśli są oba)
    let mut fans_parts = Vec::new();
    if let Some(n) = head["monthly_listeners"].as_u64() {
        fans_parts.push(g.lang.f("{0} monthly listeners", &[&g.lang.number(n)]));
    }
    if let Some(n) = head["followers"]["total"].as_u64() {
        fans_parts.push(g.lang.f("{0} followers", &[&g.lang.number(n)]));
    }
    let fans = fans_parts.join("  •  ");
    hero(g, ui, g.t("Artist"), data::name(&head), data::image_url(&head["images"], 640), true, false, |_, ui| {
        ui.label(widgets::muted(&p, fans));
    });
    let uri = data::uri(&head).to_string();
    let following = a.following;
    actions(g, ui, &uri, None, |g, ui| {
        if let Some(on) = following {
            ui.add_space(6.0);
            if widgets::button(ui, &p, g.t(if on { "Following" } else { "Follow" }), false).clicked() {
                set_saved(g, uri.clone(), !on, Kind::Artist);
            }
        }
    });
    if !a.top.is_empty() {
        widgets::section(ui, &p, g.t("Popular"));
        // „See more”: nowe wiersze (i to, co pod nimi) wpływają od dołu tą samą „wodną” animacją co treść strony
        // rozwijanie jak akordeon: tabela płynnie rośnie (albo maleje), nowe wiersze odsłania dolna krawędź,
        // a to, co pod nią, zjeżdża razem z nią
        let k = ui.ctx().animate_bool_with_time_and_easing(ui.id().with("top-all"), a.all, 0.45, widgets::ease).clamp(0.0, 1.0);
        let n = if a.all || k > 0.0 { 10 } else { 5 };
        let shown: Vec<Value> = a.top.iter().take(n).cloned().collect();
        let shown_has_plays = shown.iter().any(|t| t["playcount"].is_number());
        let height_of = |rows: usize| 2.0 + 38.0 + HEAD_GAP + rows as f32 * ROW;
        let (short, full) = (height_of(a.top.len().min(5)), height_of(shown.len()));
        let mut list = TrackList::simple(shown);
        list.album = false;
        list.plays = shown_has_plays;
        if k > 0.0 && k < 1.0 {
            let h = short + (full - short) * k;
            let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), Sense::hover());
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(rect.min, egui::vec2(rect.width(), full))));
            let mut clip = ui.clip_rect();
            clip.max.y = clip.max.y.min(rect.bottom());
            child.set_clip_rect(clip);
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("table-bg-h"), h));
            table(g, &mut child, &mut list);
            ui.ctx().request_repaint();
        } else {
            table(g, ui, &mut list);
        }
        if a.top.len() > 5 {
            ui.add_space(6.0);
            let more = widgets::button(ui, &p, g.t(if a.all { "Show less" } else { "See more" }), false);
            if more.clicked() {
                a.all = !a.all;
            }
        }
    }
    widgets::section(ui, &p, g.t("Releases"));
    let releases = a.releases.clone();
    grid(g, ui, "album", &releases);
    if a.busy {
        widgets::spinner(ui, &p, 24.0);
    } else if a.more {
        let r = widgets::button(ui, &p, g.t("Load more"), false);
        if r.clicked() || ui.is_rect_visible(r.rect) {
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("artist-more"), true));
        }
    }
}

fn greeting(g: &Gui) -> String {
    let hour = chrono_hour();
    let hello = g.t(if (5..18).contains(&hour) { "Good morning" } else { "Good evening" });
    match g.me.as_ref().map(|m| data::str_of(m, "display_name")).filter(|n| !n.is_empty()) {
        Some(name) => format!("{hello}, {name}"),
        None => hello.to_string(),
    }
}

/// Godzina czasu lokalnego (bez dodatkowej biblioteki: przez Windows).
fn chrono_hour() -> u32 {
    #[cfg(windows)]
    unsafe {
        let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
        u32::from(t.wHour)
    }
    // Linux: godzina lokalna z polecenia `date` (bez dodatkowej biblioteki)
    #[cfg(not(windows))]
    {
        std::process::Command::new("date")
            .arg("+%H")
            .output()
            .ok()
            .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok())
            .unwrap_or(12)
    }
}

fn home(g: &mut Gui, ui: &mut egui::Ui) {
    let p = g.p;
    // `.greet`: znak 34 px, odstęp 14, h1 32 px (wiersz 36,8); `.lead` 15 px, 6 px niżej
    let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 36.8), Sense::hover());
    let title = widgets::elided(ui, &greeting(g), FontId::new(32.0, serif()), p.text, row.width());
    ui.painter().galley(egui::pos2(row.left(), row.center().y - title.size().y / 2.0), title, p.text);
    ui.add_space(6.0);
    widgets::text_line(ui, g.t("What shall we listen to today?"), FontId::proportional(15.0), p.muted, 22.5);
    if g.home.loaded.is_none() {
        ui.add_space(16.0);
        widgets::skeleton(ui, &p, 5);
        return;
    }
    let home = g.home.clone();
    if !home.recent.is_empty() {
        widgets::section(ui, &p, g.t("Recently played"));
        grid(g, ui, "album", &home.recent[..home.recent.len().min(12)]);
    }
    let playlists: Vec<Value> = g.lib.playlists().iter().take(12).cloned().collect();
    if !playlists.is_empty() {
        widgets::section(ui, &p, g.t("Your playlists"));
        grid(g, ui, "playlist", &playlists);
    }
    if !home.top_artists.is_empty() {
        widgets::section(ui, &p, g.t("Top artists"));
        grid(g, ui, "artist", &home.top_artists);
    }
    if !home.top_tracks.is_empty() {
        widgets::section(ui, &p, g.t("Most played this month"));
        table(g, ui, &mut TrackList::simple(home.top_tracks.clone()));
    }
    if !home.history.is_empty() {
        widgets::section(ui, &p, g.t("Played on this computer"));
        table(g, ui, &mut TrackList::simple(home.history.clone()));
    }
}

fn search(g: &mut Gui, ui: &mut egui::Ui, s: &mut Search) {
    let p = g.p;
    let q = g.search.trim().to_string();
    ui.add_space(10.0);
    if q.is_empty() {
        suggestions(g, ui);
        return;
    }
    let types = [("all", g.t("All")), ("track", g.t("Songs")), ("album", g.t("Albums")), ("artist", g.t("Artists")), ("playlist", g.t("Playlists"))];
    let options: Vec<(&'static str, String)> = types.iter().map(|(k, l)| (*k, l.to_string())).collect();
    if let Some(kind) = widgets::segmented(ui, &p, &options, &s.kind) {
        s.kind = kind;
        s.due = Some(Instant::now());
    }
    ui.add_space(16.0);
    if let Some(e) = &s.error {
        let text = g.lang.error(e);
        widgets::empty(ui, &p, &text);
        return;
    }
    let Some(r) = s.result.clone() else {
        widgets::skeleton(ui, &p, 6);
        return;
    };
    if s.kind == "all" {
        let lower = q.to_lowercase();
        let pool: Vec<(&str, Value)> =
            ["artist", "album", "playlist", "track"].iter().flat_map(|k| found(&r, k).into_iter().map(move |x| (*k, x))).collect();
        if pool.is_empty() {
            widgets::empty(ui, &p, g.t("No results."));
            return;
        }
        let best = pool
            .iter()
            .find(|(_, x)| data::name(x).to_lowercase() == lower)
            .or_else(|| pool.iter().find(|(k, _)| *k == "track"))
            .or_else(|| pool.iter().find(|(k, _)| *k == "artist"))
            .or(pool.first())
            .cloned();
        let songs = found(&r, "track");
        ui.horizontal_top(|ui| {
            let half = (ui.available_width() - 24.0) * 0.4;
            ui.allocate_ui_with_layout(egui::vec2(half.max(260.0), 280.0), Layout::top_down(Align::Min), |ui| {
                widgets::section(ui, &p, g.t("Top result"));
                if let Some((kind, x)) = &best {
                    top_card(g, ui, kind, x);
                }
            });
            ui.add_space(24.0);
            ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 280.0), Layout::top_down(Align::Min), |ui| {
                widgets::section(ui, &p, g.t("Songs"));
                let mut list = TrackList::simple(songs.iter().take(4).cloned().collect());
                list.album = false;
                list.numbers = false;
                table(g, ui, &mut list);
            });
        });
        for (key, label) in &types[2..] {
            let items = found(&r, key);
            if !items.is_empty() {
                widgets::section(ui, &p, label);
                grid(g, ui, key, &items[..items.len().min(6)]);
            }
        }
        return;
    }
    if s.items.is_empty() {
        widgets::empty(ui, &p, g.t("No results."));
        return;
    }
    if s.kind == "track" {
        table(g, ui, &mut TrackList::simple(s.items.clone()));
    } else {
        let items = s.items.clone();
        grid(g, ui, s.kind, &items);
    }
    if s.busy {
        widgets::spinner(ui, &p, 24.0);
    } else if s.more {
        let r = widgets::button(ui, &p, g.t("Load more"), false);
        if r.clicked() || ui.is_rect_visible(r.rect) {
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("search-more"), true));
        }
    }
}

fn top_card(g: &mut Gui, ui: &mut egui::Ui, kind: &str, x: &Value) {
    let p = g.p;
    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 220.0), Sense::click());
    ui.painter().rect_filled(rect, CornerRadius::same(20), if r.hovered() { p.card2 } else { p.card });
    let art = Rect::from_min_size(rect.min + egui::vec2(20.0, 20.0), egui::vec2(96.0, 96.0));
    let round = kind == "artist";
    widgets::paint_cover(ui, &p, &mut g.images, data::cover(x, 300).as_deref(), art, round, if round { icon::USER } else { icon::DISC });
    let painter = ui.painter().with_clip_rect(rect.shrink(16.0));
    painter.text(egui::pos2(rect.left() + 20.0, art.bottom() + 30.0), Align2::LEFT_CENTER, data::name(x), FontId::new(28.0, bold()), p.text);
    let label = g.t(match kind {
        "track" => "Song",
        "album" => "Album",
        "artist" => "Artist",
        _ => "Playlist",
    });
    let sub = match kind {
        "track" | "album" => data::artists(x),
        "playlist" => data::str_of(&x["owner"], "display_name").to_string(),
        _ => String::new(),
    };
    let line = if sub.is_empty() { label.to_string() } else { format!("{label} • {sub}") };
    painter.text(egui::pos2(rect.left() + 20.0, art.bottom() + 62.0), Align2::LEFT_CENTER, line, FontId::proportional(13.5), p.muted);
    if r.hovered() {
        let center = rect.right_bottom() - egui::vec2(44.0, 44.0);
        ui.painter().circle_filled(center, 26.0, p.accent);
        super::theme::paint(ui.painter(), center, 18.0, icon::PLAY, p.on_accent);
    }
    widgets::hand(&r);
    if r.clicked() {
        remember_search(g);
        if kind == "track" {
            g.play_tracks(vec![data::uri(x).to_string()], Some(slim(x)));
        } else {
            open_item(g, kind, x);
        }
    }
}

fn suggestions(g: &mut Gui, ui: &mut egui::Ui) {
    let p = g.p;
    let recents = g.config.searches.clone();
    if !recents.is_empty() {
        ui.horizontal(|ui| {
            widgets::section(ui, &p, g.t("Recent searches"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::button(ui, &p, g.t("Clear"), false).clicked() {
                    g.save("searches", json!([]));
                }
            });
        });
        ui.horizontal_wrapped(|ui| {
            for q in &recents {
                let r = widgets::icon_text_button(ui, &p, icon::CLOCK, q, false);
                if r.clicked() {
                    g.search = q.clone();
                    search_changed(g);
                    if let View::None = g.view {}
                }
                r.context_menu(|ui| { super::theme::menu_look(ui);
                    if ui.button(g.t("Remove")).clicked() {
                        let rest: Vec<&String> = recents.iter().filter(|x| *x != q).collect();
                        g.save("searches", json!(rest));
                    }
                });
            }
        });
    }
    if g.home.loaded.is_none() {
        widgets::skeleton(ui, &p, 4);
        return;
    }
    let home = g.home.clone();
    if !home.top_artists.is_empty() {
        widgets::section(ui, &p, g.t("Suggested for you"));
        grid(g, ui, "artist", &home.top_artists[..home.top_artists.len().min(6)]);
    }
    if !home.recent.is_empty() {
        widgets::section(ui, &p, g.t("Recently played"));
        grid(g, ui, "album", &home.recent[..home.recent.len().min(6)]);
    }
    if !home.top_tracks.is_empty() {
        widgets::section(ui, &p, g.t("Most played this month"));
        table(g, ui, &mut TrackList::simple(home.top_tracks.clone()));
    }
}

fn open_item(g: &mut Gui, kind: &str, x: &Value) {
    let id = data::id(x).to_string();
    if id.is_empty() {
        return;
    }
    if (kind == "album" && x["total_tracks"].is_number()) || (kind == "playlist" && x["owner"].is_object()) {
        g.known.insert(id.clone(), x.clone());
    }
    g.go(match kind {
        "album" => Page::Album(id),
        "artist" => Page::Artist(id),
        _ => Page::Playlist(id),
    });
}

/// `.grid`: kolumny co najmniej 160 px, odstęp 14 px.
fn grid(g: &mut Gui, ui: &mut egui::Ui, kind: &str, items: &[Value]) {
    let width = ui.available_width();
    let gap = 14.0;
    // liczba kolumn wg szerokości po zakończeniu animacji paneli: karty płynnie się zmieniają, bez skoków
    let delta: f32 = ui.ctx().data(|d| d.get_temp(egui::Id::new("layout-delta"))).unwrap_or(0.0);
    // układ liczony z bieżącej szerokości: karty zawsze idą równo z animacją paneli (bez opóźnienia)
    // liczba kolumn wg szerokości docelowej, więc rozmiar kart rośnie albo maleje monotonicznie
    let settled = (width + delta).max(160.0);
    let cols = ((settled + gap) / (160.0 + gap)).floor().max(1.0) as usize;
    // rozmiar z szerokości docelowej: w trakcie animacji panelu karty nie zmieniają wielkości,
    // tylko są odsłaniane albo zasłaniane (przycina je krawędź panelu)
    let size = (settled - gap * (cols as f32 - 1.0)) / cols as f32;
    // karty mają własne położenie i rozmiar, które płynnie dochodzą do układu docelowego,
    // więc przy zmianie liczby kolumn nic nie przeskakuje
    let rows = items.len().div_ceil(cols);
    let card_h = size + 49.75;
    let target_h = if rows == 0 { 0.0 } else { rows as f32 * card_h + (rows as f32 - 1.0) * gap };
    let base = ui.id().with(("grid", kind, items.len()));
    // sama zmiana szerokości (animacja panelu) przesuwa karty równo z układem; sprężyna tylko przy zmianie liczby kolumn
    let cols_id = base.with("cols");
    let prev_cols: Option<usize> = ui.ctx().data(|d| d.get_temp(cols_id));
    let same = prev_cols == Some(cols);
    ui.ctx().data_mut(|d| d.insert_temp(cols_id, cols));
    // układ docelowy podąża za szerokością od razu; płynnie znika tylko różnica po zmianie liczby kolumn
    let ctx = ui.ctx().clone();
    let settle = |id: egui::Id, goal: [f32; 3]| -> [f32; 3] {
        let now = ctx.input(|i| i.time);
        let (last, off, t0): ([f32; 3], [f32; 3], f64) = ctx.data(|d| d.get_temp(id)).unwrap_or((goal, [0.0; 3], now - 10.0));
        let (off, t0) = if same { (off, t0) } else { (std::array::from_fn(|i| last[i] - goal[i]), now) };
        let k = (((now - t0) / 0.3) as f32).clamp(0.0, 1.0);
        let e = k * k * (3.0 - 2.0 * k);
        let cur: [f32; 3] = std::array::from_fn(|i| goal[i] + off[i] * (1.0 - e));
        ctx.data_mut(|d| d.insert_temp(id, (cur, off, t0)));
        if k < 1.0 {
            ctx.request_repaint();
        }
        cur
    };
    let [height, _, _] = settle(base.with("h"), [target_h, 0.0, 0.0]);
    let (area, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
    for (i, x) in items.iter().enumerate() {
        let (row, col) = (i / cols, i % cols);
        let goal = [col as f32 * (size + gap), row as f32 * (card_h + gap), size];
        let [dx, dy, s] = settle(base.with(i), goal);
        let slot = Rect::from_min_size(area.min + egui::vec2(dx, dy), egui::vec2(s, s + 49.75));
        if !ui.is_rect_visible(slot.expand(8.0)) {
            continue;
        }
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt(("grid-card", i)).max_rect(slot));
        // przy chowaniu panelu karty od razu pokazują się w docelowym układzie (jak przy wysuwaniu), a nie
        // czekają, aż krawędź panelu je odsłoni
        let mut clip = ui.clip_rect();
        clip.max.x += delta.max(0.0);
        child.set_clip_rect(clip);
        card(g, &mut child, kind, x, s);
    }
}
/// `.card`: ramka 1 px, odstęp 12, okładka z rogami 9 px, nazwa 500 i podpis 12,5 px.
/// Po najechaniu unosi się o 2 px, dostaje cień i okrągły przycisk odtwarzania.
fn card(g: &mut Gui, ui: &mut egui::Ui, kind: &str, x: &Value, width: f32) {
    let p = g.p;
    let art = width - 26.0;
    let (slot, r) = ui.allocate_exact_size(egui::vec2(width, art + 26.0 + 10.0 + 21.0 + 18.75), Sense::click());
    if !ui.is_rect_visible(slot.expand(8.0)) {
        return;
    }
    // przycisk play leży nad kartą, więc po najechaniu na niego karta przestaje być „hovered”
    // i przycisk migał; liczymy też wskaźnik nad polem przycisku
    let play_area = Rect::from_center_size(egui::pos2(slot.right() - 18.0 - 21.0, slot.bottom() - 62.0 - 21.0), egui::vec2(42.0, 42.0));
    let hovered = r.hovered() || (ui.rect_contains_pointer(play_area) && ui.ctx().input(|i| i.pointer.has_pointer()) && ui.is_enabled());
    // Material 3 Expressive: karta bez ramki i cienia; po najechaniu jaśnieje (warstwa stanu),
    // a okładka sprężyście zaokrągla rogi mocniej (zmiana kształtu zamiast unoszenia)
    let lift = ui.ctx().animate_bool_with_time_and_easing(r.id.with("lift"), hovered, 0.5, widgets::spring);
    let press = widgets::press_k(ui, r.id, r.is_pointer_button_down_on());
    let rect = slot;
    let shape = CornerRadius::same(super::theme::radius::XL);
    ui.painter().rect_filled(rect, shape, p.card);
    if lift > 0.001 {
        ui.painter().rect_filled(rect, shape, p.text.gamma_multiply(0.06 * lift.clamp(0.0, 1.0)));
    }
    let round = kind == "artist";
    let inset = 13.0 + 3.0 * press.min(1.0);
    let cover = Rect::from_min_size(rect.min + egui::vec2(inset, inset), egui::vec2(art - 2.0 * (inset - 13.0), art - 2.0 * (inset - 13.0)));
    let url = data::image_url(&x["images"], 300);
    let corner = 14.0 + 10.0 * lift;
    widgets::paint_art(ui, &p, &mut g.images, url.as_deref(), cover, corner, round, if round { icon::USER } else { icon::DISC });
    let cover = Rect::from_min_size(rect.min + egui::vec2(13.0, 13.0), egui::vec2(art, art));
    let name = widgets::elided(ui, data::name(x), FontId::new(14.0, super::theme::medium()), p.text, art);
    ui.painter().galley(egui::pos2(cover.left(), cover.bottom() + 10.0 + 10.5 - name.size().y / 2.0), name, p.text);
    let sub = match kind {
        "album" => data::artists(x),
        "artist" => g.t("Artist").to_string(),
        _ => {
            let owner = data::str_of(&x["owner"], "display_name");
            if owner.is_empty() { g.t("Playlist").to_string() } else { owner.to_string() }
        }
    };
    let sub = widgets::elided(ui, &sub, FontId::proportional(12.5), p.muted, art);
    ui.painter().galley(egui::pos2(cover.left(), cover.bottom() + 31.0 + 9.4 - sub.size().y / 2.0), sub, p.muted);
    // `.go`: 38 px, 18 px od prawej i 62 px od dołu karty; wjeżdża z 6 px niżej
    let mut play_clicked = false;
    // przycisk odtwarzania jak FAB Material 3: zaokrąglony kwadrat, który wyskakuje sprężyście,
    // a po najechaniu na niego zmienia się w koło
    let show = ui.ctx().animate_bool_with_time_and_easing(r.id.with("go"), hovered, 0.45, widgets::spring_fast);
    if show > 0.01 {
        let center = egui::pos2(rect.right() - 18.0 - 21.0, rect.bottom() - 62.0 - 21.0 + 8.0 * (1.0 - show));
        let area = Rect::from_center_size(center, egui::vec2(42.0, 42.0));
        let b = ui.interact(area, r.id.with("play"), Sense::click());
        let round_k = ui.ctx().animate_bool_with_time_and_easing(b.id.with("round"), b.hovered(), 0.4, widgets::spring);
        let bp = widgets::press_k(ui, b.id, b.is_pointer_button_down_on());
        let a = show.min(1.0);
        let shape = Rect::from_center_size(center, egui::vec2(42.0, 42.0) * (0.6 + 0.4 * show) * (1.0 - 0.08 * bp));
        let radius = (14.0 + 7.0 * round_k - 6.0 * bp).clamp(4.0, 21.0) * shape.width() / 42.0;
        let shadow = egui::Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha((70.0 * a) as u8) };
        ui.painter().add(shadow.as_shape(shape.shrink(3.0), CornerRadius::same(radius as u8)));
        ui.painter().rect_filled(shape, CornerRadius::same(radius as u8), p.accent.gamma_multiply(a));
        super::theme::paint(ui.painter(), center + egui::vec2(1.0, 0.0), 18.0 * shape.width() / 42.0, icon::PLAY, p.on_accent.gamma_multiply(a));
        if b.clicked() {
            play_clicked = true;
            g.play_context(data::uri(x), None);
        }
    }    widgets::hand(&r);
    if r.clicked() && !play_clicked {
        if g.page == Page::Search {
            remember_search(g);
        }
        open_item(g, kind, x);
    }
    let uri = data::uri(x).to_string();
    r.context_menu(|ui| { super::theme::menu_look(ui);
        if ui.button(g.t("Play")).clicked() {
            g.play_context(&uri, None);
        }
        if ui.button(g.t("Copy link")).clicked() {
            copy_link(g, &uri);
        }
    });
}


/// `overlayBar`: pływający uchwyt 6 px bez tła; widać go przy przewijaniu i gdy kursor jest przy prawej krawędzi.
fn overlay_bar(ui: &mut egui::Ui, p: &super::theme::Palette, view: egui::Rect, content: f32, offset: f32, salt: impl std::hash::Hash + std::fmt::Debug) {
    let range = content - view.height();
    if range <= 1.0 {
        return;
    }
    let id = egui::Id::new(("sbar", salt));
    let now = ui.input(|i| i.time);
    let last: (f32, f64) = ui.ctx().data(|d| d.get_temp(id)).unwrap_or((offset, -10.0));
    let moved = (last.0 - offset).abs() > 0.01;
    let seen = if moved { now } else { last.1 };
    ui.ctx().data_mut(|d| d.insert_temp(id, (offset, seen)));
    let inset = 60.0;
    let track = view.height() - inset - 8.0;
    let size = (track * view.height() / content).max(28.0);
    let travel = (track - size).max(1.0);
    let top = view.top() + inset + 4.0 + travel * (offset / range).clamp(0.0, 1.0);
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let near = pointer.is_some_and(|q| q.x > view.right() - 18.0 && q.x <= view.right() && q.y > view.top() && q.y < view.bottom());
    let hit = egui::Rect::from_min_size(egui::pos2(view.right() - 18.0, top), egui::vec2(18.0, size));
    let response = ui.interact(hit, id.with("drag"), egui::Sense::drag());
    let active = now - seen < 0.9 || near || response.dragged();
    if now - seen < 0.9 {
        ui.ctx().request_repaint();
    }
    let shown = ui.ctx().animate_bool_with_time(id.with("v"), active, 0.35);
    let hot = ui.ctx().animate_bool_with_time(id.with("h"), response.hovered() || response.dragged(), 0.15);
    if response.dragged() {
        let v = (offset + response.drag_delta().y * range / travel).clamp(0.0, range);
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("page-sbar-target"), v));
        ui.ctx().request_repaint();
    }
    if shown > 0.0 {
        let w = 6.0 + 2.0 * hot;
        let x = view.right() - 6.0 + hot;
        let rect = egui::Rect::from_min_size(egui::pos2(x - w, top), egui::vec2(w, size));
        let alpha = (0.32 + 0.28 * hot) * shown;
        ui.painter().rect_filled(rect, egui::CornerRadius::same(6), p.text.gamma_multiply(alpha));
    }
}
