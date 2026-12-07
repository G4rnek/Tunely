//! Sterowanie do testów wyglądu: gdy ustawiono `TUNELY_CMD`, aplikacja co chwilę czyta polecenia
//! z tego pliku (jedno na wiersz) i go usuwa. Bez tej zmiennej nic się nie dzieje.
//!
//! Polecenia: `page home|search|liked|settings|playlist:ID|album:ID|artist:ID`, `back`,
//! `panel queue|recent|lyrics|devices|none`, `full on|off`, `collapse on|off`, `grid on|off`,
//! `theme dark|light`, `size W H`, `move X Y` (kursor), `click X Y`, `wheel X Y DY`, `key NAME`,
//! `type TEXT`.

use super::{Gui, Page, panel};
use eframe::egui::{self, Event, PointerButton, Pos2, Vec2};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Test {
    path: Option<String>,
    last: Option<Instant>,
    /// Zdarzenia wejścia do wstrzyknięcia: jedna paczka na klatkę.
    queue: VecDeque<Vec<Event>>,
}

impl Test {
    pub fn new() -> Self {
        Self { path: std::env::var("TUNELY_CMD").ok(), ..Self::default() }
    }
}

pub fn tick(g: &mut Gui, ctx: &egui::Context) {
    if g.test.path.is_none() {
        return;
    }
    if !g.test.queue.is_empty() {
        ctx.request_repaint();
    }
    if g.test.last.is_some_and(|t| t.elapsed() < Duration::from_millis(200)) {
        ctx.request_repaint_after(Duration::from_millis(220));
        return;
    }
    g.test.last = Some(Instant::now());
    ctx.request_repaint_after(Duration::from_millis(220));
    let path = g.test.path.clone().unwrap_or_default();
    let Ok(text) = std::fs::read_to_string(&path) else { return };
    let _ = std::fs::remove_file(&path);
    for line in text.lines() {
        run(g, ctx, line.trim());
    }
}

/// Wstrzykuje jedną paczkę zdarzeń do surowego wejścia klatki (przed jego przetworzeniem).
pub fn inject(g: &mut Gui, raw: &mut egui::RawInput) {
    if let Some(batch) = g.test.queue.pop_front() {
        raw.events.extend(batch);
    }
}

fn pos(a: Option<&str>, b: Option<&str>) -> Pos2 {
    egui::pos2(a.and_then(|v| v.parse().ok()).unwrap_or(0.0), b.and_then(|v| v.parse().ok()).unwrap_or(0.0))
}

fn run(g: &mut Gui, ctx: &egui::Context, line: &str) {
    let mut it = line.split_whitespace();
    let Some(cmd) = it.next() else { return };
    let arg = it.next();
    match cmd {
        "page" => {
            let a = arg.unwrap_or("home");
            let page = match a.split_once(':') {
                Some(("playlist", id)) => Page::Playlist(id.into()),
                Some(("album", id)) => Page::Album(id.into()),
                Some(("artist", id)) => Page::Artist(id.into()),
                _ => match a {
                    "search" => Page::Search,
                    "liked" => Page::Liked,
                    "settings" => Page::Settings,
                    _ => Page::Home,
                },
            };
            g.go(page);
        }
        "back" => g.back(),
        "panel" => {
            g.panel = match arg {
                Some("queue") => Some(panel::Tab::Queue),
                Some("recent") => Some(panel::Tab::Recent),
                Some("lyrics") => Some(panel::Tab::Lyrics),
                Some("devices") => Some(panel::Tab::Devices),
                _ => None,
            };
            if let Some(t) = g.panel {
                panel::opened(g, t);
            }
        }
        "full" => g.set_full(arg == Some("on")),
        "collapse" => {
            let on = arg == Some("on");
            g.config.collapsed = on;
        }
        "grid" => g.config.grid = arg == Some("on"),
        "theme" => g.set_theme(arg.unwrap_or("dark")),
        "size" => {
            let s = pos(arg, it.next());
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(s.x, s.y)));
        }
        "move" => {
            let p = pos(arg, it.next());
            g.test.queue.push_back(vec![Event::PointerMoved(p)]);
        }
        "click" => {
            let p = pos(arg, it.next());
            let m = egui::Modifiers::NONE;
            g.test.queue.push_back(vec![Event::PointerMoved(p)]);
            g.test.queue.push_back(vec![Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: true, modifiers: m }]);
            g.test.queue.push_back(vec![Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: false, modifiers: m }]);
        }
        "down" | "up" => {
            let p = pos(arg, it.next());
            g.test.queue.push_back(vec![Event::PointerMoved(p)]);
            g.test.queue.push_back(vec![Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: cmd == "down", modifiers: egui::Modifiers::NONE }]);
        }
        "rclick" => {
            let p = pos(arg, it.next());
            let m = egui::Modifiers::NONE;
            g.test.queue.push_back(vec![Event::PointerMoved(p)]);
            g.test.queue.push_back(vec![Event::PointerButton { pos: p, button: PointerButton::Secondary, pressed: true, modifiers: m }]);
            g.test.queue.push_back(vec![Event::PointerButton { pos: p, button: PointerButton::Secondary, pressed: false, modifiers: m }]);
        }
        "wheel" => {
            let p = pos(arg, it.next());
            let dy: f32 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
            g.test.queue.push_back(vec![Event::PointerMoved(p)]);
            g.test.queue.push_back(vec![Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: Vec2::new(0.0, -dy),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        "key" => {
            let key = arg.and_then(egui::Key::from_name);
            if let Some(key) = key {
                let m = egui::Modifiers::NONE;
                g.test.queue.push_back(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: m }]);
                g.test.queue.push_back(vec![Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: m }]);
            }
        }
        "type" => {
            let text = line.strip_prefix("type").unwrap_or_default().trim_start().to_string();
            g.test.queue.push_back(vec![Event::Text(text)]);
        }
        _ => log::warn!("devtest: unknown command {line}"),
    }
}
