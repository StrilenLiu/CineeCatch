use chrono::Local;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::OnceLock;

const MAX_LOG_ENTRIES: usize = 600;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    pub timestamp: String,
    pub level: String,
    pub module: String,
    pub message: String,
}

static GLOBAL_LOGS: OnceLock<RwLock<VecDeque<LogEntry>>> = OnceLock::new();

fn store() -> &'static RwLock<VecDeque<LogEntry>> {
    GLOBAL_LOGS.get_or_init(|| RwLock::new(VecDeque::with_capacity(MAX_LOG_ENTRIES)))
}

pub fn log_entry(level: &str, module: &str, message: impl Into<String>) {
    let entry = LogEntry {
        timestamp: Local::now().format("%Y-%m-%d %H:%M:%S%.3f").to_string(),
        level: level.to_uppercase(),
        module: module.to_string(),
        message: message.into(),
    };
    let mut guard = store().write();
    if guard.len() >= MAX_LOG_ENTRIES {
        guard.pop_front();
    }
    guard.push_back(entry);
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
    out.push_str(&format!(
        "=== CineeCatch v{} Diagnostic Log (Exported {}) ===\n",
        env!("CARGO_PKG_VERSION"),
        Local::now().format("%Y-%m-%d %H:%M:%S")
    ));
    for e in guard.iter() {
        out.push_str(&format!(
            "[{}] [{}] [{}] {}\n",
            e.timestamp, e.level, e.module, e.message
        ));
    }
    out
}

#[tauri::command]
pub fn get_app_logs() -> Vec<LogEntry> {
    store().read().iter().cloned().collect()
}

#[tauri::command]
pub fn clear_app_logs() {
    store().write().clear();
    log_info("logger", "Diagnostic logs cleared by user");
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
