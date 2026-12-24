//! Wbudowany odtwarzacz (librespot). Widoczny w Spotify Connect jako "Tunely".

use crate::config::Config;
use crate::eq::{self, Equalizer};
use crate::output::{Controls, Output, Volume};
use librespot_connect::{
    ClusterState, ConnectConfig, LoadRequest, LoadRequestOptions, PlayingTrack, Spirc,
};
use librespot_core::{
    Session, SessionConfig, authentication::Credentials, cache::Cache, config::DeviceType,
};
use librespot_protocol::player::PlayerState;
use librespot_playback::{
    config::{Bitrate, PlayerConfig},
    mixer::{Mixer, NoOpVolume},
    player::{Player, PlayerEvent},
};
use serde_json::{Value, json};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::oneshot;

/// Najwyżej tyle miejsca na dysku zajmuje pamięć podręczna dźwięku.
const AUDIO_CACHE_LIMIT: u64 = 1 << 30;

pub struct Running {
    spirc: Spirc,
    session: Session,
    mixer: Arc<Volume>,
    player: Arc<Player>,
    controls: Arc<Controls>,
    finished: oneshot::Receiver<()>,
}

fn level(percent: u8) -> u16 {
    (u32::from(percent.min(100)) * u32::from(u16::MAX) / 100) as u16
}

impl Running {
    /// Natychmiast zmienia głośność na tym komputerze.
    pub fn set_volume(&self, percent: u8) {
        self.mixer.set_volume(level(percent));
    }

    /// Przekazuje głośność do Spotify Connect (rzadziej: patrz polecenie „volume”).
    pub fn publish_volume(&self, percent: u8) {
        let _ = self.spirc.set_volume(level(percent));
    }

    /// `false`, gdy wątek odtwarzacza lub sesja przestały działać.
    /// Sesja, przez którą czytamy katalog.
    pub fn session(&self) -> Session {
        self.session.clone()
    }
    /// Rodzaj konta według Spotify (`premium`, `free`...).
    pub fn account(&self) -> String {
        self.session.user_data().attributes.get("type").cloned().unwrap_or_else(|| "unknown".into())
    }
    pub fn alive(&self) -> bool {
        !self.player.is_invalid() && !self.session.is_invalid()
    }
    /// Sterowanie prosto w odtwarzaczu, bez okrężnej drogi przez serwery Spotify.
    pub fn command(&self, args: &Value) -> Result<(), String> {
        let position = args["position"].as_u64().unwrap_or(0) as u32;
        let action = args["action"].as_str().unwrap_or_default();
        if matches!(action, "next" | "prev" | "seek" | "load") {
            self.controls.flush();
        }
        let result = match action {
            "play" => self.spirc.play(),
            "pause" => self.spirc.pause(),
            "next" => self.spirc.next(),
            "prev" => self.spirc.prev(),
            "seek" => self.spirc.set_position_ms(position),
            "shuffle" => self.spirc.shuffle(args["on"].as_bool().unwrap_or(false)),
            "repeat" => match args["mode"].as_str().unwrap_or("off") {
                "track" => self.spirc.repeat_track(true),
                "context" => self
                    .spirc
                    .repeat_track(false)
                    .and_then(|()| self.spirc.repeat(true)),
                _ => self
                    .spirc
                    .repeat_track(false)
                    .and_then(|()| self.spirc.repeat(false)),
            },
            "queue" => {
                let uri = args["uri"].as_str().unwrap_or_default();
                let uri = librespot_core::SpotifyUri::from_uri(uri).map_err(|e| e.to_string())?;
                self.spirc.add_to_queue(uri)
            }
            "load" => {
                let options = LoadRequestOptions {
                    start_playing: true,
                    seek_to: position,
                    context_options: None,
                    playing_track: args["track"].as_str().map(|t| PlayingTrack::Uri(t.into())),
                };
                let tracks: Vec<String> = args["uris"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|u| u.as_str().map(String::from))
                    .collect();
                let request = match args["context"].as_str() {
                    Some(context) => LoadRequest::from_context_uri(context.into(), options),
                    None if !tracks.is_empty() => LoadRequest::from_tracks(tracks, options),
                    None => return Err("Nothing to play".into()),
                };
                self.spirc.activate().and_then(|()| self.spirc.load(request))
            }
            _ => return Err(format!("Unknown action: {action}")),
        };
        result.map_err(|e| e.to_string())
    }

