//! Odczyty katalogu (biblioteka, playlisty, albumy, wykonawcy) przez sesję odtwarzacza.
//!
//! To ten sam kanał, którego używają oficjalne aplikacje Spotify: nie ma limitu zapytań na
//! aplikację, więc nie trafiamy na blokady Web API. Odpowiedzi mają kształt odpowiedzi Web API,
//! dzięki czemu interfejs nie wie, skąd pochodzą dane.
//!
//! Wzorowane na odczytach Spotifast (https://github.com/crmne/spotifast, licencja MIT).

use base64::Engine as _;
use librespot_core::{FileId, Session, SpotifyUri, spotify_id::SpotifyId};
use librespot_metadata::artist::CountryTopTracks;
use librespot_metadata::image::Images;
use librespot_metadata::playlist::attribute::PlaylistAttributes;
use librespot_metadata::{Album, Artist, Episode, Metadata, Playlist, Track};
use librespot_protocol::extended_metadata::{
    BatchedEntityRequest, BatchedExtensionResponse, EntityRequest, ExtensionQuery,
};
use librespot_protocol::extension_kind::ExtensionKind;
use librespot_protocol::playlist4_external::{Item, ListItems, MetaItem, SelectedListContent};
use protobuf::{EnumOrUnknown, Message as _};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;
use std::time::Duration;

const IMAGE_HOST: &str = "https://i.scdn.co/image/";
const ROOTLIST_PAGE: usize = 500;
/// Ile profili właścicieli czytamy naraz i jak długo na nie czekamy.
const OWNERS_AT_ONCE: usize = 4;
const OWNERS_WAIT: Duration = Duration::from_secs(5);

type Reply = Result<Value, String>;

/// Błąd z kodem w stylu Web API, żeby interfejs rozpoznał 403 i 404.
fn refused(error: librespot_core::Error) -> String {
    use librespot_core::error::ErrorKind;
    match error.kind {
        ErrorKind::NotFound => "404: Not Found".into(),
        ErrorKind::PermissionDenied => "403: Forbidden".into(),
        _ => format!("Spotify session read failed: {error}"),
    }
}

fn bad(message: impl std::fmt::Display) -> String {
    format!("Spotify session read failed: {message}")
}

/// Czas w milisekundach jako data ISO 8601, tak jak ją zapisuje Web API.
fn iso(ms: i64) -> Option<String> {
    if ms <= 0 {
        return None;
    }
    let (secs, days) = (ms / 1000, ms / 86_400_000);
    // dzień cywilny z liczby dni od 1970 (algorytm Howarda Hinnanta)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let rest = secs.rem_euclid(86_400);
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    ))
}

fn non_empty(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_string())
}

fn images(list: &Images) -> Vec<Value> {
    list.iter()
        .map(|image| {
            json!({
                "url": format!("{IMAGE_HOST}{}", image.id),
                "width": u32::try_from(image.width).ok().filter(|w| *w > 0),
                "height": u32::try_from(image.height).ok().filter(|h| *h > 0),
            })
        })
        .collect()
}

/// Okładka playlisty: rozmiary, jeśli są, a inaczej jedyny obrazek, który ma każda lista.
fn playlist_images(attributes: &PlaylistAttributes) -> Vec<Value> {
    let sized: Vec<Value> = attributes
        .picture_sizes
        .iter()
        .filter_map(|picture| {
            let url = if picture.url.starts_with("http") {
                picture.url.clone()
            } else {
                format!("{IMAGE_HOST}{}", picture.url.strip_prefix("spotify:image:")?)
            };
            let width = match picture.target_name.as_str() {
                "small" => 60,
                "default" => 300,
                "large" => 640,
                _ => 0,
            };
            Some(json!({ "url": url, "width": (width > 0).then_some(width), "height": null }))
        })
        .collect();
    if !sized.is_empty() {
        return sized;
    }
    if attributes.picture.is_empty() {
        return Vec::new();
    }
    vec![json!({ "url": format!("{IMAGE_HOST}{}", FileId::from_raw(&attributes.picture)), "width": null, "height": null })]
}

