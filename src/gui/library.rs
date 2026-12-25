//! Biblioteka w panelu bocznym: playlisty, albumy i wykonawcy, z przypinaniem i własną kolejnością.

use super::data;
use super::theme::{self, icon, medium, serif_medium};
use super::{Gui, Page, widgets};
use crate::app::App;
use eframe::egui::{self, Align2, CornerRadius, FontId, Rect, Sense, Stroke};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    Playlist,
    Album,
    Artist,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Kind::Playlist => "Playlists",
            Kind::Album => "Albums",
            Kind::Artist => "Artists",
        }
    }

    fn one(self) -> &'static str {
        match self {
            Kind::Playlist => "Playlist",
            Kind::Album => "Album",
            Kind::Artist => "Artist",
        }
    }
}

const SORTS: [(&str, &str); 4] =
    [("custom", "Custom order"), ("recent", "Spotify default"), ("name", "Alphabetical"), ("creator", "By creator")];

pub struct Library {
    pub kind: Kind,
    pub items: HashMap<Kind, Vec<Value>>,
    loading: HashSet<Kind>,
    pub mine: bool,
    pub query: String,
    searching: bool,
    focus: bool,
    dragged: Option<String>,
    /// Gdzie (od góry wiersza) złapano przeciąganą pozycję.
    grab: f32,
    /// Narysowane położenie każdego wiersza (od góry listy): wiersze dojeżdżają na nowe miejsca.
    pos: HashMap<String, f32>,
    /// Zmiana widoku listy kasuje `pos`, żeby nic nie leciało z poprzedniego.
    view: (Kind, bool, String, String),
    /// Rośnie przy każdej zmianie `items`; razem z ustawieniami mówi, czy lista jest aktualna.
    rev: u64,
    cache: Option<(u64, Arc<Vec<Entry>>)>,
}

/// Jedna pozycja na liście (już przetłumaczona i gotowa do rysowania).
#[derive(Clone)]
struct Entry {
    uri: String,
    page: Page,
    name: String,
    creator: String,
    sub: String,
    image: Option<String>,
    round: bool,
    liked: bool,
    mine: bool,
}

impl Library {
    pub fn new(_config: &crate::config::Config) -> Self {
        Self {
            kind: Kind::Playlist,
            items: HashMap::new(),
            loading: HashSet::new(),
            mine: false,
            query: String::new(),
            searching: false,
            focus: false,
            dragged: None,
            grab: 0.0,
            pos: HashMap::new(),
            view: (Kind::Playlist, false, String::new(), String::new()),
            rev: 0,
            cache: None,
        }
    }

    /// Własne playlisty (do „Dodaj do playlisty”).
    pub fn own_playlists(&self, me: &str) -> Vec<Value> {
        self.items
            .get(&Kind::Playlist)
            .into_iter()
            .flatten()
            .filter(|p| p["owner"]["id"] == me || p["collaborative"] == true)
            .cloned()
            .collect()
    }

    pub fn playlists(&self) -> &[Value] {
        self.items.get(&Kind::Playlist).map_or(&[], Vec::as_slice)
    }
}

async fn get(app: &Arc<App>, path: String) -> Result<Value, String> {
    super::pages::get_once(app, path).await
}

async fn fetch(app: Arc<App>, kind: Kind) -> Result<Vec<Value>, String> {
    let mut all = Vec::new();
    let mut offset = 0;
    let mut after: Option<String> = None;
    while offset < 2000 {
        match kind {
            Kind::Artist => {
                let mut path = "/me/following?type=artist&limit=50".to_string();
                if let Some(a) = &after {
                    path.push_str(&format!("&after={a}"));
                }
                let r = get(&app, path).await?;
                all.extend(r["artists"]["items"].as_array().cloned().unwrap_or_default());
                after = r["artists"]["cursors"]["after"].as_str().map(str::to_string);
                if after.is_none() {
                    break;
                }
            }
            Kind::Playlist | Kind::Album => {
                let what = if kind == Kind::Playlist { "playlists" } else { "albums" };
                let r = get(&app, format!("/me/{what}?limit=50&offset={offset}")).await?;
                for i in r["items"].as_array().into_iter().flatten() {
                    let item = if kind == Kind::Album { &i["album"] } else { i };
                    if item.is_object() {
                        all.push(item.clone());
                    }
                }
                if !r["next"].is_string() {
                    break;
                }
            }
        }
        offset += 50;
    }
    Ok(all)
}

/// Wczytuje wszystkie rodzaje biblioteki (playlisty najpierw z pamięci na dysku).
pub fn reload_all(g: &mut Gui) {
    g.call("cacheGet", json!({ "key": "libplaylist" }), |g, r| {
        if let Ok(stored) = r
            && let Some(rows) = stored["rows"].as_array()
            && !g.lib.items.contains_key(&Kind::Playlist)
        {
            remember(g, Kind::Playlist, rows);
            g.lib.items.insert(Kind::Playlist, rows.clone());
            g.lib.rev += 1;
        }
    });
    for kind in [Kind::Playlist, Kind::Album, Kind::Artist] {
        reload(g, kind);
    }
}

pub fn reload(g: &mut Gui, kind: Kind) {
    if !g.lib.loading.insert(kind) {
        return;
    }
    let app = g.app.clone();
    let user = g.me.as_ref().map(|m| m["id"].clone());
    g.spawn(async move {
        let result = fetch(app, kind).await;
        Some(Box::new(move |g: &mut Gui| {
            g.lib.loading.remove(&kind);
            if g.me.as_ref().map(|m| m["id"].clone()) != user {
                return;
            }
            match result {
                Ok(items) => {
                    if kind == Kind::Playlist {
                        g.fire("cachePut", json!({ "key": "libplaylist", "data": { "version": "v1", "rows": items } }), false);
                    }
                    remember(g, kind, &items);
                    g.lib.items.insert(kind, items);
                    g.lib.rev += 1;
                }
                Err(e) => {
                    // pusta lista zamiast ponawiania w każdej klatce; odświeży ją następne wczytanie
                    g.lib.items.entry(kind).or_default();
                    g.lib.rev += 1;
                    g.error(&e);
                }
            }
        }) as super::Apply)
    });
}

