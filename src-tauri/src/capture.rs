use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use chrono::Local;
use image::{DynamicImage, ImageFormat, RgbaImage};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{io::Cursor, path::PathBuf, sync::Arc, time::Duration};
use tauri::{AppHandle, Emitter, Manager};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub id: u32,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f32,
    pub is_primary: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub label: String,
    pub kind: String, // "element" | "titlebar" | "window" | "taskbar" | "screen"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapturedScreenPayload {
    pub image_base64: String,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f32,
    pub monitor_name: String,
    #[serde(default)]
    pub monitor_x: i32,
    #[serde(default)]
    pub monitor_y: i32,
    #[serde(default)]
    pub cursor_x: Option<f32>,
    #[serde(default)]
    pub cursor_y: Option<f32>,
    #[serde(default)]
    pub snap_rects: Vec<SnapRect>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaptureCompletedEvent {
    pub action: String, // "copy" | "whiteboard" | "ocr" | "p2p" | "preview"
    pub image_base64: String,
    pub width: u32,
    pub height: u32,
}

/// Real-time clipboard state displayed in the exclusive top zone of AirSync Workbench
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveClipboardState {
    /// "empty" | "text" | "html" | "image" | "files"
    pub kind: String,
    /// "local" | peer device name
    pub source_device: String,
    /// "local" | "auto_synced" | "received" | "pushed"
    pub sync_state: String,
    pub summary: String,
    pub text_preview: Option<String>,
    pub html_content: Option<String>,
    pub image_base64: Option<String>,
    pub file_names: Vec<String>,
    pub file_paths: Vec<String>,
    pub size_bytes: u64,
    pub updated_at: String,
}

impl Default for LiveClipboardState {
    fn default() -> Self {
        Self {
            kind: "empty".to_string(),
            source_device: String::new(),
            sync_state: "local".to_string(),
            summary: String::new(),
            text_preview: None,
            html_content: None,
            image_base64: None,
            file_names: Vec::new(),
            file_paths: Vec::new(),
            size_bytes: 0,
            updated_at: String::new(),
        }
    }
}

/// Internal detected clipboard item across all OS formats
#[derive(Debug, Clone)]
pub enum DetectedClipboard {
    Files {
        paths: Vec<PathBuf>,
        names: Vec<String>,
        total_bytes: u64,
        fingerprint: String,
    },
    RichText {
        text: String,
        html: String,
        fingerprint: String,
    },
    Text {
        text: String,
        fingerprint: String,
    },
    Image {
        image_base64: String,
        width: u32,
        height: u32,
        size_bytes: u64,
        fingerprint: String,
    },
}

impl DetectedClipboard {
    pub fn fingerprint(&self) -> &str {
        match self {
            Self::Files { fingerprint, .. }
            | Self::RichText { fingerprint, .. }
            | Self::Text { fingerprint, .. }
            | Self::Image { fingerprint, .. } => fingerprint,
        }
    }

    pub fn to_live_state(&self, source_device: &str, sync_state: &str) -> LiveClipboardState {
        let now = Local::now().format("%H:%M:%S").to_string();
        match self {
            Self::Files {
                paths,
                names,
                total_bytes,
                ..
            } => LiveClipboardState {
                kind: "files".to_string(),
                source_device: source_device.to_string(),
                sync_state: sync_state.to_string(),
                summary: names.join(", "),
                text_preview: None,
                html_content: None,
                image_base64: None,
                file_names: names.clone(),
                file_paths: paths
                    .iter()
                    .map(|p| p.to_string_lossy().to_string())
                    .collect(),
                size_bytes: *total_bytes,
                updated_at: now,
            },
            Self::RichText { text, html, .. } => {
                let preview: String = text.chars().take(240).collect();
                LiveClipboardState {
                    kind: "html".to_string(),
                    source_device: source_device.to_string(),
                    sync_state: sync_state.to_string(),
                    summary: preview.clone(),
                    text_preview: Some(text.clone()),
                    html_content: Some(html.clone()),
                    image_base64: None,
                    file_names: Vec::new(),
                    file_paths: Vec::new(),
                    size_bytes: (html.len() + text.len()) as u64,
                    updated_at: now,
                }
            }
            Self::Text { text, .. } => {
                let preview: String = text.chars().take(240).collect();
                LiveClipboardState {
                    kind: "text".to_string(),
                    source_device: source_device.to_string(),
                    sync_state: sync_state.to_string(),
                    summary: preview,
                    text_preview: Some(text.clone()),
                    html_content: None,
                    image_base64: None,
                    file_names: Vec::new(),
                    file_paths: Vec::new(),
                    size_bytes: text.len() as u64,
                    updated_at: now,
                }
            }
            Self::Image {
                image_base64,
                width,
                height,
                size_bytes,
                ..
            } => LiveClipboardState {
                kind: "image".to_string(),
                source_device: source_device.to_string(),
                sync_state: sync_state.to_string(),
                summary: format!("{}×{}", width, height),
                text_preview: None,
                html_content: None,
                image_base64: Some(image_base64.clone()),
                file_names: Vec::new(),
                file_paths: Vec::new(),
                size_bytes: *size_bytes,
                updated_at: now,
            },
        }
    }
}

pub struct CaptureState {
    pub latest_snapshot: RwLock<Option<CapturedScreenPayload>>,
    pub restore_main_on_close: RwLock<bool>,
    pub capture_in_progress: std::sync::atomic::AtomicBool,
}

impl CaptureState {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            latest_snapshot: RwLock::new(None),
            restore_main_on_close: RwLock::new(false),
            capture_in_progress: std::sync::atomic::AtomicBool::new(false),
        })
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

fn strip_data_url(input: &str) -> &str {
    if let Some(idx) = input.find("base64,") {
        &input[idx + 7..]
    } else {
        input
    }
}

pub fn decode_base64_bytes_clean(input: &str) -> Result<Vec<u8>, String> {
    let raw = strip_data_url(input);
    let filtered: Vec<u8> = raw
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    BASE64
        .decode(&filtered)
        .map_err(|e| format!("Base64 解码失败: {}", e))
}

pub fn decode_base64_image(image_base64: &str) -> Result<DynamicImage, String> {
    let bytes = decode_base64_bytes_clean(image_base64)?;
    image::load_from_memory(&bytes).map_err(|e| format!("解析图像格式失败: {}", e))
}

pub fn encode_rgba_to_png_data_url(img: &RgbaImage) -> Result<String, String> {
    let mut buf = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(img.clone())
        .write_to(&mut buf, ImageFormat::Png)
        .map_err(|e| format!("PNG 编码失败: {}", e))?;
    Ok(format!(
        "data:image/png;base64,{}",
        BASE64.encode(buf.into_inner())
    ))
}

pub fn format_cineecatch_filename(kind_label: &str, ext: &str) -> String {
    let now = Local::now();
    format!(
        "CineeCatch {} {}.{}",
        kind_label,
        now.format("%Y-%m-%d %H%M%S"),
        ext.trim_start_matches('.')
    )
}

/// Zero-lock OS clipboard change counter:
/// - Windows: `GetClipboardSequenceNumber()` (NEVER opens or locks the global clipboard!)
/// - macOS: `[[NSPasteboard generalPasteboard] changeCount]` via ObjC runtime (zero-lock, zero subprocess!)
pub fn get_clipboard_sequence_number() -> Option<u32> {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
        Some(unsafe { GetClipboardSequenceNumber() })
    }
    #[cfg(target_os = "macos")]
    {
        use std::ffi::{c_char, c_void};
        extern "C" {
            fn objc_getClass(name: *const c_char) -> *mut c_void;
            fn sel_registerName(str: *const c_char) -> *mut c_void;
            fn objc_msgSend(receiver: *mut c_void, sel: *mut c_void) -> *mut c_void;
        }
        unsafe {
            let cls = objc_getClass(b"NSPasteboard\0".as_ptr() as *const c_char);
            if cls.is_null() {
                return None;
            }
            let sel_gp = sel_registerName(b"generalPasteboard\0".as_ptr() as *const c_char);
            let pb = objc_msgSend(cls, sel_gp);
            if pb.is_null() {
                return None;
            }
            let sel_cc = sel_registerName(b"changeCount\0".as_ptr() as *const c_char);
            let msg_send_isize: unsafe extern "C" fn(*mut c_void, *mut c_void) -> isize =
                std::mem::transmute(objc_msgSend as *const c_void);
            let count = msg_send_isize(pb, sel_cc);
            Some(count as u32)
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        None
    }
}

