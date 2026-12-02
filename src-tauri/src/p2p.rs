use crate::{
    capture::{
        decode_base64_bytes_clean, detect_clipboard_change, write_files_clipboard_internal,
        write_html_clipboard_internal, write_image_clipboard_internal,
        write_text_clipboard_internal, DetectedClipboard, LiveClipboardState,
    },
    settings::SettingsState,
};
use axum::{
    body::Body,
    extract::{ConnectInfo, DefaultBodyLimit, Path as AxumPath, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use chrono::Local;
use futures_util::StreamExt;
use parking_lot::RwLock;
use qrcode::{render::svg, QrCode};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use socket2::{Domain, Protocol, Socket, Type};
use std::{
    collections::HashMap,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager};
use tokio::{io::AsyncWriteExt, sync::watch};
use tower_http::cors::CorsLayer;

const MULTICAST_ADDR: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 167);
const DISCOVERY_PORT: u16 = 53318;
const DEFAULT_HTTP_PORT: u16 = 53319;
const MAGIC_HEADER: &str = "CINEECATCH_P2P_V1";
const MOBILE_WEB_HTML: &str = include_str!("mobile_web.html");

/// Max single file size for silent background clipboard file auto-sync (40 MB)
const MAX_AUTO_SYNC_FILE_BYTES: u64 = 40 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalDeviceProfile {
    pub device_id: String,
    pub device_name: String,
    pub os: String,
    pub local_ip: String,
    pub http_port: u16,
    pub pin_code: String,
    pub auto_apply_clipboard: bool,
    pub auto_sync_clipboard: bool,
    pub save_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QrPortalInfo {
    pub url: String,
    pub svg_qr: String,
    pub local_ip: String,
    pub http_port: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerDevice {
    pub device_id: String,
    pub device_name: String,
    pub os: String,
    pub ip: String,
    pub http_port: u16,
    pub pin_required: bool,
    pub last_seen_secs: u64,
    pub manual: bool,
}

#[derive(Debug)]
struct PeerEntry {
    pub device_id: String,
    pub device_name: String,
    pub os: String,
    pub ip: String,
    pub http_port: u16,
    pub pin_required: bool,
    pub last_seen: Instant,
    pub manual: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferRecord {
    pub id: String,
    pub timestamp: String,
    pub direction: String, // "incoming" | "outgoing" | "pc_shared"
    pub peer_name: String,
    pub kind: String, // "text" | "html" | "image" | "file"
    pub summary: String,
    pub text_content: Option<String>,
    pub image_base64: Option<String>,
    pub file_path: Option<String>,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SharedFeedItem {
    pub id: String,
    pub timestamp: String,
    pub direction: String,
    pub peer_name: String,
    pub kind: String,
    pub summary: String,
    pub text_content: Option<String>,
    pub image_base64: Option<String>,
    pub size_bytes: u64,
    pub download_available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferProgressPayload {
    pub transfer_id: String,
    pub file_name: String,
    pub direction: String,
    pub transferred_bytes: u64,
    pub total_bytes: u64,
    pub percent: f32,
    pub speed_bps: u64,
    /// "transferring" | "completed" | "cancelled" | "error"
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DiscoveryPacket {
    magic: String,
    device_id: String,
    device_name: String,
    os: String,
    http_port: u16,
    pin_required: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct InfoResponse {
    magic: String,
    device_id: String,
    device_name: String,
    os: String,
    http_port: u16,
    pin_required: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ClipboardPushRequest {
    sender_id: String,
    sender_name: String,
    kind: String, // "text" | "html" | "image"
    text: Option<String>,
    html: Option<String>,
    image_base64: Option<String>,
    #[serde(default)]
    is_auto_sync: bool,
}

pub struct P2pState {
    pub profile: RwLock<LocalDeviceProfile>,
    peers: RwLock<HashMap<String, PeerEntry>>,
    pub history: RwLock<Vec<TransferRecord>>,
    pub live_clipboard: RwLock<LiveClipboardState>,
    pub last_clipboard_fingerprint: RwLock<String>,
    pub suppress_auto_sync_until: RwLock<Instant>,
    pub active_cancels: RwLock<HashMap<String, watch::Sender<bool>>>,
    pub settings_state: Arc<SettingsState>,
    pub app_handle: AppHandle,
}

fn detect_best_physical_lan_ip() -> String {
    if let Ok(ifaces) = local_ip_address::list_afinet_netifas() {
        let mut fallback = None;
        for (name, ip) in ifaces {
            if let std::net::IpAddr::V4(v4) = ip {
                if v4.is_loopback() || v4.is_link_local() {
                    continue;
                }
                let ip_s = v4.to_string();
                let lower = name.to_lowercase();
                let is_virtual = ip_s.starts_with("198.18.")
                    || lower.contains("meta")
                    || lower.contains("clash")
                    || lower.contains("sstap")
                    || lower.contains("vmnet")
                    || lower.contains("vmware")
                    || lower.contains("vethernet")
                    || lower.contains("vbox")
                    || lower.contains("utun")
                    || lower.contains("tun")
                    || lower.contains("tap");
                if !is_virtual {
                    return ip_s;
                }
                if fallback.is_none() {
                    fallback = Some(ip_s);
                }
            }
        }
        if let Some(fb) = fallback {
            return fb;
        }
    }
    local_ip_address::local_ip()
        .map(|ip| ip.to_string())
        .unwrap_or_else(|_| "127.0.0.1".to_string())
}

/// Normalize path to clean absolute OS path without Windows `\\?\` verbatim prefix
pub fn clean_display_path(path: &Path) -> String {
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let s = abs.to_string_lossy().to_string();
    #[cfg(target_os = "windows")]
    {
        s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
    }
    #[cfg(not(target_os = "windows"))]
    {
        s
    }
}

/// Default received files directory always ends with `CineeCatch` on BOTH Desktop and Mobile!
pub fn resolve_default_save_dir(app_handle: &AppHandle) -> PathBuf {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let candidates = [
            app_handle.path().document_dir().ok().map(|d| d.join("CineeCatch")),
            app_handle.path().app_data_dir().ok().map(|d| d.join("CineeCatch")),
            Some(std::env::temp_dir().join("CineeCatch")),
        ];
        for cand in candidates.into_iter().flatten() {
            if std::fs::create_dir_all(&cand).is_ok() {
                return cand;
            }
        }
        std::env::temp_dir().join("CineeCatch")
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let candidates = [
            dirs::download_dir().map(|d| d.join("CineeCatch")),
            app_handle.path().document_dir().ok().map(|d| d.join("CineeCatch")),
            app_handle.path().app_data_dir().ok().map(|d| d.join("CineeCatch")),
            Some(std::env::temp_dir().join("CineeCatch")),
        ];
        for cand in candidates.into_iter().flatten() {
            if std::fs::create_dir_all(&cand).is_ok() {
                return PathBuf::from(clean_display_path(&cand));
            }
        }
        std::env::temp_dir().join("CineeCatch")
    }
}

/// Resolve user-specified save_dir safely on both Desktop and Mobile sandboxes
pub fn resolve_user_save_dir(app_handle: &AppHandle, requested: &str) -> Result<PathBuf, String> {
    let trimmed = requested.trim();
    if trimmed.is_empty() {
        return Ok(resolve_default_save_dir(app_handle));
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let req_path = PathBuf::from(trimmed);
        // 1. If directly writable inside mobile sandbox, allow it!
        if req_path.is_absolute() && std::fs::create_dir_all(&req_path).is_ok() {
            return Ok(req_path);
        }
        // 2. If user typed a subfolder name (e.g. "CineeCatch" or "MyReceived/CineeCatch"),
        // anchor it inside the writable Documents container so iOS Files App can access it!
        let clean_rel = trimmed.trim_start_matches('/').trim_start_matches('\\');
        let base = app_handle
            .path()
            .document_dir()
            .or_else(|_| app_handle.path().app_data_dir())
            .unwrap_or_else(|_| std::env::temp_dir());
        let anchored = if clean_rel.is_empty() {
            base.join("CineeCatch")
        } else {
            base.join(clean_rel)
        };
        if std::fs::create_dir_all(&anchored).is_ok() {
            return Ok(anchored);
        }
        Ok(resolve_default_save_dir(app_handle))
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let req_path = PathBuf::from(trimmed);
        let abs_path = if req_path.is_absolute() {
            req_path
        } else {
            dirs::download_dir()
                .unwrap_or_else(std::env::temp_dir)
                .join(req_path)
        };
        std::fs::create_dir_all(&abs_path)
            .map_err(|e| format!("无法创建保存目录 {}: {}", abs_path.display(), e))?;
        Ok(PathBuf::from(clean_display_path(&abs_path)))
    }
}

impl P2pState {
    pub fn new(app_handle: AppHandle, settings_state: Arc<SettingsState>) -> Arc<Self> {
        let saved = settings_state.get();
        let host = hostname::get()
            .ok()
            .and_then(|h| h.into_string().ok())
            .unwrap_or_else(|| "CineeCatch".to_string());
        let os = std::env::consts::OS.to_string();
        let ip = detect_best_physical_lan_ip();

        let resolved_save_dir = if !saved.save_dir.trim().is_empty() {
            // Migrate legacy v0.3 mobile ".../Received" to ".../CineeCatch" if user hadn't customized
            if saved.save_dir.ends_with("/Received") || saved.save_dir.ends_with("\\Received") {
                resolve_default_save_dir(&app_handle)
            } else {
                resolve_user_save_dir(&app_handle, &saved.save_dir)
                    .unwrap_or_else(|_| resolve_default_save_dir(&app_handle))
            }
        } else {
            resolve_default_save_dir(&app_handle)
        };

        let default_dev_name = if host == "localhost" {
            format!("CineeCatch ({})", os)
        } else {
            format!("{} ({})", host, os)
        };
        let dev_name = if saved.device_name.trim().is_empty() {
            default_dev_name
        } else {
            saved.device_name.clone()
        };

        // Capture initial clipboard fingerprint & preview so startup doesn't re-broadcast stale clipboard
        let (init_fp, init_live) = match detect_clipboard_change(&app_handle, None) {
            Some(det) => (
                det.fingerprint().to_string(),
                det.to_live_state(&dev_name, "local"),
            ),
            None => (String::new(), LiveClipboardState::default()),
        };

        let save_dir_str = resolved_save_dir.to_string_lossy().to_string();
        settings_state.sync_p2p_fields(
            &dev_name,
            &saved.pin_code,
            &save_dir_str,
            saved.auto_apply_clipboard,
            saved.auto_sync_clipboard,
        );

        let profile = LocalDeviceProfile {
            device_id: uuid::Uuid::new_v4().to_string(),
            device_name: dev_name,
            os,
            local_ip: ip,
            http_port: DEFAULT_HTTP_PORT,
            pin_code: saved.pin_code,
            auto_apply_clipboard: saved.auto_apply_clipboard,
            auto_sync_clipboard: saved.auto_sync_clipboard,
            save_dir: save_dir_str,
        };

        Arc::new(Self {
            profile: RwLock::new(profile),
            peers: RwLock::new(HashMap::new()),
            history: RwLock::new(Vec::new()),
            live_clipboard: RwLock::new(init_live),
            last_clipboard_fingerprint: RwLock::new(init_fp),
            suppress_auto_sync_until: RwLock::new(Instant::now()),
            active_cancels: RwLock::new(HashMap::new()),
            settings_state,
            app_handle,
        })
    }

    pub fn suppress_outbound_sync(&self, duration: Duration) {
        *self.suppress_auto_sync_until.write() = Instant::now() + duration;
        // Also refresh fingerprint after writing incoming clipboard
        if let Some(det) = detect_clipboard_change(&self.app_handle, None) {
            *self.last_clipboard_fingerprint.write() = det.fingerprint().to_string();
        }
    }

    pub fn update_live_clipboard(&self, next: LiveClipboardState) {
        *self.live_clipboard.write() = next.clone();
        let _ = self.app_handle.emit("p2p://live-clipboard", &next);
    }

    pub fn register_cancel_token(&self, transfer_id: &str) -> watch::Receiver<bool> {
        let (tx, rx) = watch::channel(false);
        self.active_cancels
            .write()
            .insert(transfer_id.to_string(), tx);
        rx
    }

    pub fn remove_cancel_token(&self, transfer_id: &str) {
        self.active_cancels.write().remove(transfer_id);
    }

    pub fn trigger_cancel(&self, transfer_id: &str) -> bool {
        if let Some(tx) = self.active_cancels.write().remove(transfer_id) {
            let _ = tx.send(true);
            true
        } else {
            false
        }
    }

    pub fn list_peers(&self) -> Vec<PeerDevice> {
        let now = Instant::now();
        let mut peers = self.peers.write();
        peers.retain(|_, p| p.manual || now.duration_since(p.last_seen) < Duration::from_secs(25));

        let mut list: Vec<PeerDevice> = peers
            .values()
            .map(|p| PeerDevice {
                device_id: p.device_id.clone(),
                device_name: p.device_name.clone(),
                os: p.os.clone(),
                ip: p.ip.clone(),
                http_port: p.http_port,
                pin_required: p.pin_required,
                last_seen_secs: now.duration_since(p.last_seen).as_secs(),
                manual: p.manual,
            })
            .collect();
        list.sort_by(|a, b| a.device_name.cmp(&b.device_name));
        list
    }

    pub fn push_history_pub(&self, record: TransferRecord) {
        self.push_history(record);
    }

    fn push_history(&self, record: TransferRecord) {
        {
            let mut hist = self.history.write();
            hist.insert(0, record.clone());
            if hist.len() > 50 {
                hist.truncate(50);
            }
        }
        let _ = self.app_handle.emit("p2p://transfer", &record);
    }
}

pub fn spawn_p2p_services(
    state: Arc<P2pState>,
    cloud_state: Arc<crate::cloud_room::CloudRoomState>,
) {
    let http_state = state.clone();
    tauri::async_runtime::spawn(async move {
        start_http_server(http_state).await;
    });

    let disc_state = state.clone();
    tauri::async_runtime::spawn(async move {
        start_discovery_service(disc_state).await;
    });

    let watcher_state = state;
    tauri::async_runtime::spawn(async move {
        start_clipboard_auto_sync(watcher_state, cloud_state).await;
    });
}

async fn start_http_server(state: Arc<P2pState>) {
    let router = Router::new()
        .route("/", get(handle_mobile_portal))
        .route("/api/v1/info", get(handle_info))
        .route("/api/v1/shared", get(handle_shared_feed))
        .route("/api/v1/download/:id", get(handle_file_download))
        .route(
            "/api/v1/clipboard",
            post(handle_clipboard_push).layer(DefaultBodyLimit::max(64 * 1024 * 1024)),
        )
        .route(
            "/api/v1/file",
            post(handle_file_upload).layer(DefaultBodyLimit::disable()),
        )
        .layer(CorsLayer::permissive())
        .with_state(state.clone());

    let mut bound_listener = None;
    for port in DEFAULT_HTTP_PORT..(DEFAULT_HTTP_PORT + 15) {
        let addr = SocketAddr::from(([0, 0, 0, 0], port));
        if let Ok(listener) = tokio::net::TcpListener::bind(addr).await {
            state.profile.write().http_port = port;
            bound_listener = Some(listener);
            break;
        }
    }

    if let Some(listener) = bound_listener {
        let _ = axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await;
    }
}

async fn handle_mobile_portal() -> Html<&'static str> {
    Html(MOBILE_WEB_HTML)
}

async fn handle_info(State(state): State<Arc<P2pState>>) -> Json<InfoResponse> {
    let prof = state.profile.read().clone();
    Json(InfoResponse {
        magic: MAGIC_HEADER.to_string(),
        device_id: prof.device_id,
        device_name: prof.device_name,
        os: prof.os,
        http_port: prof.http_port,
        pin_required: !prof.pin_code.is_empty(),
    })
}

fn verify_pin_or_query(
    headers: &HeaderMap,
    query_pin: Option<&str>,
    expected_pin: &str,
) -> Result<(), (StatusCode, String)> {
    if expected_pin.is_empty() {
        return Ok(());
    }
    let header_pin = headers
        .get("x-cineecatch-pin")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let provided = if !header_pin.is_empty() {
        header_pin
    } else {
        query_pin.unwrap_or("")
    };
    if provided != expected_pin {
        Err((StatusCode::UNAUTHORIZED, "PIN mismatch".to_string()))
    } else {
        Ok(())
    }
}

async fn handle_shared_feed(
    State(state): State<Arc<P2pState>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Result<Json<Vec<SharedFeedItem>>, (StatusCode, String)> {
    let expected_pin = state.profile.read().pin_code.clone();
    verify_pin_or_query(&headers, q.get("pin").map(|s| s.as_str()), &expected_pin)?;

    let hist = state.history.read();
    let feed: Vec<SharedFeedItem> = hist
        .iter()
        .take(25)
        .map(|r| {
            let download_available = r
                .file_path
                .as_ref()
                .map(|p| std::path::Path::new(p).is_file())
                .unwrap_or(false);
            SharedFeedItem {
                id: r.id.clone(),
                timestamp: r.timestamp.clone(),
                direction: r.direction.clone(),
                peer_name: r.peer_name.clone(),
                kind: r.kind.clone(),
                summary: r.summary.clone(),
                text_content: r.text_content.clone(),
                image_base64: r.image_base64.clone(),
                size_bytes: r.size_bytes,
                download_available,
            }
        })
        .collect();

    Ok(Json(feed))
}

async fn handle_file_download(
    State(state): State<Arc<P2pState>>,
    AxumPath(id): AxumPath<String>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Result<Response, (StatusCode, String)> {
    let expected_pin = state.profile.read().pin_code.clone();
    verify_pin_or_query(&headers, q.get("pin").map(|s| s.as_str()), &expected_pin)?;

    let file_path_opt = {
        let hist = state.history.read();
        hist.iter()
            .find(|r| r.id == id)
            .and_then(|r| r.file_path.clone())
    };

    let path_str = file_path_opt.ok_or((StatusCode::NOT_FOUND, "File not found".to_string()))?;
    let path = PathBuf::from(&path_str);
    let meta = tokio::fs::metadata(&path)
        .await
        .map_err(|_| (StatusCode::NOT_FOUND, "File moved or deleted".to_string()))?;

    let filename = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("download.bin");
    let encoded_name = urlencoding::encode(filename).into_owned();

    let file = tokio::fs::File::open(&path)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let stream = tokio_util::io::ReaderStream::with_capacity(file, 128 * 1024);
    let body = Body::from_stream(stream);

    let mut resp = body.into_response();
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    if let Ok(len_val) = HeaderValue::from_str(&meta.len().to_string()) {
        h.insert(header::CONTENT_LENGTH, len_val);
    }
    if let Ok(disp) = HeaderValue::from_str(&format!(
        "attachment; filename*=UTF-8''{}",
        encoded_name
    )) {
        h.insert(header::CONTENT_DISPOSITION, disp);
    }

    Ok(resp)
}

async fn handle_clipboard_push(
    State(state): State<Arc<P2pState>>,
    ConnectInfo(_remote_addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(payload): Json<ClipboardPushRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let (expected_pin, auto_apply) = {
        let prof = state.profile.read();
        (prof.pin_code.clone(), prof.auto_apply_clipboard)
    };
    verify_pin_or_query(&headers, None, &expected_pin)?;

    let now_str = Local::now().format("%H:%M:%S").to_string();

    match payload.kind.as_str() {
        "text" | "html" => {
            let text = payload.text.unwrap_or_default();
            let html_opt = payload.html.filter(|h| !h.trim().is_empty());
            let is_html = payload.kind == "html" && html_opt.is_some();
            let size_bytes =
                (text.len() + html_opt.as_ref().map(|h| h.len()).unwrap_or(0)) as u64;

            if auto_apply {
                state.suppress_outbound_sync(Duration::from_millis(2600));
                if let Some(ref h) = html_opt {
                    let _ = write_html_clipboard_internal(&state.app_handle, h, &text);
                } else {
                    let _ = write_text_clipboard_internal(&state.app_handle, &text);
                }
                state.suppress_outbound_sync(Duration::from_millis(2600));
            }

            let preview: String = text.chars().take(240).collect();
            state.update_live_clipboard(LiveClipboardState {
                kind: if is_html { "html" } else { "text" }.to_string(),
                source_device: payload.sender_name.clone(),
                sync_state: "received".to_string(),
                summary: preview.clone(),
                text_preview: Some(text.clone()),
                html_content: html_opt,
                image_base64: None,
                file_names: Vec::new(),
                file_paths: Vec::new(),
                size_bytes,
                updated_at: now_str.clone(),
            });

            // Only record in Transfer History when NOT silent auto-sync!
            if !payload.is_auto_sync {
                state.push_history(TransferRecord {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: now_str,
                    direction: "incoming".to_string(),
                    peer_name: payload.sender_name,
                    kind: "text".to_string(),
                    summary: preview,
                    text_content: Some(text),
                    image_base64: None,
                    file_path: None,
                    size_bytes,
                });
            }
        }
        "image" => {
            let img_b64 = payload.image_base64.unwrap_or_default();
            let size_bytes = (img_b64.len() * 3 / 4) as u64;
            let data_url = if img_b64.starts_with("data:image/") {
                img_b64
            } else {
                format!("data:image/png;base64,{}", img_b64)
            };

            if auto_apply && !data_url.is_empty() {
                state.suppress_outbound_sync(Duration::from_millis(2800));
                let _ = write_image_clipboard_internal(&state.app_handle, &data_url);
                state.suppress_outbound_sync(Duration::from_millis(2800));
            }

            state.update_live_clipboard(LiveClipboardState {
                kind: "image".to_string(),
                source_device: payload.sender_name.clone(),
                sync_state: "received".to_string(),
                summary: "Image".to_string(),
                text_preview: None,
                html_content: None,
                image_base64: Some(data_url.clone()),
                file_names: Vec::new(),
                file_paths: Vec::new(),
                size_bytes,
                updated_at: now_str.clone(),
            });

            if !payload.is_auto_sync {
                state.push_history(TransferRecord {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: now_str,
                    direction: "incoming".to_string(),
                    peer_name: payload.sender_name,
                    kind: "image".to_string(),
                    summary: "Image".to_string(),
                    text_content: None,
                    image_base64: Some(data_url),
                    file_path: None,
                    size_bytes,
                });
            }
        }
        other => {
            return Err((
                StatusCode::BAD_REQUEST,
                format!("Unsupported clipboard kind: {}", other),
            ));
        }
    }

    Ok(Json(serde_json::json!({ "ok": true })))
}

pub fn sanitize_filename_pub(raw: &str) -> String {
    sanitize_filename(raw)
}

fn sanitize_filename(raw: &str) -> String {
    let decoded = urlencoding::decode(raw)
        .map(|s| s.into_owned())
        .unwrap_or_else(|_| raw.to_string());
    let base = std::path::Path::new(&decoded)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("received_file.bin");
    let cleaned: String = base
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            _ => c,
        })
        .collect();
    if cleaned.trim().is_empty() {
        "received_file.bin".to_string()
    } else {
        cleaned
    }
}

pub fn unique_dest_path_pub(dir: &std::path::Path, filename: &str) -> PathBuf {
    unique_dest_path(dir, filename)
}

fn unique_dest_path(dir: &std::path::Path, filename: &str) -> PathBuf {
    let candidate = dir.join(filename);
    if !candidate.exists() {
        return candidate;
    }
    let stem = std::path::Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let ext = std::path::Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    for i in 1..1000 {
        let next_name = if ext.is_empty() {
            format!("{}_{}", stem, i)
        } else {
            format!("{}_{}.{}", stem, i, ext)
        };
        let p = dir.join(next_name);
        if !p.exists() {
            return p;
        }
    }
    dir.join(format!("{}_{}", uuid::Uuid::new_v4(), filename))
}

async fn handle_file_upload(
    State(state): State<Arc<P2pState>>,
    headers: HeaderMap,
    body: Body,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let (expected_pin, save_dir_str, auto_apply) = {
        let prof = state.profile.read();
        (
            prof.pin_code.clone(),
            prof.save_dir.clone(),
            prof.auto_apply_clipboard,
        )
    };
    verify_pin_or_query(&headers, None, &expected_pin)?;

    let sender_name = headers
        .get("x-sender-name")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| urlencoding::decode(s).ok().map(|d| d.into_owned()))
        .unwrap_or_else(|| "LAN Peer".to_string());

    let raw_file_name = headers
        .get("x-file-name")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("file.bin");
    let safe_name = sanitize_filename(raw_file_name);

    let total_bytes: u64 = headers
        .get("x-file-size")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);

    let expected_sha256 = headers
        .get("x-file-sha256")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();

    let is_auto_clip_file = headers
        .get("x-auto-clipboard")
        .and_then(|v| v.to_str().ok())
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false);

    let mut save_dir = PathBuf::from(&save_dir_str);
    if tokio::fs::create_dir_all(&save_dir).await.is_err() {
        save_dir = resolve_default_save_dir(&state.app_handle);
        let _ = tokio::fs::create_dir_all(&save_dir).await;
    }

    let dest_path = unique_dest_path(&save_dir, &safe_name);
    let part_path = save_dir.join(format!(".{}.cineecatch_part", uuid::Uuid::new_v4()));

    let mut out_file = tokio::fs::File::create(&part_path).await.map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Create temp file failed: {}", e),
        )
    })?;

    let transfer_id = uuid::Uuid::new_v4().to_string();
    let mut cancel_rx = state.register_cancel_token(&transfer_id);
    let mut stream = body.into_data_stream();
    let mut written: u64 = 0;
    let mut hasher = Sha256::new();
    let started = Instant::now();
    let mut last_emit = Instant::now();

    loop {
        tokio::select! {
            _ = cancel_rx.changed() => {
                drop(out_file);
                let _ = tokio::fs::remove_file(&part_path).await;
                state.remove_cancel_token(&transfer_id);
                let _ = state.app_handle.emit(
                    "p2p://progress",
                    TransferProgressPayload {
                        transfer_id,
                        file_name: safe_name,
                        direction: "incoming".to_string(),
                        transferred_bytes: written,
                        total_bytes,
                        percent: 0.0,
                        speed_bps: 0,
                        status: "cancelled".to_string(),
                    },
                );
                return Err((StatusCode::GONE, "Cancelled".to_string()));
            }
            next_chunk = stream.next() => {
                match next_chunk {
                    Some(Ok(chunk)) => {
                        hasher.update(&chunk);
                        out_file.write_all(&chunk).await.map_err(|e| {
                            state.remove_cancel_token(&transfer_id);
                            (StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
                        })?;
                        written += chunk.len() as u64;

                        if !is_auto_clip_file && last_emit.elapsed() >= Duration::from_millis(120) {
                            let elapsed = started.elapsed().as_secs_f64().max(0.05);
                            let speed_bps = (written as f64 / elapsed) as u64;
                            let percent = if total_bytes > 0 {
                                (written as f32 / total_bytes as f32 * 100.0).min(100.0)
                            } else {
                                0.0
                            };
                            let _ = state.app_handle.emit(
                                "p2p://progress",
                                TransferProgressPayload {
                                    transfer_id: transfer_id.clone(),
                                    file_name: safe_name.clone(),
                                    direction: "incoming".to_string(),
                                    transferred_bytes: written,
                                    total_bytes,
                                    percent,
                                    speed_bps,
                                    status: "transferring".to_string(),
                                },
                            );
                            last_emit = Instant::now();
                        }
                    }
                    Some(Err(e)) => {
                        state.remove_cancel_token(&transfer_id);
                        drop(out_file);
                        let _ = tokio::fs::remove_file(&part_path).await;
                        return Err((StatusCode::BAD_REQUEST, format!("Stream interrupted: {}", e)));
                    }
                    None => break,
                }
            }
        }
    }

    state.remove_cancel_token(&transfer_id);
    out_file
        .flush()
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let _ = out_file.sync_all().await;
    drop(out_file);

    // Verify exact byte count & SHA-256 before moving .part into destination!
    if total_bytes > 0 && written != total_bytes {
        let _ = tokio::fs::remove_file(&part_path).await;
        return Err((
            StatusCode::BAD_REQUEST,
            format!(
                "Incomplete file stream ({} / {} bytes)",
                written, total_bytes
            ),
        ));
    }

    if !expected_sha256.is_empty() {
        let actual_sha = hex::encode(hasher.finalize());
        if !actual_sha.eq_ignore_ascii_case(&expected_sha256) {
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err((
                StatusCode::BAD_REQUEST,
                "SHA-256 checksum mismatch".to_string(),
            ));
        }
    }

    tokio::fs::rename(&part_path, &dest_path)
        .await
        .map_err(|e| {
            let _ = std::fs::remove_file(&part_path);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Finalize file failed: {}", e),
            )
        })?;

    let saved_str = clean_display_path(&dest_path);

    if is_auto_clip_file {
        if auto_apply {
            state.suppress_outbound_sync(Duration::from_millis(3000));
            let _ = write_files_clipboard_internal(
                &state.app_handle,
                std::slice::from_ref(&dest_path),
            );
            state.suppress_outbound_sync(Duration::from_millis(3000));
        }
        state.update_live_clipboard(LiveClipboardState {
            kind: "files".to_string(),
            source_device: sender_name,
            sync_state: "received".to_string(),
            summary: safe_name.clone(),
            text_preview: None,
            html_content: None,
            image_base64: None,
            file_names: vec![safe_name],
            file_paths: vec![saved_str.clone()],
            size_bytes: written,
            updated_at: Local::now().format("%H:%M:%S").to_string(),
        });
    } else {
        let elapsed = started.elapsed().as_secs_f64().max(0.05);
        let _ = state.app_handle.emit(
            "p2p://progress",
            TransferProgressPayload {
                transfer_id,
                file_name: safe_name.clone(),
                direction: "incoming".to_string(),
                transferred_bytes: written,
                total_bytes: written.max(total_bytes),
                percent: 100.0,
                speed_bps: (written as f64 / elapsed) as u64,
                status: "completed".to_string(),
            },
        );

        state.push_history(TransferRecord {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp: Local::now().format("%H:%M:%S").to_string(),
            direction: "incoming".to_string(),
            peer_name: sender_name,
            kind: "file".to_string(),
            summary: safe_name,
            text_content: None,
            image_base64: None,
            file_path: Some(saved_str.clone()),
            size_bytes: written,
        });
    }

    Ok(Json(serde_json::json!({
        "ok": true,
        "saved_path": saved_str,
        "bytes": written
    })))
}

fn create_discovery_udp_socket() -> Result<tokio::net::UdpSocket, String> {
    let socket =
        Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).map_err(|e| e.to_string())?;
    let _ = socket.set_reuse_address(true);
    let _ = socket.set_broadcast(true);
    let _ = socket.set_multicast_loop_v4(true);

    let bind_addr = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, DISCOVERY_PORT);
    socket
        .bind(&bind_addr.into())
        .or_else(|_| socket.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0).into()))
        .map_err(|e| e.to_string())?;

    let _ = socket.join_multicast_v4(&MULTICAST_ADDR, &Ipv4Addr::UNSPECIFIED);
    socket.set_nonblocking(true).map_err(|e| e.to_string())?;

    let std_sock: std::net::UdpSocket = socket.into();
    tokio::net::UdpSocket::from_std(std_sock).map_err(|e| e.to_string())
}

