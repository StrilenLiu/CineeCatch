use chrono::Local;
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, OnceLock,
};
use std::time::{Duration, Instant};

const MAX_LOG_ENTRIES: usize = 2000;
const COMPACT_THRESHOLD_LINES: usize = 2600;

static LOG_LANG_EN: AtomicBool = AtomicBool::new(false);
static LAST_FRONTEND_LOG: OnceLock<Mutex<(String, String, Instant)>> = OnceLock::new();

pub fn set_log_language(lang: &str) {
    LOG_LANG_EN.store(lang.eq_ignore_ascii_case("en"), Ordering::Relaxed);
}

pub fn is_en() -> bool {
    LOG_LANG_EN.load(Ordering::Relaxed)
}

pub fn bi(zh: impl Into<String>, en: impl Into<String>) -> String {
    if is_en() {
        en.into()
    } else {
        zh.into()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LogEntry {
    pub timestamp: String,
    pub level: String,
    pub module: String,
    pub message: String,
}

enum LogDiskCmd {
    Append(String),
    Clear,
}

static GLOBAL_LOGS: OnceLock<RwLock<VecDeque<LogEntry>>> = OnceLock::new();
static LOG_FILE_PATH: OnceLock<RwLock<Option<PathBuf>>> = OnceLock::new();
static LOG_WRITER_TX: OnceLock<mpsc::Sender<LogDiskCmd>> = OnceLock::new();

fn store() -> &'static RwLock<VecDeque<LogEntry>> {
    GLOBAL_LOGS.get_or_init(|| RwLock::new(VecDeque::with_capacity(MAX_LOG_ENTRIES)))
}

fn log_path_cell() -> &'static RwLock<Option<PathBuf>> {
    LOG_FILE_PATH.get_or_init(|| RwLock::new(None))
}

fn format_log_line(e: &LogEntry) -> String {
    let clean_msg = e
        .message
        .replace("\r\n", " ↵ ")
        .replace('\n', " ↵ ")
        .replace('\r', " ");
    format!("[{}] [{}] [{}] {}", e.timestamp, e.level, e.module, clean_msg)
}

fn parse_log_line(line: &str) -> Option<LogEntry> {
    let s = line.trim();
    if !s.starts_with('[') {
        return None;
    }
    let ts_end = s.find("] [")?;
    let timestamp = s[1..ts_end].to_string();
    let rest1 = &s[ts_end + 3..];
    let lvl_end = rest1.find("] [")?;
    let level = rest1[..lvl_end].to_string();
    let rest2 = &rest1[lvl_end + 3..];
    let mod_end = rest2.find("] ")?;
    let module = rest2[..mod_end].to_string();
    let message = rest2[mod_end + 2..].replace(" ↵ ", "\n");
    Some(LogEntry {
        timestamp,
        level,
        module,
        message,
    })
}

fn load_logs_from_file(path: &Path) -> (Vec<LogEntry>, usize) {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return (Vec::new(), 0);
    };
    let mut parsed = Vec::new();
    let mut total_lines = 0usize;
    for line in raw.lines() {
        if line.trim().is_empty() || line.starts_with("===") {
            continue;
        }
        total_lines += 1;
        if let Some(entry) = parse_log_line(line) {
            parsed.push(entry);
        }
    }
    if parsed.len() > MAX_LOG_ENTRIES {
        let drop_n = parsed.len() - MAX_LOG_ENTRIES;
        parsed.drain(0..drop_n);
    }
    (parsed, total_lines)
}

fn rewrite_logs_file(path: &Path, entries: &[LogEntry]) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("log.tmp");
    let mut buf = String::with_capacity(entries.len() * 96);
    for e in entries {
        buf.push_str(&format_log_line(e));
        buf.push('\n');
    }
    if std::fs::write(&tmp, buf.as_bytes()).is_ok() {
        let _ = std::fs::rename(&tmp, path).or_else(|_| {
            let r = std::fs::write(path, buf.as_bytes());
            let _ = std::fs::remove_file(&tmp);
            r
        });
    }
}

