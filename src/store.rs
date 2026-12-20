//! Persistence: the state file lives in %APPDATA%\BatteryHubRS\state.json.

use crate::model::PersistedState;
use std::path::{Path, PathBuf};

pub fn data_dir() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| std::env::temp_dir());
    base.join("BatteryHubRS")
}

pub fn state_path() -> PathBuf {
    data_dir().join("state.json")
}

pub fn load() -> PersistedState {
    let path = state_path();
    match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str::<PersistedState>(&text).unwrap_or_else(|e| {
            log_line(&format!("Не удалось прочитать {}: {e}. Используются настройки по умолчанию.", path.display()));
            let _ = std::fs::rename(&path, path.with_extension("json.bak"));
            PersistedState::default()
        }),
        Err(_) => PersistedState::default(),
    }
}

pub fn save(state: &PersistedState) {
    let dir = data_dir();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        log_line(&format!("Не удалось создать папку {}: {e}", dir.display()));
        return;
    }
    let path = state_path();
    let tmp = path.with_extension("json.tmp");
    match serde_json::to_string_pretty(state) {
        Ok(json) => {
            if let Err(e) = std::fs::write(&tmp, json) {
                log_line(&format!("Не удалось записать состояние: {e}"));
                return;
            }
            if std::fs::rename(&tmp, &path).is_err() {
                // Windows rename does not overwrite: remove the old file first.
                let _ = std::fs::remove_file(&path);
                if let Err(e) = std::fs::rename(&tmp, &path) {
                    log_line(&format!("Не удалось сохранить состояние: {e}"));
                }
            }
        }
        Err(e) => log_line(&format!("Не удалось сериализовать состояние: {e}")),
    }
}

/// Files written by the export: a full state backup and the history as CSV.
#[allow(dead_code)]
pub fn backup_paths() -> (PathBuf, PathBuf) {
    (data_dir().join("backup.json"), data_dir().join("history.csv"))
}

/// Export settings + devices (with history) to `backup.json` and all history points to `history.csv`.
pub fn export_backup(state: &PersistedState) -> Result<(PathBuf, PathBuf), String> {
    export_backup_in(state, &data_dir())
}

/// Same as [`export_backup`], but into an explicit directory (used by tests).
pub fn export_backup_in(state: &PersistedState, dir: &Path) -> Result<(PathBuf, PathBuf), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let json_path = dir.join("backup.json");
    let csv_path = dir.join("history.csv");
    let json = serde_json::to_string_pretty(state).map_err(|e| e.to_string())?;
    std::fs::write(&json_path, json).map_err(|e| e.to_string())?;
    let mut csv = String::from("device_id,name,time_unix,time_local,capacity,charging\n");
    for d in &state.devices {
        let name = d.display_name().replace([',', '"', '\n', '\r'], " ");
        let id = d.id.replace([',', '"', '\n', '\r'], " ");
        for p in &d.history {
            let local = chrono::DateTime::from_timestamp(p.t, 0)
                .map(|dt| dt.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string())
                .unwrap_or_default();
            let ch = match p.ch {
                Some(true) => "yes",
                Some(false) => "no",
                None => "",
            };
            csv.push_str(&format!("{id},{name},{},{local},{},{ch}\n", p.t, p.c));
        }
    }
    std::fs::write(&csv_path, csv).map_err(|e| e.to_string())?;
    Ok((json_path, csv_path))
}

/// Load the backup written by `export_backup`.
pub fn import_backup() -> Result<PersistedState, String> {
    import_backup_from(&data_dir())
}

/// Same as [`import_backup`], but from an explicit directory (used by tests).
pub fn import_backup_from(dir: &Path) -> Result<PersistedState, String> {
    let json_path = dir.join("backup.json");
    let text = std::fs::read_to_string(&json_path).map_err(|e| format!("{}: {e}", json_path.display()))?;
    serde_json::from_str::<PersistedState>(&text).map_err(|e| e.to_string())
}

/// Append a line to %APPDATA%\BatteryHubRS\battery-hub.log (best effort).
pub fn log_line(msg: &str) {
    let dir = data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("battery-hub.log");
    let line = format!("[{}] {msg}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(line.as_bytes());
    }
}