fn snapshot(revision: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD_NO_PAD.encode(revision)
}

fn artist_ref(artist: &Artist) -> Value {
    json!({ "id": artist.id.to_id(), "name": artist.name, "uri": artist.id.to_uri() })
}

fn album_json(album: &Album) -> Value {
    let date = iso(album.date.as_timestamp_ms()).map(|d| d[..10].to_string());
    json!({
        "id": album.id.to_id(),
        "uri": album.id.to_uri(),
        "name": album.name,
        "images": images(&album.covers),
        "artists": album.artists.iter().map(artist_ref).collect::<Vec<_>>(),
        "release_date": date,
        "total_tracks": album.discs.iter().map(|d| d.tracks.len()).sum::<usize>(),
        "album_type": format!("{:?}", album.album_type).to_lowercase(),
    })
}

fn track_json(track: &Track) -> Value {
    json!({
        "id": track.id.to_id(),
        "uri": track.id.to_uri(),
        "name": track.name,
        "duration_ms": u32::try_from(track.duration).unwrap_or_default(),
        "explicit": track.is_explicit,
        "is_playable": true,
        "artists": track.artists.iter().map(artist_ref).collect::<Vec<_>>(),
        "album": album_json(&track.album),
    })
}

fn episode_json(episode: &Episode) -> Value {
    json!({
        "id": episode.id.to_id(),
        "uri": episode.id.to_uri(),
        "name": episode.name,
        "duration_ms": u32::try_from(episode.duration).unwrap_or_default(),
        "explicit": episode.is_explicit,
        "is_playable": true,
        "images": images(&episode.covers),
        "show": { "name": episode.show_name },
    })
}

/// Plik lokalny nie ma szczegółów do pobrania: jego opis jest w samym adresie.
fn local_json(id: &SpotifyUri, uri: String) -> Option<Value> {
    let SpotifyUri::Local { artist, album_title, track_title, duration } = id else {
        return None;
    };
    Some(json!({
        "uri": uri,
        "name": track_title,
        "duration_ms": u32::try_from(duration.as_millis()).unwrap_or(u32::MAX),
        "artists": non_empty(artist).map(|name| json!({ "name": name })).into_iter().collect::<Vec<_>>(),
        "album": non_empty(album_title).map(|name| json!({ "name": name })),
        "is_local": true,
        "is_playable": false,
    }))
}

fn page(items: Vec<Value>, total: usize, offset: usize, limit: usize) -> Value {
    let next = (offset + items.len() < total).then_some("more");
    json!({ "items": items, "total": total, "offset": offset, "limit": limit, "next": next })
}

// ── szczegóły utworów pobierane hurtem ──

fn details_request(kind: ExtensionKind, uris: &[String]) -> BatchedEntityRequest {
    let mut request = BatchedEntityRequest::new();
    for uri in uris {
        request.entity_request.push(EntityRequest {
            entity_uri: uri.clone(),
            query: vec![ExtensionQuery {
                extension_kind: EnumOrUnknown::new(kind),
                ..Default::default()
            }],
            ..Default::default()
        });
    }
    request
}

/// Szczegóły utworów i odcinków dla podanych adresów, jednym zapytaniem. Brakujący (404, 451)
/// wiersz po prostu nie ma wpisu, tak jak w Web API.
async fn playables(session: &Session, uris: &[SpotifyUri]) -> Result<HashMap<String, Value>, String> {
    let mut tracks = BTreeSet::new();
    let mut episodes = BTreeSet::new();
    for uri in uris {
        match uri {
            SpotifyUri::Track { .. } => tracks.insert(uri.to_uri()),
            SpotifyUri::Episode { .. } => episodes.insert(uri.to_uri()),
            _ => continue,
        };
    }
    let mut found = HashMap::new();
    for (kind, set) in [(ExtensionKind::TRACK_V4, tracks), (ExtensionKind::EPISODE_V4, episodes)] {
        if set.is_empty() {
            continue;
        }
        let asked: Vec<String> = set.into_iter().collect();
        let response = session
            .spclient()
            .get_extended_metadata(details_request(kind, &asked))
            .await
            .map_err(bad)?;
        read_playables(kind, &response, &mut found)?;
    }
    Ok(found)
}