fn ensure_disk_writer() -> &'static mpsc::Sender<LogDiskCmd> {
    LOG_WRITER_TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<LogDiskCmd>();
        std::thread::spawn(move || {
            let mut appended_since_compact: usize = 0;
            while let Ok(cmd) = rx.recv() {
                let path_opt = log_path_cell().read().clone();
                let Some(path) = path_opt else {
                    continue;
                };
                match cmd {
                    LogDiskCmd::Append(line) => {
                        if let Some(parent) = path.parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path)
                        {
                            let _ = writeln!(f, "{}", line);
                        }
                        appended_since_compact += 1;
                        if appended_since_compact >= 300 {
                            appended_since_compact = 0;
                            let snapshot: Vec<LogEntry> = store().read().iter().cloned().collect();
                            rewrite_logs_file(&path, &snapshot);
                        }
                    }
                    LogDiskCmd::Clear => {
                        appended_since_compact = 0;
                        let _ = std::fs::write(&path, b"");
                    }
                }
            }
        });
        tx
    })
}

/// Initialize persistent rolling diagnostic log file in app data directory so logs survive restarts
/// and seamlessly inherit across version upgrades (v0.40.0 Item #2).
pub fn init_persistent_logger(app: &tauri::AppHandle) {
    let path = crate::storage::app_storage_dir(app).join("cineecatch.log");
    *log_path_cell().write() = Some(path.clone());

    let (inherited, raw_line_count) = load_logs_from_file(&path);
    let inherited_count = inherited.len();
    if inherited_count > 0 {
        let mut guard = store().write();
        // Preserve any early boot entries logged before init_persistent_logger ran
        let early: Vec<LogEntry> = guard.drain(..).collect();
        for e in inherited {
            if guard.len() >= MAX_LOG_ENTRIES {
                guard.pop_front();
            }
            guard.push_back(e);
        }
        for e in early {
            if guard.len() >= MAX_LOG_ENTRIES {
                guard.pop_front();
            }
            guard.push_back(e);
        }
        if raw_line_count > COMPACT_THRESHOLD_LINES {
            let snap: Vec<LogEntry> = guard.iter().cloned().collect();
            drop(guard);
            rewrite_logs_file(&path, &snap);
        }
    }

    let _ = ensure_disk_writer();
    log_info(
        "app",
        bi(
            format!(
                "{} v{} 已启动（继承 {} 条历史运行日志）",
                crate::app_brand_zh(),
                env!("CARGO_PKG_VERSION"),
                inherited_count
            ),
            format!(
                "{} v{} started (inherited {} previous log entries)",
                crate::app_brand_name(),
                env!("CARGO_PKG_VERSION"),
                inherited_count
            ),
        ),
    );
}

pub fn log_entry(level: &str, module: &str, message: impl Into<String>) {
    let entry = LogEntry {
        timestamp: Local::now().format("%Y-%m-%d %H:%M:%S%.3f").to_string(),
        level: level.to_uppercase(),
        module: module.to_string(),
        message: message.into(),
    };
    let line = format_log_line(&entry);
    {
        let mut guard = store().write();
        if guard.len() >= MAX_LOG_ENTRIES {
            guard.pop_front();
        }
        guard.push_back(entry);
    }
    if log_path_cell().read().is_some() {
        let _ = ensure_disk_writer().send(LogDiskCmd::Append(line));
    }
}

pub fn log_info(module: &str, msg: impl Into<String>) {
    log_entry("INFO", module, msg);
}

pub fn log_warn(module: &str, msg: impl Into<String>) {
    log_entry("WARN", module, msg);
}

pub fn log_error(module: &str, msg: impl Into<String>) {
    log_entry("ERROR", module, msg);
}

pub fn format_logs_text() -> String {
    let guard = store().read();
    let mut out = String::new();
    let header = if is_en() {
        format!(
            "=== CineeCatch v{} Diagnostic Log (Exported {} · {} entries) ===\n",
            env!("CARGO_PKG_VERSION"),
            Local::now().format("%Y-%m-%d %H:%M:%S"),
            guard.len()
        )
    } else {
        format!(
            "=== CineeCatch 妙捕 v{} 运行诊断日志（导出时间 {} · 共 {} 条） ===\n",
            env!("CARGO_PKG_VERSION"),
            Local::now().format("%Y-%m-%d %H:%M:%S"),
            guard.len()
        )
    };
    out.push_str(&header);
    for e in guard.iter() {
        out.push_str(&format_log_line(e));
        out.push('\n');
    }
    out
}