/// Zero-lock check on Windows: returns `true` if another application currently holds `OpenClipboard`.
/// When busy, CineeCatch MUST NOT touch the clipboard so Ctrl+C / Ctrl+V in other apps NEVER breaks!
pub fn is_clipboard_busy() -> bool {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::System::DataExchange::GetOpenClipboardWindow;
        matches!(unsafe { GetOpenClipboardWindow() }, Ok(hwnd) if !hwnd.0.is_null())
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

#[cfg(target_os = "windows")]
fn win_format_available(fmt: u32) -> bool {
    use windows::Win32::System::DataExchange::IsClipboardFormatAvailable;
    unsafe { IsClipboardFormatAvailable(fmt).is_ok() }
}

#[cfg(target_os = "windows")]
fn win_html_format_available() -> bool {
    use windows::core::w;
    use windows::Win32::System::DataExchange::{
        IsClipboardFormatAvailable, RegisterClipboardFormatW,
    };
    unsafe {
        let fmt = RegisterClipboardFormatW(w!("HTML Format"));
        fmt != 0 && IsClipboardFormatAvailable(fmt).is_ok()
    }
}

/// Fast, non-intrusive multi-format clipboard detector:
/// Checks File List -> Rich Text / HTML -> Plain Text -> Image/Screenshot.
/// Never opens the clipboard when another app holds it, and avoids triggering delayed-rendering hangs.
pub fn detect_clipboard_change(
    app: &AppHandle,
    skip_if_matches: Option<&str>,
) -> Option<DetectedClipboard> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let _ = app;

        if is_clipboard_busy() {
            return None;
        }

        // On Windows, check format availability BEFORE opening clipboard to avoid triggering
        // delayed rendering (WM_RENDERFORMAT) or locking clipboard unnecessarily!
        #[cfg(target_os = "windows")]
        let (has_hdrop, has_text, has_html, has_dib) = (
            win_format_available(15), // CF_HDROP
            win_format_available(13), // CF_UNICODETEXT
            win_html_format_available(),
            win_format_available(8) || win_format_available(17), // CF_DIB | CF_DIBV5
        );
        #[cfg(not(target_os = "windows"))]
        let (has_hdrop, has_text, has_html, has_dib) = (true, true, true, true);

        if !has_hdrop && !has_text && !has_dib {
            return None;
        }

        let mut cb = arboard::Clipboard::new().ok()?;

        // 1. Check copied files in Explorer / Finder / File Manager
        if has_hdrop {
            if let Ok(paths) = cb.get().file_list() {
                drop(cb);
                let valid_files: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_file()).collect();
                if !valid_files.is_empty() {
                    let mut hasher = Sha256::new();
                    let mut names = Vec::with_capacity(valid_files.len());
                    let mut total_bytes = 0u64;
                    for p in &valid_files {
                        hasher.update(p.to_string_lossy().as_bytes());
                        if let Ok(meta) = std::fs::metadata(p) {
                            total_bytes += meta.len();
                            hasher.update(meta.len().to_le_bytes());
                        }
                        if let Some(n) = p.file_name().and_then(|s| s.to_str()) {
                            names.push(n.to_string());
                        }
                    }
                    let fp = format!("files:{}", hex::encode(hasher.finalize()));
                    if skip_if_matches == Some(fp.as_str()) {
                        return None;
                    }
                    return Some(DetectedClipboard::Files {
                        paths: valid_files,
                        names,
                        total_bytes,
                        fingerprint: fp,
                    });
                }
                return None;
            }
        }

        // 2. Check Rich Text (HTML) + Plain Text
        if has_text {
            if let Ok(text) = cb.get_text() {
                if !text.trim().is_empty() {
                    // Only query HTML if OS actually advertises HTML Format AND text is reasonable size
                    // (prevents triggering heavy delayed rendering in Excel/Word/IDE!)
                    if has_html && text.len() <= 128 * 1024 {
                        if let Ok(html) = cb.get().html() {
                            drop(cb);
                            let trimmed_html = html.trim();
                            if !trimmed_html.is_empty()
                                && trimmed_html.contains('<')
                                && trimmed_html != text.trim()
                            {
                                let mut h = Sha256::new();
                                h.update(text.as_bytes());
                                h.update(b"|html|");
                                h.update(trimmed_html.as_bytes());
                                let fp = format!("html:{}", hex::encode(h.finalize()));
                                if skip_if_matches == Some(fp.as_str()) {
                                    return None;
                                }
                                return Some(DetectedClipboard::RichText {
                                    text,
                                    html,
                                    fingerprint: fp,
                                });
                            }
                            let fp = format!("text:{}", sha256_hex(text.as_bytes()));
                            if skip_if_matches == Some(fp.as_str()) {
                                return None;
                            }
                            return Some(DetectedClipboard::Text {
                                text,
                                fingerprint: fp,
                            });
                        }
                    }

                    drop(cb);
                    let fp = format!("text:{}", sha256_hex(text.as_bytes()));
                    if skip_if_matches == Some(fp.as_str()) {
                        return None;
                    }
                    return Some(DetectedClipboard::Text {
                        text,
                        fingerprint: fp,
                    });
                }
            }
        }

        // 3. Check Bitmap Image / Screenshot (only when neither files nor text are present)
        if has_dib {
            if let Ok(img_data) = cb.get_image() {
                drop(cb);
                let w = img_data.width as u32;
                let h = img_data.height as u32;
                if w > 0 && h > 0 && !img_data.bytes.is_empty() {
                    let mut hasher = Sha256::new();
                    hasher.update(w.to_le_bytes());
                    hasher.update(h.to_le_bytes());
                    hasher.update(img_data.bytes.as_ref());
                    let fp = format!("img:{}", hex::encode(hasher.finalize()));
                    if skip_if_matches == Some(fp.as_str()) {
                        return None;
                    }
                    let rgba = RgbaImage::from_raw(w, h, img_data.bytes.into_owned())?;
                    let data_url = encode_rgba_to_png_data_url(&rgba).ok()?;
                    let size_bytes = (data_url.len() * 3 / 4) as u64;
                    return Some(DetectedClipboard::Image {
                        image_base64: data_url,
                        width: w,
                        height: h,
                        size_bytes,
                        fingerprint: fp,
                    });
                }
            }
        }

        None
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        use tauri_plugin_clipboard_manager::ClipboardExt;

        if let Ok(text) = app.clipboard().read_text() {
            if !text.trim().is_empty() {
                let fp = format!("text:{}", sha256_hex(text.as_bytes()));
                if skip_if_matches == Some(fp.as_str()) {
                    return None;
                }
                return Some(DetectedClipboard::Text {
                    text,
                    fingerprint: fp,
                });
            }
        }

        if let Ok(img) = app.clipboard().read_image() {
            let w = img.width();
            let h = img.height();
            let raw = img.rgba();
            if w > 0 && h > 0 && !raw.is_empty() {
                let mut hasher = Sha256::new();
                hasher.update(w.to_le_bytes());
                hasher.update(h.to_le_bytes());
                hasher.update(raw);
                let fp = format!("img:{}", hex::encode(hasher.finalize()));
                if skip_if_matches == Some(fp.as_str()) {
                    return None;
                }
                let rgba = RgbaImage::from_raw(w, h, raw.to_vec())?;
                let data_url = encode_rgba_to_png_data_url(&rgba).ok()?;
                let size_bytes = (data_url.len() * 3 / 4) as u64;
                return Some(DetectedClipboard::Image {
                    image_base64: data_url,
                    width: w,
                    height: h,
                    size_bytes,
                    fingerprint: fp,
                });
            }
        }

        None
    }
}

pub fn write_image_clipboard_internal(app: &AppHandle, image_base64: &str) -> Result<(), String> {
    let dyn_img = decode_base64_image(image_base64)?;
    let rgba = dyn_img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let raw = rgba.into_raw();

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let _ = app;
        let mut cb =
            arboard::Clipboard::new().map_err(|e| format!("访问系统剪贴板失败: {}", e))?;
        cb.set_image(arboard::ImageData {
            width: w as usize,
            height: h as usize,
            bytes: std::borrow::Cow::Owned(raw),
        })
        .map_err(|e| format!("写入剪贴板图像失败: {}", e))?;
        Ok(())
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        use tauri_plugin_clipboard_manager::ClipboardExt;
        let tauri_img = tauri::image::Image::new(&raw, w, h);
        app.clipboard()
            .write_image(&tauri_img)
            .map_err(|e| format!("写入移动端剪贴板图像失败: {}", e))?;
        Ok(())
    }
}

pub fn read_image_clipboard_internal(app: &AppHandle) -> Result<String, String> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let _ = app;
        let mut cb =
            arboard::Clipboard::new().map_err(|e| format!("访问系统剪贴板失败: {}", e))?;
        let img_data = cb
            .get_image()
            .map_err(|_| "当前剪贴板中没有图像内容".to_string())?;
        let rgba = RgbaImage::from_raw(
            img_data.width as u32,
            img_data.height as u32,
            img_data.bytes.into_owned(),
        )
        .ok_or_else(|| "剪贴板图像缓冲区尺寸异常".to_string())?;
        encode_rgba_to_png_data_url(&rgba)
    }

    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_clipboard_manager::ClipboardExt;
        if let Ok(img) = app.clipboard().read_image() {
            if let Some(rgba) = RgbaImage::from_raw(img.width(), img.height(), img.rgba().to_vec()) {
                if let Ok(url) = encode_rgba_to_png_data_url(&rgba) {
                    return Ok(url);
                }
            }
        }
        // Native UIKit fallback: directly reads UIPasteboard.generalPasteboard.image (works for iOS Shortcuts screenshots!)
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};
        extern "C" {
            fn UIImagePNGRepresentation(image: *mut AnyObject) -> *mut AnyObject;
        }
        unsafe {
            let pb: *mut AnyObject = msg_send![class!(UIPasteboard), generalPasteboard];
            if !pb.is_null() {
                let ui_img: *mut AnyObject = msg_send![pb, image];
                if !ui_img.is_null() {
                    let ns_data = UIImagePNGRepresentation(ui_img);
                    if !ns_data.is_null() {
                        let len: usize = msg_send![ns_data, length];
                        let ptr: *const u8 = msg_send![ns_data, bytes];
                        if len > 0 && !ptr.is_null() {
                            let bytes = std::slice::from_raw_parts(ptr, len);
                            return Ok(format!("data:image/png;base64,{}", BASE64.encode(bytes)));
                        }
                    }
                }
            }
        }
        Err("当前剪贴板中没有图像内容".to_string())
    }

    #[cfg(target_os = "android")]
    {
        use tauri_plugin_clipboard_manager::ClipboardExt;
        let img = app
            .clipboard()
            .read_image()
            .map_err(|_| "当前剪贴板中没有图像内容".to_string())?;
        let rgba = RgbaImage::from_raw(img.width(), img.height(), img.rgba().to_vec())
            .ok_or_else(|| "剪贴板图像缓冲区异常".to_string())?;
        encode_rgba_to_png_data_url(&rgba)
    }
}

pub fn write_text_clipboard_internal(app: &AppHandle, text: &str) -> Result<(), String> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let _ = app;
        let mut cb = arboard::Clipboard::new().map_err(|e| format!("访问剪贴板失败: {}", e))?;
        cb.set_text(text.to_string())
            .map_err(|e| format!("写入剪贴板文本失败: {}", e))
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        use tauri_plugin_clipboard_manager::ClipboardExt;
        app.clipboard()
            .write_text(text.to_string())
            .map_err(|e| format!("写入剪贴板文本失败: {}", e))
    }
}

pub fn write_html_clipboard_internal(
    app: &AppHandle,
    html: &str,
    alt_text: &str,
) -> Result<(), String> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let _ = app;
        let mut cb = arboard::Clipboard::new().map_err(|e| format!("访问剪贴板失败: {}", e))?;
        cb.set_html(html.to_string(), Some(alt_text.to_string()))
            .map_err(|e| format!("写入富文本剪贴板失败: {}", e))
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        write_text_clipboard_internal(app, alt_text)
    }
}

pub fn write_files_clipboard_internal(app: &AppHandle, paths: &[PathBuf]) -> Result<(), String> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let _ = app;
        if paths.is_empty() {
            return Ok(());
        }
        let mut cb = arboard::Clipboard::new().map_err(|e| format!("访问剪贴板失败: {}", e))?;
        cb.set()
            .file_list(paths)
            .map_err(|e| format!("写入文件到剪贴板失败: {}", e))
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = (app, paths);
        Ok(())
    }
}

