use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc};
use tauri::{AppHandle, Manager};

fn default_true_setting() -> bool {
    true
}

fn default_file_picker_mode() -> String {
    if cfg!(target_os = "macos") {
        "system".to_string()
    } else {
        "builtin".to_string()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// "minimize_to_tray" | "quit" (Default: "minimize_to_tray")
    pub close_action: String,
    /// Launch automatically on OS boot (Desktop only, Default: false)
    pub auto_start: bool,
    /// Hide main window to tray on launch (Desktop only, Default: false)
    pub start_minimized: bool,
    /// Enable OS system notification queue for AirSync completion / fallback notices (Default: false)
    pub enable_system_notifications: bool,
    /// Default: "Alt+S"
    pub capture_shortcut: String,
    /// Default: true
    pub hide_main_on_capture: bool,
    /// "png" | "jpg" | "webp" (Default: "png")
    pub default_image_format: String,
    /// "dots" | "grid" | "white" | "dark" (Default: "dots")
    pub default_board_bg: String,
    /// When true, exporting whiteboard/blackboard always uses pure solid white/black background (Default: false = follow current)
    pub board_export_pure_bg: bool,
    /// "zh" | "en" (Default: "zh")
    pub language: String,
    /// "dark" | "light" | "system" (Default: "system")
    pub theme: String,
    /// "standard" | "compact" (Default: "compact")
    pub ui_mode: String,
    /// Saved cross-network passphrase room (first run auto-generates CC-YYYY-MM-DD-HHMMSS)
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
    /// When true, strictly forbid uploading files/payloads to any public internet relay; allow LAN direct push & reverse LAN pull only (Default: false)
    pub lan_only_mode: bool,
    /// Optional BYO Cross-Network Fallback Cloud Storage ("none" | "cloudflare_r2" | "aliyun_oss" | "s3_custom")
    pub custom_relay_provider: String,
    pub custom_s3_endpoint: String,
    pub custom_s3_bucket: String,
    pub custom_s3_region: String,
    pub custom_s3_access_key: String,
    pub custom_s3_secret_key: String,
    /// Max number of Transfer History records shown in UI (0 = platform default: 20 Desktop / 10 Mobile)
    pub max_history_display: u32,
    /// Hide offline peers in Connected Devices list (Default: true)
    #[serde(default = "default_true_setting")]
    pub hide_offline_peers: bool,
    /// Control whether clicking Quick OCR icon in capture toolbar shows floating popup (true) or copies silently to clipboard (false) (v0.44.0 Item #14: Default ON)
    #[serde(default = "default_true_setting")]
    pub quick_ocr_popup: bool,
    /// Persisted preferred screen-capture monitor ID (None = auto: merged multi-display if >1 monitor, else primary; -1 = split; -2 = merged; >0 = display id) (v0.42.0 Item #5)
    #[serde(default)]
    pub capture_monitor_id: Option<i32>,
    /// Desktop file picker mode: "builtin" (UnifiedFileBrowserModal, default on Win/Linux) | "system" (OS native dialog; macOS default, Win/Linux pops Option B 2-item menu) (v0.48.0 Item #1)
    #[serde(default = "default_file_picker_mode")]
    pub file_picker_mode: String,
    /// Last app version that actually showed the main UI on launch; ensures brand-new installs AND version upgrades ALWAYS show the main window on first launch! (v0.50.0 Item #1)
    #[serde(default)]
    pub last_launched_version: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            close_action: "minimize_to_tray".to_string(),
            auto_start: false,
            start_minimized: false,
            enable_system_notifications: false,
            capture_shortcut: "Alt+S".to_string(),
            hide_main_on_capture: true,
            default_image_format: "png".to_string(),
            default_board_bg: "dots".to_string(),
            board_export_pure_bg: false,
            language: "zh".to_string(),
            theme: "system".to_string(),
            ui_mode: "compact".to_string(),
            saved_room_passphrase: String::new(),
            relay_endpoint: "mqtts://broker.emqx.io:8883".to_string(),
            device_id: String::new(),
            device_name: String::new(),
            pin_code: String::new(),
            save_dir: String::new(),
            auto_apply_clipboard: true,
            auto_sync_clipboard: true,
            lan_only_mode: false,
            custom_relay_provider: "none".to_string(),
            custom_s3_endpoint: String::new(),
            custom_s3_bucket: String::new(),
            custom_s3_region: String::new(),
            custom_s3_access_key: String::new(),
            custom_s3_secret_key: String::new(),
            max_history_display: if cfg!(any(target_os = "android", target_os = "ios")) {
                10
            } else {
                20
            },
            hide_offline_peers: true,
            quick_ocr_popup: true,
            capture_monitor_id: None,
            file_picker_mode: default_file_picker_mode(),
            last_launched_version: String::new(),
        }
    }
}