/// Nagłówki playlist i albumów: ich strony otwierają się bez czekania.
fn remember(g: &mut Gui, kind: Kind, items: &[Value]) {
    if kind == Kind::Artist {
        return;
    }
    for x in items {
        if x["owner"].is_object() || x["total_tracks"].is_number() {
            g.known.insert(data::id(x).to_string(), x.clone());
        }
    }
}

pub fn liked_uri(g: &Gui) -> String {
    let id = g.me.as_ref().map(|m| data::id(m).to_string()).unwrap_or_default();
    format!("spotify:user:{id}:collection")
}

/// Lista biblioteki, układana od nowa tylko wtedy, gdy zmieniło się coś, od czego zależy.
fn cached_entries(g: &mut Gui) -> Arc<Vec<Entry>> {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let me = g.me.as_ref().map(|m| (data::id(m), data::str_of(m, "display_name")));
    // napis „Playlist/Album” zależy od języka
    (g.lib.rev, g.lib.kind, &g.config.sort, &g.config.order, &g.config.pinned, g.t("Liked Songs"), me).hash(&mut h);
    let key = h.finish();
    if let Some((k, list)) = &g.lib.cache
        && *k == key
    {
        return list.clone();
    }
    let list = Arc::new(entries(g));
    g.lib.cache = Some((key, list.clone()));
    list
}

fn entries(g: &Gui) -> Vec<Entry> {
    let kind = g.lib.kind;
    let me = g.me.as_ref().map(|m| data::id(m).to_string()).unwrap_or_default();
    let mut list: Vec<Entry> = g
        .lib
        .items
        .get(&kind)
        .into_iter()
        .flatten()
        .map(|x| {
            let creator = match kind {
                Kind::Playlist => data::str_of(&x["owner"], "display_name").to_string(),
                Kind::Album => data::artists(x),
                Kind::Artist => String::new(),
            };
            let label = g.t(kind.one());
            let id = data::id(x).to_string();
            Entry {
                uri: data::uri(x).to_string(),
                page: match kind {
                    Kind::Playlist => Page::Playlist(id),
                    Kind::Album => Page::Album(id),
                    Kind::Artist => Page::Artist(id),
                },
                name: data::name(x).to_string(),
                sub: if creator.is_empty() { label.to_string() } else { format!("{label} • {creator}") },
                creator,
                image: data::image_url(&x["images"], 64),
                round: kind == Kind::Artist,
                liked: false,
                mine: x["owner"]["id"] == me.as_str(),
            }
        })
        .collect();
    if kind == Kind::Playlist {
        list.push(Entry {
            uri: liked_uri(g),
            page: Page::Liked,
            name: g.t("Liked Songs").to_string(),
            creator: g.me.as_ref().map(|m| data::str_of(m, "display_name").to_string()).unwrap_or_default(),
            sub: g.t("Playlist").to_string(),
            image: None,
            round: false,
            liked: true,
            mine: true,
        });
    }
    match g.config.sort.as_str() {
        "custom" => {
            let rank: HashMap<&str, usize> = g.config.order.iter().enumerate().map(|(i, u)| (u.as_str(), i)).collect();
            // pozycje spoza zapisanej kolejności idą na początek, jak w Spotify
            list.sort_by_key(|e| rank.get(e.uri.as_str()).map_or(-1, |i| *i as i64));
        }
        "name" => list.sort_by_key(|e| e.name.to_lowercase()),
        "creator" => list.sort_by_key(|e| e.creator.to_lowercase()),
        _ => {}
    }
    let pinned = &g.config.pinned;
    list.sort_by_key(|e| !pinned.contains(&e.uri));
    list
}

pub fn toggle_pin(g: &mut Gui, uri: &str) {
    let mut pinned = g.config.pinned.clone();
    if let Some(i) = pinned.iter().position(|u| u == uri) {
        pinned.remove(i);
    } else {
        pinned.push(uri.to_string());
    }
    g.save("pinned", json!(pinned));
}

fn move_entry(g: &mut Gui, from: &str, to: &str) {
    let mut uris: Vec<String> = entries(g).into_iter().map(|e| e.uri).collect();
    let (Some(a), Some(b)) = (uris.iter().position(|u| u == from), uris.iter().position(|u| u == to)) else { return };
    if a == b {
        return;
    }
    let moved = uris.remove(a);
    uris.insert(b, moved);
    let here: HashSet<String> = uris.iter().cloned().collect();
    uris.extend(g.config.order.iter().filter(|u| !here.contains(*u)).cloned());
    g.save("order", json!(uris));
}

pub fn create_playlist(g: &mut Gui, name: String) {
    let Some(me) = g.me.as_ref().map(|m| data::id(m).to_string()) else { return };
    let _ = me;
    g.api("POST", "/me/playlists", Some(json!({ "name": name, "public": false })), |g, r| match r {
        Ok(p) => {
            g.toast(g.t("Playlist created"));
            reload(g, Kind::Playlist);
            if !data::id(&p).is_empty() {
                g.known.insert(data::id(&p).to_string(), p.clone());
                g.go(Page::Playlist(data::id(&p).to_string()));
            }
        }
        Err(e) => g.error(&e),
    });
}