pub fn read_text_clipboard_internal(app: &AppHandle) -> Result<String, String> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let _ = app;
        let mut cb = arboard::Clipboard::new().map_err(|e| format!("访问剪贴板失败: {}", e))?;
        cb.get_text()
            .map_err(|_| "剪贴板中没有文本内容".to_string())
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        use tauri_plugin_clipboard_manager::ClipboardExt;
        app.clipboard()
            .read_text()
            .map_err(|_| "剪贴板中没有文本内容".to_string())
    }
}

#[tauri::command]
pub fn get_platform_info() -> serde_json::Value {
    let os = std::env::consts::OS;
    let is_mobile = os == "android" || os == "ios";
    serde_json::json!({
        "os": os,
        "arch": std::env::consts::ARCH,
        "is_mobile": is_mobile,
        "supports_screen_capture": !is_mobile,
        "supports_global_shortcut": !is_mobile
    })
}

#[tauri::command]
pub fn list_monitors(app: AppHandle) -> Result<Vec<MonitorInfo>, String> {
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    {
        let _ = app;
        let monitors = xcap::Monitor::all().map_err(|e| format!("枚举显示器失败: {}", e))?;
        let list = monitors
            .into_iter()
            .map(|m| MonitorInfo {
                id: m.id().unwrap_or(0),
                name: m.name().unwrap_or_else(|_| "Display".to_string()),
                x: m.x().unwrap_or(0),
                y: m.y().unwrap_or(0),
                width: m.width().unwrap_or(0),
                height: m.height().unwrap_or(0),
                scale_factor: m.scale_factor().unwrap_or(1.0),
                is_primary: m.is_primary().unwrap_or(false),
            })
            .collect();
        Ok(list)
    }

    #[cfg(target_os = "macos")]
    {
        let primary_name = app
            .primary_monitor()
            .ok()
            .flatten()
            .and_then(|m| m.name().cloned());
        let monitors = app
            .available_monitors()
            .map_err(|e| format!("枚举显示器失败: {}", e))?;
        let list = monitors
            .into_iter()
            .enumerate()
            .map(|(idx, m)| {
                let name = m
                    .name()
                    .cloned()
                    .unwrap_or_else(|| format!("Display {}", idx + 1));
                let is_primary = primary_name
                    .as_ref()
                    .map(|pn| pn == &name)
                    .unwrap_or(idx == 0);
                let size = m.size();
                let pos = m.position();
                MonitorInfo {
                    // 1-based display index matching `/usr/sbin/screencapture -D <idx>`
                    id: (idx + 1) as u32,
                    name,
                    x: pos.x,
                    y: pos.y,
                    width: size.width,
                    height: size.height,
                    scale_factor: m.scale_factor() as f32,
                    is_primary,
                }
            })
            .collect();
        Ok(list)
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = app;
        Ok(Vec::new())
    }
}

#[cfg(target_os = "windows")]
fn collect_snap_rects(mon_x: i32, mon_y: i32, mon_w: u32, mon_h: u32) -> Vec<SnapRect> {
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumChildWindows, EnumWindows, GetClassNameW, GetWindowRect, GetWindowThreadProcessId,
        IsIconic, IsWindowVisible,
    };

    struct CollectCtx {
        mon_x: i32,
        mon_y: i32,
        mon_w: i32,
        mon_h: i32,
        rects: Vec<SnapRect>,
        win_count: usize,
    }

    unsafe fn clamp_rect(
        r: RECT,
        mon_x: i32,
        mon_y: i32,
        mon_w: i32,
        mon_h: i32,
    ) -> Option<(f32, f32, f32, f32)> {
        let x1 = (r.left - mon_x).max(0).min(mon_w);
        let y1 = (r.top - mon_y).max(0).min(mon_h);
        let x2 = (r.right - mon_x).max(0).min(mon_w);
        let y2 = (r.bottom - mon_y).max(0).min(mon_h);
        let w = x2 - x1;
        let h = y2 - y1;
        if w >= 12 && h >= 12 {
            Some((x1 as f32, y1 as f32, w as f32, h as f32))
        } else {
            None
        }
    }

    unsafe extern "system" fn enum_child_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut CollectCtx);
        if ctx.rects.len() >= 180 {
            return BOOL(0);
        }
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_ok() {
            if let Some((x, y, w, h)) = clamp_rect(r, ctx.mon_x, ctx.mon_y, ctx.mon_w, ctx.mon_h) {
                if w < ctx.mon_w as f32 * 0.98 || h < ctx.mon_h as f32 * 0.98 {
                    let mut cls = [0u16; 64];
                    let clen = GetClassNameW(hwnd, &mut cls);
                    let cls_name = String::from_utf16_lossy(&cls[..clen as usize]);
                    ctx.rects.push(SnapRect {
                        x,
                        y,
                        width: w,
                        height: h,
                        label: if cls_name.is_empty() {
                            "UI Element".to_string()
                        } else {
                            cls_name
                        },
                        kind: "element".to_string(),
                    });
                }
            }
        }
        BOOL(1)
    }

    unsafe extern "system" fn enum_top_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut CollectCtx);
        if ctx.win_count >= 28 || ctx.rects.len() >= 180 {
            return BOOL(0);
        }
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return BOOL(1);
        }
        // CRITICAL: For windows owned by our own process PID, NEVER call GetWindowTextW / GetTitleBarInfo / EnumChildWindows
        // from a worker thread (sends synchronous WM_GETTEXT to our GUI thread -> Win32 deadlock when hide_main=false!).
        // Instead, safely read ONLY DwmGetWindowAttribute / GetWindowRect so CineeCatch itself still auto-snaps! (Item #5)
        let mut win_pid: u32 = 0;
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut win_pid));
        if win_pid == std::process::id() {
            let mut own_r = RECT::default();
            let got_own = DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                &mut own_r as *mut RECT as *mut _,
                std::mem::size_of::<RECT>() as u32,
            )
            .is_ok()
                || GetWindowRect(hwnd, &mut own_r).is_ok();
            if got_own {
                if let Some((x, y, w, h)) =
                    clamp_rect(own_r, ctx.mon_x, ctx.mon_y, ctx.mon_w, ctx.mon_h)
                {
                    if w < ctx.mon_w as f32 * 0.99 || h < ctx.mon_h as f32 * 0.99 {
                        ctx.rects.push(SnapRect {
                            x,
                            y,
                            width: w,
                            height: h,
                            label: "CineeCatch".to_string(),
                            kind: "window".to_string(),
                        });
                    }
                }
            }
            return BOOL(1);
        }
        // Skip UWP/DWM cloaked (hidden virtual desktop) windows
        let mut cloaked: u32 = 0;
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut _,
            std::mem::size_of::<u32>() as u32,
        )
        .is_ok()
            && cloaked != 0
        {
            return BOOL(1);
        }

        let mut r = RECT::default();
        let got_dwm = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut RECT as *mut _,
            std::mem::size_of::<RECT>() as u32,
        )
        .is_ok();
        if !got_dwm && GetWindowRect(hwnd, &mut r).is_err() {
            return BOOL(1);
        }

        let Some((x, y, w, h)) = clamp_rect(r, ctx.mon_x, ctx.mon_y, ctx.mon_w, ctx.mon_h) else {
            return BOOL(1);
        };

        let mut title_buf = [0u16; 128];
        let title = {
            #[link(name = "user32")]
            extern "system" {
                fn SendMessageTimeoutW(
                    hwnd: *mut std::ffi::c_void,
                    msg: u32,
                    wparam: usize,
                    lparam: isize,
                    fu_flags: u32,
                    u_timeout: u32,
                    lpdw_result: *mut usize,
                ) -> isize;
            }
            const WM_GETTEXT: u32 = 0x000D;
            const SMTO_ABORTIFHUNG: u32 = 0x0002;
            const SMTO_BLOCK: u32 = 0x0001;
            let mut out_len: usize = 0;
            let ok = SendMessageTimeoutW(
                hwnd.0 as *mut std::ffi::c_void,
                WM_GETTEXT,
                title_buf.len(),
                title_buf.as_mut_ptr() as isize,
                SMTO_ABORTIFHUNG | SMTO_BLOCK,
                25,
                &mut out_len,
            );
            if ok != 0 && out_len > 0 {
                let n = out_len.min(title_buf.len().saturating_sub(1));
                String::from_utf16_lossy(&title_buf[..n])
            } else {
                String::new()
            }
        };

        let mut cls_buf = [0u16; 64];
        let clen = GetClassNameW(hwnd, &mut cls_buf);
        let cls = String::from_utf16_lossy(&cls_buf[..clen as usize]);

        if title == "CineeCatch Capture" {
            return BOOL(1);
        }

        // Skip Windows desktop shell backdrop / invisible overlay host windows so real app windows snap cleanly! (v0.41.0 Item #6)
        if matches!(
            cls.as_str(),
            "Progman"
                | "WorkerW"
                | "EdgeUiInputTopWndClass"
                | "DummyDwmListenerWindow"
                | "ForegroundStaging"
                | "ApplicationManager_DesktopShellWindow"
                | "MultitaskingViewFrame"
        ) {
            return BOOL(1);
        }
        // Skip full-screen invisible UWP CoreWindow backdrops with no visible title
        if cls == "Windows.UI.Core.CoreWindow"
            && title.trim().is_empty()
            && w >= ctx.mon_w as f32 * 0.95
            && h >= ctx.mon_h as f32 * 0.95
        {
            return BOOL(1);
        }

        let kind = if cls == "Shell_TrayWnd" || cls == "Shell_SecondaryTrayWnd" {
            "taskbar"
        } else {
            "window"
        };

        let label = if !title.trim().is_empty() {
            title.trim().to_string()
        } else if kind == "taskbar" {
            "Taskbar / 任务栏".to_string()
        } else {
            cls.clone()
        };

        ctx.win_count += 1;
        ctx.rects.push(SnapRect {
            x,
            y,
            width: w,
            height: h,
            label: label.clone(),
            kind: kind.to_string(),
        });

        // Keep EnumChildWindows ONLY for genuinely small distinct sub-controls (never obscuring the whole window!)
        if ctx.win_count <= 6 && kind == "window" {
            let before_len = ctx.rects.len();
            let _ = EnumChildWindows(hwnd, Some(enum_child_proc), LPARAM(lparam.0));
            // Drop full-client wrapper children (e.g. Chrome_RenderWidgetHostHWND / WebView2) that cover >70% of the window
            let win_area = (w * h).max(1.0);
            let mut idx = before_len;
            while idx < ctx.rects.len() {
                let child_area = ctx.rects[idx].width * ctx.rects[idx].height;
                if child_area > win_area * 0.70 {
                    ctx.rects.remove(idx);
                } else {
                    idx += 1;
                }
            }
        }

        BOOL(1)
    }

    let mut ctx = CollectCtx {
        mon_x,
        mon_y,
        mon_w: mon_w as i32,
        mon_h: mon_h as i32,
        rects: Vec::new(),
        win_count: 0,
    };

    unsafe {
        let _ = EnumWindows(Some(enum_top_proc), LPARAM(&mut ctx as *mut CollectCtx as isize));
    }

    // Always include full monitor screen as fallback snap target
    ctx.rects.push(SnapRect {
        x: 0.0,
        y: 0.0,
        width: mon_w as f32,
        height: mon_h as f32,
        label: "Full Screen / 整屏".to_string(),
        kind: "screen".to_string(),
    });

    ctx.rects
}

