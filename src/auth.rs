//! Logowanie OAuth PKCE: bez Client Secret, token odświeżania w Menedżerze poświadczeń Windows.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;
use url::Url;

pub struct Profile {
    /// Nazwa wpisu w Menedżerze poświadczeń.
    pub key: &'static str,
    pub port: u16,
    pub scopes: &'static str,
}

/// Biblioteka i sterowanie przez Web API, z Client ID użytkownika.
pub const WEB: Profile = Profile {
    key: "web",
    // 8989 zajmuje Spotifast; przy obu aplikacjach logowania by się gryzły
    port: 8990,
    scopes: "user-read-private user-library-read user-library-modify playlist-read-private \
             playlist-read-collaborative playlist-modify-private playlist-modify-public \
             user-follow-read user-follow-modify user-read-playback-state \
             user-modify-playback-state user-read-currently-playing user-read-recently-played \
             user-top-read",
};

/// Odtwarzanie przez librespot wymaga osobnej zgody dla jego Client ID.
pub const PLAYER: Profile = Profile {
    key: "player",
    port: 8898,
    scopes: "streaming user-read-private user-read-playback-state user-modify-playback-state \
             user-read-currently-playing user-library-read playlist-read-private \
             playlist-read-collaborative app-remote-control",
};

pub const PLAYER_CLIENT_ID: &str = "65b708073fc0480ea92a077233ca87bd";

pub const LOGGED_OUT: &str = "Session expired, please sign in again.";

impl Profile {
    pub fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}/login", self.port)
    }

    fn entry(&self) -> Result<keyring::Entry, String> {
        keyring::Entry::new("Tunely", self.key).map_err(|e| e.to_string())
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: u64,
}

struct Access {
    token: String,
    expires: Instant,
}

pub struct Auth {
    profile: &'static Profile,
    access: Mutex<Option<Access>>,
}

/// Nowe logowanie unieważnia poprzednie oczekujące na przeglądarkę.
static LOGIN_GENERATION: AtomicU64 = AtomicU64::new(0);

pub fn cancel_login() {
    LOGIN_GENERATION.fetch_add(1, Ordering::SeqCst);
}

impl Auth {
    pub fn new(profile: &'static Profile) -> Self {
        Self {
            profile,
            access: Mutex::new(None),
        }
    }

    pub fn has_login(&self) -> bool {
        self.profile
            .entry()
            .and_then(|e| e.get_password().map_err(|e| e.to_string()))
            .is_ok()
    }

    pub async fn logout(&self) {
        let mut access = self.access.lock().await;
        *access = None;
        if let Ok(e) = self.profile.entry() {
            let _ = e.delete_credential();
        }
    }

    pub async fn login(&self, http: &reqwest::Client, client_id: &str) -> Result<(), String> {
        let generation = LOGIN_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
        let verifier = URL_SAFE_NO_PAD.encode(rand::random::<[u8; 48]>());
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let state = URL_SAFE_NO_PAD.encode(rand::random::<[u8; 16]>());
        let redirect = self.profile.redirect_uri();
        let url = Url::parse_with_params(
            "https://accounts.spotify.com/authorize",
            [
                ("client_id", client_id),
                ("response_type", "code"),
                ("redirect_uri", redirect.as_str()),
                ("scope", self.profile.scopes),
                ("state", state.as_str()),
                ("code_challenge_method", "S256"),
                ("code_challenge", challenge.as_str()),
            ],
        )
        .map_err(|e| e.to_string())?;

        let listener = bind(self.profile.port, generation).await?;
        open::that(url.as_str()).map_err(|e| format!("Could not open the browser: {e}"))?;
        let code = tokio::task::spawn_blocking(move || wait_for_code(listener, &state, generation))
            .await
            .map_err(|e| e.to_string())??;

        let token = request_token(
            http,
            &[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("redirect_uri", &redirect),
                ("client_id", client_id),
                ("code_verifier", &verifier),
            ],
        )
        .await?;
        let mut access = self.access.lock().await;
        self.store(&mut access, token)
    }

