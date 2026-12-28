use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

use crate::capture::decode_base64_bytes_clean;
use crate::p2p::TransferRecord;

/// Unified local app storage directory (same local data root as config/logs so all records stay together!)
pub fn app_storage_dir(app: &AppHandle) -> PathBuf {
    let dir = app
        .path()
        .app_data_dir()
        .or_else(|_| app.path().app_config_dir())
        .unwrap_or_else(|_| std::env::temp_dir().join("cineecatch_data"));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn transfer_history_path(app: &AppHandle) -> PathBuf {
    app_storage_dir(app).join("transfer_history.json")
}

pub fn capture_history_dir(app: &AppHandle) -> PathBuf {
    let d = app_storage_dir(app).join("capture_history");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn whiteboard_autosave_dir(app: &AppHandle) -> PathBuf {
    let d = app_storage_dir(app).join("whiteboard");
    let _ = std::fs::create_dir_all(&d);
    d
}

const MAX_PERSISTED_TRANSFER_HISTORY: usize = 1000;
const MAX_INLINE_IMAGE_RECORDS: usize = 30;

/// Load persisted AirSync transfer history from disk on startup (survives app restarts & iOS background reload!).
pub fn load_transfer_history_disk(app: &AppHandle) -> Vec<TransferRecord> {
    let path = transfer_history_path(app);
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<TransferRecord>>(&s).ok())
        .unwrap_or_default()
}

/// Persist AirSync transfer history atomically to disk (keeps up to 1000 records, trims old inline base64 images beyond 30 to keep RAM/disk lean).
pub fn save_transfer_history_disk(app: &AppHandle, records: Vec<TransferRecord>) {
    let path = transfer_history_path(app);
    std::thread::spawn(move || {
        let mut trimmed: Vec<TransferRecord> = records
            .into_iter()
            .take(MAX_PERSISTED_TRANSFER_HISTORY)
            .collect();
        let mut img_seen = 0usize;
        for rec in &mut trimmed {
            if rec.image_base64.is_some() {
                img_seen += 1;
                if img_seen > MAX_INLINE_IMAGE_RECORDS {
                    rec.image_base64 = None;
                }
            }
        }
        if let Ok(json) = serde_json::to_string_pretty(&trimmed) {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, json.as_bytes()).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    });
}

/// Format complete persisted transfer history into a clean human-readable log document for viewing & exporting!
pub fn format_transfer_history_text(records: &[TransferRecord]) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "=== CineeCatch 妙捕 v{} 历史收发记录 (导出时间 {} · 共 {} 条) ===\n\n",
        env!("CARGO_PKG_VERSION"),
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
        records.len()
    ));
    for (idx, r) in records.iter().enumerate() {
        let dir_label = match r.direction.as_str() {
            "incoming" => "接收 <-",
            "pc_shared" => "扫码共享",
            _ => "发送 ->",
        };
        out.push_str(&format!(
            "#{:03} [{}] [{}] [{}] [{}] ({} bytes) {}\n",
            idx + 1,
            r.timestamp,
            dir_label,
            r.peer_name,
            r.kind,
            r.size_bytes,
            r.summary
        ));
        if !r.file_paths.is_empty() {
            for p in &r.file_paths {
                out.push_str(&format!("     路径: {}\n", p));
            }
        } else if let Some(ref p) = r.file_path {
            out.push_str(&format!("     路径: {}\n", p));
        }
        if let Some(ref txt) = r.text_content {
            let preview: String = txt.replace('\n', " ").chars().take(240).collect();
            out.push_str(&format!("     文本: {}\n", preview));
        }
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaptureHistoryRecordMeta {
    pub id: String,
    pub timestamp: String,
    pub width: u32,
    pub height: u32,
    pub label: String,
    pub file_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaptureHistoryItemDto {
    pub id: String,
    pub timestamp: String,
    pub image_base64: String,
    pub width: u32,
    pub height: u32,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhiteboardAutosavePayload {
    pub png_base64: Option<String>,
    pub base_image_base64: Option<String>,
    pub state_json: String,
    pub png_path: String,
}

#[tauri::command]
pub fn load_capture_history(app: AppHandle) -> Vec<CaptureHistoryItemDto> {
    let dir = capture_history_dir(&app);
    let idx_path = dir.join("capture_history.json");
    let metas: Vec<CaptureHistoryRecordMeta> = std::fs::read_to_string(&idx_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    let mut out = Vec::with_capacity(metas.len());
    for m in metas {
        let img_path = dir.join(&m.file_name);
        if let Ok(bytes) = std::fs::read(&img_path) {
            if !bytes.is_empty() {
                let data_url = format!("data:image/png;base64,{}", BASE64.encode(&bytes));
                out.push(CaptureHistoryItemDto {
                    id: m.id,
                    timestamp: m.timestamp,
                    image_base64: data_url,
                    width: m.width,
                    height: m.height,
                    label: m.label,
                });
            }
        }
    }
    out
}

#[tauri::command]
pub fn save_capture_history_item(
    app: AppHandle,
    id: String,
    timestamp: String,
    image_base64: String,
    width: u32,
    height: u32,
    label: String,
) -> Result<(), String> {
    let dir = capture_history_dir(&app);
    let bytes = decode_base64_bytes_clean(&image_base64)?;
    let safe_id: String = id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(48)
        .collect();
    let file_name = format!("cap_{}.png", if safe_id.is_empty() { "item" } else { &safe_id });
    let img_path = dir.join(&file_name);
    std::fs::write(&img_path, &bytes).map_err(|e| format!("保存截图历史图像失败: {}", e))?;

    let idx_path = dir.join("capture_history.json");
    let mut metas: Vec<CaptureHistoryRecordMeta> = std::fs::read_to_string(&idx_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    metas.retain(|m| m.id != id);
    metas.insert(
        0,
        CaptureHistoryRecordMeta {
            id,
            timestamp,
            width,
            height,
            label,
            file_name,
        },
    );
    if metas.len() > 16 {
        for dropped in metas.drain(16..) {
            let _ = std::fs::remove_file(dir.join(dropped.file_name));
        }
    }
    if let Ok(json) = serde_json::to_string_pretty(&metas) {
        let _ = std::fs::write(&idx_path, json);
    }
    Ok(())
}

#[tauri::command]
pub fn delete_capture_history_item(app: AppHandle, id: String) {
    let dir = capture_history_dir(&app);
    let idx_path = dir.join("capture_history.json");
    let mut metas: Vec<CaptureHistoryRecordMeta> = std::fs::read_to_string(&idx_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    let mut removed_files = Vec::new();
    metas.retain(|m| {
        if m.id == id {
            removed_files.push(m.file_name.clone());
            false
        } else {
            true
        }
    });
    for f in removed_files {
        let _ = std::fs::remove_file(dir.join(f));
    }
    if let Ok(json) = serde_json::to_string_pretty(&metas) {
        let _ = std::fs::write(&idx_path, json);
    }
}

#[tauri::command]
pub fn clear_capture_history(app: AppHandle) {
    let dir = capture_history_dir(&app);
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Persist Whiteboard RGBA PNG (with alpha transparency channel!) + optional base screenshot + editable shapes state JSON.
#[tauri::command]
pub fn save_whiteboard_autosave(
    app: AppHandle,
    png_base64: Option<String>,
    base_image_base64: Option<String>,
    state_json: String,
) -> Result<String, String> {
    let dir = whiteboard_autosave_dir(&app);
    let png_path = dir.join("whiteboard_autosave.png");
    let base_path = dir.join("whiteboard_base.png");
    let state_path = dir.join("whiteboard_state.json");

    if let Some(ref b64) = png_base64 {
        if let Ok(bytes) = decode_base64_bytes_clean(b64) {
            let _ = std::fs::write(&png_path, bytes);
        }
    } else {
        let _ = std::fs::remove_file(&png_path);
    }

    if let Some(ref bb64) = base_image_base64 {
        if let Ok(bytes) = decode_base64_bytes_clean(bb64) {
            let _ = std::fs::write(&base_path, bytes);
        }
    } else {
        let _ = std::fs::remove_file(&base_path);
    }

    std::fs::write(&state_path, state_json.as_bytes())
        .map_err(|e| format!("保存白板状态失败: {}", e))?;

    Ok(png_path.to_string_lossy().to_string())
}

#[tauri::command]
pub fn load_whiteboard_autosave(app: AppHandle) -> Option<WhiteboardAutosavePayload> {
    let dir = whiteboard_autosave_dir(&app);
    let png_path = dir.join("whiteboard_autosave.png");
    let base_path = dir.join("whiteboard_base.png");
    let state_path = dir.join("whiteboard_state.json");

    let state_json = std::fs::read_to_string(&state_path).ok()?;
    let png_base64 = std::fs::read(&png_path)
        .ok()
        .filter(|b| !b.is_empty())
        .map(|b| format!("data:image/png;base64,{}", BASE64.encode(b)));
    let base_image_base64 = std::fs::read(&base_path)
        .ok()
        .filter(|b| !b.is_empty())
        .map(|b| format!("data:image/png;base64,{}", BASE64.encode(b)));

    Some(WhiteboardAutosavePayload {
        png_base64,
        base_image_base64,
        state_json,
        png_path: png_path.to_string_lossy().to_string(),
    })
}