enum Action {
    Open(Page),
    Play(String),
    Pin(String),
    Copy(String),
    Move(String, String),
}

/// Położenie podświetlenia („pill”), które sunie między zakładkami i pozycjami biblioteki.
#[derive(Clone, Copy)]
struct Glide {
    t: f32,
    b: f32,
    l: f32,
    w: f32,
    last: f64,
    scroll: f32,
    /// prędkości krawędzi (sprężyna: lekko przelatuje i wraca)
    v: [f32; 4],
    /// szerokość celu w poprzedniej klatce: zmiana oznacza zwijanie panelu, a nie ruch zaznaczenia
    gw: f32,
}

/// Postęp zwijania panelu bocznego: 0 rozwinięty, 1 zwinięty (0,35 s, jak `transition` w CSS).
pub fn collapse_progress(ctx: &egui::Context, collapsed: bool) -> f32 {
    ctx.animate_bool_with_time_and_easing(egui::Id::unique("side-collapse"), collapsed, 0.55, super::widgets::float)
}

pub fn show(g: &mut Gui, ui: &mut egui::Ui) {
    let p = g.p;
    let collapsed = g.config.collapsed;
    let ctx = ui.ctx().clone();
    let k = collapse_progress(&ctx, collapsed);
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("lib-collapsing"), k > 0.001 && k < 0.999));
    // napisy znikają szybciej, niż się pojawiają (0,16 s / 0,3 s)
    let alpha = ctx.animate_bool_with_time(egui::Id::unique("side-text"), !collapsed, if collapsed { 0.16 } else { 0.3 });
    ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
    let pill_slot = ui.painter().add(egui::Shape::Noop);
    let side = ui.max_rect();
    let width = side.width();
    let mut nav_goal = None;

    // marka: odstępy 6/10/12, znak 24 px, „Tunely” 21 px Source Serif 500
    let (brand, _) = ui.allocate_exact_size(egui::vec2(width, 42.0), Sense::hover());
    let spark = Rect::from_min_size(egui::pos2(side.left() + 10.0 + 10.0 * k, brand.top() + 6.0), egui::vec2(24.0, 24.0));
    let spark_hover = ui.rect_contains_pointer(spark);
    widgets::paint_spark(ui, &p, spark, spark_hover);
    if alpha > 0.0 {
        let at = egui::pos2(spark.right() + 10.0, spark.center().y);
        let name = ui.painter().text(at, Align2::LEFT_CENTER, "Tunely", FontId::new(21.0, serif_medium()), p.text.gamma_multiply(alpha));
        // `.brand .upd`: przycisk aktualizacji obok nazwy (ukryty po zwinięciu panelu)
        if (g.update.newer || g.update.installing) && !collapsed {
            let label = match g.update.progress {
                Some(pct) if g.update.installing => g.lang.f("Updating… {0}%", &[&pct]),
                _ => g.lang.f("Update to {0}", &[&g.update.latest.clone().unwrap_or_default()]),
            };
            let galley = ui.painter().layout_no_wrap(label, FontId::new(12.0, theme::bold()), p.on_accent);
            let rect = Rect::from_min_size(egui::pos2(name.right() + 10.0, spark.center().y - 12.0), egui::vec2(galley.size().x + 20.0, 24.0));
            let r = ui.interact(rect, ui.scope_id().with("upd"), Sense::click());
            let fill = if r.hovered() && !g.update.installing { widgets::mix(egui::Color32::WHITE, 0.1, p.accent) } else { p.accent };
            ui.painter().rect_filled(rect, CornerRadius::same(20), fill.gamma_multiply(if g.update.installing { 0.8 } else { 1.0 }));
            ui.painter().galley(rect.center() - galley.size() / 2.0, galley, p.on_accent);
            if !g.update.installing {
                widgets::hand(&r);
                if r.clicked() {
                    g.install_update();
                }
            }
        }
    }

    // nawigacja: wiersze 40 px, ikona 20 px, odstęp 14
    for (i, (page, glyph, label)) in [(Page::Home, icon::HOME, "Home"), (Page::Search, icon::SEARCH, "Search"), (Page::Stats, icon::CHART, "Statistics"), (Page::Settings, icon::SETTINGS, "Settings")].into_iter().enumerate() {
        if i > 0 {
            ui.add_space(2.0);
        }
        let (rect, r) = ui.allocate_exact_size(egui::vec2(width, 40.0), Sense::click());
        let on = g.page == page;
        if on {
            nav_goal = Some(rect);
        }
        let hovered = r.hovered();
        if hovered && !on {
            ui.painter().rect_filled(rect, CornerRadius::same(theme::radius::FULL), p.text.gamma_multiply(0.07));
        }
        let lit = ctx.animate_bool_with_time(r.id.with("lit"), on, 0.25);
        let color = widgets::lerp_color(if hovered { p.text } else { p.muted }, p.on_sc, lit);
        let pad = 14.0 + 8.0 * k;
        let lift = ctx.animate_bool_with_time_and_easing(r.id.with("lift"), hovered, 0.45, widgets::spring_fast);
        let center = egui::pos2(rect.left() + pad + 9.0, rect.center().y);
        theme::paint(ui.painter(), center, 18.0 * (1.0 + 0.1 * lift), glyph, color);
        if alpha > 0.0 {
            let at = egui::pos2(rect.left() + pad + 32.0, rect.center().y);
            let font = if on { FontId::new(14.0, theme::bold()) } else { FontId::new(14.0, medium()) };
            ui.painter().text(at, Align2::LEFT_CENTER, g.t(label), font, color.gamma_multiply(alpha));
        }
        widgets::hand(&r);
        let r = if collapsed { r.on_hover_text(g.t(label)) } else { r };
        if r.clicked() {
            g.go(page);
        }
    }

    // nagłówek biblioteki: kreska u góry, „Biblioteka” 17 px serif i przyciski 30×30
    ui.add_space(10.0);
    let line_y = ui.cursor().top() + 0.5;
    widgets::wavy_line(ui.painter(), side.shrink2(egui::vec2(10.0, 0.0)).x_range(), line_y, p.line2.gamma_multiply(0.6));
    ui.add_space(11.0);
    let (head, _) = ui.allocate_exact_size(egui::vec2(width, 30.0), Sense::hover());
    ui.add_space(8.0);
    let tools_w = (4.0 * 30.0 + 4.0 * 2.0) * (1.0 - k);
    let title = Rect::from_min_max(head.min, egui::pos2(head.right() - tools_w, head.bottom()));
    let tr = ui.interact(title, ui.scope_id().with("lib-title"), Sense::click());
    let pad = 14.0 + 8.0 * k;
    theme::paint(ui.painter(), egui::pos2(title.left() + pad + 9.0, title.center().y), 18.0, icon::LIBRARY, if tr.hovered() { p.text } else { p.muted });
    if alpha > 0.0 {
        let at = egui::pos2(title.left() + pad + 30.0, title.center().y);
        ui.painter().with_clip_rect(title).text(at, Align2::LEFT_CENTER, g.t("Library"), FontId::new(17.0, serif_medium()), p.text.gamma_multiply(alpha));
    }
    widgets::hand(&tr);
    if tr.on_hover_text(g.t("Collapse or expand library")).clicked() {
        g.save("collapsed", json!(!collapsed));
    }
    if k < 0.999 {
        let mut tools = ui.new_child(egui::UiBuilder::new().max_rect(head));
        tools.set_opacity(1.0 - k);
        let buttons = [
            (icon::SEARCH, g.lib.searching, "Search library"),
            (icon::PLUS, false, "New playlist"),
            (icon::PANEL, false, "Collapse panel"),
        ];
        for (i, (glyph, on, tip)) in buttons.into_iter().enumerate() {
            let x = head.right() - (3 - i) as f32 * 32.0 + 2.0;
            let rect = Rect::from_min_size(egui::pos2(x, head.top()), egui::vec2(30.0, 30.0));
            if rect.left() < title.right() {
                continue;
            }
            let r = tools.interact(rect, tools.scope_id().with(("rm", i)), Sense::click());
            widgets::paint_rm(&tools, &p, rect, &r, glyph, on);
            if r.on_hover_text(g.t(tip)).clicked() && !collapsed {
                match i {
                    0 => {
                        g.lib.searching = !g.lib.searching;
                        g.lib.focus = g.lib.searching;
                        if !g.lib.searching {
                            g.lib.query.clear();
                        }
                    }
                    1 => g.dialog = Some(super::Dialog::NewPlaylist(String::new())),
                    _ => g.save("collapsed", json!(true)),
                }
            }
        }
    }

    // zakładki rodzaju, pole wyszukiwania i narzędzia: przy zwijaniu chowają się w górę
    let full = 48.0 + if g.lib.searching { 42.0 } else { 0.0 } + 32.0;
    let visible = full * (1.0 - k);
    if visible > 0.5 {
        let area = Rect::from_min_size(ui.cursor().min, egui::vec2(width, full));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(egui::Layout::top_down(egui::Align::Min)));
        child.set_clip_rect(ui.clip_rect().intersect(Rect::from_min_size(area.min, egui::vec2(width, visible))));
        child.set_opacity(1.0 - k);
        child.spacing_mut().item_spacing = egui::Vec2::ZERO;
        chips(g, &mut child);
        ui.allocate_space(egui::vec2(width, visible));
    }

    if !g.lib.items.contains_key(&g.lib.kind) {
        if !g.lib.loading.contains(&g.lib.kind) && g.me.is_some() {
            reload(g, g.lib.kind);
        }
        ui.add_space(14.0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 12.0), Sense::hover());
        let bar = Rect::from_min_size(rect.min + egui::vec2(8.0, 0.0), egui::vec2(width * 0.7, 12.0));
        ui.painter().rect_filled(bar, CornerRadius::same(6), p.card2);
        paint_pill(ui, &p, pill_slot, nav_goal.map(|r| (r, false)), side, 0.0);
        return;
    }
    let query = g.lib.query.trim().to_lowercase();
    let mine = g.lib.mine && g.lib.kind == Kind::Playlist;
    let all = cached_entries(g);
    let shown: Vec<&Entry> = all
        .iter()
        .filter(|e| query.is_empty() || format!("{} {}", e.name, e.creator).to_lowercase().contains(&query))
        .filter(|e| !mine || e.mine)
        .collect();
    let mut actions = Vec::new();
    let can_drag = g.config.sort == "custom" && query.is_empty();
    let view = (g.lib.kind, mine, query.clone(), g.config.sort.clone());
    if g.lib.view != view {
        g.lib.view = view;
        g.lib.pos.clear();
        g.lib.dragged = None;
    }
    let playing_context =
        if g.now.playing || g.now.loading { g.now.context.clone().unwrap_or_default() } else { String::new() };
    let mut item_goal = None;
    let mut pill_enter: Option<f32> = None;
    // początek animacji wjazdu: przy pierwszym pokazaniu listy i przy zmianie zakładki / filtra „Yours”
    let now = ui.input(|i| i.time);
    let anim_id = egui::Id::unique("lib-anim");
    let (key, started): ((Kind, bool), f64) = ui.ctx().data(|d| d.get_temp(anim_id)).unwrap_or(((g.lib.kind, mine), -10.0));
    let started = if key != (g.lib.kind, mine) || started < 0.0 { now } else { started };
    ui.ctx().data_mut(|d| d.insert_temp(anim_id, ((g.lib.kind, mine), started)));
    let out = egui::ScrollArea::vertical().id_salt("library").auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        if shown.is_empty() {
            widgets::empty(ui, &p, g.t("Nothing here."));
            return;
        }
        let layer = ui.layer_id();
        let clip = ui.clip_rect();
        // miejsce na całą listę; wiersze rysujemy sami, żeby mogły się przesuwać
        let width = ui.available_width();
        let (area, _) = ui.allocate_exact_size(egui::vec2(width, shown.len() as f32 * STEP - 2.0), Sense::hover());
        let (pointer, released, dt) =
            ui.input(|i| (i.pointer.latest_pos(), i.pointer.any_released(), i.stable_dt.min(0.05)));
        let from = g.lib.dragged.as_ref().filter(|_| can_drag).and_then(|d| shown.iter().position(|e| e.uri == *d));
        // podgląd trzymany w obrębie listy, nawet gdy kursor z niej wyjedzie
        let ghost = from.zip(pointer).map(|(a, at)| {
            (a, (at.y - g.lib.grab).clamp(clip.top() - 12.0, (clip.bottom() - ROW).max(clip.top())))
        });
        // (skąd, dokąd): przypięte przesuwają się tylko wśród przypiętych, reszta wśród reszty
        let moving = ghost.map(|(a, top)| {
            let group = g.config.pinned.contains(&shown[a].uri);
            let same = |e: &&Entry| g.config.pinned.contains(&e.uri) == group;
            let first = shown.iter().position(same).unwrap_or(a);
            let last = shown.iter().rposition(same).unwrap_or(a);
            let under = ((top + ROW / 2.0 - area.top()) / STEP).floor().max(0.0) as usize;
            (a, under.clamp(first, last))
        });
        let ease = 1.0 - (-dt * 18.0).exp();
        for (i, e) in shown.iter().enumerate() {
            let slot = match moving {
                Some((a, b)) if i == a => b,
                Some((a, b)) if i > a && i <= b => i - 1,
                Some((a, b)) if i >= b && i < a => i + 1,
                _ => i,
            };
            let target = slot as f32 * STEP;
            let at = g.lib.pos.entry(e.uri.clone()).or_insert(target);
            *at += (target - *at) * ease;
            if (target - *at).abs() < 0.5 {
                *at = target;
            } else {
                ui.ctx().request_repaint();
            }
            let rect = Rect::from_min_size(egui::pos2(area.left(), area.top() + *at), egui::vec2(width, ROW));
            if moving.is_some_and(|(a, _)| a == i) {
                // puste miejsce, w które pozycja wpadnie po puszczeniu
                let hole = rect.shrink(1.0);
                let radius = CornerRadius::same(theme::radius::LARGE);
                ui.painter().rect_filled(hole, radius, p.accent.gamma_multiply(0.10));
                ui.painter().rect_stroke(hole, radius, Stroke::new(1.5, p.accent.gamma_multiply(0.6)), egui::StrokeKind::Inside);
                continue;
            }
            // wjazd wierszy po kolei: z dołu, z odbiciem jak na wodzie
            let t = ((now - started - (i.min(14) as f64) * 0.055) / 1.0) as f32;
            let animating = t < 1.0;
            let first = ui.ctx().graphics(|gr| gr.get(layer).map_or(0, |l| l.next_idx().0));
            let before = ui.opacity();
            if animating {
                ui.set_opacity(before * widgets::ease(t * 2.5));
            }
            let dy = if animating { 40.0 * (1.0 - widgets::bounce(t)) } else { 0.0 };
            if let Some(r) = row(g, ui, rect, e, k, alpha, can_drag, e.uri == playing_context, &mut actions) {
                // zaznaczone tło wjeżdża razem z wierszem (ten sam ruch i to samo wygaszenie)
                item_goal = Some(r.translate(egui::vec2(0.0, dy)));
                pill_enter = animating.then(|| widgets::ease(t * 2.5));
            }
            if animating {
                ui.set_opacity(before);
                ui.ctx().graphics_mut(|gr| {
                    let Some(list) = gr.get_mut(layer) else { return };
                    for idx in first..list.next_idx().0 {
                        list.mutate_shape(egui::layers::ShapeIdx(idx), |c| {
                            c.shape.transform(egui::emath::TSTransform::from_translation(egui::vec2(0.0, dy)));
                            if c.clip_rect.height() < clip.height() - 1.0 {
                                c.clip_rect = c.clip_rect.translate(egui::vec2(0.0, dy));
                            }
                        });
                    }
                });
                ui.ctx().request_repaint();
            }
        }
        if let Some(((a, b), (_, top))) = moving.zip(ghost) {
            drag_preview(g, ui, shown[a], Rect::from_min_size(egui::pos2(area.left(), top), egui::vec2(width, ROW)), alpha);
            // przy górnej i dolnej krawędzi lista sama się przewija
            if let Some(at) = pointer {
                let edge = 40.0;
                let push = ((clip.top() + edge - at.y) / edge).clamp(0.0, 1.0) - ((at.y - clip.bottom() + edge) / edge).clamp(0.0, 1.0);
                if push != 0.0 {
                    ui.scroll_with_delta_animation(egui::vec2(0.0, push * 520.0 * dt), egui::style::ScrollAnimation::none());
                    ui.ctx().request_repaint();
                }
            }
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            if released {
                // upuszczona pozycja dojeżdża na miejsce stamtąd, gdzie ją puszczono
                g.lib.pos.insert(shown[a].uri.clone(), top - area.top());
                if a != b {
                    actions.push(Action::Move(shown[a].uri.clone(), shown[b].uri.clone()));
                }
                ui.ctx().request_repaint();
            }
        }
        ui.add_space(10.0);
    });
    let goal = item_goal.map(|r| (r, true)).or(nav_goal.map(|r| (r, false)));
    if let (Some((r, true)), Some(_)) = (goal, pill_enter) {
        // w trakcie wjazdu listy tło sztywno podąża za wierszem, bez własnej sprężyny
        let now = ui.input(|i| i.time);
        ui.ctx().data_mut(|d| {
            d.insert_temp(egui::Id::unique("lib-pill"), Glide { t: r.top(), b: r.bottom(), l: r.left(), w: r.width(), last: now, scroll: out.state.clamped_offset().y, v: [0.0; 4], gw: r.width() })
        });
    }
    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("lib-pill-fade"), pill_enter.unwrap_or(1.0)));
    paint_pill(ui, &p, pill_slot, goal, out.inner_rect, out.state.clamped_offset().y);
    if ui.input(|i| i.pointer.any_released() || !i.pointer.primary_down()) {
        g.lib.dragged = None;
    }
    for a in actions {
        match a {
            Action::Open(page) => g.go(page),
            Action::Play(uri) => g.play_context(&uri, None),
            Action::Pin(uri) => toggle_pin(g, &uri),
            Action::Copy(uri) => super::pages::copy_link(g, &uri),
            Action::Move(from, to) => move_entry(g, &from, &to),
        }
    }
}

