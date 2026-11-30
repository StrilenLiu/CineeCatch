pub mod capture;
pub mod ocr;
pub mod p2p;

use capture::CaptureState;
use p2p::{spawn_p2p_services, P2pState};
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_clipboard_manager::init());

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let builder = builder.plugin(tauri_plugin_global_shortcut::Builder::new().build());

    builder
        .setup(|app| {
            let handle = app.handle().clone();
            let cap_state = CaptureState::new();
            let p2p_state = P2pState::new(handle.clone());

            app.manage(cap_state.clone());
            app.manage(p2p_state.clone());

            // Launch LAN P2P discovery & transfer HTTP service
            spawn_p2p_services(p2p_state);

            // Desktop-only: System Tray & Global Shortcut (Alt+S)
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            {
                setup_desktop_features(app, cap_state)?;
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
        ])
        .run(tauri::generate_context!())
        .expect("error while running CineeCatch application");
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn setup_desktop_features(
    app: &mut tauri::App,
    cap_state: std::sync::Arc<CaptureState>,
) -> Result<(), Box<dyn std::error::Error>> {
    use tauri::{
        menu::{Menu, MenuItem},
        tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
        Emitter,
    };
    use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

    let capture_i = MenuItem::with_id(app, "capture", "框选截图 (Alt+S)", true, None::<&str>)?;
    let board_i = MenuItem::with_id(app, "whiteboard", "打开白板涂鸦", true, None::<&str>)?;
    let show_i = MenuItem::with_id(app, "show", "显示主窗口", true, None::<&str>)?;
    let quit_i = MenuItem::with_id(app, "quit", "退出妙捕", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&capture_i, &board_i, &show_i, &quit_i])?;

    let tray_cap_state = cap_state.clone();
    if let Some(default_icon) = app.default_window_icon().cloned() {
        let _tray = TrayIconBuilder::new()
            .icon(default_icon)
            .tooltip("CineeCatch 妙捕 — Alt+S 快速截图")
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

    // Register Alt+S global shortcut for instant region capture
    let alt_s = Shortcut::new(Some(Modifiers::ALT), Code::KeyS);
    let shortcut_cap_state = cap_state;
    let _ = app
        .global_shortcut()
        .on_shortcut(alt_s, move |app_handle, _shortcut, event| {
            if event.state() == ShortcutState::Pressed {
                let h = app_handle.clone();
                let cs = shortcut_cap_state.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = capture::trigger_region_capture_flow(h, cs, None, true).await;
                });
            }
        });

    Ok(())
}
