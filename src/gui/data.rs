//! Odczyt danych w kształcie Web API (utwory, albumy, playlisty) i drobne formatowanie.

use serde_json::{Map, Value, json};

pub fn str_of<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

pub fn uri(v: &Value) -> &str {
    str_of(v, "uri")
}

pub fn id(v: &Value) -> &str {
    str_of(v, "id")
}

pub fn name(v: &Value) -> &str {
    str_of(v, "name")
}

pub fn duration(v: &Value) -> u64 {
    v["duration_ms"].as_u64().unwrap_or(0)
}

/// Wykonawcy utworu albo, dla odcinka, nazwa podcastu.
pub fn artists(v: &Value) -> String {
    match v["artists"].as_array() {
        Some(list) => list.iter().map(name).collect::<Vec<_>>().join(", "),
        None => str_of(&v["show"], "name").to_string(),
    }
}

/// Pierwszy wykonawca z identyfikatorem (do przejścia na jego stronę).
pub fn first_artist(v: &Value) -> Option<(&str, &str)> {
    v["artists"]
        .as_array()?
        .iter()
        .find(|a| !id(a).is_empty())
        .map(|a| (id(a), name(a)))
}

/// Okładka utworu (z albumu) albo obrazki obiektu.
pub fn images(v: &Value) -> &Value {
    if v["album"]["images"].is_array() { &v["album"]["images"] } else { &v["images"] }
}

/// Najmniejszy obrazek nie mniejszy niż `size` pikseli.
pub fn image_url(images: &Value, size: u32) -> Option<String> {
    let list = images.as_array()?;
    let width = |i: &Value| i["width"].as_u64().unwrap_or(640) as u32;
    list.iter()
        .filter(|i| width(i) >= size)
        .min_by_key(|i| width(i))
        .or_else(|| list.iter().max_by_key(|i| width(i)))
        .and_then(|i| i["url"].as_str())
        .map(str::to_string)
}

pub fn cover(v: &Value, size: u32) -> Option<String> {
    image_url(images(v), size)
}

/// `spotify:playlist:abc` → (`playlist`, `abc`).
pub fn split_uri(uri: &str) -> Option<(&str, &str)> {
    let mut parts = uri.rsplitn(3, ':');
    let id = parts.next()?;
    let kind = parts.next()?;
    Some((kind, id))
}

pub fn time(ms: u64) -> String {
    let s = ms / 1000;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

pub fn size(bytes: u64) -> String {
    if bytes >= 1_000_000 {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    } else if bytes >= 1024 {
        format!("{:.1} kB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

/// Data z `added_at` (ISO) jako `12 sty 2024`.
pub fn date(iso: &str, pl: bool) -> String {
    if iso.len() < 10 || iso.starts_with("1970") {
        return String::new();
    }
    let (y, m, d) = (&iso[..4], iso[5..7].parse::<usize>().unwrap_or(1), iso[8..10].trim_start_matches('0'));
    format!("{d} {} {y}", month(m, pl))
}

/// Skrót nazwy miesiąca (1–12).
pub fn month(m: usize, pl: bool) -> &'static str {
    const EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    const PL: [&str; 12] = ["sty", "lut", "mar", "kwi", "maj", "cze", "lip", "sie", "wrz", "paź", "lis", "gru"];
    if pl { PL[m.clamp(1, 12) - 1] } else { EN[m.clamp(1, 12) - 1] }
}

fn pick(v: &Value, keys: &[&str]) -> Value {
    let mut out = Map::new();
    for key in keys {
        if let Some(x) = v.get(*key).filter(|x| !x.is_null()) {
            out.insert((*key).to_string(), x.clone());
        }
    }
    Value::Object(out)
}

/// Tylko pola potrzebne na liście, żeby pamięć podręczna była mała.
pub fn slim(v: &Value) -> Value {
    let mut out = pick(v, &["uri", "name", "duration_ms", "explicit", "is_local", "is_playable", "added", "images", "playcount"]);
    if v["album"].is_object() {
        out["album"] = pick(&v["album"], &["id", "name", "images"]);
    }
    if let Some(list) = v["artists"].as_array() {
        out["artists"] = Value::Array(list.iter().map(|a| pick(a, &["id", "name"])).collect());
    }
    if v["show"].is_object() {
        out["show"] = pick(&v["show"], &["name"]);
    }
    out
}

/// Pozycja playlisty lub polubionych: sam utwór z datą dodania.
pub fn with_date(item: &Value) -> Option<Value> {
    let track = if item["item"].is_object() { &item["item"] } else { &item["track"] };
    if uri(track).is_empty() {
        return None;
    }
    let mut row = slim(track);
    if let Some(added) = item["added_at"].as_str() {
        row["added"] = json!(added);
    }
    Some(row)
}

pub fn playable(v: &Value) -> bool {
    v["is_local"] != true && v["is_playable"] != false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_image_and_formats() {
        let images = json!([{ "url": "a", "width": 640 }, { "url": "b", "width": 300 }, { "url": "c", "width": 64 }]);
        assert_eq!(image_url(&images, 64).as_deref(), Some("c"));
        assert_eq!(image_url(&images, 200).as_deref(), Some("b"));
        assert_eq!(image_url(&images, 1000).as_deref(), Some("a"));
        assert_eq!(time(61_000), "1:01");
        assert_eq!(time(3_661_000), "1:01:01");
        assert_eq!(split_uri("spotify:user:me:collection"), Some(("user", "collection")).map(|_| ("me", "collection")));
        assert_eq!(date("2024-01-05T10:00:00Z", true), "5 sty 2024");
    }
}