/// `.lib-seg`, opcjonalne pole szukania i `.lib-tools` (sortowanie, „Twoje”).
fn chips(g: &mut Gui, ui: &mut egui::Ui) {
    let p = g.p;
    let full = ui.max_rect();
    let seg = Rect::from_min_size(ui.cursor().min + egui::vec2(4.0, 0.0), egui::vec2(full.width() - 8.0, 40.0));
    let kinds = [Kind::Playlist, Kind::Album, Kind::Artist];
    let options: Vec<(Kind, String)> = kinds.iter().map(|k| (*k, g.t(k.label()).to_string())).collect();
    let current = g.lib.kind;
    let picked = ui.scope_builder(egui::UiBuilder::new().max_rect(seg), |ui| widgets::lib_seg(ui, &p, &options, &current)).inner;
    if let Some(kind) = picked {
        g.lib.kind = kind;
        g.lib.mine = false;
    }
    ui.add_space(8.0);
    if g.lib.searching {
        let hint = g.t("Search library");
        let r = widgets::search_field(ui, &p, &mut g.lib.query, hint, full.width(), "lib-q");
        if std::mem::take(&mut g.lib.focus) {
            r.request_focus();
        }
        ui.add_space(8.0);
    }
    let row = Rect::from_min_size(ui.cursor().min + egui::vec2(4.0, 0.0), egui::vec2(full.width() - 8.0, 26.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(row).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        let current = SORTS.iter().find(|(k, _)| *k == g.config.sort).unwrap_or(&SORTS[0]);
        let r = widgets::flat_chip(ui, &p, Some(icon::DOWN), g.t(current.1), false);
        egui::Popup::menu(&r).show(|ui| { super::theme::menu_look(ui);
            for (key, label) in SORTS {
                if ui.selectable_label(g.config.sort == key, g.t(label)).clicked() {
                    g.save("sort", json!(key));
                }
            }
        });
        if g.lib.kind == Kind::Playlist {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::flat_chip(ui, &p, None, g.t("Yours"), g.lib.mine).clicked() {
                    g.lib.mine = !g.lib.mine;
                }
            });
        }
    });
    ui.add_space(6.0);
}

