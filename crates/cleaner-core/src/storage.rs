use std::fs;
use std::path::Path;

use crate::state::LockConfig;

/// Load persisted `LockConfig` from JSON, falling back to defaults if missing or invalid.
pub fn load_config(path: &Path) -> LockConfig {
    let Ok(raw) = fs::read_to_string(path) else {
        return LockConfig::default();
    };
    serde_json::from_str::<LockConfig>(&raw).unwrap_or_default()
}

/// Persist `LockConfig` atomically (write temp file then rename) to avoid partial writes.
pub fn save_config(path: &Path, config: &LockConfig) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create config directory: {e}"))?;
    }
    let json = serde_json::to_string_pretty(config)
        .map_err(|e| format!("Failed to serialize config: {e}"))?;

    let tmp_path = path.with_extension("json.tmp");
    fs::write(&tmp_path, json).map_err(|e| format!("Failed to write temp config: {e}"))?;
    fs::rename(&tmp_path, path).map_err(|e| format!("Failed to finalize config file: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::LockMode;

    #[test]
    fn missing_file_returns_default_config() {
        let path = std::env::temp_dir().join("cleanboard_nonexistent_test_config.json");
        let _ = fs::remove_file(&path);
        assert_eq!(load_config(&path), LockConfig::default());
    }

    #[test]
    fn round_trip_persists_and_loads_config() {
        let dir = std::env::temp_dir().join(format!(
            "cleanboard_storage_test_{}",
            std::process::id()
        ));
        let path = dir.join("settings.json");

        let custom = LockConfig {
            mode: LockMode::ScreenClean,
            auto_unlock_secs: Some(300),
            esc_hold_ms: 2500,
            arming_grace_ms: 400,
            wipe_ripples_enabled: false,
        };

        save_config(&path, &custom).expect("save succeeds");
        let loaded = load_config(&path);
        assert_eq!(loaded, custom);

        let _ = fs::remove_dir_all(&dir);
    }
}