fn read_playables(
    kind: ExtensionKind,
    response: &BatchedExtensionResponse,
    found: &mut HashMap<String, Value>,
) -> Result<(), String> {
    for array in &response.extended_metadata {
        if !matches!(array.header.provider_error_status, 0 | 200) {
            return Err(bad(format!("metadata provider answered {}", array.header.provider_error_status)));
        }
        if array.extension_kind.enum_value() != Ok(kind) {
            continue;
        }
        for data in &array.extension_data {
            match data.header.status_code {
                0 | 200 => {}
                404 | 451 => continue,
                code => return Err(bad(format!("{} answered {code}", data.entity_uri))),
            }
            let Some(any) = data.extension_data.as_ref() else {
                continue;
            };
            let value = if kind == ExtensionKind::TRACK_V4 {
                librespot_protocol::metadata::Track::parse_from_bytes(&any.value)
                    .ok()
                    .and_then(|m| Track::try_from(&m).ok())
                    .map(|t| track_json(&t))
            } else {
                librespot_protocol::metadata::Episode::parse_from_bytes(&any.value)
                    .ok()
                    .and_then(|m| Episode::try_from(&m).ok())
                    .map(|e| episode_json(&e))
            };
            if let Some(value) = value {
                found.insert(data.entity_uri.clone(), value);
            }
        }
    }
    Ok(())
}

/// Albumy (nazwa, okładka, wykonawcy, data) dla podanych adresów, jednym zapytaniem.
async fn albums(session: &Session, uris: &[String]) -> Result<HashMap<String, Value>, String> {
    if uris.is_empty() {
        return Ok(HashMap::new());
    }
    let response = session
        .spclient()
        .get_extended_metadata(details_request(ExtensionKind::ALBUM_V4, uris))
        .await
        .map_err(bad)?;
    let mut found = HashMap::new();
    for array in &response.extended_metadata {
        if array.extension_kind.enum_value() != Ok(ExtensionKind::ALBUM_V4) {
            continue;
        }
        for data in &array.extension_data {
            if !matches!(data.header.status_code, 0 | 200) {
                continue;
            }
            let Some(any) = data.extension_data.as_ref() else {
                continue;
            };
            if let Some(album) = librespot_protocol::metadata::Album::parse_from_bytes(&any.value)
                .ok()
                .and_then(|m| Album::try_from(&m).ok())
            {
                found.insert(data.entity_uri.clone(), album_json(&album));
            }
        }
    }
    Ok(found)
}

/// Utwory i odcinki po adresach `spotify:`, w kolejności podanej, w kształcie `/tracks?ids=`.
/// Brakujące pozycje są `null`, jak w Web API.
pub async fn tracks(session: &Session, uris: &[String]) -> Reply {
    let parsed: Vec<SpotifyUri> = uris
        .iter()
        .filter_map(|u| SpotifyUri::from_uri(u).ok())
        .collect();
    let found = playables(session, &parsed).await?;
    let list: Vec<Value> = uris
        .iter()
        .map(|u| found.get(u).cloned().unwrap_or(Value::Null))
        .collect();
    Ok(json!({ "tracks": list }))
}