#[cfg(target_os = "macos")]
static MACOS_SCREEN_PERM_PROMPTED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[cfg(target_os = "macos")]
fn macos_preflight_screen_capture() -> bool {
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGPreflightScreenCaptureAccess() -> bool;
    }
    unsafe { CGPreflightScreenCaptureAccess() }
}

#[cfg(target_os = "macos")]
fn macos_request_screen_capture_once() -> bool {
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGRequestScreenCaptureAccess() -> bool;
    }
    if MACOS_SCREEN_PERM_PROMPTED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return false;
    }
    unsafe { CGRequestScreenCaptureAccess() }
}

#[cfg(target_os = "macos")]
fn collect_snap_rects_macos(
    mon_x_phys: i32,
    mon_y_phys: i32,
    mon_w: u32,
    mon_h: u32,
    scale_factor: f32,
) -> Vec<SnapRect> {
    if !macos_preflight_screen_capture() {
        return vec![SnapRect {
            x: 0.0,
            y: 0.0,
            width: mon_w as f32,
            height: mon_h as f32,
            label: "Full Screen / 整屏".to_string(),
            kind: "screen".to_string(),
        }];
    }
    use std::ffi::{c_char, c_void, CStr};

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct CGPoint {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct CGSize {
        width: f64,
        height: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGWindowListCopyWindowInfo(option: u32, relative_to_window: u32) -> *const c_void;
        fn CGRectMakeWithDictionaryRepresentation(
            dict: *const c_void,
            rect: *mut CGRect,
        ) -> bool;
        fn CGMainDisplayID() -> u32;
        fn CGDisplayBounds(display: u32) -> CGRect;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFArrayGetCount(the_array: *const c_void) -> isize;
        fn CFArrayGetValueAtIndex(the_array: *const c_void, idx: isize) -> *const c_void;
        fn CFDictionaryGetValue(the_dict: *const c_void, key: *const c_void) -> *const c_void;
        fn CFStringCreateWithCString(
            alloc: *const c_void,
            c_str: *const c_char,
            encoding: u32,
        ) -> *const c_void;
        fn CFStringGetCString(
            the_string: *const c_void,
            buffer: *mut c_char,
            buffer_size: isize,
            encoding: u32,
        ) -> bool;
        fn CFNumberGetValue(
            number: *const c_void,
            the_type: isize,
            value_ptr: *mut c_void,
        ) -> bool;
        fn CFRelease(cf: *const c_void);
    }

    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    const K_CF_NUMBER_SINT32_TYPE: isize = 3;
    const K_CG_WINDOW_LIST_ON_SCREEN_ONLY: u32 = 1 << 0;
    const K_CG_WINDOW_LIST_EXCLUDE_DESKTOP: u32 = 1 << 4;

    unsafe fn cf_key(s: &[u8]) -> *const c_void {
        CFStringCreateWithCString(
            std::ptr::null(),
            s.as_ptr() as *const c_char,
            K_CF_STRING_ENCODING_UTF8,
        )
    }

    unsafe fn cf_to_string(cf_str: *const c_void) -> String {
        if cf_str.is_null() {
            return String::new();
        }
        let mut buf = [0 as c_char; 256];
        if CFStringGetCString(
            cf_str,
            buf.as_mut_ptr(),
            buf.len() as isize,
            K_CF_STRING_ENCODING_UTF8,
        ) {
            CStr::from_ptr(buf.as_ptr())
                .to_string_lossy()
                .to_string()
        } else {
            String::new()
        }
    }

    let mut rects = Vec::new();
    // Derive exact points-to-pixels scale from live CoreGraphics display bounds so 1x Intel Mac & 2x Retina/Scaled displays NEVER misalign! (v0.42.0 Item #7)
    let (pts_scale_x, pts_scale_y) = unsafe {
        let main_b = CGDisplayBounds(CGMainDisplayID());
        let fallback_sf = scale_factor.max(1.0) as f64;
        if mon_x_phys == 0 && mon_y_phys == 0 && main_b.size.width >= 320.0 && main_b.size.height >= 240.0 {
            let sx = mon_w as f64 / main_b.size.width;
            let sy = mon_h as f64 / main_b.size.height;
            if (0.5..=4.0).contains(&sx) && (0.5..=4.0).contains(&sy) {
                (sx, sy)
            } else {
                (fallback_sf, fallback_sf)
            }
        } else {
            (fallback_sf, fallback_sf)
        }
    };
    let mon_x_pts = mon_x_phys as f64 / pts_scale_x;
    let mon_y_pts = mon_y_phys as f64 / pts_scale_y;
    let sf = pts_scale_x as f32;

    unsafe {
        let info_list = CGWindowListCopyWindowInfo(
            K_CG_WINDOW_LIST_ON_SCREEN_ONLY | K_CG_WINDOW_LIST_EXCLUDE_DESKTOP,
            0,
        );
        if !info_list.is_null() {
            let k_bounds = cf_key(b"kCGWindowBounds\0");
            let k_layer = cf_key(b"kCGWindowLayer\0");
            let k_owner = cf_key(b"kCGWindowOwnerName\0");
            let k_name = cf_key(b"kCGWindowName\0");
            let k_alpha = cf_key(b"kCGWindowAlpha\0");

            let count = CFArrayGetCount(info_list);
            let mut win_added = 0usize;

            for i in 0..count {
                if win_added >= 48 {
                    break;
                }
                let dict = CFArrayGetValueAtIndex(info_list, i);
                if dict.is_null() {
                    continue;
                }

                // Keep normal app windows (0..=25) plus popovers/sheets/floating toolbars up to layer 100
                let mut layer: i32 = 0;
                let layer_val = CFDictionaryGetValue(dict, k_layer);
                if !layer_val.is_null() {
                    let _ = CFNumberGetValue(
                        layer_val,
                        K_CF_NUMBER_SINT32_TYPE,
                        &mut layer as *mut i32 as *mut c_void,
                    );
                }
                if !(0..=100).contains(&layer) {
                    continue;
                }

                // Skip zero-alpha hidden helper windows
                let mut alpha: f64 = 1.0;
                let alpha_val = CFDictionaryGetValue(dict, k_alpha);
                if !alpha_val.is_null() {
                    // kCFNumberFloat64Type = 6
                    let _ = CFNumberGetValue(
                        alpha_val,
                        6,
                        &mut alpha as *mut f64 as *mut c_void,
                    );
                    if alpha <= 0.01 {
                        continue;
                    }
                }

                let bounds_dict = CFDictionaryGetValue(dict, k_bounds);
                if bounds_dict.is_null() {
                    continue;
                }
                let mut cg_rect = CGRect::default();
                if !CGRectMakeWithDictionaryRepresentation(bounds_dict, &mut cg_rect) {
                    continue;
                }
                if cg_rect.size.width < 20.0 || cg_rect.size.height < 18.0 {
                    continue;
                }

                let owner = cf_to_string(CFDictionaryGetValue(dict, k_owner));
                let name = cf_to_string(CFDictionaryGetValue(dict, k_name));
                if name == "CineeCatch Capture" {
                    continue;
                }

                // Convert global macOS display points into monitor-local physical pixels
                let rx_f = ((cg_rect.origin.x - mon_x_pts) * pts_scale_x) as f32;
                let ry_f = ((cg_rect.origin.y - mon_y_pts) * pts_scale_y) as f32;
                let rw_f = (cg_rect.size.width * pts_scale_x) as f32;
                let rh_f = (cg_rect.size.height * pts_scale_y) as f32;

                let x = rx_f.max(0.0).min(mon_w as f32);
                let y = ry_f.max(0.0).min(mon_h as f32);
                let x2 = (rx_f + rw_f).max(0.0).min(mon_w as f32);
                let y2 = (ry_f + rh_f).max(0.0).min(mon_h as f32);
                let w = x2 - x;
                let h = y2 - y;

                if w < 20.0 || h < 18.0 {
                    continue;
                }

                // Skip invisible full-screen macOS system/wallpaper/backdrop windows so real app windows underneath snap cleanly!
                let is_fullscreen_sys = w >= mon_w as f32 * 0.96 && h >= mon_h as f32 * 0.92;
                if matches!(
                    owner.as_str(),
                    "Window Server"
                        | "Wallpaper"
                        | "Control Center"
                        | "Notification Center"
                        | "SystemUIServer"
                        | "Spotlight"
                ) && (is_fullscreen_sys || layer == 0)
                {
                    continue;
                }
                if owner == "Dock" && is_fullscreen_sys {
                    continue;
                }
                if owner == "Finder" && is_fullscreen_sys && name.is_empty() {
                    continue;
                }

                let label = if !name.is_empty() && !owner.is_empty() {
                    format!("{} - {}", owner, name)
                } else if !owner.is_empty() {
                    owner.clone()
                } else {
                    "Window".to_string()
                };
                let kind = if owner == "Dock" || owner == "Window Server" || layer == 24 || layer == 25 {
                    "taskbar"
                } else if layer > 0 && w < mon_w as f32 * 0.65 && h < mon_h as f32 * 0.65 {
                    // Floating toolbar / sheet / popover sub-region
                    "element"
                } else {
                    "window"
                };

                // Push WHOLE WINDOW in exact front-to-back Z-order
                rects.push(SnapRect {
                    x,
                    y,
                    width: w,
                    height: h,
                    label: label.clone(),
                    kind: kind.to_string(),
                });

                // Also add a crisp Titlebar / Toolbar sub-region (top 36pt, strictly < 24% height!) so BOTH whole-window
                // AND window sub-region auto-snap work smoothly on Intel & Apple Silicon Macs without shadowing the whole window! (v0.42.0 Item #7)
                if kind == "window" && w >= 220.0 * sf && h >= 180.0 * sf {
                    let tb_h = (36.0 * sf).min(h * 0.22);
                    if tb_h >= 20.0 {
                        rects.push(SnapRect {
                            x,
                            y,
                            width: w,
                            height: tb_h,
                            label: format!("{} · 标题栏", label),
                            kind: "element".to_string(),
                        });
                    }
                }
                win_added += 1;
            }

            for k in [k_bounds, k_layer, k_owner, k_name, k_alpha] {
                if !k.is_null() {
                    CFRelease(k);
                }
            }
            CFRelease(info_list);
        }
    }

    crate::logger::log_info(
        "capture",
        crate::logger::bi(
            format!(
                "macOS 窗口智能吸附就绪：共采集 {} 个窗口/区域矩形（缩放系数 {:.2}x）",
                rects.len(),
                sf
            ),
            format!(
                "macOS smart snap ready: collected {} window/region rects (scale {:.2}x)",
                rects.len(),
                sf
            ),
        ),
    );

    // Include macOS top Menu Bar as snap target
    rects.push(SnapRect {
        x: 0.0,
        y: 0.0,
        width: mon_w as f32,
        height: 25.0 * sf,
        label: "Menu Bar / 菜单栏".to_string(),
        kind: "taskbar".to_string(),
    });

    rects.push(SnapRect {
        x: 0.0,
        y: 0.0,
        width: mon_w as f32,
        height: mon_h as f32,
        label: "Full Screen / 整屏".to_string(),
        kind: "screen".to_string(),
    });
    rects
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn collect_snap_rects(_mon_x: i32, _mon_y: i32, mon_w: u32, mon_h: u32) -> Vec<SnapRect> {
    vec![SnapRect {
        x: 0.0,
        y: 0.0,
        width: mon_w as f32,
        height: mon_h as f32,
        label: "Full Screen / 整屏".to_string(),
        kind: "screen".to_string(),
    }]
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
fn capture_monitor_snapshot(_app: &AppHandle, monitor_id: Option<i32>) -> Result<CapturedScreenPayload, String> {
    let monitors = xcap::Monitor::all().map_err(|e| format!("获取屏幕列表失败: {}", e))?;
    if monitors.is_empty() {
        return Err("未检测到可用显示器".to_string());
    }

    // Special mode -2: Multi-monitor MERGED capture arranged by physical monitor layout!
    // Uncovered canvas regions stay transparent (RGBA 0,0,0,0) in PNG and black in opaque formats.
    if monitor_id == Some(-2) && monitors.len() > 1 {
        let mut captures: Vec<(i32, i32, u32, u32, RgbaImage, Vec<SnapRect>)> = Vec::new();
        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut max_x = i32::MIN;
        let mut max_y = i32::MIN;

        for m in &monitors {
            let mx = m.x().unwrap_or(0);
            let my = m.y().unwrap_or(0);
            if let Ok(ximg) = m.capture_image() {
                let w = ximg.width();
                let h = ximg.height();
                let rects = collect_snap_rects(mx, my, w, h);
                if let Some(rgba) = RgbaImage::from_raw(w, h, ximg.into_raw()) {
                    min_x = min_x.min(mx);
                    min_y = min_y.min(my);
                    max_x = max_x.max(mx + w as i32);
                    max_y = max_y.max(my + h as i32);
                    captures.push((mx, my, w, h, rgba, rects));
                }
            }
        }
        if !captures.is_empty() {
            let total_w = (max_x - min_x).max(1) as u32;
            let total_h = (max_y - min_y).max(1) as u32;
            let mut canvas = RgbaImage::from_pixel(total_w, total_h, image::Rgba([0, 0, 0, 0]));
            let mut all_rects = Vec::new();
            for (mx, my, _w, _h, img, rects) in captures {
                let ox = (mx - min_x).max(0) as i64;
                let oy = (my - min_y).max(0) as i64;
                image::imageops::replace(&mut canvas, &img, ox, oy);
                for mut r in rects {
                    r.x += ox as f32;
                    r.y += oy as f32;
                    all_rects.push(r);
                }
            }
            let primary_sf = monitors
                .iter()
                .find(|m| m.is_primary().unwrap_or(false))
                .and_then(|m| m.scale_factor().ok())
                .unwrap_or(1.0);
            let data_url = encode_rgba_to_png_data_url(&canvas)?;
            let (cursor_x, cursor_y) = current_cursor_relative(min_x, min_y);
            return Ok(CapturedScreenPayload {
                image_base64: data_url,
                width: total_w,
                height: total_h,
                scale_factor: primary_sf,
                monitor_name: format!("Merged {} Displays", monitors.len()),
                monitor_x: min_x,
                monitor_y: min_y,
                cursor_x,
                cursor_y,
                snap_rects: all_rects,
            });
        }
    }

    let target = if let Some(id) = monitor_id.filter(|&v| v > 0) {
        monitors
            .iter()
            .find(|m| m.id().unwrap_or(0) == id as u32)
            .or_else(|| monitors.iter().find(|m| m.is_primary().unwrap_or(false)))
            .unwrap_or(&monitors[0])
    } else {
        monitors
            .iter()
            .find(|m| m.is_primary().unwrap_or(false))
            .unwrap_or(&monitors[0])
    };

    let mon_x = target.x().unwrap_or(0);
    let mon_y = target.y().unwrap_or(0);
    let xcap_img = target
        .capture_image()
        .map_err(|e| format!("屏幕画面捕获失败: {}", e))?;

    let w = xcap_img.width();
    let h = xcap_img.height();
    let snap_rects = collect_snap_rects(mon_x, mon_y, w, h);
    let raw = xcap_img.into_raw();
    let rgba =
        RgbaImage::from_raw(w, h, raw).ok_or_else(|| "转换屏幕像素缓冲区失败".to_string())?;

    let data_url = encode_rgba_to_png_data_url(&rgba)?;
    let (cursor_x, cursor_y) = current_cursor_relative(mon_x, mon_y);
    Ok(CapturedScreenPayload {
        image_base64: data_url,
        width: w,
        height: h,
        scale_factor: target.scale_factor().unwrap_or(1.0),
        monitor_name: target.name().unwrap_or_else(|_| "Display".to_string()),
        monitor_x: mon_x,
        monitor_y: mon_y,
        cursor_x,
        cursor_y,
        snap_rects,
    })
}

/// Capture current cursor position in physical screen coordinates relative to monitor origin (Item #5)
fn current_cursor_relative(mon_x: i32, mon_y: i32) -> (Option<f32>, Option<f32>) {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
        let mut pt = POINT::default();
        if unsafe { GetCursorPos(&mut pt) }.is_ok() {
            return (Some((pt.x - mon_x) as f32), Some((pt.y - mon_y) as f32));
        }
        (None, None)
    }
    #[cfg(target_os = "macos")]
    {
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct CGPoint {
            x: f64,
            y: f64,
        }
        #[link(name = "CoreGraphics", kind = "framework")]
        extern "C" {
            fn CGEventCreate(source: *const std::ffi::c_void) -> *const std::ffi::c_void;
            fn CGEventGetLocation(event: *const std::ffi::c_void) -> CGPoint;
        }
        #[link(name = "CoreFoundation", kind = "framework")]
        extern "C" {
            fn CFRelease(cf: *const std::ffi::c_void);
        }
        unsafe {
            let ev = CGEventCreate(std::ptr::null());
            if !ev.is_null() {
                let pt = CGEventGetLocation(ev);
                CFRelease(ev);
                // Convert logical global points into monitor-local pixels later via caller scale_factor if needed;
                // store logical delta for primary 1x or scale by caller (mon_x/mon_y are physical).
                let _ = (mon_x, mon_y);
                return (Some(pt.x as f32), Some(pt.y as f32));
            }
        }
        (None, None)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (mon_x, mon_y);
        (None, None)
    }
}

/// Native macOS 10.15+ (Intel & Apple Silicon) screen snapshot using `/usr/sbin/screencapture -x`
/// Avoids linking macOS 12.3+ `ScreenCaptureKit.framework` so legacy Intel Macs launch cleanly!
#[cfg(target_os = "macos")]
fn capture_monitor_snapshot(app: &AppHandle, monitor_id: Option<i32>) -> Result<CapturedScreenPayload, String> {
    // Check macOS TCC Screen Recording permission BEFORE calling /usr/sbin/screencapture so we NEVER loop prompts! (Item #3)
    if !macos_preflight_screen_capture() {
        let _ = macos_request_screen_capture_once();
        return Err(
            "[MACOS_SCREEN_PERM] macOS 录屏权限未生效（升级版本后旧签名缓存会导致勾选无效）。请点击「重置录屏权限」或在「系统设置 → 隐私与安全性 → 录屏」中先点「-」移除 CineeCatch 再重新添加并重启应用。"
                .to_string(),
        );
    }
    // Special mode -2: Multi-monitor MERGED capture arranged by monitor layout (transparent empty space in PNG!)
    if monitor_id == Some(-2) {
        if let Ok(avail) = app.available_monitors() {
            if avail.len() > 1 {
                let mut captures: Vec<(i32, i32, RgbaImage, Vec<SnapRect>)> = Vec::new();
                let mut min_x = i32::MAX;
                let mut min_y = i32::MAX;
                let mut max_x = i32::MIN;
                let mut max_y = i32::MIN;
                let mut primary_sf = 2.0f32;

                for (idx, m) in avail.iter().enumerate() {
                    let did = (idx + 1) as i32;
                    let tmp_path = std::env::temp_dir().join(format!(
                        "cineecatch_merge_{}_{}.png",
                        did,
                        uuid::Uuid::new_v4()
                    ));
                    let tmp_str = tmp_path.to_string_lossy().to_string();
                    let status = std::process::Command::new("/usr/sbin/screencapture")
                        .args(["-x", "-t", "png", "-D", &did.to_string(), &tmp_str])
                        .status();
                    if status.map(|s| s.success()).unwrap_or(false) && tmp_path.exists() {
                        if let Ok(bytes) = std::fs::read(&tmp_path) {
                            let _ = std::fs::remove_file(&tmp_path);
                            if let Ok(dyn_img) = image::load_from_memory(&bytes) {
                                let rgba = dyn_img.to_rgba8();
                                let w = rgba.width();
                                let h = rgba.height();
                                let mx = m.position().x;
                                let my = m.position().y;
                                let sf = m.scale_factor() as f32;
                                if idx == 0 {
                                    primary_sf = sf;
                                }
                                let rects = collect_snap_rects_macos(mx, my, w, h, sf);
                                min_x = min_x.min(mx);
                                min_y = min_y.min(my);
                                max_x = max_x.max(mx + w as i32);
                                max_y = max_y.max(my + h as i32);
                                captures.push((mx, my, rgba, rects));
                            }
                        }
                    } else {
                        let _ = std::fs::remove_file(&tmp_path);
                    }
                }
                if !captures.is_empty() {
                    let total_w = (max_x - min_x).max(1) as u32;
                    let total_h = (max_y - min_y).max(1) as u32;
                    let mut canvas =
                        RgbaImage::from_pixel(total_w, total_h, image::Rgba([0, 0, 0, 0]));
                    let mut all_rects = Vec::new();
                    for (mx, my, img, rects) in captures {
                        let ox = (mx - min_x).max(0) as i64;
                        let oy = (my - min_y).max(0) as i64;
                        image::imageops::replace(&mut canvas, &img, ox, oy);
                        for mut r in rects {
                            r.x += ox as f32;
                            r.y += oy as f32;
                            all_rects.push(r);
                        }
                    }
                    let data_url = encode_rgba_to_png_data_url(&canvas)?;
                    let (cursor_x, cursor_y) = current_cursor_relative(min_x, min_y);
                    return Ok(CapturedScreenPayload {
                        image_base64: data_url,
                        width: total_w,
                        height: total_h,
                        scale_factor: primary_sf,
                        monitor_name: format!("Merged {} Displays", avail.len()),
                        monitor_x: min_x,
                        monitor_y: min_y,
                        cursor_x,
                        cursor_y,
                        snap_rects: all_rects,
                    });
                }
            }
        }
    }

    let display_idx = monitor_id.filter(|&v| v > 0).unwrap_or(1) as u32;
    let tmp_path = std::env::temp_dir().join(format!(
        "cineecatch_snap_{}.png",
        uuid::Uuid::new_v4()
    ));
    let tmp_str = tmp_path.to_string_lossy().to_string();

    let mut cmd = std::process::Command::new("/usr/sbin/screencapture");
    cmd.args(["-x", "-t", "png"]);
    if display_idx > 1 {
        cmd.args(["-D", &display_idx.to_string()]);
    }
    let status = cmd
        .arg(&tmp_str)
        .status()
        .map_err(|e| format!("调用 macOS 截屏组件失败: {}", e))?;

    if !status.success() || !tmp_path.exists() {
        let _ = std::fs::remove_file(&tmp_path);
        return Err("macOS 截屏失败，请在「系统设置 → 隐私与安全性 → 录屏」中勾选允许 CineeCatch".to_string());
    }

    let png_bytes = std::fs::read(&tmp_path).map_err(|e| format!("读取截屏缓存失败: {}", e))?;
    let _ = std::fs::remove_file(&tmp_path);

    let dyn_img = image::load_from_memory(&png_bytes)
        .map_err(|e| format!("解码截屏图像失败: {}", e))?;
    let w = dyn_img.width();
    let h = dyn_img.height();

    let mon_opt = app
        .available_monitors()
        .ok()
        .and_then(|ms| ms.into_iter().nth((display_idx - 1) as usize));
    let scale_factor = mon_opt
        .as_ref()
        .map(|m| m.scale_factor() as f32)
        .unwrap_or(2.0);
    let (monitor_x, monitor_y) = mon_opt
        .as_ref()
        .map(|m| (m.position().x, m.position().y))
        .unwrap_or((0, 0));

    let data_url = format!("data:image/png;base64,{}", BASE64.encode(&png_bytes));
    let snap_rects = collect_snap_rects_macos(monitor_x, monitor_y, w, h, scale_factor);
    let (raw_cx, raw_cy) = current_cursor_relative(monitor_x, monitor_y);
    let cursor_x = raw_cx.map(|px| px * scale_factor - monitor_x as f32);
    let cursor_y = raw_cy.map(|py| py * scale_factor - monitor_y as f32);
    Ok(CapturedScreenPayload {
        image_base64: data_url,
        width: w,
        height: h,
        scale_factor,
        monitor_name: format!("Display {}", display_idx),
        monitor_x,
        monitor_y,
        cursor_x,
        cursor_y,
        snap_rects,
    })
}

#[tauri::command]
pub async fn capture_fullscreen(
    app: AppHandle,
    cap_state: tauri::State<'_, Arc<CaptureState>>,
    monitor_id: Option<i32>,
    hide_main: bool,
) -> Result<CapturedScreenPayload, String> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let mut hidden = false;
        if hide_main {
            if let Some(main_win) = app.get_webview_window("main") {
                if main_win.is_visible().unwrap_or(false) {
                    let _ = main_win.hide();
                    hidden = true;
                    tokio::time::sleep(Duration::from_millis(180)).await;
                }
            }
        }

        // Special mode -1: Split-screen capture (captures EVERY monitor individually and pushes extras to history!)
        if monitor_id == Some(-1) {
            let mons = list_monitors(app.clone()).unwrap_or_default();
            if mons.len() > 1 {
                let mut all_snaps = Vec::new();
                for m in &mons {
                    let app_c = app.clone();
                    let mid = m.id as i32;
                    if let Ok(Ok(snap)) =
                        tokio::task::spawn_blocking(move || capture_monitor_snapshot(&app_c, Some(mid))).await
                    {
                        all_snaps.push(snap);
                    }
                }
                if hidden {
                    if let Some(main_win) = app.get_webview_window("main") {
                        let _ = main_win.unminimize();
                        let _ = main_win.show();
                        let _ = main_win.set_focus();
                    }
                }
                if !all_snaps.is_empty() {
                    for extra in all_snaps.iter().skip(1) {
                        let _ = app.emit(
                            "capture://completed",
                            CaptureCompletedEvent {
                                action: "preview".to_string(),
                                image_base64: extra.image_base64.clone(),
                                width: extra.width,
                                height: extra.height,
                            },
                        );
                    }
                    let first = all_snaps.remove(0);
                    *cap_state.latest_snapshot.write() = Some(first.clone());
                    return Ok(first);
                }
            }
        }

        let app_for_snap = app.clone();
        let res = tokio::task::spawn_blocking(move || capture_monitor_snapshot(&app_for_snap, monitor_id))
            .await
            .map_err(|e| format!("截图任务异常: {}", e))?;

        if hidden {
            if let Some(main_win) = app.get_webview_window("main") {
                let _ = main_win.unminimize();
                let _ = main_win.show();
                let _ = main_win.set_focus();
            }
        }

        let payload = res?;
        *cap_state.latest_snapshot.write() = Some(payload.clone());
        Ok(payload)
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = (app, cap_state, monitor_id, hide_main);
        Err("移动端受系统沙箱限制不支持截取其他应用屏幕，请导入系统截图或从剪贴板读取".to_string())
    }
}

