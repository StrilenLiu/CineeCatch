pub mod capture;
pub mod cloud_room;
pub mod logger;
pub mod ocr;
pub mod p2p;
pub mod s3_relay;
pub mod settings;
pub mod storage;
pub mod udp_p2p;

use capture::CaptureState;
use cloud_room::CloudRoomState;
use p2p::{spawn_p2p_services, P2pState};
use parking_lot::RwLock;
use settings::SettingsState;
use std::sync::Arc;
use tauri::{Emitter, Manager};

const fn str_eq_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

pub const IS_CINEEDROP: bool = match option_env!("VITE_APP_FLAVOR") {
    Some(v) => str_eq_bytes(v.as_bytes(), b"cineedrop"),
    None => false,
};

pub fn app_brand_name() -> &'static str {
    if IS_CINEEDROP {
        "CineeDrop"
    } else {
        "CineeCatch"
    }
}

pub fn app_brand_zh() -> &'static str {
    if IS_CINEEDROP {
        "CineeDrop 妙传"
    } else {
        "CineeCatch 妙捕"
    }
}

pub struct PendingSharedFiles(pub RwLock<Vec<String>>);
pub struct PendingShortcutAction(pub RwLock<Option<String>>);
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub struct TrayIconAvailable(pub std::sync::atomic::AtomicBool);

/// On Linux (including Raspberry Pi OS Wayland labwc/wayfire + wf-panel-pi & Debian),
/// verify BOTH that a StatusNotifierWatcher exists AND that `IsStatusNotifierHostRegistered` is true
/// with at least one registered tray item. Only hide the window to tray when a live panel host is
/// genuinely displaying the tray icon; otherwise minimize to taskbar so CineeCatch never vanishes!
#[cfg(target_os = "linux")]
fn linux_status_notifier_active() -> bool {
    for (bus_name, obj_path, iface) in [
        (
            "org.kde.StatusNotifierWatcher",
            "/StatusNotifierWatcher",
            "org.kde.StatusNotifierWatcher",
        ),
        (
            "org.freedesktop.StatusNotifierWatcher",
            "/StatusNotifierWatcher",
            "org.freedesktop.StatusNotifierWatcher",
        ),
        (
            "org.ayatana.StatusNotifierWatcher",
            "/org/ayatana/StatusNotifierWatcher",
            "org.ayatana.StatusNotifierWatcher",
        ),
    ] {
        let host_ok = std::process::Command::new("dbus-send")
            .args([
                "--session",
                &format!("--dest={}", bus_name),
                "--type=method_call",
                "--print-reply",
                obj_path,
                "org.freedesktop.DBus.Properties.Get",
                &format!("string:{}", iface),
                "string:IsStatusNotifierHostRegistered",
            ])
            .output()
            .map(|out| String::from_utf8_lossy(&out.stdout).contains("boolean true"))
            .unwrap_or(false);

        if host_ok {
            let items_out = std::process::Command::new("dbus-send")
                .args([
                    "--session",
                    &format!("--dest={}", bus_name),
                    "--type=method_call",
                    "--print-reply",
                    obj_path,
                    "org.freedesktop.DBus.Properties.Get",
                    &format!("string:{}", iface),
                    "string:RegisteredStatusNotifierItems",
                ])
                .output()
                .ok();
            if let Some(out) = items_out {
                let txt = String::from_utf8_lossy(&out.stdout);
                // Confirm at least one registered item string exists inside the returned array
                if txt.contains("string \"") {
                    return true;
                }
            } else {
                return true;
            }
        }
    }
    false
}

/// Ensure hicolor PNG app icons exist in ~/.local/share/icons so Wayland compositors (labwc / wayfire / GNOME / KDE)
/// always resolve CineeCatch's icon for both the panel tray and taskbar!
#[cfg(target_os = "linux")]
fn ensure_linux_user_icons() {
    if let Some(data_dir) = dirs::data_local_dir() {
        let icon32_dir = data_dir.join("icons/hicolor/32x32/apps");
        let icon128_dir = data_dir.join("icons/hicolor/128x128/apps");
        let _ = std::fs::create_dir_all(&icon32_dir);
        let _ = std::fs::create_dir_all(&icon128_dir);
        let icon_file = if IS_CINEEDROP {
            "cineedrop.png"
        } else {
            "cineecatch.png"
        };
        let p32 = icon32_dir.join(icon_file);
        let p128 = icon128_dir.join(icon_file);
        if !p32.exists() {
            let _ = std::fs::write(&p32, include_bytes!("../icons/32x32.png"));
        }
        if !p128.exists() {
            let _ = std::fs::write(&p128, include_bytes!("../icons/128x128.png"));
        }
    }
}

/// Stage an incoming shared file (e.g. iOS WeChat / Files "Open With CineeCatch") into `stage_dir`
/// while preserving its EXACT original filename: if an old cached file with the same name exists,
/// delete the old cached copy first instead of appending `_1` / `_2` / `_3`! (v0.37.0 Item #15)
#[cfg(any(target_os = "ios", target_os = "macos"))]
pub(crate) fn stage_shared_file_overwrite(
    stage_dir: &std::path::Path,
    src_path: &std::path::Path,
) -> Option<String> {
    if !src_path.is_file() {
        return None;
    }
    let _ = std::fs::create_dir_all(stage_dir);
    let fname = src_path
        .file_name()
        .and_then(|n| n.to_str())
        .map(p2p::sanitize_filename_pub)
        .unwrap_or_else(|| format!("shared_{}.bin", uuid::Uuid::new_v4()));
    let dest = stage_dir.join(&fname);
    if src_path != dest {
        if dest.exists() {
            let _ = std::fs::remove_file(&dest);
        }
        if std::fs::copy(src_path, &dest).is_err() {
            return None;
        }
    }
    // Always remove the temporary iOS Documents/Inbox copy (case-insensitive) so take_pending_shared_files never duplicates it!
    let src_lc = src_path.to_string_lossy().to_ascii_lowercase();
    if src_lc.contains("/documents/inbox/") || src_lc.contains("/inbox/") {
        let _ = std::fs::remove_file(src_path);
    }
    Some(dest.to_string_lossy().to_string())
}

