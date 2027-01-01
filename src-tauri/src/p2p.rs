use crate::{
    capture::{
        decode_base64_bytes_clean, detect_clipboard_change, get_clipboard_sequence_number,
        is_clipboard_busy, write_files_clipboard_internal, write_html_clipboard_internal,
        write_image_clipboard_internal, write_text_clipboard_internal, DetectedClipboard,
        LiveClipboardState,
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
    collections::{HashMap, HashSet},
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
const DEFAULT_HTTP_PORT: u16 = if crate::IS_CINEEDROP { 53320 } else { 53319 };
const MAGIC_HEADER: &str = "CINEECATCH_P2P_V1";
const MOBILE_WEB_HTML: &str = include_str!("mobile_web.html");

/// Max single file size for silent background clipboard file auto-sync (40 MB)
const MAX_AUTO_SYNC_FILE_BYTES: u64 = 40 * 1024 * 1024;
/// FAT32 single-file hard limit (2^32 - 1 = 4,294,967,295 bytes, ~4 GiB)
pub const FAT32_MAX_FILE_BYTES: u64 = 4_294_967_295;

pub fn is_fat32_or_lower_fs(fs_name: &str) -> bool {
    let lc = fs_name.trim().to_ascii_lowercase();
    matches!(
        lc.as_str(),
        "fat" | "fat12" | "fat16" | "fat32" | "vfat" | "msdos" | "msdosfs"
    )
}

/// Detect the underlying filesystem type (e.g., "NTFS", "FAT32", "exFAT", "apfs", "msdos", "ext4", "vfat")
/// for a target directory across Windows, macOS, and Linux using zero external crates.
pub fn detect_filesystem_type(dir: &Path) -> Option<String> {
    let check_path = dir
        .ancestors()
        .find(|p| p.exists())
        .unwrap_or(dir);

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;

        #[link(name = "kernel32")]
        extern "system" {
            fn GetVolumePathNameW(
                lpszFileName: *const u16,
                lpszVolumePathName: *mut u16,
                cchBufferLength: u32,
            ) -> i32;
            fn GetVolumeInformationW(
                lpRootPathName: *const u16,
                lpVolumeNameBuffer: *mut u16,
                nVolumeNameSize: u32,
                lpVolumeSerialNumber: *mut u32,
                lpMaximumComponentLength: *mut u32,
                lpFileSystemFlags: *mut u32,
                lpFileSystemNameBuffer: *mut u16,
                nFileSystemNameSize: u32,
            ) -> i32;
        }

        let wide: Vec<u16> = check_path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut vol_root = [0u16; 261];
        let ok_vol = unsafe {
            GetVolumePathNameW(
                wide.as_ptr(),
                vol_root.as_mut_ptr(),
                vol_root.len() as u32,
            )
        };
        if ok_vol == 0 {
            return None;
        }
        let mut fs_buf = [0u16; 64];
        let ok_fs = unsafe {
            GetVolumeInformationW(
                vol_root.as_ptr(),
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                fs_buf.as_mut_ptr(),
                fs_buf.len() as u32,
            )
        };
        if ok_fs == 0 {
            return None;
        }
        let end = fs_buf.iter().position(|&c| c == 0).unwrap_or(fs_buf.len());
        let fs_name = String::from_utf16_lossy(&fs_buf[..end]).trim().to_string();
        if fs_name.is_empty() {
            None
        } else {
            Some(fs_name)
        }
    }

    #[cfg(target_os = "linux")]
    {
        let canonical = std::fs::canonicalize(check_path).unwrap_or_else(|_| check_path.to_path_buf());
        let path_str = canonical.to_string_lossy();
        let mounts = std::fs::read_to_string("/proc/mounts").ok()?;
        let mut best_len = 0usize;
        let mut best_fs: Option<String> = None;
        for line in mounts.lines() {
            let mut parts = line.split_whitespace();
            let _dev = parts.next();
            let Some(mp_raw) = parts.next() else { continue };
            let Some(fs_type) = parts.next() else { continue };
            let mp = mp_raw.replace("\\040", " ");
            let matched = mp == "/"
                || path_str.as_ref() == mp
                || path_str.starts_with(&format!("{}/", mp));
            if matched && mp.len() >= best_len {
                best_len = mp.len();
                best_fs = Some(fs_type.to_string());
            }
        }
        best_fs
    }

    #[cfg(target_os = "macos")]
    {
        let canonical = std::fs::canonicalize(check_path).unwrap_or_else(|_| check_path.to_path_buf());
        let path_str = canonical.to_string_lossy();
        let out = std::process::Command::new("mount").output().ok()?;
        let stdout = String::from_utf8_lossy(&out.stdout);
        let mut best_len = 0usize;
        let mut best_fs: Option<String> = None;
        for line in stdout.lines() {
            let Some((_, rest)) = line.split_once(" on ") else { continue };
            let Some((mp, opts)) = rest.rsplit_once(" (") else { continue };
            let fs_type = opts
                .trim_end_matches(')')
                .split(',')
                .next()
                .map(|s| s.trim())
                .unwrap_or("");
            if fs_type.is_empty() {
                continue;
            }
            let matched = mp == "/"
                || path_str.as_ref() == mp
                || path_str.starts_with(&format!("{}/", mp));
            if matched && mp.len() >= best_len {
                best_len = mp.len();
                best_fs = Some(fs_type.to_string());
            }
        }
        best_fs
    }

    #[cfg(any(target_os = "ios", target_os = "android"))]
    {
        let _ = check_path;
        None
    }
}

/// On LAN / local save, never artificially cap file size; ONLY block when the destination volume
/// is FAT32 (or older FAT16/FAT12) and the file exceeds the 4 GiB filesystem limit!
pub fn check_dest_fat32_limit(dest_dir: &Path, total_bytes: u64) -> Result<(), String> {
    if total_bytes <= FAT32_MAX_FILE_BYTES {
        return Ok(());
    }
    if let Some(fs_name) = detect_filesystem_type(dest_dir) {
        if is_fat32_or_lower_fs(&fs_name) {
            return Err(format!(
                "目标保存目录所在分区为 {}（FAT32 及以下分区），单文件上限为 4GB，无法保存该 {:.2} GB 文件；请更换保存目录至 NTFS / exFAT / APFS / ext4 分区",
                fs_name.to_uppercase(),
                total_bytes as f64 / (1024.0 * 1024.0 * 1024.0)
            ));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferControl {
    Running,
    Paused,
    Stopped,
}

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
    #[serde(default = "default_true_flag")]
    pub peer_checked_me: bool,
}

fn default_true_flag() -> bool {
    true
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
    pub blocked_peers: HashSet<String>,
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
    #[serde(default)]
    pub file_paths: Vec<String>,
    #[serde(default)]
    pub batch_id: Option<String>,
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
    /// "transferring" | "paused" | "stalled" | "completed" | "cancelled" | "error"
    pub status: String,
    #[serde(default)]
    pub batch_id: Option<String>,
    #[serde(default)]
    pub batch_index: Option<u32>,
    #[serde(default)]
    pub batch_total: Option<u32>,
    /// v0.38.0: Live transport channel badge (e.g. "局域网直连", "UDP 打洞直连", "加密中转 · envs.sh", "内置加密应急通道")
    #[serde(default)]
    pub channel_label: Option<String>,
    /// v0.38.0: Real-time phase narration telling the user what it's doing/waiting for & why (prevents "frozen" anxiety!)
    #[serde(default)]
    pub status_detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RemoteControlRequest {
    action: String, // "pause" | "resume" | "stop"
    #[serde(default)]
    batch_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsQuickRoot {
    pub label: String,
    pub path: String,
    pub kind: String, // "desktop" | "documents" | "downloads" | "pictures" | "home" | "drive"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsBrowserEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub modified: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsDirListing {
    pub current_path: String,
    pub parent_path: Option<String>,
    pub entries: Vec<FsBrowserEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DiscoveryPacket {
    magic: String,
    device_id: String,
    device_name: String,
    os: String,
    http_port: u16,
    pin_required: bool,
    #[serde(default)]
    blocked_peers: Vec<String>,
    /// SHA-256 derived room passphrase token so devices with DIFFERENT passphrases NEVER see each other on LAN! (v0.43.0 Item #14)
    #[serde(default)]
    auth_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct InfoResponse {
    magic: String,
    device_id: String,
    device_name: String,
    os: String,
    http_port: u16,
    pin_required: bool,
    #[serde(default)]
    auth_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreflightDestRequest {
    #[serde(default)]
    pub target_dir: Option<String>,
    #[serde(default)]
    pub total_bytes: u64,
    #[serde(default)]
    pub file_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreflightDestResponse {
    pub ok: bool,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub notice: Option<String>,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LanPullDoneNotice {
    pub responder_id: String,
    pub confirmed_bytes: u64,
    #[serde(default)]
    pub final_sha256: Option<String>,
    #[serde(default)]
    pub done: bool,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub notice: Option<String>,
}

#[derive(Clone)]
pub enum LanPullSource {
    Memory(Arc<Vec<u8>>),
    File { path: PathBuf, total_bytes: u64 },
}

pub struct LanPullEntry {
    pub token: String,
    pub expected_receiver_id: Option<String>,
    pub source: LanPullSource,
    pub done_tx: Option<tokio::sync::mpsc::UnboundedSender<LanPullDoneNotice>>,
    pub created_at: Instant,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommittedBatchFile {
    pub file_name: String,
    #[serde(default)]
    pub rel_path: Option<String>,
    pub size_bytes: u64,
    #[serde(default)]
    pub sha256: Option<String>,
    pub saved_path: String,
    #[serde(skip)]
    pub recorded_at: Option<Instant>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchVerifyItem {
    pub file_name: String,
    #[serde(default)]
    pub rel_path: Option<String>,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchVerifyRequest {
    pub batch_id: String,
    pub expected_files: Vec<BatchVerifyItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchVerifyResult {
    pub supported: bool,
    pub ok: bool,
    pub expected_count: usize,
    pub verified_count: usize,
    pub missing_indices: Vec<usize>,
    pub mismatched_indices: Vec<usize>,
}

#[derive(Debug, Clone)]
pub struct LanIncomingProgress {
    pub written: u64,
    pub total: u64,
    pub speed_bps: u64,
    pub done: bool,
    pub file_name: String,
    pub batch_id: Option<String>,
    pub batch_index: Option<u32>,
    pub batch_total: Option<u32>,
}

pub struct P2pState {
    pub profile: RwLock<LocalDeviceProfile>,
    peers: RwLock<HashMap<String, PeerEntry>>,
    pub history: RwLock<Vec<TransferRecord>>,
    pub live_clipboard: RwLock<LiveClipboardState>,
    pub last_clipboard_fingerprint: RwLock<String>,
    pub last_clipboard_seq: RwLock<Option<u32>>,
    pub suppress_auto_sync_until: RwLock<Instant>,
    /// Only peers checked by the user in AirSync participate in real-time shared clipboard & incoming reception!
    pub selected_sync_peers: RwLock<HashSet<String>>,
    /// Becomes true once persisted trusted peers are loaded or frontend syncs peer list (enables first-contact allowlist!)
    pub sync_peers_initialized: std::sync::atomic::AtomicBool,
    /// Peers explicitly UNCHECKED by this device (broadcast in Presence/UDP so unchecked peers cannot see us!)
    pub blocked_peers: RwLock<HashSet<String>>,
    pub active_controls: RwLock<HashMap<String, watch::Sender<TransferControl>>>,
    /// Active LAN remote endpoint per transfer_id -> (ip, port, batch_id) for instant bidirectional Pause/Resume/Stop sync!
    pub active_lan_remotes: RwLock<HashMap<String, (String, u16, Option<String>)>>,
    /// LAN transfer_ids stopped via priority preemption pause (keep partial resume file on disk! v0.45.0 Item #10)
    pub preempted_lan_ids: RwLock<HashSet<String>>,
    /// Real-time incoming LAN transfer progress map: transfer_id -> LanIncomingProgress
    /// Polled by LAN sender so sender & receiver progress bars stay strictly 1:1 synchronized!
    pub incoming_progress: RwLock<HashMap<String, LanIncomingProgress>>,
    /// Reverse LAN Pull staging store so firewall-blocked receivers (e.g. Win10) can pull directly from sender at Gigabit LAN speed!
    pub lan_pulls: RwLock<HashMap<String, LanPullEntry>>,
    /// Receiver-side committed batch manifest store for end-of-batch verification (count, names, sizes) (v0.42.0 Item #14)
    pub batch_commits: RwLock<HashMap<String, Vec<CommittedBatchFile>>>,
    pub settings_state: Arc<SettingsState>,
    pub app_handle: AppHandle,
}

pub fn list_all_lan_ipv4s() -> Vec<String> {
    let mut primary = Vec::new();
    let mut secondary = Vec::new();
    if let Ok(ifaces) = local_ip_address::list_afinet_netifas() {
        for (name, ip) in ifaces {
            if let std::net::IpAddr::V4(v4) = ip {
                if v4.is_loopback() || v4.is_link_local() {
                    continue;
                }
                let ip_s = v4.to_string();
                let lower = name.to_lowercase();
                let is_virtual = ip_s.starts_with("198.18.")
                    || ip_s.starts_with("172.17.")
                    || lower.contains("meta")
                    || lower.contains("clash")
                    || lower.contains("sstap")
                    || lower.contains("vmnet")
                    || lower.contains("vmware")
                    || lower.contains("vethernet")
                    || lower.contains("vbox")
                    || lower.contains("utun")
                    || lower.contains("tun")
                    || lower.contains("tap")
                    || lower.contains("pdp_ip")
                    || lower.contains("awdl")
                    || lower.contains("llw")
                    || lower.contains("docker")
                    || lower.contains("veth")
                    || lower.contains("wsl")
                    || lower.contains("bridge");
                if !is_virtual {
                    if !primary.contains(&ip_s) {
                        primary.push(ip_s);
                    }
                } else if !secondary.contains(&ip_s) {
                    secondary.push(ip_s);
                }
            }
        }
    }
    primary.extend(secondary);
    primary.truncate(8);
    primary
}

/// Persistent pooled LAN HTTP client with TCP_NODELAY (zero per-file TCP handshake overhead -> 50-100 MB/s!)
pub fn shared_lan_http_client() -> &'static reqwest::Client {
    static LAN_CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    LAN_CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .no_proxy()
            .tcp_nodelay(true)
            .tcp_keepalive(Some(Duration::from_secs(20)))
            .pool_max_idle_per_host(8)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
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

/// Default received files directory: system Documents folder (fallback C:\Scenarios\CineeCatch on Windows) (Item #3)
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

    #[cfg(target_os = "windows")]
    {
        let candidates = [
            dirs::document_dir(),
            app_handle.path().document_dir().ok(),
            Some(PathBuf::from(r"C:\Scenarios\CineeCatch")),
            Some(std::env::temp_dir().join("CineeCatch")),
        ];
        for cand in candidates.into_iter().flatten() {
            if std::fs::create_dir_all(&cand).is_ok() {
                return PathBuf::from(clean_display_path(&cand));
            }
        }
        PathBuf::from(r"C:\Scenarios\CineeCatch")
    }

    #[cfg(all(
        not(target_os = "windows"),
        not(any(target_os = "android", target_os = "ios"))
    ))]
    {
        let candidates = [
            dirs::document_dir(),
            app_handle.path().document_dir().ok(),
            dirs::download_dir().map(|d| d.join("CineeCatch")),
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

/// Re-anchor a stale iOS sandbox container path (`/private/var/mobile/Containers/Data/Application/<OLD_UUID>/Documents/...`)
/// onto the LIVE application container root after an iOS upgrade or Sideloadly reinstall! (v0.42.0 Item #18)
pub fn reanchor_ios_container_path_with_live_doc(
    raw: &str,
    live_doc_dir: &Path,
) -> Option<PathBuf> {
    const MARKER: &str = "/Containers/Data/Application/";
    let raw_trimmed = raw.trim();
    let idx = raw_trimmed.find(MARKER)?;
    let after_marker = &raw_trimmed[idx + MARKER.len()..];
    let (old_uuid, rest_after_uuid) = match after_marker.find('/') {
        Some(pos) => (&after_marker[..pos], &after_marker[pos + 1..]),
        None => (after_marker, ""),
    };
    if old_uuid.is_empty() {
        return None;
    }
    let live_str = live_doc_dir.to_string_lossy();
    let live_container_root = if let Some(l_idx) = live_str.find(MARKER) {
        let l_after = &live_str[l_idx + MARKER.len()..];
        let live_uuid = l_after.split('/').next().unwrap_or("");
        if live_uuid.is_empty() {
            return None;
        }
        if live_uuid.eq_ignore_ascii_case(old_uuid) {
            // Same container UUID — no re-anchoring needed
            return None;
        }
        PathBuf::from(format!("{}{}", &live_str[..l_idx + MARKER.len()], live_uuid))
    } else {
        // Fallback when live_doc_dir doesn't contain the marker (e.g. unit test temp dir)
        live_doc_dir.parent().unwrap_or(live_doc_dir).to_path_buf()
    };

    let clean_sub = rest_after_uuid.trim_start_matches('/');
    if clean_sub.is_empty() {
        Some(live_doc_dir.to_path_buf())
    } else {
        Some(live_container_root.join(clean_sub))
    }
}

#[cfg(target_os = "ios")]
fn reanchor_ios_container_path(app_handle: &AppHandle, raw: &str) -> Option<PathBuf> {
    let live_doc = app_handle.path().document_dir().ok()?;
    reanchor_ios_container_path_with_live_doc(raw, &live_doc)
}

pub fn resolve_user_save_dir(app_handle: &AppHandle, requested: &str) -> Result<PathBuf, String> {
    let trimmed = requested.trim();
    if trimmed.is_empty() {
        return Ok(resolve_default_save_dir(app_handle));
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        // v0.42.0 Item #18: Automatically heal stale iOS sandbox container UUID paths after upgrade/reinstall!
        #[cfg(target_os = "ios")]
        if let Some(reanchored) = reanchor_ios_container_path(app_handle, trimmed) {
            crate::logger::log_info(
                "storage",
                crate::logger::bi(
                    format!(
                        "检测到 iOS 升级后应用容器 UUID 变更，已自动修正默认保存目录：{}",
                        reanchored.display()
                    ),
                    format!(
                        "Detected stale iOS sandbox container UUID after upgrade; re-anchored save folder to: {}",
                        reanchored.display()
                    ),
                ),
            );
            // Purge any stale "save_dir" bookmark pointing at the old dead sandbox container UUID!
            let bms = load_ios_bookmarks(app_handle);
            if let Some((bm_p, _)) = bms.get("save_dir") {
                if reanchor_ios_container_path(app_handle, bm_p).is_some() {
                    remove_ios_bookmark(app_handle, "save_dir");
                }
            }
            if std::fs::create_dir_all(&reanchored).is_ok() {
                return Ok(reanchored);
            }
            return Ok(resolve_default_save_dir(app_handle));
        }

        let req_path = PathBuf::from(trimmed);
        // On iOS, preserve a user-selected external Security-Scoped Bookmark folder cleanly (do NOT munge into Documents/private/var/...)!
        #[cfg(target_os = "ios")]
        if req_path.is_absolute() {
            let norm_req = trimmed.strip_prefix("/private").unwrap_or(trimmed);
            if let Some((bm_p, _)) = load_ios_bookmarks(app_handle).get("save_dir") {
                let norm_bm = bm_p.strip_prefix("/private").unwrap_or(bm_p);
                if norm_req == norm_bm || norm_req.starts_with(&format!("{}/", norm_bm)) {
                    return Ok(req_path);
                }
            }
        }
        if req_path.is_absolute() && std::fs::create_dir_all(&req_path).is_ok() {
            return Ok(req_path);
        }
        // Never concatenate an unwritable absolute Unix path (e.g. /private/var/...) beneath Documents!
        if req_path.is_absolute() {
            return Ok(resolve_default_save_dir(app_handle));
        }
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

/// Detect accurate Title-Case OS display name (e.g., "Windows 11", "macOS 15.3 Sequoia", "iOS 18.3", "Android 15")
fn detect_pretty_os_name() -> String {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        if let Ok(out) = std::process::Command::new("reg")
            .args([
                "query",
                r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion",
                "/v",
                "CurrentBuildNumber",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                for tok in text.split_whitespace().rev() {
                    if let Ok(build) = tok.parse::<u32>() {
                        return if build >= 22000 {
                            "Windows 11".to_string()
                        } else {
                            "Windows 10".to_string()
                        };
                    }
                }
            }
        }
        "Windows".to_string()
    }

    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = std::process::Command::new("/usr/bin/sw_vers")
            .arg("-productVersion")
            .output()
        {
            if out.status.success() {
                let ver = String::from_utf8_lossy(&out.stdout).trim().to_string();
                let parts: Vec<&str> = ver.split('.').collect();
                let major: u32 = parts.first().and_then(|s| s.parse().ok()).unwrap_or(0);
                let minor: u32 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(0);
                let codename = match (major, minor) {
                    (27, _) => " Golden Gate",
                    (26, _) => " Tahoe",
                    (15, _) => " Sequoia",
                    (14, _) => " Sonoma",
                    (13, _) => " Ventura",
                    (12, _) => " Monterey",
                    (11, _) => " Big Sur",
                    (10, 15) => " Catalina",
                    _ => "",
                };
                if !ver.is_empty() {
                    return format!("macOS {}{}", ver, codename);
                }
            }
        }
        "macOS".to_string()
    }

    #[cfg(target_os = "ios")]
    {
        use std::ffi::{c_char, c_void};
        #[repr(C)]
        struct NSOperatingSystemVersion {
            major: isize,
            minor: isize,
            patch: isize,
        }
        extern "C" {
            fn objc_getClass(name: *const c_char) -> *mut c_void;
            fn sel_registerName(str: *const c_char) -> *mut c_void;
            fn objc_msgSend(receiver: *mut c_void, sel: *mut c_void) -> *mut c_void;
        }
        unsafe {
            let cls = objc_getClass(b"NSProcessInfo\0".as_ptr() as *const c_char);
            if !cls.is_null() {
                let sel_pi = sel_registerName(b"processInfo\0".as_ptr() as *const c_char);
                let pi = objc_msgSend(cls, sel_pi);
                if !pi.is_null() {
                    let sel_ver =
                        sel_registerName(b"operatingSystemVersion\0".as_ptr() as *const c_char);
                    let msg_ver: unsafe extern "C" fn(
                        *mut c_void,
                        *mut c_void,
                    ) -> NSOperatingSystemVersion =
                        std::mem::transmute(objc_msgSend as *const c_void);
                    let v = msg_ver(pi, sel_ver);
                    if v.major > 0 {
                        return if v.patch > 0 {
                            format!("iOS {}.{}.{}", v.major, v.minor, v.patch)
                        } else {
                            format!("iOS {}.{}", v.major, v.minor)
                        };
                    }
                }
            }
        }
        "iOS".to_string()
    }

    #[cfg(target_os = "android")]
    {
        if let Ok(out) = std::process::Command::new("getprop")
            .arg("ro.build.version.release")
            .output()
        {
            if out.status.success() {
                let ver = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !ver.is_empty() {
                    return format!("Android {}", ver);
                }
            }
        }
        "Android".to_string()
    }

    #[cfg(target_os = "linux")]
    {
        if let Ok(content) = std::fs::read_to_string("/etc/os-release") {
            for line in content.lines() {
                if let Some(rest) = line.strip_prefix("PRETTY_NAME=") {
                    let clean = rest.trim().trim_matches('"').trim();
                    if !clean.is_empty() {
                        return clean.to_string();
                    }
                }
            }
        }
        "Linux".to_string()
    }

    #[cfg(not(any(
        target_os = "windows",
        target_os = "macos",
        target_os = "ios",
        target_os = "android",
        target_os = "linux"
    )))]
    {
        std::env::consts::OS.to_string()
    }
}

/// Strip legacy OS suffixes like " (windows)" or " - Windows" so stored machine name stays pure!
fn strip_legacy_os_suffix(name: &str) -> String {
    let mut s = name.trim().to_string();
    for suffix in [
        " (windows)",
        " (macos)",
        " (ios)",
        " (android)",
        " (linux)",
        " - Windows",
        " - windows",
        " - macOS",
        " - macos",
        " - iOS",
        " - ios",
        " - Android",
        " - android",
        " - Linux",
        " - linux",
    ] {
        if let Some(stripped) = s.strip_suffix(suffix) {
            if !stripped.trim().is_empty() {
                s = stripped.trim().to_string();
            }
        }
    }
    s
}

impl P2pState {
    pub fn new(app_handle: AppHandle, settings_state: Arc<SettingsState>) -> Arc<Self> {
        let saved = settings_state.get();
        let host = hostname::get()
            .ok()
            .and_then(|h| h.into_string().ok())
            .unwrap_or_else(|| "CineeCatch C01".to_string());
        let os = detect_pretty_os_name();
        let ip = detect_best_physical_lan_ip();

        let resolved_save_dir = if !saved.save_dir.trim().is_empty() {
            if saved.save_dir.ends_with("/Received") || saved.save_dir.ends_with("\\Received") {
                resolve_default_save_dir(&app_handle)
            } else {
                resolve_user_save_dir(&app_handle, &saved.save_dir)
                    .unwrap_or_else(|_| resolve_default_save_dir(&app_handle))
            }
        } else {
            resolve_default_save_dir(&app_handle)
        };

        let clean_host = host
            .trim()
            .trim_end_matches(".local")
            .to_string();
        let default_dev_name = if clean_host.is_empty() || clean_host == "localhost" {
            if cfg!(target_os = "ios") {
                "iPhone".to_string()
            } else {
                "CineeCatch C01".to_string()
            }
        } else {
            clean_host
        };
        let dev_name = if saved.device_name.trim().is_empty() {
            default_dev_name
        } else {
            strip_legacy_os_suffix(&saved.device_name)
        };

        // Record initial OS clipboard sequence number ONLY — NEVER open/lock clipboard on startup!
        let init_seq = get_clipboard_sequence_number();
        let (init_fp, init_live) = (String::new(), LiveClipboardState::default());

        let save_dir_str = resolved_save_dir.to_string_lossy().to_string();
        // Auto-purge any legacy `.cineecatch_resume` folder left in user's target directory from older versions (v0.37.0 Item #12)
        crate::storage::purge_legacy_resume_in_save_dir(&save_dir_str);
        settings_state.sync_p2p_fields(
            &dev_name,
            &saved.pin_code,
            &save_dir_str,
            saved.auto_apply_clipboard,
            saved.auto_sync_clipboard,
        );

        let persistent_id = if saved.device_id.trim().is_empty() {
            uuid::Uuid::new_v4().to_string()
        } else {
            saved.device_id.clone()
        };

        let profile = LocalDeviceProfile {
            device_id: persistent_id,
            device_name: dev_name,
            os,
            local_ip: ip,
            http_port: DEFAULT_HTTP_PORT,
            pin_code: saved.pin_code,
            auto_apply_clipboard: saved.auto_apply_clipboard,
            auto_sync_clipboard: saved.auto_sync_clipboard,
            save_dir: save_dir_str,
        };

        init_app_notify_identity(&app_handle);
        let loaded_history = crate::storage::load_transfer_history_disk(&app_handle);
        let (persisted_trusted, has_trusted_store) = load_trusted_peers_disk(&app_handle);

        Arc::new(Self {
            profile: RwLock::new(profile),
            peers: RwLock::new(HashMap::new()),
            history: RwLock::new(loaded_history),
            live_clipboard: RwLock::new(init_live),
            last_clipboard_fingerprint: RwLock::new(init_fp),
            last_clipboard_seq: RwLock::new(init_seq),
            suppress_auto_sync_until: RwLock::new(Instant::now()),
            selected_sync_peers: RwLock::new(persisted_trusted),
            sync_peers_initialized: std::sync::atomic::AtomicBool::new(has_trusted_store),
            blocked_peers: RwLock::new(HashSet::new()),
            active_controls: RwLock::new(HashMap::new()),
            active_lan_remotes: RwLock::new(HashMap::new()),
            preempted_lan_ids: RwLock::new(HashSet::new()),
            incoming_progress: RwLock::new(HashMap::new()),
            lan_pulls: RwLock::new(HashMap::new()),
            batch_commits: RwLock::new(HashMap::new()),
            settings_state,
            app_handle,
        })
    }

    /// Record a committed received file under its batch_id for end-of-batch manifest verification (v0.42.0 Item #14)
    pub fn record_batch_commit(
        &self,
        batch_id: Option<&str>,
        file_name: &str,
        rel_path: Option<&str>,
        size_bytes: u64,
        sha256: Option<String>,
        saved_path: String,
    ) {
        let Some(bid) = batch_id.map(|s| s.trim()).filter(|s| !s.is_empty()) else {
            return;
        };
        let mut map = self.batch_commits.write();
        // Prune stale batch records older than 2 hours
        map.retain(|_, list| {
            list.last()
                .and_then(|f| f.recorded_at)
                .map(|t| t.elapsed() < Duration::from_secs(7200))
                .unwrap_or(false)
        });
        let entry = map.entry(bid.to_string()).or_default();
        entry.push(CommittedBatchFile {
            file_name: file_name.to_string(),
            rel_path: rel_path.map(|s| s.to_string()),
            size_bytes,
            sha256,
            saved_path,
            recorded_at: Some(Instant::now()),
        });
    }

    /// Verify a completed batch manifest against Receiver's actually committed files on disk (v0.42.0 Item #14)
    pub fn verify_batch_manifest(
        &self,
        batch_id: &str,
        expected: &[BatchVerifyItem],
    ) -> BatchVerifyResult {
        let committed = self
            .batch_commits
            .read()
            .get(batch_id)
            .cloned()
            .unwrap_or_default();
        verify_batch_manifest_core(&committed, expected)
    }

    pub fn register_lan_pull(
        &self,
        transfer_id: &str,
        token: String,
        expected_receiver_id: Option<String>,
        source: LanPullSource,
        done_tx: Option<tokio::sync::mpsc::UnboundedSender<LanPullDoneNotice>>,
    ) {
        let mut map = self.lan_pulls.write();
        map.retain(|_, e| e.created_at.elapsed() < Duration::from_secs(3600));
        map.insert(
            transfer_id.to_string(),
            LanPullEntry {
                token,
                expected_receiver_id,
                source,
                done_tx,
                created_at: Instant::now(),
            },
        );
    }

    pub fn remove_lan_pull(&self, transfer_id: &str) {
        self.lan_pulls.write().remove(transfer_id);
    }

    pub fn suppress_outbound_sync(&self, duration: Duration) {
        *self.suppress_auto_sync_until.write() = Instant::now() + duration;
        *self.last_clipboard_seq.write() = get_clipboard_sequence_number();
    }

    pub fn update_live_clipboard(&self, next: LiveClipboardState) {
        *self.live_clipboard.write() = next.clone();
        let _ = self.app_handle.emit("p2p://live-clipboard", &next);
    }

    pub fn register_control(&self, transfer_id: &str) -> watch::Receiver<TransferControl> {
        let (tx, rx) = watch::channel(TransferControl::Running);
        self.active_controls
            .write()
            .insert(transfer_id.to_string(), tx);
        rx
    }

    pub fn remove_control(&self, transfer_id: &str) {
        self.active_controls.write().remove(transfer_id);
    }

    pub fn set_control(&self, transfer_id: &str, ctrl: TransferControl) -> bool {
        if ctrl == TransferControl::Stopped {
            if let Some(tx) = self.active_controls.write().remove(transfer_id) {
                let _ = tx.send(TransferControl::Stopped);
                true
            } else {
                false
            }
        } else if let Some(tx) = self.active_controls.read().get(transfer_id) {
            let _ = tx.send(ctrl);
            true
        } else {
            false
        }
    }

    pub fn find_lan_peer_by_id(&self, device_id: &str) -> Option<PeerDevice> {
        self.list_peers()
            .into_iter()
            .find(|p| p.device_id == device_id)
    }

    pub fn get_blocked_peers_vec(&self) -> Vec<String> {
        self.blocked_peers.read().iter().cloned().collect()
    }

    pub fn is_blocked_by_peer(&self, peer_blocked: &HashSet<String>) -> bool {
        if peer_blocked.is_empty() {
            return false;
        }
        let prof = self.profile.read();
        if peer_blocked.contains(&prof.device_id) {
            return true;
        }
        let my_key = format!(
            "{}::{}",
            prof.device_name.trim().to_lowercase(),
            prof.os.trim().to_lowercase()
        );
        peer_blocked.contains(&my_key)
    }

    /// Compute deterministic LAN passphrase auth token (Option B Security #2):
    /// Prevents strangers on shared public Wi-Fi from pushing files/clipboard to port 53319 without knowing the passphrase!
    pub fn expected_lan_auth_token(&self) -> String {
        let pass = self.settings_state.get().saved_room_passphrase;
        compute_lan_auth_token(&pass)
    }

    /// Purge LAN peer cache immediately whenever passphrase changes so devices from old rooms never linger! (v0.43.0 Item #14)
    pub fn purge_peers_on_passphrase_change(&self) {
        self.peers.write().clear();
        let _ = self
            .app_handle
            .emit("p2p://peers-updated", Vec::<PeerDevice>::new());
    }

    /// Strict ironclad receiver-side privacy guard (v0.38.0 Option B Security #1 — First-Contact Allowlist!):
    /// 1. Always rejects any explicitly unchecked/blocked device.
    /// 2. Rejects any brand-new unknown device that has NOT been explicitly trusted/checked by the user!
    pub fn is_sender_allowed(&self, sender_id: &str, sender_name: &str) -> bool {
        let sid = sender_id.trim();
        let blocked = self.blocked_peers.read();
        if !sid.is_empty() && blocked.contains(sid) {
            return false;
        }
        let name_prefix = format!("{}::", sender_name.trim().to_lowercase());
        if !sender_name.trim().is_empty()
            && blocked.iter().any(|k| k.starts_with(&name_prefix))
        {
            return false;
        }
        drop(blocked);

        // Mobile Web Portal (opened deliberately on LAN with optional PIN) uses empty/portal sender_id
        if sid.is_empty() || sid == "mobile-web-portal" {
            return true;
        }

        // First-contact opt-in allowlist: once trusted peer state is initialized (from disk or UI),
        // unknown new devices MUST be explicitly checked once before they can push files or overwrite clipboard!
        if self
            .sync_peers_initialized
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            let selected = self.selected_sync_peers.read();
            return selected.contains(sid);
        }
        true
    }

    pub fn list_peers(&self) -> Vec<PeerDevice> {
        let now = Instant::now();
        let mut peers = self.peers.write();
        // 25s LAN peer liveness window (8 missed 3s UDP beacons) -> fast real-time offline detection!
        peers.retain(|_, p| p.manual || now.duration_since(p.last_seen) < Duration::from_secs(25));

        // Strictly deduplicate same-name+OS devices, keeping only the freshest entry;
        // ALWAYS keep peers visible with `peer_checked_me` flag so mutual consent is never deadlocked!
        let mut dedup: HashMap<String, PeerDevice> = HashMap::new();
        for p in peers.values() {
            let peer_checked_me = !self.is_blocked_by_peer(&p.blocked_peers);
            let key = format!(
                "{}::{}",
                p.device_name.trim().to_lowercase(),
                p.os.trim().to_lowercase()
            );
            let candidate = PeerDevice {
                device_id: p.device_id.clone(),
                device_name: p.device_name.clone(),
                os: p.os.clone(),
                ip: p.ip.clone(),
                http_port: p.http_port,
                pin_required: p.pin_required,
                last_seen_secs: now.duration_since(p.last_seen).as_secs(),
                manual: p.manual,
                peer_checked_me,
            };
            match dedup.get(&key) {
                Some(existing) if existing.last_seen_secs <= candidate.last_seen_secs => {}
                _ => {
                    dedup.insert(key, candidate);
                }
            }
        }
        let mut list: Vec<PeerDevice> = dedup.into_values().collect();
        list.sort_by(|a, b| a.device_name.cmp(&b.device_name));
        list
    }

    pub fn push_history_pub(&self, record: TransferRecord) {
        self.push_history(record);
    }

    /// Merges multiple files sent in the same batch into ONE single TransferRecord!
    pub fn push_or_merge_file_history(
        &self,
        batch_id: Option<String>,
        batch_total: Option<u32>,
        direction: &str,
        peer_name: &str,
        file_name: &str,
        saved_path: String,
        size_bytes: u64,
    ) {
        let (emitted, snapshot) = {
            let mut hist = self.history.write();
            let rec = if let Some(ref bid) = batch_id {
                if let Some(existing) = hist
                    .iter_mut()
                    .find(|r| r.batch_id.as_deref() == Some(bid.as_str()) && r.direction == direction)
                {
                    if !existing.file_paths.contains(&saved_path) {
                        existing.file_paths.push(saved_path.clone());
                    }
                    existing.size_bytes += size_bytes;
                    let count = existing.file_paths.len();
                    let names: Vec<String> = existing
                        .file_paths
                        .iter()
                        .take(3)
                        .filter_map(|p| {
                            Path::new(p)
                                .file_name()
                                .and_then(|s| s.to_str())
                                .map(|s| s.to_string())
                        })
                        .collect();
                    existing.summary = if count > 3 {
                        format!("{} 个文件: {} ...", count, names.join(", "))
                    } else {
                        format!("{} 个文件: {}", count, names.join(", "))
                    };
                    existing.clone()
                } else {
                    let rec = TransferRecord {
                        id: uuid::Uuid::new_v4().to_string(),
                        timestamp: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
                        direction: direction.to_string(),
                        peer_name: peer_name.to_string(),
                        kind: "file".to_string(),
                        summary: file_name.to_string(),
                        text_content: None,
                        image_base64: None,
                        file_path: Some(saved_path.clone()),
                        file_paths: vec![saved_path],
                        batch_id,
                        size_bytes,
                    };
                    hist.insert(0, rec.clone());
                    if hist.len() > 1000 {
                        hist.truncate(1000);
                    }
                    rec
                }
            } else {
                let rec = TransferRecord {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
                    direction: direction.to_string(),
                    peer_name: peer_name.to_string(),
                    kind: "file".to_string(),
                    summary: file_name.to_string(),
                    text_content: None,
                    image_base64: None,
                    file_path: Some(saved_path.clone()),
                    file_paths: vec![saved_path],
                    batch_id: None,
                    size_bytes,
                };
                hist.insert(0, rec.clone());
                if hist.len() > 1000 {
                    hist.truncate(1000);
                }
                rec
            };
            (rec, hist.clone())
        };
        crate::storage::save_transfer_history_disk(&self.app_handle, snapshot);
        let _ = self.app_handle.emit("p2p://transfer", &emitted);
        // Enqueue non-blocking OS system notification if enabled in Settings (v0.49.0 Item #2: dynamic brand + exact batch completion!)
        let cfg_now = self.settings_state.get();
        if cfg_now.enable_system_notifications {
            let is_en = cfg_now.language.eq_ignore_ascii_case("en");
            let (_, brand_zh, brand_en) = current_app_notify_identity();
            let title = if is_en {
                if direction == "incoming" {
                    format!("{} · File Received", brand_en)
                } else {
                    format!("{} · File Sent", brand_en)
                }
            } else if direction == "incoming" {
                format!("{} · 文件接收完成", brand_zh)
            } else {
                format!("{} · 文件发送完成", brand_zh)
            };
            let body = if is_en {
                if direction == "incoming" {
                    format!("Received from {}: {}", peer_name, emitted.summary)
                } else {
                    format!("Sent to {}: {}", peer_name, emitted.summary)
                }
            } else if direction == "incoming" {
                format!("已收到来自「{}」的文件：{}", peer_name, emitted.summary)
            } else {
                format!("已发送至「{}」：{}", peer_name, emitted.summary)
            };

            if let Some(ref bid) = emitted.batch_id {
                let expected_total = batch_total.unwrap_or(0);
                let current_count = emitted.file_paths.len() as u32;
                let reached_total = expected_total > 0 && current_count >= expected_total;

                static BATCH_NOTIFY_SEQ: std::sync::OnceLock<
                    parking_lot::Mutex<HashMap<String, (u64, String, String)>>,
                > = std::sync::OnceLock::new();
                let map = BATCH_NOTIFY_SEQ.get_or_init(|| parking_lot::Mutex::new(HashMap::new()));
                let key = format!("{}::{}", direction, bid);

                if reached_total {
                    // All files in this batch are confirmed complete -> fire ONE clean notification immediately!
                    map.lock().remove(&key);
                    enqueue_system_notification(title, body);
                } else {
                    // Still mid-batch: wait up to 18s (for slow cross-network subfiles) instead of 1.6s so we NEVER spam mid-batch!
                    let wait_ms = if expected_total > 1 { 18000 } else { 1600 };
                    let next_seq = {
                        let mut g = map.lock();
                        let seq = g.get(&key).map(|(s, _, _)| s + 1).unwrap_or(1);
                        g.insert(key.clone(), (seq, title, body));
                        seq
                    };
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(wait_ms)).await;
                        if let Some(m) = BATCH_NOTIFY_SEQ.get() {
                            let maybe_fire = {
                                let mut g = m.lock();
                                if g.get(&key).map(|(s, _, _)| *s == next_seq).unwrap_or(false) {
                                    g.remove(&key).map(|(_, t, b)| (t, b))
                                } else {
                                    None
                                }
                            };
                            if let Some((t, b)) = maybe_fire {
                                enqueue_system_notification(t, b);
                            }
                        }
                    });
                }
            } else {
                enqueue_system_notification(title, body);
            }
        }
    }

    fn push_history(&self, record: TransferRecord) {
        let snapshot = {
            let mut hist = self.history.write();
            hist.insert(0, record.clone());
            if hist.len() > 1000 {
                hist.truncate(1000);
            }
            hist.clone()
        };
        crate::storage::save_transfer_history_disk(&self.app_handle, snapshot);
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
        .route("/api/v1/lan-pull/:id", get(handle_lan_pull))
        .route("/api/v1/lan-pull-done/:id", post(handle_lan_pull_done))
        .route("/api/v1/cancel/:id", post(handle_remote_cancel))
        .route("/api/v1/control/:id", post(handle_remote_control))
        .route("/api/v1/transfer-progress/:id", get(handle_transfer_progress))
        .route("/api/v1/resume-offset/:key", get(handle_resume_offset))
        .route("/api/v1/preflight-dest", post(handle_preflight_dest))
        .route("/api/v1/verify-batch", post(handle_verify_batch))
        .route(
            "/api/v1/clipboard/clear",
            post(handle_clipboard_clear),
        )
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

async fn handle_transfer_progress(
    State(state): State<Arc<P2pState>>,
    AxumPath(transfer_id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let entry = state.incoming_progress.read().get(&transfer_id).cloned();
    match entry {
        Some(p) => Ok(Json(serde_json::json!({
            "written": p.written,
            "total": p.total,
            "speed_bps": p.speed_bps,
            "done": p.done
        }))),
        None => Err(StatusCode::NOT_FOUND),
    }
}

fn lan_resume_part_path(app_handle: &AppHandle, resume_key: &str) -> PathBuf {
    let safe_key: String = resume_key
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(48)
        .collect();
    let dir = app_handle
        .path()
        .app_cache_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("cineecatch_cache"))
        .join("lan_resume");
    let _ = std::fs::create_dir_all(&dir);
    dir.join(format!("part_{}.bin", safe_key))
}

async fn handle_resume_offset(
    State(state): State<Arc<P2pState>>,
    AxumPath(resume_key): AxumPath<String>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, StatusCode> {
    if verify_lan_passphrase_auth(&state, &headers, "").is_err() {
        return Err(StatusCode::FORBIDDEN);
    }
    let part = lan_resume_part_path(&state.app_handle, &resume_key);
    let offset = tokio::fs::metadata(&part)
        .await
        .map(|m| m.len())
        .unwrap_or(0);
    Ok(Json(serde_json::json!({ "offset": offset })))
}

#[derive(Debug, Clone, Deserialize)]
struct ClipboardClearRequest {
    #[serde(default)]
    sender_id: String,
    #[serde(default)]
    sender_name: String,
}

async fn handle_clipboard_clear(
    State(state): State<Arc<P2pState>>,
    headers: HeaderMap,
    Json(req): Json<ClipboardClearRequest>,
) -> StatusCode {
    if verify_lan_passphrase_auth(&state, &headers, &req.sender_id).is_err() {
        return StatusCode::FORBIDDEN;
    }
    if !state.is_sender_allowed(&req.sender_id, &req.sender_name) {
        return StatusCode::FORBIDDEN;
    }
    clear_local_clipboard_internal(&state);
    crate::logger::log_info(
        "clipboard",
        crate::logger::bi(
            format!("已同步清空本机剪贴板（由「{}」发起清空所有）", req.sender_name),
            format!("Cleared local clipboard (triggered by '{}')", req.sender_name),
        ),
    );
    StatusCode::OK
}

/// Core batch manifest verifier comparing expected file count, names/rel_paths, and exact byte sizes
/// against Receiver's committed files (tolerant of duplicate-filename suffixes like `_1` when on disk).
pub fn verify_batch_manifest_core(
    committed: &[CommittedBatchFile],
    expected: &[BatchVerifyItem],
) -> BatchVerifyResult {
    let mut used = vec![false; committed.len()];
    let mut missing_indices = Vec::new();
    let mut mismatched_indices = Vec::new();
    let mut verified_count = 0usize;

    let norm_name = |s: &str| sanitize_filename(s).to_ascii_lowercase();
    let norm_rel = |r: Option<&str>| {
        r.map(|s| s.replace('\\', "/").trim_matches('/').to_ascii_lowercase())
            .filter(|s| !s.is_empty())
    };
    let stem_and_ext = |fname: &str| -> (String, String) {
        let p = Path::new(fname);
        let stem = p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(fname)
            .to_ascii_lowercase();
        let ext = p
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        (stem, ext)
    };
    let name_matches = |exp_name: &str, got_name: &str| -> bool {
        let en = norm_name(exp_name);
        let gn = norm_name(got_name);
        if en == gn {
            return true;
        }
        let (es, ee) = stem_and_ext(&en);
        let (gs, ge) = stem_and_ext(&gn);
        ee == ge && gs.starts_with(&format!("{}_", es))
    };

    for (idx, exp) in expected.iter().enumerate() {
        let exp_rel = norm_rel(exp.rel_path.as_deref());
        // Pass 1: exact name/rel + exact byte size match
        let exact_match = committed.iter().enumerate().position(|(ci, c)| {
            if used[ci] {
                return false;
            }
            if c.size_bytes != exp.size_bytes {
                return false;
            }
            let rel_ok = match (&exp_rel, norm_rel(c.rel_path.as_deref())) {
                (Some(er), Some(cr)) => er == &cr,
                (None, _) => true,
                _ => false,
            };
            rel_ok && name_matches(&exp.file_name, &c.file_name)
        });
        if let Some(ci) = exact_match {
            used[ci] = true;
            verified_count += 1;
            continue;
        }

        // Pass 2: name matches but byte size mismatched!
        let size_mismatch = committed.iter().enumerate().position(|(ci, c)| {
            if used[ci] {
                return false;
            }
            name_matches(&exp.file_name, &c.file_name)
        });
        if let Some(ci) = size_mismatch {
            used[ci] = true;
            mismatched_indices.push(idx);
        } else {
            missing_indices.push(idx);
        }
    }

    let ok = missing_indices.is_empty() && mismatched_indices.is_empty();
    BatchVerifyResult {
        supported: true,
        ok,
        expected_count: expected.len(),
        verified_count,
        missing_indices,
        mismatched_indices,
    }
}

/// Pre-transfer destination directory write-permission & FAT32 preflight check (v0.43.0 Item #1):
/// Runs BEFORE transferring a single byte so permission/disk/FAT32 errors abort in milliseconds!
pub async fn preflight_incoming_dest_dir(
    app_handle: &AppHandle,
    default_save_dir: &str,
    target_dir: Option<&str>,
    total_bytes: u64,
) -> Result<(PathBuf, Option<String>), String> {
    let (dest_dir, notice) =
        resolve_incoming_dest_dir_with_notice(app_handle, default_save_dir, target_dir).await;

    if total_bytes > 0 {
        check_dest_fat32_limit(&dest_dir, total_bytes)?;
    }

    let is_downloads = target_dir
        .map(|s| s == "__DOWNLOADS__" || s.eq_ignore_ascii_case("Downloads"))
        .unwrap_or(false);

    #[cfg(target_os = "ios")]
    {
        let bookmarks = load_ios_bookmarks(app_handle);
        let dest_str = dest_dir.to_string_lossy();
        let norm_dest = dest_str.strip_prefix("/private").unwrap_or(&dest_str).trim_end_matches('/');
        let bm_keys: &[&str] = if is_downloads {
            &["icloud_downloads"]
        } else {
            &["save_dir", "icloud_documents"]
        };
        for &bm_key in bm_keys {
            if let Some((bp, b64)) = bookmarks.get(bm_key) {
                let nb = bp.strip_prefix("/private").unwrap_or(bp).trim_end_matches('/');
                if !nb.is_empty() && (norm_dest == nb || norm_dest.starts_with(&format!("{}/", nb))) {
                    let ah = app_handle.clone();
                    let bp_c = bp.clone();
                    let b64_c = b64.clone();
                    let probe_dest = dest_dir.join(format!("cc_probe_{}.tmp", uuid::Uuid::new_v4().simple()));
                    let ok_opt = tokio::task::spawn_blocking(move || {
                        with_ios_bookmark_dest(&ah, bm_key, &bp_c, &b64_c, &probe_dest, |live_p| {
                            std::fs::write(live_p, b"ok").map_err(|e| e.to_string())?;
                            let _ = std::fs::remove_file(live_p);
                            Ok(())
                        })
                    })
                    .await
                    .unwrap_or(None);
                    if ok_opt.is_some() {
                        return Ok((dest_dir, notice));
                    }
                    // If iCloud Downloads or Documents bookmark expired, fall back safely to visible sandbox folder
                    if bm_key == "icloud_downloads" {
                        let fb = app_handle
                            .path()
                            .document_dir()
                            .map(|d| d.join("Downloads"))
                            .unwrap_or_else(|_| resolve_default_save_dir(app_handle));
                        if tokio::fs::create_dir_all(&fb).await.is_ok() {
                            return Ok((fb, notice));
                        }
                    } else if bm_key == "icloud_documents" {
                        let fb = resolve_default_save_dir(app_handle);
                        if tokio::fs::create_dir_all(&fb).await.is_ok() {
                            return Ok((fb, notice));
                        }
                    }
                }
            }
        }
    }
    #[cfg(not(target_os = "ios"))]
    let _ = is_downloads;

    if let Err(e) = tokio::fs::create_dir_all(&dest_dir).await {
        return Err(crate::logger::bi(
            format!(
                "接收端目标目录「{}」无法创建或无写入权限（{}），请检查权限或更换保存目录",
                dest_dir.display(),
                e
            ),
            format!(
                "Receiver destination folder '{}' cannot be created or is not writable ({})",
                dest_dir.display(),
                e
            ),
        ));
    }
    let probe_path = dest_dir.join(format!(".cc_preflight_{}", uuid::Uuid::new_v4().simple()));
    match tokio::fs::write(&probe_path, b"ok").await {
        Ok(()) => {
            let _ = tokio::fs::remove_file(&probe_path).await;
            Ok((dest_dir, notice))
        }
        Err(e) => Err(crate::logger::bi(
            format!(
                "接收端目标目录「{}」无写入权限或磁盘空间不足（{}），已提前取消传输",
                dest_dir.display(),
                e
            ),
            format!(
                "Receiver destination folder '{}' lacks write permission or disk space ({}); transfer aborted early",
                dest_dir.display(),
                e
            ),
        )),
    }
}

async fn handle_preflight_dest(
    State(state): State<Arc<P2pState>>,
    headers: HeaderMap,
    Json(req): Json<PreflightDestRequest>,
) -> Result<Json<PreflightDestResponse>, (StatusCode, String)> {
    let sender_id = headers
        .get("x-sender-id")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let sender_name = headers
        .get("x-sender-name")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| urlencoding::decode(s).ok().map(|d| d.into_owned()))
        .unwrap_or_default();
    verify_lan_passphrase_auth(&state, &headers, sender_id)?;
    if !state.is_sender_allowed(sender_id, &sender_name) {
        return Ok(Json(PreflightDestResponse {
            ok: false,
            error: Some(
                "对方尚未勾选信任本设备，已拒绝接收（请在对方设备列表中勾选确认）".to_string(),
            ),
            notice: None,
        }));
    }
    let save_dir_str = state.profile.read().save_dir.clone();
    match preflight_incoming_dest_dir(
        &state.app_handle,
        &save_dir_str,
        req.target_dir.as_deref(),
        req.total_bytes,
    )
    .await
    {
        Ok((_, notice)) => Ok(Json(PreflightDestResponse {
            ok: true,
            error: None,
            notice,
        })),
        Err(e) => Ok(Json(PreflightDestResponse {
            ok: false,
            error: Some(e),
            notice: None,
        })),
    }
}

async fn handle_verify_batch(
    State(state): State<Arc<P2pState>>,
    headers: HeaderMap,
    Json(req): Json<BatchVerifyRequest>,
) -> Result<Json<BatchVerifyResult>, (StatusCode, String)> {
    verify_lan_passphrase_auth(&state, &headers, "")?;
    let res = state.verify_batch_manifest(&req.batch_id, &req.expected_files);
    if res.ok {
        crate::logger::log_info(
            "transfer",
            crate::logger::bi(
                format!(
                    "局域网批次校验通过：批次 {} 共 {}/{} 个文件数量、名称与大小一致",
                    req.batch_id, res.verified_count, res.expected_count
                ),
                format!(
                    "LAN batch manifest verified: batch {} ({}/{} files matched count, names & sizes)",
                    req.batch_id, res.verified_count, res.expected_count
                ),
            ),
        );
    } else {
        crate::logger::log_warn(
            "transfer",
            crate::logger::bi(
                format!(
                    "局域网批次校验发现差异：批次 {} 缺失 {:?}、大小不符 {:?}",
                    req.batch_id, res.missing_indices, res.mismatched_indices
                ),
                format!(
                    "LAN batch manifest mismatch: batch {} missing {:?}, mismatched {:?}",
                    req.batch_id, res.missing_indices, res.mismatched_indices
                ),
            ),
        );
    }
    Ok(Json(res))
}

/// Reverse LAN Pull streaming endpoint (v0.28.0):
/// Allows a receiver behind an inbound firewall (e.g. Win10) to pull the file outbound from sender at full LAN Gigabit speed!
async fn handle_lan_pull(
    State(state): State<Arc<P2pState>>,
    AxumPath(transfer_id): AxumPath<String>,
    headers: HeaderMap,
) -> Result<Response, StatusCode> {
    let token_hdr = headers
        .get("x-pull-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let recv_id_hdr = headers
        .get("x-receiver-id")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    let source = {
        let map = state.lan_pulls.read();
        let Some(entry) = map.get(&transfer_id) else {
            return Err(StatusCode::NOT_FOUND);
        };
        if entry.token != token_hdr {
            return Err(StatusCode::FORBIDDEN);
        }
        if let Some(ref exp) = entry.expected_receiver_id {
            if !exp.is_empty() && recv_id_hdr != exp {
                return Err(StatusCode::FORBIDDEN);
            }
        }
        entry.source.clone()
    };

    match source {
        LanPullSource::File { path, total_bytes } => {
            // True zero-RAM-bloat streaming from disk (supports unlimited multi-GB files on LAN at 50-100 MB/s!)
            let file = tokio::fs::File::open(&path)
                .await
                .map_err(|_| StatusCode::NOT_FOUND)?;
            let stream = tokio_util::io::ReaderStream::with_capacity(file, 1024 * 1024);
            Response::builder()
                .status(StatusCode::OK)
                .header(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("application/octet-stream"),
                )
                .header(
                    header::CONTENT_LENGTH,
                    HeaderValue::from_str(&total_bytes.to_string())
                        .unwrap_or_else(|_| HeaderValue::from_static("0")),
                )
                .body(Body::from_stream(stream))
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
        }
        LanPullSource::Memory(data_arc) => {
            let total_len = data_arc.len();
            let shared_bytes = bytes::Bytes::from((*data_arc).clone());
            let stream = futures_util::stream::unfold(0usize, move |offset| {
                let buf = shared_bytes.clone();
                async move {
                    if offset >= buf.len() {
                        return None;
                    }
                    let end = (offset + 1024 * 1024).min(buf.len());
                    let chunk = buf.slice(offset..end);
                    Some((Ok::<bytes::Bytes, std::io::Error>(chunk), end))
                }
            });
            Response::builder()
                .status(StatusCode::OK)
                .header(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("application/octet-stream"),
                )
                .header(
                    header::CONTENT_LENGTH,
                    HeaderValue::from_str(&total_len.to_string())
                        .unwrap_or_else(|_| HeaderValue::from_static("0")),
                )
                .body(Body::from_stream(stream))
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
        }
    }
}

/// Direct LAN completion callback for Reverse LAN Pull (v0.34.0):
/// Delivers receiver-verified SHA-256 + disk-save `done: true` in ~1ms over direct LAN TCP
/// so transfers NEVER stall at 99.5% even if public MQTT drops QoS-0 packets or reconnects!
async fn handle_lan_pull_done(
    State(state): State<Arc<P2pState>>,
    AxumPath(transfer_id): AxumPath<String>,
    headers: HeaderMap,
    Json(payload): Json<LanPullDoneNotice>,
) -> StatusCode {
    let token_hdr = headers
        .get("x-pull-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let tx_opt = {
        let map = state.lan_pulls.read();
        let Some(entry) = map.get(&transfer_id) else {
            return StatusCode::NOT_FOUND;
        };
        if entry.token != token_hdr {
            return StatusCode::FORBIDDEN;
        }
        entry.done_tx.clone()
    };
    if let Some(tx) = tx_opt {
        let _ = tx.send(payload);
    }
    StatusCode::OK
}

/// Deterministic LAN passphrase auth token (32 hex chars of SHA-256)
pub fn compute_lan_auth_token(passphrase: &str) -> String {
    let trimmed = passphrase.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut h = Sha256::new();
    h.update(b"CineeCatch-LAN-AUTH-v1|");
    h.update(trimmed.as_bytes());
    hex::encode(h.finalize())[..32].to_string()
}

fn trusted_peers_store_path(app_handle: &AppHandle) -> PathBuf {
    let dir = app_handle
        .path()
        .app_config_dir()
        .or_else(|_| app_handle.path().app_data_dir())
        .unwrap_or_else(|_| std::env::temp_dir().join("cineecatch_cfg"));
    let _ = std::fs::create_dir_all(&dir);
    dir.join("trusted_peers_v1.json")
}

fn load_trusted_peers_disk(app_handle: &AppHandle) -> (HashSet<String>, bool) {
    let path = trusted_peers_store_path(app_handle);
    if !path.exists() {
        return (HashSet::new(), false);
    }
    let set = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
        .map(|v| v.into_iter().collect())
        .unwrap_or_default();
    (set, true)
}

fn save_trusted_peers_disk(app_handle: &AppHandle, ids: Vec<String>) {
    let path = trusted_peers_store_path(app_handle);
    if let Ok(json) = serde_json::to_string_pretty(&ids) {
        let _ = std::fs::write(&path, json);
    }
}

/// Verify LAN passphrase token (`x-cinee-auth`) to stop public Wi-Fi strangers from pushing to port 53319.
/// - If `x-cinee-auth` is present and wrong -> ALWAYS 403 Forbidden.
/// - If `x-cinee-auth` is absent -> rejected for any non-trusted stranger; gracefully tolerated ONLY for
///   an already explicitly user-checked legacy peer (pre-v0.38 during rolling upgrade) or LAN web portal.
fn verify_lan_passphrase_auth(
    state: &P2pState,
    headers: &HeaderMap,
    sender_id: &str,
) -> Result<(), (StatusCode, String)> {
    let expected = state.expected_lan_auth_token();
    if expected.is_empty() {
        return Ok(());
    }
    let provided = headers
        .get("x-cinee-auth")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim();
    if !provided.is_empty() {
        if provided == expected {
            return Ok(());
        }
        return Err((
            StatusCode::FORBIDDEN,
            "配对口令不匹配，已拒绝局域网传输（公共 Wi-Fi 安全保护）".to_string(),
        ));
    }
    let sid = sender_id.trim();
    if sid.is_empty() || sid == "mobile-web-portal" {
        return Ok(());
    }
    if state.selected_sync_peers.read().contains(sid) {
        return Ok(());
    }
    Err((
        StatusCode::FORBIDDEN,
        "局域网口令校验未通过（缺少配对口令凭证或未信任该设备）".to_string(),
    ))
}

/// Bidirectional LAN remote cancel endpoint (v0.32.0):
/// Allows either peer to immediately stop an active LAN transfer & clear progress bars on both ends.
async fn handle_remote_cancel(
    State(state): State<Arc<P2pState>>,
    AxumPath(transfer_id): AxumPath<String>,
    headers: HeaderMap,
) -> StatusCode {
    if verify_lan_passphrase_auth(&state, &headers, "").is_err() {
        return StatusCode::FORBIDDEN;
    }
    state.set_control(&transfer_id, TransferControl::Stopped);
    state.remove_lan_pull(&transfer_id);
    state.active_lan_remotes.write().remove(&transfer_id);
    state.incoming_progress.write().remove(&transfer_id);
    let _ = state.app_handle.emit(
        "p2p://progress",
        TransferProgressPayload {
            transfer_id,
            file_name: String::new(),
            direction: "incoming".to_string(),
            transferred_bytes: 0,
            total_bytes: 0,
            percent: 0.0,
            speed_bps: 0,
            status: "cancelled".to_string(),
            batch_id: None,
            batch_index: None,
            batch_total: None,
            channel_label: Some("局域网直连".to_string()),
            status_detail: None,
        },
    );
    StatusCode::OK
}

/// Bidirectional LAN remote Pause / Resume / Stop sync endpoint (v0.37.0 Item #9)
async fn handle_remote_control(
    State(state): State<Arc<P2pState>>,
    AxumPath(transfer_id): AxumPath<String>,
    headers: HeaderMap,
    Json(req): Json<RemoteControlRequest>,
) -> StatusCode {
    if verify_lan_passphrase_auth(&state, &headers, "").is_err() {
        return StatusCode::FORBIDDEN;
    }
    match req.action.as_str() {
        "pause" => {
            state.set_control(&transfer_id, TransferControl::Paused);
            if let Some(p) = state.incoming_progress.read().get(&transfer_id).cloned() {
                let pct = if p.total > 0 {
                    (p.written as f32 / p.total as f32 * 99.0).min(99.0)
                } else {
                    0.0
                };
                let _ = state.app_handle.emit(
                    "p2p://progress",
                    TransferProgressPayload {
                        transfer_id,
                        file_name: p.file_name,
                        direction: "incoming".to_string(),
                        transferred_bytes: p.written,
                        total_bytes: p.total,
                        percent: pct,
                        speed_bps: 0,
                        status: "paused".to_string(),
                        batch_id: req.batch_id.or(p.batch_id),
                        batch_index: p.batch_index,
                        batch_total: p.batch_total,
                        channel_label: Some("局域网直连".to_string()),
                        status_detail: Some("对方已暂停传输".to_string()),
                    },
                );
            }
        }
        "resume" => {
            state.set_control(&transfer_id, TransferControl::Running);
            if let Some(p) = state.incoming_progress.read().get(&transfer_id).cloned() {
                let pct = if p.total > 0 {
                    (p.written as f32 / p.total as f32 * 99.0).min(99.0)
                } else {
                    0.0
                };
                let _ = state.app_handle.emit(
                    "p2p://progress",
                    TransferProgressPayload {
                        transfer_id,
                        file_name: p.file_name,
                        direction: "incoming".to_string(),
                        transferred_bytes: p.written,
                        total_bytes: p.total,
                        percent: pct,
                        speed_bps: p.speed_bps,
                        status: "transferring".to_string(),
                        batch_id: req.batch_id.or(p.batch_id),
                        batch_index: p.batch_index,
                        batch_total: p.batch_total,
                        channel_label: Some("局域网直连".to_string()),
                        status_detail: None,
                    },
                );
            }
        }
        "preempt_pause" => {
            // Preserve partial LAN resume file on disk so resuming later continues seamlessly from breakpoint! (v0.45.0 Item #10)
            state.preempted_lan_ids.write().insert(transfer_id.clone());
            state.set_control(&transfer_id, TransferControl::Stopped);
            state.remove_lan_pull(&transfer_id);
            state.active_lan_remotes.write().remove(&transfer_id);
            state.incoming_progress.write().remove(&transfer_id);
            let _ = state.app_handle.emit(
                "p2p://progress",
                TransferProgressPayload {
                    transfer_id,
                    file_name: String::new(),
                    direction: "incoming".to_string(),
                    transferred_bytes: 0,
                    total_bytes: 0,
                    percent: 0.0,
                    speed_bps: 0,
                    status: "cancelled".to_string(),
                    batch_id: req.batch_id,
                    batch_index: None,
                    batch_total: None,
                    channel_label: Some("局域网直连".to_string()),
                    status_detail: None,
                },
            );
        }
        _ => {
            state.set_control(&transfer_id, TransferControl::Stopped);
            state.remove_lan_pull(&transfer_id);
            state.active_lan_remotes.write().remove(&transfer_id);
            state.incoming_progress.write().remove(&transfer_id);
            let _ = state.app_handle.emit(
                "p2p://progress",
                TransferProgressPayload {
                    transfer_id,
                    file_name: String::new(),
                    direction: "incoming".to_string(),
                    transferred_bytes: 0,
                    total_bytes: 0,
                    percent: 0.0,
                    speed_bps: 0,
                    status: "cancelled".to_string(),
                    batch_id: req.batch_id.clone(),
                    batch_index: None,
                    batch_total: None,
                    channel_label: Some("局域网直连".to_string()),
                    status_detail: None,
                },
            );
            if let Some(bid) = req.batch_id {
                let _ = state.app_handle.emit("p2p://batch-cancelled", bid);
            }
        }
    }
    StatusCode::OK
}

fn spawn_notify_lan_remote_control(
    p2p: &Arc<P2pState>,
    transfer_id: &str,
    action: &str,
    batch_id: Option<String>,
) {
    let remote = p2p.active_lan_remotes.read().get(transfer_id).cloned();
    if let Some((ip, port, stored_bid)) = remote {
        let tid = transfer_id.to_string();
        let act = action.to_string();
        let bid = batch_id.or(stored_bid);
        let auth_tok = p2p.expected_lan_auth_token();
        tauri::async_runtime::spawn(async move {
            let url = format!("http://{}:{}/api/v1/control/{}", ip, port, tid);
            let mut req = shared_lan_http_client()
                .post(&url)
                .timeout(Duration::from_millis(1200));
            if !auth_tok.is_empty() {
                req = req.header("x-cinee-auth", auth_tok);
            }
            let _ = req
                .json(&RemoteControlRequest {
                    action: act,
                    batch_id: bid,
                })
                .send()
                .await;
        });
    }
}

async fn handle_info(State(state): State<Arc<P2pState>>) -> Json<InfoResponse> {
    let prof = state.profile.read().clone();
    let auth_hash = state.expected_lan_auth_token();
    Json(InfoResponse {
        magic: MAGIC_HEADER.to_string(),
        device_id: prof.device_id,
        device_name: prof.device_name,
        os: prof.os,
        http_port: prof.http_port,
        pin_required: !prof.pin_code.is_empty(),
        auth_hash,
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
    verify_lan_passphrase_auth(&state, &headers, &payload.sender_id)?;

    if !state.is_sender_allowed(&payload.sender_id, &payload.sender_name) {
        return Err((
            StatusCode::FORBIDDEN,
            "对方尚未勾选信任本设备，已拒绝接收（请在对方设备列表中勾选确认）".to_string(),
        ));
    }

    let now_str = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();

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
                    file_paths: Vec::new(),
                    batch_id: None,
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
                    file_paths: Vec::new(),
                    batch_id: None,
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

/// Resolve an incoming transfer's destination directory, returning `(resolved_path, fallback_notice)`:
/// - If `target_dir` is specified, try to use/create it and verify writability.
/// - On ANY error (invalid path, missing drive, permission denied, etc.), emit a friendly
///   `p2p://notice` toast on the receiver AND return `Some(msg)` so the sender can also pop a toast!
/// Cross-OS safe destination path builder with automatic folder preservation, illegal-char sanitization,
/// Windows reserved-name guard, and long-path/filename truncation + user remediation notice! (Item #7)
pub fn build_cross_os_dest_path(
    base_dir: &Path,
    file_name: &str,
    rel_path: Option<&str>,
) -> (PathBuf, Option<String>) {
    fn clean_segment(seg: &str, is_file: bool) -> (String, bool) {
        let mut changed = false;
        let mut out = String::with_capacity(seg.len());
        for ch in seg.chars() {
            if matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || (ch as u32) < 32 {
                out.push('_');
                changed = true;
            } else {
                out.push(ch);
            }
        }
        let trimmed = out.trim().trim_end_matches('.').trim().to_string();
        if trimmed != out {
            changed = true;
        }
        let mut s = if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
            changed = true;
            if is_file { "file.bin".to_string() } else { "folder".to_string() }
        } else {
            trimmed
        };
        // Guard Windows reserved device names (CON, PRN, AUX, NUL, COM1-9, LPT1-9)
        let stem_upper = s.split('.').next().unwrap_or("").to_ascii_uppercase();
        if matches!(
            stem_upper.as_str(),
            "CON" | "PRN" | "AUX" | "NUL"
                | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9"
                | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9"
        ) {
            s = format!("_{}", s);
            changed = true;
        }
        // Truncate overly long segment (> 110 chars) preserving extension + 6-char hash
        if s.chars().count() > 110 {
            let mut h = Sha256::new();
            h.update(seg.as_bytes());
            let hash6 = &hex::encode(h.finalize())[..6];
            if is_file {
                if let Some((stem, ext)) = s.rsplit_once('.') {
                    let ext_clean: String = ext.chars().take(16).collect();
                    let kept: String = stem.chars().take(80).collect();
                    s = format!("{}_{}.{}", kept, hash6, ext_clean);
                } else {
                    let kept: String = s.chars().take(96).collect();
                    s = format!("{}_{}", kept, hash6);
                }
            } else {
                let kept: String = s.chars().take(96).collect();
                s = format!("{}_{}", kept, hash6);
            }
            changed = true;
        }
        (s, changed)
    }

    let mut reasons: Vec<&'static str> = Vec::new();
    let mut target_dir = base_dir.to_path_buf();
    let mut final_file = sanitize_filename(file_name);

    if let Some(rp) = rel_path.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let parts: Vec<&str> = rp
            .split(|c| c == '/' || c == '\\')
            .filter(|s| !s.is_empty() && *s != "." && *s != "..")
            .collect();
        if !parts.is_empty() {
            for dir_seg in &parts[..parts.len().saturating_sub(1)] {
                let (clean_d, ch) = clean_segment(dir_seg, false);
                if ch && !reasons.contains(&"目录名含跨系统不兼容字符或过长") {
                    reasons.push("目录名含跨系统不兼容字符或过长");
                }
                target_dir.push(clean_d);
            }
            if let Some(last) = parts.last() {
                let (clean_f, ch) = clean_segment(last, true);
                if ch && !reasons.contains(&"文件名含跨系统不兼容字符或过长") {
                    reasons.push("文件名含跨系统不兼容字符或过长");
                }
                final_file = clean_f;
            }
        }
    } else {
        let (clean_f, ch) = clean_segment(&final_file, true);
        if ch {
            reasons.push("文件名含跨系统不兼容字符或过长");
        }
        final_file = clean_f;
    }

    // Windows MAX_PATH safety guard (flatten overly deep path > 225 chars into base_dir with hash)
    let candidate_len = target_dir.to_string_lossy().chars().count() + 1 + final_file.chars().count();
    let max_path_limit = if cfg!(target_os = "windows") { 225 } else { 900 };
    if candidate_len > max_path_limit {
        reasons.push("完整路径超出目标系统长度限制，已自动扁平化并截短重命名");
        let mut h = Sha256::new();
        h.update(target_dir.to_string_lossy().as_bytes());
        h.update(final_file.as_bytes());
        let hash6 = &hex::encode(h.finalize())[..6];
        let shortened = if let Some((stem, ext)) = final_file.rsplit_once('.') {
            let kept: String = stem.chars().take(48).collect();
            format!("{}_{}.{}", kept, hash6, ext.chars().take(12).collect::<String>())
        } else {
            format!("{}_{}", final_file.chars().take(56).collect::<String>(), hash6)
        };
        target_dir = base_dir.to_path_buf();
        final_file = shortened;
    }

    let _ = std::fs::create_dir_all(&target_dir);
    let dest = unique_dest_path(&target_dir, &final_file);
    let notice = if !reasons.is_empty() {
        Some(format!(
            "跨系统兼容处理（{}）：原文件「{}」已自动调整并保存为「{}」",
            reasons.join("、"),
            file_name,
            clean_display_path(&dest)
        ))
    } else {
        None
    };
    (dest, notice)
}

/// On iOS, when a file targets `Downloads` and direct iCloud Drive write is blocked by sandbox (sideloaded IPA),
/// present iOS UIDocumentPickerViewController (Export) so user can 1-tap place it directly in iCloud Drive -> Downloads! (Item #11)
#[cfg(target_os = "ios")]
pub fn ios_offer_icloud_downloads_export(app_handle: &AppHandle, file_path: &Path) {
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{class, msg_send};
    use std::ffi::CString;

    let Some(win) = app_handle.get_webview_window("main") else { return };
    let path_str = file_path.to_string_lossy().to_string();
    let _ = win.run_on_main_thread(move || unsafe {
        let Ok(cstr) = CString::new(path_str) else { return };
        let ns_path: *mut AnyObject =
            msg_send![class!(NSString), stringWithUTF8String: cstr.as_ptr()];
        let ns_url: *mut AnyObject =
            msg_send![class!(NSURL), fileURLWithPath: ns_path];
        if ns_url.is_null() {
            return;
        }
        let urls: *mut AnyObject = msg_send![class!(NSArray), arrayWithObject: ns_url];
        let picker_alloc: *mut AnyObject =
            msg_send![class!(UIDocumentPickerViewController), alloc];
        let picker: *mut AnyObject = msg_send![
            picker_alloc,
            initForExportingURLs: urls,
            asCopy: Bool::YES
        ];
        if picker.is_null() {
            return;
        }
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
    });
}

/// Persistent iOS Security-Scoped Folder Bookmarks store (`app_config_dir/ios_bookmarks.json`) (Items #2, #4, #6)
fn ios_bookmarks_file(app_handle: &AppHandle) -> PathBuf {
    let dir = app_handle
        .path()
        .app_config_dir()
        .or_else(|_| app_handle.path().app_data_dir())
        .unwrap_or_else(|_| std::env::temp_dir().join("cineecatch_cfg"));
    let _ = std::fs::create_dir_all(&dir);
    dir.join("ios_bookmarks.json")
}

fn load_ios_bookmarks(app_handle: &AppHandle) -> HashMap<String, (String, String)> {
    std::fs::read_to_string(ios_bookmarks_file(app_handle))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_ios_bookmark(app_handle: &AppHandle, purpose: &str, path: &str, b64: &str) {
    let mut map = load_ios_bookmarks(app_handle);
    map.insert(purpose.to_string(), (path.to_string(), b64.to_string()));
    if let Ok(json) = serde_json::to_string_pretty(&map) {
        let _ = std::fs::write(ios_bookmarks_file(app_handle), json);
    }
}

#[cfg(target_os = "ios")]
fn remove_ios_bookmark(app_handle: &AppHandle, purpose: &str) {
    let mut map = load_ios_bookmarks(app_handle);
    if map.remove(purpose).is_some() {
        if let Ok(json) = serde_json::to_string_pretty(&map) {
            let _ = std::fs::write(ios_bookmarks_file(app_handle), json);
        }
    }
}

/// Resolve an iOS Security-Scoped Bookmark and execute `write_fn(&live_dest_path)` while security-scoped access is active.
/// Returns `Some(live_dest)` with the EXACT written path on success so Transfer History & "Open Folder" ALWAYS open the exact file location! (v0.43.0 Item #12)
#[cfg(target_os = "ios")]
fn with_ios_bookmark_dest<F>(
    app_handle: &AppHandle,
    key: &str,
    stored_bm_path: &str,
    b64: &str,
    dest: &Path,
    write_fn: F,
) -> Option<PathBuf>
where
    F: FnOnce(&Path) -> Result<(), String>,
{
    use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{class, msg_send};
    use std::ffi::CStr;

    let Ok(bm_bytes) = decode_base64_bytes_clean(b64) else {
        return None;
    };

    // Extract relative subpath under the stored bookmarked folder so we always write relative to the LIVE resolved NSURL!
    let dest_str = dest.to_string_lossy();
    let norm_dest = dest_str.strip_prefix("/private").unwrap_or(&dest_str);
    let norm_bm = stored_bm_path
        .strip_prefix("/private")
        .unwrap_or(stored_bm_path)
        .trim_end_matches('/');
    let rel_sub = if let Some(rest) = norm_dest.strip_prefix(&format!("{}/", norm_bm)) {
        rest.to_string()
    } else {
        dest.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file.bin")
            .to_string()
    };

    let (written_path, refreshed_opt, err_detail) = unsafe {
        let ns_data: *mut AnyObject = msg_send![
            class!(NSData),
            dataWithBytes: bm_bytes.as_ptr() as *const std::ffi::c_void,
            length: bm_bytes.len()
        ];
        if ns_data.is_null() {
            return None;
        }
        let mut is_stale = Bool::NO;
        let mut err: *mut AnyObject = std::ptr::null_mut();
        let url: *mut AnyObject = msg_send![
            class!(NSURL),
            URLByResolvingBookmarkData: ns_data,
            options: 0usize,
            relativeToURL: std::ptr::null_mut::<AnyObject>(),
            bookmarkDataIsStale: &mut is_stale as *mut Bool,
            error: &mut err as *mut *mut AnyObject
        ];
        if url.is_null() {
            let desc = if !err.is_null() {
                let d: *mut AnyObject = msg_send![err, localizedDescription];
                if !d.is_null() {
                    let p: *const std::ffi::c_char = msg_send![d, UTF8String];
                    if !p.is_null() {
                        CStr::from_ptr(p).to_string_lossy().to_string()
                    } else {
                        "unknown NSError".to_string()
                    }
                } else {
                    "null NSError desc".to_string()
                }
            } else {
                "URLByResolvingBookmarkData returned nil".to_string()
            };
            crate::logger::log_warn(
                "storage",
                crate::logger::bi(
                    format!("iOS 目录书签 [{}] 解析失败（可能因重装已过期，请重新授权）：{}", key, desc),
                    format!("iOS folder bookmark [{}] failed to resolve (may be invalidated after reinstall; please re-authorize): {}", key, desc),
                ),
            );
            return None;
        }

        let started: Bool = msg_send![url, startAccessingSecurityScopedResource];
        let path_ns: *mut AnyObject = msg_send![url, path];
        let live_base = if !path_ns.is_null() {
            let ptr: *const std::ffi::c_char = msg_send![path_ns, UTF8String];
            if !ptr.is_null() {
                CStr::from_ptr(ptr).to_string_lossy().to_string()
            } else {
                stored_bm_path.to_string()
            }
        } else {
            stored_bm_path.to_string()
        };

        let live_dest = unique_dest_path_preserve_sub(Path::new(&live_base), &rel_sub);
        if let Some(parent) = live_dest.parent() {
            let _ = std::fs::create_dir_all(parent);
        }

        let res = write_fn(&live_dest);

        // Refresh stale bookmark or updated path while security scope is active
        let mut refreshed: Option<(String, String)> = None;
        if is_stale.as_bool() || live_base != stored_bm_path {
            let mut bm_err: *mut AnyObject = std::ptr::null_mut();
            let new_bm: *mut AnyObject = msg_send![
                url,
                bookmarkDataWithOptions: 0usize,
                includingResourceValuesForKeys: std::ptr::null_mut::<AnyObject>(),
                relativeToURL: std::ptr::null_mut::<AnyObject>(),
                error: &mut bm_err as *mut *mut AnyObject
            ];
            if !new_bm.is_null() {
                let len: usize = msg_send![new_bm, length];
                let ptr: *const u8 = msg_send![new_bm, bytes];
                if len > 0 && !ptr.is_null() {
                    let slice = std::slice::from_raw_parts(ptr, len);
                    refreshed = Some((live_base.clone(), BASE64.encode(slice)));
                }
            }
        }

        if started.as_bool() {
            let _: () = msg_send![url, stopAccessingSecurityScopedResource];
        }

        match res {
            Ok(()) => (Some(live_dest), refreshed, String::new()),
            Err(e) => (
                None,
                refreshed,
                format!("started={}, live_dest={}, err={}", started.as_bool(), live_dest.display(), e),
            ),
        }
    };

    if let Some((new_path, new_b64)) = refreshed_opt {
        save_ios_bookmark(app_handle, key, &new_path, &new_b64);
    }

    if written_path.is_none() {
        crate::logger::log_warn(
            "storage",
            crate::logger::bi(
                format!("iOS 授权目录 [{}] 写入失败：{}", key, err_detail),
                format!("iOS bookmarked folder [{}] write failed: {}", key, err_detail),
            ),
        );
    }
    written_path
}

#[cfg(target_os = "ios")]
fn unique_dest_path_preserve_sub(base: &Path, rel_sub: &str) -> PathBuf {
    let rel_p = Path::new(rel_sub);
    let (dir, fname) = match (rel_p.parent(), rel_p.file_name().and_then(|n| n.to_str())) {
        (Some(p), Some(f)) if !p.as_os_str().is_empty() => (base.join(p), f),
        (_, Some(f)) => (base.to_path_buf(), f),
        _ => (base.to_path_buf(), "file.bin"),
    };
    unique_dest_path(&dir, fname)
}

/// Write a file atomically while activating any matching iOS Security-Scoped Folder Bookmark.
/// Returns `Some(actual_saved_path)` so callers ALWAYS record the exact visible file path! (v0.43.0 Item #12)
pub async fn write_file_with_ios_bookmark_support(
    app_handle: &AppHandle,
    dest: &Path,
    data: &[u8],
    is_downloads: bool,
) -> Option<PathBuf> {
    #[cfg(target_os = "ios")]
    {
        let bookmarks = load_ios_bookmarks(app_handle);
        let dest_str = dest.to_string_lossy();
        let norm_dest = dest_str.strip_prefix("/private").unwrap_or(&dest_str);
        // Strictly match bookmark by purpose AND path prefix so default save_dir and iCloud Downloads NEVER confuse each other!
        let candidate_keys: &[&str] = if is_downloads {
            &["icloud_downloads"]
        } else {
            &["save_dir", "icloud_documents"]
        };
        let matched = candidate_keys.iter().find_map(|&k| {
            bookmarks.get(k).and_then(|(bp, b64)| {
                let nb = bp.strip_prefix("/private").unwrap_or(bp).trim_end_matches('/');
                if !nb.is_empty() && (norm_dest == nb || norm_dest.starts_with(&format!("{}/", nb))) {
                    Some((k, bp.clone(), b64.clone()))
                } else {
                    None
                }
            })
        });

        if let Some((key, bp, b64)) = matched {
            let ah = app_handle.clone();
            let dest_owned = dest.to_path_buf();
            let data_owned = data.to_vec();
            let saved_opt = tokio::task::spawn_blocking(move || {
                with_ios_bookmark_dest(&ah, key, &bp, &b64, &dest_owned, |live_dest| {
                    std::fs::write(live_dest, &data_owned).map_err(|e| e.to_string())
                })
            })
            .await
            .unwrap_or(None);
            if let Some(actual) = saved_opt {
                crate::logger::log_info(
                    "storage",
                    crate::logger::bi(
                        format!("iOS 授权目录 [{}] 已保存文件：{}", key, actual.display()),
                        format!("iOS bookmarked folder [{}] committed file: {}", key, actual.display()),
                    ),
                );
                return Some(actual);
            }
            if is_downloads {
                let fallback_dir = app_handle
                    .path()
                    .document_dir()
                    .map(|d| d.join("Downloads"))
                    .unwrap_or_else(|_| resolve_default_save_dir(app_handle));
                let _ = tokio::fs::create_dir_all(&fallback_dir).await;
                let fname = dest
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("file.bin");
                let fb_dest = unique_dest_path(&fallback_dir, fname);
                if tokio::fs::write(&fb_dest, data).await.is_ok() {
                    let _ = app_handle.emit(
                        "p2p://notice",
                        crate::logger::bi(
                            "iCloud 下载目录授权已失效（请在「软件设置」中重新授权），本次文件已安全保存至本地「下载」目录",
                            "iCloud Downloads bookmark expired (please re-bind in Settings); saved safely to local Downloads folder",
                        ),
                    );
                    ios_offer_icloud_downloads_export(app_handle, &fb_dest);
                    return Some(fb_dest);
                }
            } else if key == "icloud_documents" {
                let fallback_dir = resolve_default_save_dir(app_handle);
                let _ = tokio::fs::create_dir_all(&fallback_dir).await;
                let fname = dest
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("file.bin");
                let fb_dest = unique_dest_path(&fallback_dir, fname);
                if tokio::fs::write(&fb_dest, data).await.is_ok() {
                    let _ = app_handle.emit(
                        "p2p://notice",
                        crate::logger::bi(
                            "iCloud 文档目录授权已失效（请在「软件设置」中重新授权），本次文件已安全保存至本地默认目录",
                            "iCloud Documents bookmark expired (please re-bind in Settings); saved safely to local default folder",
                        ),
                    );
                    return Some(fb_dest);
                }
            }
        }
    }

    let part_dir = dest.parent().unwrap_or(dest);
    let _ = tokio::fs::create_dir_all(part_dir).await;

    // On iOS Documents, write directly to the visible filename (NEVER rename a hidden `.part` dotfile into Documents,
    // which causes iOS Files App `fileproviderd` to hide or fail to index the new file! v0.43.0 Item #12)
    #[cfg(target_os = "ios")]
    {
        if tokio::fs::write(dest, data).await.is_err() {
            return None;
        }
        if is_downloads {
            let (_, used_fallback) = resolve_os_downloads_dir_with_flag(app_handle);
            if used_fallback {
                ios_offer_icloud_downloads_export(app_handle, dest);
            }
        }
        return Some(dest.to_path_buf());
    }

    #[cfg(not(target_os = "ios"))]
    {
        let _ = (app_handle, is_downloads);
        let part_path = part_dir.join(format!(".{}.cineecatch_part", uuid::Uuid::new_v4()));
        let ok = tokio::fs::write(&part_path, data).await.is_ok()
            && tokio::fs::rename(&part_path, dest).await.is_ok();
        if !ok {
            let _ = tokio::fs::remove_file(&part_path).await;
            return None;
        }
        Some(dest.to_path_buf())
    }
}

/// Zero-RAM-bloat streaming commit of an already-written temp file to `dest` (handles GB-scale files on Desktop & iOS!)
/// Returns `Some(actual_saved_path)` verified on disk so Transfer History & "Open Folder" ALWAYS open the exact file! (v0.43.0 Item #12)
pub async fn commit_temp_file_with_ios_bookmark_support(
    app_handle: &AppHandle,
    temp_file: &Path,
    dest: &Path,
    is_downloads: bool,
) -> Option<PathBuf> {
    #[cfg(target_os = "ios")]
    {
        let bookmarks = load_ios_bookmarks(app_handle);
        let dest_str = dest.to_string_lossy();
        let norm_dest = dest_str.strip_prefix("/private").unwrap_or(&dest_str);
        let candidate_keys: &[&str] = if is_downloads {
            &["icloud_downloads"]
        } else {
            &["save_dir", "icloud_documents"]
        };
        let matched = candidate_keys.iter().find_map(|&k| {
            bookmarks.get(k).and_then(|(bp, b64)| {
                let nb = bp.strip_prefix("/private").unwrap_or(bp).trim_end_matches('/');
                if !nb.is_empty() && (norm_dest == nb || norm_dest.starts_with(&format!("{}/", nb))) {
                    Some((k, bp.clone(), b64.clone()))
                } else {
                    None
                }
            })
        });

        if let Some((key, bp, b64)) = matched {
            let ah = app_handle.clone();
            let src_owned = temp_file.to_path_buf();
            let dest_owned = dest.to_path_buf();
            let saved_opt = tokio::task::spawn_blocking(move || {
                with_ios_bookmark_dest(&ah, key, &bp, &b64, &dest_owned, |live_dest| {
                    if std::fs::copy(&src_owned, live_dest).is_ok() {
                        let _ = std::fs::remove_file(&src_owned);
                        return Ok(());
                    }
                    let bytes = std::fs::read(&src_owned).map_err(|e| e.to_string())?;
                    std::fs::write(live_dest, &bytes).map_err(|e| e.to_string())?;
                    let _ = std::fs::remove_file(&src_owned);
                    Ok(())
                })
            })
            .await
            .unwrap_or(None);
            if let Some(actual) = saved_opt {
                crate::logger::log_info(
                    "storage",
                    crate::logger::bi(
                        format!("iOS 授权目录 [{}] 已保存文件：{}", key, actual.display()),
                        format!("iOS bookmarked folder [{}] committed file: {}", key, actual.display()),
                    ),
                );
                return Some(actual);
            }
            if is_downloads {
                let fallback_dir = app_handle
                    .path()
                    .document_dir()
                    .map(|d| d.join("Downloads"))
                    .unwrap_or_else(|_| resolve_default_save_dir(app_handle));
                let _ = tokio::fs::create_dir_all(&fallback_dir).await;
                let fname = dest
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("file.bin");
                let fb_dest = unique_dest_path(&fallback_dir, fname);
                if tokio::fs::copy(temp_file, &fb_dest).await.is_ok() {
                    let _ = tokio::fs::remove_file(temp_file).await;
                    let _ = app_handle.emit(
                        "p2p://notice",
                        crate::logger::bi(
                            "iCloud 下载目录授权已失效（请在「软件设置」中重新授权），本次文件已安全保存至本地「下载」目录",
                            "iCloud Downloads bookmark expired (please re-bind in Settings); saved safely to local Downloads folder",
                        ),
                    );
                    ios_offer_icloud_downloads_export(app_handle, &fb_dest);
                    return Some(fb_dest);
                }
            } else if key == "icloud_documents" {
                let fallback_dir = resolve_default_save_dir(app_handle);
                let _ = tokio::fs::create_dir_all(&fallback_dir).await;
                let fname = dest
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("file.bin");
                let fb_dest = unique_dest_path(&fallback_dir, fname);
                if tokio::fs::copy(temp_file, &fb_dest).await.is_ok() {
                    let _ = tokio::fs::remove_file(temp_file).await;
                    let _ = app_handle.emit(
                        "p2p://notice",
                        crate::logger::bi(
                            "iCloud 文档目录授权已失效（请在「软件设置」中重新授权），本次文件已安全保存至本地默认目录",
                            "iCloud Documents bookmark expired (please re-bind in Settings); saved safely to local default folder",
                        ),
                    );
                    return Some(fb_dest);
                }
            }
        }

        // CRITICAL iOS Files App Visibility Fix (v0.43.0 Item #12):
        // ALWAYS create a fresh file inside `Documents` via `tokio::fs::copy(temp_file, dest)` + remove temp!
        // NEVER `rename()` a temp file from `Library/Caches` or `tmp` (or a `.dotfile`) into `Documents`,
        // because APFS `rename()` preserves cache/hidden xattrs & causes iOS Files App (`fileproviderd`) to NOT display the file!
        let part_dir = dest.parent().unwrap_or(dest);
        let _ = tokio::fs::create_dir_all(part_dir).await;
        match tokio::fs::copy(temp_file, dest).await {
            Ok(copied_bytes) => {
                let _ = tokio::fs::remove_file(temp_file).await;
                crate::logger::log_info(
                    "storage",
                    crate::logger::bi(
                        format!(
                            "iOS 文件已写入可见目录：{}（{} 字节）",
                            dest.display(),
                            copied_bytes
                        ),
                        format!(
                            "iOS file committed to visible folder: {} ({} bytes)",
                            dest.display(),
                            copied_bytes
                        ),
                    ),
                );
                if is_downloads {
                    let (_, used_fallback) = resolve_os_downloads_dir_with_flag(app_handle);
                    if used_fallback {
                        ios_offer_icloud_downloads_export(app_handle, dest);
                    }
                }
                return Some(dest.to_path_buf());
            }
            Err(copy_err) => {
                crate::logger::log_error(
                    "transfer",
                    crate::logger::bi(
                        format!(
                            "iOS 文件落盘复制失败：源「{}」→ 目标「{}」（{}）",
                            temp_file.display(),
                            dest.display(),
                            copy_err
                        ),
                        format!(
                            "iOS commit_temp_file copy failed: src='{}' dest='{}' ({})",
                            temp_file.display(),
                            dest.display(),
                            copy_err
                        ),
                    ),
                );
                return None;
            }
        }
    }

    #[cfg(not(target_os = "ios"))]
    {
        let _ = (app_handle, is_downloads);
        let part_dir = dest.parent().unwrap_or(dest);
        let _ = tokio::fs::create_dir_all(part_dir).await;
        if let Err(rename_err) = tokio::fs::rename(temp_file, dest).await {
            let part_path = part_dir.join(format!(".{}.cineecatch_part", uuid::Uuid::new_v4()));
            match tokio::fs::copy(temp_file, &part_path).await {
                Ok(_) => match tokio::fs::rename(&part_path, dest).await {
                    Ok(_) => {
                        let _ = tokio::fs::remove_file(temp_file).await;
                    }
                    Err(fin_err) => {
                        crate::logger::log_error(
                            "transfer",
                            crate::logger::bi(
                                format!(
                                    "文件落盘重命名失败：源「{}」→ 目标「{}」（{} / {}）",
                                    temp_file.display(),
                                    dest.display(),
                                    rename_err,
                                    fin_err
                                ),
                                format!(
                                    "commit_temp_file final rename failed: src='{}' dest='{}' ({} / {})",
                                    temp_file.display(),
                                    dest.display(),
                                    rename_err,
                                    fin_err
                                ),
                            ),
                        );
                        let _ = tokio::fs::remove_file(&part_path).await;
                        return None;
                    }
                },
                Err(copy_err) => {
                    crate::logger::log_error(
                        "transfer",
                        crate::logger::bi(
                            format!(
                                "文件落盘复制失败：源「{}」→ 目标「{}」（{} / {}）",
                                temp_file.display(),
                                dest.display(),
                                rename_err,
                                copy_err
                            ),
                            format!(
                                "commit_temp_file copy failed: src='{}' dest='{}' ({} / {})",
                                temp_file.display(),
                                dest.display(),
                                rename_err,
                                copy_err
                            ),
                        ),
                    );
                    let _ = tokio::fs::remove_file(&part_path).await;
                    return None;
                }
            }
        }
        Some(dest.to_path_buf())
    }
}

fn verify_ios_icloud_bookmark(app_handle: &AppHandle, key: &str) -> Option<String> {
    let entry = load_ios_bookmarks(app_handle).get(key).cloned()?;
    let (stored_path, b64) = entry;

    #[cfg(target_os = "ios")]
    {
        // Reject own-container sandbox paths accidentally bound as an external iCloud bookmark! (v0.45.0 Item #13)
        if stored_path.contains("/Containers/Data/Application/") {
            remove_ios_bookmark(app_handle, key);
            return None;
        }
        use objc2::runtime::{AnyObject, Bool};
        use objc2::{class, msg_send};
        use std::ffi::CStr;

        // Verify the saved bookmark ACTUALLY still resolves on iOS (never show false green checkmark after Sideloadly reinstall!) (v0.42.0 Item #18)
        let Ok(bm_bytes) = decode_base64_bytes_clean(&b64) else {
            remove_ios_bookmark(app_handle, key);
            return None;
        };
        let resolved_live: Option<String> = unsafe {
            let ns_data: *mut AnyObject = msg_send![
                class!(NSData),
                dataWithBytes: bm_bytes.as_ptr() as *const std::ffi::c_void,
                length: bm_bytes.len()
            ];
            if ns_data.is_null() {
                None
            } else {
                let mut is_stale = Bool::NO;
                let mut err: *mut AnyObject = std::ptr::null_mut();
                let url: *mut AnyObject = msg_send![
                    class!(NSURL),
                    URLByResolvingBookmarkData: ns_data,
                    options: 0usize,
                    relativeToURL: std::ptr::null_mut::<AnyObject>(),
                    bookmarkDataIsStale: &mut is_stale as *mut Bool,
                    error: &mut err as *mut *mut AnyObject
                ];
                if url.is_null() {
                    None
                } else {
                    let started: Bool = msg_send![url, startAccessingSecurityScopedResource];
                    let path_ns: *mut AnyObject = msg_send![url, path];
                    let p_str = if !path_ns.is_null() {
                        let ptr: *const std::ffi::c_char = msg_send![path_ns, UTF8String];
                        if !ptr.is_null() {
                            Some(CStr::from_ptr(ptr).to_string_lossy().to_string())
                        } else {
                            Some(stored_path.clone())
                        }
                    } else {
                        Some(stored_path.clone())
                    };
                    if started.as_bool() {
                        let _: () = msg_send![url, stopAccessingSecurityScopedResource];
                    }
                    if started.as_bool() {
                        p_str.filter(|s| !s.contains("/Containers/Data/Application/"))
                    } else {
                        None
                    }
                }
            }
        };
        if resolved_live.is_none() {
            remove_ios_bookmark(app_handle, key);
        }
        return resolved_live;
    }

    #[cfg(not(target_os = "ios"))]
    {
        let _ = b64;
        Some(stored_path)
    }
}

#[tauri::command]
pub fn ios_get_icloud_downloads_bookmark(app_handle: AppHandle) -> Option<String> {
    verify_ios_icloud_bookmark(&app_handle, "icloud_downloads")
}

#[tauri::command]
pub fn ios_get_icloud_documents_bookmark(app_handle: AppHandle) -> Option<String> {
    verify_ios_icloud_bookmark(&app_handle, "icloud_documents")
}

/// Present native iOS Files / iCloud Drive folder browser (UIDocumentPickerViewController)
/// and persist a Security-Scoped Bookmark so future writes work silently! (Items #2, #4, #6)
#[tauri::command]
pub async fn ios_pick_folder_with_bookmark(
    app_handle: AppHandle,
    window: tauri::WebviewWindow,
    purpose: String,
) -> Result<String, String> {
    #[cfg(target_os = "ios")]
    {
        use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
        use objc2::runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Sel};
        use objc2::{class, msg_send};
        use std::ffi::{CStr, CString};
        use std::sync::Mutex;

        static PICKER_TX: std::sync::OnceLock<
            Mutex<Option<tokio::sync::oneshot::Sender<Option<(String, String)>>>>,
        > = std::sync::OnceLock::new();
        static ACTIVE_DELEGATE: std::sync::atomic::AtomicPtr<AnyObject> =
            std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

        let (tx, rx) = tokio::sync::oneshot::channel::<Option<(String, String)>>();
        {
            let slot = PICKER_TX.get_or_init(|| Mutex::new(None));
            *slot.lock().unwrap() = Some(tx);
        }

        window
            .run_on_main_thread(move || unsafe {
                let del_cls: &AnyClass =
                    if let Some(c) = AnyClass::get(c"CineeCatchFolderPickerDelegate") {
                        c
                    } else {
                        let mut b = ClassBuilder::new(
                            c"CineeCatchFolderPickerDelegate",
                            class!(NSObject),
                        )
                        .expect("register CineeCatchFolderPickerDelegate");

                        unsafe extern "C-unwind" fn did_pick(
                            _this: *mut AnyObject,
                            _cmd: Sel,
                            _controller: *mut AnyObject,
                            urls: *mut AnyObject,
                        ) {
                            let mut picked: Option<(String, String)> = None;
                            if !urls.is_null() {
                                let count: usize = msg_send![urls, count];
                                if count > 0 {
                                    let url: *mut AnyObject = msg_send![urls, objectAtIndex: 0usize];
                                    if !url.is_null() {
                                        let started: Bool =
                                            msg_send![url, startAccessingSecurityScopedResource];
                                        let path_ns: *mut AnyObject = msg_send![url, path];
                                        let path_str = if !path_ns.is_null() {
                                            let ptr: *const std::ffi::c_char =
                                                msg_send![path_ns, UTF8String];
                                            if !ptr.is_null() {
                                                CStr::from_ptr(ptr)
                                                    .to_string_lossy()
                                                    .to_string()
                                            } else {
                                                String::new()
                                            }
                                        } else {
                                            String::new()
                                        };
                                        let mut err: *mut AnyObject = std::ptr::null_mut();
                                        let bm_data: *mut AnyObject = msg_send![
                                            url,
                                            bookmarkDataWithOptions: 0usize,
                                            includingResourceValuesForKeys: std::ptr::null_mut::<AnyObject>(),
                                            relativeToURL: std::ptr::null_mut::<AnyObject>(),
                                            error: &mut err as *mut *mut AnyObject
                                        ];
                                        let b64 = if !bm_data.is_null() {
                                            let len: usize = msg_send![bm_data, length];
                                            let bytes_ptr: *const u8 = msg_send![bm_data, bytes];
                                            if len > 0 && !bytes_ptr.is_null() {
                                                let slice = std::slice::from_raw_parts(bytes_ptr, len);
                                                BASE64.encode(slice)
                                            } else {
                                                String::new()
                                            }
                                        } else {
                                            String::new()
                                        };
                                        if started.as_bool() {
                                            let _: () =
                                                msg_send![url, stopAccessingSecurityScopedResource];
                                        }
                                        if !path_str.is_empty() {
                                            picked = Some((path_str, b64));
                                        }
                                    }
                                }
                            }
                            if let Some(slot) = PICKER_TX.get() {
                                if let Some(sender) = slot.lock().unwrap().take() {
                                    let _ = sender.send(picked);
                                }
                            }
                        }

                        unsafe extern "C-unwind" fn did_cancel(
                            _this: *mut AnyObject,
                            _cmd: Sel,
                            _controller: *mut AnyObject,
                        ) {
                            if let Some(slot) = PICKER_TX.get() {
                                if let Some(sender) = slot.lock().unwrap().take() {
                                    let _ = sender.send(None);
                                }
                            }
                        }

                        b.add_method(
                            objc2::sel!(documentPicker:didPickDocumentsAtURLs:),
                            did_pick as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject),
                        );
                        b.add_method(
                            objc2::sel!(documentPickerWasCancelled:),
                            did_cancel as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject),
                        );
                        b.register()
                    };

                // Build folder picker using public.folder UTI (compatible with iOS 13..26)
                let folder_cstr = CString::new("public.folder").unwrap();
                let folder_ns: *mut AnyObject =
                    msg_send![class!(NSString), stringWithUTF8String: folder_cstr.as_ptr()];
                let types_arr: *mut AnyObject =
                    msg_send![class!(NSArray), arrayWithObject: folder_ns];
                let picker_alloc: *mut AnyObject =
                    msg_send![class!(UIDocumentPickerViewController), alloc];
                // UIDocumentPickerModeOpen = 1 -> grants persistent read/write access to picked folder!
                let picker: *mut AnyObject = msg_send![
                    picker_alloc,
                    initWithDocumentTypes: types_arr,
                    inMode: 1usize
                ];
                if picker.is_null() {
                    if let Some(slot) = PICKER_TX.get() {
                        if let Some(sender) = slot.lock().unwrap().take() {
                            let _ = sender.send(None);
                        }
                    }
                    return;
                }

                let del_alloc: *mut AnyObject = msg_send![del_cls, alloc];
                let delegate: *mut AnyObject = msg_send![del_alloc, init];
                let prev = ACTIVE_DELEGATE.swap(delegate, std::sync::atomic::Ordering::SeqCst);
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
            .map_err(|e| format!("无法打开 iOS 目录浏览器: {}", e))?;

        match rx.await {
            Ok(Some((path_str, b64))) => {
                // Prevent accidentally binding app's own local sandbox Documents folder as iCloud Downloads / Documents! (v0.45.0 Item #13 + v0.49.0 Item #6)
                if purpose == "icloud_downloads"
                    && path_str.contains("/Containers/Data/Application/")
                {
                    return Err(
                        "请选择「iCloud 云盘 → 下载」目录（请勿选择本应用自带目录，以免与默认目录混淆）"
                            .to_string(),
                    );
                }
                if purpose == "icloud_documents"
                    && path_str.contains("/Containers/Data/Application/")
                {
                    return Err(
                        "请选择「iCloud 云盘 → 文稿」目录（请勿选择本应用自带目录，以免与本地沙盒目录混淆）"
                            .to_string(),
                    );
                }
                if !b64.is_empty() {
                    save_ios_bookmark(&app_handle, &purpose, &path_str, &b64);
                }
                Ok(path_str)
            }
            _ => Err("CANCELLED".to_string()),
        }
    }

    #[cfg(not(target_os = "ios"))]
    {
        let _ = (app_handle, window, purpose);
        Err("NOT_IOS".to_string())
    }
}

/// Resolve OS-specific Downloads directory (Item #2, #6):
/// Returns `(dir_path, used_ios_sandbox_fallback)` so iOS knows if iCloud export picker should be offered!
pub fn resolve_os_downloads_dir_with_flag(app_handle: &AppHandle) -> (PathBuf, bool) {
    #[cfg(target_os = "ios")]
    {
        // 0. Check user-authorized iCloud Drive Downloads Security-Scoped Bookmark FIRST! (Items #2, #6 & v0.45.0 #13)
        // Always verify via ios_get_icloud_downloads_bookmark so own-container or expired bookmarks NEVER hijack Downloads!
        if let Some(live_bm_path) = ios_get_icloud_downloads_bookmark(app_handle.clone()) {
            if !live_bm_path.trim().is_empty()
                && !live_bm_path.contains("/Containers/Data/Application/")
            {
                return (PathBuf::from(live_bm_path), false);
            }
        }
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};
        use std::ffi::CStr;

        // 1. Try iCloud Drive ubiquity container (works on Apple-signed builds with iCloud entitlement)
        let icloud_path: Option<PathBuf> = unsafe {
            let fm: *mut AnyObject = msg_send![class!(NSFileManager), defaultManager];
            if !fm.is_null() {
                let url: *mut AnyObject = msg_send![
                    fm,
                    URLForUbiquityContainerIdentifier: std::ptr::null_mut::<AnyObject>()
                ];
                if !url.is_null() {
                    let path_ns: *mut AnyObject = msg_send![url, path];
                    if !path_ns.is_null() {
                        let c_ptr: *const std::ffi::c_char = msg_send![path_ns, UTF8String];
                        if !c_ptr.is_null() {
                            if let Ok(s) = CStr::from_ptr(c_ptr).to_str() {
                                if !s.trim().is_empty() {
                                    Some(PathBuf::from(s).join("Documents").join("Downloads"))
                                } else {
                                    None
                                }
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            }
        };
        if let Some(p) = icloud_path {
            if std::fs::create_dir_all(&p).is_ok() {
                return (p, false);
            }
        }
        // 2. Try direct CloudDocs Downloads path if accessible
        if let Some(home) = dirs::home_dir() {
            let cloud_dl = home
                .join("Library")
                .join("Mobile Documents")
                .join("com~apple~CloudDocs")
                .join("Downloads");
            if std::fs::create_dir_all(&cloud_dl).is_ok() {
                return (cloud_dl, false);
            }
        }
        // 3. Fallback: Files app visible Documents/Downloads + trigger iCloud Drive export sheet
        if let Ok(doc) = app_handle.path().document_dir() {
            let dl = doc.join("Downloads");
            if std::fs::create_dir_all(&dl).is_ok() {
                return (dl, true);
            }
        }
        (resolve_default_save_dir(app_handle), true)
    }

    #[cfg(not(target_os = "ios"))]
    {
        (resolve_os_downloads_dir(app_handle), false)
    }
}

/// Returns true when the requested target folder tag refers to the built-in cross-platform Photo Library preset (v0.44.0 Item #3)
pub fn is_photos_target_tag(target_dir: Option<&str>) -> bool {
    target_dir
        .map(|s| s.trim())
        .map(|s| {
            s == "__PHOTOS__"
                || s.eq_ignore_ascii_case("Photos")
                || s.eq_ignore_ascii_case("Photo Library")
                || s == "照片图库"
        })
        .unwrap_or(false)
}

/// Resolve each OS's native Pictures / Photo Library destination directory (v0.44.0 Item #3):
/// - Desktop (Win/macOS/Linux): User's native Pictures folder
/// - Android: Public `/storage/emulated/0/Pictures/CineeCatch` (indexed by system Gallery!)
/// - iOS: Visible `Documents/Photos` (AND media files are also saved into the native iOS Photo Library!)
pub fn resolve_os_photos_dir(app_handle: &AppHandle) -> PathBuf {
    #[cfg(target_os = "ios")]
    {
        if let Ok(doc) = app_handle.path().document_dir() {
            let p = doc.join("Photos");
            if std::fs::create_dir_all(&p).is_ok() {
                return p;
            }
        }
        let fb = resolve_default_save_dir(app_handle).join("Photos");
        let _ = std::fs::create_dir_all(&fb);
        fb
    }

    #[cfg(target_os = "android")]
    {
        let pub_pics = PathBuf::from("/storage/emulated/0/Pictures/CineeCatch");
        if std::fs::create_dir_all(&pub_pics).is_ok() {
            let probe = pub_pics.join(format!(".cc_p_{}", uuid::Uuid::new_v4()));
            if std::fs::write(&probe, b"").is_ok() {
                let _ = std::fs::remove_file(&probe);
                return pub_pics;
            }
        }
        if let Ok(pics) = app_handle.path().picture_dir() {
            if std::fs::create_dir_all(&pics).is_ok() {
                return pics;
            }
        }
        let fb = resolve_default_save_dir(app_handle).join("Photos");
        let _ = std::fs::create_dir_all(&fb);
        fb
    }

    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        if let Some(pics) = dirs::picture_dir() {
            if std::fs::create_dir_all(&pics).is_ok() {
                return PathBuf::from(clean_display_path(&pics));
            }
        }
        if let Ok(pics) = app_handle.path().picture_dir() {
            if std::fs::create_dir_all(&pics).is_ok() {
                return PathBuf::from(clean_display_path(&pics));
            }
        }
        let fb = resolve_default_save_dir(app_handle).join("Photos");
        let _ = std::fs::create_dir_all(&fb);
        fb
    }
}

/// On iOS, when a received image or video targeted "照片图库" (`__PHOTOS__`), also save it directly
/// into the native iOS Photo Library (手机相册) via UIKit (`UIImageWriteToSavedPhotosAlbum` / `UISaveVideoAtPathToSavedPhotosAlbum`).
/// (v0.44.0 Item #3 — zero external crates!)
pub fn maybe_save_to_mobile_photo_library(
    app_handle: &AppHandle,
    saved_path: &Path,
    is_photos_target: bool,
) {
    if !is_photos_target {
        return;
    }
    #[cfg(target_os = "ios")]
    {
        let ext = saved_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let is_img = matches!(
            ext.as_str(),
            "png" | "jpg" | "jpeg" | "heic" | "heif" | "webp" | "gif" | "bmp" | "tif" | "tiff"
        );
        let is_vid = matches!(ext.as_str(), "mp4" | "mov" | "m4v");
        if !is_img && !is_vid {
            return;
        }
        let path_str = saved_path.to_string_lossy().to_string();
        if let Some(main_win) = app_handle.get_webview_window("main") {
            let _ = main_win.run_on_main_thread(move || {
                use objc2::runtime::AnyObject;
                use objc2::{class, msg_send};
                use std::ffi::CString;

                extern "C" {
                    fn UIImageWriteToSavedPhotosAlbum(
                        image: *mut AnyObject,
                        completion_target: *mut AnyObject,
                        completion_selector: *const std::ffi::c_void,
                        context_info: *mut std::ffi::c_void,
                    );
                    fn UIVideoAtPathIsCompatibleWithSavedPhotosAlbum(
                        video_path: *mut AnyObject,
                    ) -> bool;
                    fn UISaveVideoAtPathToSavedPhotosAlbum(
                        video_path: *mut AnyObject,
                        completion_target: *mut AnyObject,
                        completion_selector: *const std::ffi::c_void,
                        context_info: *mut std::ffi::c_void,
                    );
                }

                unsafe {
                    let Ok(c_path) = CString::new(path_str.as_str()) else {
                        return;
                    };
                    let ns_path: *mut AnyObject =
                        msg_send![class!(NSString), stringWithUTF8String: c_path.as_ptr()];
                    if ns_path.is_null() {
                        return;
                    }
                    if is_img {
                        let ui_img: *mut AnyObject =
                            msg_send![class!(UIImage), imageWithContentsOfFile: ns_path];
                        if !ui_img.is_null() {
                            UIImageWriteToSavedPhotosAlbum(
                                ui_img,
                                std::ptr::null_mut(),
                                std::ptr::null(),
                                std::ptr::null_mut(),
                            );
                            crate::logger::log_info(
                                "storage",
                                crate::logger::bi(
                                    format!("已同步保存图片至 iOS 照片图库：{}", path_str),
                                    format!("Saved image into iOS Photo Library: {}", path_str),
                                ),
                            );
                        }
                    } else if is_vid && UIVideoAtPathIsCompatibleWithSavedPhotosAlbum(ns_path) {
                        UISaveVideoAtPathToSavedPhotosAlbum(
                            ns_path,
                            std::ptr::null_mut(),
                            std::ptr::null(),
                            std::ptr::null_mut(),
                        );
                        crate::logger::log_info(
                            "storage",
                            crate::logger::bi(
                                format!("已同步保存视频至 iOS 照片图库：{}", path_str),
                                format!("Saved video into iOS Photo Library: {}", path_str),
                            ),
                        );
                    }
                }
            });
        }
    }
    #[cfg(not(target_os = "ios"))]
    let _ = (app_handle, saved_path);
}

pub fn resolve_os_downloads_dir(app_handle: &AppHandle) -> PathBuf {
    #[cfg(target_os = "ios")]
    {
        resolve_os_downloads_dir_with_flag(app_handle).0
    }

    #[cfg(target_os = "android")]
    {
        let pub_dl = PathBuf::from("/storage/emulated/0/Download");
        if std::fs::create_dir_all(&pub_dl).is_ok() {
            return pub_dl;
        }
        if let Ok(dl) = app_handle.path().download_dir() {
            if std::fs::create_dir_all(&dl).is_ok() {
                return dl;
            }
        }
        resolve_default_save_dir(app_handle)
    }

    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        if let Some(dl) = dirs::download_dir() {
            if std::fs::create_dir_all(&dl).is_ok() {
                return PathBuf::from(clean_display_path(&dl));
            }
        }
        if let Ok(dl) = app_handle.path().download_dir() {
            if std::fs::create_dir_all(&dl).is_ok() {
                return PathBuf::from(clean_display_path(&dl));
            }
        }
        resolve_default_save_dir(app_handle)
    }
}

pub async fn resolve_incoming_dest_dir_with_notice(
    app_handle: &AppHandle,
    default_save_dir: &str,
    target_dir: Option<&str>,
) -> (PathBuf, Option<String>) {
    // v0.42.0 Item #18: Re-anchor stale iOS container UUID paths automatically BEFORE any bookmark or create_dir check!
    #[cfg(target_os = "ios")]
    let effective_default_str = if let Some(reanchored) =
        reanchor_ios_container_path(app_handle, default_save_dir)
    {
        if let Some((bm_p, _)) = load_ios_bookmarks(app_handle).get("save_dir") {
            if reanchor_ios_container_path(app_handle, bm_p).is_some() {
                remove_ios_bookmark(app_handle, "save_dir");
            }
        }
        reanchored.to_string_lossy().to_string()
    } else {
        default_save_dir.to_string()
    };
    #[cfg(not(target_os = "ios"))]
    let effective_default_str = default_save_dir.to_string();

    let mut fallback = PathBuf::from(&effective_default_str);
    #[cfg(target_os = "ios")]
    let default_is_bookmarked_save_dir = {
        let norm_def = effective_default_str
            .trim()
            .strip_prefix("/private")
            .unwrap_or(effective_default_str.trim())
            .trim_end_matches('/');
        // Never treat app's own sandbox container path as an external security-scoped bookmark!
        let is_own_container = norm_def.contains("/Containers/Data/Application/");
        !is_own_container
            && ["save_dir", "icloud_documents"].iter().any(|k| {
                load_ios_bookmarks(app_handle)
                    .get(*k)
                    .map(|(bp, _)| {
                        let nb = bp.strip_prefix("/private").unwrap_or(bp).trim_end_matches('/');
                        !nb.is_empty() && (norm_def == nb || norm_def.starts_with(&format!("{}/", nb)))
                    })
                    .unwrap_or(false)
            })
    };
    #[cfg(not(target_os = "ios"))]
    let default_is_bookmarked_save_dir = false;

    if !default_is_bookmarked_save_dir {
        let writable = if tokio::fs::create_dir_all(&fallback).await.is_ok() {
            let probe = fallback.join(format!(".cc_w_{}", uuid::Uuid::new_v4()));
            if tokio::fs::write(&probe, b"").await.is_ok() {
                let _ = tokio::fs::remove_file(&probe).await;
                true
            } else {
                false
            }
        } else {
            false
        };
        if !writable {
            fallback = resolve_default_save_dir(app_handle);
            let _ = tokio::fs::create_dir_all(&fallback).await;
        }
    }

    let Some(raw) = target_dir.map(|s| s.trim()).filter(|s| !s.is_empty()) else {
        // v0.49.0 Item #6: On iOS, when user has authorized `iCloud云盘文档目录授权` and hasn't pointed
        // default save_dir to another external bookmarked folder, save "默认目录" directly into iCloud Drive Documents!
        #[cfg(target_os = "ios")]
        if !default_is_bookmarked_save_dir {
            if let Some(icloud_docs) = ios_get_icloud_documents_bookmark(app_handle.clone()) {
                if !icloud_docs.trim().is_empty()
                    && !icloud_docs.contains("/Containers/Data/Application/")
                {
                    return (PathBuf::from(icloud_docs), None);
                }
            }
        }
        return (fallback, None);
    };

    // v0.49.0 Item #6: Explicit iCloud Drive Documents tag (`__DOCUMENTS__` / `Documents` / `文稿` / `文档`)
    if raw == "__DOCUMENTS__"
        || raw.eq_ignore_ascii_case("Documents")
        || raw == "文稿"
        || raw == "文档"
    {
        #[cfg(target_os = "ios")]
        if let Some(icloud_docs) = ios_get_icloud_documents_bookmark(app_handle.clone()) {
            if !icloud_docs.trim().is_empty()
                && !icloud_docs.contains("/Containers/Data/Application/")
            {
                return (PathBuf::from(icloud_docs), None);
            }
        }
        return (resolve_default_save_dir(app_handle), None);
    }

    // Built-in cross-platform "Downloads" tag (Item #8): maps to each OS's native Downloads folder
    // (including iCloud Drive Downloads on iOS)!
    if raw == "__DOWNLOADS__" || raw.eq_ignore_ascii_case("Downloads") {
        let dl_dir = resolve_os_downloads_dir(app_handle);
        #[cfg(not(target_os = "ios"))]
        let _ = tokio::fs::create_dir_all(&dl_dir).await;
        #[cfg(target_os = "ios")]
        {
            // Only create_dir_all directly if NOT a security-scoped bookmark (bookmarks create dirs inside security scope!)
            let is_bm = load_ios_bookmarks(app_handle).contains_key("icloud_downloads");
            if !is_bm {
                let _ = tokio::fs::create_dir_all(&dl_dir).await;
            }
        }
        crate::logger::log_info(
            "transfer",
            crate::logger::bi(
                format!("使用系统默认下载目录：{}", dl_dir.display()),
                format!("Using system Downloads folder: {}", dl_dir.display()),
            ),
        );
        return (dl_dir, None);
    }

    // Built-in cross-platform "Photo Library" tag (v0.44.0 Item #3): Desktop Pictures / Mobile Photos Album!
    if is_photos_target_tag(Some(raw)) {
        let pics_dir = resolve_os_photos_dir(app_handle);
        let _ = tokio::fs::create_dir_all(&pics_dir).await;
        crate::logger::log_info(
            "transfer",
            crate::logger::bi(
                format!("使用系统照片图库目录：{}", pics_dir.display()),
                format!("Using system Photo Library folder: {}", pics_dir.display()),
            ),
        );
        return (pics_dir, None);
    }

    // Cross-platform path validation & separator normalization (Item #13):
    // Prevent Linux/macOS from creating a literal folder named "C:\StrilenLiu\Temporary"!
    let bytes = raw.as_bytes();
    let is_windows_drive_path = bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':';
    let is_unix_root_path = raw.starts_with('/') && !raw.starts_with("//");

    #[cfg(not(target_os = "windows"))]
    if is_windows_drive_path {
        let is_en = app_handle
            .try_state::<Arc<SettingsState>>()
            .map(|s| s.get().language.eq_ignore_ascii_case("en"))
            .unwrap_or(false);
        let msg = if is_en {
            format!("Target folder '{}' is a Windows path; saved to default folder instead", raw)
        } else {
            format!("目标目录「{}」为 Windows 路径，已自动保存至默认目录", raw)
        };
        crate::logger::log_warn("transfer", &msg);
        let _ = app_handle.emit("p2p://notice", msg.clone());
        let notify_enabled = app_handle
            .try_state::<Arc<SettingsState>>()
            .map(|s| s.get().enable_system_notifications)
            .unwrap_or(false);
        if notify_enabled {
            let title = if is_en {
                "CineeCatch · Save Folder Notice"
            } else {
                "CineeCatch 妙捕 · 保存目录回退提示"
            };
            enqueue_system_notification(title.to_string(), msg.clone());
        }
        return (fallback, Some(msg));
    }

    #[cfg(target_os = "windows")]
    if is_unix_root_path {
        let is_en = app_handle
            .try_state::<Arc<SettingsState>>()
            .map(|s| s.get().language.eq_ignore_ascii_case("en"))
            .unwrap_or(false);
        let msg = if is_en {
            format!("Target folder '{}' is a Unix path; saved to default folder instead", raw)
        } else {
            format!("目标目录「{}」为 Unix 路径，已自动保存至默认目录", raw)
        };
        crate::logger::log_warn("transfer", &msg);
        let _ = app_handle.emit("p2p://notice", msg.clone());
        let notify_enabled = app_handle
            .try_state::<Arc<SettingsState>>()
            .map(|s| s.get().enable_system_notifications)
            .unwrap_or(false);
        if notify_enabled {
            let title = if is_en {
                "CineeCatch · Save Folder Notice"
            } else {
                "CineeCatch 妙捕 · 保存目录回退提示"
            };
            enqueue_system_notification(title.to_string(), msg.clone());
        }
        return (fallback, Some(msg));
    }

    let normalized_raw = if cfg!(target_os = "windows") {
        raw.replace('/', "\\")
    } else {
        raw.replace('\\', "/")
    };

    let candidate = {
        let p = PathBuf::from(&normalized_raw);
        if p.is_absolute() {
            p
        } else {
            fallback.join(p)
        }
    };

    if tokio::fs::create_dir_all(&candidate).await.is_ok() {
        let probe = candidate.join(format!(".cineecatch_probe_{}", uuid::Uuid::new_v4()));
        if tokio::fs::write(&probe, b"").await.is_ok() {
            let _ = tokio::fs::remove_file(&probe).await;
            crate::logger::log_info(
                "transfer",
                crate::logger::bi(
                    format!("使用指定目标保存目录：{}", candidate.display()),
                    format!("Using target destination folder: {}", candidate.display()),
                ),
            );
            return (candidate, None);
        }
    }

    let is_en = app_handle
        .try_state::<Arc<SettingsState>>()
        .map(|s| s.get().language.eq_ignore_ascii_case("en"))
        .unwrap_or(false);
    let msg = if is_en {
        format!("Target folder '{}' is unavailable or not writable; saved to default folder instead", raw)
    } else {
        format!("目标目录「{}」无法创建或无写入权限，已自动保存至默认目录", raw)
    };
    crate::logger::log_warn("transfer", &msg);
    let _ = app_handle.emit("p2p://notice", msg.clone());
    let notify_enabled = app_handle
        .try_state::<Arc<SettingsState>>()
        .map(|s| s.get().enable_system_notifications)
        .unwrap_or(false);
    if notify_enabled {
        let title = if is_en {
            "CineeCatch · Save Folder Notice"
        } else {
            "CineeCatch 妙捕 · 保存目录回退提示"
        };
        enqueue_system_notification(title.to_string(), msg.clone());
    }
    (fallback, Some(msg))
}

pub async fn resolve_incoming_dest_dir(
    app_handle: &AppHandle,
    default_save_dir: &str,
    target_dir: Option<&str>,
) -> PathBuf {
    resolve_incoming_dest_dir_with_notice(app_handle, default_save_dir, target_dir)
        .await
        .0
}

static APP_NOTIFY_IDENTITY: std::sync::OnceLock<(String, String, String)> =
    std::sync::OnceLock::new();

pub fn init_app_notify_identity(app_handle: &AppHandle) {
    let id_str = app_handle.config().identifier.clone();
    let is_drop = id_str.to_lowercase().contains("cineedrop");
    let (aumid, zh, en) = if is_drop {
        (
            "com.strilen.cineedrop".to_string(),
            "CineeDrop 妙传".to_string(),
            "CineeDrop".to_string(),
        )
    } else {
        (
            "com.strilen.cineecatch".to_string(),
            "CineeCatch 妙捕".to_string(),
            "CineeCatch".to_string(),
        )
    };
    let _ = APP_NOTIFY_IDENTITY.set((aumid.clone(), zh, en));

    #[cfg(target_os = "windows")]
    {
        use windows::core::HSTRING;
        use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
        unsafe {
            let _ = SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(aumid.as_str()));
        }
        let _ = ensure_windows_toast_aumid();
    }
}

pub fn current_app_notify_identity() -> (&'static str, &'static str, &'static str) {
    if let Some((a, z, e)) = APP_NOTIFY_IDENTITY.get() {
        (a.as_str(), z.as_str(), e.as_str())
    } else {
        ("com.strilen.cineecatch", "CineeCatch 妙捕", "CineeCatch")
    }
}

/// Non-blocking sequential OS system notification queue (v0.49.0 Item #2):
/// - Windows 10 & 11: registers AUMID with `ShowInSettings=1` and delivers directly via native Win32
///   `Shell_NotifyIconW` (`NIF_INFO` + `NIIF_USER` + `NIIF_LARGE_ICON` + real `.exe` icon) using a single
///   reusable hidden host window that auto-cleans after idle -> 100% guaranteed delivery into Windows 11
///   Notification Center (never silently swallowed by Win11 unpackaged MSIX/WinRT AUMID gates!).
/// - macOS: native `NSUserNotificationCenter` via `objc2` -> authentic app icon!
/// - Linux: `notify-send`.
pub fn enqueue_system_notification(title: String, body: String) {
    crate::logger::log_info("notify", format!("{} — {}", title, body));
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        static NOTIFY_TX: std::sync::OnceLock<std::sync::mpsc::Sender<(String, String)>> =
            std::sync::OnceLock::new();
        let tx = NOTIFY_TX.get_or_init(|| {
            let (tx, rx) = std::sync::mpsc::channel::<(String, String)>();
            std::thread::spawn(move || {
                #[cfg(target_os = "windows")]
                run_windows_notification_loop(rx);

                #[cfg(not(target_os = "windows"))]
                while let Ok((t, b)) = rx.recv() {
                    dispatch_os_notification(&t, &b);
                    std::thread::sleep(Duration::from_millis(350));
                }
            });
            tx
        });
        let _ = tx.send((title, body));
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    let _ = (title, body);
}

#[cfg(target_os = "windows")]
fn ensure_windows_toast_aumid() -> &'static str {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, REG_DWORD, REG_SZ,
    };

    let (aumid, brand_zh, _) = current_app_notify_identity();
    static REGISTERED: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    REGISTERED.get_or_init(|| {
        let icon_path = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join(aumid)
            .join("toast_icon.png");
        if let Some(parent) = icon_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let icon_bytes: &[u8] = if aumid.contains("cineedrop") {
            include_bytes!("../icons-drop/128x128.png")
        } else {
            include_bytes!("../icons/128x128.png")
        };
        let _ = std::fs::write(&icon_path, icon_bytes);

        let subkey_str = format!("Software\\Classes\\AppUserModelId\\{}", aumid);
        let subkey: Vec<u16> = std::ffi::OsStr::new(&subkey_str)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        unsafe {
            let mut hkey = HKEY::default();
            if RegCreateKeyW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), &mut hkey).is_ok() {
                let set_reg_sz = |k: HKEY, name: &str, val: &str| {
                    let nw: Vec<u16> = std::ffi::OsStr::new(name)
                        .encode_wide()
                        .chain(std::iter::once(0))
                        .collect();
                    let vw: Vec<u16> = std::ffi::OsStr::new(val)
                        .encode_wide()
                        .chain(std::iter::once(0))
                        .collect();
                    let bytes = std::slice::from_raw_parts(
                        vw.as_ptr() as *const u8,
                        vw.len() * std::mem::size_of::<u16>(),
                    );
                    let _ = RegSetValueExW(k, PCWSTR(nw.as_ptr()), 0, REG_SZ, Some(bytes));
                };
                let set_reg_dword = |k: HKEY, name: &str, val: u32| {
                    let nw: Vec<u16> = std::ffi::OsStr::new(name)
                        .encode_wide()
                        .chain(std::iter::once(0))
                        .collect();
                    let _ = RegSetValueExW(
                        k,
                        PCWSTR(nw.as_ptr()),
                        0,
                        REG_DWORD,
                        Some(&val.to_le_bytes()),
                    );
                };
                set_reg_sz(hkey, "DisplayName", brand_zh);
                set_reg_sz(hkey, "IconBackgroundColor", "FF1E293B");
                set_reg_dword(hkey, "ShowInSettings", 1);
                if icon_path.exists() {
                    set_reg_sz(hkey, "IconUri", &icon_path.to_string_lossy());
                }
                let _ = RegCloseKey(hkey);
            }
        }
    });
    aumid
}

#[cfg(target_os = "windows")]
fn run_windows_notification_loop(rx: std::sync::mpsc::Receiver<(String, String)>) {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    use windows::Win32::UI::Shell::{
        ExtractIconW, Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_TIP, NIIF_LARGE_ICON, NIIF_USER,
        NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, LoadIconW, HWND_MESSAGE, IDI_APPLICATION, WINDOW_EX_STYLE, WINDOW_STYLE,
    };

    fn copy_utf16_fixed<const N: usize>(src: &str, dst: &mut [u16; N]) {
        let mut idx = 0usize;
        for ch in src.encode_utf16() {
            if idx + 1 >= N {
                break;
            }
            dst[idx] = ch;
            idx += 1;
        }
        dst[idx] = 0;
    }

    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let (aumid, brand_zh, _) = current_app_notify_identity();
    let _ = ensure_windows_toast_aumid();
    let uid: u32 = if aumid.contains("cineedrop") {
        0xC1ED
    } else {
        0xC1EE
    };

    // Single reusable hidden message window + exe icon so Windows 10 & Windows 11 BOTH display
    // native Action Center notification banners reliably without WinRT unpackaged-AUMID silent drops!
    let (hwnd, icon) = unsafe {
        let class_name: Vec<u16> = std::ffi::OsStr::new("STATIC")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let win_name: Vec<u16> = std::ffi::OsStr::new("CineeNotifyHost")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(win_name.as_ptr()),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            None,
            None,
            None,
        )
        .unwrap_or(HWND::default());
        let icon = if let Ok(exe_path) = std::env::current_exe() {
            let exe_wide: Vec<u16> = exe_path
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let h = ExtractIconW(None, PCWSTR(exe_wide.as_ptr()), 0);
            if !h.0.is_null() && (h.0 as isize) > 1 {
                h
            } else {
                LoadIconW(None, IDI_APPLICATION).unwrap_or_default()
            }
        } else {
            LoadIconW(None, IDI_APPLICATION).unwrap_or_default()
        };
        (hwnd, icon)
    };

    let mut icon_added = false;
    let mut pending_first: Option<(String, String)> = None;

    loop {
        let next_item = if let Some(item) = pending_first.take() {
            Ok(item)
        } else if icon_added {
            match rx.recv_timeout(Duration::from_millis(6200)) {
                Ok(item) => Ok(item),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if !hwnd.0.is_null() {
                        unsafe {
                            let del_nid = NOTIFYICONDATAW {
                                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                                hWnd: hwnd,
                                uID: uid,
                                ..Default::default()
                            };
                            let _ = Shell_NotifyIconW(NIM_DELETE, &del_nid);
                        }
                    }
                    icon_added = false;
                    continue;
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else {
            rx.recv()
        };

        let Ok((title, body)) = next_item else {
            break;
        };
        if hwnd.0.is_null() {
            continue;
        }

        unsafe {
            let mut nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: uid,
                uFlags: NIF_ICON | NIF_TIP | NIF_INFO,
                hIcon: icon,
                hBalloonIcon: icon,
                dwInfoFlags: NIIF_USER | NIIF_LARGE_ICON,
                ..Default::default()
            };
            copy_utf16_fixed(brand_zh, &mut nid.szTip);
            copy_utf16_fixed(&title, &mut nid.szInfoTitle);
            copy_utf16_fixed(&body, &mut nid.szInfo);
            let op = if icon_added { NIM_MODIFY } else { NIM_ADD };
            let ok = Shell_NotifyIconW(op, &nid).as_bool();
            if ok {
                icon_added = true;
            } else if icon_added {
                // Explorer restarted -> re-add icon cleanly
                icon_added = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();
            }
        }
        std::thread::sleep(Duration::from_millis(260));
    }

    if icon_added && !hwnd.0.is_null() {
        unsafe {
            let del_nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: uid,
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_DELETE, &del_nid);
        }
    }
}

#[cfg(all(not(target_os = "windows"), not(any(target_os = "android", target_os = "ios"))))]
fn dispatch_os_notification(title: &str, body: &str) {
    #[cfg(target_os = "macos")]
    {
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};
        use std::ffi::CString;

        let delivered = unsafe {
            let center: *mut AnyObject =
                msg_send![class!(NSUserNotificationCenter), defaultUserNotificationCenter];
            if !center.is_null() {
                let note: *mut AnyObject = msg_send![class!(NSUserNotification), new];
                if !note.is_null() {
                    if let (Ok(ct), Ok(cb)) = (CString::new(title), CString::new(body)) {
                        let ns_title: *mut AnyObject =
                            msg_send![class!(NSString), stringWithUTF8String: ct.as_ptr()];
                        let ns_body: *mut AnyObject =
                            msg_send![class!(NSString), stringWithUTF8String: cb.as_ptr()];
                        let _: () = msg_send![note, setTitle: ns_title];
                        let _: () = msg_send![note, setInformativeText: ns_body];
                        let _: () = msg_send![center, deliverNotification: note];
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            } else {
                false
            }
        };
        if !delivered {
            let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
            let script = format!(
                "display notification \"{}\" with title \"{}\"",
                esc(body),
                esc(title)
            );
            let _ = std::process::Command::new("osascript")
                .args(["-e", &script])
                .output();
        }
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("notify-send")
            .args(["-a", "CineeCatch", title, body])
            .output();
    }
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
    ConnectInfo(remote_addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Body,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let (expected_pin, save_dir_str, auto_apply, my_device_id) = {
        let prof = state.profile.read();
        (
            prof.pin_code.clone(),
            prof.save_dir.clone(),
            prof.auto_apply_clipboard,
            prof.device_id.clone(),
        )
    };
    verify_pin_or_query(&headers, None, &expected_pin)?;

    // Strict target device identity check (Item #6): prevents a file from ever silently landing on the wrong device/instance!
    if let Some(target_id_hdr) = headers
        .get("x-target-id")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        if target_id_hdr != my_device_id {
            return Err((
                StatusCode::CONFLICT,
                format!("目标设备 ID 不匹配 (expected {}, got {})", target_id_hdr, my_device_id),
            ));
        }
    }

    let sender_id_hdr = headers
        .get("x-sender-id")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();

    let sender_name = headers
        .get("x-sender-name")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| urlencoding::decode(s).ok().map(|d| d.into_owned()))
        .unwrap_or_else(|| "LAN Peer".to_string());

    verify_lan_passphrase_auth(&state, &headers, &sender_id_hdr)?;

    if !state.is_sender_allowed(&sender_id_hdr, &sender_name) {
        return Err((
            StatusCode::FORBIDDEN,
            "对方尚未勾选信任本设备，已拒绝接收（请在对方设备列表中勾选确认）".to_string(),
        ));
    }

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

    let batch_id = headers
        .get("x-batch-id")
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string());

    let batch_index = headers
        .get("x-batch-index")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u32>().ok());

    let batch_total = headers
        .get("x-batch-total")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u32>().ok());

    let sender_port_hdr = headers
        .get("x-sender-port")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u16>().ok());

    let is_auto_clip_file = headers
        .get("x-auto-clipboard")
        .and_then(|v| v.to_str().ok())
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false);

    let target_dir_hdr = headers
        .get("x-target-dir")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| urlencoding::decode(s).ok().map(|d| d.into_owned()))
        .filter(|s| !s.trim().is_empty());

    let rel_path_hdr = headers
        .get("x-rel-path")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| urlencoding::decode(s).ok().map(|d| d.into_owned()))
        .filter(|s| !s.trim().is_empty());

    let is_downloads_tag = target_dir_hdr
        .as_deref()
        .map(|s| s == "__DOWNLOADS__" || s.eq_ignore_ascii_case("Downloads"))
        .unwrap_or(false);

    let (save_dir, mut fallback_notice) = resolve_incoming_dest_dir_with_notice(
        &state.app_handle,
        &save_dir_str,
        target_dir_hdr.as_deref(),
    )
    .await;

    // On LAN direct transfer, NO arbitrary file-size cap — ONLY reject >4GB when destination volume is FAT32 or lower!
    if total_bytes > 0 {
        if let Err(fat_err) = check_dest_fat32_limit(&save_dir, total_bytes) {
            return Err((StatusCode::PAYLOAD_TOO_LARGE, fat_err));
        }
    }

    let (dest_path, compat_notice) =
        build_cross_os_dest_path(&save_dir, &safe_name, rel_path_hdr.as_deref());
    if let Some(cn) = compat_notice {
        let _ = state.app_handle.emit("p2p://notice", cn.clone());
        fallback_notice = Some(match fallback_notice {
            Some(prev) => format!("{}；{}", prev, cn),
            None => cn,
        });
    }
    let resume_key_hdr = headers
        .get("x-resume-key")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());

    let requested_resume_offset: u64 = headers
        .get("x-resume-offset")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);

    let part_dir = dest_path.parent().unwrap_or(&save_dir);
    let _ = tokio::fs::create_dir_all(part_dir).await;

    let mut hasher = Sha256::new();
    let mut written: u64 = 0;

    let (part_path, staged_in_temp, raw_out_file) = if let Some(ref rk) = resume_key_hdr {
        // Dedicated LAN breakpoint resume staging file in app_cache_dir/lan_resume/ (v0.45.0 Item #10)
        let rpath = lan_resume_part_path(&state.app_handle, rk);
        if requested_resume_offset > 0 {
            let existing_len = tokio::fs::metadata(&rpath)
                .await
                .map(|m| m.len())
                .unwrap_or(0);
            if existing_len >= requested_resume_offset {
                // Pre-hash already-saved prefix on blocking pool so end-to-end SHA-256 verification remains 100% intact!
                let hash_path = rpath.clone();
                let pre_len = requested_resume_offset;
                let prefix_hasher = tokio::task::spawn_blocking(move || -> Result<Sha256, String> {
                    use std::io::Read;
                    let mut f = std::fs::File::open(&hash_path).map_err(|e| e.to_string())?;
                    let mut h = Sha256::new();
                    let mut buf = vec![0u8; 512 * 1024];
                    let mut rem = pre_len;
                    while rem > 0 {
                        let to_read = (rem as usize).min(buf.len());
                        let n = f.read(&mut buf[..to_read]).map_err(|e| e.to_string())?;
                        if n == 0 {
                            break;
                        }
                        h.update(&buf[..n]);
                        rem -= n as u64;
                    }
                    Ok(h)
                })
                .await
                .ok()
                .and_then(|r| r.ok());
                if let Some(h) = prefix_hasher {
                    hasher = h;
                    written = requested_resume_offset;
                }
            }
        }
        let mut f = tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .open(&rpath)
            .await
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Open LAN resume file failed: {}", e),
                )
            })?;
        let _ = f.set_len(written).await;
        use tokio::io::AsyncSeekExt;
        let _ = f.seek(std::io::SeekFrom::Start(written)).await;
        (rpath, true, f)
    } else {
        let direct_part_path = part_dir.join(format!(".{}.cineecatch_part", uuid::Uuid::new_v4()));
        match tokio::fs::File::create(&direct_part_path).await {
            Ok(f) => (direct_part_path, false, f),
            Err(_) => {
                // On iOS when writing into a Security-Scoped Bookmark folder, stream into temp_dir first
                // then commit atomically through write_file_with_ios_bookmark_support!
                let tmp_p = std::env::temp_dir()
                    .join(format!(".{}.cineecatch_part", uuid::Uuid::new_v4()));
                let f = tokio::fs::File::create(&tmp_p).await.map_err(|e| {
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("Create temp file failed: {}", e),
                    )
                })?;
                (tmp_p, true, f)
            }
        }
    };
    // 1 MB BufWriter eliminates per-packet write syscalls -> full 50-100 MB/s Gigabit LAN disk throughput!
    let mut out_file = tokio::io::BufWriter::with_capacity(1024 * 1024, raw_out_file);

    let transfer_id = headers
        .get("x-transfer-id")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let mut ctrl_rx = state.register_control(&transfer_id);
    if let Some(sp) = sender_port_hdr {
        state.active_lan_remotes.write().insert(
            transfer_id.clone(),
            (remote_addr.ip().to_string(), sp, batch_id.clone()),
        );
    }
    state.incoming_progress.write().insert(
        transfer_id.clone(),
        LanIncomingProgress {
            written,
            total: total_bytes,
            speed_bps: 0,
            done: false,
            file_name: safe_name.clone(),
            batch_id: batch_id.clone(),
            batch_index,
            batch_total,
        },
    );
    // v0.49.0 Item #3: Emit immediate initial incoming progress BEFORE reading stream so even fast/tiny
    // files inside multi-file directories ALWAYS stay strictly synchronized with Sender!
    if !is_auto_clip_file {
        let init_pct = if total_bytes > 0 {
            (written as f32 / total_bytes as f32 * 99.0).min(99.0)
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
                percent: init_pct,
                speed_bps: 0,
                status: "transferring".to_string(),
                batch_id: batch_id.clone(),
                batch_index,
                batch_total,
                channel_label: Some("局域网直连".to_string()),
                status_detail: None,
            },
        );
    }
    let mut stream = body.into_data_stream();
    let initial_resume_written = written;
    let started = Instant::now();
    let mut last_emit = Instant::now();

    loop {
        let ctrl_now = *ctrl_rx.borrow();
        if ctrl_now == TransferControl::Stopped {
            let keep_resume = state.preempted_lan_ids.write().remove(&transfer_id);
            if keep_resume {
                let _ = out_file.flush().await;
            }
            drop(out_file);
            if !keep_resume {
                let _ = tokio::fs::remove_file(&part_path).await;
            } else {
                crate::logger::log_info(
                    "transfer",
                    crate::logger::bi(
                        format!(
                            "局域网接收已优先暂停并保留断点进度：{} ({:.2} MB / {:.2} MB)",
                            safe_name,
                            written as f64 / (1024.0 * 1024.0),
                            total_bytes as f64 / (1024.0 * 1024.0)
                        ),
                        format!(
                            "LAN receive preempt-paused with breakpoint preserved: {} ({} / {} bytes)",
                            safe_name, written, total_bytes
                        ),
                    ),
                );
            }
            state.remove_control(&transfer_id);
            state.active_lan_remotes.write().remove(&transfer_id);
            state.incoming_progress.write().remove(&transfer_id);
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
                    batch_id: batch_id.clone(),
                    batch_index,
                    batch_total,
                    channel_label: Some("局域网直连".to_string()),
                    status_detail: None,
                },
            );
            return Err((StatusCode::GONE, "Cancelled".to_string()));
        }
        if ctrl_now == TransferControl::Paused {
            if !is_auto_clip_file {
                let pct = if total_bytes > 0 {
                    (written as f32 / total_bytes as f32 * 99.0).min(99.0)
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
                        percent: pct,
                        speed_bps: 0,
                        status: "paused".to_string(),
                        batch_id: batch_id.clone(),
                        batch_index,
                        batch_total,
                        channel_label: Some("局域网直连".to_string()),
                        status_detail: None,
                    },
                );
            }
            if ctrl_rx.changed().await.is_err() {
                break;
            }
            continue;
        }

        tokio::select! {
            _ = ctrl_rx.changed() => {
                continue;
            }
            next_chunk = stream.next() => {
                match next_chunk {
                    Some(Ok(chunk)) => {
                        hasher.update(&chunk);
                        out_file.write_all(&chunk).await.map_err(|e| {
                            state.remove_control(&transfer_id);
                            state.active_lan_remotes.write().remove(&transfer_id);
                            (StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
                        })?;
                        written += chunk.len() as u64;

                        let elapsed_now = started.elapsed().as_secs_f64().max(0.05);
                        let delta_written = written.saturating_sub(initial_resume_written);
                        let speed_now = (delta_written as f64 / elapsed_now) as u64;
                        state.incoming_progress.write().insert(
                            transfer_id.clone(),
                            LanIncomingProgress {
                                written,
                                total: total_bytes,
                                speed_bps: speed_now,
                                done: false,
                                file_name: safe_name.clone(),
                                batch_id: batch_id.clone(),
                                batch_index,
                                batch_total,
                            },
                        );

                        if !is_auto_clip_file && last_emit.elapsed() >= Duration::from_millis(120) {
                            let percent = if total_bytes > 0 {
                                (written as f32 / total_bytes as f32 * 99.0).min(99.0)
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
                                    speed_bps: speed_now,
                                    status: "transferring".to_string(),
                                    batch_id: batch_id.clone(),
                                    batch_index,
                                    batch_total,
                                    channel_label: Some("局域网直连".to_string()),
                                    status_detail: None,
                                },
                            );
                            last_emit = Instant::now();
                        }
                    }
                    Some(Err(e)) => {
                        let keep_resume = state.preempted_lan_ids.write().remove(&transfer_id);
                        state.remove_control(&transfer_id);
                        state.active_lan_remotes.write().remove(&transfer_id);
                        state.incoming_progress.write().remove(&transfer_id);
                        if keep_resume {
                            let _ = out_file.flush().await;
                        }
                        drop(out_file);
                        if !keep_resume {
                            let _ = tokio::fs::remove_file(&part_path).await;
                        }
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
                                batch_id: batch_id.clone(),
                                batch_index,
                                batch_total,
                                channel_label: Some("局域网直连".to_string()),
                                status_detail: None,
                            },
                        );
                        return Err((StatusCode::BAD_REQUEST, format!("Stream interrupted: {}", e)));
                    }
                    None => break,
                }
            }
        }
    }

    state.remove_control(&transfer_id);
    state.active_lan_remotes.write().remove(&transfer_id);
    out_file
        .flush()
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    drop(out_file);

    if total_bytes > 0 && written != total_bytes {
        state.incoming_progress.write().remove(&transfer_id);
        let _ = tokio::fs::remove_file(&part_path).await;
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
                batch_id: batch_id.clone(),
                batch_index,
                batch_total,
                channel_label: Some("局域网直连".to_string()),
                status_detail: None,
            },
        );
        return Err((
            StatusCode::BAD_REQUEST,
            format!("Incomplete file stream ({} / {} bytes)", written, total_bytes),
        ));
    }

    if !expected_sha256.is_empty() {
        let actual_sha = hex::encode(hasher.finalize());
        if !actual_sha.eq_ignore_ascii_case(&expected_sha256) {
            state.incoming_progress.write().remove(&transfer_id);
            let _ = tokio::fs::remove_file(&part_path).await;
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
                    status: "error".to_string(),
                    batch_id: batch_id.clone(),
                    batch_index,
                    batch_total,
                    channel_label: Some("局域网直连".to_string()),
                    status_detail: Some("文件 SHA-256 校验失败".to_string()),
                },
            );
            return Err((
                StatusCode::BAD_REQUEST,
                "SHA-256 checksum mismatch".to_string(),
            ));
        }
    }

    let final_dest_path = if staged_in_temp || cfg!(target_os = "ios") {
        let Some(actual) = commit_temp_file_with_ios_bookmark_support(
            &state.app_handle,
            &part_path,
            &dest_path,
            is_downloads_tag,
        )
        .await
        else {
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                "Finalize file into target folder failed".to_string(),
            ));
        };
        actual
    } else {
        tokio::fs::rename(&part_path, &dest_path)
            .await
            .map_err(|e| {
                let _ = std::fs::remove_file(&part_path);
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Finalize file failed: {}", e),
                )
            })?;
        dest_path.clone()
    };

    let saved_str = clean_display_path(&final_dest_path);
    if !is_auto_clip_file {
        maybe_save_to_mobile_photo_library(
            &state.app_handle,
            &final_dest_path,
            is_photos_target_tag(target_dir_hdr.as_deref()),
        );
    }

    // On iOS, when Downloads tag targeted iCloud Drive but sideloaded sandbox blocked direct write,
    // offer native iCloud Drive Export sheet so 1 tap places it in iCloud Drive -> Downloads! (Item #11)
    #[cfg(target_os = "ios")]
    if !staged_in_temp && is_downloads_tag && !is_auto_clip_file {
        let (_, used_fallback) = resolve_os_downloads_dir_with_flag(&state.app_handle);
        if used_fallback {
            ios_offer_icloud_downloads_export(&state.app_handle, &final_dest_path);
        }
    }
    #[cfg(not(target_os = "ios"))]
    let _ = is_downloads_tag;

    if is_auto_clip_file {
        if auto_apply {
            state.suppress_outbound_sync(Duration::from_millis(3000));
            let _ = write_files_clipboard_internal(
                &state.app_handle,
                std::slice::from_ref(&final_dest_path),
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
        let final_speed = (written as f64 / elapsed) as u64;
        state.incoming_progress.write().insert(
            transfer_id.clone(),
            LanIncomingProgress {
                written,
                total: written.max(total_bytes),
                speed_bps: final_speed,
                done: true,
                file_name: safe_name.clone(),
                batch_id: batch_id.clone(),
                batch_index,
                batch_total,
            },
        );
        let cleanup_state = state.clone();
        let cleanup_tid = transfer_id.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_secs(10)).await;
            cleanup_state.incoming_progress.write().remove(&cleanup_tid);
        });

        let _ = state.app_handle.emit(
            "p2p://progress",
            TransferProgressPayload {
                transfer_id,
                file_name: safe_name.clone(),
                direction: "incoming".to_string(),
                transferred_bytes: written,
                total_bytes: written.max(total_bytes),
                percent: 100.0,
                speed_bps: final_speed,
                status: "completed".to_string(),
                batch_id: batch_id.clone(),
                batch_index,
                batch_total,
                channel_label: Some("局域网直连".to_string()),
                status_detail: None,
            },
        );

        state.record_batch_commit(
            batch_id.as_deref(),
            &safe_name,
            rel_path_hdr.as_deref(),
            written,
            if expected_sha256.is_empty() {
                None
            } else {
                Some(expected_sha256.clone())
            },
            saved_str.clone(),
        );
        crate::logger::log_info(
            "transfer",
            crate::logger::bi(
                format!(
                    "局域网直连接收完成：{}（来自「{}」，{:.2} MB → {}）",
                    safe_name,
                    sender_name,
                    written as f64 / (1024.0 * 1024.0),
                    saved_str
                ),
                format!(
                    "LAN direct receive completed: {} (from {}, {:.2} MB -> {})",
                    safe_name,
                    sender_name,
                    written as f64 / (1024.0 * 1024.0),
                    saved_str
                ),
            ),
        );

        state.push_or_merge_file_history(
            batch_id,
            batch_total,
            "incoming",
            &sender_name,
            &safe_name,
            saved_str.clone(),
            written,
        );
    }

    Ok(Json(serde_json::json!({
        "ok": true,
        "receiver_id": my_device_id,
        "saved_path": saved_str,
        "bytes": written,
        "notice": fallback_notice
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
    let my_auth_hash = state.expected_lan_auth_token();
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
            blocked_peers: state.get_blocked_peers_vec(),
            auth_hash: my_auth_hash,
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
        let mut interval = tokio::time::interval(Duration::from_secs(5));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            interval.tick().await;
            broadcast_presence_once(&send_sock, &send_state).await;
        }
    });

    // Real-time LAN offline watchdog: emits `p2p://peers-updated` the instant a LAN peer times out!
    // v0.36.0 Idle optimization: 8s interval + skip write-lock completely when peer map is empty!
    let wd_state = state.clone();
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(8));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut last_count = 0usize;
        loop {
            interval.tick().await;
            if wd_state.peers.read().is_empty() && last_count == 0 {
                continue;
            }
            let now_list = wd_state.list_peers();
            if now_list.len() != last_count {
                last_count = now_list.len();
                let _ = wd_state.app_handle.emit("p2p://peers-updated", now_list);
            }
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
                // Strict LAN passphrase isolation (v0.43.0 Item #14):
                // Devices on the same Wi-Fi with DIFFERENT passphrases NEVER see or leak info to each other!
                let my_auth = state.expected_lan_auth_token();
                if !my_auth.is_empty() && pkt.auth_hash != my_auth {
                    continue;
                }
                let ip_str = remote.ip().to_string();
                let incoming_blocked: HashSet<String> = pkt.blocked_peers.into_iter().collect();
                let changed = {
                    let mut peers = state.peers.write();
                    let prev_blocked = peers.get(&pkt.device_id).map(|e| e.blocked_peers.clone());
                    let existed = prev_blocked.is_some();
                    let blocked_changed = prev_blocked.as_ref() != Some(&incoming_blocked);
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
                            blocked_peers: incoming_blocked,
                        },
                    );
                    !existed || blocked_changed
                };
                if changed {
                    let _ = state.app_handle.emit("p2p://peers-updated", state.list_peers());
                }
            }
        }
    }
}

