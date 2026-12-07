//! Klawisze multimedialne i panel "teraz odtwarzane" w Windows.

use crate::bus::{Bus, Event};
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
};
use std::time::Duration;

pub struct Media {
    controls: MediaControls,
    shown: String,
    playing: Option<bool>,
}

/// Co aktualnie gra, w kształcie potrzebnym panelowi Windows.
#[derive(Default, PartialEq)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover: Option<String>,
    pub duration_ms: u64,
    pub position_ms: u64,
    pub playing: bool,
}

impl Media {
    pub fn new(hwnd: *mut std::ffi::c_void, bus: Bus) -> Option<Self> {
        let mut controls = MediaControls::new(PlatformConfig {
            dbus_name: "tunely",
            display_name: "Tunely",
            hwnd: (!hwnd.is_null()).then_some(hwnd),
        })
        .ok()?;
        controls
            .attach(move |event| {
                let action = match event {
                    MediaControlEvent::Play => "play",
                    MediaControlEvent::Pause | MediaControlEvent::Stop => "pause",
                    MediaControlEvent::Toggle => "toggle",
                    MediaControlEvent::Next => "next",
                    MediaControlEvent::Previous => "prev",
                    _ => return,
                };
                bus.send(Event::Media(action));
            })
            .ok()?;
        Some(Self {
            controls,
            shown: String::new(),
            playing: None,
        })
    }

    pub fn clear(&mut self) {
        if self.playing.is_some() {
            let _ = self.controls.set_playback(MediaPlayback::Stopped);
            self.playing = None;
            self.shown.clear();
        }
    }

    /// Wywoływane przy zmianie utworu lub stanu (nie co klatkę).
    pub fn update(&mut self, now: &NowPlaying) {
        let key = format!("{}\n{}", now.title, now.artist);
        if key != self.shown {
            let _ = self.controls.set_metadata(MediaMetadata {
                title: Some(&now.title),
                artist: Some(&now.artist),
                album: Some(&now.album),
                cover_url: now.cover.as_deref().filter(|c| c.starts_with("https://")),
                duration: Some(Duration::from_millis(now.duration_ms)),
            });
            self.shown = key;
        }
        let progress = Some(MediaPosition(Duration::from_millis(now.position_ms)));
        let _ = self.controls.set_playback(if now.playing {
            MediaPlayback::Playing { progress }
        } else {
            MediaPlayback::Paused { progress }
        });
        self.playing = Some(now.playing);
    }
}