/// Rysuje podświetlenie w zarezerwowanym miejscu (pod wierszami). Krawędź od strony ruchu
/// wyprzedza tylną, więc pigułka rozciąga się i dogania cel, jak w poprzedniej wersji.
fn paint_pill(ui: &egui::Ui, p: &super::theme::Palette, slot: egui::layers::ShapeIdx, goal: Option<(Rect, bool)>, list: Rect, scroll: f32) {
    let ctx = ui.ctx();
    let id = egui::Id::unique("lib-pill");
    let now = ui.input(|i| i.time);
    let gone_id = id.with("gone");
    let Some((goal, item)) = goal else {
        // chwilowy brak celu (np. w trakcie zmiany strony) nie może kasować stanu animacji
        let since = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with::<f64>(gone_id, || now));
        if now - since > 0.4 {
            ctx.data_mut(|d| d.remove::<Glide>(id));
        } else {
            ctx.request_repaint();
        }
        return;
    };
    ctx.data_mut(|d| d.remove::<f64>(gone_id));
    let mut at = ctx.data(|d| d.get_temp::<Glide>(id)).unwrap_or(Glide {
        t: goal.top(),
        b: goal.bottom(),
        l: goal.left(),
        w: goal.width(),
        last: now,
        scroll,
        v: [0.0; 4],
        gw: goal.width(),
    });
    // zwijanie/rozwijanie panelu zmienia układ co klatkę: pigułka ma być zawsze równo z wierszem
    let collapsing: bool = ctx.data(|d| d.get_temp(egui::Id::unique("lib-collapsing"))).unwrap_or(false);
    let relayout = collapsing;
    at.gw = goal.width();
    if relayout {
        at.t = goal.top();
        at.b = goal.bottom();
        at.v = [0.0; 4];
    }
    at.l = goal.left();
    at.w = goal.width();
    let scrolling = item && (scroll - at.scroll).abs() > 0.01;
    if item {
        // przewijanie listy: podświetlenie jedzie razem z nią
        let d = scroll - at.scroll;
        at.t -= d;
        at.b -= d;
    }
    at.scroll = scroll;
    // pierwsza klatka po bezczynności (albo po zacięciu) nie może przeskoczyć animacji
    let raw = (now - at.last) as f32;
    let dt = if raw > 0.15 { 0.008 } else { raw.clamp(0.001, 0.033) };
    at.last = now;
    let down = goal.top() > at.t;
    // sprężyny: krawędź z przodu sztywniejsza, tylna miękka; obie lekko przelatują i się odbijają
    let (lead, tail) = ((300.0f32, 26.0f32), (120.0f32, 15.0f32));
    let goals = [goal.top(), goal.bottom(), goal.left(), goal.width()];
    let params = [if down { tail } else { lead }, if down { lead } else { tail }, (190.0, 20.0), (190.0, 20.0)];
    let mut pos = [at.t, at.b, at.l, at.w];
    let steps = (dt / 0.004).ceil().max(1.0) as usize;
    let h = dt / steps as f32;
    for _ in 0..steps {
        for i in 0..4 {
            let (k, c) = params[i];
            at.v[i] += (k * (goals[i] - pos[i]) - c * at.v[i]) * h;
            pos[i] += at.v[i] * h;
        }
    }
    [at.t, at.b, at.l, at.w] = pos;
    let done = (0..4).all(|i| (pos[i] - goals[i]).abs() < 0.4 && at.v[i].abs() < 6.0);
    if done {
        at.t = goal.top();
        at.b = goal.bottom();
        at.l = goal.left();
        at.w = goal.width();
        at.v = [0.0; 4];
    } else {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(id, at));
    let rect = Rect::from_min_max(egui::pos2(at.l, at.t), egui::pos2(at.l + at.w, at.b.max(at.t)));
    // wewnątrz listy tnie ją tylko przy przewijaniu; w drodze z zakładek nie znika za biblioteką
    // tnie tylko przy przewijaniu albo gdy cel leży poza listą; animacja wejścia wierszy
    // (przesunięte wiersze) nie może ucinać pigułki
    let outside = !list.y_range().contains(goal.center().y);
    let clip = if item && (scrolling || outside) && !list.contains_rect(Rect::from_min_max(egui::pos2(goal.left(), goal.top()), egui::pos2(goal.right(), goal.bottom()))) {
        list.intersect(ui.clip_rect())
    } else {
        ui.clip_rect()
    };
    if !clip.intersects(rect) {
        return;
    }
    let mut shapes = Vec::new();
    // Material 3 (szuflada nawigacji): zaznaczenie to pigułka „secondary container”, która
    // sprężyście przepływa między pozycjami (rozciąga się i dogania tylną krawędzią)
    // pozycje biblioteki: ten sam kształt co podświetlenie wiersza w tabeli utworów
    let radius = if item { CornerRadius::same(theme::radius::LARGE) } else { CornerRadius::same(theme::radius::FULL) };
    let fade: f32 = ctx.data(|d| d.get_temp(egui::Id::unique("lib-pill-fade"))).unwrap_or(1.0);
    shapes.push(egui::Shape::rect_filled(rect, radius, p.sc.gamma_multiply(fade)));
    let _ = widgets::mix;
    ui.painter().with_clip_rect(clip).set(slot, egui::Shape::Vec(shapes));
}