/// Zero-interference OS clipboard watcher!
/// On Windows, uses `GetClipboardSequenceNumber()` which NEVER opens/locks the global clipboard
/// unless the user actually pressed Ctrl+C, completely eliminating any interference with system copy/paste!
/// Only syncs to peers currently checked (`selected_sync_peers`) in the Connected Devices list!
async fn start_clipboard_auto_sync(
    state: Arc<P2pState>,
    cloud_state: Arc<crate::cloud_room::CloudRoomState>,
) {
    // On iOS 16+, polling UIPasteboard in a timer triggers the OS "CineeCatch pasted from ..." banner
    // every second! Instead, iOS triggers a single one-shot `p2p_sync_clipboard_once` on foreground focus.
    #[cfg(target_os = "ios")]
    {
        let _ = (state, cloud_state);
        return;
    }

    #[cfg(not(target_os = "ios"))]
    {
    // v0.36.0 Ultra-Low-Power Clipboard Watcher:
    // Checks zero-lock OS clipboard sequence integer FIRST (~0.5us) BEFORE locking peer maps or cloning cloud status!
    // Result: ~0.00% idle CPU usage and silent fans!
    let poll_ms = if cfg!(any(target_os = "windows", target_os = "macos")) {
        800
    } else {
        1800
    };
    let mut interval = tokio::time::interval(Duration::from_millis(poll_ms));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        interval.tick().await;

        if Instant::now() < *state.suppress_auto_sync_until.read() {
            *state.last_clipboard_seq.write() = get_clipboard_sequence_number();
            continue;
        }

        // Fast-path #1: If OS provides zero-lock sequence counter (Windows/macOS) and it hasn't changed,
        // sleep immediately with ZERO heap allocations and ZERO peer/cloud lock contention!
        if let Some(seq) = get_clipboard_sequence_number() {
            if *state.last_clipboard_seq.read() == Some(seq) {
                continue;
            }
        }

        // Fast-path #2: Check if auto-sync is enabled AND at least one peer is checked
        let (auto_sync, dev_name) = {
            let p = state.profile.read();
            (p.auto_sync_clipboard, p.device_name.clone())
        };
        if !auto_sync || state.selected_sync_peers.read().is_empty() {
            *state.last_clipboard_seq.write() = get_clipboard_sequence_number();
            continue;
        }

        let selected_ids: HashSet<String> = state.selected_sync_peers.read().clone();
        let lan_targets: Vec<PeerDevice> = state
            .list_peers()
            .into_iter()
            .filter(|p| selected_ids.contains(&p.device_id) && p.peer_checked_me)
            .collect();
        let cloud_targets: Vec<String> = {
            let cloud_status = cloud_state.get_status();
            if cloud_status.connected {
                cloud_status
                    .peers
                    .into_iter()
                    .filter(|cp| cp.online && selected_ids.contains(&cp.device_id) && cp.peer_checked_me)
                    .map(|cp| cp.device_id)
                    .collect()
            } else {
                Vec::new()
            }
        };

        let has_checked_peers = !lan_targets.is_empty() || !cloud_targets.is_empty();
        if !has_checked_peers {
            *state.last_clipboard_seq.write() = get_clipboard_sequence_number();
            continue;
        }

        // Wait 420ms so the source app finishes writing all formats & releases OpenClipboard
        if let Some(seq) = get_clipboard_sequence_number() {
            tokio::time::sleep(Duration::from_millis(420)).await;
            if is_clipboard_busy() {
                continue;
            }
            let seq_after = get_clipboard_sequence_number();
            if seq_after != Some(seq) {
                continue;
            }
            *state.last_clipboard_seq.write() = seq_after;
        } else if is_clipboard_busy() {
            continue;
        }

        let prev_fp = state.last_clipboard_fingerprint.read().clone();
        let app_for_clip = state.app_handle.clone();
        let detected = match tokio::task::spawn_blocking(move || {
            detect_clipboard_change(&app_for_clip, Some(&prev_fp))
        })
        .await
        .ok()
        .flatten()
        {
            Some(d) => d,
            None => continue,
        };

        *state.last_clipboard_fingerprint.write() = detected.fingerprint().to_string();
        state.update_live_clipboard(detected.to_live_state(&dev_name, "auto_synced"));

        let _ = dispatch_detected_clipboard(
            &state,
            &cloud_state,
            &detected,
            &lan_targets,
            Some(&cloud_targets),
            true,
            None,
        )
        .await;
    }
    }
}