/// Push staged paths into `PendingSharedFiles` deduplicated by filename (replacing stale same-name entries).
#[cfg(any(target_os = "ios", target_os = "macos"))]
fn push_dedup_pending_shared_files(pending: &PendingSharedFiles, new_paths: &[String]) {
    let mut guard = pending.0.write();
    for p in new_paths {
        let new_name = std::path::Path::new(p)
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_ascii_lowercase());
        if let Some(ref nn) = new_name {
            guard.retain(|existing| {
                let ex_name = std::path::Path::new(existing)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(|s| s.to_ascii_lowercase());
                ex_name.as_deref() != Some(nn.as_str())
            });
        } else {
            guard.retain(|existing| existing != p);
        }
        guard.push(p.clone());
    }
}

/// Drain items sent from our embedded iOS Share Extension (`CineeCatchShareExtension.appex`)
/// Supports BOTH App Group SharedInbox (when Apple-signed) AND `UIPasteboard.general` custom UTI manifest
/// (works 100% on Sideloadly / AltStore free-account sideloaded IPAs without App Group entitlements!). (v0.42.0 Item #13)
#[cfg(target_os = "ios")]
pub(crate) fn drain_ios_share_extension_items(app_handle: &tauri::AppHandle) -> Vec<String> {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use std::ffi::{CStr, CString};

    let stage_dir = crate::storage::shared_inbox_dir(app_handle);
    let _ = std::fs::create_dir_all(&stage_dir);
    let mut staged = Vec::new();

    // Channel A: App Group container (works automatically on paid/Apple-signed builds)
    unsafe {
        let fm: *mut AnyObject = msg_send![class!(NSFileManager), defaultManager];
        if !fm.is_null() {
            if let Ok(grp_c) = CString::new("group.com.strilen.cineecatch") {
                let grp_ns: *mut AnyObject =
                    msg_send![class!(NSString), stringWithUTF8String: grp_c.as_ptr()];
                let grp_url: *mut AnyObject =
                    msg_send![fm, containerURLForSecurityApplicationGroupIdentifier: grp_ns];
                if !grp_url.is_null() {
                    let path_ns: *mut AnyObject = msg_send![grp_url, path];
                    if !path_ns.is_null() {
                        let c_ptr: *const std::os::raw::c_char = msg_send![path_ns, UTF8String];
                        if !c_ptr.is_null() {
                            let grp_root = std::path::PathBuf::from(
                                CStr::from_ptr(c_ptr).to_string_lossy().to_string(),
                            );
                            let share_dir = grp_root.join("SharedInbox");
                            if let Ok(rd) = std::fs::read_dir(&share_dir) {
                                for entry in rd.flatten() {
                                    let p = entry.path();
                                    if p.is_file() {
                                        if let Some(s) = stage_shared_file_overwrite(&stage_dir, &p) {
                                            let _ = std::fs::remove_file(&p);
                                            staged.push(s);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // Channel B: Zero-entitlement UIPasteboard custom-UTI handoff (works on 100% of Sideloadly sideloads!)
    // CRITICAL iOS 16–27 Fix (v0.44.0 Item #7): Check `changeCount` (free integer) AND `containsPasteboardTypes:` (zero-banner metadata query)
    // BEFORE ever calling `dataForPasteboardType:` so iOS NEVER pops repeated "粘贴自 CineeCatch" privacy banners!
    static LAST_IOS_SHARE_PB_CHANGE_COUNT: std::sync::atomic::AtomicIsize =
        std::sync::atomic::AtomicIsize::new(-1);
    unsafe {
        let pb: *mut AnyObject = msg_send![class!(UIPasteboard), generalPasteboard];
        if !pb.is_null() {
            let cur_cc: isize = msg_send![pb, changeCount];
            let prev_cc = LAST_IOS_SHARE_PB_CHANGE_COUNT.load(std::sync::atomic::Ordering::Relaxed);
            if cur_cc != prev_cc {
                LAST_IOS_SHARE_PB_CHANGE_COUNT.store(cur_cc, std::sync::atomic::Ordering::Relaxed);
                if let Ok(manifest_uti) = CString::new("com.strilen.cineecatch.share-manifest") {
                    let uti_ns: *mut AnyObject =
                        msg_send![class!(NSString), stringWithUTF8String: manifest_uti.as_ptr()];
                    let types_arr: *mut AnyObject =
                        msg_send![class!(NSArray), arrayWithObject: uti_ns];
                    let has_manifest: bool = msg_send![pb, containsPasteboardTypes: types_arr];
                    if has_manifest {
                        let data_ns: *mut AnyObject = msg_send![pb, dataForPasteboardType: uti_ns];
                        if !data_ns.is_null() {
                            let len: usize = msg_send![data_ns, length];
                            let bytes_ptr: *const u8 = msg_send![data_ns, bytes];
                            if len > 0 && !bytes_ptr.is_null() {
                                let slice = std::slice::from_raw_parts(bytes_ptr, len);
                                if let Ok(entries) =
                                    serde_json::from_slice::<Vec<(String, String)>>(slice)
                                {
                                    for (idx, (fname, item_uti)) in entries.iter().enumerate() {
                                        if let Ok(c_uti) = CString::new(item_uti.as_str()) {
                                            let ns_u: *mut AnyObject = msg_send![
                                                class!(NSString),
                                                stringWithUTF8String: c_uti.as_ptr()
                                            ];
                                            let item_data: *mut AnyObject =
                                                msg_send![pb, dataForPasteboardType: ns_u];
                                            if !item_data.is_null() {
                                                let ilen: usize = msg_send![item_data, length];
                                                let iptr: *const u8 = msg_send![item_data, bytes];
                                                if ilen > 0 && !iptr.is_null() {
                                                    let islice =
                                                        std::slice::from_raw_parts(iptr, ilen);
                                                    let safe = p2p::sanitize_filename_pub(fname);
                                                    let mut dest = stage_dir.join(&safe);
                                                    if staged
                                                        .iter()
                                                        .any(|x| x == &dest.to_string_lossy())
                                                    {
                                                        let p = std::path::Path::new(&safe);
                                                        let stem = p
                                                            .file_stem()
                                                            .and_then(|s| s.to_str())
                                                            .unwrap_or("photo");
                                                        let ext = p
                                                            .extension()
                                                            .and_then(|s| s.to_str())
                                                            .unwrap_or("jpg");
                                                        dest = stage_dir.join(format!(
                                                            "{}_{}.{}",
                                                            stem,
                                                            idx + 1,
                                                            ext
                                                        ));
                                                    }
                                                    if std::fs::write(&dest, islice).is_ok() {
                                                        staged.push(
                                                            dest.to_string_lossy().to_string(),
                                                        );
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    // Clear custom share items & update changeCount immediately so it is NEVER re-read!
                                    let empty_arr: *mut AnyObject =
                                        msg_send![class!(NSArray), array];
                                    let _: () = msg_send![pb, setItems: empty_arr];
                                    let new_cc: isize = msg_send![pb, changeCount];
                                    LAST_IOS_SHARE_PB_CHANGE_COUNT
                                        .store(new_cc, std::sync::atomic::Ordering::Relaxed);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    if !staged.is_empty() {
        logger::log_info(
            "intake",
            logger::bi(
                format!("已从 iOS 系统分享扩展导入 {} 个文件", staged.len()),
                format!("Imported {} file(s) from iOS Share Extension", staged.len()),
            ),
        );
    }
    staged
}

pub mod intake {
    use super::PendingSharedFiles;
    #[cfg(any(target_os = "ios", target_os = "android"))]
    use crate::{logger, p2p};
    use std::sync::Arc;
    #[cfg(any(target_os = "ios", target_os = "android"))]
    use tauri::Manager;

    /// Drain pending shared files AND actively scan iOS `Documents/Inbox/` where WeChat / iOS Share
    /// places "Open With CineeCatch" files (guaranteed pickup even if `RunEvent::Opened` was missed!).
    #[tauri::command]
    pub fn ios_begin_background_keepalive(window: tauri::WebviewWindow) {
        #[cfg(target_os = "ios")]
        {
            use objc2::runtime::AnyObject;
            use objc2::{class, msg_send};
            use std::ffi::CString;

            let _ = window.run_on_main_thread(|| unsafe {
                let app: *mut AnyObject =
                    msg_send![class!(UIApplication), sharedApplication];
                if app.is_null() {
                    return;
                }
                if let Ok(cname) = CString::new("CineeCatchAirSyncKeepAlive") {
                    let ns_name: *mut AnyObject =
                        msg_send![class!(NSString), stringWithUTF8String: cname.as_ptr()];
                    let _task_id: usize = msg_send![
                        app,
                        beginBackgroundTaskWithName: ns_name,
                        expirationHandler: std::ptr::null_mut::<AnyObject>()
                    ];
                }
            });
        }
        #[cfg(not(target_os = "ios"))]
        let _ = window;
    }

    #[tauri::command]
    pub fn take_pending_shortcut_action(
        state: tauri::State<'_, Arc<super::PendingShortcutAction>>,
    ) -> Option<String> {
        state.0.write().take()
    }

    #[tauri::command]
    pub fn take_pending_shared_files(
        app_handle: tauri::AppHandle,
        state: tauri::State<'_, Arc<PendingSharedFiles>>,
    ) -> Vec<String> {
        #[allow(unused_mut)]
        let mut out = {
            let mut guard = state.0.write();
            let drained = guard.clone();
            guard.clear();
            drained
        };

        #[cfg(target_os = "ios")]
        {
            // First drain any files handed off by our iOS Photos / Files Share Extension! (v0.42.0 Item #13)
            let ext_staged = crate::drain_ios_share_extension_items(&app_handle);
            for s in ext_staged {
                if !out.contains(&s) {
                    out.push(s);
                }
            }
            let stage_dir = crate::storage::shared_inbox_dir(&app_handle);
            let _ = std::fs::create_dir_all(&stage_dir);
            if let Ok(doc_dir) = app_handle.path().document_dir() {
                let inbox_dir = doc_dir.join("Inbox");
                if let Ok(entries) = std::fs::read_dir(&inbox_dir) {
                    for entry in entries.flatten() {
                        let src = entry.path();
                        if !src.is_file() {
                            continue;
                        }
                        if let Some(staged) = crate::stage_shared_file_overwrite(&stage_dir, &src) {
                            logger::log_info(
                                "intake",
                                logger::bi(
                                    format!("已接收 iOS 外部打开文件：{}", staged),
                                    format!("Picked up iOS Documents/Inbox file: {}", staged),
                                ),
                            );
                            let staged_name = std::path::Path::new(&staged)
                                .file_name()
                                .and_then(|n| n.to_str())
                                .map(|s| s.to_ascii_lowercase());
                            if let Some(ref sn) = staged_name {
                                out.retain(|existing| {
                                    std::path::Path::new(existing)
                                        .file_name()
                                        .and_then(|n| n.to_str())
                                        .map(|s| s.to_ascii_lowercase())
                                        .as_deref()
                                        != Some(sn.as_str())
                                });
                            }
                            out.push(staged);
                        }
                    }
                }
            }
        }
        #[cfg(target_os = "android")]
        {
            // Drain incoming Android Share / "Open With" files staged by MainActivity.kt into cacheDir/cineecatch_shared_inbox (v0.45.0 Item #7)
            let stage_dir = crate::storage::shared_inbox_dir(&app_handle);
            let _ = std::fs::create_dir_all(&stage_dir);
            if let Ok(cache_dir) = app_handle.path().app_cache_dir() {
                let android_inbox = cache_dir.join("cineecatch_shared_inbox");
                if let Ok(entries) = std::fs::read_dir(&android_inbox) {
                    let mut found: Vec<std::path::PathBuf> = entries
                        .flatten()
                        .map(|e| e.path())
                        .filter(|p| p.is_file())
                        .collect();
                    found.sort();
                    for src in found {
                        let fname = src
                            .file_name()
                            .and_then(|n| n.to_str())
                            .map(p2p::sanitize_filename_pub)
                            .unwrap_or_else(|| format!("shared_{}.bin", uuid::Uuid::new_v4()));
                        let dest = stage_dir.join(&fname);
                        if dest.exists() {
                            let _ = std::fs::remove_file(&dest);
                        }
                        let staged_opt = if std::fs::rename(&src, &dest).is_ok() {
                            Some(dest.to_string_lossy().to_string())
                        } else if std::fs::copy(&src, &dest).is_ok() {
                            let _ = std::fs::remove_file(&src);
                            Some(dest.to_string_lossy().to_string())
                        } else {
                            None
                        };
                        if let Some(staged) = staged_opt {
                            logger::log_info(
                                "intake",
                                logger::bi(
                                    format!("已接收 Android 外部共享文件：{}", staged),
                                    format!("Picked up Android shared inbox file: {}", staged),
                                ),
                            );
                            let staged_name = std::path::Path::new(&staged)
                                .file_name()
                                .and_then(|n| n.to_str())
                                .map(|s| s.to_ascii_lowercase());
                            if let Some(ref sn) = staged_name {
                                out.retain(|existing| {
                                    std::path::Path::new(existing)
                                        .file_name()
                                        .and_then(|n| n.to_str())
                                        .map(|s| s.to_ascii_lowercase())
                                        .as_deref()
                                        != Some(sn.as_str())
                                });
                            }
                            out.push(staged);
                        }
                    }
                }
            }
        }
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        let _ = app_handle;

        out
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
const SINGLE_INSTANCE_PORT: u16 = if IS_CINEEDROP { 47292 } else { 47291 };

/// System-level single-instance enforcement (Item #7):
/// - Windows: Kernel Named Mutex (`Local\CineeCatch_SingleInstance_Mutex_v1`) + loopback wake IPC
/// - macOS / Linux: Loopback TCP single-instance lock + wake IPC
/// If another CineeCatch instance is already running, wakes its main window, forwards any CLI files, and exits immediately!
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn acquire_single_instance_or_exit(cli_paths: &[String]) -> Option<std::net::TcpListener> {
    use std::io::Write;

    #[cfg(target_os = "windows")]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn CreateMutexW(
                lp_mutex_attributes: *const std::ffi::c_void,
                b_initial_owner: i32,
                lp_name: *const u16,
            ) -> *mut std::ffi::c_void;
            fn GetLastError() -> u32;
        }
        const ERROR_ALREADY_EXISTS: u32 = 183;
        let mutex_name = if IS_CINEEDROP {
            "Local\\CineeDrop_SingleInstance_Mutex_v1\0"
        } else {
            "Local\\CineeCatch_SingleInstance_Mutex_v1\0"
        };
        let name_wide: Vec<u16> = mutex_name.encode_utf16().collect();
        unsafe {
            let handle = CreateMutexW(std::ptr::null(), 0, name_wide.as_ptr());
            if !handle.is_null() && GetLastError() == ERROR_ALREADY_EXISTS {
                if let Ok(mut stream) = std::net::TcpStream::connect_timeout(
                    &std::net::SocketAddr::from(([127, 0, 0, 1], SINGLE_INSTANCE_PORT)),
                    std::time::Duration::from_millis(400),
                ) {
                    let payload = if cli_paths.is_empty() {
                        "WAKE\n".to_string()
                    } else {
                        format!("WAKE\n{}\n", cli_paths.join("\n"))
                    };
                    let _ = stream.write_all(payload.as_bytes());
                }
                std::process::exit(0);
            }
            // Intentionally keep mutex handle open for the entire process lifetime
            let _ = handle;
        }
    }

    match std::net::TcpListener::bind(("127.0.0.1", SINGLE_INSTANCE_PORT)) {
        Ok(listener) => Some(listener),
        Err(_) => {
            if let Ok(mut stream) = std::net::TcpStream::connect_timeout(
                &std::net::SocketAddr::from(([127, 0, 0, 1], SINGLE_INSTANCE_PORT)),
                std::time::Duration::from_millis(400),
            ) {
                let payload = if cli_paths.is_empty() {
                    "WAKE\n".to_string()
                } else {
                    format!("WAKE\n{}\n", cli_paths.join("\n"))
                };
                let _ = stream.write_all(payload.as_bytes());
                std::process::exit(0);
            }
            None
        }
    }
}

#[cfg(target_os = "ios")]
fn stage_ios_security_scoped_url(url_str: &str, stage_dir: &std::path::Path) -> Option<String> {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use std::ffi::{CStr, CString};

    unsafe {
        let c_url = CString::new(url_str).ok()?;
        let ns_url_str: *mut AnyObject =
            msg_send![class!(NSString), stringWithUTF8String: c_url.as_ptr()];
        if ns_url_str.is_null() {
            return None;
        }
        let mut ns_url: *mut AnyObject = msg_send![class!(NSURL), URLWithString: ns_url_str];
        if ns_url.is_null() {
            let stripped = url_str.strip_prefix("file://").unwrap_or(url_str);
            let decoded = urlencoding::decode(stripped)
                .map(|c| c.into_owned())
                .unwrap_or_else(|_| stripped.to_string());
            let c_path = CString::new(decoded).ok()?;
            let ns_path_str: *mut AnyObject =
                msg_send![class!(NSString), stringWithUTF8String: c_path.as_ptr()];
            if ns_path_str.is_null() {
                return None;
            }
            ns_url = msg_send![class!(NSURL), fileURLWithPath: ns_path_str];
            if ns_url.is_null() {
                return None;
            }
        }

        let accessed: bool = msg_send![ns_url, startAccessingSecurityScopedResource];
        let path_obj: *mut AnyObject = msg_send![ns_url, path];
        let mut result: Option<String> = None;

        if !path_obj.is_null() {
            let utf8: *const std::os::raw::c_char = msg_send![path_obj, UTF8String];
            if !utf8.is_null() {
                let path_s = CStr::from_ptr(utf8).to_string_lossy().to_string();
                let src_path = std::path::PathBuf::from(&path_s);
                if src_path.is_file() {
                    if let Some(staged) = stage_shared_file_overwrite(stage_dir, &src_path) {
                        logger::log_info(
                            "intake",
                            logger::bi(
                                format!("已暂存 iOS 外部共享文件（权限={}）：{}", accessed, staged),
                                format!(
                                    "Staged iOS security-scoped file (accessed={}): {}",
                                    accessed, staged
                                ),
                            ),
                        );
                        result = Some(staged);
                    } else {
                        logger::log_warn(
                            "intake",
                            logger::bi(
                                format!("iOS 外部共享文件复制失败：{}", path_s),
                                format!("iOS security-scoped copy failed for: {}", path_s),
                            ),
                        );
                    }
                }
            }
        }

        if accessed {
            let _: () = msg_send![ns_url, stopAccessingSecurityScopedResource];
        }
        result
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let pending_files = Arc::new(PendingSharedFiles(RwLock::new(Vec::new())));
    let pending_shortcut = Arc::new(PendingShortcutAction(RwLock::new(None)));

    // Capture any file paths passed via CLI / "Open With" on Windows/Linux
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let single_instance_listener = {
        let cli_paths: Vec<String> = std::env::args()
            .skip(1)
            .filter(|a| !a.starts_with('-') && std::path::Path::new(a).exists())
            .collect();
        let listener = acquire_single_instance_or_exit(&cli_paths);
        if !cli_paths.is_empty() {
            pending_files.0.write().extend(cli_paths);
        }
        listener
    };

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
                        #[cfg(target_os = "linux")]
                        {
                            let tray_ok = window
                                .app_handle()
                                .try_state::<Arc<TrayIconAvailable>>()
                                .map(|t| t.0.load(std::sync::atomic::Ordering::Relaxed))
                                .unwrap_or(false)
                                && linux_status_notifier_active();
                            if tray_ok {
                                let _ = window.hide();
                            } else {
                                // Keep icon visible in Raspberry Pi / Debian taskbar when no tray host exists!
                                let _ = window.minimize();
                            }
                        }
                        #[cfg(not(target_os = "linux"))]
                        {
                            let _ = window.hide();
                        }
                    } else {
                        window.app_handle().exit(0);
                    }
                }
            }
        });

    let pending_for_setup = pending_files.clone();
    let pending_shortcut_for_setup = pending_shortcut.clone();
    let app = builder
        .setup(move |app| {
            let handle = app.handle().clone();
            let settings_state = SettingsState::new(&handle);
            logger::init_persistent_logger(&handle);
            let cap_state = CaptureState::new();
            let p2p_state = P2pState::new(handle.clone(), settings_state.clone());
            let cloud_state =
                CloudRoomState::new(handle.clone(), p2p_state.clone(), settings_state.clone());

            app.manage(pending_for_setup.clone());
            app.manage(pending_shortcut_for_setup.clone());
            app.manage(settings_state.clone());
            app.manage(cap_state.clone());
            app.manage(p2p_state.clone());
            app.manage(cloud_state.clone());

            spawn_p2p_services(p2p_state, cloud_state);

            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            {
                let tray_available = Arc::new(TrayIconAvailable(std::sync::atomic::AtomicBool::new(false)));
                app.manage(tray_available.clone());
                let initial_cfg = settings_state.get();
                let tray_ok = setup_desktop_features(
                    app,
                    cap_state,
                    &initial_cfg.capture_shortcut,
                    &initial_cfg.language,
                )?;
                tray_available
                    .0
                    .store(tray_ok, std::sync::atomic::Ordering::Relaxed);
                if let Some(main_win) = app.get_webview_window("main") {
                    let _ = main_win.set_title(&format!("{} v{}", app_brand_name(), env!("CARGO_PKG_VERSION")));
                    // Explicitly apply crisp 128x128 app icon to main window & Windows 10 taskbar (Item #14)
                    if let Ok(icon_img) =
                        tauri::image::Image::from_bytes(include_bytes!("../icons/128x128.png"))
                    {
                        let _ = main_win.set_icon(icon_img);
                    }
                    #[cfg(target_os = "windows")]
                    {
                        if let Ok(hwnd) = main_win.hwnd() {
                            #[link(name = "user32")]
                            extern "system" {
                                fn LoadImageW(
                                    hinst: *mut std::ffi::c_void,
                                    name: *const u16,
                                    r#type: u32,
                                    cx: i32,
                                    cy: i32,
                                    fuload: u32,
                                ) -> *mut std::ffi::c_void;
                                fn SendMessageW(
                                    hwnd: *mut std::ffi::c_void,
                                    msg: u32,
                                    wparam: usize,
                                    lparam: isize,
                                ) -> isize;
                            }
                            #[link(name = "kernel32")]
                            extern "system" {
                                fn GetModuleHandleW(lp_module_name: *const u16) -> *mut std::ffi::c_void;
                            }
                            const IMAGE_ICON: u32 = 1;
                            const LR_DEFAULTSIZE: u32 = 0x0040;
                            const LR_SHARED: u32 = 0x8000;
                            const WM_SETICON: u32 = 0x0080;
                            const ICON_SMALL: usize = 0;
                            const ICON_BIG: usize = 1;
                            unsafe {
                                let hmod = GetModuleHandleW(std::ptr::null());
                                // Tauri embeds icon.ico at resource ID 32512
                                let hicon_big = LoadImageW(
                                    hmod,
                                    32512usize as *const u16,
                                    IMAGE_ICON,
                                    0,
                                    0,
                                    LR_DEFAULTSIZE | LR_SHARED,
                                );
                                if !hicon_big.is_null() {
                                    SendMessageW(
                                        hwnd.0 as *mut std::ffi::c_void,
                                        WM_SETICON,
                                        ICON_BIG,
                                        hicon_big as isize,
                                    );
                                    SendMessageW(
                                        hwnd.0 as *mut std::ffi::c_void,
                                        WM_SETICON,
                                        ICON_SMALL,
                                        hicon_big as isize,
                                    );
                                }
                            }
                        }
                    }
                    let is_first_launch = settings_state
                        .consume_first_launch_for_version(env!("CARGO_PKG_VERSION"));
                    // v0.50.0 Item #1: First install & first launch after upgrading a new version ALWAYS show & focus
                    // the main UI immediately (even if `start_minimized` was previously enabled in saved settings)!
                    // On subsequent launches, respect `start_minimized` (or show & focus cleanly when disabled).
                    if initial_cfg.start_minimized && !is_first_launch {
                        #[cfg(target_os = "linux")]
                        {
                            if tray_ok && linux_status_notifier_active() {
                                let _ = main_win.hide();
                            } else {
                                let _ = main_win.minimize();
                            }
                        }
                        #[cfg(not(target_os = "linux"))]
                        {
                            let _ = main_win.hide();
                        }
                    } else {
                        let _ = main_win.unminimize();
                        let _ = main_win.show();
                        let _ = main_win.set_focus();
                    }
                }

                // Single-instance wake listener: brings existing window to foreground when a second instance is launched (Item #7)
                if let Some(listener) = single_instance_listener {
                    let wake_handle = app.handle().clone();
                    let wake_pending = pending_for_setup.clone();
                    std::thread::spawn(move || {
                        use std::io::Read;
                        for stream in listener.incoming().flatten() {
                            let mut s = stream;
                            let _ = s.set_read_timeout(Some(std::time::Duration::from_millis(300)));
                            let mut buf = String::new();
                            let _ = s.read_to_string(&mut buf);
                            let incoming_paths: Vec<String> = buf
                                .lines()
                                .skip(1)
                                .map(|l| l.trim().to_string())
                                .filter(|l| !l.is_empty() && std::path::Path::new(l).exists())
                                .collect();
                            if !incoming_paths.is_empty() {
                                wake_pending.0.write().extend(incoming_paths.clone());
                                let _ = wake_handle.emit("app://incoming-shared-files", incoming_paths);
                            }
                            if let Some(win) = wake_handle.get_webview_window("main") {
                                let _ = win.unminimize();
                                let _ = win.show();
                                let _ = win.set_focus();
                            }
                        }
                    });
                }
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            intake::take_pending_shared_files,
            intake::take_pending_shortcut_action,
            intake::ios_begin_background_keepalive,
            capture::get_platform_info,
            capture::list_monitors,
            capture::capture_fullscreen,
            capture::start_region_capture,
            capture::get_latest_capture_snapshot,
            capture::overlay_ready_show,
            capture::finish_region_capture,
            capture::macos_reset_screen_capture_permission,
            capture::copy_image_to_clipboard,
            capture::read_image_from_clipboard,
            capture::copy_text_to_clipboard,
            capture::read_text_from_clipboard,
            capture::save_image_file,
            ocr::get_ocr_capabilities,
            ocr::ocr_recognize_native,
            ocr::ocr_recognize_ai,
            ocr::ocr_test_ai_connection,
            p2p::p2p_get_status,
            p2p::p2p_get_full_history,
            p2p::p2p_export_history_text,
            p2p::p2p_push_text_all,
            p2p::p2p_set_sync_peers,
            p2p::p2p_sync_clipboard_once,
            p2p::p2p_delete_history_item,
            p2p::p2p_clear_history,
            p2p::p2p_clear_clipboard,
            p2p::p2p_clear_clipboard_all,
            p2p::expand_paths_recursive,
            p2p::expand_paths_with_rel,
            p2p::summarize_staged_paths,
            p2p::copy_files_to_clipboard,
            p2p::push_current_clipboard_all,
            p2p::p2p_get_qr_portal,
            p2p::p2p_share_to_portal,
            p2p::list_mobile_save_dirs,
            p2p::ios_pick_folder_with_bookmark,
            p2p::ios_get_icloud_downloads_bookmark,
            p2p::ios_get_icloud_documents_bookmark,
            p2p::p2p_update_settings,
            p2p::p2p_add_manual_peer,
            p2p::p2p_send_clipboard,
            p2p::p2p_send_file,
            p2p::stage_temp_upload_file,
            p2p::stage_mobile_file_paths,
            p2p::stage_temp_upload_chunk,
            p2p::pause_active_transfer,
            p2p::resume_active_transfer,
            p2p::cancel_active_transfer,
            p2p::open_received_file,
            p2p::open_multiple_files,
            p2p::open_file_folder,
            p2p::open_multiple_folders,
            p2p::copy_files_to_directory,
            p2p::start_native_file_drag,
            p2p::pick_files_and_folders_native,
            p2p::read_local_image_as_data_url,
            p2p::get_fs_quick_roots,
            p2p::list_fs_entries,
            cloud_room::cloud_get_status,
            cloud_room::cloud_ping_presence,
            cloud_room::cloud_remove_known_peer,
            cloud_room::cloud_reconnect_room,
            cloud_room::cloud_join_room,
            cloud_room::cloud_leave_room,
            cloud_room::cloud_send_clipboard,
            cloud_room::cloud_send_file,
            cloud_room::verify_transfer_batch,
            cloud_room::diagnose_network_and_relays,
            s3_relay::cloud_test_custom_relay,
            storage::load_capture_history,
            storage::save_capture_history_item,
            storage::delete_capture_history_item,
            storage::clear_capture_history,
            storage::save_whiteboard_autosave,
            storage::load_whiteboard_autosave,
            storage::get_cache_stats,
            storage::clear_app_cache,
            storage::cleanup_staged_files,
            settings::get_app_settings,
            settings::save_app_settings,
            logger::get_app_logs,
            logger::append_frontend_log,
            logger::clear_app_logs,
            logger::export_app_logs_text,
            logger::save_text_file,
            logger::export_text_file_ios,
        ])
        .build(tauri::generate_context!())
        .expect("error while building CineeCatch application");

    app.run(move |app_handle, event| {
        if let tauri::RunEvent::Exit = &event {
            if let Some(cs) = app_handle.try_state::<Arc<CloudRoomState>>() {
                cs.send_leave_sync();
            }
        }
        #[cfg(any(target_os = "ios", target_os = "macos"))]
        if let tauri::RunEvent::Opened { urls } = event {
            let mut staged_paths = Vec::new();
            let stage_dir = crate::storage::shared_inbox_dir(app_handle);
            let _ = std::fs::create_dir_all(&stage_dir);

            for url in urls {
                // Handle custom URL scheme: cineecatch:// or cineedrop://
                if url.scheme().eq_ignore_ascii_case("cineecatch")
                    || url.scheme().eq_ignore_ascii_case("cineedrop")
                {
                    let host = url.host_str().unwrap_or("").to_lowercase();
                    let path_seg = url.path().trim_matches('/').to_lowercase();
                    if host.contains("share") || path_seg.contains("share") {
                        #[cfg(target_os = "ios")]
                        {
                            let ext_files = drain_ios_share_extension_items(app_handle);
                            staged_paths.extend(ext_files);
                        }
                        continue;
                    }
                    let action = if host.contains("full") || path_seg.contains("full") {
                        "full"
                    } else {
                        "clip"
                    };
                    logger::log_info(
                        "intake",
                        logger::bi(
                            format!("收到快捷指令回调动作：{}", action),
                            format!("Received cineecatch:// shortcut action: {}", action),
                        ),
                    );
                    if let Some(pending) = app_handle.try_state::<Arc<PendingShortcutAction>>() {
                        *pending.0.write() = Some(action.to_string());
                    }
                    let _ = app_handle.emit("app://shortcut-capture", action.to_string());
                    continue;
                }

                // On iOS 17+/27 with LSSupportsOpeningDocumentsInPlace=true (WeChat / Photos / Files "Open With CineeCatch"),
                // iOS passes an external security-scoped file:// URL whose filesystem read fails with EPERM unless
                // `startAccessingSecurityScopedResource` is called FIRST!
                #[cfg(target_os = "ios")]
                if let Some(staged) = stage_ios_security_scoped_url(url.as_str(), &stage_dir) {
                    staged_paths.push(staged);
                    continue;
                }

                let raw_path = url.to_file_path().ok().or_else(|| {
                    let decoded = urlencoding::decode(url.path()).ok()?.into_owned();
                    let p = std::path::PathBuf::from(decoded);
                    if p.exists() {
                        Some(p)
                    } else {
                        None
                    }
                });

                if let Some(src_path) = raw_path {
                    if src_path.exists() {
                        if let Some(staged) = stage_shared_file_overwrite(&stage_dir, &src_path) {
                            logger::log_info(
                                "intake",
                                logger::bi(
                                    format!("已暂存外部传入文件：{}", staged),
                                    format!("Staged incoming shared file: {}", staged),
                                ),
                            );
                            staged_paths.push(staged);
                        } else {
                            let s = src_path.to_string_lossy().to_string();
                            logger::log_warn(
                                "intake",
                                logger::bi(
                                    format!("复制暂存失败，直接使用原路径：{}", s),
                                    format!("Copy failed, using direct shared path: {}", s),
                                ),
                            );
                            staged_paths.push(s);
                        }
                    }
                }
            }
            if !staged_paths.is_empty() {
                if let Some(pending) = app_handle.try_state::<Arc<PendingSharedFiles>>() {
                    push_dedup_pending_shared_files(&pending, &staged_paths);
                }
                let _ = app_handle.emit("app://incoming-shared-files", staged_paths.clone());
                // Cold-start iOS WeChat delivery guard (v0.37.0 Item #16):
                // If WebView wasn't mounted yet when RunEvent::Opened fired, re-emit at +450ms & +1200ms
                // ONLY if PendingSharedFiles has not yet been consumed!
                let ah_retry = app_handle.clone();
                tauri::async_runtime::spawn(async move {
                    for delay_ms in [450u64, 750u64] {
                        tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
                        if let Some(pending) = ah_retry.try_state::<Arc<PendingSharedFiles>>() {
                            let cur = pending.0.read().clone();
                            if cur.is_empty() {
                                break;
                            }
                            let _ = ah_retry.emit("app://incoming-shared-files", cur);
                        }
                    }
                });
            }
        }
        #[cfg(not(any(target_os = "ios", target_os = "macos")))]
        let _ = (app_handle, event);
    });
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
            // Fire on Released so Alt key is already up (prevents Windows WM_SYSKEYDOWN modal menu loop deadlock!)
            if event.state() == ShortcutState::Released {
                let handle = h.clone();
                let cs = cap_state.clone();
                let (hide, mon_id) = handle
                    .try_state::<Arc<SettingsState>>()
                    .map(|s| {
                        let cfg = s.get();
                        (cfg.hide_main_on_capture, cfg.capture_monitor_id)
                    })
                    .unwrap_or((true, None));
                // Always invoke trigger_region_capture_flow directly from Rust (same deterministic path whether
                // hide_main_on_capture is ON or OFF; respects user's Settings display selection!)
                tauri::async_runtime::spawn(async move {
                    let _ = capture::trigger_region_capture_flow(handle, cs, mon_id, hide).await;
                });
            }
        })
        .map_err(|e| format!("注册快捷键失败: {}", e))
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn build_localized_tray_menu(
    app: &tauri::AppHandle,
    lang: &str,
) -> Result<tauri::menu::Menu<tauri::Wry>, Box<dyn std::error::Error>> {
    use tauri::menu::{Menu, MenuItem};
    let is_en = lang.eq_ignore_ascii_case("en");
    let sync_i = MenuItem::with_id(app, "airsync", if is_en { "AirSync" } else { "隔空快传" }, true, None::<&str>)?;
    let guide_i = MenuItem::with_id(app, "guide", if is_en { "User Guide" } else { "使用说明" }, true, None::<&str>)?;
    let log_i = MenuItem::with_id(app, "changelog", if is_en { "Change Log" } else { "更新日志" }, true, None::<&str>)?;
    let settings_i = MenuItem::with_id(app, "settings", if is_en { "Settings" } else { "软件设置" }, true, None::<&str>)?;
    let show_lbl = if is_en {
        if IS_CINEEDROP { "Show CineeDrop" } else { "Show CineeCatch" }
    } else {
        "显示主界面"
    };
    let show_i = MenuItem::with_id(app, "show", show_lbl, true, None::<&str>)?;
    let quit_i = MenuItem::with_id(app, "quit", if is_en { "Quit" } else { "退出程序" }, true, None::<&str>)?;

    if IS_CINEEDROP {
        #[cfg(target_os = "linux")]
        let menu = Menu::with_items(app, &[&show_i, &sync_i, &guide_i, &log_i, &settings_i, &quit_i])?;
        #[cfg(not(target_os = "linux"))]
        let menu = Menu::with_items(app, &[&sync_i, &guide_i, &log_i, &settings_i, &show_i, &quit_i])?;
        return Ok(menu);
    }

    let capture_i = MenuItem::with_id(app, "capture", if is_en { "Screen Capture" } else { "截图快捕" }, true, None::<&str>)?;
    let board_i = MenuItem::with_id(app, "whiteboard", if is_en { "Whiteboard" } else { "白板涂鸦" }, true, None::<&str>)?;
    let ocr_i = MenuItem::with_id(app, "ocr", if is_en { "Image OCR" } else { "图转文字" }, true, None::<&str>)?;
    #[cfg(target_os = "linux")]
    let menu = Menu::with_items(
        app,
        &[
            &show_i,
            &capture_i,
            &board_i,
            &ocr_i,
            &sync_i,
            &guide_i,
            &log_i,
            &settings_i,
            &quit_i,
        ],
    )?;
    #[cfg(not(target_os = "linux"))]
    let menu = Menu::with_items(
        app,
        &[
            &capture_i,
            &board_i,
            &ocr_i,
            &sync_i,
            &guide_i,
            &log_i,
            &settings_i,
            &show_i,
            &quit_i,
        ],
    )?;
    Ok(menu)
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn refresh_desktop_tray_menu(app: &tauri::AppHandle, lang: &str) {
    if let Some(tray) = app.tray_by_id("main-tray") {
        if let Ok(menu) = build_localized_tray_menu(app, lang) {
            let _ = tray.set_menu(Some(menu));
        }
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn setup_desktop_features(
    app: &mut tauri::App,
    cap_state: Arc<CaptureState>,
    shortcut_str: &str,
    lang: &str,
) -> Result<bool, Box<dyn std::error::Error>> {
    use tauri::{
        tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
        Emitter,
    };

    let menu = build_localized_tray_menu(app.handle(), lang)?;

    let tray_cap_state = cap_state.clone();
    #[cfg(target_os = "linux")]
    ensure_linux_user_icons();
    #[cfg(target_os = "linux")]
    let tray_icon_img = tauri::image::Image::from_bytes(include_bytes!("../icons/32x32.png"))
        .ok()
        .or_else(|| app.default_window_icon().cloned());
    #[cfg(not(target_os = "linux"))]
    let tray_icon_img = tauri::image::Image::from_bytes(include_bytes!("../icons/128x128.png"))
        .ok()
        .or_else(|| app.default_window_icon().cloned());

    let mut tray_ok = false;
    if let Some(icon_img) = tray_icon_img {
        #[allow(unused_mut)]
        let mut builder = TrayIconBuilder::with_id("main-tray")
            .icon(icon_img)
            .tooltip(&format!("{} v{}", app_brand_name(), env!("CARGO_PKG_VERSION")))
            .menu(&menu);

        // On Linux (especially Raspberry Pi OS Wayfire / labwc / PIXEL wf-panel-pi), libayatana-appindicator3
        // loads the tray icon PNG from a file on disk; explicitly pinning temp_dir_path to a stable
        // user-accessible cache directory fixes invisible tray icons!
        #[cfg(target_os = "linux")]
        {
            let tray_dir = app
                .path()
                .app_cache_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("cineecatch"))
                .join("tray-icon");
            let _ = std::fs::create_dir_all(&tray_dir);
            builder = builder.temp_dir_path(tray_dir);
        }

        match builder
            .on_menu_event(move |app_handle, event| {
                let show_main = || {
                    if let Some(win) = app_handle.get_webview_window("main") {
                        let _ = win.unminimize();
                        let _ = win.show();
                        let _ = win.set_focus();
                    }
                };
                match event.id.as_ref() {
                    "capture" => {
                        let h = app_handle.clone();
                        let cs = tray_cap_state.clone();
                        let mon_id = h
                            .try_state::<Arc<SettingsState>>()
                            .and_then(|s| s.get().capture_monitor_id);
                        tauri::async_runtime::spawn(async move {
                            let _ = capture::trigger_region_capture_flow(h, cs, mon_id, true).await;
                        });
                    }
                    "whiteboard" => {
                        show_main();
                        let _ = app_handle.emit("nav://switch-tab", "whiteboard");
                    }
                    "ocr" => {
                        show_main();
                        let _ = app_handle.emit("nav://switch-tab", "ocr");
                    }
                    "airsync" => {
                        show_main();
                        let _ = app_handle.emit("nav://switch-tab", "airsync");
                    }
                    "guide" => {
                        show_main();
                        let _ = app_handle.emit("nav://open-guide", true);
                    }
                    "changelog" => {
                        show_main();
                        let _ = app_handle.emit("nav://open-changelog", true);
                    }
                    "settings" => {
                        show_main();
                        let _ = app_handle.emit("nav://open-settings", true);
                    }
                    "show" => {
                        show_main();
                    }
                    "quit" => {
                        if let Some(cs) = app_handle.try_state::<Arc<CloudRoomState>>() {
                            cs.send_leave_sync();
                        }
                        app_handle.exit(0);
                    }
                    _ => {}
                }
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
            .build(app)
        {
            Ok(_) => {
                tray_ok = true;
            }
            Err(e) => {
                logger::log_warn(
                    "tray",
                    logger::bi(
                        format!("系统托盘图标暂不可用（{}），关闭窗口时将自动最小化到任务栏", e),
                        format!(
                            "System tray icon init unavailable ({}); closing window will minimize to taskbar instead",
                            e
                        ),
                    ),
                );
            }
        }
    }

    if !IS_CINEEDROP {
        let _ = register_desktop_capture_shortcut(app.handle(), shortcut_str, cap_state);
    }

    Ok(tray_ok)
}
