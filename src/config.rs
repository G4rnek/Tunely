use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub client_id: String,
    pub theme: String,
    pub bitrate: u16,
    pub normalisation: bool,
    pub volume: u8,
    pub device_id: String,
    pub pinned: Vec<String>,
    pub order: Vec<String>,
    pub sort: String,
    pub collapsed: bool,
    pub grid: bool,
    pub lang: String,
    pub device_name: String,
    pub autoplay: bool,
    pub gapless: bool,
    pub eq_on: bool,
    pub eq_preamp: f32,
    pub eq_bands: Vec<f32>,
    pub eq_presets: Vec<Preset>,
    pub searches: Vec<String>,
    pub adaptive: bool,
    pub output_device: String,
    /// kolor motywu: `dynamic` (z okładki) albo nazwa koloru Pixela
    pub palette: String,
    /// suwak ziarna 0–1 (w praktyce 25–100 % siły)
    pub grain: f32,
    /// klatki na sekundę animacji grających razem z muzyką: 30, 60 albo 120
    pub fps: u16,
    /// rozmycie płynnego tła 0–1 (więcej = mniejsza rozdzielczość i mniej pracy karty)
    pub blur: f32,
    /// zamknięcie okna chowa je do ikony obok zegara
    pub tray: bool,
    /// co gra dźwięk na tym komputerze: `builtin` (librespot) albo `soloist` (program Spotify)
    pub engine: String,
    /// klucz Soloista jest zapisany (sam klucz trzyma Soloist)
    pub soloist_key: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub preamp: f32,
    pub bands: Vec<f32>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            client_id: String::new(),
            theme: "dark".into(),
            bitrate: 320,
            normalisation: false,
            volume: 70,
            device_id: String::new(),
            pinned: Vec::new(),
            order: Vec::new(),
            sort: "custom".into(),
            collapsed: false,
            grid: false,
            lang: "en".into(),
            device_name: "Tunely".into(),
            autoplay: true,
            gapless: true,
            eq_on: false,
            eq_preamp: 0.0,
            eq_bands: vec![0.0; 10],
            eq_presets: Vec::new(),
            searches: Vec::new(),
            adaptive: true,
            output_device: String::new(),
            palette: "dynamic".into(),
            grain: 0.1,
            fps: 60,
            blur: 0.0,
            tray: true,
            engine: "builtin".into(),
            soloist_key: false,
        }
    }
}

fn dir(var: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Tunely")
}

/// Linux: katalogi XDG (`~/.local/share/Tunely`, `~/.config/Tunely`).
#[cfg(not(windows))]
fn xdg(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(fallback)))
        .unwrap_or_else(std::env::temp_dir)
        .join("Tunely")
}

pub fn data_dir() -> PathBuf {
    #[cfg(windows)]
    return dir("LOCALAPPDATA");
    #[cfg(not(windows))]
    return xdg("XDG_DATA_HOME", ".local/share");
}

fn path() -> PathBuf {
    #[cfg(not(windows))]
    let _ = dir;
    #[cfg(not(windows))]
    return xdg("XDG_CONFIG_HOME", ".config").join("config.json");
    #[cfg(windows)]
    dir("APPDATA").join("config.json")
}

/// Zapisana nazwa motywu; dawnego koloru domyślnego („neutral”) nie ma już w ustawieniach, więc to szary.
pub fn palette_name(saved: &str) -> &str {
    if saved == "neutral" { "gray" } else { saved }
}

impl Config {
    pub fn equalizer(&self) -> crate::eq::Settings {
        crate::eq::Settings {
            enabled: self.eq_on,
            preamp: self.eq_preamp,
            bands: self.eq_bands.clone(),
        }
    }

    pub fn soloist(&self) -> bool {
        self.engine == "soloist"
    }

    pub fn load() -> Self {
        let p = path();
        let mut c: Config = match std::fs::read(&p) {
            Err(_) => Config::default(),
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(c) => c,
                Err(e) => {
                    // uszkodzonego pliku nie nadpisujemy: zostaje obok, żeby dało się odzyskać ustawienia
                    let stamp = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs());
                    let kept = p.with_extension(format!("broken-{stamp}.json"));
                    let _ = std::fs::rename(&p, &kept);
                    log::warn!("settings file was damaged ({e}); kept it as {}", kept.display());
                    Config::default()
                }
            },
        };
        c.palette = palette_name(&c.palette).to_string();
        c.eq_bands.resize(10, 0.0);
        c.volume = c.volume.min(100);
        c.grain = c.grain.clamp(0.0, 1.0);
        c.blur = c.blur.clamp(0.0, 1.0);
        if !matches!(c.fps, 30 | 60 | 120) {
            c.fps = 60;
        }
        if c.device_id.len() != 40 {
            let bytes: [u8; 20] = rand::random();
            c.device_id = bytes.iter().map(|b| format!("{b:02x}")).collect();
            let _ = c.save();
        }
        c
    }

    pub fn save(&self) -> Result<(), String> {
        let p = path();
        let write = || -> std::io::Result<()> {
            std::fs::create_dir_all(p.parent().unwrap())?;
            let tmp = p.with_extension("tmp");
            std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
            std::fs::rename(&tmp, &p)
        };
        write().map_err(|e| format!("Could not save settings: {e}"))
    }
}

pub fn valid_client_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}
