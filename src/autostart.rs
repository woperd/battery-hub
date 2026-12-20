//! Launch at login: a value under HKCU\Software\Microsoft\Windows\CurrentVersion\Run (no admin
//! rights needed). The command starts the app with `--minimized`.

use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};
use winreg::RegKey;

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const VALUE_NAME: &str = "BatteryHubRS";

pub fn current_command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\" --minimized", exe.display()))
}

pub fn is_enabled() -> bool {
    let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(RUN_KEY, KEY_READ) else {
        return false;
    };
    key.get_value::<String, _>(VALUE_NAME).is_ok()
}

pub fn set_enabled(enabled: bool) -> Result<(), String> {
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(RUN_KEY, KEY_READ | KEY_SET_VALUE)
        .map_err(|e| format!("Не удалось открыть ключ автозапуска: {e}"))?;
    if enabled {
        let cmd = current_command().ok_or_else(|| "Не удалось определить путь к программе".to_string())?;
        key.set_value(VALUE_NAME, &cmd).map_err(|e| format!("Не удалось включить автозапуск: {e}"))
    } else {
        match key.delete_value(VALUE_NAME) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("Не удалось выключить автозапуск: {e}")),
        }
    }
}