/// Tekst utworu z serwerów Spotify (ten sam, co w oficjalnych aplikacjach).
/// Wynik: `{ synced, lines: [{ at, text }] }` albo `None`, gdy Spotify go nie ma.
pub async fn lyrics(session: &Session, uri: &str) -> Option<Value> {
    let SpotifyUri::Track { id } = SpotifyUri::from_uri(uri).ok()? else {
        return None;
    };
    let bytes = session.spclient().get_lyrics(&id).await.ok()?;
    let json: Value = serde_json::from_slice(&bytes).ok()?;
    let lyrics = json.get("lyrics")?;
    let synced = lyrics["syncType"].as_str() == Some("LINE_SYNCED");
    let lines: Vec<Value> = lyrics["lines"]
        .as_array()?
        .iter()
        .map(|line| {
            let at = line["startTimeMs"]
                .as_str()
                .and_then(|s| s.parse::<u64>().ok())
                .or_else(|| line["startTimeMs"].as_u64())
                .unwrap_or(0);
            let text = line["words"].as_str().unwrap_or_default().trim();
            json!({ "at": at, "text": if text.is_empty() { "♪" } else { text } })
        })
        .collect();
    (!lines.is_empty()).then(|| json!({ "synced": synced, "lines": lines, "source": "Spotify" }))
}

// ── profil użytkownika ──

static NAMES: Mutex<Option<HashMap<String, Option<String>>>> = Mutex::new(None);

/// Nazwa wyświetlana i zdjęcie użytkownika z jego profilu. Wynik zostaje w pamięci.
pub async fn user_profile(session: &Session, user_id: &str) -> Option<(Option<String>, Option<String>)> {
    let bytes = session.spclient().get_user_profile(user_id, Some(0), Some(0)).await.ok()?;
    let json: Value = serde_json::from_slice(&bytes).ok()?;
    let text = |key: &str| json.get(key).and_then(Value::as_str).filter(|v| !v.is_empty()).map(str::to_string);
    Some((text("name"), text("image_url")))
}

/// Użytkownik zalogowany w sesji, w kształcie odpowiedzi `/me`.
pub async fn me(session: &Session) -> Reply {
    let id = session.username();
    let profile = user_profile(session, &id).await;
    let (name, image) = profile.unwrap_or((None, None));
    Ok(json!({
        "id": id,
        "display_name": name.unwrap_or_else(|| id.clone()),
        "images": image.map(|url| vec![json!({ "url": url })]).unwrap_or_default(),
    }))
}

/// Nazwy właścicieli podanych playlist, po kilka naraz i w ograniczonym czasie.
async fn owner_names(session: &Session, owners: BTreeSet<String>) -> HashMap<String, String> {
    let mut names = HashMap::new();
    let mut ask = Vec::new();
    {
        let mut cache = NAMES.lock().unwrap();
        let cache = cache.get_or_insert_with(HashMap::new);
        for owner in owners.into_iter().filter(|o| o != "spotify").take(100) {
            match cache.get(&owner) {
                Some(Some(name)) => {
                    names.insert(owner, name.clone());
                }
                Some(None) => {}
                None => ask.push(owner),
            }
        }
    }
    let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(OWNERS_AT_ONCE));
    let mut reads = tokio::task::JoinSet::new();
    for owner in ask {
        let (session, slots) = (session.clone(), slots.clone());
        reads.spawn(async move {
            let _slot = slots.acquire_owned().await.ok()?;
            let name = user_profile(&session, &owner).await.and_then(|p| p.0);
            Some((owner, name))
        });
    }
    let _ = tokio::time::timeout(OWNERS_WAIT, async {
        while let Some(read) = reads.join_next().await {
            if let Ok(Some((owner, name))) = read {
                NAMES.lock().unwrap().get_or_insert_with(HashMap::new).insert(owner.clone(), name.clone());
                if let Some(name) = name {
                    names.insert(owner, name);
                }
            }
        }
    })
    .await;
    names
}

fn owner_json(id: Option<&str>, names: &HashMap<String, String>) -> Value {
    let name = id.map(|id| match id {
        "spotify" => "Spotify".to_string(),
        other => names.get(other).cloned().unwrap_or_else(|| other.to_string()),
    });
    json!({ "id": id, "display_name": name, "uri": id.map(|id| format!("spotify:user:{id}")) })
}