/// Apply OS-level auto-start on boot (Desktop only, ZERO external crates! Item #1 + v0.50.0 independent CineeCatch/CineeDrop keys)
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn apply_os_auto_start(enabled: bool) {
    let exe_path = match std::env::current_exe() {
        Ok(p) => p,
        Err(_) => return,
    };
    let brand_name = crate::app_brand_name();

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        if enabled {
            let val = format!("\"{}\" --autostart", exe_path.to_string_lossy());
            let _ = std::process::Command::new("reg")
                .args([
                    "add",
                    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                    "/v",
                    brand_name,
                    "/t",
                    "REG_SZ",
                    "/d",
                    &val,
                    "/f",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .status();
        } else {
            let _ = std::process::Command::new("reg")
                .args([
                    "delete",
                    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                    "/v",
                    brand_name,
                    "/f",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .status();
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(home) = dirs::home_dir() {
            let label = if crate::IS_CINEEDROP {
                "com.strilen.cineedrop"
            } else {
                "com.strilen.cineecatch"
            };
            let agents_dir = home.join("Library").join("LaunchAgents");
            let plist_path = agents_dir.join(format!("{}.plist", label));
            if enabled {
                let _ = std::fs::create_dir_all(&agents_dir);
                let plist = format!(
                    r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{}</string>
    <string>--autostart</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
</dict>
</plist>
"#,
                    label,
                    exe_path.to_string_lossy()
                );
                let _ = std::fs::write(&plist_path, plist);
            } else {
                let _ = std::fs::remove_file(&plist_path);
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        if let Some(cfg_dir) = dirs::config_dir() {
            let autostart_dir = cfg_dir.join("autostart");
            let desktop_file = if crate::IS_CINEEDROP {
                "cineedrop.desktop"
            } else {
                "cineecatch.desktop"
            };
            let desktop_path = autostart_dir.join(desktop_file);
            if enabled {
                let _ = std::fs::create_dir_all(&autostart_dir);
                let content = format!(
                    "[Desktop Entry]\nType=Application\nName={}\nExec=\"{}\" --autostart\nX-GNOME-Autostart-enabled=true\n",
                    brand_name,
                    exe_path.to_string_lossy()
                );
                let _ = std::fs::write(&desktop_path, content);
            } else {
                let _ = std::fs::remove_file(&desktop_path);
            }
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
        let is_first_install = !config_file.exists() && !v3_file.exists() && !v2_file.exists();
        let mut loaded = std::fs::read_to_string(&config_file)
            .or_else(|_| std::fs::read_to_string(&v3_file))
            .or_else(|_| std::fs::read_to_string(&v2_file))
            .ok()
            .and_then(|s| serde_json::from_str::<AppSettings>(&s).ok())
            .unwrap_or_default();

        // First-install default encrypted room passphrase: CC-YYYY-MM-DD-HHMMSS (Item #2)
        if is_first_install && loaded.saved_room_passphrase.trim().is_empty() {
            loaded.saved_room_passphrase = chrono::Local::now()
                .format("CC-%Y-%m-%d-%H%M%S")
                .to_string();
        }

        // Normalize invalid/empty values to standard defaults
        if loaded.language != "zh" && loaded.language != "en" {
            loaded.language = "zh".to_string();
        }
        if loaded.theme != "dark" && loaded.theme != "light" && loaded.theme != "system" {
            loaded.theme = "system".to_string();
        }
        if loaded.ui_mode != "compact" && loaded.ui_mode != "standard" {
            loaded.ui_mode = "compact".to_string();
        }
        if loaded.file_picker_mode != "builtin" && loaded.file_picker_mode != "system" {
            loaded.file_picker_mode = default_file_picker_mode();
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

        // Sync diagnostic log language immediately on startup (v0.42.0 Item #3)
        crate::logger::set_log_language(&loaded.language);

        Arc::new(Self {
            inner: RwLock::new(loaded),
            config_file,
        })
    }

    pub fn get(&self) -> AppSettings {
        self.inner.read().clone()
    }

    /// Returns true on a brand-new installation OR the first launch after installing/upgrading to a new version,
    /// and persists `last_launched_version` so the main UI is ALWAYS shown on first launch! (v0.50.0 Item #1)
    pub fn consume_first_launch_for_version(&self, current_ver: &str) -> bool {
        let cur = self.get();
        if cur.last_launched_version == current_ver {
            return false;
        }
        let mut next = cur;
        next.last_launched_version = current_ver.to_string();
        let _ = self.update(next);
        true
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
    if merged.last_launched_version.trim().is_empty() {
        merged.last_launched_version = if prev.last_launched_version.trim().is_empty() {
            env!("CARGO_PKG_VERSION").to_string()
        } else {
            prev.last_launched_version.clone()
        };
    }

    let saved = state.update(merged)?;
    crate::logger::set_log_language(&saved.language);

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        if prev.capture_shortcut != saved.capture_shortcut {
            let _ = crate::register_desktop_capture_shortcut(
                &app,
                &saved.capture_shortcut,
                cap_state.inner().clone(),
            );
        }
        if prev.auto_start != saved.auto_start {
            apply_os_auto_start(saved.auto_start);
        }
        if prev.language != saved.language {
            crate::refresh_desktop_tray_menu(&app, &saved.language);
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    let _ = (&app, &cap_state, &prev);

    Ok(saved)
}