#[tauri::command]
pub fn get_app_logs() -> Vec<LogEntry> {
    store().read().iter().cloned().collect()
}

#[tauri::command]
pub fn append_frontend_log(level: String, module: String, message: String) {
    let clean_mod = module
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(24)
        .collect::<String>();
    let module_name = if clean_mod.is_empty() {
        "toast".to_string()
    } else {
        clean_mod
    };
    let trimmed = message.trim();
    if trimmed.is_empty() {
        return;
    }
    // Limit stored message length to protect log compactness
    let clean_msg: String = if trimmed.chars().count() > 400 {
        format!("{}…", trimmed.chars().take(400).collect::<String>())
    } else {
        trimmed.to_string()
    };

    // Deduplicate identical consecutive frontend toast logs within 2 seconds
    let dedup = LAST_FRONTEND_LOG
        .get_or_init(|| Mutex::new((String::new(), String::new(), Instant::now() - Duration::from_secs(10))));
    {
        let mut last = dedup.lock();
        if last.0 == module_name
            && last.1 == clean_msg
            && last.2.elapsed() < Duration::from_secs(2)
        {
            return;
        }
        *last = (module_name.clone(), clean_msg.clone(), Instant::now());
    }

    let lvl = match level.trim().to_ascii_uppercase().as_str() {
        "ERROR" => "ERROR",
        "WARN" | "WARNING" => "WARN",
        _ => "INFO",
    };
    log_entry(lvl, &module_name, clean_msg);
}

#[tauri::command]
pub fn clear_app_logs() {
    store().write().clear();
    if log_path_cell().read().is_some() {
        let _ = ensure_disk_writer().send(LogDiskCmd::Clear);
    }
    log_info(
        "logger",
        bi("用户已清空运行日志", "Diagnostic logs cleared by user"),
    );
}

#[tauri::command]
pub fn export_app_logs_text() -> String {
    format_logs_text()
}

/// Native Rust text file writer — bypasses Tauri v2 JS plugin:fs ACL restrictions on macOS/Win/Linux!
/// Also safely strips `file://` URLs & percent-encoding returned by mobile/macOS file dialogs.
#[tauri::command]
pub fn save_text_file(file_path: String, content: String) -> Result<String, String> {
    let cleaned = if let Some(stripped) = file_path.strip_prefix("file://") {
        let dec = urlencoding::decode(stripped)
            .map(|c| c.into_owned())
            .unwrap_or_else(|_| stripped.to_string());
        #[cfg(target_os = "windows")]
        {
            dec.trim_start_matches('/').to_string()
        }
        #[cfg(not(target_os = "windows"))]
        {
            dec
        }
    } else {
        file_path.clone()
    };
    let target = PathBuf::from(&cleaned);
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    std::fs::write(&target, content.as_bytes())
        .map_err(|e| format!("保存文本/日志文件失败: {}", e))?;
    Ok(cleaned)
}