pub async fn broadcast_presence_once(sock: &tokio::net::UdpSocket, state: &Arc<P2pState>) {
    let packet = {
        let mut prof = state.profile.write();
        prof.local_ip = detect_best_physical_lan_ip();
        DiscoveryPacket {
            magic: MAGIC_HEADER.to_string(),
            device_id: prof.device_id.clone(),
            device_name: prof.device_name.clone(),
            os: prof.os.clone(),
            http_port: prof.http_port,
            pin_required: !prof.pin_code.is_empty(),
        }
    };

    if let Ok(bytes) = serde_json::to_vec(&packet) {
        let _ = sock
            .send_to(&bytes, SocketAddrV4::new(MULTICAST_ADDR, DISCOVERY_PORT))
            .await;
        let _ = sock
            .send_to(
                &bytes,
                SocketAddrV4::new(Ipv4Addr::BROADCAST, DISCOVERY_PORT),
            )
            .await;
    }
}

async fn start_discovery_service(state: Arc<P2pState>) {
    let sock = match create_discovery_udp_socket() {
        Ok(s) => Arc::new(s),
        Err(_) => return,
    };

    let send_sock = sock.clone();
    let send_state = state.clone();
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(3));
        loop {
            interval.tick().await;
            broadcast_presence_once(&send_sock, &send_state).await;
        }
    });

    let mut buf = vec![0u8; 4096];
    loop {
        if let Ok((len, remote)) = sock.recv_from(&mut buf).await {
            if let Ok(pkt) = serde_json::from_slice::<DiscoveryPacket>(&buf[..len]) {
                if pkt.magic != MAGIC_HEADER {
                    continue;
                }
                let my_id = state.profile.read().device_id.clone();
                if pkt.device_id == my_id {
                    continue;
                }
                let ip_str = remote.ip().to_string();
                let is_new = {
                    let mut peers = state.peers.write();
                    let existed = peers.contains_key(&pkt.device_id);
                    peers.insert(
                        pkt.device_id.clone(),
                        PeerEntry {
                            device_id: pkt.device_id,
                            device_name: pkt.device_name,
                            os: pkt.os,
                            ip: ip_str,
                            http_port: pkt.http_port,
                            pin_required: pkt.pin_required,
                            last_seen: Instant::now(),
                            manual: false,
                        },
                    );
                    !existed
                };
                if is_new {
                    let _ = state.app_handle.emit("p2p://peers-updated", state.list_peers());
                }
            }
        }
    }
}