/// One-shot clipboard sync triggered on iOS foreground focus (eliminates endless iOS "粘贴自" banners!)
#[tauri::command]
pub async fn p2p_sync_clipboard_once(
    p2p: tauri::State<'_, Arc<P2pState>>,
    cloud: tauri::State<'_, Arc<crate::cloud_room::CloudRoomState>>,
) -> Result<bool, String> {
    if Instant::now() < *p2p.suppress_auto_sync_until.read() {
        return Ok(false);
    }
    let (auto_sync, dev_name) = {
        let p = p2p.profile.read();
        (p.auto_sync_clipboard, p.device_name.clone())
    };
    if !auto_sync {
        return Ok(false);
    }
    let prev_fp = p2p.last_clipboard_fingerprint.read().clone();
    let Some(detected) = detect_clipboard_change(&p2p.app_handle, Some(&prev_fp)) else {
        return Ok(false);
    };
    *p2p.last_clipboard_fingerprint.write() = detected.fingerprint().to_string();

    let selected_ids: HashSet<String> = p2p.selected_sync_peers.read().clone();
    let lan_targets: Vec<PeerDevice> = p2p
        .list_peers()
        .into_iter()
        .filter(|p| selected_ids.contains(&p.device_id) && p.peer_checked_me)
        .collect();
    let cloud_status = cloud.get_status();
    let cloud_targets: Vec<String> = if cloud_status.connected {
        cloud_status
            .peers
            .into_iter()
            .filter(|cp| cp.online && selected_ids.contains(&cp.device_id) && cp.peer_checked_me)
            .map(|cp| cp.device_id)
            .collect()
    } else {
        Vec::new()
    };
    let has_checked = !lan_targets.is_empty() || !cloud_targets.is_empty();
    p2p.update_live_clipboard(
        detected.to_live_state(&dev_name, if has_checked { "auto_synced" } else { "local" }),
    );
    if has_checked {
        let _ = dispatch_detected_clipboard(
            p2p.inner(),
            cloud.inner(),
            &detected,
            &lan_targets,
            Some(&cloud_targets),
            true,
            None,
        )
        .await;
        return Ok(true);
    }
    Ok(false)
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
                }
            }
        }

        DetectedClipboard::Files {
            paths, total_bytes, ..
        } => {
            if is_auto_sync && *total_bytes > MAX_AUTO_SYNC_FILE_BYTES {
                return Ok(0);
            }
            let batch_id = if !is_auto_sync && paths.len() > 1 {
                Some(uuid::Uuid::new_v4().to_string())
            } else {
                None
            };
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
                        batch_id.clone(),
                        None,
                    )
                    .await?;
                    sent_count += 1;
                }
                if cloud_state.is_connected() {
                    if let Some(cids) = cloud_target_ids {
                        for cid in cids {
                            cloud_state
                                .send_file_internal(
                                    fp_str.clone(),
                                    Some(cid.clone()),
                                    "跨网设备".to_string(),
                                    is_auto_sync,
                                    batch_id.clone(),
                                    None,
                                )
                                .await?;
                            sent_count += 1;
                        }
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
    let auth_tok = state.expected_lan_auth_token();
    if !auth_tok.is_empty() {
        req = req.header("x-cinee-auth", auth_tok);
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
            timestamp: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            direction: "outgoing".to_string(),
            peer_name: peer_name.to_string(),
            kind: if kind == "html" { "text" } else { kind }.to_string(),
            summary,
            text_content: text,
            image_base64,
            file_path: None,
            file_paths: Vec::new(),
            batch_id: None,
            size_bytes,
        });
    }

    Ok(())
}