fn context_menu(g: &Gui, r: &egui::Response, e: &Entry, actions: &mut Vec<Action>) {
    let pinned = g.config.pinned.contains(&e.uri);
    r.context_menu(|ui| { super::theme::menu_look(ui);
        if ui.button(g.t("Play")).clicked() {
            actions.push(Action::Play(e.uri.clone()));
        }
        if ui.button(g.t(if pinned { "Unpin" } else { "Pin" })).clicked() {
            actions.push(Action::Pin(e.uri.clone()));
        }
        if !e.liked && ui.button(g.t("Copy link")).clicked() {
            actions.push(Action::Copy(e.uri.clone()));
        }
    });
}

fn paint_entry_art(g: &mut Gui, ui: &egui::Ui, e: &Entry, art: Rect) {
    let p = g.p;
    if e.liked {
        widgets::paint_liked(ui.painter(), &p, art, 12.0);
    } else {
        let glyph = if e.round { icon::USER } else { icon::DISC };
        widgets::paint_art(ui, &p, &mut g.images, e.image.as_deref(), art, 12.0, e.round, glyph);
    }
}

/// Pinezka (`.rm.pin`): widoczna po najechaniu na wiersz albo gdy pozycja jest przypięta.
fn pin_button(g: &Gui, ui: &egui::Ui, row: &egui::Response, rect: Rect, e: &Entry, actions: &mut Vec<Action>) -> bool {
    let p = g.p;
    let pinned = g.config.pinned.contains(&e.uri);
    // nie `row.hovered()`: pinezka leży na wierszu, więc po najechaniu na nią wiersz przestaje być
    // „hovered”, przycisk znikałby co drugą klatkę i kliknięcie nigdy by nie doszło
    if !(pinned || ui.rect_contains_pointer(row.rect)) {
        return false;
    }
    let pr = ui.interact(rect, row.id.with("pin"), Sense::click());
    widgets::paint_rm(ui, &p, rect, &pr, icon::PIN, pinned);
    let clicked = pr.clicked();
    pr.on_hover_text(g.t(if pinned { "Unpin" } else { "Pin" }));
    if clicked {
        actions.push(Action::Pin(e.uri.clone()));
    }
    clicked
}