    pub async fn stop(self) {
        let _ = self.spirc.shutdown();
        let _ = tokio::time::timeout(Duration::from_secs(3), self.finished).await;
        self.session.shutdown();
    }
}

/// Stan odtwarzacza dla interfejsu: pasek rusza dopiero, gdy dźwięk naprawdę gra.
fn describe(event: &PlayerEvent) -> Option<Value> {
    let (state, track, position) = match event {
        PlayerEvent::Loading {
            track_id,
            position_ms,
            ..
        } => ("loading", track_id, *position_ms),
        PlayerEvent::Playing {
            track_id,
            position_ms,
            ..
        } => ("playing", track_id, *position_ms),
        PlayerEvent::Paused {
            track_id,
            position_ms,
            ..
        } => ("paused", track_id, *position_ms),
        PlayerEvent::Seeked {
            track_id,
            position_ms,
            ..
        }
        | PlayerEvent::PositionCorrection {
            track_id,
            position_ms,
            ..
        } => ("position", track_id, *position_ms),
        PlayerEvent::Unavailable { track_id, .. } => ("unavailable", track_id, 0),
        PlayerEvent::Stopped { track_id, .. } => ("stopped", track_id, 0),
        _ => return None,
    };
    Some(json!({ "state": state, "uri": track.to_uri(), "position": position }))
}

/// Stan Spotify Connect dla interfejsu: co gra na aktywnym urządzeniu (także zdalnym),
/// kolejka i lista urządzeń. Serwer wypycha go sam, więc interfejs nie musi pytać Web API.
fn connect_state(player: Option<&PlayerState>, cluster: &ClusterState, own_id: &str) -> Value {
    let devices: Vec<Value> = cluster
        .devices
        .values()
        .map(|d| {
            json!({
                "id": d.device_id,
                "name": d.device_alias,
                "type": format!("{:?}", d.device_type),
                "volume_percent": (u64::from(d.volume) * 100 / u64::from(u16::MAX)).min(100),
                "is_active": d.is_active || cluster.active_device_id.as_deref() == Some(&d.device_id),
                "is_local": d.device_id == own_id,
            })
        })
        .collect();
    let device = cluster
        .active_device_id
        .as_ref()
        .and_then(|id| devices.iter().find(|d| d["id"] == id.as_str()).cloned());
    let Some(p) = player.filter(|p| device.is_some() && !p.track.uri.is_empty()) else {
        return json!({ "track": null, "device": device, "devices": devices });
    };
    let options = p.options.as_ref();
    let repeat = match options {
        Some(o) if o.repeating_track => "track",
        Some(o) if o.repeating_context => "context",
        _ => "off",
    };
    let next: Vec<&str> = p
        .next_tracks
        .iter()
        .map(|t| t.uri.as_str())
        .filter(|u| u.starts_with("spotify:track:") || u.starts_with("spotify:episode:"))
        .take(40)
        .collect();
    json!({
        "track": p.track.uri,
        "context": (!p.context_uri.is_empty()).then_some(&p.context_uri),
        "playing": p.is_playing && !p.is_paused,
        "buffering": p.is_buffering,
        "position": p.position_as_of_timestamp,
        "timestamp": p.timestamp,
        "duration": p.duration,
        "shuffle": options.is_some_and(|o| o.shuffling_context),
        "repeat": repeat,
        "next": next,
        "device": device,
        "devices": devices,
    })
}

pub type Task = Pin<Box<dyn Future<Output = ()> + Send>>;