    /// Zwraca ważny token dostępu, w razie potrzeby go odświeżając.
    pub async fn token(&self, http: &reqwest::Client, client_id: &str) -> Result<String, String> {
        let mut access = self.access.lock().await;
        if let Some(a) = access.as_ref()
            && a.expires > Instant::now()
        {
            return Ok(a.token.clone());
        }
        let refresh = self
            .profile
            .entry()?
            .get_password()
            .map_err(|_| LOGGED_OUT.to_string())?;
        let result = request_token(
            http,
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", &refresh),
                ("client_id", client_id),
            ],
        )
        .await;
        match result {
            Ok(token) => {
                let value = token.access_token.clone();
                self.store(&mut access, token)?;
                Ok(value)
            }
            Err(e) if e.contains("invalid_grant") => {
                *access = None;
                let _ = self.profile.entry()?.delete_credential();
                Err(LOGGED_OUT.into())
            }
            Err(e) => Err(e),
        }
    }

    /// Wymusza odświeżenie przy następnym użyciu (po odpowiedzi 401).
    pub async fn expire(&self) {
        *self.access.lock().await = None;
    }

    fn store(&self, access: &mut Option<Access>, t: TokenResponse) -> Result<(), String> {
        if let Some(refresh) = &t.refresh_token {
            self.profile
                .entry()?
                .set_password(refresh)
                .map_err(|e| format!("Could not save the sign-in: {e}"))?;
        }
        *access = Some(Access {
            token: t.access_token,
            expires: Instant::now() + Duration::from_secs(t.expires_in.saturating_sub(60)),
        });
        Ok(())
    }
}

async fn request_token(
    http: &reqwest::Client,
    form: &[(&str, &str)],
) -> Result<TokenResponse, String> {
    let response = http
        .post("https://accounts.spotify.com/api/token")
        .form(form)
        .send()
        .await
        .map_err(|e| format!("Cannot reach Spotify: {e}"))?;
    let status = response.status();
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        return Err(format!("Spotify rejected the sign-in ({status}): {body}"));
    }
    response.json().await.map_err(|e| e.to_string())
}

/// Poprzednie logowanie zwalnia port chwilę po anulowaniu, stąd kilka prób.
async fn bind(port: u16, generation: u64) -> Result<TcpListener, String> {
    let mut last = String::new();
    for _ in 0..10 {
        match TcpListener::bind(("127.0.0.1", port)) {
            Ok(l) => return Ok(l),
            Err(e) => last = e.to_string(),
        }
        if LOGIN_GENERATION.load(Ordering::SeqCst) != generation {
            break;
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    Err(format!("Port {port} is used by another program: {last}"))
}

fn wait_for_code(listener: TcpListener, state: &str, generation: u64) -> Result<String, String> {
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(300);
    while Instant::now() < deadline {
        if LOGIN_GENERATION.load(Ordering::SeqCst) != generation {
            return Err("Sign-in cancelled.".into());
        }
        match listener.accept() {
            Ok((stream, _)) => {
                if let Some(result) = handle(stream, state) {
                    return result;
                }
            }
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    Err("Timed out waiting for the browser sign-in.".into())
}

/// `None` oznacza żądanie niezwiązane z logowaniem (np. favicon lub zły `state`).
fn handle(mut stream: TcpStream, state: &str) -> Option<Result<String, String>> {
    stream.set_nonblocking(false).ok()?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .ok()?;
    let mut buf = [0u8; 4096];
    let mut len = 0;
    while len < buf.len() && !buf[..len].windows(2).any(|w| w == b"\r\n") {
        match stream.read(&mut buf[len..]) {
            Ok(0) | Err(_) => break,
            Ok(n) => len += n,
        }
    }
    let line = String::from_utf8_lossy(&buf[..len]);
    let target = line.split_whitespace().nth(1)?;
    let url = Url::parse("http://127.0.0.1").ok()?.join(target).ok()?;
    let get = |name: &str| {
        url.query_pairs()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.into_owned())
    };
    if url.path() != "/login" || get("state").as_deref() != Some(state) {
        let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return None;
    }
    let result = match get("code") {
        Some(code) => Ok(code),
        None => Err(format!(
            "Spotify did not grant access: {}",
            get("error").unwrap_or_else(|| "no code".into())
        )),
    };
    let message = if result.is_ok() {
        "Done! You can close this tab and return to Tunely."
    } else {
        "Sign-in failed. Return to Tunely and try again."
    };
    let body = format!(
        "<!doctype html><meta charset=utf-8><title>Tunely</title><body style=\"background:#262624;color:#f5f4ee;font:18px system-ui;display:grid;place-items:center;height:90vh\"><p>{message}</p>"
    );
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(request: &str) -> Option<Result<String, String>> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        client.write_all(request.as_bytes()).unwrap();
        let (server, _) = listener.accept().unwrap();
        handle(server, "abc")
    }

    #[test]
    fn accepts_code_only_with_matching_state() {
        let ok = roundtrip("GET /login?code=xyz&state=abc HTTP/1.1\r\n\r\n");
        assert_eq!(ok, Some(Ok("xyz".into())));
        assert!(roundtrip("GET /login?code=xyz&state=zle HTTP/1.1\r\n\r\n").is_none());
        assert!(roundtrip("GET /favicon.ico HTTP/1.1\r\n\r\n").is_none());
        let denied = roundtrip("GET /login?error=access_denied&state=abc HTTP/1.1\r\n\r\n");
        assert!(matches!(denied, Some(Err(_))));
    }
}