/// Normalize local paths & `file://` URIs (including percent-encoded iOS/macOS paths)
pub fn normalize_local_file_path(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("file://") {
        let decoded = urlencoding::decode(rest)
            .map(|c| c.into_owned())
            .unwrap_or_else(|_| rest.to_string());
        #[cfg(target_os = "windows")]
        let clean = decoded.trim_start_matches('/').to_string();
        #[cfg(not(target_os = "windows"))]
        let clean = if decoded.starts_with('/') {
            decoded
        } else {
            format!("/{}", decoded)
        };
        return PathBuf::from(clean);
    }
    let direct = PathBuf::from(trimmed);
    if direct.exists() {
        return direct;
    }
    if let Ok(decoded) = urlencoding::decode(trimmed) {
        let dec_path = PathBuf::from(decoded.as_ref());
        if dec_path.exists() {
            return dec_path;
        }
    }
    direct
}

#[allow(clippy::too_many_arguments)]
pub async fn send_file_to_peer_inner(
    p2p: &Arc<P2pState>,
    ip: &str,
    port: u16,
    peer_name: &str,
    file_path: &str,
    pin_code: Option<String>,
    is_auto_sync: bool,
    batch_id: Option<String>,
    target_dir: Option<String>,
) -> Result<(), String> {
    send_file_to_peer_with_target(
        p2p,
        ip,
        port,
        peer_name,
        None,
        file_path,
        None,
        pin_code,
        is_auto_sync,
        batch_id,
        None,
        None,
        target_dir,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn send_file_to_peer_with_target(
    p2p: &Arc<P2pState>,
    ip: &str,
    port: u16,
    peer_name: &str,
    expected_target_id: Option<&str>,
    file_path: &str,
    rel_path: Option<&str>,
    pin_code: Option<String>,
    is_auto_sync: bool,
    batch_id: Option<String>,
    batch_index: Option<u32>,
    batch_total: Option<u32>,
    target_dir: Option<String>,
) -> Result<(), String> {
    let path = normalize_local_file_path(file_path);
    let total_bytes = tokio::fs::metadata(&path)
        .await
        .map_err(|e| format!("无法读取待发送文件信息: {}", e))?
        .len();
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file.bin")
        .to_string();

    // v0.43.0 Item #1: Pre-transfer destination directory permission & FAT32 preflight BEFORE hashing/streaming!
    if !is_auto_sync {
        let (sid_pre, sname_pre) = {
            let prof = p2p.profile.read();
            (prof.device_id.clone(), prof.device_name.clone())
        };
        let pre_url = format!("http://{}:{}/api/v1/preflight-dest", ip, port);
        let auth_tok = p2p.expected_lan_auth_token();
        let mut pre_req = shared_lan_http_client()
            .post(&pre_url)
            .timeout(Duration::from_secs(4))
            .header("x-sender-id", &sid_pre)
            .header("x-sender-name", urlencoding::encode(&sname_pre).as_ref())
            .json(&PreflightDestRequest {
                target_dir: target_dir.clone(),
                total_bytes,
                file_name: Some(file_name.clone()),
            });
        if !auth_tok.is_empty() {
            pre_req = pre_req.header("x-cinee-auth", auth_tok);
        }
        if let Ok(resp) = pre_req.send().await {
            if resp.status().is_success() {
                if let Ok(pf) = resp.json::<PreflightDestResponse>().await {
                    if !pf.ok {
                        return Err(pf.error.unwrap_or_else(|| {
                            "接收端目标目录无写入权限或不可用，已提前取消传输".to_string()
                        }));
                    }
                }
            } else if resp.status() == reqwest::StatusCode::FORBIDDEN {
                let txt = resp.text().await.unwrap_or_default();
                return Err(if txt.trim().is_empty() {
                    "配对口令不匹配，对方拒绝接收".to_string()
                } else {
                    txt
                });
            }
        }
    }

    // Zero-RAM streaming SHA-256 on blocking pool -> supports unlimited multi-GB LAN transfers without OOM!
    let sha_path = path.clone();
    let file_sha256 = tokio::task::spawn_blocking(move || -> Result<String, String> {
        use std::io::Read;
        let mut f =
            std::fs::File::open(&sha_path).map_err(|e| format!("无法打开待发送文件: {}", e))?;
        let mut sha_hasher = Sha256::new();
        let mut buf = vec![0u8; 1024 * 1024];
        loop {
            let n = f
                .read(&mut buf)
                .map_err(|e| format!("无法读取待发送文件: {}", e))?;
            if n == 0 {
                break;
            }
            sha_hasher.update(&buf[..n]);
        }
        Ok(hex::encode(sha_hasher.finalize()))
    })
    .await
    .map_err(|e| format!("SHA-256 计算失败: {}", e))??;

    let (sender_id, sender_name, local_pin, my_http_port) = {
        let prof = p2p.profile.read();
        (
            prof.device_id.clone(),
            prof.device_name.clone(),
            prof.pin_code.clone(),
            prof.http_port,
        )
    };
    let pin_to_use = pin_code.filter(|p| !p.is_empty()).unwrap_or(local_pin);

    let transfer_id = uuid::Uuid::new_v4().to_string();

    // v0.45.0 Item #10: Deterministic LAN resume key + instant offset query for seamless preempt-pause breakpoint resume!
    let lan_resume_key = {
        let mut h = Sha256::new();
        h.update(file_name.as_bytes());
        h.update(b":");
        h.update(total_bytes.to_le_bytes());
        h.update(b":");
        h.update(file_sha256.as_bytes());
        hex::encode(h.finalize())[..20].to_string()
    };
    let mut resume_offset: u64 = 0;
    if !is_auto_sync && total_bytes > 512 * 1024 {
        let off_url = format!("http://{}:{}/api/v1/resume-offset/{}", ip, port, lan_resume_key);
        let auth_tok_off = p2p.expected_lan_auth_token();
        let mut off_req = shared_lan_http_client()
            .get(&off_url)
            .timeout(Duration::from_millis(1200));
        if !auth_tok_off.is_empty() {
            off_req = off_req.header("x-cinee-auth", auth_tok_off);
        }
        if let Ok(resp) = off_req.send().await {
            if resp.status().is_success() {
                if let Ok(v) = resp.json::<serde_json::Value>().await {
                    let off = v.get("offset").and_then(|x| x.as_u64()).unwrap_or(0);
                    if off > 0 && off < total_bytes {
                        resume_offset = off;
                        crate::logger::log_info(
                            "transfer",
                            crate::logger::bi(
                                format!(
                                    "局域网断点续传命中：「{}」从 {:.2} MB / {:.2} MB ({:.1}%) 处继续传输",
                                    file_name,
                                    resume_offset as f64 / (1024.0 * 1024.0),
                                    total_bytes as f64 / (1024.0 * 1024.0),
                                    (resume_offset as f64 / total_bytes as f64) * 100.0
                                ),
                                format!(
                                    "LAN breakpoint resume hit for '{}': continuing from {} / {} bytes",
                                    file_name, resume_offset, total_bytes
                                ),
                            ),
                        );
                        let init_pct = ((resume_offset as f32 / total_bytes as f32) * 99.0).min(99.0);
                        let _ = p2p.app_handle.emit(
                            "p2p://progress",
                            TransferProgressPayload {
                                transfer_id: transfer_id.clone(),
                                file_name: file_name.clone(),
                                direction: "outgoing".to_string(),
                                transferred_bytes: resume_offset,
                                total_bytes,
                                percent: init_pct,
                                speed_bps: 0,
                                status: "transferring".to_string(),
                                batch_id: batch_id.clone(),
                                batch_index,
                                batch_total,
                                channel_label: Some("局域网直连".to_string()),
                                status_detail: Some(format!("已从断点 {:.1}% 恢复续传…", init_pct)),
                            },
                        );
                    }
                }
            }
        }
    }

    // v0.49.0 Item #3: Emit immediate initial outgoing LAN progress (even when resume_offset==0)
    // so Sender & Receiver start their bars at the exact same moment!
    if !is_auto_sync && resume_offset == 0 {
        let _ = p2p.app_handle.emit(
            "p2p://progress",
            TransferProgressPayload {
                transfer_id: transfer_id.clone(),
                file_name: file_name.clone(),
                direction: "outgoing".to_string(),
                transferred_bytes: 0,
                total_bytes,
                percent: 0.0,
                speed_bps: 0,
                status: "transferring".to_string(),
                batch_id: batch_id.clone(),
                batch_index,
                batch_total,
                channel_label: Some("局域网直连".to_string()),
                status_detail: None,
            },
        );
    }

    let mut ctrl_rx = p2p.register_control(&transfer_id);
    p2p.active_lan_remotes.write().insert(
        transfer_id.clone(),
        (ip.to_string(), port, batch_id.clone()),
    );
    let mut stream_ctrl_rx = ctrl_rx.clone();

    let progress_id = transfer_id.clone();
    let progress_name = file_name.clone();
    let feed_batch_id = batch_id.clone();
    let app_handle = p2p.app_handle.clone();
    let receiver_synced = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let receiver_legacy_404 = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let receiver_synced_feeder = receiver_synced.clone();
    let receiver_legacy_feeder = receiver_legacy_404.clone();

    let (chunk_tx, chunk_rx) =
        tokio::sync::mpsc::channel::<Result<bytes::Bytes, std::io::Error>>(16);

    // Pausable & cancellable zero-RAM 1MB disk chunk feeder task for full-speed multi-GB LAN HTTP streaming
    let feed_path = path.clone();
    let feed_resume_offset = resume_offset;
    tauri::async_runtime::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncSeekExt};
        let Ok(mut file) = tokio::fs::File::open(&feed_path).await else {
            return;
        };
        if feed_resume_offset > 0 {
            let _ = file.seek(std::io::SeekFrom::Start(feed_resume_offset)).await;
        }
        let mut sent_bytes: u64 = feed_resume_offset;
        let started = Instant::now();
        let mut last_emit = Instant::now();
        let mut read_buf = vec![0u8; 1024 * 1024];

        loop {
            let n = match file.read(&mut read_buf).await {
                Ok(0) => break,
                Ok(n) => n,
                Err(_) => return,
            };
            let slice_bytes = bytes::Bytes::copy_from_slice(&read_buf[..n]);
            loop {
                let ctrl_now = *stream_ctrl_rx.borrow();
                match ctrl_now {
                    TransferControl::Running => break,
                    TransferControl::Stopped => return,
                    TransferControl::Paused => {
                        if !is_auto_sync {
                            let pct = if total_bytes > 0 {
                                (sent_bytes as f32 / total_bytes as f32 * 99.0).min(99.0)
                            } else {
                                0.0
                            };
                            let _ = app_handle.emit(
                                "p2p://progress",
                                TransferProgressPayload {
                                    transfer_id: progress_id.clone(),
                                    file_name: progress_name.clone(),
                                    direction: "outgoing".to_string(),
                                    transferred_bytes: sent_bytes,
                                    total_bytes,
                                    percent: pct,
                                    speed_bps: 0,
                                    status: "paused".to_string(),
                                    batch_id: feed_batch_id.clone(),
                                    batch_index,
                                    batch_total,
                                    channel_label: Some("局域网直连".to_string()),
                                    status_detail: None,
                                },
                            );
                        }
                        if stream_ctrl_rx.changed().await.is_err() {
                            return;
                        }
                    }
                }
            }

            let chunk_len = slice_bytes.len() as u64;
            if chunk_tx.send(Ok(slice_bytes)).await.is_err() {
                return;
            }
            sent_bytes += chunk_len;
            // Only emit local fallback progress if receiver explicitly returned 404 (ancient pre-v0.23 peer)!
            // On all v0.23+ peers, ONLY receiver's actual written bytes drive BOTH progress bars 1:1! (Item #9)
            if !is_auto_sync
                && receiver_legacy_feeder.load(std::sync::atomic::Ordering::Relaxed)
                && !receiver_synced_feeder.load(std::sync::atomic::Ordering::Relaxed)
                && (last_emit.elapsed() >= Duration::from_millis(160) || sent_bytes >= total_bytes)
            {
                let elapsed = started.elapsed().as_secs_f64().max(0.05);
                let speed_bps = (sent_bytes as f64 / elapsed) as u64;
                let percent = if total_bytes > 0 {
                    (sent_bytes as f32 / total_bytes as f32 * 95.0).min(95.0)
                } else {
                    95.0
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
                        batch_id: feed_batch_id.clone(),
                        batch_index,
                        batch_total,
                        channel_label: Some("局域网直连".to_string()),
                        status_detail: None,
                    },
                );
                last_emit = Instant::now();
            }
        }
    });

    // Strict 1:1 Receiver-Driven Progress Poller (Item #9): polls receiver's actual written bytes every 80ms!
    let (poll_stop_tx, mut poll_stop_rx) = watch::channel(false);
    if !is_auto_sync {
        let poll_url = format!("http://{}:{}/api/v1/transfer-progress/{}", ip, port, transfer_id);
        let poll_app = p2p.app_handle.clone();
        let poll_tid = transfer_id.clone();
        let poll_fname = file_name.clone();
        let poll_bid = batch_id.clone();
        let poll_synced = receiver_synced.clone();
        let poll_legacy = receiver_legacy_404.clone();
        let poll_ctrl = ctrl_rx.clone();
        tauri::async_runtime::spawn(async move {
            let Ok(poll_client) = reqwest::Client::builder()
                .no_proxy()
                .timeout(Duration::from_millis(600))
                .build()
            else {
                return;
            };
            let mut not_found_count = 0u32;
            loop {
                tokio::select! {
                    _ = poll_stop_rx.changed() => break,
                    _ = tokio::time::sleep(Duration::from_millis(80)) => {
                        if *poll_ctrl.borrow() == TransferControl::Paused {
                            continue;
                        }
                        if let Ok(r) = poll_client.get(&poll_url).send().await {
                            if r.status() == reqwest::StatusCode::NOT_FOUND {
                                not_found_count += 1;
                                if not_found_count >= 5 {
                                    poll_legacy.store(true, std::sync::atomic::Ordering::Relaxed);
                                }
                            } else if r.status().is_success() {
                                if let Ok(v) = r.json::<serde_json::Value>().await {
                                    let written = v.get("written").and_then(|x| x.as_u64()).unwrap_or(0);
                                    let tot = v.get("total").and_then(|x| x.as_u64()).unwrap_or(total_bytes).max(1);
                                    let spd = v.get("speed_bps").and_then(|x| x.as_u64()).unwrap_or(0);
                                    let done = v.get("done").and_then(|x| x.as_bool()).unwrap_or(false);
                                    poll_synced.store(true, std::sync::atomic::Ordering::Relaxed);
                                    let pct = if done {
                                        100.0
                                    } else {
                                        (written as f32 / tot as f32 * 99.0).min(99.0)
                                    };
                                    let _ = poll_app.emit(
                                        "p2p://progress",
                                        TransferProgressPayload {
                                            transfer_id: poll_tid.clone(),
                                            file_name: poll_fname.clone(),
                                            direction: "outgoing".to_string(),
                                            transferred_bytes: written.min(tot),
                                            total_bytes: tot,
                                            percent: pct,
                                            speed_bps: spd,
                                            status: if done { "completed".to_string() } else { "transferring".to_string() },
                                            batch_id: poll_bid.clone(),
                                            batch_index,
                                            batch_total,
                                            channel_label: Some("局域网直连".to_string()),
                                            status_detail: None,
                                        },
                                    );
                                    if done {
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        });
    }

    let body_stream = tokio_stream::wrappers::ReceiverStream::new(chunk_rx);
    let url = format!("http://{}:{}/api/v1/file", ip, port);
    let client = shared_lan_http_client();
    let auth_tok = p2p.expected_lan_auth_token();

    let remaining_content_len = total_bytes.saturating_sub(resume_offset);
    let mut req = client
        .post(&url)
        .header("x-sender-id", &sender_id)
        .header("x-sender-name", urlencoding::encode(&sender_name).as_ref())
        .header("x-sender-port", my_http_port.to_string())
        .header("x-transfer-id", &transfer_id)
        .header("x-file-name", urlencoding::encode(&file_name).as_ref())
        .header("x-file-size", total_bytes.to_string())
        .header("x-file-sha256", file_sha256)
        .header("x-resume-key", &lan_resume_key)
        .header("x-resume-offset", resume_offset.to_string())
        .header("x-auto-clipboard", if is_auto_sync { "1" } else { "0" })
        .header("content-length", remaining_content_len.to_string())
        .body(reqwest::Body::wrap_stream(body_stream));

    if !auth_tok.is_empty() {
        req = req.header("x-cinee-auth", &auth_tok);
    }

    if let Some(tid) = expected_target_id.filter(|s| !s.trim().is_empty()) {
        req = req.header("x-target-id", tid);
    }
    if let Some(rp) = rel_path.filter(|s| !s.trim().is_empty()) {
        req = req.header("x-rel-path", urlencoding::encode(rp.trim()).as_ref());
    }

    if let Some(ref bid) = batch_id {
        req = req.header("x-batch-id", bid);
    }
    if let Some(bi) = batch_index {
        req = req.header("x-batch-index", bi.to_string());
    }
    if let Some(bt) = batch_total {
        req = req.header("x-batch-total", bt.to_string());
    }
    if let Some(ref td) = target_dir {
        if !td.trim().is_empty() {
            req = req.header("x-target-dir", urlencoding::encode(td.trim()).as_ref());
        }
    }
    if !pin_to_use.is_empty() {
        req = req.header("x-cineecatch-pin", pin_to_use);
    }

    let started = Instant::now();
    let send_fut = req.send();
    tokio::pin!(send_fut);

    let resp = loop {
        tokio::select! {
            _ = ctrl_rx.changed() => {
                if *ctrl_rx.borrow() == TransferControl::Stopped {
                    let _ = poll_stop_tx.send(true);
                    p2p.remove_control(&transfer_id);
                    p2p.active_lan_remotes.write().remove(&transfer_id);
                    // Synchronously notify receiver over LAN HTTP so receiver clears its progress bar immediately!
                    let control_url = format!("http://{}:{}/api/v1/control/{}", ip, port, transfer_id);
                    let bid_for_stop = batch_id.clone();
                    let stop_auth = auth_tok.clone();
                    tauri::async_runtime::spawn(async move {
                        let mut r = shared_lan_http_client()
                            .post(&control_url)
                            .timeout(Duration::from_millis(1200));
                        if !stop_auth.is_empty() {
                            r = r.header("x-cinee-auth", stop_auth);
                        }
                        let _ = r
                            .json(&RemoteControlRequest {
                                action: "stop".to_string(),
                                batch_id: bid_for_stop,
                            })
                            .send()
                            .await;
                    });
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
                            batch_id: batch_id.clone(),
                            batch_index,
                            batch_total,
                            channel_label: Some("局域网直连".to_string()),
                            status_detail: None,
                        },
                    );
                    return Err("传输已停止".to_string());
                }
            }
            r = &mut send_fut => {
                break r.map_err(|e| {
                    let _ = poll_stop_tx.send(true);
                    p2p.remove_control(&transfer_id);
                    p2p.active_lan_remotes.write().remove(&transfer_id);
                    // v0.49.0 Item #3: Clean BOTH Sender & Receiver immediately on LAN failure so zero phantom bar lingers!
                    let _ = p2p.app_handle.emit(
                        "p2p://progress",
                        TransferProgressPayload {
                            transfer_id: transfer_id.clone(),
                            file_name: file_name.clone(),
                            direction: "outgoing".to_string(),
                            transferred_bytes: 0,
                            total_bytes,
                            percent: 0.0,
                            speed_bps: 0,
                            status: "cancelled".to_string(),
                            batch_id: None,
                            batch_index,
                            batch_total,
                            channel_label: Some("局域网直连".to_string()),
                            status_detail: None,
                        },
                    );
                    let control_url = format!("http://{}:{}/api/v1/control/{}", ip, port, transfer_id);
                    let stop_auth = auth_tok.clone();
                    tauri::async_runtime::spawn(async move {
                        let mut r = shared_lan_http_client()
                            .post(&control_url)
                            .timeout(Duration::from_millis(800));
                        if !stop_auth.is_empty() {
                            r = r.header("x-cinee-auth", stop_auth);
                        }
                        let _ = r
                            .json(&RemoteControlRequest {
                                action: "stop".to_string(),
                                batch_id: None,
                            })
                            .send()
                            .await;
                    });
                    format!("文件传输失败: {}", e)
                })?;
            }
        }
    };

    let _ = poll_stop_tx.send(true);
    p2p.remove_control(&transfer_id);
    p2p.active_lan_remotes.write().remove(&transfer_id);

    if resp.status() == reqwest::StatusCode::GONE {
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
                batch_id: batch_id.clone(),
                batch_index,
                batch_total,
                channel_label: Some("局域网直连".to_string()),
                status_detail: None,
            },
        );
        return Err("对方已停止传输".to_string());
    }

    if !resp.status().is_success() {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        let _ = p2p.app_handle.emit(
            "p2p://progress",
            TransferProgressPayload {
                transfer_id: transfer_id.clone(),
                file_name: file_name.clone(),
                direction: "outgoing".to_string(),
                transferred_bytes: 0,
                total_bytes,
                percent: 0.0,
                speed_bps: 0,
                status: "cancelled".to_string(),
                batch_id: None,
                batch_index,
                batch_total,
                channel_label: Some("局域网直连".to_string()),
                status_detail: None,
            },
        );
        return Err(format!("对方拒绝接收文件 ({}): {}", status, text));
    }

    // Strict JSON ACK verification (Item #6): verify ok==true and receiver_id matches expected target!
    let ack_json = resp
        .json::<serde_json::Value>()
        .await
        .map_err(|_| "接收端未返回有效落盘确认回执".to_string())?;
    if !ack_json.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
        return Err("接收端文件落盘校验未通过".to_string());
    }
    if let (Some(exp_tid), Some(got_tid)) = (
        expected_target_id.filter(|s| !s.trim().is_empty()),
        ack_json.get("receiver_id").and_then(|v| v.as_str()),
    ) {
        if got_tid != exp_tid {
            return Err("目标设备身份校验不匹配，已中止本次直连传输".to_string());
        }
    }
    if let Some(notice) = ack_json.get("notice").and_then(|n| n.as_str()) {
        if !notice.trim().is_empty() {
            let sender_msg = format!("{}：{}", peer_name, notice);
            let _ = p2p.app_handle.emit("p2p://notice", sender_msg);
        }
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
                batch_id: batch_id.clone(),
                batch_index,
                batch_total,
                channel_label: Some("局域网直连".to_string()),
                status_detail: None,
            },
        );

        crate::logger::log_info(
            "transfer",
            crate::logger::bi(
                format!(
                    "局域网直连发送完成：{}（发往「{}」，{:.2} MB，{:.1} MB/s）",
                    file_name,
                    peer_name,
                    total_bytes as f64 / (1024.0 * 1024.0),
                    (total_bytes as f64 / elapsed) / (1024.0 * 1024.0)
                ),
                format!(
                    "LAN direct send completed: {} (to {}, {:.2} MB, {:.1} MB/s)",
                    file_name,
                    peer_name,
                    total_bytes as f64 / (1024.0 * 1024.0),
                    (total_bytes as f64 / elapsed) / (1024.0 * 1024.0)
                ),
            ),
        );

        p2p.push_or_merge_file_history(
            batch_id,
            batch_total,
            "outgoing",
            peer_name,
            &file_name,
            clean_display_path(&path),
            total_bytes,
        );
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
    let max_disp = {
        let cfg = p2p.settings_state.get();
        if cfg.max_history_display > 0 {
            (cfg.max_history_display as usize).clamp(5, 500)
        } else if cfg!(any(target_os = "android", target_os = "ios")) {
            10
        } else {
            20
        }
    };
    let history: Vec<TransferRecord> = p2p.history.read().iter().take(max_disp).cloned().collect();
    let live_clip = p2p.live_clipboard.read().clone();
    (prof, peers, history, live_clip)
}