/// Zwraca uchwyt (z nadajnikiem końca zadania), zadanie do uruchomienia.
pub async fn start(
    config: &Config,
    access_token: String,
    equalizer: Arc<eq::Shared>,
    on_event: impl Fn(Value) + Send + 'static,
    on_connect: impl Fn(Value) + Send + 'static,
) -> Result<((Running, oneshot::Sender<()>), Task), String> {
    let session_config = SessionConfig {
        device_id: config.device_id.clone(),
        autoplay: Some(config.autoplay),
        ..SessionConfig::default()
    };
    // Pamięć podręczna dźwięku jak w Spotifast: powtórki i przeskoki nie pobierają utworu od nowa.
    // Głośności tu nie zapisujemy, bo zapamiętuje ją plik ustawień.
    let audio = crate::config::data_dir().join("cache").join("audio");
    let cache = Cache::new(None::<&std::path::Path>, None, Some(&audio), Some(AUDIO_CACHE_LIMIT))
        .map_err(|e| log::warn!("audio cache disabled: {e}"))
        .ok();
    let session = Session::new(session_config, cache);

    let mixer = Arc::new(Volume::new(level(config.volume)));
    let output_name = config.output_device.clone();
    let controls = mixer.controls();
    let output_controls = controls.clone();
    let player_config = PlayerConfig {
        bitrate: match config.bitrate {
            96 => Bitrate::Bitrate96,
            160 => Bitrate::Bitrate160,
            _ => Bitrate::Bitrate320,
        },
        normalisation: config.normalisation,
        gapless: config.gapless,
        ..PlayerConfig::default()
    };
    // głośność nakłada nasze wyjście, więc dekoder dostaje pełny sygnał
    let player = Player::new(
        player_config,
        session.clone(),
        Box::new(NoOpVolume),
        move || {
            Box::new(Output::new(output_controls, Equalizer::new(equalizer), output_name))
        },
    );
    let mut events = player.get_player_event_channel();
    let event_controls = controls.clone();
    tokio::spawn(async move {
        // po naturalnym końcu utworu nic nie ucinamy; przeskok z zewnątrz czyści kolejkę
        let mut ended = false;
        let mut request = None;
        while let Some(event) = events.recv().await {
            if let PlayerEvent::PlayRequestIdChanged { play_request_id } = event {
                request = Some(play_request_id);
                continue;
            }
            // spóźnione zdarzenia poprzedniego utworu nie mogą nadpisać bieżącego
            if let (Some(current), Some(incoming)) = (request, event.get_play_request_id())
                && current != incoming
            {
                continue;
            }
            match &event {
                PlayerEvent::EndOfTrack { .. } => ended = true,
                PlayerEvent::Loading { .. } => {
                    if !ended {
                        event_controls.flush();
                    }
                    ended = false;
                }
                PlayerEvent::Seeked { .. } => event_controls.flush(),
                PlayerEvent::Playing { .. } => ended = false,
                _ => {}
            }
            if let Some(state) = describe(&event) {
                on_event(state);
            }
        }
    });
    let connect = ConnectConfig {
        name: config.device_name.clone(),
        device_type: DeviceType::Computer,
        initial_volume: level(config.volume),
        ..ConnectConfig::default()
    };
    let handle = player.clone();
    let (spirc, task) = Spirc::new(
        connect,
        session.clone(),
        Credentials::with_access_token(access_token),
        player,
        mixer.clone(),
    )
    .await
    .map_err(|e| format!("The player could not connect to Spotify: {e}"))?;

    // Zmiany stanu Connect przychodzą seriami; oddajemy najwyżej jedną na 150 ms (najnowszą).
    let mut players = spirc.watch_player_state();
    let mut clusters = spirc.watch_cluster_state();
    let own_id = config.device_id.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                changed = players.changed() => if changed.is_err() { break },
                changed = clusters.changed() => if changed.is_err() { break },
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
            let state = {
                let player = players.borrow_and_update();
                let cluster = clusters.borrow_and_update();
                connect_state(player.as_ref(), &cluster, &own_id)
            };
            on_connect(state);
        }
    });

    let (done, finished) = oneshot::channel();
    let running = Running {
        spirc,
        session,
        mixer,
        player: handle,
        controls,
        finished,
    };
    Ok(((running, done), Box::pin(task)))
}
