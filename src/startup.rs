//! Uruchamianie razem z systemem: w Windows klucz Run bieżącego użytkownika,
//! w Linuksie plik `~/.config/autostart/tunely.desktop` (standard XDG).

pub const MINIMIZED: &str = "--minimized";

#[cfg(windows)]
mod imp {
    use super::MINIMIZED;
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "Tunely";

    pub fn get() -> &'static str {
        let value: Result<String, _> = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(RUN)
            .and_then(|k| k.get_value(NAME));
        match value {
            Ok(v) if v.ends_with(MINIMIZED) => "minimized",
            Ok(_) => "window",
            Err(_) => "off",
        }
    }

    pub fn set(mode: &str) -> Result<(), String> {
        let fail = |e: std::io::Error| e.to_string();
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey(RUN)
            .map_err(fail)?;
        let exe = std::env::current_exe().map_err(fail)?;
        let command = format!("\"{}\"", exe.display());
        match mode {
            "window" => key.set_value(NAME, &command).map_err(fail),
            "minimized" => key
                .set_value(NAME, &format!("{command} {MINIMIZED}"))
                .map_err(fail),
            _ => match key.delete_value(NAME) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(fail(e)),
                _ => Ok(()),
            },
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::MINIMIZED;
    use std::path::PathBuf;

    fn file() -> Option<PathBuf> {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
        Some(config.join("autostart").join("tunely.desktop"))
    }

    pub fn get() -> &'static str {
        match file().and_then(|f| std::fs::read_to_string(f).ok()) {
            Some(text) if text.contains(MINIMIZED) => "minimized",
            Some(_) => "window",
            None => "off",
        }
    }

    pub fn set(mode: &str) -> Result<(), String> {
        let path = file().ok_or("No home directory")?;
        if mode != "window" && mode != "minimized" {
            return match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            };
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let extra = if mode == "minimized" { format!(" {MINIMIZED}") } else { String::new() };
        let text = format!(
            "[Desktop Entry]\nType=Application\nName=Tunely\nExec=\"{}\"{extra}\nX-GNOME-Autostart-enabled=true\n",
            exe.display()
        );
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, text).map_err(|e| e.to_string())
    }
}

pub use imp::{get, set};