/// Podgląd przeciąganej pozycji: unosi się nad listą i jedzie za kursorem.
fn drag_preview(g: &mut Gui, ui: &mut egui::Ui, e: &Entry, rect: Rect, alpha: f32) {
    let p = g.p;
    let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("lib-drag"));
    let lift = ui.ctx().animate_bool_with_time_and_easing(egui::Id::unique(("lib-lift", &e.uri)), true, 0.25, widgets::spring_fast);
    let mut top = ui.new_child(egui::UiBuilder::new().layer_id(layer).max_rect(rect));
    top.set_clip_rect(ui.ctx().content_rect());
    let card = rect.translate(egui::vec2(6.0 * lift, 0.0)).expand(2.0 * lift);
    let radius = CornerRadius::same(theme::radius::LARGE);
    let shadow = egui::Shadow { offset: [0, 8], blur: 22, spread: 0, color: egui::Color32::from_black_alpha((110.0 * lift.min(1.0)) as u8) };
    top.painter().add(shadow.as_shape(card, radius));
    top.painter().rect_filled(card, radius, p.sc);
    let art = Rect::from_min_size(egui::pos2(card.left() + 10.0, card.center().y - 22.0), egui::vec2(44.0, 44.0));
    paint_entry_art(g, &top, e, art);
    if alpha > 0.0 && !g.config.collapsed {
        let left = art.right() + 12.0;
        let width = (card.right() - 12.0 - left).max(10.0);
        let name = widgets::elided(&top, &e.name, FontId::new(14.0, theme::bold()), p.on_sc, width);
        let sub = widgets::elided(&top, &e.sub, FontId::proportional(12.5), p.on_sc.gamma_multiply(0.8), width);
        top.painter().galley(egui::pos2(left, card.center().y - 9.5 - name.size().y / 2.0), name, p.on_sc);
        top.painter().galley(egui::pos2(left, card.center().y + 10.5 - sub.size().y / 2.0), sub, p.on_sc);
    }
}

