use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc};
use tauri::{AppHandle, Manager};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// "minimize_to_tray" | "quit"
    pub close_action: String,
    pub start_minimized: bool,
    pub capture_shortcut: String,
    pub hide_main_on_capture: bool,
    /// "png" | "jpg" | "webp"
    pub default_image_format: String,
    /// "zh" | "en"
    pub language: String,
    /// "dark" | "light" | "system"
    pub theme: String,
    /// Saved cross-network passphrase room (auto-rejoin if non-empty)
    pub saved_room_passphrase: String,
    /// Default: "mqtts://broker.emqx.io:8883"
    pub relay_endpoint: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            close_action: "minimize_to_tray".to_string(),
            start_minimized: false,
            capture_shortcut: "Alt+S".to_string(),
            hide_main_on_capture: true,
            default_image_format: "png".to_string(),
            language: "zh".to_string(),
            theme: "dark".to_string(),
            saved_room_passphrase: String::new(),
            relay_endpoint: "mqtts://broker.emqx.io:8883".to_string(),
        }
    }
}

pub struct SettingsState {
    inner: RwLock<AppSettings>,
    config_file: PathBuf,
}

impl SettingsState {
    pub fn new(app: &AppHandle) -> Arc<Self> {
        let dir = app
            .path()
            .app_config_dir()
            .or_else(|_| app.path().app_data_dir())
            .unwrap_or_else(|_| std::env::temp_dir().join("cineecatch_cfg"));
        let _ = std::fs::create_dir_all(&dir);
        let config_file = dir.join("settings_v3.json");

        // Migrate from v2 if v3 doesn't exist yet
        let v2_file = dir.join("settings_v2.json");
        let loaded = std::fs::read_to_string(&config_file)
            .or_else(|_| std::fs::read_to_string(&v2_file))
            .ok()
            .and_then(|s| serde_json::from_str::<AppSettings>(&s).ok())
            .unwrap_or_default();

        Arc::new(Self {
            inner: RwLock::new(loaded),
            config_file,
        })
    }

    pub fn get(&self) -> AppSettings {
        self.inner.read().clone()
    }

    pub fn update(&self, next: AppSettings) -> Result<AppSettings, String> {
        let json =
            serde_json::to_string_pretty(&next).map_err(|e| format!("序列化配置失败: {}", e))?;
        if let Some(parent) = self.config_file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&self.config_file, json)
            .map_err(|e| format!("写入配置文件失败: {}", e))?;
        *self.inner.write() = next.clone();
        Ok(next)
    }

    pub fn set_room_passphrase(&self, passphrase: &str, endpoint: Option<&str>) {
        let mut cur = self.get();
        cur.saved_room_passphrase = passphrase.to_string();
        if let Some(ep) = endpoint {
            if !ep.trim().is_empty() {
                cur.relay_endpoint = ep.trim().to_string();
            }
        }
        let _ = self.update(cur);
    }
}

#[tauri::command]
pub fn get_app_settings(state: tauri::State<'_, Arc<SettingsState>>) -> AppSettings {
    state.get()
}

#[tauri::command]
pub fn save_app_settings(
    app: AppHandle,
    state: tauri::State<'_, Arc<SettingsState>>,
    cap_state: tauri::State<'_, Arc<crate::capture::CaptureState>>,
    settings: AppSettings,
) -> Result<AppSettings, String> {
    let prev = state.get();
    let saved = state.update(settings.clone())?;

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if prev.capture_shortcut != saved.capture_shortcut {
        let _ = crate::register_desktop_capture_shortcut(
            &app,
            &saved.capture_shortcut,
            cap_state.inner().clone(),
        );
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    let _ = (&app, &cap_state, &prev);

    Ok(saved)
}