/// Real-time multi-format clipboard watcher (Plain Text, Rich Text/HTML, Image/Screenshot, Copied Files!)
/// Updates the Live Clipboard zone and silently syncs to all connected LAN + Cloud peers without cluttering Transfer History!
async fn start_clipboard_auto_sync(
    state: Arc<P2pState>,
    cloud_state: Arc<crate::cloud_room::CloudRoomState>,
) {
    let mut interval = tokio::time::interval(Duration::from_millis(1050));
    loop {
        interval.tick().await;

        if Instant::now() < *state.suppress_auto_sync_until.read() {
            continue;
        }

        let prev_fp = state.last_clipboard_fingerprint.read().clone();
        let detected = match detect_clipboard_change(&state.app_handle, Some(&prev_fp)) {
            Some(d) => d,
            None => continue,
        };

        *state.last_clipboard_fingerprint.write() = detected.fingerprint().to_string();

        let (auto_sync, dev_name) = {
            let p = state.profile.read();
            (p.auto_sync_clipboard, p.device_name.clone())
        };

        let lan_peers = state.list_peers();
        let cloud_connected = cloud_state.is_connected_with_peers();
        let has_peers = !lan_peers.is_empty() || cloud_connected;

        // Always update the local Live Clipboard Preview Zone at top of AirSync Workbench!
        let sync_badge = if auto_sync && has_peers {
            "auto_synced"
        } else {
            "local"
        };
        state.update_live_clipboard(detected.to_live_state(&dev_name, sync_badge));

        if !auto_sync || !has_peers {
            continue;
        }

        // Dispatch silent auto-sync (`is_auto_sync = true` -> does NOT write to Transfer History!)
        let _ = dispatch_detected_clipboard(
            &state,
            &cloud_state,
            &detected,
            &lan_peers,
            None,
            true,
            None,
        )
        .await;
    }
}

