use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use serde::{Deserialize, Serialize};
use std::time::Instant;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrLineItem {
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrResultPayload {
    pub text: String,
    pub lines: Vec<OcrLineItem>,
    pub engine: String,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrCapabilities {
    pub native_offline_available: bool,
    pub native_engine_name: String,
    pub wasm_offline_available: bool,
    pub ai_vision_available: bool,
}

pub fn strip_data_url_prefix(input: &str) -> &str {
    if let Some(idx) = input.find("base64,") {
        &input[idx + 7..]
    } else {
        input
    }
}

#[tauri::command]
pub fn get_ocr_capabilities() -> OcrCapabilities {
    #[cfg(target_os = "windows")]
    {
        OcrCapabilities {
            native_offline_available: true,
            native_engine_name: "Windows Media OCR (系统原生极速离线)".to_string(),
            wasm_offline_available: true,
            ai_vision_available: true,
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        OcrCapabilities {
            native_offline_available: false,
            native_engine_name: "Tesseract WASM (跨平台内置离线)".to_string(),
            wasm_offline_available: true,
            ai_vision_available: true,
        }
    }
}

/// Normalize CJK spacing produced by Windows Media OCR (which inserts spaces between Chinese characters)
fn clean_cjk_spaces(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    if chars.is_empty() {
        return String::new();
    }
    let is_cjk = |c: char| -> bool {
        let u = c as u32;
        (0x4E00..=0x9FFF).contains(&u)
            || (0x3400..=0x4DBF).contains(&u)
            || (0x3000..=0x303F).contains(&u)
            || (0xFF00..=0xFFEF).contains(&u)
    };
    let mut out = String::with_capacity(line.len());
    for i in 0..chars.len() {
        if chars[i] == ' ' && i > 0 && i + 1 < chars.len() && is_cjk(chars[i - 1]) && is_cjk(chars[i + 1]) {
            continue;
        }
        out.push(chars[i]);
    }
    out
}

#[tauri::command]
pub async fn ocr_recognize_native(image_base64: String) -> Result<OcrResultPayload, String> {
    #[cfg(target_os = "windows")]
    {
        let start = Instant::now();
        let raw_b64 = strip_data_url_prefix(&image_base64);
        let bytes = BASE64
            .decode(raw_b64.trim())
            .map_err(|e| format!("图像 Base64 解码失败: {}", e))?;

        // Decode with `image` crate and ensure clean PNG in temp file for WinRT StorageFile
        let dyn_img = image::load_from_memory(&bytes)
            .map_err(|e| format!("无法解析图像数据: {}", e))?;
        let tmp_path = std::env::temp_dir().join(format!("cineecatch_ocr_{}.png", uuid::Uuid::new_v4()));
        dyn_img
            .save_with_format(&tmp_path, image::ImageFormat::Png)
            .map_err(|e| format!("写入临时 OCR 图像失败: {}", e))?;

        let tmp_path_clone = tmp_path.clone();
        let ocr_res = tokio::task::spawn_blocking(move || -> Result<(String, Vec<OcrLineItem>), String> {
            use windows::{
                core::HSTRING,
                Graphics::Imaging::{BitmapDecoder, BitmapPixelFormat, SoftwareBitmap},
                Media::Ocr::OcrEngine,
                Storage::{FileAccessMode, StorageFile},
            };

            let path_hstr = HSTRING::from(tmp_path_clone.to_string_lossy().as_ref());
            let file = StorageFile::GetFileFromPathAsync(&path_hstr)
                .map_err(|e| format!("WinRT 打开图像失败: {}", e))?
                .get()
                .map_err(|e| format!("WinRT 读取文件句柄失败: {}", e))?;
            let stream = file
                .OpenAsync(FileAccessMode::Read)
                .map_err(|e| format!("打开文件流失败: {}", e))?
                .get()
                .map_err(|e| format!("获取文件流失败: {}", e))?;

            let decoder = BitmapDecoder::CreateAsync(&stream)
                .map_err(|e| format!("创建位图解码器失败: {}", e))?
                .get()
                .map_err(|e| format!("位图解码失败: {}", e))?;
            let raw_bitmap = decoder
                .GetSoftwareBitmapAsync()
                .map_err(|e| format!("请求 SoftwareBitmap 失败: {}", e))?
                .get()
                .map_err(|e| format!("获取 SoftwareBitmap 失败: {}", e))?;

            let bitmap = if raw_bitmap
                .BitmapPixelFormat()
                .map_err(|e| e.to_string())?
                != BitmapPixelFormat::Bgra8
            {
                SoftwareBitmap::Convert(&raw_bitmap, BitmapPixelFormat::Bgra8)
                    .map_err(|e| format!("转换像素格式失败: {}", e))?
            } else {
                raw_bitmap
            };

            let engine = OcrEngine::TryCreateFromUserProfileLanguages().map_err(|e| {
                format!(
                    "初始化系统 OCR 引擎失败（请检查系统语言包或切换至内置 WASM 引擎）: {}",
                    e
                )
            })?;

            let result = engine
                .RecognizeAsync(&bitmap)
                .map_err(|e| format!("启动 OCR 识别失败: {}", e))?
                .get()
                .map_err(|e| format!("执行 OCR 识别失败: {}", e))?;

            let lines_vec = result
                .Lines()
                .map_err(|e| format!("提取识别行失败: {}", e))?;
            let mut items = Vec::new();
            for line in lines_vec {
                let raw_line = line.Text().map_err(|e| e.to_string())?.to_string();
                let cleaned = clean_cjk_spaces(&raw_line);
                if !cleaned.trim().is_empty() {
                    items.push(OcrLineItem { text: cleaned });
                }
            }
            let full_text = items
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            Ok((full_text, items))
        })
        .await
        .map_err(|e| format!("OCR 线程执行异常: {}", e))?;

        let _ = std::fs::remove_file(&tmp_path);
        let (text, lines) = ocr_res?;

        Ok(OcrResultPayload {
            text,
            lines,
            engine: "Windows Media OCR (原生离线)".to_string(),
            elapsed_ms: start.elapsed().as_millis() as u64,
        })
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = image_base64;
        Err("当前系统未启用原生离线 OCR，请使用内置跨平台 WASM 离线引擎或 AI 视觉接口".to_string())
    }
}

#[tauri::command]
pub async fn ocr_recognize_ai(
    image_base64: String,
    api_base: String,
    api_key: String,
    model: String,
    prompt: Option<String>,
) -> Result<OcrResultPayload, String> {
    let start = Instant::now();
    let trimmed_base = api_base.trim().trim_end_matches('/');
    if trimmed_base.is_empty() {
        return Err("请先配置 AI 接口地址 (API Base URL)".to_string());
    }
    let endpoint = if trimmed_base.ends_with("/chat/completions") {
        trimmed_base.to_string()
    } else {
        format!("{}/chat/completions", trimmed_base)
    };

    let data_url = if image_base64.starts_with("data:image/") {
        image_base64
    } else {
        format!("data:image/png;base64,{}", image_base64.trim())
    };

    let instruction = prompt.unwrap_or_else(|| {
        "请精准提取图片中的所有文字内容，保持原有的段落和换行排版，不要输出任何额外的解释或前后缀。".to_string()
    });

    let body = serde_json::json!({
        "model": if model.trim().is_empty() { "gpt-4o-mini" } else { model.trim() },
        "messages": [
            {
                "role": "user",
                "content": [
                    { "type": "text", "text": instruction },
                    { "type": "image_url", "image_url": { "url": data_url } }
                ]
            }
        ],
        "temperature": 0.1
    });

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|e| format!("创建 HTTP 客户端失败: {}", e))?;

    let mut req = client.post(&endpoint).json(&body);
    if !api_key.trim().is_empty() {
        req = req.bearer_auth(api_key.trim());
    }

    let resp = req
        .send()
        .await
        .map_err(|e| format!("请求 AI 视觉接口失败: {}", e))?;

    let status = resp.status();
    let resp_text = resp
        .text()
        .await
        .map_err(|e| format!("读取 AI 响应失败: {}", e))?;

    if !status.is_success() {
        return Err(format!("AI 接口返回错误 ({}): {}", status, resp_text));
    }

    let json_val: serde_json::Value = serde_json::from_str(&resp_text)
        .map_err(|e| format!("解析 AI 响应 JSON 失败: {}", e))?;

    let content = json_val["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or("")
        .trim()
        .to_string();

    let lines = content
        .lines()
        .map(|l| OcrLineItem {
            text: l.to_string(),
        })
        .collect();

    Ok(OcrResultPayload {
        text: content,
        lines,
        engine: format!("AI Vision ({})", model),
        elapsed_ms: start.elapsed().as_millis() as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_clean_cjk_spaces() {
        assert_eq!(clean_cjk_spaces("妙 捕 CineeCatch 截 图 工 具"), "妙捕 CineeCatch 截图工具");
        assert_eq!(clean_cjk_spaces("Hello World 2026"), "Hello World 2026");
    }
}
