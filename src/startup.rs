//! Uruchamianie razem z systemem: klucz Run bieżącego użytkownika.

pub const MINIMIZED: &str = "--minimized";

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

pub use imp::{get, set};