pub async fn dispatch_detected_clipboard(
    state: &Arc<P2pState>,
    cloud_state: &Arc<crate::cloud_room::CloudRoomState>,
    detected: &DetectedClipboard,
    lan_targets: &[PeerDevice],
    cloud_target_ids: Option<&[String]>,
    is_auto_sync: bool,
    pin_override: Option<String>,
) -> Result<usize, String> {
    let mut sent_count = 0usize;

    match detected {
        DetectedClipboard::Text { text, .. } => {
            for peer in lan_targets {
                send_clipboard_to_peer_inner(
                    state,
                    &peer.ip,
                    peer.http_port,
                    &peer.device_name,
                    "text",
                    Some(text.clone()),
                    None,
                    None,
                    pin_override.clone(),
                    is_auto_sync,
                )
                .await?;
                sent_count += 1;
            }
            if cloud_state.is_connected() {
                if let Some(cids) = cloud_target_ids {
                    if !cids.is_empty() {
                        for cid in cids {
                            cloud_state
                                .send_clipboard_unified(
                                    "text",
                                    Some(text.clone()),
                                    None,
                                    None,
                                    Some(cid.clone()),
                                    "跨网设备".to_string(),
                                    is_auto_sync,
                                )
                                .await?;
                            sent_count += 1;
                        }
                    } else if lan_targets.is_empty() {
                        cloud_state
                            .send_clipboard_unified(
                                "text",
                                Some(text.clone()),
                                None,
                                None,
                                None,
                                "口令房间设备".to_string(),
                                is_auto_sync,
                            )
                            .await?;
                        sent_count += 1;
                    }
                } else if cloud_state.is_connected_with_peers() {
                    cloud_state
                        .send_clipboard_unified(
                            "text",
                            Some(text.clone()),
                            None,
                            None,
                            None,
                            "口令房间设备".to_string(),
                            is_auto_sync,
                        )
                        .await?;
                    sent_count += 1;
                }
            }
        }

        DetectedClipboard::RichText { text, html, .. } => {
            for peer in lan_targets {
                send_clipboard_to_peer_inner(
                    state,
                    &peer.ip,
                    peer.http_port,
                    &peer.device_name,
                    "html",
                    Some(text.clone()),
                    Some(html.clone()),
                    None,
                    pin_override.clone(),
                    is_auto_sync,
                )
                .await?;
                sent_count += 1;
            }
            if cloud_state.is_connected() {
                if let Some(cids) = cloud_target_ids {
                    if !cids.is_empty() {
                        for cid in cids {
                            cloud_state
                                .send_clipboard_unified(
                                    "html",
                                    Some(text.clone()),
                                    Some(html.clone()),
                                    None,
                                    Some(cid.clone()),
                                    "跨网设备".to_string(),
                                    is_auto_sync,
                                )
                                .await?;
                            sent_count += 1;
                        }
                    } else if lan_targets.is_empty() {
                        cloud_state
                            .send_clipboard_unified(
                                "html",
                                Some(text.clone()),
                                Some(html.clone()),
                                None,
                                None,
                                "口令房间设备".to_string(),
                                is_auto_sync,
                            )
                            .await?;
                        sent_count += 1;
                    }
                } else if cloud_state.is_connected_with_peers() {
                    cloud_state
                        .send_clipboard_unified(
                            "html",
                            Some(text.clone()),
                            Some(html.clone()),
                            None,
                            None,
                            "口令房间设备".to_string(),
                            is_auto_sync,
                        )
                        .await?;
                    sent_count += 1;
                }
            }
        }

        DetectedClipboard::Image { image_base64, .. } => {
            for peer in lan_targets {
                send_clipboard_to_peer_inner(
                    state,
                    &peer.ip,
                    peer.http_port,
                    &peer.device_name,
                    "image",
                    None,
                    None,
                    Some(image_base64.clone()),
                    pin_override.clone(),
                    is_auto_sync,
                )
                .await?;
                sent_count += 1;
            }
            if cloud_state.is_connected() {
                if let Some(cids) = cloud_target_ids {
                    if !cids.is_empty() {
                        for cid in cids {
                            cloud_state
                                .send_clipboard_unified(
                                    "image",
                                    None,
                                    None,
                                    Some(image_base64.clone()),
                                    Some(cid.clone()),
                                    "跨网设备".to_string(),
                                    is_auto_sync,
                                )
                                .await?;
                            sent_count += 1;
                        }
                    } else if lan_targets.is_empty() {
                        cloud_state
                            .send_clipboard_unified(
                                "image",
                                None,
                                None,
                                Some(image_base64.clone()),
                                None,
                                "口令房间设备".to_string(),
                                is_auto_sync,
                            )
                            .await?;
                        sent_count += 1;
                    }
                } else if cloud_state.is_connected_with_peers() {
                    cloud_state
                        .send_clipboard_unified(
                            "image",
                            None,
                            None,
                            Some(image_base64.clone()),
                            None,
                            "口令房间设备".to_string(),
                            is_auto_sync,
                        )
                        .await?;
                    sent_count += 1;
                }
            }
        }

        DetectedClipboard::Files {
            paths, total_bytes, ..
        } => {
            if is_auto_sync && *total_bytes > MAX_AUTO_SYNC_FILE_BYTES {
                return Ok(0);
            }
            for fp in paths {
                let fp_str = fp.to_string_lossy().to_string();
                for peer in lan_targets {
                    send_file_to_peer_inner(
                        state,
                        &peer.ip,
                        peer.http_port,
                        &peer.device_name,
                        &fp_str,
                        pin_override.clone(),
                        is_auto_sync,
                    )
                    .await?;
                    sent_count += 1;
                }
                if cloud_state.is_connected() {
                    if let Some(cids) = cloud_target_ids {
                        if !cids.is_empty() {
                            for cid in cids {
                                cloud_state
                                    .send_file_internal(
                                        fp_str.clone(),
                                        Some(cid.clone()),
                                        "跨网设备".to_string(),
                                        is_auto_sync,
                                    )
                                    .await?;
                                sent_count += 1;
                            }
                        } else if lan_targets.is_empty() {
                            cloud_state
                                .send_file_internal(
                                    fp_str.clone(),
                                    None,
                                    "口令房间设备".to_string(),
                                    is_auto_sync,
                                )
                                .await?;
                            sent_count += 1;
                        }
                    } else if cloud_state.is_connected_with_peers() {
                        cloud_state
                            .send_file_internal(
                                fp_str.clone(),
                                None,
                                "口令房间设备".to_string(),
                                is_auto_sync,
                            )
                            .await?;
                        sent_count += 1;
                    }
                }
            }
        }
    }

    Ok(sent_count)
}