#[tauri::command]
pub fn p2p_get_full_history(
    p2p: tauri::State<'_, Arc<P2pState>>,
) -> (String, Vec<TransferRecord>) {
    let path = crate::storage::transfer_history_path(&p2p.app_handle)
        .to_string_lossy()
        .to_string();
    let list = p2p.history.read().clone();
    (path, list)
}

#[tauri::command]
pub fn p2p_export_history_text(p2p: tauri::State<'_, Arc<P2pState>>) -> String {
    let list = p2p.history.read().clone();
    crate::storage::format_transfer_history_text(&list)
}

/// Push plain text (e.g. from Capture Overlay Quick OCR popup) directly to all mutually checked LAN & Cloud peers!
#[tauri::command]
pub async fn p2p_push_text_all(
    p2p: tauri::State<'_, Arc<P2pState>>,
    cloud: tauri::State<'_, Arc<crate::cloud_room::CloudRoomState>>,
    text: String,
) -> Result<usize, String> {
    if text.trim().is_empty() {
        return Err("推送内容为空".to_string());
    }
    let selected_ids: HashSet<String> = p2p.selected_sync_peers.read().clone();
    let lan_targets: Vec<PeerDevice> = p2p
        .list_peers()
        .into_iter()
        .filter(|p| selected_ids.contains(&p.device_id) && p.peer_checked_me)
        .collect();
    let mut sent_names = HashSet::new();
    let mut sent_count = 0usize;

    for peer in &lan_targets {
        send_clipboard_to_peer_inner(
            p2p.inner(),
            &peer.ip,
            peer.http_port,
            &peer.device_name,
            "text",
            Some(text.clone()),
            None,
            None,
            None,
            false,
        )
        .await?;
        sent_names.insert(peer.device_name.trim().to_lowercase());
        sent_count += 1;
    }

    let cstat = cloud.get_status();
    if cstat.connected {
        for cp in cstat.peers {
            if !cp.online || !selected_ids.contains(&cp.device_id) || !cp.peer_checked_me {
                continue;
            }
            if sent_names.contains(&cp.device_name.trim().to_lowercase()) {
                continue;
            }
            cloud
                .send_clipboard_unified(
                    "text",
                    Some(text.clone()),
                    None,
                    None,
                    Some(cp.device_id),
                    cp.device_name,
                    false,
                )
                .await?;
            sent_count += 1;
        }
    }

    if sent_count == 0 {
        return Err("没有已互相勾选的在线设备，请先在「隔空快传」中勾选目标设备".to_string());
    }
    Ok(sent_count)
}