pub async fn trigger_region_capture_flow(
    app: AppHandle,
    cap_state: Arc<CaptureState>,
    monitor_id: Option<i32>,
    hide_main: bool,
) -> Result<(), String> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        use std::sync::atomic::Ordering;
        // Strict re-entrancy guard: prevents Alt+S key-repeat / rapid presses from deadlocking WebView2!
        if cap_state
            .capture_in_progress
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Ok(());
        }
        struct CaptureInProgressGuard(Arc<CaptureState>);
        impl Drop for CaptureInProgressGuard {
            fn drop(&mut self) {
                self.0.capture_in_progress.store(false, Ordering::SeqCst);
            }
        }
        let _guard = CaptureInProgressGuard(cap_state.clone());

        if let Some(existing) = app.get_webview_window("capture-overlay") {
            let _ = existing.show();
            let _ = existing.set_focus();
            return Ok(());
        }

        let mut restore_main = false;
        if hide_main {
            if let Some(main_win) = app.get_webview_window("main") {
                if main_win.is_visible().unwrap_or(false)
                    && !main_win.is_minimized().unwrap_or(false)
                {
                    let _ = main_win.hide();
                    restore_main = true;
                    tokio::time::sleep(Duration::from_millis(180)).await;
                }
            }
        } else {
            // On Windows, asynchronously post WM_CANCELMODE to abort any lingering Alt-key SC_KEYMENU modal trap
            // on the visible main/foreground window WITHOUT blocking the UI thread! (v0.34.0 Item #3)
            #[cfg(target_os = "windows")]
            post_cancel_mode_win(&app);
            tokio::time::sleep(Duration::from_millis(45)).await;
        }

        let app_for_snap = app.clone();
        // v0.42.0 Item #5: Respect user's Settings monitor selection for BOTH Fullscreen AND Region Capture!
        // When Settings has no explicit monitor yet (None) and >1 displays exist, default to Multi-Monitor Merged (-2)
        // so user can freely snap & draw across multiple screens!
        let persisted_mon = app
            .try_state::<Arc<crate::settings::SettingsState>>()
            .and_then(|s| s.get().capture_monitor_id);
        let requested_mon = monitor_id.or(persisted_mon);
        let effective_monitor_id = match requested_mon {
            Some(-1) | Some(-2) => Some(-2),
            Some(id) if id > 0 => Some(id),
            _ => {
                // Auto: multi-display defaults to Merged (-2) for seamless cross-monitor region capture
                let multi = app
                    .available_monitors()
                    .map(|m| m.len() > 1)
                    .unwrap_or(false);
                if multi { Some(-2) } else { None }
            }
        };
        let snap_res = match tokio::time::timeout(
            Duration::from_secs(6),
            tokio::task::spawn_blocking(move || {
                capture_monitor_snapshot(&app_for_snap, effective_monitor_id)
            }),
        )
        .await
        {
            Ok(Ok(r)) => r,
            Ok(Err(e)) => Err(format!("截图线程异常: {}", e)),
            Err(_) => Err("截屏超时，请重试".to_string()),
        };

        let snapshot = match snap_res {
            Ok(s) => s,
            Err(err) => {
                if restore_main {
                    if let Some(main_win) = app.get_webview_window("main") {
                        let _ = main_win.unminimize();
                        let _ = main_win.show();
                        let _ = main_win.set_focus();
                    }
                }
                return Err(err);
            }
        };

        let sf = (snapshot.scale_factor as f64).max(1.0);
        let logical_w = (snapshot.width as f64 / sf).max(320.0);
        let logical_h = (snapshot.height as f64 / sf).max(240.0);
        let mon_x = snapshot.monitor_x;
        let mon_y = snapshot.monitor_y;
        let phys_w = snapshot.width;
        let phys_h = snapshot.height;
        let logical_x = mon_x as f64 / sf;
        let logical_y = mon_y as f64 / sf;

        *cap_state.latest_snapshot.write() = Some(snapshot);
        *cap_state.restore_main_on_close.write() = restore_main;

        // CRITICAL (v0.34.0 Win11 Zero-Deadlock Fix):
        // NEVER call WebviewWindowBuilder::build() inside `app.run_on_main_thread(...)`!
        // Tauri v2's `create_window` dispatches cleanly onto tao's top-level event loop from a background thread;
        // building from `spawn_blocking` with `.visible(false).focused(false)` lets the main thread freely pump
        // WebView2 CreateCoreWebView2Controller COM callbacks without re-entrant WM_KILLFOCUS deadlocks!
        let app_for_build = app.clone();
        let build_res = tokio::time::timeout(
            Duration::from_secs(6),
            tokio::task::spawn_blocking(move || -> Result<(), String> {
                let overlay = tauri::WebviewWindowBuilder::new(
                    &app_for_build,
                    "capture-overlay",
                    tauri::WebviewUrl::App("index.html?window=capture".into()),
                )
                .title("CineeCatch Capture")
                .decorations(false)
                .position(logical_x, logical_y)
                .inner_size(logical_w, logical_h)
                .always_on_top(true)
                .skip_taskbar(true)
                .shadow(false)
                .resizable(true)
                .visible(false)
                .focused(false)
                .build()
                .map_err(|e| format!("创建全屏框选窗口失败: {}", e))?;

                let _ = overlay.set_position(tauri::PhysicalPosition::new(mon_x, mon_y));
                let _ = overlay.set_size(tauri::PhysicalSize::new(phys_w, phys_h));

                #[cfg(target_os = "windows")]
                {
                    if let Ok(hwnd) = overlay.hwnd() {
                        #[link(name = "dwmapi")]
                        extern "system" {
                            fn DwmSetWindowAttribute(
                                hwnd: *mut std::ffi::c_void,
                                dw_attribute: u32,
                                pv_attribute: *const std::ffi::c_void,
                                cb_attribute: u32,
                            ) -> i32;
                        }
                        #[link(name = "user32")]
                        extern "system" {
                            fn SetWindowPos(
                                hwnd: *mut std::ffi::c_void,
                                hwnd_insert_after: *mut std::ffi::c_void,
                                x: i32,
                                y: i32,
                                cx: i32,
                                cy: i32,
                                u_flags: u32,
                            ) -> i32;
                        }
                        let disable: i32 = 1;
                        unsafe {
                            let _ = DwmSetWindowAttribute(
                                hwnd.0 as *mut std::ffi::c_void,
                                3,
                                &disable as *const i32 as *const std::ffi::c_void,
                                std::mem::size_of::<i32>() as u32,
                            );
                            // Enforce exact multi-monitor bounding box via SetWindowPos so Windows never clamps to 1 display! (v0.42.0 Item #5)
                            let _ = SetWindowPos(
                                hwnd.0 as *mut std::ffi::c_void,
                                (-1isize) as *mut std::ffi::c_void,
                                mon_x,
                                mon_y,
                                phys_w as i32,
                                phys_h as i32,
                                0x0010, // SWP_NOACTIVATE
                            );
                        }
                    }
                }

                #[cfg(target_os = "macos")]
                {
                    // CRITICAL (v0.35.0 macOS MacMini Crash Fix):
                    // AppKit NSWindow selectors (`setCollectionBehavior:`, `setAnimationBehavior:`, `setLevel:`)
                    // MUST run strictly on the macOS Main Thread! Calling them inside `spawn_blocking` throws
                    // `NSInternalInconsistencyException` (SIGABRT) immediately after Screen Recording permission is granted!
                    let app_mac = app_for_build.clone();
                    let _ = app_for_build.run_on_main_thread(move || {
                        if let Some(ov) = app_mac.get_webview_window("capture-overlay") {
                            if let Ok(ns_win) = ov.ns_window() {
                                if !ns_win.is_null() {
                                    use std::ffi::{c_char, c_void};
                                    extern "C" {
                                        fn sel_registerName(str: *const c_char) -> *mut c_void;
                                        fn objc_msgSend(
                                            receiver: *mut c_void,
                                            sel: *mut c_void,
                                            ...
                                        );
                                    }
                                    unsafe {
                                        let sel_behavior = sel_registerName(
                                            b"setCollectionBehavior:\0".as_ptr() as *const c_char,
                                        );
                                        let msg_u64: unsafe extern "C" fn(
                                            *mut c_void,
                                            *mut c_void,
                                            u64,
                                        ) = std::mem::transmute(objc_msgSend as *const c_void);
                                        msg_u64(
                                            ns_win,
                                            sel_behavior,
                                            (1 << 0) | (1 << 4) | (1 << 8),
                                        );

                                        let sel_anim = sel_registerName(
                                            b"setAnimationBehavior:\0".as_ptr() as *const c_char,
                                        );
                                        let msg_i64: unsafe extern "C" fn(
                                            *mut c_void,
                                            *mut c_void,
                                            i64,
                                        ) = std::mem::transmute(objc_msgSend as *const c_void);
                                        msg_i64(ns_win, sel_anim, 2);

                                        let sel_level = sel_registerName(
                                            b"setLevel:\0".as_ptr() as *const c_char,
                                        );
                                        msg_i64(ns_win, sel_level, 1000);
                                    }
                                }
                            }
                        }
                    });
                }
                Ok(())
            }),
        )
        .await;

        match build_res {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(e))) => return Err(e),
            Ok(Err(e)) => return Err(format!("截图窗口创建线程异常: {}", e)),
            Err(_) => return Err("创建截图叠加窗口超时".to_string()),
        }

        // Start native 60fps OS cursor tracker on Windows & macOS so hover auto-snap & 12x loupe respond
        // instantaneously with ZERO click required even before WebView fires its first DOM pointermove! (v0.42.0 Item #7)
        #[cfg(target_os = "windows")]
        spawn_windows_cursor_tracker(app.clone(), mon_x, mon_y);
        #[cfg(target_os = "macos")]
        spawn_macos_cursor_tracker(app.clone(), mon_x, mon_y, sf as f32);

        // Fallback safety show in case frontend paint signal is delayed > 900ms
        let fallback_app = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(900)).await;
            if let Some(w) = fallback_app.get_webview_window("capture-overlay") {
                if !w.is_visible().unwrap_or(true) {
                    activate_capture_overlay(fallback_app).await;
                }
            }
        });

        Ok(())
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = (app, cap_state, monitor_id, hide_main);
        Err("移动端请使用导入相册截图或剪贴板图像".to_string())
    }
}

