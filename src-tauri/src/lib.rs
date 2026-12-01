pub mod capture;
pub mod cloud_room;
pub mod ocr;
pub mod p2p;
pub mod settings;

use capture::CaptureState;
use cloud_room::CloudRoomState;
use p2p::{spawn_p2p_services, P2pState};
use settings::SettingsState;
use std::sync::Arc;
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_clipboard_manager::init());

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let builder = builder
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .on_window_event(|window, event| {
            if window.label() == "main" {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    let close_action = window
                        .app_handle()
                        .try_state::<Arc<SettingsState>>()
                        .map(|s| s.get().close_action)
                        .unwrap_or_else(|| "minimize_to_tray".to_string());

                    if close_action == "minimize_to_tray" {
                        api.prevent_close();
                        let _ = window.hide();
                    } else {
                        window.app_handle().exit(0);
                    }
                }
            }
        });

    builder
        .setup(|app| {
            let handle = app.handle().clone();
            let settings_state = SettingsState::new(&handle);
            let cap_state = CaptureState::new();
            let p2p_state = P2pState::new(handle.clone());
            let cloud_state =
                CloudRoomState::new(handle.clone(), p2p_state.clone(), settings_state.clone());

            app.manage(settings_state.clone());
            app.manage(cap_state.clone());
            app.manage(p2p_state.clone());
            app.manage(cloud_state.clone());

            // Launch LAN P2P + Auto-Clipboard Sync across LAN & Cloud Room
            spawn_p2p_services(p2p_state, cloud_state);

            // Desktop-only: System Tray, window title, start-minimized & Global Shortcut
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            {
                let initial_cfg = settings_state.get();
                setup_desktop_features(app, cap_state, &initial_cfg.capture_shortcut)?;
                if let Some(main_win) = app.get_webview_window("main") {
                    let _ = main_win.set_title("CineeCatch v0.3.0");
                    if initial_cfg.start_minimized {
                        let _ = main_win.hide();
                    }
                }
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            capture::get_platform_info,
            capture::list_monitors,
            capture::capture_fullscreen,
            capture::start_region_capture,
            capture::get_latest_capture_snapshot,
            capture::finish_region_capture,
            capture::copy_image_to_clipboard,
            capture::read_image_from_clipboard,
            capture::copy_text_to_clipboard,
            capture::read_text_from_clipboard,
            capture::save_image_file,
            ocr::get_ocr_capabilities,
            ocr::ocr_recognize_native,
            ocr::ocr_recognize_ai,
            p2p::p2p_get_status,
            p2p::p2p_get_qr_portal,
            p2p::p2p_share_to_portal,
            p2p::p2p_update_settings,
            p2p::p2p_add_manual_peer,
            p2p::p2p_send_clipboard,
            p2p::p2p_send_file,
            p2p::stage_temp_upload_file,
            p2p::cancel_active_transfer,
            p2p::open_received_file,
            p2p::open_file_folder,
            cloud_room::cloud_get_status,
            cloud_room::cloud_join_room,
            cloud_room::cloud_leave_room,
            cloud_room::cloud_send_clipboard,
            cloud_room::cloud_send_file,
            settings::get_app_settings,
            settings::save_app_settings,
        ])
        .run(tauri::generate_context!())
        .expect("error while running CineeCatch application");
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn register_desktop_capture_shortcut(
    app_handle: &tauri::AppHandle,
    shortcut_str: &str,
    cap_state: Arc<CaptureState>,
) -> Result<(), String> {
    use tauri_plugin_global_shortcut::{
        Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState,
    };

    let _ = app_handle.global_shortcut().unregister_all();

    let shortcut = match shortcut_str.trim() {
        "Alt+A" => Shortcut::new(Some(Modifiers::ALT), Code::KeyA),
        "Ctrl+Shift+S" => Shortcut::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyS),
        "Ctrl+Alt+A" => Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyA),
        "F1" => Shortcut::new(None, Code::F1),
        _ => Shortcut::new(Some(Modifiers::ALT), Code::KeyS),
    };

    app_handle
        .global_shortcut()
        .on_shortcut(shortcut, move |h, _sc, event| {
            if event.state() == ShortcutState::Pressed {
                let handle = h.clone();
                let cs = cap_state.clone();
                let hide = handle
                    .try_state::<Arc<SettingsState>>()
                    .map(|s| s.get().hide_main_on_capture)
                    .unwrap_or(true);
                tauri::async_runtime::spawn(async move {
                    let _ = capture::trigger_region_capture_flow(handle, cs, None, hide).await;
                });
            }
        })
        .map_err(|e| format!("注册快捷键失败: {}", e))
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn setup_desktop_features(
    app: &mut tauri::App,
    cap_state: Arc<CaptureState>,
    shortcut_str: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    use tauri::{
        menu::{Menu, MenuItem},
        tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
        Emitter,
    };

    let capture_i = MenuItem::with_id(app, "capture", "Capture Screen / 截图", true, None::<&str>)?;
    let board_i = MenuItem::with_id(app, "whiteboard", "Whiteboard / 白板", true, None::<&str>)?;
    let settings_i = MenuItem::with_id(app, "settings", "Settings / 设置", true, None::<&str>)?;
    let show_i = MenuItem::with_id(app, "show", "Show CineeCatch / 主界面", true, None::<&str>)?;
    let quit_i = MenuItem::with_id(app, "quit", "Quit / 退出", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&capture_i, &board_i, &settings_i, &show_i, &quit_i])?;

    let tray_cap_state = cap_state.clone();
    if let Some(default_icon) = app.default_window_icon().cloned() {
        let _tray = TrayIconBuilder::new()
            .icon(default_icon)
            .tooltip("CineeCatch v0.3.0")
            .menu(&menu)
            .on_menu_event(move |app_handle, event| match event.id.as_ref() {
                "capture" => {
                    let h = app_handle.clone();
                    let cs = tray_cap_state.clone();
                    tauri::async_runtime::spawn(async move {
                        let _ = capture::trigger_region_capture_flow(h, cs, None, true).await;
                    });
                }
                "whiteboard" => {
                    if let Some(win) = app_handle.get_webview_window("main") {
                        let _ = win.unminimize();
                        let _ = win.show();
                        let _ = win.set_focus();
                    }
                    let _ = app_handle.emit("nav://switch-tab", "whiteboard");
                }
                "settings" => {
                    if let Some(win) = app_handle.get_webview_window("main") {
                        let _ = win.unminimize();
                        let _ = win.show();
                        let _ = win.set_focus();
                    }
                    let _ = app_handle.emit("nav://open-settings", true);
                }
                "show" => {
                    if let Some(win) = app_handle.get_webview_window("main") {
                        let _ = win.unminimize();
                        let _ = win.show();
                        let _ = win.set_focus();
                    }
                }
                "quit" => {
                    app_handle.exit(0);
                }
                _ => {}
            })
            .on_tray_icon_event(|tray, event| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = event
                {
                    let app_handle = tray.app_handle();
                    if let Some(win) = app_handle.get_webview_window("main") {
                        let _ = win.unminimize();
                        let _ = win.show();
                        let _ = win.set_focus();
                    }
                }
            })
            .build(app)?;
    }

    let _ = register_desktop_capture_shortcut(app.handle(), shortcut_str, cap_state);

    Ok(())
}