#[tauri::command]
pub fn p2p_set_sync_peers(
    p2p: tauri::State<'_, Arc<P2pState>>,
    cloud: tauri::State<'_, Arc<crate::cloud_room::CloudRoomState>>,
    peer_ids: Vec<String>,
    blocked_keys: Option<Vec<String>>,
) {
    let persisted_list: Vec<String> = {
        let mut guard = p2p.selected_sync_peers.write();
        guard.clear();
        for id in peer_ids {
            if !id.trim().is_empty() {
                guard.insert(id);
            }
        }
        guard.iter().cloned().collect()
    };
    p2p.sync_peers_initialized
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let app_for_save = p2p.app_handle.clone();
    tauri::async_runtime::spawn_blocking(move || {
        save_trusted_peers_disk(&app_for_save, persisted_list);
    });
    if let Some(bkeys) = blocked_keys {
        let next_set: HashSet<String> = bkeys.into_iter().collect();
        let changed = {
            let mut bguard = p2p.blocked_peers.write();
            if *bguard != next_set {
                *bguard = next_set;
                true
            } else {
                false
            }
        };
        if changed {
            cloud.broadcast_presence_now();
            let p2p_clone = p2p.inner().clone();
            tauri::async_runtime::spawn(async move {
                if let Ok(sock) = create_discovery_udp_socket() {
                    broadcast_presence_once(&sock, &p2p_clone).await;
                }
            });
        }
    }
}

