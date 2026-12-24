//! Zdarzenia z backendu do interfejsu. Każde wysłanie budzi okno (egui rysuje tylko na żądanie).

use serde_json::Value;
use std::sync::mpsc::{Receiver, Sender, channel};

pub enum Event {
    /// Zdarzenie wbudowanego odtwarzacza (`state`, `uri`, `position`).
    Player(Value),
    /// Odtwarzacz zakończył pracę bez naszego udziału (zerwane połączenie).
    PlayerStopped,
    /// Stan Spotify Connect wypchnięty przez serwer: co gra, gdzie i jakie są urządzenia.
    Connect(Value),
    /// Stan Soloista (`installed`, `key`, `state`, `error`), zob. `App::soloist_status`.
    Soloist(Value),
    /// Klawisz multimedialny lub panel Windows (`play`, `pause`, `toggle`, `next`, `prev`).
    Media(&'static str),
    /// Postęp pobierania aktualizacji w procentach.
    Update(u64),
    /// Aplikacja ma się zamknąć (np. po zainstalowaniu aktualizacji).
    Quit,
    /// Pokaż okno (ikona w zasobniku albo drugie uruchomienie).
    Show,
}

#[derive(Clone)]
pub struct Bus {
    tx: Sender<Event>,
    ctx: eframe::egui::Context,
}

impl Bus {
    pub fn new(ctx: eframe::egui::Context) -> (Self, Receiver<Event>) {
        let (tx, rx) = channel();
        (Self { tx, ctx }, rx)
    }

    pub fn send(&self, event: Event) {
        let _ = self.tx.send(event);
        self.ctx.request_repaint();
    }
}
