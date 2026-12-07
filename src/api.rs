use crate::auth::Auth;
use crate::storage;
use reqwest::{Method, StatusCode, header};
use serde_json::Value;
use std::time::Duration;
use url::Url;

/// Przyjmuje wyłącznie ścieżki Web API, więc token nie trafi pod inny adres.
fn endpoint(path: &str) -> Result<Url, String> {
    let bad = || format!("API path not allowed: {path}");
    if !path.starts_with('/') {
        return Err(bad());
    }
    let url = Url::parse(&format!("https://api.spotify.com/v1{path}")).map_err(|_| bad())?;
    if url.host_str() != Some("api.spotify.com") || !url.path().starts_with("/v1/") {
        return Err(bad());
    }
    Ok(url)
}

fn limited(wait: u64) -> String {
    format!("429: Spotify rate limit. Retry in {wait} s.")
}

pub async fn call(
    http: &reqwest::Client,
    auth: &Auth,
    client_id: &str,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<Value, String> {
    let method = match method {
        "GET" => Method::GET,
        "PUT" => Method::PUT,
        "POST" => Method::POST,
        "DELETE" => Method::DELETE,
        _ => return Err("Method not allowed".into()),
    };
    let url = endpoint(path)?;
    // w trakcie limitu nie wysyłamy nic, żeby go nie przedłużać
    let wait = storage::blocked_for();
    if wait > 0 {
        return Err(limited(wait));
    }
    for attempt in 0..3 {
        let token = auth.token(http, client_id).await?;
        let mut request = http.request(method.clone(), url.clone()).bearer_auth(token);
        if let Some(body) = body {
            request = request.json(body);
        } else if method != Method::GET {
            request = request.header(header::CONTENT_LENGTH, 0).body("");
        }
        let response = request
            .send()
            .await
            .map_err(|e| format!("Cannot reach Spotify: {e}"))?;
        let status = response.status();

        if status == StatusCode::UNAUTHORIZED && attempt == 0 {
            auth.expire().await;
            continue;
        }
        if status == StatusCode::TOO_MANY_REQUESTS {
            let wait: u64 = response
                .headers()
                .get(header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok()?.parse().ok())
                .unwrap_or(2);
            // krótki limit: jedno szybkie ponowienie; dłuższego nie czekamy (wyszukiwanie ma odpowiadać od razu)
            if wait <= 2 && attempt < 1 {
                tokio::time::sleep(Duration::from_secs(wait.max(1))).await;
                continue;
            }
            storage::block_for(wait);
            return Err(limited(wait));
        }
        let text = response.text().await.map_err(|e| e.to_string())?;
        // sterowanie odtwarzaniem potrafi zwrócić 200 z treścią niebędącą JSON-em
        let json: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if status.is_success() {
            return Ok(json);
        }
        let message = json["error"]["message"]
            .as_str()
            .unwrap_or_else(|| status.canonical_reason().unwrap_or("error"));
        return Err(format!("{}: {message}", status.as_u16()));
    }
    Err("Spotify is not responding.".into())
}

/// Teksty z LRCLIB (https://lrclib.net), otwartej bazy bez klucza.
pub async fn lyrics(
    http: &reqwest::Client,
    artist: &str,
    title: &str,
    album: &str,
    duration: u64,
) -> Result<Value, String> {
    let duration = duration.to_string();
    let exact = Url::parse_with_params(
        "https://lrclib.net/api/get",
        [
            ("artist_name", artist),
            ("track_name", title),
            ("album_name", album),
            ("duration", duration.as_str()),
        ],
    )
    .map_err(|e| e.to_string())?;
    let response = http.get(exact).send().await.map_err(|e| e.to_string())?;
    if response.status().is_success() {
        let found: Value = response.json().await.map_err(|e| e.to_string())?;
        return Ok(normalise(&found));
    }
    if response.status() != StatusCode::NOT_FOUND {
        return Err(format!("LRCLIB: {}", response.status()));
    }
    let search = Url::parse_with_params(
        "https://lrclib.net/api/search",
        [("artist_name", artist), ("track_name", title)],
    )
    .map_err(|e| e.to_string())?;
    let found: Vec<Value> = http
        .get(search)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    // tylko wersje o zbliżonej długości, inaczej synchronizacja się rozjedzie
    let wanted: f64 = duration.parse().unwrap_or(0.0);
    Ok(found
        .iter()
        .find(|v| (v["duration"].as_f64().unwrap_or(0.0) - wanted).abs() <= 3.0)
        .map_or(Value::Null, normalise))
}

/// Odpowiedź LRCLIB w kształcie wspólnym z tekstami Spotify: `{ synced, lines: [{ at, text }] }`.
fn normalise(found: &Value) -> Value {
    let mut lines = Vec::new();
    for raw in found["syncedLyrics"].as_str().unwrap_or_default().lines() {
        // [mm:ss.xx] tekst
        let Some(rest) = raw.strip_prefix('[') else { continue };
        let Some((stamp, text)) = rest.split_once(']') else { continue };
        let Some((m, s)) = stamp.split_once(':') else { continue };
        let (Ok(m), Ok(s)) = (m.parse::<f64>(), s.parse::<f64>()) else { continue };
        let text = text.trim();
        lines.push(serde_json::json!({
            "at": ((m * 60.0 + s) * 1000.0) as u64,
            "text": if text.is_empty() { "♪" } else { text },
        }));
    }
    if !lines.is_empty() {
        return serde_json::json!({ "synced": true, "lines": lines, "source": "LRCLIB" });
    }
    let plain: Vec<Value> = found["plainLyrics"]
        .as_str()
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::json!({ "at": 0, "text": l }))
        .collect();
    serde_json::json!({
        "synced": false,
        "lines": plain,
        "instrumental": found["instrumental"].as_bool().unwrap_or(false),
        "source": "LRCLIB",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_stays_on_spotify_api() {
        assert!(endpoint("/me/player").is_ok());
        assert!(endpoint("/search?q=a%26b&type=track").is_ok());
        assert!(endpoint("https://evil.example/").is_err());
        assert!(endpoint("/../../evil").is_err());
        assert_eq!(
            endpoint("//evil.example/x").unwrap().host_str(),
            Some("api.spotify.com")
        );
    }

    #[test]
    fn lrclib_lyrics_become_timed_lines() {
        let synced = normalise(&serde_json::json!({ "syncedLyrics": "[00:01.50] Hello\n[01:02.00]\nbroken line" }));
        assert_eq!(synced["synced"], true);
        assert_eq!(synced["lines"][0]["at"], 1500);
        assert_eq!(synced["lines"][0]["text"], "Hello");
        assert_eq!(synced["lines"][1]["at"], 62_000);
        assert_eq!(synced["lines"][1]["text"], "♪");
        assert_eq!(synced["lines"].as_array().map(Vec::len), Some(2));

        let plain = normalise(&serde_json::json!({ "plainLyrics": "a\nb", "instrumental": false }));
        assert_eq!(plain["synced"], false);
        assert_eq!(plain["lines"].as_array().map(Vec::len), Some(2));

        let none = normalise(&serde_json::json!({ "instrumental": true }));
        assert_eq!(none["instrumental"], true);
    }
}