#[allow(clippy::too_many_arguments)]
async fn send_clipboard_to_peer_inner(
    state: &Arc<P2pState>,
    ip: &str,
    port: u16,
    peer_name: &str,
    kind: &str,
    text: Option<String>,
    html: Option<String>,
    image_base64: Option<String>,
    pin_override: Option<String>,
    is_auto_sync: bool,
) -> Result<(), String> {
    let (sender_id, sender_name, local_pin) = {
        let prof = state.profile.read();
        (
            prof.device_id.clone(),
            prof.device_name.clone(),
            prof.pin_code.clone(),
        )
    };
    let pin_to_use = pin_override.filter(|p| !p.is_empty()).unwrap_or(local_pin);

    let url = format!("http://{}:{}/api/v1/clipboard", ip, port);
    let clean_img = image_base64.as_ref().map(|s| {
        if let Some(idx) = s.find("base64,") {
            s[idx + 7..].to_string()
        } else {
            s.clone()
        }
    });

    let body = ClipboardPushRequest {
        sender_id,
        sender_name,
        kind: kind.to_string(),
        text: text.clone(),
        html,
        image_base64: clean_img,
        is_auto_sync,
    };

    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;

    let mut req = client.post(&url).json(&body);
    if !pin_to_use.is_empty() {
        req = req.header("x-cineecatch-pin", pin_to_use);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| format!("无法连接设备 {}: {}", peer_name, e))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let msg = resp.text().await.unwrap_or_default();
        return Err(format!("对方拒绝接收 ({}): {}", status, msg));
    }

    if !is_auto_sync {
        let size_bytes = if kind == "image" {
            image_base64
                .as_ref()
                .map(|b| (b.len() * 3 / 4) as u64)
                .unwrap_or(0)
        } else {
            text.as_ref().map(|t| t.len() as u64).unwrap_or(0)
        };

        let summary = if kind == "image" {
            "Image".to_string()
        } else {
            text.as_deref()
                .unwrap_or("")
                .chars()
                .take(160)
                .collect::<String>()
        };

        state.push_history(TransferRecord {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp: Local::now().format("%H:%M:%S").to_string(),
            direction: "outgoing".to_string(),
            peer_name: peer_name.to_string(),
            kind: if kind == "html" { "text" } else { kind }.to_string(),
            summary,
            text_content: text,
            image_base64,
            file_path: None,
            size_bytes,
        });
    }

    Ok(())
}