/// Native iOS text/log exporter via `UIDocumentPickerViewController` (Export Mode = 2) (v0.45.0 Item #14).
/// Avoids iOS sandbox `os error 2` / `EPERM` when exporting logs or transfer history to iCloud Drive,
/// OneDrive, On My iPhone, Downloads, or custom Files providers!
#[tauri::command]
pub async fn export_text_file_ios(
    app_handle: tauri::AppHandle,
    window: tauri::WebviewWindow,
    file_name: String,
    content: String,
) -> Result<String, String> {
    #[cfg(target_os = "ios")]
    {
        use objc2::runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Sel};
        use objc2::{class, msg_send};
        use std::ffi::{CStr, CString};
        use std::sync::Mutex;
        use tauri::Manager;

        let safe_name = crate::p2p::sanitize_filename_pub(&file_name);
        let export_dir = app_handle
            .path()
            .app_cache_dir()
            .unwrap_or_else(|_| std::env::temp_dir())
            .join("ios_exports");
        let _ = std::fs::create_dir_all(&export_dir);
        let temp_file = export_dir.join(&safe_name);
        std::fs::write(&temp_file, content.as_bytes())
            .map_err(|e| format!("创建临时导出文件失败: {}", e))?;
        let temp_path_str = temp_file.to_string_lossy().to_string();

        static EXPORT_TX: OnceLock<Mutex<Option<tokio::sync::oneshot::Sender<Option<String>>>>> =
            OnceLock::new();
        static ACTIVE_EXPORT_DELEGATE: std::sync::atomic::AtomicPtr<AnyObject> =
            std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

        let (tx, rx) = tokio::sync::oneshot::channel::<Option<String>>();
        {
            let slot = EXPORT_TX.get_or_init(|| Mutex::new(None));
            *slot.lock().unwrap() = Some(tx);
        }

        let path_for_ui = temp_path_str.clone();
        window
            .run_on_main_thread(move || unsafe {
                let del_cls: &AnyClass =
                    if let Some(c) = AnyClass::get(c"CineeCatchTextExportDelegate") {
                        c
                    } else {
                        let mut b = ClassBuilder::new(
                            c"CineeCatchTextExportDelegate",
                            class!(NSObject),
                        )
                        .expect("register CineeCatchTextExportDelegate");

                        unsafe extern "C-unwind" fn did_pick(
                            _this: *mut AnyObject,
                            _cmd: Sel,
                            _controller: *mut AnyObject,
                            urls: *mut AnyObject,
                        ) {
                            let mut dest_str: Option<String> = None;
                            if !urls.is_null() {
                                let count: usize = msg_send![urls, count];
                                if count > 0 {
                                    let url: *mut AnyObject =
                                        msg_send![urls, objectAtIndex: 0usize];
                                    if !url.is_null() {
                                        let p_ns: *mut AnyObject = msg_send![url, path];
                                        if !p_ns.is_null() {
                                            let cptr: *const std::os::raw::c_char =
                                                msg_send![p_ns, UTF8String];
                                            if !cptr.is_null() {
                                                dest_str = Some(
                                                    CStr::from_ptr(cptr)
                                                        .to_string_lossy()
                                                        .to_string(),
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                            if let Some(slot) = EXPORT_TX.get() {
                                if let Some(sender) = slot.lock().unwrap().take() {
                                    let _ = sender
                                        .send(Some(dest_str.unwrap_or_else(|| "iOS Files".to_string())));
                                }
                            }
                        }

                        unsafe extern "C-unwind" fn did_cancel(
                            _this: *mut AnyObject,
                            _cmd: Sel,
                            _controller: *mut AnyObject,
                        ) {
                            if let Some(slot) = EXPORT_TX.get() {
                                if let Some(sender) = slot.lock().unwrap().take() {
                                    let _ = sender.send(None);
                                }
                            }
                        }

                        b.add_method(
                            objc2::sel!(documentPicker:didPickDocumentsAtURLs:),
                            did_pick
                                as unsafe extern "C-unwind" fn(
                                    *mut AnyObject,
                                    Sel,
                                    *mut AnyObject,
                                    *mut AnyObject,
                                ),
                        );
                        b.add_method(
                            objc2::sel!(documentPickerWasCancelled:),
                            did_cancel
                                as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject),
                        );
                        b.register()
                    };

                let Ok(c_path) = CString::new(path_for_ui) else {
                    if let Some(slot) = EXPORT_TX.get() {
                        if let Some(sender) = slot.lock().unwrap().take() {
                            let _ = sender.send(None);
                        }
                    }
                    return;
                };
                let ns_path: *mut AnyObject =
                    msg_send![class!(NSString), stringWithUTF8String: c_path.as_ptr()];
                let ns_url: *mut AnyObject = msg_send![class!(NSURL), fileURLWithPath: ns_path];
                if ns_url.is_null() {
                    if let Some(slot) = EXPORT_TX.get() {
                        if let Some(sender) = slot.lock().unwrap().take() {
                            let _ = sender.send(None);
                        }
                    }
                    return;
                }
                let urls_arr: *mut AnyObject = msg_send![class!(NSArray), arrayWithObject: ns_url];
                let picker_alloc: *mut AnyObject =
                    msg_send![class!(UIDocumentPickerViewController), alloc];
                // UIDocumentPickerModeExportToService = 2 (copies into iCloud / OneDrive / On My iPhone safely!)
                let picker: *mut AnyObject = msg_send![
                    picker_alloc,
                    initWithURLs: urls_arr,
                    inMode: 2usize
                ];
                if picker.is_null() {
                    if let Some(slot) = EXPORT_TX.get() {
                        if let Some(sender) = slot.lock().unwrap().take() {
                            let _ = sender.send(None);
                        }
                    }
                    return;
                }

                let del_alloc: *mut AnyObject = msg_send![del_cls, alloc];
                let delegate: *mut AnyObject = msg_send![del_alloc, init];
                let prev = ACTIVE_EXPORT_DELEGATE.swap(delegate, Ordering::SeqCst);
                if !prev.is_null() {
                    let _: () = msg_send![prev, release];
                }
                let _: () = msg_send![picker, setDelegate: delegate];

                let app: *mut AnyObject = msg_send![class!(UIApplication), sharedApplication];
                let mut root_vc: *mut AnyObject = std::ptr::null_mut();
                let scenes: *mut AnyObject = msg_send![app, connectedScenes];
                if !scenes.is_null() {
                    let all_scenes: *mut AnyObject = msg_send![scenes, allObjects];
                    let count: usize = msg_send![all_scenes, count];
                    for i in 0..count {
                        let scene: *mut AnyObject = msg_send![all_scenes, objectAtIndex: i];
                        let is_win_scene: Bool =
                            msg_send![scene, isKindOfClass: class!(UIWindowScene)];
                        if is_win_scene.as_bool() {
                            let wins: *mut AnyObject = msg_send![scene, windows];
                            let wcount: usize = msg_send![wins, count];
                            for j in 0..wcount {
                                let w: *mut AnyObject = msg_send![wins, objectAtIndex: j];
                                let is_key: Bool = msg_send![w, isKeyWindow];
                                if is_key.as_bool() {
                                    root_vc = msg_send![w, rootViewController];
                                    break;
                                }
                            }
                            if root_vc.is_null() && wcount > 0 {
                                let w: *mut AnyObject = msg_send![wins, objectAtIndex: 0usize];
                                root_vc = msg_send![w, rootViewController];
                            }
                        }
                        if !root_vc.is_null() {
                            break;
                        }
                    }
                }
                if root_vc.is_null() {
                    let key_win: *mut AnyObject = msg_send![app, keyWindow];
                    if !key_win.is_null() {
                        root_vc = msg_send![key_win, rootViewController];
                    }
                }
                if root_vc.is_null() {
                    return;
                }
                let mut top_vc = root_vc;
                for _ in 0..8 {
                    let presented: *mut AnyObject = msg_send![top_vc, presentedViewController];
                    if presented.is_null() {
                        break;
                    }
                    top_vc = presented;
                }
                let _: () = msg_send![
                    top_vc,
                    presentViewController: picker,
                    animated: Bool::YES,
                    completion: std::ptr::null_mut::<AnyObject>()
                ];
            })
            .map_err(|e| format!("无法打开 iOS 文件导出选择器: {}", e))?;

        let result = match rx.await {
            Ok(Some(dest)) => Ok(dest),
            _ => Err("CANCELLED".to_string()),
        };
        let _ = std::fs::remove_file(&temp_file);
        result
    }

    #[cfg(not(target_os = "ios"))]
    {
        let _ = (app_handle, window, file_name, content);
        Err("NOT_IOS".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_persistent_log_roundtrip_and_inheritance() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "cineecatch_log_test_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let log_file = tmp_dir.join("cineecatch.log");

        let e1 = LogEntry {
            timestamp: "2026-12-30 23:59:59.123".to_string(),
            level: "INFO".to_string(),
            module: "transfer".to_string(),
            message: "v0.39.0 delivered 2.50 MB ZIP".to_string(),
        };
        let e2 = LogEntry {
            timestamp: "2026-12-31 11:00:00.456".to_string(),
            level: "WARN".to_string(),
            module: "cloud_room".to_string(),
            message: "line1\nline2".to_string(),
        };

        rewrite_logs_file(&log_file, &[e1.clone(), e2.clone()]);
        let (loaded, total) = load_logs_from_file(&log_file);
        assert_eq!(total, 2);
        assert_eq!(loaded, vec![e1, e2]);

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
