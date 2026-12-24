use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc};
use tauri::{AppHandle, Manager};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// "minimize_to_tray" | "quit" (Default: "minimize_to_tray")
    pub close_action: String,
    /// Default: false
    pub start_minimized: bool,
    /// Enable OS system notification queue for AirSync completion / fallback notices (Default: true, Item #14)
    pub enable_system_notifications: bool,
    /// Default: "Alt+S"
    pub capture_shortcut: String,
    /// Default: true
    pub hide_main_on_capture: bool,
    /// "png" | "jpg" | "webp" (Default: "png")
    pub default_image_format: String,
    /// "dots" | "grid" | "white" | "dark" (Default: "dots" per v0.4.0 standard)
    pub default_board_bg: String,
    /// When true, exporting whiteboard/blackboard always uses pure solid white/black background (no dots/grid)
    pub board_export_pure_bg: bool,
    /// "zh" | "en" (Default: "zh")
    pub language: String,
    /// "dark" | "light" | "system" (Default: "dark")
    pub theme: String,
    /// "standard" | "compact" (Default: "standard", Item #20)
    pub ui_mode: String,
    /// Saved cross-network passphrase room (auto-rejoin if non-empty)
    pub saved_room_passphrase: String,
    /// Default: "mqtts://broker.emqx.io:8883"
    pub relay_endpoint: String,
    /// Persisted AirSync node preferences
    pub device_id: String,
    pub device_name: String,
    pub pin_code: String,
    pub save_dir: String,
    pub auto_apply_clipboard: bool,
    pub auto_sync_clipboard: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            close_action: "minimize_to_tray".to_string(),
            start_minimized: false,
            enable_system_notifications: true,
            capture_shortcut: "Alt+S".to_string(),
            hide_main_on_capture: true,
            default_image_format: "png".to_string(),
            default_board_bg: "dots".to_string(),
            board_export_pure_bg: false,
            language: "zh".to_string(),
            theme: "dark".to_string(),
            ui_mode: "standard".to_string(),
            saved_room_passphrase: String::new(),
            relay_endpoint: "mqtts://broker.emqx.io:8883".to_string(),
            device_id: String::new(),
            device_name: String::new(),
            pin_code: String::new(),
            save_dir: String::new(),
            auto_apply_clipboard: true,
            auto_sync_clipboard: true,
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
        let config_file = dir.join("settings_v4.json");

        // Seamless migration from v3 or v2 if v4 doesn't exist yet
        let v3_file = dir.join("settings_v3.json");
        let v2_file = dir.join("settings_v2.json");
        let mut loaded = std::fs::read_to_string(&config_file)
            .or_else(|_| std::fs::read_to_string(&v3_file))
            .or_else(|_| std::fs::read_to_string(&v2_file))
            .ok()
            .and_then(|s| serde_json::from_str::<AppSettings>(&s).ok())
            .unwrap_or_default();

        // Normalize invalid/empty values to standard defaults
        if loaded.language != "zh" && loaded.language != "en" {
            loaded.language = "zh".to_string();
        }
        if loaded.theme != "dark" && loaded.theme != "light" && loaded.theme != "system" {
            loaded.theme = "dark".to_string();
        }
        if loaded.default_board_bg.trim().is_empty() {
            loaded.default_board_bg = "dots".to_string();
        }
        if loaded.default_image_format != "png"
            && loaded.default_image_format != "jpg"
            && loaded.default_image_format != "webp"
        {
            loaded.default_image_format = "png".to_string();
        }
        if loaded.capture_shortcut.trim().is_empty() {
            loaded.capture_shortcut = "Alt+S".to_string();
        }
        if loaded.relay_endpoint.trim().is_empty() {
            loaded.relay_endpoint = "mqtts://broker.emqx.io:8883".to_string();
        }
        // Persistent stable device_id so restarting the app NEVER creates duplicate phantom devices!
        if loaded.device_id.trim().is_empty() {
            loaded.device_id = uuid::Uuid::new_v4().to_string();
            if let Ok(json) = serde_json::to_string_pretty(&loaded) {
                let _ = std::fs::write(&config_file, json);
            }
        }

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

    pub fn sync_p2p_fields(
        &self,
        device_name: &str,
        pin_code: &str,
        save_dir: &str,
        auto_apply: bool,
        auto_sync: bool,
    ) {
        let mut cur = self.get();
        cur.device_name = device_name.to_string();
        cur.pin_code = pin_code.to_string();
        cur.save_dir = save_dir.to_string();
        cur.auto_apply_clipboard = auto_apply;
        cur.auto_sync_clipboard = auto_sync;
        let _ = self.update(cur);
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
    let mut merged = settings;
    // Preserve P2P fields if caller didn't populate them
    if merged.device_name.trim().is_empty() && !prev.device_name.trim().is_empty() {
        merged.device_name = prev.device_name.clone();
    }
    if merged.save_dir.trim().is_empty() && !prev.save_dir.trim().is_empty() {
        merged.save_dir = prev.save_dir.clone();
    }

    let saved = state.update(merged)?;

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