async fn send_file_to_peer_inner(
    p2p: &Arc<P2pState>,
    ip: &str,
    port: u16,
    peer_name: &str,
    file_path: &str,
    pin_code: Option<String>,
    is_auto_sync: bool,
) -> Result<(), String> {
    let path = PathBuf::from(file_path);
    let raw_bytes = tokio::fs::read(&path)
        .await
        .map_err(|e| format!("无法读取待发送文件: {}", e))?;
    let total_bytes = raw_bytes.len() as u64;
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file.bin")
        .to_string();

    let mut sha_hasher = Sha256::new();
    sha_hasher.update(&raw_bytes);
    let file_sha256 = hex::encode(sha_hasher.finalize());

    let (sender_name, local_pin) = {
        let prof = p2p.profile.read();
        (prof.device_name.clone(), prof.pin_code.clone())
    };
    let pin_to_use = pin_code.filter(|p| !p.is_empty()).unwrap_or(local_pin);

    let transfer_id = uuid::Uuid::new_v4().to_string();
    let mut cancel_rx = p2p.register_cancel_token(&transfer_id);
    let progress_id = transfer_id.clone();
    let progress_name = file_name.clone();
    let app_handle = p2p.app_handle.clone();

    let cursor = std::io::Cursor::new(raw_bytes);
    let mut sent_bytes: u64 = 0;
    let started = Instant::now();
    let mut last_emit = Instant::now();
    let reader_stream =
        tokio_util::io::ReaderStream::with_capacity(cursor, 256 * 1024).inspect(move |res| {
            if let Ok(bytes) = res {
                sent_bytes += bytes.len() as u64;
                if !is_auto_sync
                    && (last_emit.elapsed() >= Duration::from_millis(120)
                        || sent_bytes >= total_bytes)
                {
                    let elapsed = started.elapsed().as_secs_f64().max(0.05);
                    let speed_bps = (sent_bytes as f64 / elapsed) as u64;
                    let percent = if total_bytes > 0 {
                        (sent_bytes as f32 / total_bytes as f32 * 100.0).min(100.0)
                    } else {
                        100.0
                    };
                    let _ = app_handle.emit(
                        "p2p://progress",
                        TransferProgressPayload {
                            transfer_id: progress_id.clone(),
                            file_name: progress_name.clone(),
                            direction: "outgoing".to_string(),
                            transferred_bytes: sent_bytes,
                            total_bytes,
                            percent,
                            speed_bps,
                            status: "transferring".to_string(),
                        },
                    );
                    last_emit = Instant::now();
                }
            }
        });

    let url = format!("http://{}:{}/api/v1/file", ip, port);
    let client = reqwest::Client::builder()
        .no_proxy()
        .build()
        .map_err(|e| e.to_string())?;

    let mut req = client
        .post(&url)
        .header("x-sender-name", urlencoding::encode(&sender_name).as_ref())
        .header("x-file-name", urlencoding::encode(&file_name).as_ref())
        .header("x-file-size", total_bytes.to_string())
        .header("x-file-sha256", file_sha256)
        .header(
            "x-auto-clipboard",
            if is_auto_sync { "1" } else { "0" },
        )
        .header("content-length", total_bytes.to_string())
        .body(reqwest::Body::wrap_stream(reader_stream));

    if !pin_to_use.is_empty() {
        req = req.header("x-cineecatch-pin", pin_to_use);
    }

    let send_fut = req.send();
    let resp = tokio::select! {
        _ = cancel_rx.changed() => {
            p2p.remove_cancel_token(&transfer_id);
            let _ = p2p.app_handle.emit(
                "p2p://progress",
                TransferProgressPayload {
                    transfer_id,
                    file_name,
                    direction: "outgoing".to_string(),
                    transferred_bytes: 0,
                    total_bytes,
                    percent: 0.0,
                    speed_bps: 0,
                    status: "cancelled".to_string(),
                },
            );
            return Err("传输已取消".to_string());
        }
        r = send_fut => r.map_err(|e| {
            p2p.remove_cancel_token(&transfer_id);
            format!("文件传输失败: {}", e)
        })?,
    };

    p2p.remove_cancel_token(&transfer_id);

    if !resp.status().is_success() {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        return Err(format!("对方拒绝接收文件 ({}): {}", status, text));
    }

    if !is_auto_sync {
        let elapsed = started.elapsed().as_secs_f64().max(0.05);
        let _ = p2p.app_handle.emit(
            "p2p://progress",
            TransferProgressPayload {
                transfer_id: transfer_id.clone(),
                file_name: file_name.clone(),
                direction: "outgoing".to_string(),
                transferred_bytes: total_bytes,
                total_bytes,
                percent: 100.0,
                speed_bps: (total_bytes as f64 / elapsed) as u64,
                status: "completed".to_string(),
            },
        );

        p2p.push_history(TransferRecord {
            id: transfer_id,
            timestamp: Local::now().format("%H:%M:%S").to_string(),
            direction: "outgoing".to_string(),
            peer_name: peer_name.to_string(),
            kind: "file".to_string(),
            summary: file_name,
            text_content: None,
            image_base64: None,
            file_path: Some(clean_display_path(&path)),
            size_bytes: total_bytes,
        });
    }

    Ok(())
}