#[tauri::command]
pub fn copy_files_to_directory(file_paths: Vec<String>, dest_dir: String) -> Result<usize, String> {
    let dest = PathBuf::from(dest_dir.trim());
    if !dest.exists() {
        std::fs::create_dir_all(&dest).map_err(|e| format!("无法创建目标目录: {}", e))?;
    }
    let mut copied = 0usize;
    for fp in file_paths {
        let src = PathBuf::from(fp.trim());
        if !src.is_file() {
            continue;
        }
        let fname = src
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file.bin");
        let target = unique_dest_path(&dest, fname);
        std::fs::copy(&src, &target)
            .map_err(|e| format!("复制文件 {} 失败: {}", fname, e))?;
        copied += 1;
    }
    if copied == 0 {
        return Err("未找到可复制的源文件（文件可能已被移动或删除）".to_string());
    }
    Ok(copied)
}

#[tauri::command]
pub fn start_native_file_drag(
    window: tauri::WebviewWindow,
    file_paths: Vec<String>,
) -> Result<usize, String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::System::Com::IDataObject;
        use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_LINK};
        use windows::Win32::UI::Shell::Common::ITEMIDLIST;
        use windows::Win32::UI::Shell::{
            BHID_DataObject, ILCreateFromPathW, ILFree, SHCreateShellItemArrayFromIDLists,
            SHDoDragDrop,
        };

        let valid_paths: Vec<String> = file_paths
            .into_iter()
            .map(|p| normalize_local_file_path(&p))
            .filter(|p| p.exists())
            .map(|p| clean_display_path(&p))
            .collect();
        if valid_paths.is_empty() {
            return Err("未找到可拖出的有效源文件（文件可能已被移动或删除）".to_string());
        }
        let count = valid_paths.len();
        window
            .run_on_main_thread(move || unsafe {
                let mut pidls: Vec<*const ITEMIDLIST> = Vec::with_capacity(valid_paths.len());
                for p in &valid_paths {
                    let wide: Vec<u16> = std::ffi::OsStr::new(p)
                        .encode_wide()
                        .chain(std::iter::once(0))
                        .collect();
                    let pidl = ILCreateFromPathW(PCWSTR(wide.as_ptr()));
                    if !pidl.is_null() {
                        pidls.push(pidl as *const ITEMIDLIST);
                    }
                }
                if !pidls.is_empty() {
                    // Official Win32 Shell API for 1 or N full file PIDLs across ANY folders:
                    // SHCreateShellItemArrayFromIDLists -> BindToHandler(BHID_DataObject) -> SHDoDragDrop!
                    if let Ok(item_array) = SHCreateShellItemArrayFromIDLists(&pidls) {
                        if let Ok(data_obj) =
                            item_array.BindToHandler::<_, IDataObject>(None, &BHID_DataObject)
                        {
                            let _ = SHDoDragDrop(
                                None,
                                &data_obj,
                                None,
                                DROPEFFECT_COPY | DROPEFFECT_LINK,
                            );
                        }
                    }
                }
                for pidl in pidls {
                    ILFree(Some(pidl));
                }
            })
            .map_err(|e| format!("无法启动原生文件拖放: {}", e))?;
        Ok(count)
    }

    #[cfg(target_os = "macos")]
    {
        use objc2::runtime::{AnyClass, AnyObject};
        use objc2::{class, msg_send};
        use std::ffi::CString;

        let valid_paths: Vec<PathBuf> = file_paths
            .into_iter()
            .map(|p| normalize_local_file_path(&p))
            .filter(|p| p.exists())
            .collect();
        if valid_paths.is_empty() {
            return Err("未找到可拖出的有效源文件（文件可能已被移动或删除）".to_string());
        }
        let count = valid_paths.len();
        let win_clone = window.clone();
        window
            .run_on_main_thread(move || unsafe {
                let Ok(ns_win_ptr) = win_clone.ns_window() else {
                    return;
                };
                let ns_win = ns_win_ptr as *mut AnyObject;
                if ns_win.is_null() {
                    return;
                }
                let content_view: *mut AnyObject = msg_send![ns_win, contentView];
                if content_view.is_null() {
                    return;
                }
                let ns_app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
                let current_event: *mut AnyObject = msg_send![ns_app, currentEvent];
                if current_event.is_null() {
                    return;
                }
                let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
                let items: *mut AnyObject = msg_send![class!(NSMutableArray), array];

                #[repr(C)]
                #[derive(Copy, Clone)]
                struct NSPoint {
                    x: f64,
                    y: f64,
                }
                #[repr(C)]
                #[derive(Copy, Clone)]
                struct NSSize {
                    width: f64,
                    height: f64,
                }
                #[repr(C)]
                #[derive(Copy, Clone)]
                struct NSRect {
                    origin: NSPoint,
                    size: NSSize,
                }
                unsafe impl objc2::encode::Encode for NSPoint {
                    const ENCODING: objc2::encode::Encoding =
                        objc2::encode::Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
                }
                unsafe impl objc2::encode::Encode for NSSize {
                    const ENCODING: objc2::encode::Encoding =
                        objc2::encode::Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
                }
                unsafe impl objc2::encode::Encode for NSRect {
                    const ENCODING: objc2::encode::Encoding = objc2::encode::Encoding::Struct(
                        "CGRect",
                        &[NSPoint::ENCODING, NSSize::ENCODING],
                    );
                }

                let loc: NSPoint = msg_send![current_event, locationInWindow];
                let view_pt: NSPoint =
                    msg_send![content_view, convertPoint: loc, fromView: std::ptr::null_mut::<AnyObject>()];

                for (idx, p) in valid_paths.iter().enumerate() {
                    let Some(s) = p.to_str() else { continue };
                    let Ok(cstr) = CString::new(s) else { continue };
                    let ns_str: *mut AnyObject =
                        msg_send![class!(NSString), stringWithUTF8String: cstr.as_ptr()];
                    let ns_url: *mut AnyObject =
                        msg_send![class!(NSURL), fileURLWithPath: ns_str];
                    let drag_alloc: *mut AnyObject = msg_send![class!(NSDraggingItem), alloc];
                    let drag_item: *mut AnyObject =
                        msg_send![drag_alloc, initWithPasteboardWriter: ns_url];
                    let icon: *mut AnyObject = msg_send![workspace, iconForFile: ns_str];
                    let frame = NSRect {
                        origin: NSPoint {
                            x: view_pt.x - 16.0 + (idx as f64) * 4.0,
                            y: view_pt.y - 16.0 - (idx as f64) * 4.0,
                        },
                        size: NSSize {
                            width: 32.0,
                            height: 32.0,
                        },
                    };
                    let _: () = msg_send![drag_item, setDraggingFrame: frame, contents: icon];
                    let _: () = msg_send![items, addObject: drag_item];
                }

                // Register a lightweight NSDraggingSource subclass once returning NSDragOperationCopy (1)
                let src_cls: &AnyClass = if let Some(c) = AnyClass::get(c"CineeCatchDragSource") {
                    c
                } else {
                    use objc2::runtime::ClassBuilder;
                    let mut builder = ClassBuilder::new(c"CineeCatchDragSource", class!(NSObject))
                        .expect("register CineeCatchDragSource");
                    unsafe extern "C-unwind" fn drag_ops(
                        _this: *mut AnyObject,
                        _cmd: objc2::runtime::Sel,
                        _session: *mut AnyObject,
                        _ctx: isize,
                    ) -> usize {
                        1 // NSDragOperationCopy
                    }
                    builder.add_method(
                        objc2::sel!(draggingSession:sourceOperationMaskForDraggingContext:),
                        drag_ops
                            as unsafe extern "C-unwind" fn(
                                *mut AnyObject,
                                objc2::runtime::Sel,
                                *mut AnyObject,
                                isize,
                            ) -> usize,
                    );
                    builder.register()
                };
                let drag_source: *mut AnyObject = msg_send![src_cls, new];
                let _: *mut AnyObject = msg_send![
                    content_view,
                    beginDraggingSessionWithItems: items,
                    event: current_event,
                    source: drag_source
                ];
            })
            .map_err(|e| format!("无法启动 macOS 原生文件拖放: {}", e))?;
        Ok(count)
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (window, file_paths);
        Err("当前平台不支持原生拖出".to_string())
    }
}

#[tauri::command]
pub fn p2p_delete_history_item(
    p2p: tauri::State<'_, Arc<P2pState>>,
    id: String,
) -> Vec<TransferRecord> {
    let snapshot = {
        let mut hist = p2p.history.write();
        hist.retain(|r| r.id != id);
        hist.clone()
    };
    crate::storage::save_transfer_history_disk(&p2p.app_handle, snapshot.clone());
    snapshot
}

#[tauri::command]
pub fn p2p_clear_history(p2p: tauri::State<'_, Arc<P2pState>>) -> Vec<TransferRecord> {
    {
        let mut hist = p2p.history.write();
        hist.clear();
    }
    crate::storage::save_transfer_history_disk(&p2p.app_handle, Vec::new());
    Vec::new()
}

/// Shared internal helper to clear both OS clipboard and Live Shared Clipboard state
pub fn clear_local_clipboard_internal(p2p: &Arc<P2pState>) -> LiveClipboardState {
    *p2p.suppress_auto_sync_until.write() = Instant::now() + Duration::from_secs(2);
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.clear();
        }
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        use tauri_plugin_clipboard_manager::ClipboardExt;
        let _ = p2p.app_handle.clipboard().write_text(String::new());
    }
    *p2p.last_clipboard_fingerprint.write() = String::new();
    let empty = LiveClipboardState::default();
    p2p.update_live_clipboard(empty.clone());
    empty
}

/// Clear both the OS clipboard and CineeCatch Live Shared Clipboard state locally
#[tauri::command]
pub fn p2p_clear_clipboard(p2p: tauri::State<'_, Arc<P2pState>>) -> LiveClipboardState {
    clear_local_clipboard_internal(p2p.inner())
}

/// Clear clipboard on local device AND broadcast Clear-All to ALL online mutually-connected LAN & cross-network peers! (v0.45.0 Item #11)
#[tauri::command]
pub async fn p2p_clear_clipboard_all(
    p2p: tauri::State<'_, Arc<P2pState>>,
    cloud: tauri::State<'_, Arc<crate::cloud_room::CloudRoomState>>,
) -> Result<LiveClipboardState, String> {
    let empty = clear_local_clipboard_internal(p2p.inner());
    let (my_id, my_name) = {
        let prof = p2p.profile.read();
        (prof.device_id.clone(), prof.device_name.clone())
    };

    // 1. Broadcast over encrypted cross-network room (QoS 1) so all online cross-network peers clear immediately
    cloud.broadcast_clipboard_clear_all();

    // 2. Also notify every online mutually-checked LAN peer over HTTP (works even offline / LAN-only mode!)
    let lan_peers: Vec<PeerDevice> = p2p
        .list_peers()
        .into_iter()
        .filter(|peer| {
            let selected = p2p.selected_sync_peers.read().contains(&peer.device_id);
            selected && peer.peer_checked_me
        })
        .collect();
    let auth_tok = p2p.expected_lan_auth_token();
    for peer in lan_peers {
        let url = format!("http://{}:{}/api/v1/clipboard/clear", peer.ip, peer.http_port);
        let sid = my_id.clone();
        let sname = my_name.clone();
        let tok = auth_tok.clone();
        tauri::async_runtime::spawn(async move {
            let mut req = shared_lan_http_client()
                .post(&url)
                .timeout(Duration::from_secs(3))
                .json(&serde_json::json!({
                    "sender_id": sid,
                    "sender_name": sname
                }));
            if !tok.is_empty() {
                req = req.header("x-cinee-auth", tok);
            }
            let _ = req.send().await;
        });
    }

    crate::logger::log_info(
        "clipboard",
        crate::logger::bi(
            "已清空本机及所有在线互联设备的共享剪贴板",
            "Cleared clipboard on local device and all online connected devices",
        ),
    );
    Ok(empty)
}

/// Expand dropped files & folders into a flat list of regular file paths
#[tauri::command]
pub fn expand_paths_recursive(paths: Vec<String>) -> Vec<String> {
    fn walk(p: &Path, out: &mut Vec<String>) {
        if p.is_file() {
            out.push(clean_display_path(p));
        } else if p.is_dir() {
            if let Ok(entries) = std::fs::read_dir(p) {
                let mut children: Vec<PathBuf> =
                    entries.filter_map(|e| e.ok().map(|x| x.path())).collect();
                children.sort();
                for child in children {
                    walk(&child, out);
                    if out.len() >= 200 {
                        break;
                    }
                }
            }
        }
    }
    let mut result = Vec::new();
    for raw in paths {
        let p = normalize_local_file_path(&raw);
        walk(&p, &mut result);
    }
    result
}

/// Expand files and folders recursively while preserving relative folder hierarchy (e.g. `MyFolder/sub/doc.pdf`) (Item #7)
#[tauri::command]
pub fn expand_paths_with_rel(paths: Vec<String>) -> Vec<(String, String)> {
    fn walk_rel(root_base: &Path, cur: &Path, out: &mut Vec<(String, String)>) {
        if out.len() >= 400 {
            return;
        }
        if cur.is_file() {
            let abs = clean_display_path(cur);
            let rel = cur
                .strip_prefix(root_base)
                .ok()
                .map(|r| r.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            out.push((abs, rel));
        } else if cur.is_dir() {
            if let Ok(entries) = std::fs::read_dir(cur) {
                let mut children: Vec<PathBuf> =
                    entries.filter_map(|e| e.ok().map(|x| x.path())).collect();
                children.sort();
                for child in children {
                    walk_rel(root_base, &child, out);
                    if out.len() >= 400 {
                        break;
                    }
                }
            }
        }
    }
    let mut result = Vec::new();
    for raw in paths {
        let p = normalize_local_file_path(&raw);
        if p.is_file() {
            result.push((clean_display_path(&p), String::new()));
        } else if p.is_dir() {
            let root_base = p.parent().unwrap_or(&p);
            walk_rel(root_base, &p, &mut result);
        }
    }
    result
}

/// Drop files onto Live Shared Clipboard:
/// - If a single image file (.png/.jpg/.jpeg/.webp/.bmp/.gif) is dropped -> automatically decodes
///   the image pixels into the OS clipboard bitmap (Ctrl+V ready!), previews it in Live Clipboard,
///   and syncs the image bitmap to checked peers!
/// - Otherwise -> writes file list to OS clipboard (CF_HDROP) & syncs to checked peers!
#[tauri::command]
pub async fn copy_files_to_clipboard(
    p2p: tauri::State<'_, Arc<P2pState>>,
    cloud: tauri::State<'_, Arc<crate::cloud_room::CloudRoomState>>,
    file_paths: Vec<String>,
) -> Result<LiveClipboardState, String> {
    let expanded = expand_paths_recursive(file_paths);
    if expanded.is_empty() {
        return Err("未找到有效文件".to_string());
    }
    let path_bufs: Vec<PathBuf> = expanded.iter().map(PathBuf::from).collect();
    let dev_name = p2p.profile.read().device_name.clone();
    let selected_ids: HashSet<String> = p2p.selected_sync_peers.read().clone();
    let lan_targets: Vec<PeerDevice> = p2p
        .list_peers()
        .into_iter()
        .filter(|p| selected_ids.contains(&p.device_id))
        .collect();
    let cloud_targets: Vec<String> = cloud
        .get_status()
        .peers
        .into_iter()
        .filter(|cp| selected_ids.contains(&cp.device_id))
        .map(|cp| cp.device_id)
        .collect();
    let has_targets = !lan_targets.is_empty() || !cloud_targets.is_empty();

    // Check if a single image file was dropped -> read & put actual image content into clipboard!
    let is_single_image = path_bufs.len() == 1
        && path_bufs[0]
            .extension()
            .and_then(|e| e.to_str())
            .map(|ext| {
                matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif"
                )
            })
            .unwrap_or(false);

    if is_single_image {
        let img_path = &path_bufs[0];
        let raw_file = tokio::fs::read(img_path)
            .await
            .map_err(|e| format!("读取图像文件失败: {}", e))?;
        use base64::Engine as _;
        let dyn_img = image::load_from_memory(&raw_file)
            .map_err(|e| format!("解码图像内容失败: {}", e))?;
        let img_w = dyn_img.width();
        let img_h = dyn_img.height();
        let mut png_bytes = Vec::new();
        dyn_img
            .write_to(
                &mut std::io::Cursor::new(&mut png_bytes),
                image::ImageFormat::Png,
            )
            .map_err(|e| format!("编码剪贴板图像失败: {}", e))?;
        let data_url = format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&png_bytes)
        );
        let size_bytes = png_bytes.len() as u64;
        let fname = img_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Image")
            .to_string();

        p2p.suppress_outbound_sync(Duration::from_millis(2600));
        write_image_clipboard_internal(&p2p.app_handle, &data_url)?;
        p2p.suppress_outbound_sync(Duration::from_millis(2600));

        crate::logger::log_info(
            "clipboard",
            crate::logger::bi(
                format!("已解码拖入图像「{}」写入系统剪贴板（{} 字节）", fname, size_bytes),
                format!("Decoded dropped image '{}' into OS clipboard ({} bytes)", fname, size_bytes),
            ),
        );

        let next_live = LiveClipboardState {
            kind: "image".to_string(),
            source_device: dev_name,
            sync_state: if has_targets { "auto_synced" } else { "local" }.to_string(),
            summary: fname,
            text_preview: None,
            html_content: None,
            image_base64: Some(data_url.clone()),
            file_names: Vec::new(),
            file_paths: Vec::new(),
            size_bytes,
            updated_at: Local::now().format("%H:%M:%S").to_string(),
        };
        p2p.update_live_clipboard(next_live.clone());

        if has_targets && p2p.profile.read().auto_sync_clipboard {
            let det = DetectedClipboard::Image {
                image_base64: data_url,
                width: img_w,
                height: img_h,
                size_bytes,
                fingerprint: uuid::Uuid::new_v4().to_string(),
            };
            let _ = dispatch_detected_clipboard(
                p2p.inner(),
                cloud.inner(),
                &det,
                &lan_targets,
                Some(&cloud_targets),
                true,
                None,
            )
            .await;
        }
        return Ok(next_live);
    }

    let mut names = Vec::new();
    let mut total_bytes = 0u64;
    for p in &path_bufs {
        if let Ok(m) = std::fs::metadata(p) {
            total_bytes += m.len();
        }
        if let Some(n) = p.file_name().and_then(|s| s.to_str()) {
            names.push(n.to_string());
        }
    }

    p2p.suppress_outbound_sync(Duration::from_millis(2600));
    write_files_clipboard_internal(&p2p.app_handle, &path_bufs)?;
    p2p.suppress_outbound_sync(Duration::from_millis(2600));

    let next_live = LiveClipboardState {
        kind: "files".to_string(),
        source_device: dev_name,
        sync_state: if has_targets { "auto_synced" } else { "local" }.to_string(),
        summary: names.join(", "),
        text_preview: None,
        html_content: None,
        image_base64: None,
        file_names: names.clone(),
        file_paths: expanded,
        size_bytes: total_bytes,
        updated_at: Local::now().format("%H:%M:%S").to_string(),
    };
    p2p.update_live_clipboard(next_live.clone());

    if has_targets && p2p.profile.read().auto_sync_clipboard {
        let det = DetectedClipboard::Files {
            paths: path_bufs,
            names,
            total_bytes,
            fingerprint: uuid::Uuid::new_v4().to_string(),
        };
        let _ = dispatch_detected_clipboard(
            p2p.inner(),
            cloud.inner(),
            &det,
            &lan_targets,
            Some(&cloud_targets),
            true,
            None,
        )
        .await;
    }

    Ok(next_live)
}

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
        false,
        pin_code,
    )
    .await?;

    let state_tag = if sent > 0 { "pushed" } else { "local" };
    let next_live = detected.to_live_state(&dev_name, state_tag);
    p2p.update_live_clipboard(next_live.clone());

    if sent == 0 {
        return Err("请先勾选至少一台已连接的在线设备".to_string());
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
                timestamp: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
                direction: "pc_shared".to_string(),
                peer_name: "QR Web".to_string(),
                kind: "text".to_string(),
                summary,
                text_content: Some(t),
                image_base64: None,
                file_path: None,
                file_paths: Vec::new(),
                batch_id: None,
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
                timestamp: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
                direction: "pc_shared".to_string(),
                peer_name: "QR Web".to_string(),
                kind: "image".to_string(),
                summary: "Image".to_string(),
                text_content: None,
                image_base64: Some(data_url),
                file_path: None,
                file_paths: Vec::new(),
                batch_id: None,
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
            let clean = clean_display_path(&path);
            p2p.push_history(TransferRecord {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
                direction: "pc_shared".to_string(),
                peer_name: "QR Web".to_string(),
                kind: "file".to_string(),
                summary: fname,
                text_content: None,
                image_base64: None,
                file_path: Some(clean.clone()),
                file_paths: vec![clean],
                batch_id: None,
                size_bytes: meta.len(),
            });
        }
        other => return Err(format!("Unsupported kind: {}", other)),
    }
    Ok(())
}

/// Summary of a top-level staged file or folder for 1-level staging cache display (v0.39.0 Item #3)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StagedItemSummary {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub file_count: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StagedPathsSummary {
    pub items: Vec<StagedItemSummary>,
    pub total_files: u64,
    pub total_bytes: u64,
}

fn count_dir_files_and_bytes(dir: &Path, depth: usize) -> (u64, u64) {
    if depth > 40 {
        return (0, 0);
    }
    let mut count = 0u64;
    let mut bytes = 0u64;
    if let Ok(rd) = std::fs::read_dir(dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                let (c, b) = count_dir_files_and_bytes(&p, depth + 1);
                count += c;
                bytes += b;
            } else if meta.is_file() {
                count += 1;
                bytes += meta.len();
            }
        }
    }
    (count, bytes)
}

#[tauri::command]
pub async fn summarize_staged_paths(paths: Vec<String>) -> Result<StagedPathsSummary, String> {
    tokio::task::spawn_blocking(move || {
        let mut items = Vec::with_capacity(paths.len());
        let mut total_files = 0u64;
        let mut total_bytes = 0u64;
        for raw in paths {
            let norm = normalize_local_file_path(&raw);
            let name = norm
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| raw.clone());
            match std::fs::metadata(&norm) {
                Ok(meta) if meta.is_dir() => {
                    let (fc, tb) = count_dir_files_and_bytes(&norm, 0);
                    total_files += fc;
                    total_bytes += tb;
                    items.push(StagedItemSummary {
                        path: raw,
                        name,
                        is_dir: true,
                        file_count: fc,
                        total_bytes: tb,
                    });
                }
                Ok(meta) => {
                    let sz = meta.len();
                    total_files += 1;
                    total_bytes += sz;
                    items.push(StagedItemSummary {
                        path: raw,
                        name,
                        is_dir: false,
                        file_count: 1,
                        total_bytes: sz,
                    });
                }
                Err(_) => {
                    items.push(StagedItemSummary {
                        path: raw,
                        name,
                        is_dir: false,
                        file_count: 1,
                        total_bytes: 0,
                    });
                    total_files += 1;
                }
            }
        }
        StagedPathsSummary {
            items,
            total_files,
            total_bytes,
        }
    })
    .await
    .map_err(|e| e.to_string())
}

/// List selectable writable save directories on mobile (Documents/CineeCatch + subfolders)
#[tauri::command]
pub fn list_mobile_save_dirs(app_handle: AppHandle) -> Vec<(String, String)> {
    let base = app_handle
        .path()
        .document_dir()
        .or_else(|_| app_handle.path().app_data_dir())
        .unwrap_or_else(|_| std::env::temp_dir());
    let mut dirs: Vec<(String, String)> = Vec::new();
    for preset in [
        "CineeCatch",
        "CineeCatch/Photos",
        "CineeCatch/Docs",
        "CineeCatch/Downloads",
    ] {
        let p = base.join(preset);
        let _ = std::fs::create_dir_all(&p);
        dirs.push((preset.to_string(), p.to_string_lossy().to_string()));
    }
    if let Ok(entries) = std::fs::read_dir(&base) {
        for entry in entries.flatten() {
            if entry.path().is_dir() {
                let name = entry
                    .file_name()
                    .to_string_lossy()
                    .to_string();
                let s = entry.path().to_string_lossy().to_string();
                if !dirs.iter().any(|(_, existing)| existing == &s) {
                    dirs.push((name, s));
                }
            }
        }
    }
    dirs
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
    let my_auth = p2p.expected_lan_auth_token();
    if !my_auth.is_empty() && !info.auth_hash.is_empty() && info.auth_hash != my_auth {
        return Err("对方设备的加密口令与本机不一致，请先在软件设置中统一配对口令".to_string());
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
        peer_checked_me: true,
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
            blocked_peers: HashSet::new(),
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
    target_id: Option<String>,
    file_path: String,
    rel_path: Option<String>,
    pin_code: Option<String>,
    batch_id: Option<String>,
    batch_index: Option<u32>,
    batch_total: Option<u32>,
    target_dir: Option<String>,
) -> Result<(), String> {
    send_file_to_peer_with_target(
        p2p.inner(),
        &ip,
        port,
        &peer_name,
        target_id.as_deref(),
        &file_path,
        rel_path.as_deref(),
        pin_code,
        false,
        batch_id,
        batch_index,
        batch_total,
        target_dir,
    )
    .await
}

/// Stage mobile file:// paths directly in Rust via streaming fs::copy (ZERO JS RAM / ZERO base64 -> prevents iOS black screen! Item #2)
#[tauri::command]
pub async fn stage_mobile_file_paths(paths: Vec<String>) -> Result<Vec<String>, String> {
    let dir = std::env::temp_dir().join("cineecatch_staged");
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| format!("Create temp dir failed: {}", e))?;

    let mut out = Vec::new();
    for raw in paths {
        let src = normalize_local_file_path(&raw);
        if src.exists() && src.is_file() {
            let fname = src
                .file_name()
                .and_then(|n| n.to_str())
                .map(sanitize_filename)
                .unwrap_or_else(|| format!("file_{}.bin", uuid::Uuid::new_v4()));
            let dest = unique_dest_path(&dir, &fname);
            if tokio::fs::copy(&src, &dest).await.is_ok() {
                out.push(dest.to_string_lossy().to_string());
                continue;
            }
            out.push(src.to_string_lossy().to_string());
        } else {
            out.push(raw);
        }
    }
    Ok(out)
}

