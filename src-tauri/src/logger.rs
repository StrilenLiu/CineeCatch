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
                "CineeCatch 妙捕 v{} 已启动（继承 {} 条历史运行日志）",
                env!("CARGO_PKG_VERSION"),
                inherited_count
            ),
            format!(
                "CineeCatch v{} started (inherited {} previous log entries)",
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
#[tauri::command]
pub fn save_text_file(file_path: String, content: String) -> Result<String, String> {
    std::fs::write(&file_path, content.as_bytes())
        .map_err(|e| format!("保存文本/日志文件失败: {}", e))?;
    Ok(file_path)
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