#[tauri::command]
pub fn p2p_get_status(
    p2p: tauri::State<'_, Arc<P2pState>>,
) -> (
    LocalDeviceProfile,
    Vec<PeerDevice>,
    Vec<TransferRecord>,
    LiveClipboardState,
) {
    let mut prof = p2p.profile.read().clone();
    prof.local_ip = detect_best_physical_lan_ip();
    let peers = p2p.list_peers();
    let history = p2p.history.read().clone();
    let live_clip = p2p.live_clipboard.read().clone();
    (prof, peers, history, live_clip)
}

#[tauri::command]
pub fn p2p_delete_history_item(
    p2p: tauri::State<'_, Arc<P2pState>>,
    id: String,
) -> Vec<TransferRecord> {
    let mut hist = p2p.history.write();
    hist.retain(|r| r.id != id);
    hist.clone()
}

#[tauri::command]
pub fn p2p_clear_history(p2p: tauri::State<'_, Arc<P2pState>>) -> Vec<TransferRecord> {
    let mut hist = p2p.history.write();
    hist.clear();
    Vec::new()
}

/// Force-push whatever content is currently in the OS clipboard (Files / RichText / Text / Image)
/// and explicitly log it into Transfer History!
#[tauri::command]
pub async fn push_current_clipboard_all(
    p2p: tauri::State<'_, Arc<P2pState>>,
    cloud: tauri::State<'_, Arc<crate::cloud_room::CloudRoomState>>,
    target_lan_ids: Vec<String>,
    target_cloud_ids: Vec<String>,
    pin_code: Option<String>,
) -> Result<LiveClipboardState, String> {
    let detected = detect_clipboard_change(&p2p.app_handle, None)
        .ok_or_else(|| "当前系统剪贴板为空".to_string())?;

    *p2p.last_clipboard_fingerprint.write() = detected.fingerprint().to_string();
    let dev_name = p2p.profile.read().device_name.clone();

    let all_lan = p2p.list_peers();
    let lan_targets: Vec<PeerDevice> = all_lan
        .into_iter()
        .filter(|p| target_lan_ids.contains(&p.device_id))
        .collect();

    let sent = dispatch_detected_clipboard(
        p2p.inner(),
        cloud.inner(),
        &detected,
        &lan_targets,
        Some(&target_cloud_ids),
        false, // is_auto_sync = false -> force push MUST record in Transfer History!
        pin_code,
    )
    .await?;

    let state_tag = if sent > 0 { "pushed" } else { "local" };
    let next_live = detected.to_live_state(&dev_name, state_tag);
    p2p.update_live_clipboard(next_live.clone());

    if sent == 0 {
        return Err("请先连接口令房间或选择在线目标设备".to_string());
    }
    Ok(next_live)
}

#[tauri::command]
pub fn p2p_get_qr_portal(p2p: tauri::State<'_, Arc<P2pState>>) -> Result<QrPortalInfo, String> {
    let mut prof = p2p.profile.write();
    prof.local_ip = detect_best_physical_lan_ip();

    let url = if prof.pin_code.is_empty() {
        format!("http://{}:{}", prof.local_ip, prof.http_port)
    } else {
        format!(
            "http://{}:{}/?pin={}",
            prof.local_ip,
            prof.http_port,
            urlencoding::encode(&prof.pin_code)
        )
    };

    let code = QrCode::new(url.as_bytes()).map_err(|e| format!("QR error: {}", e))?;
    let svg_qr = code
        .render::<svg::Color>()
        .min_dimensions(210, 210)
        .dark_color(svg::Color("#0f172a"))
        .light_color(svg::Color("#ffffff"))
        .build();

    Ok(QrPortalInfo {
        url,
        svg_qr,
        local_ip: prof.local_ip.clone(),
        http_port: prof.http_port,
    })
}

#[tauri::command]
pub fn p2p_share_to_portal(
    p2p: tauri::State<'_, Arc<P2pState>>,
    kind: String,
    text: Option<String>,
    image_base64: Option<String>,
    file_path: Option<String>,
) -> Result<(), String> {
    match kind.as_str() {
        "text" => {
            let t = text.unwrap_or_default();
            if t.trim().is_empty() {
                return Err("Empty text".to_string());
            }
            let summary: String = t.chars().take(120).collect();
            let size = t.len() as u64;
            p2p.push_history(TransferRecord {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: Local::now().format("%H:%M:%S").to_string(),
                direction: "pc_shared".to_string(),
                peer_name: "QR Web".to_string(),
                kind: "text".to_string(),
                summary,
                text_content: Some(t),
                image_base64: None,
                file_path: None,
                size_bytes: size,
            });
        }
        "image" => {
            let img = image_base64.unwrap_or_default();
            if img.is_empty() {
                return Err("Empty image".to_string());
            }
            let data_url = if img.starts_with("data:image/") {
                img
            } else {
                format!("data:image/png;base64,{}", img)
            };
            let size = (data_url.len() * 3 / 4) as u64;
            p2p.push_history(TransferRecord {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: Local::now().format("%H:%M:%S").to_string(),
                direction: "pc_shared".to_string(),
                peer_name: "QR Web".to_string(),
                kind: "image".to_string(),
                summary: "Image".to_string(),
                text_content: None,
                image_base64: Some(data_url),
                file_path: None,
                size_bytes: size,
            });
        }
        "file" => {
            let fp = file_path.unwrap_or_default();
            let path = PathBuf::from(&fp);
            let meta = std::fs::metadata(&path).map_err(|e| format!("Read file failed: {}", e))?;
            let fname = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file.bin")
                .to_string();
            p2p.push_history(TransferRecord {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: Local::now().format("%H:%M:%S").to_string(),
                direction: "pc_shared".to_string(),
                peer_name: "QR Web".to_string(),
                kind: "file".to_string(),
                summary: fname,
                text_content: None,
                image_base64: None,
                file_path: Some(clean_display_path(&path)),
                size_bytes: meta.len(),
            });
        }
        other => return Err(format!("Unsupported kind: {}", other)),
    }
    Ok(())
}

#[tauri::command]
pub fn p2p_update_settings(
    p2p: tauri::State<'_, Arc<P2pState>>,
    device_name: String,
    pin_code: String,
    auto_apply_clipboard: bool,
    auto_sync_clipboard: bool,
    save_dir: String,
) -> Result<LocalDeviceProfile, String> {
    let resolved_dir = resolve_user_save_dir(&p2p.app_handle, &save_dir)?;
    let resolved_str = resolved_dir.to_string_lossy().to_string();

    let mut prof = p2p.profile.write();
    if !device_name.trim().is_empty() {
        prof.device_name = device_name.trim().to_string();
    }
    prof.pin_code = pin_code.trim().to_string();
    prof.auto_apply_clipboard = auto_apply_clipboard;
    prof.auto_sync_clipboard = auto_sync_clipboard;
    prof.save_dir = resolved_str.clone();

    p2p.settings_state.sync_p2p_fields(
        &prof.device_name,
        &prof.pin_code,
        &resolved_str,
        prof.auto_apply_clipboard,
        prof.auto_sync_clipboard,
    );

    Ok(prof.clone())
}