/// Wysokość wiersza i krok listy (z odstępem 2 px).
const ROW: f32 = 58.0;
const STEP: f32 = 60.0;

/// `.li`: wiersz 58 px (odstęp 7/8, okładka 44 px, nazwa 500, podpis 12,5 px).
#[allow(clippy::too_many_arguments)]
fn row(g: &mut Gui, ui: &mut egui::Ui, rect: Rect, e: &Entry, k: f32, alpha: f32, can_drag: bool, playing: bool, actions: &mut Vec<Action>) -> Option<Rect> {
    let p = g.p;
    let collapsed = g.config.collapsed;
    let r = ui.interact(rect, ui.scope_id().with(("lib-row", &e.uri)), Sense::click_and_drag());
    let on = g.page == e.page;
    // poza widokiem tylko zajmujemy miejsce: bez układania tekstu i pobierania okładek
    // (zapas na animację wjazdu wierszy)
    if !ui.is_rect_visible(rect.expand(60.0)) {
        return on.then_some(rect);
    }

    if ui.rect_contains_pointer(rect) && !on && g.lib.dragged.is_none() {
        // ten sam kształt co zaznaczenie pozycji
        ui.painter().rect_filled(rect, CornerRadius::same(theme::radius::LARGE), p.hover);
    }

    let art = Rect::from_min_size(egui::pos2(rect.left() + 8.0 + 2.0 * k, rect.top() + 7.0), egui::vec2(44.0, 44.0));
    paint_entry_art(g, ui, e, art);
    let mut pin_clicked = false;
    if alpha > 0.0 && !collapsed {
        let text_left = art.right() + 12.0;
        let pin = Rect::from_min_size(egui::pos2(rect.right() - 38.0, rect.center().y - 15.0), egui::vec2(30.0, 30.0));
        let mut right = pin.left() - 2.0;
        if playing {
            theme::paint(ui.painter(), egui::pos2(right - 15.0, rect.center().y), 18.0, icon::VOLUME, p.accent);
            right -= 24.0;
        }
        let width = (right - text_left).max(10.0);
        let name_color = if playing { p.accent } else if on { p.on_sc } else { p.text };
        let name = widgets::elided(ui, &e.name, FontId::new(14.0, if on { theme::bold() } else { medium() }), name_color, width);
        let sub = widgets::elided(ui, &e.sub, FontId::proportional(12.5), if on { p.on_sc.gamma_multiply(0.8) } else { p.muted }, width);
        let painter = ui.painter().clone();
        painter.galley(egui::pos2(text_left, rect.center().y - 9.5 - name.size().y / 2.0), name, p.text);
        painter.galley(egui::pos2(text_left, rect.center().y + 10.5 - sub.size().y / 2.0), sub, p.muted);
        pin_clicked = pin_button(g, ui, &r, pin, e, actions);
    } else if alpha > 0.0 {
        // przy zwijaniu tekst gaśnie w miejscu
        let text_left = art.right() + 12.0;
        let painter = ui.painter().with_clip_rect(ui.clip_rect());
        painter.text(egui::pos2(text_left, rect.center().y - 9.5), Align2::LEFT_CENTER, &e.name, FontId::new(14.0, medium()), p.text.gamma_multiply(alpha));
        painter.text(egui::pos2(text_left, rect.center().y + 10.5), Align2::LEFT_CENTER, &e.sub, FontId::proportional(12.5), p.muted.gamma_multiply(alpha));
    }
    if can_drag && r.drag_started() {
        g.lib.dragged = Some(e.uri.clone());
        g.lib.grab = ui.input(|i| i.pointer.press_origin()).map_or(ROW / 2.0, |at| (at.y - rect.top()).clamp(0.0, ROW));
    }
    widgets::hand(&r);
    if r.clicked() && !pin_clicked {
        actions.push(Action::Open(e.page.clone()));
    }
    let r = if collapsed { r.on_hover_text(&e.name) } else { r };
    context_menu(g, &r, e, actions);
    on.then_some(rect)
}