// ── biblioteka ──

async fn rootlist(session: &Session) -> Result<Vec<ListItems>, String> {
    let mut pages = Vec::new();
    let mut from = 0usize;
    loop {
        let bytes = session
            .spclient()
            .get_rootlist(from, Some(ROOTLIST_PAGE))
            .await
            .map_err(|e| bad(format!("rootlist: {e}")))?;
        let response = SelectedListContent::parse_from_bytes(&bytes).map_err(bad)?;
        let length = response.has_length().then(|| usize::try_from(response.length()).unwrap_or_default());
        let Some(contents) = response.contents.into_option() else {
            if length.is_some_and(|length| length > from) {
                return Err(bad(format!("rootlist answered no rows at {from}")));
            }
            break;
        };
        let truncated = contents.truncated();
        if truncated && contents.items.is_empty() {
            return Err(bad("rootlist answered an empty page marked as cut short"));
        }
        let count = contents.items.len();
        pages.push(contents);
        if !truncated {
            break;
        }
        from += count;
    }
    Ok(pages)
}

fn library_row(item: &Item, meta: &MetaItem) -> Option<(Value, Option<String>)> {
    let id = item.uri().strip_prefix("spotify:playlist:")?;
    if !matches!(meta.status_code(), 0 | 200) {
        return None;
    }
    let attributes = PlaylistAttributes::try_from(&*meta.attributes).ok()?;
    let owner = non_empty(meta.owner_username());
    let value = json!({
        "id": id,
        "uri": item.uri(),
        "name": attributes.name,
        "description": non_empty(&attributes.description),
        "images": playlist_images(&attributes),
        "collaborative": attributes.is_collaborative,
        "snapshot_id": meta.has_revision().then(|| snapshot(meta.revision())),
        "items": { "total": meta.has_length().then(|| u32::try_from(meta.length()).unwrap_or_default()) },
    });
    Some((value, owner))
}

/// Playlisty konta w kolejności Spotify, w kształcie odpowiedzi `/me/playlists`.
pub async fn library(session: &Session) -> Reply {
    let pages = rootlist(session).await?;
    let mut rows = Vec::new();
    for page in &pages {
        if page.meta_items.len() != page.items.len() {
            return Err(bad("rootlist page came without the details of its rows"));
        }
        for (item, meta) in page.items.iter().zip(&page.meta_items) {
            if let Some(row) = library_row(item, meta) {
                // puste playlisty Spotify (np. DJ) to nie listy utworów, Web API też ich nie podaje
                let empty = row.0["items"]["total"].as_u64().unwrap_or(0) == 0;
                if !(empty && row.1.as_deref() == Some("spotify")) {
                    rows.push(row);
                }
            }
        }
    }
    let owners: BTreeSet<String> = rows.iter().filter_map(|(_, owner)| owner.clone()).collect();
    let names = owner_names(session, owners).await;
    let items: Vec<Value> = rows
        .into_iter()
        .map(|(mut value, owner)| {
            value["owner"] = owner_json(owner.as_deref(), &names);
            value
        })
        .collect();
    let total = items.len();
    Ok(json!({ "items": items, "total": total, "offset": 0, "limit": total, "next": null }))
}

// ── playlisty ──

fn playlist_uri(id: &str) -> Result<SpotifyUri, String> {
    Ok(SpotifyUri::Playlist { id: SpotifyId::from_base62(id).map_err(bad)?, user: None })
}

fn owner_of(list: &Playlist) -> Option<String> {
    match &list.id {
        SpotifyUri::Playlist { user: Some(user), .. } => non_empty(user),
        _ => None,
    }
}