#[tauri::command]
pub async fn start_region_capture(
    app: AppHandle,
    cap_state: tauri::State<'_, Arc<CaptureState>>,
    monitor_id: Option<i32>,
    hide_main: bool,
) -> Result<(), String> {
    trigger_region_capture_flow(app, cap_state.inner().clone(), monitor_id, hide_main).await
}

#[tauri::command]
pub fn get_latest_capture_snapshot(
    cap_state: tauri::State<'_, Arc<CaptureState>>,
) -> Option<CapturedScreenPayload> {
    cap_state.latest_snapshot.read().clone()
}

#[cfg(target_os = "windows")]
fn post_cancel_mode_win(app: &AppHandle) {
    #[link(name = "user32")]
    extern "system" {
        fn GetForegroundWindow() -> *mut std::ffi::c_void;
        fn PostMessageW(
            hwnd: *mut std::ffi::c_void,
            msg: u32,
            wparam: usize,
            lparam: isize,
        ) -> i32;
    }
    const WM_CANCELMODE: u32 = 0x001F;
    unsafe {
        if let Some(main_win) = app.get_webview_window("main") {
            if let Ok(m_hwnd) = main_win.hwnd() {
                let _ = PostMessageW(m_hwnd.0 as *mut std::ffi::c_void, WM_CANCELMODE, 0, 0);
            }
        }
        let fg = GetForegroundWindow();
        if !fg.is_null() {
            let _ = PostMessageW(fg, WM_CANCELMODE, 0, 0);
        }
    }
}