/// Append a 2MB chunk to a staged temp file so large mobile videos/files never OOM WKWebView! (Item #2)
#[tauri::command]
pub async fn stage_temp_upload_chunk(
    upload_id: String,
    file_name: String,
    base64_chunk: String,
    append: bool,
) -> Result<String, String> {
    use tokio::io::AsyncWriteExt;
    let bytes = decode_base64_bytes_clean(&base64_chunk)?;
    let dir = std::env::temp_dir().join("cineecatch_staged");
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| format!("Create temp dir failed: {}", e))?;
    let safe_id: String = upload_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(36)
        .collect();
    let safe_name = sanitize_filename(&file_name);
    let dest = dir.join(format!("{}_{}", safe_id, safe_name));
    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(append)
        .truncate(!append)
        .open(&dest)
        .await
        .map_err(|e| format!("Open staged chunk failed: {}", e))?;
    file.write_all(&bytes)
        .await
        .map_err(|e| format!("Write staged chunk failed: {}", e))?;
    Ok(dest.to_string_lossy().to_string())
}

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
pub fn pause_active_transfer(
    p2p: tauri::State<'_, Arc<P2pState>>,
    cloud: tauri::State<'_, Arc<crate::cloud_room::CloudRoomState>>,
    transfer_id: String,
    batch_id: Option<String>,
) -> bool {
    let a = p2p.set_control(&transfer_id, TransferControl::Paused);
    spawn_notify_lan_remote_control(p2p.inner(), &transfer_id, "pause", batch_id.clone());
    let b = cloud.set_control_synced(&transfer_id, TransferControl::Paused, batch_id);
    a || b
}

#[tauri::command]
pub fn resume_active_transfer(
    p2p: tauri::State<'_, Arc<P2pState>>,
    cloud: tauri::State<'_, Arc<crate::cloud_room::CloudRoomState>>,
    transfer_id: String,
    batch_id: Option<String>,
) -> bool {
    let a = p2p.set_control(&transfer_id, TransferControl::Running);
    spawn_notify_lan_remote_control(p2p.inner(), &transfer_id, "resume", batch_id.clone());
    let b = cloud.set_control_synced(&transfer_id, TransferControl::Running, batch_id);
    a || b
}

#[tauri::command]
pub fn cancel_active_transfer(
    p2p: tauri::State<'_, Arc<P2pState>>,
    cloud: tauri::State<'_, Arc<crate::cloud_room::CloudRoomState>>,
    transfer_id: String,
    batch_id: Option<String>,
    preserve_resume: Option<bool>,
) -> bool {
    let keep_resume = preserve_resume.unwrap_or(false);
    let a = p2p.set_control(&transfer_id, TransferControl::Stopped);
    spawn_notify_lan_remote_control(
        p2p.inner(),
        &transfer_id,
        if keep_resume { "preempt_pause" } else { "stop" },
        batch_id.clone(),
    );
    let b = if keep_resume {
        cloud.trigger_preempt_pause(&transfer_id, batch_id.clone())
    } else {
        cloud.trigger_cancel_with_batch(&transfer_id, batch_id.clone())
    };
    if !keep_resume {
        if let Some(bid) = batch_id {
            let _ = p2p.app_handle.emit("p2p://batch-cancelled", bid);
        }
    }
    a || b
}

#[cfg(target_os = "ios")]
fn resolve_ios_actual_existing_file(app_handle: &AppHandle, raw_path: &str) -> PathBuf {
    let reanchored = reanchor_ios_container_path(app_handle, raw_path)
        .unwrap_or_else(|| PathBuf::from(raw_path));
    if reanchored.exists() {
        return reanchored;
    }
    if let (Ok(doc_dir), Some(fname)) = (
        app_handle.path().document_dir(),
        reanchored.file_name().and_then(|n| n.to_str()),
    ) {
        for cand in [
            doc_dir.join(fname),
            doc_dir.join("CineeCatch").join(fname),
            doc_dir.join("Downloads").join(fname),
            doc_dir.join("Photos").join(fname),
        ] {
            if cand.exists() {
                return cand;
            }
        }
    }
    reanchored
}

#[tauri::command]
pub fn open_received_file(window: tauri::WebviewWindow, file_path: String) -> Result<(), String> {
    #[cfg(target_os = "ios")]
    let path = resolve_ios_actual_existing_file(window.app_handle(), &file_path);
    #[cfg(not(target_os = "ios"))]
    let path = PathBuf::from(&file_path);
    #[cfg(not(target_os = "ios"))]
    if !path.exists() {
        return Err("文件不存在或已被移动".to_string());
    }
    let clean_abs = if path.exists() {
        clean_display_path(&path)
    } else {
        path.to_string_lossy().to_string()
    };

    #[cfg(target_os = "windows")]
    {
        let _ = window;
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
        let _ = window;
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
        let _ = window;
        std::process::Command::new("xdg-open")
            .arg(&clean_abs)
            .spawn()
            .map_err(|e| format!("打开文件失败: {}", e))?;
        Ok(())
    }

    #[cfg(target_os = "ios")]
    {
        // Present native iOS document preview / "Open With" system default app sheet on main thread! (Item #9)
        use objc2::runtime::{AnyObject, Bool};
        use objc2::{class, msg_send};
        use std::ffi::CString;

        let path_owned = clean_abs;
        window
            .run_on_main_thread(move || unsafe {
                let Ok(cstr) = CString::new(path_owned) else { return };
                let ns_path: *mut AnyObject =
                    msg_send![class!(NSString), stringWithUTF8String: cstr.as_ptr()];
                let ns_url: *mut AnyObject =
                    msg_send![class!(NSURL), fileURLWithPath: ns_path];
                if ns_url.is_null() {
                    return;
                }

                // Resolve active key window safely across iOS 15-26 UIScene lifecycle
                let app: *mut AnyObject =
                    msg_send![class!(UIApplication), sharedApplication];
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
                // Walk to topmost presented view controller so presentation never fails silently
                let mut top_vc = root_vc;
                for _ in 0..8 {
                    let presented: *mut AnyObject = msg_send![top_vc, presentedViewController];
                    if presented.is_null() {
                        break;
                    }
                    top_vc = presented;
                }

                // 1. Primary: retained UIDocumentInteractionController -> opens with system default app / Open-In menu! (Item #10)
                // Must be retained in a static AtomicPtr because UIKit does not retain it during presentation!
                static ACTIVE_DOC_INTERACTION: std::sync::atomic::AtomicPtr<AnyObject> =
                    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

                #[repr(C)]
                #[derive(Copy, Clone)]
                struct CGPoint {
                    x: f64,
                    y: f64,
                }
                #[repr(C)]
                #[derive(Copy, Clone)]
                struct CGSize {
                    width: f64,
                    height: f64,
                }
                #[repr(C)]
                #[derive(Copy, Clone)]
                struct CGRect {
                    origin: CGPoint,
                    size: CGSize,
                }
                unsafe impl objc2::encode::Encode for CGPoint {
                    const ENCODING: objc2::encode::Encoding =
                        objc2::encode::Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
                }
                unsafe impl objc2::encode::Encode for CGSize {
                    const ENCODING: objc2::encode::Encoding =
                        objc2::encode::Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
                }
                unsafe impl objc2::encode::Encode for CGRect {
                    const ENCODING: objc2::encode::Encoding = objc2::encode::Encoding::Struct(
                        "CGRect",
                        &[CGPoint::ENCODING, CGSize::ENCODING],
                    );
                }

                let view: *mut AnyObject = msg_send![top_vc, view];
                let bounds: CGRect = if !view.is_null() {
                    msg_send![view, bounds]
                } else {
                    CGRect {
                        origin: CGPoint { x: 0.0, y: 0.0 },
                        size: CGSize { width: 320.0, height: 480.0 },
                    }
                };
                let anchor = CGRect {
                    origin: CGPoint {
                        x: bounds.size.width * 0.5,
                        y: bounds.size.height * 0.5,
                    },
                    size: CGSize { width: 1.0, height: 1.0 },
                };

                let doc_ic: *mut AnyObject = msg_send![
                    class!(UIDocumentInteractionController),
                    interactionControllerWithURL: ns_url
                ];
                let mut opened = false;
                if !doc_ic.is_null() && !view.is_null() {
                    let _: *mut AnyObject = msg_send![doc_ic, retain];
                    let prev = ACTIVE_DOC_INTERACTION
                        .swap(doc_ic, std::sync::atomic::Ordering::SeqCst);
                    if !prev.is_null() {
                        let _: () = msg_send![prev, release];
                    }
                    let ok_open: Bool = msg_send![
                        doc_ic,
                        presentOpenInMenuFromRect: anchor,
                        inView: view,
                        animated: Bool::YES
                    ];
                    if ok_open.as_bool() {
                        opened = true;
                    } else {
                        let ok_opts: Bool = msg_send![
                            doc_ic,
                            presentOptionsMenuFromRect: anchor,
                            inView: view,
                            animated: Bool::YES
                        ];
                        if ok_opts.as_bool() {
                            opened = true;
                        }
                    }
                }

                // 2. Fallback: UIActivityViewController with BOTH sourceView & sourceRect (iPad & iOS 17+ safe)
                if !opened {
                    let items: *mut AnyObject =
                        msg_send![class!(NSArray), arrayWithObject: ns_url];
                    let vc_alloc: *mut AnyObject =
                        msg_send![class!(UIActivityViewController), alloc];
                    let activity_vc: *mut AnyObject = msg_send![
                        vc_alloc,
                        initWithActivityItems: items,
                        applicationActivities: std::ptr::null_mut::<AnyObject>()
                    ];
                    if activity_vc.is_null() {
                        return;
                    }
                    let popover: *mut AnyObject =
                        msg_send![activity_vc, popoverPresentationController];
                    if !popover.is_null() && !view.is_null() {
                        let _: () = msg_send![popover, setSourceView: view];
                        let _: () = msg_send![popover, setSourceRect: anchor];
                    }
                    let _: () = msg_send![
                        top_vc,
                        presentViewController: activity_vc,
                        animated: Bool::YES,
                        completion: std::ptr::null_mut::<AnyObject>()
                    ];
                }
            })
            .map_err(|e| format!("无法打开 iOS 系统应用选择器: {}", e))?;
        Ok(())
    }

    #[cfg(target_os = "android")]
    {
        let _ = (window, clean_abs);
        Err("请在系统文件管理器 -> CineeCatch 目录中打开".to_string())
    }
}

#[tauri::command]
pub fn open_multiple_files(
    window: tauri::WebviewWindow,
    file_paths: Vec<String>,
) -> Result<(), String> {
    for fp in file_paths {
        let _ = open_received_file(window.clone(), fp);
    }
    Ok(())
}

#[tauri::command]
pub fn open_file_folder(window: tauri::WebviewWindow, file_path: String) -> Result<(), String> {
    #[cfg(target_os = "ios")]
    {
        // v0.45.0 Item #13: Re-anchor stale iOS container UUIDs AND verify the ACTUAL existing file location
        // so Default Dir, Downloads Dir (iCloud or Documents/Downloads), and Photos NEVER open the wrong folder!
        let actual_path = resolve_ios_actual_existing_file(window.app_handle(), &file_path);
        let dir_path = if actual_path.is_dir() {
            clean_display_path(&actual_path)
        } else {
            actual_path
                .parent()
                .map(|p| {
                    if p.exists() {
                        clean_display_path(p)
                    } else {
                        p.to_string_lossy().to_string()
                    }
                })
                .unwrap_or_else(|| actual_path.to_string_lossy().to_string())
        };
        let exact_file_opt = if actual_path.is_file() {
            Some(clean_display_path(&actual_path))
        } else {
            None
        };
        return open_ios_files_app_folder(&window, &dir_path, exact_file_opt.as_deref());
    }

    #[cfg(not(target_os = "ios"))]
    let path = PathBuf::from(&file_path);

    #[cfg(not(target_os = "ios"))]
    {
        if !path.exists() {
            if let Some(parent) = path.parent() {
                if parent.exists() {
                    let clean_dir = clean_display_path(parent);
                    #[cfg(target_os = "windows")]
                    {
                        let _ = window;
                        std::process::Command::new("explorer.exe")
                            .arg(&clean_dir)
                            .spawn()
                            .map_err(|e| format!("打开目录失败: {}", e))?;
                        return Ok(());
                    }
                    #[cfg(target_os = "macos")]
                    {
                        let _ = window;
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
                        let _ = window;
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
            let _ = window;
            use std::os::windows::process::CommandExt;
            if path.is_dir() {
                std::process::Command::new("explorer.exe")
                    .arg(&clean_abs)
                    .spawn()
                    .map_err(|e| format!("打开目录失败: {}", e))?;
            } else {
                std::process::Command::new("explorer.exe")
                    .raw_arg(format!("/select,\"{}\"", clean_abs))
                    .spawn()
                    .map_err(|e| format!("打开目录失败: {}", e))?;
            }
            Ok(())
        }

        #[cfg(target_os = "macos")]
        {
            let _ = window;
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
            let _ = window;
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

        #[cfg(target_os = "android")]
        {
            let _ = (window, clean_abs);
            Err("请在系统文件管理器 -> CineeCatch 目录中浏览".to_string())
        }
    }
}

#[cfg(target_os = "ios")]
fn open_ios_files_app_folder(
    window: &tauri::WebviewWindow,
    dir_path: &str,
    exact_file_path: Option<&str>,
) -> Result<(), String> {
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{class, msg_send};
    use std::ffi::{CStr, CString};

    // v0.37.0 Items #7 & #17:
    // Apple's iOS Files App (`shareddocuments://`) silently bounces to "我的 iPhone" root if:
    //   1) `/private` prefix is stripped (which `URLByStandardizingPath` did!), OR
    //   2) a trailing `/` is appended (which `isDirectory: Bool::YES` did!), OR
    //   3) path points inside a non-browsable sandbox folder (`shared_inbox`, `tmp`, `Caches`, `Application Support`).
    // Solution:
    //   - Always normalize to exact `/private/var/...` (NO trailing `/`).
    //   - If path is inside a non-browsable staging/cache folder (e.g. outgoing WeChat share), fall back to app's `Documents/CineeCatch`.
    //   - Percent-encode each segment while preserving `/` and `~` (for `com~apple~CloudDocs`) -> `shareddocuments:///private/var/...` (3 slashes!).
    fn encode_ios_shareddocuments_path(raw_path: &str) -> String {
        let mut p = raw_path.trim().trim_end_matches('/').to_string();
        if p.starts_with("/var/") {
            p = format!("/private{}", p);
        }
        let encoded_segs: Vec<String> = p
            .split('/')
            .map(|seg| {
                if seg.is_empty() {
                    String::new()
                } else {
                    // Preserve `~` (e.g. com~apple~CloudDocs), `-`, `_`, `.` unencoded; UTF-8 percent-encode spaces & CJK
                    let mut out = String::with_capacity(seg.len());
                    for &b in seg.as_bytes() {
                        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                            out.push(b as char);
                        } else {
                            out.push_str(&format!("%{:02X}", b));
                        }
                    }
                    out
                }
            })
            .collect();
        format!("shareddocuments://{}", encoded_segs.join("/"))
    }

    let app_handle = window.app_handle().clone();
    let dir_owned = dir_path.to_string();
    let file_owned = exact_file_path.map(|s| s.to_string());

    window
        .run_on_main_thread(move || unsafe {
            let dir_reanchored = reanchor_ios_container_path(&app_handle, &dir_owned)
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|| dir_owned.clone());
            let dir_lc = dir_reanchored.to_ascii_lowercase();
            let is_non_browsable_staging = dir_lc.contains("/shared_inbox")
                || dir_lc.contains("/cineecatch_staged")
                || dir_lc.contains("/library/caches")
                || dir_lc.contains("/application support/")
                || (dir_lc.contains("/tmp") && !dir_lc.contains("/documents"));

            let effective_dir = if is_non_browsable_staging || dir_reanchored.trim().is_empty() {
                resolve_default_save_dir(&app_handle)
                    .to_string_lossy()
                    .to_string()
            } else {
                dir_reanchored
            };

            let norm_target = effective_dir
                .trim_end_matches('/')
                .strip_prefix("/private")
                .unwrap_or(effective_dir.trim_end_matches('/'));
            let bookmarks = load_ios_bookmarks(&app_handle);
            let mut resolved_fs_path: Option<String> = None;

            for key in ["save_dir", "icloud_downloads", "icloud_documents"] {
                if let Some((bm_path, b64)) = bookmarks.get(key) {
                    let norm_bm = bm_path
                        .trim_end_matches('/')
                        .strip_prefix("/private")
                        .unwrap_or(bm_path.trim_end_matches('/'));
                    if !norm_bm.is_empty()
                        && (norm_target == norm_bm
                            || norm_target.starts_with(&format!("{}/", norm_bm)))
                    {
                        if let Ok(bm_bytes) = decode_base64_bytes_clean(b64) {
                            let ns_data: *mut AnyObject = msg_send![
                                class!(NSData),
                                dataWithBytes: bm_bytes.as_ptr() as *const std::ffi::c_void,
                                length: bm_bytes.len()
                            ];
                            if !ns_data.is_null() {
                                let mut is_stale = Bool::NO;
                                let mut err: *mut AnyObject = std::ptr::null_mut();
                                let bm_url: *mut AnyObject = msg_send![
                                    class!(NSURL),
                                    URLByResolvingBookmarkData: ns_data,
                                    options: 0usize,
                                    relativeToURL: std::ptr::null_mut::<AnyObject>(),
                                    bookmarkDataIsStale: &mut is_stale as *mut Bool,
                                    error: &mut err as *mut *mut AnyObject
                                ];
                                if !bm_url.is_null() {
                                    let started: Bool =
                                        msg_send![bm_url, startAccessingSecurityScopedResource];
                                    let path_ns: *mut AnyObject = msg_send![bm_url, path];
                                    if !path_ns.is_null() {
                                        let ptr: *const std::ffi::c_char =
                                            msg_send![path_ns, UTF8String];
                                        if !ptr.is_null() {
                                            let base_p = CStr::from_ptr(ptr)
                                                .to_string_lossy()
                                                .trim_end_matches('/')
                                                .to_string();
                                            let full_p = if norm_target.len() > norm_bm.len() {
                                                let rel = norm_target[norm_bm.len()..]
                                                    .trim_start_matches('/');
                                                format!("{}/{}", base_p, rel)
                                            } else {
                                                base_p
                                            };
                                            resolved_fs_path = Some(full_p);
                                        }
                                    }
                                    if started.as_bool() {
                                        let _: () =
                                            msg_send![bm_url, stopAccessingSecurityScopedResource];
                                    }
                                }
                            }
                        }
                        break;
                    }
                }
            }

            let final_fs_path = resolved_fs_path.unwrap_or(effective_dir);
            let entry_cnt = std::fs::read_dir(&final_fs_path)
                .map(|rd| rd.flatten().count())
                .unwrap_or(0);
            // CRITICAL iOS 17-27 Files App Fix (v0.45.0 Item #13):
            // Passing the bare app `.../Documents` root to `shareddocuments://` often leaves iOS Files App stuck
            // on its previously remembered subfolder (e.g. an old empty `CineeCatch` folder)!
            // When the file lives directly in bare `.../Documents` and exists, passing the EXACT file path to
            // `shareddocuments://` forces Files App to navigate out of the stale folder directly to that file!
            let open_target_path = if final_fs_path.ends_with("/Documents") {
                if let Some(ref fp) = file_owned {
                    if std::path::Path::new(fp).is_file() {
                        fp.clone()
                    } else {
                        final_fs_path.clone()
                    }
                } else {
                    final_fs_path.clone()
                }
            } else {
                final_fs_path.clone()
            };
            let files_url = encode_ios_shareddocuments_path(&open_target_path);
            crate::logger::log_info(
                "ios_files",
                crate::logger::bi(
                    format!(
                        "调用 iOS 文件 App 打开：{}（目录内共 {} 项）",
                        open_target_path, entry_cnt
                    ),
                    format!(
                        "Opening iOS Files App: {} ({} entries in dir) -> {}",
                        open_target_path, entry_cnt, files_url
                    ),
                ),
            );

            let Ok(cstr) = CString::new(files_url) else { return };
            let ns_str: *mut AnyObject =
                msg_send![class!(NSString), stringWithUTF8String: cstr.as_ptr()];
            let ns_url: *mut AnyObject =
                msg_send![class!(NSURL), URLWithString: ns_str];
            if ns_url.is_null() {
                return;
            }
            let app: *mut AnyObject =
                msg_send![class!(UIApplication), sharedApplication];
            let empty_opts: *mut AnyObject = msg_send![class!(NSDictionary), dictionary];
            let _: () = msg_send![
                app,
                openURL: ns_url,
                options: empty_opts,
                completionHandler: std::ptr::null_mut::<AnyObject>()
            ];
        })
        .map_err(|e| format!("无法拉起 iOS 文件 App: {}", e))?;
    Ok(())
}

/// Native unified File + Folder multi-picker (v0.37.0 Item #5):
/// - macOS: native `NSOpenPanel` with BOTH `canChooseFiles = YES` and `canChooseDirectories = YES`
///   and `allowsMultipleSelection = YES` in one Finder browser!
/// - Windows/Linux: returns `Err("USE_CUSTOM_BROWSER")` so UI directly opens the built-in Unified File & Folder Browser!
#[tauri::command]
pub async fn pick_files_and_folders_native(
    window: tauri::WebviewWindow,
) -> Result<Vec<String>, String> {
    #[cfg(target_os = "macos")]
    {
        use objc2::runtime::{AnyObject, Bool};
        use objc2::{class, msg_send};
        use std::ffi::CStr;

        let (tx, rx) = tokio::sync::oneshot::channel::<Vec<String>>();
        window
            .run_on_main_thread(move || unsafe {
                let mut picked = Vec::new();
                let panel: *mut AnyObject = msg_send![class!(NSOpenPanel), openPanel];
                if !panel.is_null() {
                    let _: () = msg_send![panel, setCanChooseFiles: Bool::YES];
                    let _: () = msg_send![panel, setCanChooseDirectories: Bool::YES];
                    let _: () = msg_send![panel, setAllowsMultipleSelection: Bool::YES];
                    let _: () = msg_send![panel, setResolvesAliases: Bool::YES];
                    let resp: isize = msg_send![panel, runModal];
                    if resp == 1 {
                        let urls: *mut AnyObject = msg_send![panel, URLs];
                        if !urls.is_null() {
                            let count: usize = msg_send![urls, count];
                            for i in 0..count {
                                let url: *mut AnyObject = msg_send![urls, objectAtIndex: i];
                                if !url.is_null() {
                                    let p_ns: *mut AnyObject = msg_send![url, path];
                                    if !p_ns.is_null() {
                                        let cptr: *const std::ffi::c_char =
                                            msg_send![p_ns, UTF8String];
                                        if !cptr.is_null() {
                                            let s = CStr::from_ptr(cptr)
                                                .to_string_lossy()
                                                .to_string();
                                            if !s.is_empty() {
                                                picked.push(s);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                let _ = tx.send(picked);
            })
            .map_err(|e| format!("无法打开 macOS 文件与文件夹浏览器: {}", e))?;

        rx.await.map_err(|_| "CANCELLED".to_string())
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = window;
        Err("USE_CUSTOM_BROWSER".to_string())
    }
}

/// Quick-access sidebar roots for the built-in Unified File & Folder Browser (Windows & Linux) (v0.37.0 Item #5)
#[tauri::command]
pub fn get_fs_quick_roots() -> Vec<FsQuickRoot> {
    let mut roots = Vec::new();
    let mut push_if_exists = |label: &str, opt: Option<PathBuf>, kind: &str| {
        if let Some(p) = opt {
            if p.exists() && p.is_dir() {
                let s = clean_display_path(&p);
                if !roots.iter().any(|r: &FsQuickRoot| r.path == s) {
                    roots.push(FsQuickRoot {
                        label: label.to_string(),
                        path: s,
                        kind: kind.to_string(),
                    });
                }
            }
        }
    };

    push_if_exists("Desktop", dirs::desktop_dir(), "desktop");
    push_if_exists("Documents", dirs::document_dir(), "documents");
    push_if_exists("Downloads", dirs::download_dir(), "downloads");
    push_if_exists("Pictures", dirs::picture_dir(), "pictures");
    push_if_exists("Home", dirs::home_dir(), "home");

    #[cfg(target_os = "windows")]
    {
        for letter in b'A'..=b'Z' {
            let drv = format!("{}:\\", letter as char);
            let p = PathBuf::from(&drv);
            if p.exists() {
                roots.push(FsQuickRoot {
                    label: format!("{}:", letter as char),
                    path: drv,
                    kind: "drive".to_string(),
                });
            }
        }
    }

    #[cfg(all(unix, not(any(target_os = "android", target_os = "ios"))))]
    {
        push_if_exists("/", Some(PathBuf::from("/")), "drive");
        if Path::new("/media").exists() {
            push_if_exists("/media", Some(PathBuf::from("/media")), "drive");
        }
        if Path::new("/Volumes").exists() {
            push_if_exists("/Volumes", Some(PathBuf::from("/Volumes")), "drive");
        }
    }

    roots
}

/// Fast directory listing for the built-in Unified File & Folder Browser (Windows & Linux) (v0.37.0 Item #5)
#[tauri::command]
pub fn list_fs_entries(dir_path: String) -> Result<FsDirListing, String> {
    let target = if dir_path.trim().is_empty() {
        dirs::desktop_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."))
    } else {
        PathBuf::from(dir_path.trim())
    };
    if !target.exists() || !target.is_dir() {
        return Err(format!("目录不存在或无法访问: {}", target.display()));
    }
    let current_path = clean_display_path(&target);
    let parent_path = target.parent().map(clean_display_path);

    let read_dir =
        std::fs::read_dir(&target).map_err(|e| format!("无法读取目录 {}: {}", current_path, e))?;

    let mut entries = Vec::new();
    for entry in read_dir.flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.is_empty() {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let is_dir = meta.is_dir();
        let size_bytes = if is_dir { 0 } else { meta.len() };
        let modified = meta
            .modified()
            .ok()
            .map(|st| {
                let dt: chrono::DateTime<Local> = st.into();
                dt.format("%Y-%m-%d %H:%M").to_string()
            })
            .unwrap_or_default();
        entries.push(FsBrowserEntry {
            name,
            path: clean_display_path(&p),
            is_dir,
            size_bytes,
            modified,
        });
    }

    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    Ok(FsDirListing {
        current_path,
        parent_path,
        entries,
    })
}

#[tauri::command]
pub fn open_multiple_folders(
    window: tauri::WebviewWindow,
    file_paths: Vec<String>,
) -> Result<(), String> {
    let mut opened_dirs = HashSet::new();
    for fp in file_paths {
        let p = PathBuf::from(&fp);
        let dir_key = p
            .parent()
            .map(|d| d.to_string_lossy().to_string())
            .unwrap_or_else(|| fp.clone());
        if opened_dirs.insert(dir_key) {
            let _ = open_file_folder(window.clone(), fp);
        }
    }
    Ok(())
}

/// Read a local image file directly into a data URL for OCR drag-and-drop (bypasses plugin:fs ACL!) (v0.42.0 Item #15)
#[tauri::command]
pub async fn read_local_image_as_data_url(file_path: String) -> Result<(String, String), String> {
    use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
    let path = normalize_local_file_path(&file_path);
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|e| format!("读取图像文件失败: {}", e))?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("image.png")
        .to_string();
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| "png".to_string());
    let mime = match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "heic" | "heif" => "image/heic",
        _ => "image/png",
    };
    let data_url = format!("data:{};base64,{}", mime, BASE64.encode(&bytes));
    Ok((data_url, name))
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

    #[test]
    fn test_fat32_filesystem_detection_and_limit() {
        assert!(is_fat32_or_lower_fs("FAT32"));
        assert!(is_fat32_or_lower_fs("fat16"));
        assert!(is_fat32_or_lower_fs("FAT"));
        assert!(is_fat32_or_lower_fs("vfat"));
        assert!(is_fat32_or_lower_fs("msdos"));
        assert!(!is_fat32_or_lower_fs("NTFS"));
        assert!(!is_fat32_or_lower_fs("exFAT"));
        assert!(!is_fat32_or_lower_fs("APFS"));
        assert!(!is_fat32_or_lower_fs("ext4"));

        // Local temp dir is usually NTFS/APFS/ext4 -> 5GB check should succeed; 4GB-1 ALWAYS succeeds
        let temp = std::env::temp_dir();
        assert!(check_dest_fat32_limit(&temp, FAT32_MAX_FILE_BYTES).is_ok());
        #[cfg(target_os = "windows")]
        {
            let fs = detect_filesystem_type(&temp);
            assert!(fs.is_some());
        }
    }

    #[test]
    fn test_ios_container_uuid_reanchor() {
        let stale = "/private/var/mobile/Containers/Data/Application/02915D35-A5B1-4526-851B-33090EE810AB/Documents/CineeCatch";
        let live_doc = PathBuf::from(
            "/private/var/mobile/Containers/Data/Application/AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE/Documents",
        );
        let healed = reanchor_ios_container_path_with_live_doc(stale, &live_doc).unwrap();
        assert_eq!(
            healed.to_string_lossy().replace('\\', "/"),
            "/private/var/mobile/Containers/Data/Application/AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE/Documents/CineeCatch"
        );
        // Same UUID returns None (already live)
        assert!(reanchor_ios_container_path_with_live_doc(
            "/private/var/mobile/Containers/Data/Application/AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE/Documents",
            &live_doc
        )
        .is_none());
        // External iCloud Drive path returns None (never touched!)
        assert!(reanchor_ios_container_path_with_live_doc(
            "/private/var/mobile/Library/Mobile Documents/com~apple~CloudDocs/Downloads",
            &live_doc
        )
        .is_none());
    }

    #[test]
    fn test_batch_manifest_verification() {
        let committed = vec![
            CommittedBatchFile {
                file_name: "IMG_001.JPG".to_string(),
                rel_path: None,
                size_bytes: 1024,
                sha256: None,
                saved_path: "/tmp/IMG_001.JPG".to_string(),
                recorded_at: None,
            },
            CommittedBatchFile {
                file_name: "IMG_002_1.JPG".to_string(),
                rel_path: None,
                size_bytes: 2048,
                sha256: None,
                saved_path: "/tmp/IMG_002_1.JPG".to_string(),
                recorded_at: None,
            },
        ];
        let expected_ok = vec![
            BatchVerifyItem {
                file_name: "IMG_001.JPG".to_string(),
                rel_path: None,
                size_bytes: 1024,
            },
            BatchVerifyItem {
                file_name: "IMG_002.JPG".to_string(),
                rel_path: None,
                size_bytes: 2048,
            },
        ];
        let r1 = verify_batch_manifest_core(&committed, &expected_ok);
        assert!(r1.ok);
        assert_eq!(r1.verified_count, 2);

        let expected_drop = vec![
            BatchVerifyItem {
                file_name: "IMG_001.JPG".to_string(),
                rel_path: None,
                size_bytes: 1024,
            },
            BatchVerifyItem {
                file_name: "IMG_003.JPG".to_string(),
                rel_path: None,
                size_bytes: 4096,
            },
        ];
        let r2 = verify_batch_manifest_core(&committed, &expected_drop);
        assert!(!r2.ok);
        assert_eq!(r2.missing_indices, vec![1]);
    }
}