/// Nagłówek playlisty, w kształcie odpowiedzi `/playlists/{id}`.
pub async fn playlist(session: &Session, id: &str) -> Reply {
    let list = Playlist::get_range(session, &playlist_uri(id)?, 0, 0).await.map_err(refused)?;
    let owner = owner_of(&list);
    let names = match &owner {
        Some(owner) => owner_names(session, BTreeSet::from([owner.clone()])).await,
        None => HashMap::new(),
    };
    Ok(json!({
        "id": id,
        "uri": format!("spotify:playlist:{id}"),
        "name": list.attributes.name,
        "description": non_empty(&list.attributes.description),
        "images": playlist_images(&list.attributes),
        "owner": owner_json(owner.as_deref(), &names),
        "collaborative": list.attributes.is_collaborative,
        "snapshot_id": snapshot(&list.revision),
        "items": { "total": list.length },
    }))
}

/// Strona wierszy playlisty z datą dodania i szczegółami utworów.
pub async fn playlist_items(session: &Session, id: &str, offset: usize, limit: usize) -> Reply {
    let list = Playlist::get_range(session, &playlist_uri(id)?, offset, limit).await.map_err(refused)?;
    let total = usize::try_from(list.length).unwrap_or_default();
    let all = &list.contents.items;
    let position = usize::try_from(list.contents.position).unwrap_or_default();
    let start = offset.saturating_sub(position).min(all.len());
    let rows = &all[start..start.saturating_add(limit).min(all.len())];
    if rows.len() < limit && offset + rows.len() < total {
        return Err(bad(format!("window at {offset} answered {} rows of {total}", rows.len())));
    }
    let uris: Vec<SpotifyUri> = rows.iter().map(|row| row.id.clone()).collect();
    let found = playables(session, &uris).await?;
    let items = rows
        .iter()
        .map(|row| {
            let uri = row.id.to_uri();
            let track = found.get(&uri).cloned().or_else(|| local_json(&row.id, uri));
            json!({
                "added_at": iso(row.attributes.timestamp.as_timestamp_ms()),
                "added_by": non_empty(&row.attributes.added_by).map(|id| json!({ "id": id })),
                "is_local": matches!(row.id, SpotifyUri::Local { .. }),
                "track": track,
            })
        })
        .collect();
    Ok(page(items, total, offset, limit))
}

// ── albumy ──

fn album_uri(id: &str) -> Result<SpotifyUri, String> {
    Ok(SpotifyUri::Album { id: SpotifyId::from_base62(id).map_err(bad)? })
}

pub async fn album(session: &Session, id: &str) -> Reply {
    let album = Album::get(session, &album_uri(id)?).await.map_err(refused)?;
    Ok(album_json(&album))
}

pub async fn album_tracks(session: &Session, id: &str, offset: usize, limit: usize) -> Reply {
    let album = Album::get(session, &album_uri(id)?).await.map_err(refused)?;
    let all: Vec<SpotifyUri> = album.discs.iter().flat_map(|d| d.tracks.iter().cloned()).collect();
    let slice: Vec<SpotifyUri> = all.iter().skip(offset).take(limit).cloned().collect();
    let found = playables(session, &slice).await?;
    let items = slice.iter().filter_map(|uri| found.get(&uri.to_uri()).cloned()).collect();
    Ok(page(items, all.len(), offset, limit))
}

// ── wykonawcy ──

fn artist_uri(id: &str) -> Result<SpotifyUri, String> {
    Ok(SpotifyUri::Artist { id: SpotifyId::from_base62(id).map_err(bad)? })
}

fn top_uris(top: &CountryTopTracks, country: &str) -> Vec<SpotifyUri> {
    top.iter()
        .find(|t| t.country == country)
        .or_else(|| top.iter().find(|t| t.country.is_empty() || t.country == "ZZ"))
        .map(|t| t.tracks.iter().take(10).cloned().collect())
        .unwrap_or_default()
}