#[cfg(target_os = "windows")]
fn spawn_windows_cursor_tracker(app: AppHandle, mon_x: i32, mon_y: i32) {
    tauri::async_runtime::spawn(async move {
        #[repr(C)]
        struct WinPoint {
            x: i32,
            y: i32,
        }
        #[link(name = "user32")]
        extern "system" {
            fn GetCursorPos(lp_point: *mut WinPoint) -> i32;
        }
        let started = std::time::Instant::now();
        let mut last_x = i32::MIN;
        let mut last_y = i32::MIN;
        while started.elapsed() < Duration::from_secs(300) {
            let Some(overlay) = app.get_webview_window("capture-overlay") else {
                break;
            };
            let mut pt = WinPoint { x: 0, y: 0 };
            let ok = unsafe { GetCursorPos(&mut pt) != 0 };
            if ok && (pt.x != last_x || pt.y != last_y) {
                last_x = pt.x;
                last_y = pt.y;
                let _ = overlay.emit("capture://cursor", (pt.x - mon_x, pt.y - mon_y));
            }
            tokio::time::sleep(Duration::from_millis(16)).await;
        }
    });
}

#[cfg(target_os = "macos")]
fn spawn_macos_cursor_tracker(app: AppHandle, mon_x: i32, mon_y: i32, sf: f32) {
    tauri::async_runtime::spawn(async move {
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct CGPoint {
            x: f64,
            y: f64,
        }
        #[link(name = "CoreGraphics", kind = "framework")]
        extern "C" {
            fn CGEventCreate(source: *const std::ffi::c_void) -> *const std::ffi::c_void;
            fn CGEventGetLocation(event: *const std::ffi::c_void) -> CGPoint;
        }
        #[link(name = "CoreFoundation", kind = "framework")]
        extern "C" {
            fn CFRelease(cf: *const std::ffi::c_void);
        }
        let scale = sf.max(1.0) as f64;
        let started = std::time::Instant::now();
        let mut last_x = i32::MIN;
        let mut last_y = i32::MIN;
        while started.elapsed() < Duration::from_secs(300) {
            let Some(overlay) = app.get_webview_window("capture-overlay") else {
                break;
            };
            let pt_opt = unsafe {
                let ev = CGEventCreate(std::ptr::null());
                if !ev.is_null() {
                    let p = CGEventGetLocation(ev);
                    CFRelease(ev);
                    Some(p)
                } else {
                    None
                }
            };
            if let Some(p) = pt_opt {
                let px = (p.x * scale).round() as i32 - mon_x;
                let py = (p.y * scale).round() as i32 - mon_y;
                if px != last_x || py != last_y {
                    last_x = px;
                    last_y = py;
                    let _ = overlay.emit("capture://cursor", (px, py));
                }
            }
            tokio::time::sleep(Duration::from_millis(16)).await;
        }
    });
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
async fn activate_capture_overlay(app: AppHandle) {
    let Some(overlay) = app.get_webview_window("capture-overlay") else {
        return;
    };

    // Deadlock-free, click-free activation (v0.34.0 Item #3):
    // 1. NEVER use synchronous SendMessageW / AttachThreadInput / SwitchToThisWindow / run_on_main_thread!
    // 2. Async PostMessageW(WM_CANCELMODE) exits any Alt-key SC_KEYMENU modal loop on main/foreground without blocking.
    // 3. Call BOTH `overlay.set_focus()` (outer tao window) AND `webview.set_focus()` (ICoreWebView2Controller::MoveFocus!)
    //    so WebView2 immediately receives hover + first-click crop dragging with ZERO wasted click and ZERO freeze!
    #[cfg(target_os = "windows")]
    post_cancel_mode_win(&app);

    let _ = overlay.show();

    #[cfg(target_os = "macos")]
    {
        // Activate app & make overlay key window on the macOS Main Thread so mouse hover & Escape work immediately without clicking! (v0.42.0 Item #7)
        let app_mac = app.clone();
        let _ = app.run_on_main_thread(move || {
            use std::ffi::{c_char, c_void};
            extern "C" {
                fn objc_getClass(name: *const c_char) -> *mut c_void;
                fn sel_registerName(str: *const c_char) -> *mut c_void;
                fn objc_msgSend(receiver: *mut c_void, sel: *mut c_void, ...) -> *mut c_void;
            }
            unsafe {
                let ns_app_cls = objc_getClass(b"NSApplication\0".as_ptr() as *const c_char);
                if !ns_app_cls.is_null() {
                    let sel_shared = sel_registerName(b"sharedApplication\0".as_ptr() as *const c_char);
                    let ns_app = objc_msgSend(ns_app_cls, sel_shared);
                    if !ns_app.is_null() {
                        let sel_act = sel_registerName(b"activateIgnoringOtherApps:\0".as_ptr() as *const c_char);
                        let msg_bool: unsafe extern "C" fn(*mut c_void, *mut c_void, i8) =
                            std::mem::transmute(objc_msgSend as *const c_void);
                        msg_bool(ns_app, sel_act, 1);
                    }
                }
                if let Some(ov) = app_mac.get_webview_window("capture-overlay") {
                    if let Ok(ns_win) = ov.ns_window() {
                        if !ns_win.is_null() {
                            let sel_mk = sel_registerName(b"makeKeyAndOrderFront:\0".as_ptr() as *const c_char);
                            let msg_id: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) =
                                std::mem::transmute(objc_msgSend as *const c_void);
                            msg_id(ns_win, sel_mk, std::ptr::null_mut());
                        }
                    }
                }
            }
        });
    }

    #[cfg(target_os = "windows")]
    if let Ok(hwnd) = overlay.hwnd() {
        #[link(name = "user32")]
        extern "system" {
            fn ShowWindow(hwnd: *mut std::ffi::c_void, n_cmd_show: i32) -> i32;
            fn SetWindowPos(
                hwnd: *mut std::ffi::c_void,
                hwnd_insert_after: *mut std::ffi::c_void,
                x: i32,
                y: i32,
                cx: i32,
                cy: i32,
                u_flags: u32,
            ) -> i32;
            fn BringWindowToTop(hwnd: *mut std::ffi::c_void) -> i32;
            fn SetForegroundWindow(hwnd: *mut std::ffi::c_void) -> i32;
        }
        const SW_SHOWNORMAL: i32 = 1;
        const HWND_TOPMOST: isize = -1;
        const SWP_NOSIZE: u32 = 0x0001;
        const SWP_NOMOVE: u32 = 0x0002;
        const SWP_SHOWWINDOW: u32 = 0x0040;
        unsafe {
            let target = hwnd.0 as *mut std::ffi::c_void;
            let _ = ShowWindow(target, SW_SHOWNORMAL);
            let _ = SetWindowPos(
                target,
                HWND_TOPMOST as *mut std::ffi::c_void,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
            let _ = BringWindowToTop(target);
            let _ = SetForegroundWindow(target);
        }
    }

    let _ = overlay.set_focus();
    let wv: &tauri::Webview = overlay.as_ref();
    let _ = wv.set_focus();

    for delay_ms in [35u64, 120u64] {
        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        if let Some(ov) = app.get_webview_window("capture-overlay") {
            let _ = ov.set_focus();
            let ov_wv: &tauri::Webview = ov.as_ref();
            let _ = ov_wv.set_focus();
        }
    }
}

#[tauri::command]
pub async fn overlay_ready_show(app: AppHandle) {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        activate_capture_overlay(app).await;
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    let _ = app;
}

/// Reset stale ad-hoc macOS Screen Recording TCC entry and re-open System Settings (Item #3)
#[tauri::command]
pub fn macos_reset_screen_capture_permission() -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        MACOS_SCREEN_PERM_PROMPTED.store(false, std::sync::atomic::Ordering::SeqCst);
        let _ = std::process::Command::new("/usr/bin/tccutil")
            .args(["reset", "ScreenCapture", "com.strilen.cineecatch"])
            .status();
        let _ = macos_request_screen_capture_once();
        let _ = std::process::Command::new("/usr/bin/open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture")
            .spawn();
        Ok("已清除旧版录屏签名缓存并打开系统设置，请重新勾选 CineeCatch 后重启应用".to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok("仅 macOS 需要重置录屏权限".to_string())
    }
}