#[tauri::command]
pub async fn p2p_add_manual_peer(
    p2p: tauri::State<'_, Arc<P2pState>>,
    address: String,
) -> Result<PeerDevice, String> {
    let trimmed = address
        .trim()
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .trim_end_matches('/');

    let (ip, port) = if let Some((h, p)) = trimmed.rsplit_once(':') {
        let parsed_port = p
            .parse::<u16>()
            .map_err(|_| "Invalid port".to_string())?;
        (h.to_string(), parsed_port)
    } else {
        (trimmed.to_string(), DEFAULT_HTTP_PORT)
    };

    let url = format!("http://{}:{}/api/v1/info", ip, port);
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|e| e.to_string())?;

    let info: InfoResponse = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("无法连接到 {}:{} ({})", ip, port, e))?
        .json()
        .await
        .map_err(|e| format!("目标不是有效的 CineeCatch 客户端: {}", e))?;

    if info.magic != MAGIC_HEADER {
        return Err("协议版本不匹配".to_string());
    }

    let peer_dev = PeerDevice {
        device_id: info.device_id.clone(),
        device_name: info.device_name.clone(),
        os: info.os.clone(),
        ip: ip.clone(),
        http_port: port,
        pin_required: info.pin_required,
        last_seen_secs: 0,
        manual: true,
    };

    p2p.peers.write().insert(
        info.device_id.clone(),
        PeerEntry {
            device_id: info.device_id,
            device_name: info.device_name,
            os: info.os,
            ip,
            http_port: port,
            pin_required: info.pin_required,
            last_seen: Instant::now(),
            manual: true,
        },
    );

    Ok(peer_dev)
}

#[tauri::command]
pub async fn p2p_send_clipboard(
    p2p: tauri::State<'_, Arc<P2pState>>,
    ip: String,
    port: u16,
    peer_name: String,
    kind: String,
    text: Option<String>,
    image_base64: Option<String>,
    pin_code: Option<String>,
) -> Result<(), String> {
    send_clipboard_to_peer_inner(
        p2p.inner(),
        &ip,
        port,
        &peer_name,
        &kind,
        text,
        None,
        image_base64,
        pin_code,
        false,
    )
    .await
}

#[tauri::command]
pub async fn p2p_send_file(
    p2p: tauri::State<'_, Arc<P2pState>>,
    ip: String,
    port: u16,
    peer_name: String,
    file_path: String,
    pin_code: Option<String>,
) -> Result<(), String> {
    send_file_to_peer_inner(
        p2p.inner(),
        &ip,
        port,
        &peer_name,
        &file_path,
        pin_code,
        false,
    )
    .await
}

/// Stage uploaded bytes from mobile Photo Library / Camera / File input into writable sandbox temp dir
#[tauri::command]
pub async fn stage_temp_upload_file(
    file_name: String,
    base64_data: String,
) -> Result<String, String> {
    let bytes = decode_base64_bytes_clean(&base64_data)?;

    let dir = std::env::temp_dir().join("cineecatch_staged");
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| format!("Create temp dir failed: {}", e))?;

    let safe = sanitize_filename(&file_name);
    let dest = unique_dest_path(&dir, &safe);
    tokio::fs::write(&dest, &bytes)
        .await
        .map_err(|e| format!("Write temp file failed: {}", e))?;

    Ok(dest.to_string_lossy().to_string())
}

#[tauri::command]
pub fn cancel_active_transfer(
    p2p: tauri::State<'_, Arc<P2pState>>,
    cloud: tauri::State<'_, Arc<crate::cloud_room::CloudRoomState>>,
    transfer_id: String,
) -> bool {
    let a = p2p.trigger_cancel(&transfer_id);
    let b = cloud.trigger_cancel(&transfer_id);
    a || b
}

#[tauri::command]
pub fn open_received_file(file_path: String) -> Result<(), String> {
    let path = PathBuf::from(&file_path);
    if !path.exists() {
        return Err("文件不存在或已被移动".to_string());
    }
    let clean_abs = clean_display_path(&path);

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        std::process::Command::new("cmd")
            .raw_arg(format!("/C start \"\" \"{}\"", clean_abs))
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("打开文件失败: {}", e))?;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&clean_abs)
            .spawn()
            .map_err(|e| format!("打开文件失败: {}", e))?;
        Ok(())
    }

    #[cfg(all(
        unix,
        not(target_os = "macos"),
        not(target_os = "android"),
        not(target_os = "ios")
    ))]
    {
        std::process::Command::new("xdg-open")
            .arg(&clean_abs)
            .spawn()
            .map_err(|e| format!("打开文件失败: {}", e))?;
        Ok(())
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = clean_abs;
        Err("请在系统「文件 (Files)」App -> CineeCatch 目录中打开".to_string())
    }
}

/// Bulletproof cross-platform "Open Containing Folder & Select File"
#[tauri::command]
pub fn open_file_folder(file_path: String) -> Result<(), String> {
    let path = PathBuf::from(&file_path);
    if !path.exists() {
        if let Some(parent) = path.parent() {
            if parent.exists() {
                let clean_dir = clean_display_path(parent);
                #[cfg(target_os = "windows")]
                {
                    std::process::Command::new("explorer.exe")
                        .arg(&clean_dir)
                        .spawn()
                        .map_err(|e| format!("打开目录失败: {}", e))?;
                    return Ok(());
                }
                #[cfg(target_os = "macos")]
                {
                    std::process::Command::new("open")
                        .arg(&clean_dir)
                        .spawn()
                        .map_err(|e| format!("打开目录失败: {}", e))?;
                    return Ok(());
                }
                #[cfg(all(
                    unix,
                    not(target_os = "macos"),
                    not(target_os = "android"),
                    not(target_os = "ios")
                ))]
                {
                    std::process::Command::new("xdg-open")
                        .arg(&clean_dir)
                        .spawn()
                        .map_err(|e| format!("打开目录失败: {}", e))?;
                    return Ok(());
                }
            }
        }
        return Err("文件及所在目录不存在或已被移动".to_string());
    }

    let clean_abs = clean_display_path(&path);

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        if path.is_dir() {
            std::process::Command::new("explorer.exe")
                .arg(&clean_abs)
                .spawn()
                .map_err(|e| format!("打开目录失败: {}", e))?;
        } else {
            // CRITICAL FIX: `/select,` MUST remain outside quotes via `raw_arg`!
            // Passing `/select,"D:\...\file_1.jpg"` via Command::arg previously wrapped the entire flag in quotes
            // whenever paths contained spaces, causing explorer.exe to fall back to Documents/Downloads!
            std::process::Command::new("explorer.exe")
                .raw_arg(format!("/select,\"{}\"", clean_abs))
                .spawn()
                .map_err(|e| format!("打开目录失败: {}", e))?;
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        if path.is_dir() {
            std::process::Command::new("open")
                .arg(&clean_abs)
                .spawn()
                .map_err(|e| format!("打开目录失败: {}", e))?;
        } else {
            std::process::Command::new("open")
                .args(["-R", &clean_abs])
                .spawn()
                .map_err(|e| format!("打开目录失败: {}", e))?;
        }
        Ok(())
    }

    #[cfg(all(
        unix,
        not(target_os = "macos"),
        not(target_os = "android"),
        not(target_os = "ios")
    ))]
    {
        let dir = if path.is_dir() {
            path.as_path()
        } else {
            path.parent().unwrap_or(std::path::Path::new("."))
        };
        std::process::Command::new("xdg-open")
            .arg(dir)
            .spawn()
            .map_err(|e| format!("打开目录失败: {}", e))?;
        Ok(())
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = clean_abs;
        Err("请在系统「文件 (Files)」App -> CineeCatch 目录中浏览".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sanitize_filename_prevents_traversal() {
        assert_eq!(sanitize_filename("../../etc/passwd"), "passwd");
        assert_eq!(
            sanitize_filename("report%202026:draft?.pdf"),
            "report 2026_draft_.pdf"
        );
    }

    #[test]
    fn test_unique_dest_path() {
        let temp = std::env::temp_dir().join(format!("cc_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp).unwrap();
        let first = unique_dest_path(&temp, "demo.png");
        assert_eq!(first, temp.join("demo.png"));
        std::fs::write(&first, b"123").unwrap();
        let second = unique_dest_path(&temp, "demo.png");
        assert_eq!(second, temp.join("demo_1.png"));
        let _ = std::fs::remove_dir_all(&temp);
    }
}