pub async fn artist(session: &Session, id: &str) -> Reply {
    let artist = Artist::get(session, &artist_uri(id)?).await.map_err(refused)?;
    let portraits = if artist.portraits.is_empty() {
        artist.portrait_group.clone()
    } else {
        artist.portraits.clone()
    };
    Ok(json!({
        "id": id,
        "uri": format!("spotify:artist:{id}"),
        "name": artist.name,
        "images": images(&portraits),
        "genres": [],
    }))
}

pub async fn artist_top_tracks(session: &Session, id: &str) -> Reply {
    let artist = Artist::get(session, &artist_uri(id)?).await.map_err(refused)?;
    let uris = top_uris(&artist.top_tracks, &session.country());
    let found = playables(session, &uris).await?;
    let tracks: Vec<Value> = uris.iter().filter_map(|uri| found.get(&uri.to_uri()).cloned()).collect();
    Ok(json!({ "tracks": tracks }))
}

/// Wydawnictwa wykonawcy (albumy i single), strona po stronie.
pub async fn artist_albums(session: &Session, id: &str, offset: usize, limit: usize) -> Reply {
    let artist = Artist::get(session, &artist_uri(id)?).await.map_err(refused)?;
    let all: Vec<String> = artist
        .albums_current()
        .chain(artist.singles_current())
        .map(SpotifyUri::to_uri)
        .collect();
    let slice: Vec<String> = all.iter().skip(offset).take(limit).cloned().collect();
    let found = albums(session, &slice).await?;
    let items = slice.iter().filter_map(|uri| found.get(uri).cloned()).collect();
    Ok(page(items, all.len(), offset, limit))
}

/// Statystyki wykonawcy z zapytania, którego używa sam Spotify (nie ma ich w Web API): miesięczni
/// słuchacze, obserwujący i liczba odtworzeń popularnych utworów. Błąd nie psuje strony wykonawcy:
/// po prostu nie ma liczb.
pub async fn artist_stats(session: &Session, http: &reqwest::Client, id: &str) -> Option<Value> {
    const OVERVIEW_HASH: &str = "4bc52527bb77a5f8bbb9afe491e9aa725698d29ab73bff58d49169ee29800167";
    let login = session.login5().auth_token().await.ok()?;
    let client_token = session.spclient().client_token().await.ok()?;
    let query = json!({
        "operationName": "queryArtistOverview",
        "variables": { "uri": format!("spotify:artist:{id}"), "locale": "", "includePrerelease": true },
        "extensions": { "persistedQuery": { "version": 1, "sha256Hash": OVERVIEW_HASH } },
    });
    let response = http
        .post("https://api-partner.spotify.com/pathfinder/v2/query")
        .bearer_auth(&login.access_token)
        .header("client-token", client_token)
        .json(&query)
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let body: Value = response.json().await.ok()?;
    let number = |v: Option<&Value>| match v? {
        Value::String(text) => text.replace([',', ' '], "").parse::<u64>().ok(),
        other => other.as_u64(),
    };
    let stats = body.pointer("/data/artistUnion/stats")?;
    let mut plays = serde_json::Map::new();
    for item in body.pointer("/data/artistUnion/discography/topTracks/items")?.as_array()? {
        let track = &item["track"];
        if let (Some(uri), Some(n)) = (track["uri"].as_str(), number(track.get("playcount"))) {
            plays.insert(uri.to_string(), json!(n));
        }
    }
    Some(json!({
        "monthly_listeners": number(stats.get("monthlyListeners")),
        "followers": number(stats.get("followers")),
        "playcounts": plays,
    }))
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_written_like_the_web_api() {
        assert_eq!(iso(1_700_000_000_000).as_deref(), Some("2023-11-14T22:13:20Z"));
        assert_eq!(iso(0), None);
        assert_eq!(iso(951_782_400_000).as_deref(), Some("2000-02-29T00:00:00Z"));
    }

    #[test]
    fn pages_say_when_more_follows() {
        assert!(page(vec![json!(1)], 3, 0, 1)["next"].is_string());
        assert!(page(vec![json!(1)], 1, 0, 1)["next"].is_null());
    }
}
