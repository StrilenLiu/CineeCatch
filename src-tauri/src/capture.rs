use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use image::{DynamicImage, ImageFormat, RgbaImage};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::{io::Cursor, sync::Arc, time::Duration};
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
pub struct CapturedScreenPayload {
    pub image_base64: String,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f32,
    pub monitor_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaptureCompletedEvent {
    pub action: String, // "copy" | "whiteboard" | "ocr" | "p2p" | "preview"
    pub image_base64: String,
    pub width: u32,
    pub height: u32,
}

pub struct CaptureState {
    pub latest_snapshot: RwLock<Option<CapturedScreenPayload>>,
    pub restore_main_on_close: RwLock<bool>,
}

impl CaptureState {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            latest_snapshot: RwLock::new(None),
            restore_main_on_close: RwLock::new(false),
        })
    }
}

fn strip_data_url(input: &str) -> &str {
    if let Some(idx) = input.find("base64,") {
        &input[idx + 7..]
    } else {
        input
    }
}

pub fn decode_base64_image(image_base64: &str) -> Result<DynamicImage, String> {
    let clean = strip_data_url(image_base64).trim();
    let bytes = BASE64
        .decode(clean)
        .map_err(|e| format!("Base64 解码失败: {}", e))?;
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

pub fn write_image_clipboard_internal(app: &AppHandle, image_base64: &str) -> Result<(), String> {
    let dyn_img = decode_base64_image(image_base64)?;
    let rgba = dyn_img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let raw = rgba.into_raw();

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let _ = app;
        let mut cb = arboard::Clipboard::new().map_err(|e| format!("访问系统剪贴板失败: {}", e))?;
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
        let mut cb = arboard::Clipboard::new().map_err(|e| format!("访问系统剪贴板失败: {}", e))?;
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

    #[cfg(any(target_os = "android", target_os = "ios"))]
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
pub fn list_monitors() -> Result<Vec<MonitorInfo>, String> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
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

    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        Ok(Vec::new())
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn capture_monitor_snapshot(monitor_id: Option<u32>) -> Result<CapturedScreenPayload, String> {
    let monitors = xcap::Monitor::all().map_err(|e| format!("获取屏幕列表失败: {}", e))?;
    if monitors.is_empty() {
        return Err("未检测到可用显示器".to_string());
    }

    let target = if let Some(id) = monitor_id {
        monitors
            .iter()
            .find(|m| m.id().unwrap_or(0) == id)
            .or_else(|| monitors.iter().find(|m| m.is_primary().unwrap_or(false)))
            .unwrap_or(&monitors[0])
    } else {
        monitors
            .iter()
            .find(|m| m.is_primary().unwrap_or(false))
            .unwrap_or(&monitors[0])
    };

    let xcap_img = target
        .capture_image()
        .map_err(|e| format!("屏幕画面捕获失败: {}", e))?;

    let w = xcap_img.width();
    let h = xcap_img.height();
    let raw = xcap_img.into_raw();
    let rgba = RgbaImage::from_raw(w, h, raw)
        .ok_or_else(|| "转换屏幕像素缓冲区失败".to_string())?;

    let data_url = encode_rgba_to_png_data_url(&rgba)?;
    Ok(CapturedScreenPayload {
        image_base64: data_url,
        width: w,
        height: h,
        scale_factor: target.scale_factor().unwrap_or(1.0),
        monitor_name: target.name().unwrap_or_else(|_| "Display".to_string()),
    })
}

#[tauri::command]
pub async fn capture_fullscreen(
    app: AppHandle,
    cap_state: tauri::State<'_, Arc<CaptureState>>,
    monitor_id: Option<u32>,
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

        let res = tokio::task::spawn_blocking(move || capture_monitor_snapshot(monitor_id))
            .await
            .map_err(|e| format!("截图任务异常: {}", e))?;

        if hidden {
            if let Some(main_win) = app.get_webview_window("main") {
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
    monitor_id: Option<u32>,
    hide_main: bool,
) -> Result<(), String> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        if let Some(existing) = app.get_webview_window("capture-overlay") {
            let _ = existing.show();
            let _ = existing.set_focus();
            return Ok(());
        }

        let mut restore_main = false;
        if hide_main {
            if let Some(main_win) = app.get_webview_window("main") {
                if main_win.is_visible().unwrap_or(false) && !main_win.is_minimized().unwrap_or(false) {
                    let _ = main_win.hide();
                    restore_main = true;
                    tokio::time::sleep(Duration::from_millis(180)).await;
                }
            }
        }

        let snapshot = tokio::task::spawn_blocking(move || capture_monitor_snapshot(monitor_id))
            .await
            .map_err(|e| format!("截图线程异常: {}", e))??;

        *cap_state.latest_snapshot.write() = Some(snapshot);
        *cap_state.restore_main_on_close.write() = restore_main;

        let overlay = tauri::WebviewWindowBuilder::new(
            &app,
            "capture-overlay",
            tauri::WebviewUrl::App("index.html?window=capture".into()),
        )
        .title("CineeCatch 框选截图")
        .decorations(false)
        .fullscreen(true)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(true)
        .build()
        .map_err(|e| format!("创建全屏框选窗口失败: {}", e))?;

        let _ = overlay.show();
        let _ = overlay.set_focus();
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
    monitor_id: Option<u32>,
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
        } else {
            // For "whiteboard", "ocr", "p2p", "preview", always bring up the main window on desktop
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
            // Composite alpha onto white background before JPEG encoding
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