#[tauri::command]
pub fn finish_region_capture(
    app: AppHandle,
    cap_state: tauri::State<'_, Arc<CaptureState>>,
    action: String,
    image_base64: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
) -> Result<(), String> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if let Some(overlay) = app.get_webview_window("capture-overlay") {
        let _ = overlay.close();
    }

    let restore_main = *cap_state.restore_main_on_close.read();
    let _ = restore_main;

    if action == "cancel" {
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        if restore_main {
            if let Some(main_win) = app.get_webview_window("main") {
                let _ = main_win.show();
                let _ = main_win.set_focus();
            }
        }
        return Ok(());
    }

    if let Some(img) = image_base64 {
        if action == "copy" {
            write_image_clipboard_internal(&app, &img)?;
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            if restore_main {
                if let Some(main_win) = app.get_webview_window("main") {
                    let _ = main_win.show();
                }
            }
        } else if action == "ocr_quick" {
            // Quick OCR already copied recognized text into OS clipboard — do NOT overwrite clipboard with image!
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            if restore_main {
                if let Some(main_win) = app.get_webview_window("main") {
                    let _ = main_win.show();
                }
            }
        } else {
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            if let Some(main_win) = app.get_webview_window("main") {
                let _ = main_win.unminimize();
                let _ = main_win.show();
                let _ = main_win.set_focus();
            }
        }

        let _ = app.emit(
            "capture://completed",
            CaptureCompletedEvent {
                action,
                image_base64: img,
                width: width.unwrap_or(0),
                height: height.unwrap_or(0),
            },
        );
    }

    Ok(())
}

#[tauri::command]
pub fn copy_image_to_clipboard(app: AppHandle, image_base64: String) -> Result<(), String> {
    write_image_clipboard_internal(&app, &image_base64)
}

#[tauri::command]
pub fn read_image_from_clipboard(app: AppHandle) -> Result<String, String> {
    read_image_clipboard_internal(&app)
}

#[tauri::command]
pub fn copy_text_to_clipboard(app: AppHandle, text: String) -> Result<(), String> {
    write_text_clipboard_internal(&app, &text)
}

#[tauri::command]
pub fn read_text_from_clipboard(app: AppHandle) -> Result<String, String> {
    read_text_clipboard_internal(&app)
}

#[tauri::command]
pub fn save_image_file(image_base64: String, file_path: String) -> Result<String, String> {
    let dyn_img = decode_base64_image(&image_base64)?;
    let path = std::path::PathBuf::from(&file_path);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("png")
        .to_lowercase();

    match ext.as_str() {
        "jpg" | "jpeg" => {
            let rgba = dyn_img.to_rgba8();
            let (w, h) = rgba.dimensions();
            let mut rgb = image::RgbImage::new(w, h);
            for (x, y, p) in rgba.enumerate_pixels() {
                let a = p[3] as f32 / 255.0;
                let r = (p[0] as f32 * a + 255.0 * (1.0 - a)) as u8;
                let g = (p[1] as f32 * a + 255.0 * (1.0 - a)) as u8;
                let b = (p[2] as f32 * a + 255.0 * (1.0 - a)) as u8;
                rgb.put_pixel(x, y, image::Rgb([r, g, b]));
            }
            DynamicImage::ImageRgb8(rgb)
                .save_with_format(&path, ImageFormat::Jpeg)
                .map_err(|e| format!("保存 JPEG 图像失败: {}", e))?;
        }
        "webp" => {
            dyn_img
                .save_with_format(&path, ImageFormat::WebP)
                .map_err(|e| format!("保存 WebP 图像失败: {}", e))?;
        }
        _ => {
            dyn_img
                .save_with_format(&path, ImageFormat::Png)
                .map_err(|e| format!("保存 PNG 图像失败: {}", e))?;
        }
    }

    Ok(path.to_string_lossy().to_string())
}
