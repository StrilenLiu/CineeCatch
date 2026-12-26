use crate::{
    capture::{
        decode_base64_bytes_clean, format_cineecatch_filename, write_files_clipboard_internal,
        write_html_clipboard_internal, write_image_clipboard_internal,
        write_text_clipboard_internal, LiveClipboardState,
    },
    logger::{log_error, log_info, log_warn},
    p2p::{
        build_cross_os_dest_path, clean_display_path, list_all_lan_ipv4s, normalize_local_file_path,
        resolve_default_save_dir, resolve_incoming_dest_dir_with_notice, sanitize_filename_pub,
        send_file_to_peer_with_target, P2pState, TransferControl, TransferProgressPayload,
        TransferRecord,
    },
    settings::SettingsState,
};
use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Key, Nonce,
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use chrono::Local;
use parking_lot::RwLock;
use rand::RngCore;
use rumqttc::{
    tokio_rustls::rustls::{ClientConfig, RootCertStore},
    AsyncClient, Event, Incoming, MqttOptions, QoS, TlsConfiguration, Transport,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter};
use tokio::sync::{mpsc, watch};

// 32 KB MQTT fallback pieces + 1 MB Concurrent Pipeline HTTPS Relay Streaming (v0.25.0):
// True concurrent send-while-receive pipeline with receiver-confirmed bytes as the single source of truth!
const CHUNK_RAW_BYTES: usize = 32 * 1024;
const PIPELINE_PIECE_BYTES: usize = 1024 * 1024; // 1 MB per encrypted pipeline piece
const PIPELINE_UPLOAD_CONCURRENCY: usize = 2;
const INIT_WINDOW_CHUNKS: usize = 8;
const MIN_WINDOW_CHUNKS: usize = 2;
const MAX_WINDOW_CHUNKS: usize = 24;
const MAGIC_JSON_FRAME: u8 = 0xCC;
const MAGIC_BIN_CHUNK: u8 = 0xCB;
const MAGIC_RELAY_BLOB: u8 = 0xCE;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudPeer {
    pub device_id: String,
    pub device_name: String,
    pub os: String,
    pub last_seen_secs: u64,
    #[serde(default = "cloud_default_true")]
    pub peer_checked_me: bool,
}

fn cloud_default_true() -> bool {
    true
}

#[derive(Debug)]
struct CloudPeerEntry {
    pub device_id: String,
    pub device_name: String,
    pub os: String,
    pub local_ip: Option<String>,
    pub local_ips: Vec<String>,
    pub http_port: Option<u16>,
    pub last_seen: Instant,
    pub blocked_peers: HashSet<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudRoomStatus {
    pub connected: bool,
    pub connecting: bool,
    pub room_masked: String,
    pub relay_endpoint: String,
    pub error: Option<String>,
    pub peers: Vec<CloudPeer>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
enum RoomEnvelope {
    #[serde(rename = "presence")]
    Presence {
        sender_id: String,
        sender_name: String,
        os: String,
        reply_needed: bool,
        #[serde(default)]
        local_ip: Option<String>,
        #[serde(default)]
        local_ips: Vec<String>,
        #[serde(default)]
        http_port: Option<u16>,
        #[serde(default)]
        blocked_peers: Vec<String>,
    },
    #[serde(rename = "leave")]
    Leave { sender_id: String },
    #[serde(rename = "text")]
    ClipboardText {
        transfer_id: String,
        target_id: Option<String>,
        sender_id: String,
        sender_name: String,
        text: String,
        #[serde(default)]
        html: Option<String>,
        #[serde(default)]
        is_auto_sync: bool,
    },
    #[serde(rename = "chunk_start")]
    ChunkStart {
        transfer_id: String,
        target_id: Option<String>,
        sender_id: String,
        sender_name: String,
        kind: String, // "image" | "file"
        file_name: String,
        total_bytes: u64,
        total_chunks: u32,
        #[serde(default)]
        sha256: String,
        #[serde(default)]
        is_auto_sync: bool,
        #[serde(default)]
        batch_id: Option<String>,
        #[serde(default)]
        target_dir: Option<String>,
        #[serde(default)]
        rel_path: Option<String>,
    },
    #[serde(rename = "window_sync")]
    WindowSync {
        transfer_id: String,
        target_id: Option<String>,
        sender_id: String,
        up_to_chunk: u32,
        is_final: bool,
        #[serde(default)]
        sha256: String,
    },
    #[serde(rename = "chunk_end")]
    ChunkEnd {
        transfer_id: String,
        target_id: Option<String>,
        sender_id: String,
        #[serde(default)]
        sha256: String,
    },
    #[serde(rename = "chunk_status")]
    ChunkStatus {
        transfer_id: String,
        target_sender_id: String,
        #[serde(default)]
        responder_id: String,
        complete: bool,
        #[serde(default)]
        missing_chunks: Vec<u32>,
        #[serde(default)]
        have_chunks: Vec<u32>,
        #[serde(default)]
        received_bytes: u64,
        #[serde(default)]
        error: Option<String>,
        #[serde(default)]
        notice: Option<String>,
    },
    #[serde(rename = "chunk_cancel")]
    ChunkCancel {
        transfer_id: String,
        sender_id: String,
    },
    #[serde(rename = "relay_upload_progress")]
    RelayUploadProgress {
        transfer_id: String,
        target_id: Option<String>,
        sender_id: String,
        file_name: String,
        transferred_bytes: u64,
        total_bytes: u64,
        percent: f32,
        speed_bps: u64,
        status: String,
    },
    #[serde(rename = "relay_file_offer")]
    RelayFileOffer {
        transfer_id: String,
        target_id: Option<String>,
        sender_id: String,
        sender_name: String,
        kind: String, // "image" | "file"
        file_name: String,
        total_bytes: u64,
        sha256: String,
        download_url: String,
        #[serde(default)]
        is_auto_sync: bool,
        #[serde(default)]
        batch_id: Option<String>,
        #[serde(default)]
        target_dir: Option<String>,
        #[serde(default)]
        rel_path: Option<String>,
    },
    #[serde(rename = "relay_progress")]
    RelayProgress {
        transfer_id: String,
        target_sender_id: String,
        #[serde(default)]
        responder_id: String,
        received_bytes: u64,
        total_bytes: u64,
        done: bool,
        #[serde(default)]
        error: Option<String>,
        #[serde(default)]
        notice: Option<String>,
    },
    /// v0.25.0 1MB Pipeline Chunked Streaming: session header announcing piece count & metadata
    #[serde(rename = "relay_stream_start")]
    RelayStreamStart {
        transfer_id: String,
        target_id: Option<String>,
        sender_id: String,
        sender_name: String,
        kind: String, // "image" | "file"
        file_name: String,
        total_bytes: u64,
        total_pieces: u32,
        sha256: String,
        #[serde(default)]
        is_auto_sync: bool,
        #[serde(default)]
        batch_id: Option<String>,
        #[serde(default)]
        target_dir: Option<String>,
        #[serde(default)]
        rel_path: Option<String>,
    },
    /// v0.25.0 1MB Pipeline Chunked Streaming: per-piece encrypted download offer (fired immediately as each 1MB piece uploads!)
    #[serde(rename = "relay_piece_offer")]
    RelayPieceOffer {
        transfer_id: String,
        target_id: Option<String>,
        sender_id: String,
        piece_index: u32,
        total_pieces: u32,
        piece_bytes: u64,
        piece_sha256: String,
        download_url: String,
    },
    /// v0.25.0 1MB Pipeline Chunked Streaming: receiver-confirmed bytes & piece bitmap (SINGLE SOURCE OF TRUTH for both progress bars!)
    #[serde(rename = "relay_stream_progress")]
    RelayStreamProgress {
        transfer_id: String,
        target_sender_id: String,
        #[serde(default)]
        responder_id: String,
        confirmed_bytes: u64,
        total_bytes: u64,
        #[serde(default)]
        have_pieces: Vec<u32>,
        done: bool,
        #[serde(default)]
        error: Option<String>,
        #[serde(default)]
        notice: Option<String>,
    },
}

#[derive(Debug, Clone)]
struct StreamProgressSignal {
    responder_id: String,
    confirmed_bytes: u64,
    total_bytes: u64,
    have_pieces: Vec<u32>,
    done: bool,
    error: Option<String>,
    notice: Option<String>,
}

struct IncomingPipelineStream {
    transfer_id: String,
    sender_id: String,
    sender_name: String,
    kind: String,
    file_name: String,
    total_bytes: u64,
    total_pieces: u32,
    expected_sha256: String,
    is_auto_sync: bool,
    batch_id: Option<String>,
    target_dir: Option<String>,
    rel_path: Option<String>,
    started_at: Instant,
    completed_pieces: RwLock<HashMap<u32, u64>>,
    in_flight_pieces: RwLock<HashSet<u32>>,
    in_progress_bytes: RwLock<HashMap<u32, u64>>,
    finalized: std::sync::atomic::AtomicBool,
}

impl IncomingPipelineStream {
    fn confirmed_bytes(&self) -> u64 {
        let done_sum: u64 = self.completed_pieces.read().values().sum();
        let active_sum: u64 = self.in_progress_bytes.read().values().sum();
        (done_sum + active_sum).min(self.total_bytes)
    }

    fn have_pieces_vec(&self) -> Vec<u32> {
        let mut v: Vec<u32> = self.completed_pieces.read().keys().copied().collect();
        v.sort_unstable();
        v
    }
}

#[derive(Debug, Clone)]
struct RelayProgressSignal {
    responder_id: String,
    received_bytes: u64,
    total_bytes: u64,
    done: bool,
    error: Option<String>,
    notice: Option<String>,
}

#[derive(Debug, Clone)]
struct ChunkStatusSignal {
    responder_id: String,
    complete: bool,
    missing_chunks: Vec<u32>,
    have_chunks: Vec<u32>,
    received_bytes: u64,
    error: Option<String>,
    notice: Option<String>,
}

struct IncomingAssembly {
    sender_id: String,
    sender_name: String,
    kind: String,
    file_name: String,
    total_bytes: u64,
    total_chunks: u32,
    expected_sha256: String,
    is_auto_sync: bool,
    batch_id: Option<String>,
    target_dir: Option<String>,
    rel_path: Option<String>,
    end_signaled: bool,
    received_chunks: HashMap<u32, Vec<u8>>,
    received_bytes: u64,
    started_at: Instant,
}

struct ActiveSession {
    client: AsyncClient,
    topic: String,
    cipher_key: [u8; 32],
    stop_tx: watch::Sender<bool>,
}

pub struct CloudRoomState {
    session: RwLock<Option<ActiveSession>>,
    peers: RwLock<HashMap<String, CloudPeerEntry>>,
    connected: RwLock<bool>,
    connecting: RwLock<bool>,
    room_code: RwLock<String>,
    relay_endpoint: RwLock<String>,
    last_error: RwLock<Option<String>>,
    active_controls: RwLock<HashMap<String, watch::Sender<TransferControl>>>,
    ack_waiters: RwLock<HashMap<String, mpsc::UnboundedSender<ChunkStatusSignal>>>,
    relay_waiters: RwLock<HashMap<String, mpsc::UnboundedSender<RelayProgressSignal>>>,
    stream_waiters: RwLock<HashMap<String, mpsc::UnboundedSender<StreamProgressSignal>>>,
    stream_receives: RwLock<HashMap<String, Arc<IncomingPipelineStream>>>,
    piece_url_cache: RwLock<HashMap<(String, u32), (String, Instant)>>,
    in_flight_relays: RwLock<HashSet<String>>,
    relay_url_cache: RwLock<HashMap<String, (String, Instant)>>,
    lan_route_cache: RwLock<HashMap<String, (String, u16, Instant)>>,
    cancelled_ids: RwLock<Vec<String>>,
    app_handle: AppHandle,
    p2p_state: Arc<P2pState>,
    settings_state: Arc<SettingsState>,
}

/// Global persistent pooled HTTPS client (reuses TLS sessions & HTTP/2 connections across multi-file batches!)
fn shared_relay_http_client() -> &'static reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(180))
            .connect_timeout(Duration::from_secs(12))
            .tcp_keepalive(Some(Duration::from_secs(20)))
            .pool_max_idle_per_host(8)
            .user_agent("CineeCatch/0.17.0")
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

/// Build a true 64KB-chunked streaming multipart Part that reports real-time upload progress
/// AND honors Pause / Resume / Stop immediately on every 64KB slice! (Item #4)
fn make_streaming_upload_part(
    enc_blob: Arc<Vec<u8>>,
    ctrl_rx: watch::Receiver<TransferControl>,
    on_progress: Arc<dyn Fn(u64, u64, &str) + Send + Sync>,
) -> Result<reqwest::multipart::Part, String> {
    const SLICE: usize = 64 * 1024;
    let total = enc_blob.len() as u64;
    let stream = futures_util::stream::unfold((0usize, ctrl_rx), move |(offset, mut rx)| {
        let data = enc_blob.clone();
        let cb = on_progress.clone();
        async move {
            if offset >= data.len() {
                return None;
            }
            // Honor Pause / Stop immediately before streaming each 64KB chunk!
            loop {
                let state_now = *rx.borrow();
                match state_now {
                    TransferControl::Running => break,
                    TransferControl::Stopped => {
                        return Some((
                            Err(std::io::Error::new(
                                std::io::ErrorKind::Interrupted,
                                "传输已停止",
                            )),
                            (data.len(), rx),
                        ));
                    }
                    TransferControl::Paused => {
                        cb(offset as u64, total, "paused");
                        if rx.changed().await.is_err() {
                            return Some((
                                Err(std::io::Error::new(
                                    std::io::ErrorKind::Interrupted,
                                    "传输已停止",
                                )),
                                (data.len(), rx),
                            ));
                        }
                    }
                }
            }
            let end = (offset + SLICE).min(data.len());
            let chunk = bytes::Bytes::copy_from_slice(&data[offset..end]);
            cb(end as u64, total, "transferring");
            Some((Ok::<bytes::Bytes, std::io::Error>(chunk), (end, rx)))
        }
    });
    let body = reqwest::Body::wrap_stream(stream);
    reqwest::multipart::Part::stream_with_length(body, total)
        .file_name("payload.ccenc")
        .mime_str("application/octet-stream")
        .map_err(|e| e.to_string())
}

/// Upload AES-256-GCM encrypted opaque ciphertext blob over pooled HTTPS TCP with:
/// - Round-robin multi-host rotation (prevents HTTP 429 on rapid multi-photo batches!)
/// - Real-time 64KB streaming upload progress + instant Pause/Stop support
/// - 4 verified hosts failover: tmpfiles.org / litterbox.catbox.moe / temp.sh / 0x0.st
async fn upload_encrypted_blob_https(
    enc_blob: Vec<u8>,
    ctrl_rx: watch::Receiver<TransferControl>,
    on_progress: Arc<dyn Fn(u64, u64, &str) + Send + Sync>,
) -> Result<String, String> {
    static HOST_ROTATION: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let client = shared_relay_http_client();
    let blob_arc = Arc::new(enc_blob);
    let start_host = HOST_ROTATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 3;
    let order = [start_host, (start_host + 1) % 3, (start_host + 2) % 3, 3];
    let mut errors = Vec::new();

    for host_idx in order {
        if *ctrl_rx.borrow() == TransferControl::Stopped {
            return Err("传输已停止".to_string());
        }
        match host_idx {
            0 => {
                let part = make_streaming_upload_part(blob_arc.clone(), ctrl_rx.clone(), on_progress.clone())?;
                let form = reqwest::multipart::Form::new().part("file", part);
                match client
                    .post("https://tmpfiles.org/api/v1/upload")
                    .multipart(form)
                    .send()
                    .await
                {
                    Ok(resp) if resp.status().is_success() => {
                        if let Ok(v) = resp.json::<serde_json::Value>().await {
                            if let Some(raw_url) = v
                                .get("data")
                                .and_then(|d| d.get("url"))
                                .and_then(|u| u.as_str())
                            {
                                let dl_url = raw_url
                                    .replace("http://tmpfiles.org/", "https://tmpfiles.org/dl/")
                                    .replace("https://tmpfiles.org/", "https://tmpfiles.org/dl/");
                                return Ok(dl_url);
                            }
                        }
                        errors.push("tmpfiles: bad JSON".to_string());
                    }
                    Ok(resp) => errors.push(format!("tmpfiles: HTTP {}", resp.status())),
                    Err(e) => {
                        if *ctrl_rx.borrow() == TransferControl::Stopped {
                            return Err("传输已停止".to_string());
                        }
                        errors.push(format!("tmpfiles: {}", e));
                    }
                }
            }
            1 => {
                let part = make_streaming_upload_part(blob_arc.clone(), ctrl_rx.clone(), on_progress.clone())?;
                let form = reqwest::multipart::Form::new()
                    .text("reqtype", "fileupload")
                    .text("time", "1h")
                    .part("fileToUpload", part);
                match client
                    .post("https://litterbox.catbox.moe/resources/internals/api.php")
                    .multipart(form)
                    .send()
                    .await
                {
                    Ok(resp) if resp.status().is_success() => {
                        if let Ok(txt) = resp.text().await {
                            let trimmed = txt.trim();
                            if trimmed.starts_with("https://") {
                                return Ok(trimmed.to_string());
                            }
                        }
                        errors.push("litterbox: invalid URL".to_string());
                    }
                    Ok(resp) => errors.push(format!("litterbox: HTTP {}", resp.status())),
                    Err(e) => {
                        if *ctrl_rx.borrow() == TransferControl::Stopped {
                            return Err("传输已停止".to_string());
                        }
                        errors.push(format!("litterbox: {}", e));
                    }
                }
            }
            2 => {
                let part = make_streaming_upload_part(blob_arc.clone(), ctrl_rx.clone(), on_progress.clone())?;
                let form = reqwest::multipart::Form::new().part("file", part);
                match client
                    .post("https://temp.sh/upload")
                    .multipart(form)
                    .send()
                    .await
                {
                    Ok(resp) if resp.status().is_success() => {
                        if let Ok(txt) = resp.text().await {
                            let trimmed = txt.trim();
                            if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
                                return Ok(trimmed.replace("http://", "https://"));
                            }
                        }
                        errors.push("temp.sh: invalid URL".to_string());
                    }
                    Ok(resp) => errors.push(format!("temp.sh: HTTP {}", resp.status())),
                    Err(e) => {
                        if *ctrl_rx.borrow() == TransferControl::Stopped {
                            return Err("传输已停止".to_string());
                        }
                        errors.push(format!("temp.sh: {}", e));
                    }
                }
            }
            _ => {
                let part = make_streaming_upload_part(blob_arc.clone(), ctrl_rx.clone(), on_progress.clone())?;
                let form = reqwest::multipart::Form::new().part("file", part);
                match client
                    .post("https://0x0.st")
                    .multipart(form)
                    .send()
                    .await
                {
                    Ok(resp) if resp.status().is_success() => {
                        if let Ok(txt) = resp.text().await {
                            let trimmed = txt.trim();
                            if trimmed.starts_with("https://") {
                                return Ok(trimmed.to_string());
                            }
                        }
                        errors.push("0x0.st: invalid URL".to_string());
                    }
                    Ok(resp) => errors.push(format!("0x0.st: HTTP {}", resp.status())),
                    Err(e) => {
                        if *ctrl_rx.borrow() == TransferControl::Stopped {
                            return Err("传输已停止".to_string());
                        }
                        errors.push(format!("0x0.st: {}", e));
                    }
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(180)).await;
    }

    Err(errors.join(" | "))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

/// Deterministic BitTorrent/eMule-style transfer fingerprint UUID so retries & reconnects
/// resume the exact same `.part` piece-bitmap on disk instead of starting from 0%!
fn deterministic_transfer_uuid(
    sender_id: &str,
    target_id: Option<&str>,
    file_name: &str,
    total_bytes: u64,
    payload_sha256: &str,
) -> uuid::Uuid {
    let mut h = Sha256::new();
    h.update(b"cineecatch-resume-v7:");
    h.update(sender_id.as_bytes());
    h.update(b":");
    h.update(target_id.unwrap_or("*").as_bytes());
    h.update(b":");
    h.update(file_name.as_bytes());
    h.update(b":");
    h.update(total_bytes.to_le_bytes());
    h.update(b":");
    h.update(payload_sha256.as_bytes());
    let digest = h.finalize();
    let mut b = [0u8; 16];
    b.copy_from_slice(&digest[..16]);
    uuid::Uuid::from_bytes(b)
}

fn resume_cache_dir(state: &CloudRoomState) -> PathBuf {
    let save_dir = state.p2p_state.profile.read().save_dir.clone();
    let base = if !save_dir.is_empty() {
        PathBuf::from(&save_dir)
    } else {
        resolve_default_save_dir(&state.app_handle)
    };
    base.join(".cineecatch_resume")
}

fn load_resume_pieces_from_disk(
    state: &CloudRoomState,
    transfer_id: &str,
    total_chunks: u32,
) -> HashMap<u32, Vec<u8>> {
    let mut out = HashMap::new();
    let dir = resume_cache_dir(state).join(transfer_id);
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                if let Ok(idx) = stem.parse::<u32>() {
                    if idx < total_chunks {
                        if let Ok(bytes) = std::fs::read(&p) {
                            out.insert(idx, bytes);
                        }
                    }
                }
            }
        }
    }
    out
}

fn persist_resume_piece_to_disk(
    state: &CloudRoomState,
    transfer_id: &str,
    chunk_index: u32,
    data: &[u8],
) {
    let dir = resume_cache_dir(state).join(transfer_id);
    if std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::write(dir.join(format!("{}.piece", chunk_index)), data);
    }
}

fn cleanup_resume_pieces_on_disk(state: &CloudRoomState, transfer_id: &str) {
    let dir = resume_cache_dir(state).join(transfer_id);
    let _ = std::fs::remove_dir_all(&dir);
}

fn derive_topic_and_key(passphrase: &str) -> (String, [u8; 32]) {
    let normalized = passphrase.trim();
    let mut topic_hasher = Sha256::new();
    topic_hasher.update(b"cineecatch-v2-topic-salt:");
    topic_hasher.update(normalized.as_bytes());
    let topic_hex = hex::encode(topic_hasher.finalize());
    let topic = format!("cineecatch/v2/room/{}", &topic_hex[..32]);

    let mut key_hasher = Sha256::new();
    key_hasher.update(b"cineecatch-v2-aes256gcm-key:");
    key_hasher.update(normalized.as_bytes());
    let key_digest = key_hasher.finalize();
    let mut key = [0u8; 32];
    key.copy_from_slice(&key_digest);
    (topic, key)
}

fn encrypt_raw_bytes(
    magic: u8,
    key_bytes: &[u8; 32],
    plaintext: &[u8],
) -> Result<Vec<u8>, String> {
    let key = Key::<Aes256Gcm>::from_slice(key_bytes);
    let cipher = Aes256Gcm::new(key);

    let mut nonce_bytes = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);

    let ciphertext = cipher
        .encrypt(nonce, plaintext)
        .map_err(|_| "AES-256-GCM encrypt failed".to_string())?;

    let mut out = Vec::with_capacity(1 + 12 + ciphertext.len());
    out.push(magic);
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

fn decrypt_raw_bytes(key_bytes: &[u8; 32], packet: &[u8]) -> Result<(u8, Vec<u8>), String> {
    if packet.is_empty() {
        return Err("Empty packet".to_string());
    }
    let (magic, rest) = if packet[0] == MAGIC_JSON_FRAME
        || packet[0] == MAGIC_BIN_CHUNK
        || packet[0] == MAGIC_RELAY_BLOB
    {
        (packet[0], &packet[1..])
    } else {
        (MAGIC_JSON_FRAME, packet)
    };

    if rest.len() < 28 {
        return Err("Packet too short".to_string());
    }
    let (nonce_bytes, ciphertext) = rest.split_at(12);
    let key = Key::<Aes256Gcm>::from_slice(key_bytes);
    let cipher = Aes256Gcm::new(key);
    let nonce = Nonce::from_slice(nonce_bytes);

    let plaintext = cipher
        .decrypt(nonce, ciphertext)
        .map_err(|_| "Decrypt failed".to_string())?;
    Ok((magic, plaintext))
}

fn encrypt_envelope(key_bytes: &[u8; 32], env: &RoomEnvelope) -> Result<Vec<u8>, String> {
    let plaintext = serde_json::to_vec(env).map_err(|e| e.to_string())?;
    encrypt_raw_bytes(MAGIC_JSON_FRAME, key_bytes, &plaintext)
}

fn encrypt_binary_chunk(
    key_bytes: &[u8; 32],
    transfer_uuid: &uuid::Uuid,
    sender_uuid: &uuid::Uuid,
    chunk_index: u32,
    slice: &[u8],
) -> Result<Vec<u8>, String> {
    let mut plain = Vec::with_capacity(36 + slice.len());
    plain.extend_from_slice(transfer_uuid.as_bytes());
    plain.extend_from_slice(sender_uuid.as_bytes());
    plain.extend_from_slice(&chunk_index.to_be_bytes());
    plain.extend_from_slice(slice);
    encrypt_raw_bytes(MAGIC_BIN_CHUNK, key_bytes, &plain)
}

fn build_rustls_transport(is_wss: bool) -> Transport {
    let mut root_store = RootCertStore::empty();
    root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());

    let tls_cfg = ClientConfig::builder()
        .with_root_certificates(root_store)
        .with_no_client_auth();

    let rumqttc_tls = TlsConfiguration::Rustls(Arc::new(tls_cfg));
    if is_wss {
        Transport::wss_with_config(rumqttc_tls)
    } else {
        Transport::tls_with_config(rumqttc_tls)
    }
}

fn parse_relay_endpoint(endpoint: &str) -> (String, u16, bool) {
    let ep = endpoint.trim();
    if ep.starts_with("wss://") {
        let without_scheme = ep.trim_start_matches("wss://");
        let host_port = without_scheme
            .split('/')
            .next()
            .unwrap_or("broker.emqx.io:8084");
        let port = host_port
            .rsplit_once(':')
            .and_then(|(_, p)| p.parse::<u16>().ok())
            .unwrap_or(443);
        (ep.to_string(), port, true)
    } else {
        let clean = ep
            .trim_start_matches("mqtts://")
            .trim_start_matches("ssl://")
            .trim_start_matches("tls://")
            .split('/')
            .next()
            .unwrap_or("broker.emqx.io:8883");
        if let Some((h, p)) = clean.rsplit_once(':') {
            let port = p.parse::<u16>().unwrap_or(8883);
            (h.to_string(), port, false)
        } else {
            (clean.to_string(), 8883, false)
        }
    }
}

impl CloudRoomState {
    pub fn new(
        app_handle: AppHandle,
        p2p_state: Arc<P2pState>,
        settings_state: Arc<SettingsState>,
    ) -> Arc<Self> {
        let saved_cfg = settings_state.get();
        let state = Arc::new(Self {
            session: RwLock::new(None),
            peers: RwLock::new(HashMap::new()),
            connected: RwLock::new(false),
            connecting: RwLock::new(false),
            room_code: RwLock::new(String::new()),
            relay_endpoint: RwLock::new(saved_cfg.relay_endpoint.clone()),
            last_error: RwLock::new(None),
            active_controls: RwLock::new(HashMap::new()),
            ack_waiters: RwLock::new(HashMap::new()),
            relay_waiters: RwLock::new(HashMap::new()),
            stream_waiters: RwLock::new(HashMap::new()),
            stream_receives: RwLock::new(HashMap::new()),
            piece_url_cache: RwLock::new(HashMap::new()),
            in_flight_relays: RwLock::new(HashSet::new()),
            relay_url_cache: RwLock::new(HashMap::new()),
            lan_route_cache: RwLock::new(HashMap::new()),
            cancelled_ids: RwLock::new(Vec::new()),
            app_handle,
            p2p_state,
            settings_state,
        });

        if saved_cfg.saved_room_passphrase.trim().len() >= 4 {
            let st = state.clone();
            let pass = saved_cfg.saved_room_passphrase;
            let ep = saved_cfg.relay_endpoint;
            tauri::async_runtime::spawn(async move {
                let _ = st.join_room(pass, Some(ep)).await;
            });
        }

        state
    }

    pub fn is_connected(&self) -> bool {
        *self.connected.read()
    }

    pub fn set_control(&self, transfer_id: &str, ctrl: TransferControl) -> bool {
        if ctrl == TransferControl::Stopped {
            return self.trigger_cancel(transfer_id);
        }
        if let Some(tx) = self.active_controls.read().get(transfer_id) {
            let _ = tx.send(ctrl);
            true
        } else {
            false
        }
    }

    pub fn trigger_cancel(&self, transfer_id: &str) -> bool {
        {
            let mut c = self.cancelled_ids.write();
            c.push(transfer_id.to_string());
            if c.len() > 40 {
                c.remove(0);
            }
        }
        self.ack_waiters.write().remove(transfer_id);
        self.relay_waiters.write().remove(transfer_id);
        self.stream_waiters.write().remove(transfer_id);
        self.stream_receives.write().remove(transfer_id);
        let had_sender = if let Some(tx) = self.active_controls.write().remove(transfer_id) {
            let _ = tx.send(TransferControl::Stopped);
            true
        } else {
            false
        };

        let sess_info = self
            .session
            .read()
            .as_ref()
            .map(|s| (s.client.clone(), s.topic.clone(), s.cipher_key));
        if let Some((client, topic, key)) = sess_info {
            let my_id = self.p2p_state.profile.read().device_id.clone();
            let tid = transfer_id.to_string();
            tauri::async_runtime::spawn(async move {
                if let Ok(pkt) = encrypt_envelope(
                    &key,
                    &RoomEnvelope::ChunkCancel {
                        transfer_id: tid,
                        sender_id: my_id,
                    },
                ) {
                    let _ = client.publish(&topic, QoS::AtMostOnce, false, pkt).await;
                }
            });
        }
        had_sender
    }

    pub fn get_status(&self) -> CloudRoomStatus {
        let now = Instant::now();
        let mut peers_map = self.peers.write();
        // Generous 95s peer liveness window so active transfers / brief Wi-Fi hiccups never drop online devices! (Item #8)
        peers_map.retain(|_, p| now.duration_since(p.last_seen) < Duration::from_secs(95));

        let mut peers: Vec<CloudPeer> = peers_map
            .values()
            .map(|p| CloudPeer {
                device_id: p.device_id.clone(),
                device_name: p.device_name.clone(),
                os: p.os.clone(),
                last_seen_secs: now.duration_since(p.last_seen).as_secs(),
                peer_checked_me: !self.p2p_state.is_blocked_by_peer(&p.blocked_peers),
            })
            .collect();
        peers.sort_by(|a, b| a.device_name.cmp(&b.device_name));

        let code = self.room_code.read().clone();
        CloudRoomStatus {
            connected: *self.connected.read(),
            connecting: *self.connecting.read(),
            room_masked: code,
            relay_endpoint: self.relay_endpoint.read().clone(),
            error: self.last_error.read().clone(),
            peers,
        }
    }

    fn emit_status(&self) {
        let _ = self.app_handle.emit("cloud://status", self.get_status());
    }

    pub fn broadcast_presence_now(&self) {
        let sess_info = self
            .session
            .read()
            .as_ref()
            .map(|s| (s.client.clone(), s.topic.clone(), s.cipher_key));
        let Some((client, topic, cipher_key)) = sess_info else {
            return;
        };
        let (my_id, my_name, my_os, my_ip, my_port) = {
            let p = self.p2p_state.profile.read();
            (
                p.device_id.clone(),
                p.device_name.clone(),
                p.os.clone(),
                p.local_ip.clone(),
                p.http_port,
            )
        };
        let blocked = self.p2p_state.get_blocked_peers_vec();
        let env = RoomEnvelope::Presence {
            sender_id: my_id,
            sender_name: my_name,
            os: my_os,
            reply_needed: false,
            local_ip: if my_ip.is_empty() || my_ip == "127.0.0.1" {
                None
            } else {
                Some(my_ip)
            },
            local_ips: list_all_lan_ipv4s(),
            http_port: Some(my_port),
            blocked_peers: blocked,
        };
        tauri::async_runtime::spawn(async move {
            if let Ok(pkt) = encrypt_envelope(&cipher_key, &env) {
                let _ = client.publish(&topic, QoS::AtMostOnce, false, pkt).await;
            }
        });
    }

    pub async fn leave_room(&self) {
        let old = self.session.write().take();
        if let Some(sess) = old {
            let my_id = self.p2p_state.profile.read().device_id.clone();
            if let Ok(pkt) =
                encrypt_envelope(&sess.cipher_key, &RoomEnvelope::Leave { sender_id: my_id })
            {
                let _ = sess
                    .client
                    .publish(&sess.topic, QoS::AtMostOnce, false, pkt)
                    .await;
            }
            let _ = sess.stop_tx.send(true);
            let _ = sess.client.disconnect().await;
        }
        self.peers.write().clear();
        *self.connected.write() = false;
        *self.connecting.write() = false;
        *self.room_code.write() = String::new();
        *self.last_error.write() = None;
        self.settings_state.set_room_passphrase("", None);
        self.emit_status();
    }

    pub async fn join_room(
        self: &Arc<Self>,
        passphrase: String,
        endpoint_override: Option<String>,
    ) -> Result<CloudRoomStatus, String> {
        let trimmed = passphrase.trim().to_string();
        if trimmed.len() < 4 {
            return Err("配对口令至少需要 4 个字符".to_string());
        }

        let prev = self.session.write().take();
        if let Some(s) = prev {
            let _ = s.stop_tx.send(true);
            let _ = s.client.disconnect().await;
        }
        self.peers.write().clear();

        let endpoint = endpoint_override
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| self.settings_state.get().relay_endpoint);

        *self.relay_endpoint.write() = endpoint.clone();
        *self.room_code.write() = trimmed.clone();
        *self.connecting.write() = true;
        *self.connected.write() = false;
        *self.last_error.write() = None;
        self.settings_state
            .set_room_passphrase(&trimmed, Some(&endpoint));
        self.emit_status();

        let (topic, cipher_key) = derive_topic_and_key(&trimmed);
        let (host, port, is_wss) = parse_relay_endpoint(&endpoint);

        let client_id = format!("cineecatch-{}", &uuid::Uuid::new_v4().to_string()[..12]);
        let mut mqttoptions = MqttOptions::new(client_id, host, port);
        // 45s keepalive prevents spurious EMQX broker disconnects during heavy transfers or mobile brief sleep (Item #8)
        mqttoptions.set_keep_alive(Duration::from_secs(45));
        mqttoptions.set_clean_session(true);
        mqttoptions.set_inflight(32);
        mqttoptions.set_max_packet_size(512 * 1024, 512 * 1024);
        mqttoptions.set_transport(build_rustls_transport(is_wss));

        let (client, mut eventloop) = AsyncClient::new(mqttoptions, 256);
        let (stop_tx, mut stop_rx) = watch::channel(false);

        *self.session.write() = Some(ActiveSession {
            client: client.clone(),
            topic: topic.clone(),
            cipher_key,
            stop_tx,
        });

        client
            .subscribe(&topic, QoS::AtMostOnce)
            .await
            .map_err(|e| format!("订阅加密频道失败: {}", e))?;

        let hb_state = self.clone();
        let hb_client = client.clone();
        let hb_topic = topic.clone();
        let mut hb_stop = stop_rx.clone();
        tauri::async_runtime::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(9));
            let mut first = true;
            loop {
                tokio::select! {
                    _ = hb_stop.changed() => break,
                    _ = ticker.tick() => {
                        if !*hb_state.connected.read() && !first {
                            continue;
                        }
                        first = false;
                        let (my_id, my_name, my_os, my_ip, my_port) = {
                            let p = hb_state.p2p_state.profile.read();
                            (
                                p.device_id.clone(),
                                p.device_name.clone(),
                                p.os.clone(),
                                p.local_ip.clone(),
                                p.http_port,
                            )
                        };
                        let env = RoomEnvelope::Presence {
                            sender_id: my_id,
                            sender_name: my_name,
                            os: my_os,
                            reply_needed: true,
                            local_ip: if my_ip.is_empty() || my_ip == "127.0.0.1" {
                                None
                            } else {
                                Some(my_ip)
                            },
                            local_ips: list_all_lan_ipv4s(),
                            http_port: Some(my_port),
                            blocked_peers: hb_state.p2p_state.get_blocked_peers_vec(),
                        };
                        if let Ok(pkt) = encrypt_envelope(&cipher_key, &env) {
                            let _ = hb_client.publish(&hb_topic, QoS::AtMostOnce, false, pkt).await;
                        }
                    }
                }
            }
        });

        let loop_state = self.clone();
        let loop_client = client;
        let loop_topic = topic;
        tauri::async_runtime::spawn(async move {
            let mut assemblies: HashMap<String, IncomingAssembly> = HashMap::new();

            loop {
                tokio::select! {
                    _ = stop_rx.changed() => break,
                    ev = eventloop.poll() => {
                        match ev {
                            Ok(Event::Incoming(Incoming::ConnAck(_))) => {
                                *loop_state.connecting.write() = false;
                                *loop_state.connected.write() = true;
                                *loop_state.last_error.write() = None;
                                let _ = loop_client.subscribe(&loop_topic, QoS::AtMostOnce).await;

                                let (my_id, my_name, my_os, my_ip, my_port) = {
                                    let p = loop_state.p2p_state.profile.read();
                                    (
                                        p.device_id.clone(),
                                        p.device_name.clone(),
                                        p.os.clone(),
                                        p.local_ip.clone(),
                                        p.http_port,
                                    )
                                };
                                if let Ok(pkt) = encrypt_envelope(
                                    &cipher_key,
                                    &RoomEnvelope::Presence {
                                        sender_id: my_id,
                                        sender_name: my_name,
                                        os: my_os,
                                        reply_needed: true,
                                        local_ip: if my_ip.is_empty() || my_ip == "127.0.0.1" {
                                            None
                                        } else {
                                            Some(my_ip)
                                        },
                                        local_ips: list_all_lan_ipv4s(),
                                        http_port: Some(my_port),
                                        blocked_peers: loop_state.p2p_state.get_blocked_peers_vec(),
                                    },
                                ) {
                                    let _ = loop_client.publish(&loop_topic, QoS::AtMostOnce, false, pkt).await;
                                }
                                loop_state.emit_status();
                            }
                            Ok(Event::Incoming(Incoming::Publish(p))) => {
                                if let Ok((magic, plain)) = decrypt_raw_bytes(&cipher_key, &p.payload) {
                                    if magic == MAGIC_BIN_CHUNK {
                                        handle_binary_chunk(
                                            &loop_state,
                                            &loop_client,
                                            &loop_topic,
                                            &cipher_key,
                                            &plain,
                                            &mut assemblies,
                                        )
                                        .await;
                                    } else if let Ok(env) = serde_json::from_slice::<RoomEnvelope>(&plain) {
                                        handle_decrypted_envelope(
                                            &loop_state,
                                            &loop_client,
                                            &loop_topic,
                                            &cipher_key,
                                            env,
                                            &mut assemblies,
                                        )
                                        .await;
                                    }
                                }
                                assemblies.retain(|_, a| a.started_at.elapsed() < Duration::from_secs(600));
                            }
                            Ok(_) => {}
                            Err(err) => {
                                log_warn("cloud_room", format!("MQTT disconnected, reconnecting: {}", err));
                                *loop_state.connected.write() = false;
                                *loop_state.connecting.write() = true;
                                *loop_state.last_error.write() = Some(format!("Reconnecting: {}", err));
                                loop_state.emit_status();
                                tokio::time::sleep(Duration::from_secs(1)).await;
                            }
                        }
                    }
                }
            }
        });

        Ok(self.get_status())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn send_clipboard_unified(
        &self,
        kind: &str,
        text: Option<String>,
        html: Option<String>,
        image_base64: Option<String>,
        target_id: Option<String>,
        target_label: String,
        is_auto_sync: bool,
    ) -> Result<(), String> {
        if kind == "image" {
            let img_str = image_base64.unwrap_or_default();
            let raw_bytes = decode_base64_bytes_clean(&img_str)?;
            let data_url = if img_str.starts_with("data:image/") {
                img_str
            } else {
                format!("data:image/png;base64,{}", BASE64.encode(&raw_bytes))
            };
            self.send_binary_chunked(
                "image",
                format_cineecatch_filename("Image", "png"),
                raw_bytes,
                Some(data_url),
                None,
                None,
                target_id,
                target_label,
                is_auto_sync,
                None,
                None,
            )
            .await
        } else {
            let t = text.unwrap_or_default();
            if t.trim().is_empty() {
                return Err("待发送文本为空".to_string());
            }
            self.send_text_or_html(t, html, target_id, target_label, is_auto_sync)
                .await
        }
    }

    pub async fn send_text_or_html(
        &self,
        text: String,
        html: Option<String>,
        target_id: Option<String>,
        target_label: String,
        is_auto_sync: bool,
    ) -> Result<(), String> {
        let (client, topic, cipher_key) = {
            let guard = self.session.read();
            let sess = guard
                .as_ref()
                .ok_or_else(|| "请先在设置中连接跨网加密口令房间".to_string())?;
            (sess.client.clone(), sess.topic.clone(), sess.cipher_key)
        };
        if !*self.connected.read() {
            return Err("跨网加密通道正在重连，请稍候再试".to_string());
        }

        let (my_id, my_name) = {
            let prof = self.p2p_state.profile.read();
            (prof.device_id.clone(), prof.device_name.clone())
        };
        let transfer_id = uuid::Uuid::new_v4().to_string();
        let size_bytes =
            (text.len() + html.as_ref().map(|h| h.len()).unwrap_or(0)) as u64;
        let summary: String = text.chars().take(160).collect();

        let env = RoomEnvelope::ClipboardText {
            transfer_id: transfer_id.clone(),
            target_id,
            sender_id: my_id,
            sender_name: my_name,
            text: text.clone(),
            html,
            is_auto_sync,
        };
        let pkt = encrypt_envelope(&cipher_key, &env)?;
        tokio::time::timeout(
            Duration::from_secs(10),
            client.publish(&topic, QoS::AtMostOnce, false, pkt),
        )
        .await
        .map_err(|_| "跨网发送超时，请重试".to_string())?
        .map_err(|e| format!("跨网发送失败: {}", e))?;

        if !is_auto_sync {
            self.p2p_state.push_history_pub(TransferRecord {
                id: transfer_id,
                timestamp: Local::now().format("%H:%M:%S").to_string(),
                direction: "outgoing".to_string(),
                peer_name: format!("{} (跨网)", target_label),
                kind: "text".to_string(),
                summary,
                text_content: Some(text),
                image_base64: None,
                file_path: None,
                file_paths: Vec::new(),
                batch_id: None,
                size_bytes,
            });
        }

        Ok(())
    }

    pub async fn send_file_internal(
        &self,
        file_path: String,
        target_id: Option<String>,
        target_label: String,
        is_auto_sync: bool,
        batch_id: Option<String>,
        target_dir: Option<String>,
    ) -> Result<(), String> {
        self.send_file_internal_with_rel(
            file_path,
            None,
            target_id,
            target_label,
            is_auto_sync,
            batch_id,
            target_dir,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn send_file_internal_with_rel(
        &self,
        file_path: String,
        rel_path: Option<String>,
        target_id: Option<String>,
        target_label: String,
        is_auto_sync: bool,
        batch_id: Option<String>,
        target_dir: Option<String>,
    ) -> Result<(), String> {
        // Auto-upgrade to direct LAN HTTP (full gigabit speed!) if target device is reachable on LAN!
        if let Some(ref tid) = target_id {
            // 1. Check cached verified LAN route (60s TTL) or discovered LAN peers
            let mut candidate: Option<(String, u16, String)> = {
                let cached = self.lan_route_cache.read().get(tid).cloned();
                if let Some((ip, port, ts)) = cached {
                    if ts.elapsed() < Duration::from_secs(300) {
                        let name = self
                            .peers
                            .read()
                            .get(tid)
                            .map(|p| p.device_name.clone())
                            .unwrap_or_else(|| target_label.clone());
                        Some((ip, port, name))
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            .or_else(|| {
                self.p2p_state
                    .find_lan_peer_by_id(tid)
                    .map(|p| (p.ip, p.http_port, p.device_name))
            });

            // 2. Parallel-probe ALL advertised LAN IPv4s from Cloud Presence (works even when UDP broadcast is blocked!)
            if candidate.is_none() {
                let advertised = {
                    let peers = self.peers.read();
                    peers.get(tid).and_then(|cp| {
                        let port = cp.http_port?;
                        let mut ips = cp.local_ips.clone();
                        if let Some(ref single) = cp.local_ip {
                            if !ips.contains(single) {
                                ips.insert(0, single.clone());
                            }
                        }
                        if ips.is_empty() {
                            None
                        } else {
                            Some((ips, port, cp.device_name.clone()))
                        }
                    })
                };
                if let Some((ips, port, name)) = advertised {
                    if let Ok(probe_client) = reqwest::Client::builder()
                        .no_proxy()
                        .timeout(Duration::from_millis(1200))
                        .build()
                    {
                        let probes = ips.into_iter().map(|ip| {
                            let c = probe_client.clone();
                            let expected_tid = tid.clone();
                            async move {
                                let url = format!("http://{}:{}/api/v1/info", ip, port);
                                match c.get(&url).send().await {
                                    Ok(resp) if resp.status().is_success() => {
                                        // Strictly verify responding peer's device_id == tid (prevents wrong-device LAN hijacking! Item #6)
                                        if let Ok(v) = resp.json::<serde_json::Value>().await {
                                            if v.get("device_id").and_then(|x| x.as_str()) == Some(expected_tid.as_str()) {
                                                return Some(ip);
                                            }
                                        }
                                        None
                                    }
                                    _ => None,
                                }
                            }
                        });
                        let results = futures_util::future::join_all(probes).await;
                        if let Some(good_ip) = results.into_iter().flatten().next() {
                            log_info(
                                "transfer",
                                format!(
                                    "Direct LAN HTTP upgrade via verified multi-IP probe {}:{} for {}",
                                    good_ip, port, name
                                ),
                            );
                            self.lan_route_cache
                                .write()
                                .insert(tid.clone(), (good_ip.clone(), port, Instant::now()));
                            candidate = Some((good_ip, port, name));
                        }
                    }
                }
            }

            if let Some((ip, port, name)) = candidate {
                match send_file_to_peer_with_target(
                    &self.p2p_state,
                    &ip,
                    port,
                    &name,
                    Some(tid.as_str()),
                    &file_path,
                    rel_path.as_deref(),
                    None,
                    is_auto_sync,
                    batch_id.clone(),
                    target_dir.clone(),
                )
                .await
                {
                    Ok(()) => return Ok(()),
                    Err(lan_err) => {
                        self.lan_route_cache.write().remove(tid);
                        if lan_err.contains("停止") || lan_err.contains("未勾选") {
                            return Err(lan_err);
                        }
                        log_warn(
                            "transfer",
                            format!("Verified LAN upgrade to {} failed ({}), falling back to E2EE cloud relay", name, lan_err),
                        );
                    }
                }
            }
        }

        let path = normalize_local_file_path(&file_path);
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file.bin")
            .to_string();
        let raw_bytes = tokio::fs::read(&path)
            .await
            .map_err(|e| format!("读取文件失败: {}", e))?;
        let clean_path = clean_display_path(&path);

        self.send_binary_chunked(
            "file",
            file_name,
            raw_bytes,
            None,
            Some(clean_path),
            rel_path,
            target_id,
            target_label,
            is_auto_sync,
            batch_id,
            target_dir,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn send_binary_chunked(
        &self,
        kind: &str,
        file_name: String,
        raw_bytes: Vec<u8>,
        image_preview_data_url: Option<String>,
        local_file_path: Option<String>,
        rel_path: Option<String>,
        target_id: Option<String>,
        target_label: String,
        is_auto_sync: bool,
        batch_id: Option<String>,
        target_dir: Option<String>,
    ) -> Result<(), String> {
        let (client, topic, cipher_key) = {
            let guard = self.session.read();
            let sess = guard
                .as_ref()
                .ok_or_else(|| "请先在设置中连接跨网加密口令房间".to_string())?;
            (sess.client.clone(), sess.topic.clone(), sess.cipher_key)
        };
        if !*self.connected.read() {
            return Err("跨网加密通道正在重连，请稍候再试".to_string());
        }

        let total_bytes = raw_bytes.len() as u64;
        if total_bytes > 80 * 1024 * 1024 {
            return Err("跨网加密通道单次建议传输 80MB 以内文件".to_string());
        }

        let payload_sha256 = sha256_hex(&raw_bytes);

        let (my_id, my_name) = {
            let prof = self.p2p_state.profile.read();
            (prof.device_id.clone(), prof.device_name.clone())
        };
        let sender_uuid =
            uuid::Uuid::parse_str(&my_id).unwrap_or_else(|_| uuid::Uuid::new_v4());
        // Deterministic per-(sender, target, file, sha256) transfer ID so retries to the SAME target resume
        // cleanly while parallel/sequential sends to DIFFERENT targets NEVER collide or steal ACKs! (Item #6)
        let transfer_uuid = deterministic_transfer_uuid(
            &my_id,
            target_id.as_deref(),
            &file_name,
            total_bytes,
            &payload_sha256,
        );
        let transfer_id = transfer_uuid.to_string();

        log_info(
            "transfer",
            format!(
                "Starting cloud E2EE resumable transfer '{}' ({} bytes, {} pieces of 16KB, id={})",
                file_name,
                total_bytes,
                if raw_bytes.is_empty() { 1 } else { raw_bytes.len().div_ceil(CHUNK_RAW_BYTES) },
                &transfer_id[..8]
            ),
        );

        let (ctrl_tx, mut ctrl_rx) = watch::channel(TransferControl::Running);
        self.active_controls
            .write()
            .insert(transfer_id.clone(), ctrl_tx);

        let (ack_tx, mut ack_rx) = mpsc::unbounded_channel::<ChunkStatusSignal>();
        self.ack_waiters
            .write()
            .insert(transfer_id.clone(), ack_tx);

        let chunks: Vec<&[u8]> = if raw_bytes.is_empty() {
            vec![&[][..]]
        } else {
            raw_bytes.chunks(CHUNK_RAW_BYTES).collect()
        };
        let total_chunks = chunks.len() as u32;
        let started = Instant::now();
        let high_water_pct_x100 = std::sync::atomic::AtomicU32::new(0);
        let high_water_bytes = std::sync::atomic::AtomicU64::new(0);

        let emit_prog = |transferred: u64, pct: f32, speed: u64, status: &str| {
            if !is_auto_sync {
                let (mono_bytes, mono_pct) = if status == "cancelled" || status == "error" {
                    (transferred, pct)
                } else {
                    use std::sync::atomic::Ordering;
                    let prev_b = high_water_bytes.load(Ordering::Relaxed);
                    let nb = transferred.max(prev_b).min(total_bytes);
                    high_water_bytes.store(nb, Ordering::Relaxed);

                    let cand_x100 = (pct.clamp(0.0, 100.0) * 100.0) as u32;
                    let prev_x100 = high_water_pct_x100.load(Ordering::Relaxed);
                    let nx = cand_x100.max(prev_x100);
                    high_water_pct_x100.store(nx, Ordering::Relaxed);
                    (nb, nx as f32 / 100.0)
                };
                let _ = self.app_handle.emit(
                    "p2p://progress",
                    TransferProgressPayload {
                        transfer_id: transfer_id.clone(),
                        file_name: file_name.clone(),
                        direction: "outgoing".to_string(),
                        transferred_bytes: mono_bytes,
                        total_bytes,
                        percent: mono_pct,
                        speed_bps: speed,
                        status: status.to_string(),
                    },
                );
            }
        };

        // Start at 0.0% (no fake 2.0% jump!) so sender & receiver move in 100% lockstep from 0% -> 100%! (Item #9)
        emit_prog(0, 0.0, 0, "transferring");

        let has_online_peers = !self.peers.read().is_empty() || target_id.is_some();

        // v0.26.0 1MB PIPELINE CHUNKED STREAMING LANE (True concurrent send-while-receive + Single-Truth Progress Sync! Items #9 & #10):
        // Splits file into 1MB pieces, uploads with staggered 2-worker concurrency + 3x per-piece retry across 4 hosts,
        // offers each piece to receiver IMMEDIATELY upon upload, and drives BOTH progress bars strictly from receiver's confirmed bytes!
        if has_online_peers && total_bytes > 16 * 1024 {
            let total_pieces = raw_bytes.len().div_ceil(PIPELINE_PIECE_BYTES).max(1) as u32;
            let (stx, mut srx) = mpsc::unbounded_channel::<StreamProgressSignal>();
            self.stream_waiters
                .write()
                .insert(transfer_id.clone(), stx);

            let stream_start = RoomEnvelope::RelayStreamStart {
                transfer_id: transfer_id.clone(),
                target_id: target_id.clone(),
                sender_id: my_id.clone(),
                sender_name: my_name.clone(),
                kind: kind.to_string(),
                file_name: file_name.clone(),
                total_bytes,
                total_pieces,
                sha256: payload_sha256.clone(),
                is_auto_sync,
                batch_id: batch_id.clone(),
                target_dir: target_dir.clone(),
                rel_path: rel_path.clone(),
            };

            if let Ok(start_stream_pkt) = encrypt_envelope(&cipher_key, &stream_start) {
                let _ = client
                    .publish(&topic, QoS::AtMostOnce, false, start_stream_pkt.clone())
                    .await;

                // Wait up to 6s (6 x 1000ms) for receiver handshake so slow MQTT wakeup NEVER prematurely falls back!
                let mut receiver_supports_pipeline = false;
                let mut have_pieces_set: HashSet<u32> = HashSet::new();
                let mut pipeline_done = false;
                let mut pipeline_err: Option<String> = None;
                let mut pipeline_notice: Option<String> = None;

                for hs_try in 0..6 {
                    match tokio::time::timeout(Duration::from_millis(1000), srx.recv()).await {
                        Ok(Some(sp)) => {
                            if let Some(ref exp_tid) = target_id {
                                if !sp.responder_id.is_empty() && sp.responder_id != *exp_tid {
                                    continue;
                                }
                            }
                            receiver_supports_pipeline = true;
                            if let Some(n) = sp.notice {
                                pipeline_notice = Some(n);
                            }
                            if let Some(err) = sp.error {
                                pipeline_err = Some(err);
                                break;
                            }
                            for p in sp.have_pieces {
                                have_pieces_set.insert(p);
                            }
                            if sp.done {
                                pipeline_done = true;
                                emit_prog(
                                    total_bytes,
                                    100.0,
                                    (total_bytes as f64 / started.elapsed().as_secs_f64().max(0.05)) as u64,
                                    "completed",
                                );
                                break;
                            }
                            if sp.confirmed_bytes > 0 && total_bytes > 0 {
                                let pct = (sp.confirmed_bytes as f32 / total_bytes as f32 * 99.5).min(99.5);
                                emit_prog(sp.confirmed_bytes, pct, 0, "transferring");
                            }
                            break;
                        }
                        _ => {
                            if hs_try == 1 || hs_try == 3 {
                                let _ = client
                                    .publish(&topic, QoS::AtMostOnce, false, start_stream_pkt.clone())
                                    .await;
                            }
                        }
                    }
                }

                if receiver_supports_pipeline {
                    if let Some(ref err_s) = pipeline_err {
                        self.stream_waiters.write().remove(&transfer_id);
                        self.active_controls.write().remove(&transfer_id);
                        self.ack_waiters.write().remove(&transfer_id);
                        emit_prog(0, 0.0, 0, "error");
                        return Err(err_s.clone());
                    }

                    if !pipeline_done {
                        // Spawn staggered 2-worker concurrent 1MB upload pipeline with 3x per-piece retry (never aborts on 429!)
                        let (up_err_tx, mut up_err_rx) = mpsc::unbounded_channel::<String>();
                        let (offer_queue_tx, offer_queue_rx) =
                            mpsc::unbounded_channel::<u32>();
                        let offer_queue_rx = Arc::new(tokio::sync::Mutex::new(offer_queue_rx));
                        for idx in 0..total_pieces {
                            if !have_pieces_set.contains(&idx) {
                                let _ = offer_queue_tx.send(idx);
                            }
                        }
                        drop(offer_queue_tx);

                        let raw_arc = Arc::new(raw_bytes.clone());
                        let mut worker_handles = Vec::new();
                        for worker_idx in 0..PIPELINE_UPLOAD_CONCURRENCY {
                            let q_rx = offer_queue_rx.clone();
                            let raw_ref = raw_arc.clone();
                            let w_ctrl = ctrl_rx.clone();
                            let w_client = client.clone();
                            let w_topic = topic.clone();
                            let w_key = cipher_key;
                            let w_tid = transfer_id.clone();
                            let w_target = target_id.clone();
                            let w_my_id = my_id.clone();
                            let w_err_tx = up_err_tx.clone();
                            worker_handles.push(tauri::async_runtime::spawn(async move {
                                // Stagger worker 2 by 350ms so both workers rotate onto different hosts (avoids HTTP 429!)
                                if worker_idx > 0 {
                                    tokio::time::sleep(Duration::from_millis(350 * worker_idx as u64)).await;
                                }
                                let noop_cb: Arc<dyn Fn(u64, u64, &str) + Send + Sync> =
                                    Arc::new(|_, _, _| {});
                                loop {
                                    let piece_idx = {
                                        let mut guard = q_rx.lock().await;
                                        guard.recv().await
                                    };
                                    let Some(pidx) = piece_idx else { break };
                                    if *w_ctrl.borrow() == TransferControl::Stopped {
                                        break;
                                    }
                                    let start_off = (pidx as usize) * PIPELINE_PIECE_BYTES;
                                    let end_off = ((pidx as usize + 1) * PIPELINE_PIECE_BYTES).min(raw_ref.len());
                                    let slice = &raw_ref[start_off..end_off];
                                    let piece_sha = sha256_hex(slice);
                                    let Ok(enc_piece) =
                                        encrypt_raw_bytes(MAGIC_RELAY_BLOB, &w_key, slice)
                                    else {
                                        let _ = w_err_tx.send("分片加密失败".to_string());
                                        break;
                                    };
                                    // Retry each 1MB piece up to 3 times across all 4 HTTPS relay hosts before failing!
                                    let mut uploaded_url: Option<String> = None;
                                    let mut last_err = String::new();
                                    for retry in 0..3 {
                                        if *w_ctrl.borrow() == TransferControl::Stopped {
                                            break;
                                        }
                                        match upload_encrypted_blob_https(
                                            enc_piece.clone(),
                                            w_ctrl.clone(),
                                            noop_cb.clone(),
                                        )
                                        .await
                                        {
                                            Ok(u) => {
                                                uploaded_url = Some(u);
                                                break;
                                            }
                                            Err(e) => {
                                                last_err = e;
                                                if last_err.contains("停止") {
                                                    break;
                                                }
                                                tokio::time::sleep(Duration::from_millis(450 * (retry + 1) as u64)).await;
                                            }
                                        }
                                    }
                                    match uploaded_url {
                                        Some(dl_url) => {
                                            let offer = RoomEnvelope::RelayPieceOffer {
                                                transfer_id: w_tid.clone(),
                                                target_id: w_target.clone(),
                                                sender_id: w_my_id.clone(),
                                                piece_index: pidx,
                                                total_pieces,
                                                piece_bytes: slice.len() as u64,
                                                piece_sha256: piece_sha,
                                                download_url: dl_url,
                                            };
                                            if let Ok(pkt) = encrypt_envelope(&w_key, &offer) {
                                                let _ = w_client
                                                    .publish(&w_topic, QoS::AtMostOnce, false, pkt)
                                                    .await;
                                            }
                                        }
                                        None => {
                                            if !last_err.is_empty() {
                                                let _ = w_err_tx.send(last_err);
                                            }
                                            break;
                                        }
                                    }
                                }
                            }));
                        }
                        drop(up_err_tx);

                        let mut idle_ticks = 0u32;
                        while idle_ticks < 30 {
                            loop {
                                let ctrl_now = *ctrl_rx.borrow();
                                match ctrl_now {
                                    TransferControl::Running => break,
                                    TransferControl::Stopped => {
                                        for h in &worker_handles {
                                            h.abort();
                                        }
                                        self.stream_waiters.write().remove(&transfer_id);
                                        self.active_controls.write().remove(&transfer_id);
                                        self.ack_waiters.write().remove(&transfer_id);
                                        emit_prog(0, 0.0, 0, "cancelled");
                                        return Err("传输已停止".to_string());
                                    }
                                    TransferControl::Paused => {
                                        emit_prog(
                                            high_water_bytes.load(std::sync::atomic::Ordering::Relaxed),
                                            high_water_pct_x100.load(std::sync::atomic::Ordering::Relaxed) as f32 / 100.0,
                                            0,
                                            "paused",
                                        );
                                        if ctrl_rx.changed().await.is_err() {
                                            for h in &worker_handles {
                                                h.abort();
                                            }
                                            self.stream_waiters.write().remove(&transfer_id);
                                            self.active_controls.write().remove(&transfer_id);
                                            self.ack_waiters.write().remove(&transfer_id);
                                            return Err("传输已停止".to_string());
                                        }
                                    }
                                }
                            }

                            tokio::select! {
                                _ = ctrl_rx.changed() => continue,
                                maybe_err = up_err_rx.recv() => {
                                    if let Some(err_s) = maybe_err {
                                        pipeline_err = Some(err_s);
                                        break;
                                    }
                                }
                                sig = tokio::time::timeout(Duration::from_millis(2500), srx.recv()) => {
                                    match sig {
                                        Ok(Some(sp)) => {
                                            if let Some(ref exp_tid) = target_id {
                                                if !sp.responder_id.is_empty() && sp.responder_id != *exp_tid {
                                                    continue;
                                                }
                                            }
                                            idle_ticks = 0;
                                            if let Some(n) = sp.notice {
                                                pipeline_notice = Some(n);
                                            }
                                            if let Some(err) = sp.error {
                                                pipeline_err = Some(err);
                                                break;
                                            }
                                            let elapsed = started.elapsed().as_secs_f64().max(0.05);
                                            if sp.done {
                                                pipeline_done = true;
                                                emit_prog(total_bytes, 100.0, (total_bytes as f64 / elapsed) as u64, "completed");
                                                break;
                                            } else {
                                                // SINGLE SOURCE OF TRUTH: exact receiver-confirmed bytes & percent! (Item #7 & #8)
                                                let pct = if total_bytes > 0 {
                                                    (sp.confirmed_bytes as f32 / total_bytes as f32 * 99.5).min(99.5)
                                                } else {
                                                    0.0
                                                };
                                                let spd = (sp.confirmed_bytes as f64 / elapsed) as u64;
                                                emit_prog(sp.confirmed_bytes.min(total_bytes), pct, spd, "transferring");
                                            }
                                        }
                                        _ => {
                                            idle_ticks += 1;
                                        }
                                    }
                                }
                            }
                        }

                        for h in worker_handles {
                            h.abort();
                        }
                    }

                    self.stream_waiters.write().remove(&transfer_id);

                    if pipeline_done {
                        self.active_controls.write().remove(&transfer_id);
                        self.ack_waiters.write().remove(&transfer_id);
                        if let Some(n) = pipeline_notice {
                            let sender_msg = format!("{}：{}", target_label, n);
                            let _ = self.app_handle.emit("p2p://notice", sender_msg);
                        }
                        log_info(
                            "transfer",
                            format!(
                                "1MB Pipeline E2EE transfer '{}' ({} pieces) synced 100% in {:.2}s",
                                file_name,
                                total_pieces,
                                started.elapsed().as_secs_f64()
                            ),
                        );
                        if !is_auto_sync {
                            if kind == "file" {
                                self.p2p_state.push_or_merge_file_history(
                                    batch_id,
                                    "outgoing",
                                    &format!("{} (跨网)", target_label),
                                    &file_name,
                                    local_file_path.unwrap_or_default(),
                                    total_bytes,
                                );
                            } else {
                                self.p2p_state.push_history_pub(TransferRecord {
                                    id: transfer_id,
                                    timestamp: Local::now().format("%H:%M:%S").to_string(),
                                    direction: "outgoing".to_string(),
                                    peer_name: format!("{} (跨网)", target_label),
                                    kind: kind.to_string(),
                                    summary: "Image".to_string(),
                                    text_content: None,
                                    image_base64: image_preview_data_url,
                                    file_path: None,
                                    file_paths: Vec::new(),
                                    batch_id: None,
                                    size_bytes: total_bytes,
                                });
                            }
                        }
                        return Ok(());
                    }

                    if let Some(ref err_s) = pipeline_err {
                        if err_s.contains("停止") || err_s.contains("未勾选") {
                            self.active_controls.write().remove(&transfer_id);
                            self.ack_waiters.write().remove(&transfer_id);
                            emit_prog(0, 0.0, 0, "cancelled");
                            return Err(err_s.clone());
                        }
                        log_warn(
                            "transfer",
                            format!("1MB Pipeline fallback ({}), switching to 32KB AIMD MQTT", err_s),
                        );
                    }
                } else {
                    self.stream_waiters.write().remove(&transfer_id);
                }
            }
        }

        // LEGACY COMPATIBILITY LANE (for older v0.24 and earlier peers that don't speak RelayStreamStart):
        if has_online_peers && total_bytes > 16 * 1024 {
            let cached_url = self
                .relay_url_cache
                .read()
                .get(&transfer_id)
                .and_then(|(u, ts)| {
                    if ts.elapsed() < Duration::from_secs(1800) {
                        Some(u.clone())
                    } else {
                        None
                    }
                });

            let upload_res: Result<String, String> = if let Some(url) = cached_url {
                log_info(
                    "transfer",
                    format!(
                        "Breakpoint resume hit: reusing cached E2EE relay URL for '{}' (skipping upload!)",
                        file_name
                    ),
                );
                emit_prog(total_bytes / 2, 50.0, 0, "transferring");
                Ok(url)
            } else if let Ok(enc_blob) = encrypt_raw_bytes(MAGIC_RELAY_BLOB, &cipher_key, &raw_bytes) {
                let prog_app = self.app_handle.clone();
                let prog_tid = transfer_id.clone();
                let prog_fname = file_name.clone();
                let prog_client = client.clone();
                let prog_topic = topic.clone();
                let prog_key = cipher_key;
                let prog_target = target_id.clone();
                let prog_my_id = my_id.clone();
                let prog_last = Arc::new(parking_lot::Mutex::new(Instant::now() - Duration::from_secs(1)));
                let upload_cb: Arc<dyn Fn(u64, u64, &str) + Send + Sync> = Arc::new(move |sent_enc, total_enc, status_str| {
                    if is_auto_sync {
                        return;
                    }
                    let mut guard = prog_last.lock();
                    if status_str == "transferring" && guard.elapsed() < Duration::from_millis(160) && sent_enc < total_enc {
                        return;
                    }
                    *guard = Instant::now();
                    let frac = if total_enc > 0 {
                        (sent_enc as f32 / total_enc as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let pct = (frac * 50.0).clamp(1.0, 50.0);
                    let elapsed = started.elapsed().as_secs_f64().max(0.05);
                    let approx_bytes = ((total_bytes as f64) * (frac as f64) * 0.5) as u64;
                    let spd = if status_str == "paused" { 0 } else { (sent_enc as f64 / elapsed) as u64 };
                    let _ = prog_app.emit(
                        "p2p://progress",
                        TransferProgressPayload {
                            transfer_id: prog_tid.clone(),
                            file_name: prog_fname.clone(),
                            direction: "outgoing".to_string(),
                            transferred_bytes: approx_bytes.min(total_bytes),
                            total_bytes,
                            percent: pct,
                            speed_bps: spd,
                            status: status_str.to_string(),
                        },
                    );
                    // Broadcast exact Phase-1 progress (0% -> 50%) to receiver so BOTH progress bars stay 100% in sync! (Item #4)
                    let up_env = RoomEnvelope::RelayUploadProgress {
                        transfer_id: prog_tid.clone(),
                        target_id: prog_target.clone(),
                        sender_id: prog_my_id.clone(),
                        file_name: prog_fname.clone(),
                        transferred_bytes: approx_bytes.min(total_bytes),
                        total_bytes,
                        percent: pct,
                        speed_bps: spd,
                        status: status_str.to_string(),
                    };
                    if let Ok(pkt) = encrypt_envelope(&prog_key, &up_env) {
                        let c = prog_client.clone();
                        let t = prog_topic.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = c.publish(&t, QoS::AtMostOnce, false, pkt).await;
                        });
                    }
                });
                let res = upload_encrypted_blob_https(enc_blob, ctrl_rx.clone(), upload_cb).await;
                if let Ok(ref u) = res {
                    self.relay_url_cache
                        .write()
                        .insert(transfer_id.clone(), (u.clone(), Instant::now()));
                }
                res
            } else {
                Err("encrypt failed".to_string())
            };

            match upload_res {
                Ok(download_url) => {
                    let up_elapsed = started.elapsed().as_secs_f64().max(0.05);
                    let up_speed = (total_bytes as f64 / up_elapsed) as u64;
                    emit_prog(total_bytes / 2, 50.0, up_speed, "transferring");
                    log_info(
                        "transfer",
                        format!(
                            "E2EE HTTPS relay ready for '{}' ({} bytes) in {:.2}s, notifying receiver",
                            file_name, total_bytes, up_elapsed
                        ),
                    );

                    let (rtx, mut rrx) = mpsc::unbounded_channel::<RelayProgressSignal>();
                    self.relay_waiters
                        .write()
                        .insert(transfer_id.clone(), rtx);

                    let offer = RoomEnvelope::RelayFileOffer {
                        transfer_id: transfer_id.clone(),
                        target_id: target_id.clone(),
                        sender_id: my_id.clone(),
                        sender_name: my_name.clone(),
                        kind: kind.to_string(),
                        file_name: file_name.clone(),
                        total_bytes,
                        sha256: payload_sha256.clone(),
                        download_url,
                        is_auto_sync,
                        batch_id: batch_id.clone(),
                        target_dir: target_dir.clone(),
                        rel_path: rel_path.clone(),
                    };
                    if let Ok(offer_pkt) = encrypt_envelope(&cipher_key, &offer) {
                        let _ = client
                            .publish(&topic, QoS::AtMostOnce, false, offer_pkt.clone())
                            .await;

                        let mut relay_done = false;
                        let mut relay_err: Option<String> = None;
                        let mut relay_notice: Option<String> = None;
                        let mut idle_ticks = 0u32;

                        while idle_ticks < 24 {
                            loop {
                                let ctrl_now = *ctrl_rx.borrow();
                                match ctrl_now {
                                    TransferControl::Running => break,
                                    TransferControl::Stopped => {
                                        self.active_controls.write().remove(&transfer_id);
                                        self.ack_waiters.write().remove(&transfer_id);
                                        self.relay_waiters.write().remove(&transfer_id);
                                        emit_prog(0, 0.0, 0, "cancelled");
                                        return Err("传输已停止".to_string());
                                    }
                                    TransferControl::Paused => {
                                        emit_prog(
                                            high_water_bytes.load(std::sync::atomic::Ordering::Relaxed),
                                            high_water_pct_x100.load(std::sync::atomic::Ordering::Relaxed) as f32 / 100.0,
                                            0,
                                            "paused",
                                        );
                                        if ctrl_rx.changed().await.is_err() {
                                            self.active_controls.write().remove(&transfer_id);
                                            self.ack_waiters.write().remove(&transfer_id);
                                            self.relay_waiters.write().remove(&transfer_id);
                                            return Err("传输已停止".to_string());
                                        }
                                    }
                                }
                            }
                            tokio::select! {
                                _ = ctrl_rx.changed() => continue,
                                sig = tokio::time::timeout(Duration::from_millis(2500), rrx.recv()) => {
                                    match sig {
                                        Ok(Some(rp)) => {
                                            // Strict responder_id check (Item #6): NEVER let another peer's ACK satisfy target_id!
                                            if let Some(ref exp_tid) = target_id {
                                                if !rp.responder_id.is_empty() && rp.responder_id != *exp_tid {
                                                    continue;
                                                }
                                            }
                                            idle_ticks = 0;
                                            if let Some(n) = rp.notice {
                                                relay_notice = Some(n);
                                            }
                                            if let Some(err) = rp.error {
                                                relay_err = Some(err);
                                                break;
                                            }
                                            let elapsed = started.elapsed().as_secs_f64().max(0.05);
                                            if rp.done {
                                                relay_done = true;
                                                emit_prog(total_bytes, 100.0, (total_bytes as f64 / elapsed) as u64, "completed");
                                                break;
                                            } else {
                                                let dl_frac = if rp.total_bytes > 0 {
                                                    (rp.received_bytes as f32 / rp.total_bytes as f32).clamp(0.0, 1.0)
                                                } else {
                                                    0.0
                                                };
                                                let synced_pct = (50.0 + dl_frac * 49.5).min(99.5);
                                                let synced_bytes = (total_bytes / 2) + (rp.received_bytes / 2);
                                                emit_prog(synced_bytes.min(total_bytes), synced_pct, (synced_bytes as f64 / elapsed) as u64, "transferring");
                                            }
                                        }
                                        _ => {
                                            idle_ticks += 1;
                                            if idle_ticks <= 2 {
                                                let _ = client.publish(&topic, QoS::AtMostOnce, false, offer_pkt.clone()).await;
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        self.relay_waiters.write().remove(&transfer_id);

                        if relay_done {
                            self.relay_url_cache.write().remove(&transfer_id);
                            self.active_controls.write().remove(&transfer_id);
                            self.ack_waiters.write().remove(&transfer_id);
                            if let Some(n) = relay_notice {
                                let sender_msg = format!("{}：{}", target_label, n);
                                let _ = self.app_handle.emit("p2p://notice", sender_msg);
                            }
                            log_info(
                                "transfer",
                                format!(
                                    "E2EE HTTPS relay transfer '{}' synced & verified 100% in {:.2}s",
                                    file_name,
                                    started.elapsed().as_secs_f64()
                                ),
                            );
                            if !is_auto_sync {
                                if kind == "file" {
                                    self.p2p_state.push_or_merge_file_history(
                                        batch_id,
                                        "outgoing",
                                        &format!("{} (跨网)", target_label),
                                        &file_name,
                                        local_file_path.unwrap_or_default(),
                                        total_bytes,
                                    );
                                } else {
                                    self.p2p_state.push_history_pub(TransferRecord {
                                        id: transfer_id,
                                        timestamp: Local::now().format("%H:%M:%S").to_string(),
                                        direction: "outgoing".to_string(),
                                        peer_name: format!("{} (跨网)", target_label),
                                        kind: kind.to_string(),
                                        summary: "Image".to_string(),
                                        text_content: None,
                                        image_base64: image_preview_data_url,
                                        file_path: None,
                                        file_paths: Vec::new(),
                                        batch_id: None,
                                        size_bytes: total_bytes,
                                    });
                                }
                            }
                            return Ok(());
                        } else {
                            if let Some(ref err_s) = relay_err {
                                if err_s.contains("停止") {
                                    self.active_controls.write().remove(&transfer_id);
                                    self.ack_waiters.write().remove(&transfer_id);
                                    emit_prog(0, 0.0, 0, "cancelled");
                                    return Err(err_s.clone());
                                }
                            }
                            // If cached URL expired/failed on receiver, evict it so next retry uploads fresh
                            if relay_err.as_deref().map(|e| e.contains("404") || e.contains("410") || e.contains("decrypt")).unwrap_or(false) {
                                self.relay_url_cache.write().remove(&transfer_id);
                            }
                            log_warn(
                                "transfer",
                                format!(
                                    "HTTPS relay receiver fallback ({:?}), switching to 32KB AIMD MQTT piece-bitmap",
                                    relay_err
                                ),
                            );
                        }
                    }
                }
                Err(e) => {
                    if *ctrl_rx.borrow() == TransferControl::Stopped || e.contains("传输已停止") {
                        self.active_controls.write().remove(&transfer_id);
                        self.ack_waiters.write().remove(&transfer_id);
                        emit_prog(0, 0.0, 0, "cancelled");
                        return Err("传输已停止".to_string());
                    }
                    log_warn(
                        "transfer",
                        format!(
                            "HTTPS relay upload unavailable ({}), falling back to 32KB AIMD MQTT",
                            e
                        ),
                    );
                }
            }
        }

        // 1. Send ChunkStart (MQTT Fallback Lane)
        let start_env = RoomEnvelope::ChunkStart {
            transfer_id: transfer_id.clone(),
            target_id: target_id.clone(),
            sender_id: my_id.clone(),
            sender_name: my_name,
            kind: kind.to_string(),
            file_name: file_name.clone(),
            total_bytes,
            total_chunks,
            sha256: payload_sha256.clone(),
            is_auto_sync,
            batch_id: batch_id.clone(),
            target_dir: target_dir.clone(),
            rel_path: rel_path.clone(),
        };
        let start_pkt = encrypt_envelope(&cipher_key, &start_env)?;
        let _ = client.publish(&topic, QoS::AtMostOnce, false, start_pkt.clone()).await;

        // BitTorrent/eMule Breakpoint Resume: wait briefly after ChunkStart for receiver's cached piece bitfield!
        let mut already_acked: std::collections::HashSet<u32> = std::collections::HashSet::new();
        if has_online_peers && total_chunks > 1 {
            if let Ok(Some(sig)) =
                tokio::time::timeout(Duration::from_millis(450), ack_rx.recv()).await
            {
                if sig.complete {
                    already_acked.extend(0..total_chunks);
                } else {
                    for idx in sig.have_chunks {
                        already_acked.insert(idx);
                    }
                }
                if !already_acked.is_empty() {
                    log_info(
                        "transfer",
                        format!(
                            "Breakpoint resume hit for '{}': receiver already has {}/{} pieces on disk!",
                            file_name,
                            already_acked.len(),
                            total_chunks
                        ),
                    );
                }
            }
        }

        let mut sent_bytes: u64 = already_acked
            .iter()
            .filter_map(|i| chunks.get(*i as usize).map(|s| s.len() as u64))
            .sum();

        // Immediately emit resumed progress from exact disk breakpoint (NEVER restart at 0%!)
        if sent_bytes > 0 && total_bytes > 0 {
            let resume_pct = (sent_bytes as f32 / total_bytes as f32 * 100.0).clamp(1.0, 99.0);
            emit_prog(sent_bytes, resume_pct, 0, "transferring");
        }

        // 2. Adaptive AIMD Sliding-Window ARQ over 16KB pieces (BitTorrent uTP / TCP Reno style!)
        // Starts conservatively (4 pieces @ 45ms) so public EMQX never drops bursts, then ramps up smoothly!
        let mut window_size: usize = INIT_WINDOW_CHUNKS;
        let mut pace_ms: u64 = 18;
        let mut win_start: usize = 0;
        let mut final_receiver_notice: Option<String> = None;

        while win_start < chunks.len() {
            let win_end = (win_start + window_size).min(chunks.len());
            let is_final_win = win_end == chunks.len();

            // Wait up to 6s if MQTT is momentarily reconnecting mid-transfer
            if !*self.connected.read() {
                log_warn("transfer", "MQTT reconnecting mid-transfer, waiting for link recovery...");
                for _ in 0..24 {
                    if *self.connected.read() {
                        break;
                    }
                    if *ctrl_rx.borrow() == TransferControl::Stopped {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
            }

            let mut window_sent_any = false;
            for idx in win_start..win_end {
                if already_acked.contains(&(idx as u32)) {
                    continue;
                }
                // Honor Pause / Stop cleanly before every single piece!
                loop {
                    let ctrl_now = *ctrl_rx.borrow();
                    match ctrl_now {
                        TransferControl::Running => break,
                        TransferControl::Stopped => {
                            self.active_controls.write().remove(&transfer_id);
                            self.ack_waiters.write().remove(&transfer_id);
                            emit_prog(sent_bytes, 0.0, 0, "cancelled");
                            return Err("传输已停止".to_string());
                        }
                        TransferControl::Paused => {
                            let pct = if total_bytes > 0 {
                                (sent_bytes as f32 / total_bytes as f32 * 100.0).min(99.0)
                            } else {
                                0.0
                            };
                            emit_prog(sent_bytes, pct, 0, "paused");
                            if ctrl_rx.changed().await.is_err() {
                                self.active_controls.write().remove(&transfer_id);
                                self.ack_waiters.write().remove(&transfer_id);
                                return Err("传输已停止".to_string());
                            }
                        }
                    }
                }

                let slice = chunks[idx];
                let pkt = encrypt_binary_chunk(
                    &cipher_key,
                    &transfer_uuid,
                    &sender_uuid,
                    idx as u32,
                    slice,
                )?;
                let _ = client.publish(&topic, QoS::AtMostOnce, false, pkt).await;
                window_sent_any = true;
                sent_bytes = (sent_bytes + slice.len() as u64).min(total_bytes);

                let elapsed = started.elapsed().as_secs_f64().max(0.05);
                let speed_bps = (sent_bytes as f64 / elapsed) as u64;
                let percent = if total_bytes > 0 {
                    (sent_bytes as f32 / total_bytes as f32 * 100.0).min(99.0)
                } else {
                    99.0
                };
                emit_prog(sent_bytes, percent, speed_bps, "transferring");
                tokio::time::sleep(Duration::from_millis(pace_ms)).await;
            }

            if !window_sent_any && !is_final_win {
                win_start = win_end;
                continue;
            }

            // Window Sync & Selective Repeat ARQ Verification
            let sync_env = RoomEnvelope::WindowSync {
                transfer_id: transfer_id.clone(),
                target_id: target_id.clone(),
                sender_id: my_id.clone(),
                up_to_chunk: (win_end - 1) as u32,
                is_final: is_final_win,
                sha256: if is_final_win {
                    payload_sha256.clone()
                } else {
                    String::new()
                },
            };
            let sync_pkt = encrypt_envelope(&cipher_key, &sync_env)?;
            let _ = client.publish(&topic, QoS::AtMostOnce, false, sync_pkt.clone()).await;

            if has_online_peers {
                let mut window_acked = false;
                let mut had_loss_in_window = false;
                let mut stall_rounds = 0u32;

                for _round in 0..10 {
                    // Check Pause / Stop while waiting for window ACK
                    loop {
                        let ctrl_now = *ctrl_rx.borrow();
                        match ctrl_now {
                            TransferControl::Running => break,
                            TransferControl::Stopped => {
                                self.active_controls.write().remove(&transfer_id);
                                self.ack_waiters.write().remove(&transfer_id);
                                emit_prog(sent_bytes, 0.0, 0, "cancelled");
                                return Err("传输已停止".to_string());
                            }
                            TransferControl::Paused => {
                                let pct = if total_bytes > 0 {
                                    (sent_bytes as f32 / total_bytes as f32 * 100.0).min(99.0)
                                } else {
                                    0.0
                                };
                                emit_prog(sent_bytes, pct, 0, "paused");
                                if ctrl_rx.changed().await.is_err() {
                                    self.active_controls.write().remove(&transfer_id);
                                    self.ack_waiters.write().remove(&transfer_id);
                                    return Err("传输已停止".to_string());
                                }
                            }
                        }
                    }

                    tokio::select! {
                        _ = ctrl_rx.changed() => {
                            continue;
                        }
                        msg = tokio::time::timeout(Duration::from_millis(2800), ack_rx.recv()) => {
                            match msg {
                                Ok(Some(sig)) => {
                                    // Strict responder_id check (Item #6)
                                    if let Some(ref exp_tid) = target_id {
                                        if !sig.responder_id.is_empty() && sig.responder_id != *exp_tid {
                                            continue;
                                        }
                                    }
                                    if let Some(ref err_s) = sig.error {
                                        self.active_controls.write().remove(&transfer_id);
                                        self.ack_waiters.write().remove(&transfer_id);
                                        emit_prog(0, 0.0, 0, "error");
                                        return Err(err_s.clone());
                                    }
                                    if sig.received_bytes > 0 && total_bytes > 0 {
                                        let elapsed = started.elapsed().as_secs_f64().max(0.05);
                                        let ack_pct = (sig.received_bytes as f32 / total_bytes as f32 * 99.0).min(99.0);
                                        emit_prog(sig.received_bytes.min(total_bytes), ack_pct, (sig.received_bytes as f64 / elapsed) as u64, "transferring");
                                    }
                                    if sig.complete {
                                        if let Some(n) = sig.notice {
                                            final_receiver_notice = Some(n);
                                        }
                                        for i in win_start..win_end {
                                            already_acked.insert(i as u32);
                                        }
                                        window_acked = true;
                                        break;
                                    }
                                    stall_rounds = 0;
                                    had_loss_in_window = true;
                                    // AIMD backoff on packet loss
                                    window_size = (window_size / 2).max(MIN_WINDOW_CHUNKS);
                                    pace_ms = (pace_ms + 25).min(120);
                                    log_warn(
                                        "transfer",
                                        format!(
                                            "Window NACK: retransmitting {} missing pieces (win={}, pace={}ms)",
                                            sig.missing_chunks.len(),
                                            window_size,
                                            pace_ms
                                        ),
                                    );
                                    for miss_idx in sig.missing_chunks {
                                        if let Some(slice) = chunks.get(miss_idx as usize) {
                                            if let Ok(rpkt) = encrypt_binary_chunk(
                                                &cipher_key,
                                                &transfer_uuid,
                                                &sender_uuid,
                                                miss_idx,
                                                slice,
                                            ) {
                                                let _ = client.publish(&topic, QoS::AtMostOnce, false, rpkt).await;
                                                tokio::time::sleep(Duration::from_millis(pace_ms)).await;
                                            }
                                        }
                                    }
                                    let _ = client.publish(&topic, QoS::AtMostOnce, false, sync_pkt.clone()).await;
                                }
                                _ => {
                                    stall_rounds += 1;
                                    had_loss_in_window = true;
                                    window_size = (window_size / 2).max(MIN_WINDOW_CHUNKS);
                                    pace_ms = (pace_ms + 20).min(120);
                                    if stall_rounds >= 2 {
                                        let pct = if total_bytes > 0 {
                                            (sent_bytes as f32 / total_bytes as f32 * 100.0).min(99.0)
                                        } else {
                                            0.0
                                        };
                                        emit_prog(sent_bytes, pct, 0, "stalled");
                                    }
                                    log_warn(
                                        "transfer",
                                        format!(
                                            "WindowSync timeout round {} at piece {}/{} (win={}, pace={}ms)",
                                            stall_rounds, win_end, total_chunks, window_size, pace_ms
                                        ),
                                    );
                                    // Re-send ChunkStart + WindowSync in case broker reconnected mid-window
                                    let _ = client.publish(&topic, QoS::AtMostOnce, false, start_pkt.clone()).await;
                                    tokio::time::sleep(Duration::from_millis(60)).await;
                                    let _ = client.publish(&topic, QoS::AtMostOnce, false, sync_pkt.clone()).await;
                                }
                            }
                        }
                    }
                }

                if !window_acked {
                    self.active_controls.write().remove(&transfer_id);
                    self.ack_waiters.write().remove(&transfer_id);
                    emit_prog(sent_bytes, 0.0, 0, "error");
                    log_error(
                        "transfer",
                        format!(
                            "Transfer '{}' timed out at {}/{} pieces (cached on receiver for resume)",
                            file_name, win_end, total_chunks
                        ),
                    );
                    return Err("传输超时无响应（已保存断点进度，点击重试可从断点续传）".to_string());
                }

                // AIMD additive increase on clean window!
                if !had_loss_in_window {
                    window_size = (window_size + 2).min(MAX_WINDOW_CHUNKS);
                    pace_ms = pace_ms.saturating_sub(6).max(15);
                }
            }

            win_start = win_end;
        }

        log_info(
            "transfer",
            format!(
                "Transfer '{}' completed & SHA-256 verified in {:.2}s",
                file_name,
                started.elapsed().as_secs_f64()
            ),
        );

        self.active_controls.write().remove(&transfer_id);
        self.ack_waiters.write().remove(&transfer_id);

        if let Some(n) = final_receiver_notice {
            let sender_msg = format!("{}：{}", target_label, n);
            let _ = self.app_handle.emit("p2p://notice", sender_msg);
        }

        if !is_auto_sync {
            let elapsed = started.elapsed().as_secs_f64().max(0.05);
            emit_prog(
                total_bytes,
                100.0,
                (total_bytes as f64 / elapsed) as u64,
                "completed",
            );

            if kind == "file" {
                self.p2p_state.push_or_merge_file_history(
                    batch_id,
                    "outgoing",
                    &format!("{} (跨网)", target_label),
                    &file_name,
                    local_file_path.unwrap_or_default(),
                    total_bytes,
                );
            } else {
                self.p2p_state.push_history_pub(TransferRecord {
                    id: transfer_id,
                    timestamp: Local::now().format("%H:%M:%S").to_string(),
                    direction: "outgoing".to_string(),
                    peer_name: format!("{} (跨网)", target_label),
                    kind: kind.to_string(),
                    summary: "Image".to_string(),
                    text_content: None,
                    image_base64: image_preview_data_url,
                    file_path: None,
                    file_paths: Vec::new(),
                    batch_id: None,
                    size_bytes: total_bytes,
                });
            }
        }

        Ok(())
    }
}

async fn try_finalize_assembly_if_complete(
    state: &Arc<CloudRoomState>,
    client: &AsyncClient,
    topic: &str,
    cipher_key: &[u8; 32],
    transfer_id: &str,
    assemblies: &mut HashMap<String, IncomingAssembly>,
    send_nack_if_missing: bool,
) {
    let missing: Vec<u32> = match assemblies.get(transfer_id) {
        Some(asm) => (0..asm.total_chunks)
            .filter(|idx| !asm.received_chunks.contains_key(idx))
            .collect(),
        None => return,
    };

    let my_id = state.p2p_state.profile.read().device_id.clone();
    if !missing.is_empty() {
        if send_nack_if_missing {
            if let Some(asm) = assemblies.get(transfer_id) {
                let nack = RoomEnvelope::ChunkStatus {
                    transfer_id: transfer_id.to_string(),
                    target_sender_id: asm.sender_id.clone(),
                    responder_id: my_id,
                    complete: false,
                    missing_chunks: missing.into_iter().take(64).collect(),
                    have_chunks: Vec::new(),
                    received_bytes: asm.received_bytes,
                    error: None,
                    notice: None,
                };
                if let Ok(pkt) = encrypt_envelope(cipher_key, &nack) {
                    let _ = client.publish(topic, QoS::AtMostOnce, false, pkt).await;
                }
            }
        }
        return;
    }

    let mut asm = match assemblies.remove(transfer_id) {
        Some(a) => a,
        None => return,
    };

    let mut full_data = Vec::with_capacity(asm.total_bytes as usize);
    for idx in 0..asm.total_chunks {
        if let Some(part) = asm.received_chunks.remove(&idx) {
            full_data.extend_from_slice(&part);
        }
    }

    if !asm.expected_sha256.is_empty() {
        let actual_sha = sha256_hex(&full_data);
        if !actual_sha.eq_ignore_ascii_case(&asm.expected_sha256) {
            asm.received_chunks.clear();
            asm.received_bytes = 0;
            let all_missing: Vec<u32> = (0..asm.total_chunks).take(64).collect();
            let sender_id = asm.sender_id.clone();
            assemblies.insert(transfer_id.to_string(), asm);
            let nack = RoomEnvelope::ChunkStatus {
                transfer_id: transfer_id.to_string(),
                target_sender_id: sender_id,
                responder_id: my_id,
                complete: false,
                missing_chunks: all_missing,
                have_chunks: Vec::new(),
                received_bytes: 0,
                error: None,
                notice: None,
            };
            if let Ok(pkt) = encrypt_envelope(cipher_key, &nack) {
                let _ = client.publish(topic, QoS::AtMostOnce, false, pkt).await;
            }
            return;
        }
    }

    let (auto_apply, save_dir) = {
        let p = state.p2p_state.profile.read();
        (p.auto_apply_clipboard, p.save_dir.clone())
    };
    let now_str = Local::now().format("%H:%M:%S").to_string();
    let mut fallback_notice: Option<String> = None;

    if asm.kind == "image" {
        let b64 = BASE64.encode(&full_data);
        let data_url = format!("data:image/png;base64,{}", b64);
        if auto_apply {
            state
                .p2p_state
                .suppress_outbound_sync(Duration::from_millis(2800));
            let _ = write_image_clipboard_internal(&state.app_handle, &data_url);
            state
                .p2p_state
                .suppress_outbound_sync(Duration::from_millis(2800));
        }
        state.p2p_state.update_live_clipboard(LiveClipboardState {
            kind: "image".to_string(),
            source_device: format!("{} (跨网)", asm.sender_name),
            sync_state: "received".to_string(),
            summary: "Image".to_string(),
            text_preview: None,
            html_content: None,
            image_base64: Some(data_url.clone()),
            file_names: Vec::new(),
            file_paths: Vec::new(),
            size_bytes: full_data.len() as u64,
            updated_at: now_str.clone(),
        });

        if !asm.is_auto_sync {
            state.p2p_state.push_history_pub(TransferRecord {
                id: transfer_id.to_string(),
                timestamp: now_str,
                direction: "incoming".to_string(),
                peer_name: format!("{} (跨网)", asm.sender_name),
                kind: "image".to_string(),
                summary: "Image".to_string(),
                text_content: None,
                image_base64: Some(data_url),
                file_path: None,
                file_paths: Vec::new(),
                batch_id: None,
                size_bytes: full_data.len() as u64,
            });
        }
    } else {
        let (dir, dir_notice) = resolve_incoming_dest_dir_with_notice(
            &state.app_handle,
            &save_dir,
            asm.target_dir.as_deref(),
        )
        .await;
        fallback_notice = dir_notice;
        let safe_name = sanitize_filename_pub(&asm.file_name);
        let (dest, compat_notice) =
            build_cross_os_dest_path(&dir, &safe_name, asm.rel_path.as_deref());
        if let Some(cn) = compat_notice {
            let _ = state.app_handle.emit("p2p://notice", cn.clone());
            fallback_notice = Some(match fallback_notice {
                Some(prev) => format!("{}；{}", prev, cn),
                None => cn,
            });
        }
        let part_dir = dest.parent().unwrap_or(&dir);
        let _ = tokio::fs::create_dir_all(part_dir).await;
        let part_path = part_dir.join(format!(".{}.cineecatch_part", uuid::Uuid::new_v4()));

        let write_ok = tokio::fs::write(&part_path, &full_data).await.is_ok()
            && tokio::fs::rename(&part_path, &dest).await.is_ok();
        if !write_ok {
            let _ = tokio::fs::remove_file(&part_path).await;
            log_error(
                "transfer",
                format!(
                    "Failed to write verified file '{}' to '{}' — refusing to ACK!",
                    safe_name,
                    dest.display()
                ),
            );
            return;
        }

        let saved_str = clean_display_path(&dest);

        if asm.is_auto_sync {
            if auto_apply {
                state
                    .p2p_state
                    .suppress_outbound_sync(Duration::from_millis(3000));
                let _ = write_files_clipboard_internal(
                    &state.app_handle,
                    std::slice::from_ref(&dest),
                );
                state
                    .p2p_state
                    .suppress_outbound_sync(Duration::from_millis(3000));
            }
            state.p2p_state.update_live_clipboard(LiveClipboardState {
                kind: "files".to_string(),
                source_device: format!("{} (跨网)", asm.sender_name),
                sync_state: "received".to_string(),
                summary: safe_name.clone(),
                text_preview: None,
                html_content: None,
                image_base64: None,
                file_names: vec![safe_name],
                file_paths: vec![saved_str],
                size_bytes: full_data.len() as u64,
                updated_at: now_str,
            });
        } else {
            state.p2p_state.push_or_merge_file_history(
                asm.batch_id,
                "incoming",
                &format!("{} (跨网)", asm.sender_name),
                &safe_name,
                saved_str,
                full_data.len() as u64,
            );
        }
    }

    // ONLY clean up resume cache & send `complete: true` ACK AFTER file is safely written & renamed on disk! (Item #11)
    cleanup_resume_pieces_on_disk(state, transfer_id);

    let ack = RoomEnvelope::ChunkStatus {
        transfer_id: transfer_id.to_string(),
        target_sender_id: asm.sender_id.clone(),
        responder_id: my_id,
        complete: true,
        missing_chunks: Vec::new(),
        have_chunks: Vec::new(),
        received_bytes: full_data.len() as u64,
        error: None,
        notice: fallback_notice,
    };
    if let Ok(pkt) = encrypt_envelope(cipher_key, &ack) {
        let _ = client.publish(topic, QoS::AtMostOnce, false, pkt).await;
    }

    if !asm.is_auto_sync {
        let elapsed = asm.started_at.elapsed().as_secs_f64().max(0.05);
        let _ = state.app_handle.emit(
            "p2p://progress",
            TransferProgressPayload {
                transfer_id: transfer_id.to_string(),
                file_name: asm.file_name.clone(),
                direction: "incoming".to_string(),
                transferred_bytes: full_data.len() as u64,
                total_bytes: full_data.len() as u64,
                percent: 100.0,
                speed_bps: (full_data.len() as f64 / elapsed) as u64,
                status: "completed".to_string(),
            },
        );
    }
}

async fn handle_binary_chunk(
    state: &Arc<CloudRoomState>,
    client: &AsyncClient,
    topic: &str,
    cipher_key: &[u8; 32],
    plain: &[u8],
    assemblies: &mut HashMap<String, IncomingAssembly>,
) {
    if plain.len() < 36 {
        return;
    }
    let transfer_uuid = match uuid::Uuid::from_slice(&plain[0..16]) {
        Ok(u) => u.to_string(),
        Err(_) => return,
    };
    let sender_uuid = match uuid::Uuid::from_slice(&plain[16..32]) {
        Ok(u) => u.to_string(),
        Err(_) => return,
    };
    let my_id = state.p2p_state.profile.read().device_id.clone();
    if sender_uuid == my_id {
        return;
    }
    if state.cancelled_ids.read().contains(&transfer_uuid) {
        assemblies.remove(&transfer_uuid);
        return;
    }

    let mut idx_bytes = [0u8; 4];
    idx_bytes.copy_from_slice(&plain[32..36]);
    let chunk_index = u32::from_be_bytes(idx_bytes);
    let data = &plain[36..];

    let mut ready_to_finalize = false;
    if let Some(asm) = assemblies.get_mut(&transfer_uuid) {
        if !asm.received_chunks.contains_key(&chunk_index) {
            asm.received_bytes += data.len() as u64;
            asm.received_chunks.insert(chunk_index, data.to_vec());
            // Persist piece to disk for true BitTorrent/迅雷 breakpoint resume!
            if asm.kind == "file" {
                persist_resume_piece_to_disk(state, &transfer_uuid, chunk_index, data);
            }

            if !asm.is_auto_sync {
                let elapsed = asm.started_at.elapsed().as_secs_f64().max(0.05);
                let speed_bps = (asm.received_bytes as f64 / elapsed) as u64;
                let percent = if asm.total_bytes > 0 {
                    (asm.received_bytes as f32 / asm.total_bytes as f32 * 100.0).min(99.5)
                } else {
                    99.5
                };
                let _ = state.app_handle.emit(
                    "p2p://progress",
                    TransferProgressPayload {
                        transfer_id: transfer_uuid.clone(),
                        file_name: asm.file_name.clone(),
                        direction: "incoming".to_string(),
                        transferred_bytes: asm.received_bytes,
                        total_bytes: asm.total_bytes,
                        percent,
                        speed_bps,
                        status: "transferring".to_string(),
                    },
                );
            }
        }
        if asm.end_signaled && asm.received_chunks.len() == asm.total_chunks as usize {
            ready_to_finalize = true;
        }
    }

    if ready_to_finalize {
        try_finalize_assembly_if_complete(
            state,
            client,
            topic,
            cipher_key,
            &transfer_uuid,
            assemblies,
            false,
        )
        .await;
    }
}

async fn handle_decrypted_envelope(
    state: &Arc<CloudRoomState>,
    client: &AsyncClient,
    topic: &str,
    cipher_key: &[u8; 32],
    env: RoomEnvelope,
    assemblies: &mut HashMap<String, IncomingAssembly>,
) {
    let (my_id, my_name, my_os, auto_apply) = {
        let p = state.p2p_state.profile.read();
        (
            p.device_id.clone(),
            p.device_name.clone(),
            p.os.clone(),
            p.auto_apply_clipboard,
        )
    };

    match env {
        RoomEnvelope::Presence {
            sender_id,
            sender_name,
            os,
            reply_needed,
            local_ip,
            local_ips,
            http_port,
            blocked_peers,
        } => {
            if sender_id == my_id {
                return;
            }
            let incoming_blocked: HashSet<String> = blocked_peers.into_iter().collect();
            let changed = {
                let mut peers = state.peers.write();
                // Evict any stale duplicate peer with the same (device_name, os) under an old device_id!
                let name_lc = sender_name.trim().to_lowercase();
                let os_lc = os.trim().to_lowercase();
                peers.retain(|existing_id, entry| {
                    existing_id == &sender_id
                        || entry.device_name.trim().to_lowercase() != name_lc
                        || entry.os.trim().to_lowercase() != os_lc
                });
                let prev_blocked = peers.get(&sender_id).map(|e| e.blocked_peers.clone());
                let existed = prev_blocked.is_some();
                let blocked_changed = prev_blocked.as_ref() != Some(&incoming_blocked);
                peers.insert(
                    sender_id.clone(),
                    CloudPeerEntry {
                        device_id: sender_id.clone(),
                        device_name: sender_name.clone(),
                        os,
                        local_ip: local_ip.clone(),
                        local_ips: local_ips.clone(),
                        http_port,
                        last_seen: Instant::now(),
                        blocked_peers: incoming_blocked,
                    },
                );
                !existed || blocked_changed
            };

            // Proactively warm direct LAN HTTP route in background so same-network transfers always run at full LAN speed!
            if let Some(port) = http_port {
                let already_warm = state
                    .lan_route_cache
                    .read()
                    .get(&sender_id)
                    .map(|(_, _, ts)| ts.elapsed() < Duration::from_secs(180))
                    .unwrap_or(false);
                if !already_warm {
                    let mut probe_ips = local_ips;
                    if let Some(single) = local_ip {
                        if !probe_ips.contains(&single) {
                            probe_ips.insert(0, single);
                        }
                    }
                    if !probe_ips.is_empty() {
                        let st_probe = state.clone();
                        let pid = sender_id.clone();
                        tauri::async_runtime::spawn(async move {
                            if let Ok(c) = reqwest::Client::builder()
                                .no_proxy()
                                .timeout(Duration::from_millis(1200))
                                .build()
                            {
                                let futs = probe_ips.into_iter().map(|ip| {
                                    let cc = c.clone();
                                    async move {
                                        let url = format!("http://{}:{}/api/v1/info", ip, port);
                                        match cc.get(&url).send().await {
                                            Ok(r) if r.status().is_success() => Some(ip),
                                            _ => None,
                                        }
                                    }
                                });
                                if let Some(good_ip) =
                                    futures_util::future::join_all(futs).await.into_iter().flatten().next()
                                {
                                    st_probe
                                        .lan_route_cache
                                        .write()
                                        .insert(pid, (good_ip, port, Instant::now()));
                                }
                            }
                        });
                    }
                }
            }

            if reply_needed {
                let (my_ip, my_port) = {
                    let p = state.p2p_state.profile.read();
                    (p.local_ip.clone(), p.http_port)
                };
                let reply = RoomEnvelope::Presence {
                    sender_id: my_id,
                    sender_name: my_name,
                    os: my_os,
                    reply_needed: false,
                    local_ip: if my_ip.is_empty() || my_ip == "127.0.0.1" {
                        None
                    } else {
                        Some(my_ip)
                    },
                    local_ips: list_all_lan_ipv4s(),
                    http_port: Some(my_port),
                    blocked_peers: state.p2p_state.get_blocked_peers_vec(),
                };
                if let Ok(pkt) = encrypt_envelope(cipher_key, &reply) {
                    let _ = client.publish(topic, QoS::AtMostOnce, false, pkt).await;
                }
            }
            if changed {
                state.emit_status();
            }
        }

        RoomEnvelope::Leave { sender_id } => {
            if sender_id != my_id {
                state.peers.write().remove(&sender_id);
                state.emit_status();
            }
        }

        RoomEnvelope::ClipboardText {
            transfer_id,
            target_id,
            sender_id,
            sender_name,
            text,
            html,
            is_auto_sync,
        } => {
            if sender_id == my_id {
                return;
            }
            if let Some(ref tid) = target_id {
                if tid != &my_id {
                    return;
                }
            }
            if !state.p2p_state.is_sender_allowed(&sender_id, &sender_name) {
                log_warn(
                    "privacy",
                    format!("Rejected clipboard text from unchecked peer '{}'", sender_name),
                );
                return;
            }
            let html_opt = html.filter(|h| !h.trim().is_empty());
            let is_html = html_opt.is_some();
            let size_bytes =
                (text.len() + html_opt.as_ref().map(|h| h.len()).unwrap_or(0)) as u64;

            if auto_apply {
                state
                    .p2p_state
                    .suppress_outbound_sync(Duration::from_millis(2600));
                if let Some(ref h) = html_opt {
                    let _ = write_html_clipboard_internal(&state.app_handle, h, &text);
                } else {
                    let _ = write_text_clipboard_internal(&state.app_handle, &text);
                }
                state
                    .p2p_state
                    .suppress_outbound_sync(Duration::from_millis(2600));
            }

            let summary: String = text.chars().take(240).collect();
            let now_str = Local::now().format("%H:%M:%S").to_string();

            state.p2p_state.update_live_clipboard(LiveClipboardState {
                kind: if is_html { "html" } else { "text" }.to_string(),
                source_device: format!("{} (跨网)", sender_name),
                sync_state: "received".to_string(),
                summary: summary.clone(),
                text_preview: Some(text.clone()),
                html_content: html_opt,
                image_base64: None,
                file_names: Vec::new(),
                file_paths: Vec::new(),
                size_bytes,
                updated_at: now_str.clone(),
            });

            if !is_auto_sync {
                state.p2p_state.push_history_pub(TransferRecord {
                    id: transfer_id,
                    timestamp: now_str,
                    direction: "incoming".to_string(),
                    peer_name: format!("{} (跨网)", sender_name),
                    kind: "text".to_string(),
                    summary,
                    text_content: Some(text),
                    image_base64: None,
                    file_path: None,
                    file_paths: Vec::new(),
                    batch_id: None,
                    size_bytes,
                });
            }
        }

        RoomEnvelope::ChunkStart {
            transfer_id,
            target_id,
            sender_id,
            sender_name,
            kind,
            file_name,
            total_bytes,
            total_chunks,
            sha256,
            is_auto_sync,
            batch_id,
            target_dir,
            rel_path,
        } => {
            if sender_id == my_id {
                return;
            }
            if let Some(ref tid) = target_id {
                if tid != &my_id {
                    return;
                }
            }
            if !state.p2p_state.is_sender_allowed(&sender_id, &sender_name) {
                log_warn(
                    "privacy",
                    format!("Rejected chunked file '{}' from unchecked peer '{}'", file_name, sender_name),
                );
                let rej = RoomEnvelope::ChunkStatus {
                    transfer_id: transfer_id.clone(),
                    target_sender_id: sender_id,
                    responder_id: my_id.clone(),
                    complete: false,
                    missing_chunks: Vec::new(),
                    have_chunks: Vec::new(),
                    received_bytes: 0,
                    error: Some("对方未勾选本设备，已拒绝接收".to_string()),
                    notice: None,
                };
                if let Ok(pkt) = encrypt_envelope(cipher_key, &rej) {
                    let _ = client.publish(topic, QoS::AtMostOnce, false, pkt).await;
                }
                return;
            }
            // Load any previously cached pieces from disk for true BitTorrent/eMule breakpoint resume!
            let existing_chunks = if let Some(existing) = assemblies.get(&transfer_id) {
                existing.received_chunks.keys().copied().collect::<Vec<u32>>()
            } else {
                let disk_pieces = if kind == "file" {
                    load_resume_pieces_from_disk(state, &transfer_id, total_chunks)
                } else {
                    HashMap::new()
                };
                let disk_bytes: u64 = disk_pieces.values().map(|v| v.len() as u64).sum();
                let have_list: Vec<u32> = disk_pieces.keys().copied().collect();
                assemblies.insert(
                    transfer_id.clone(),
                    IncomingAssembly {
                        sender_id: sender_id.clone(),
                        sender_name,
                        kind,
                        file_name: file_name.clone(),
                        total_bytes,
                        total_chunks,
                        expected_sha256: sha256,
                        is_auto_sync,
                        batch_id,
                        target_dir,
                        rel_path,
                        end_signaled: false,
                        received_chunks: disk_pieces,
                        received_bytes: disk_bytes,
                        started_at: Instant::now(),
                    },
                );
                have_list
            };
            if !existing_chunks.is_empty() {
                let resume_bytes = assemblies
                    .get(&transfer_id)
                    .map(|a| a.received_bytes)
                    .unwrap_or(0);
                let resume_ack = RoomEnvelope::ChunkStatus {
                    transfer_id: transfer_id.clone(),
                    target_sender_id: sender_id,
                    responder_id: my_id.clone(),
                    complete: existing_chunks.len() == total_chunks as usize,
                    missing_chunks: Vec::new(),
                    have_chunks: existing_chunks,
                    received_bytes: resume_bytes,
                    error: None,
                    notice: None,
                };
                if let Ok(pkt) = encrypt_envelope(cipher_key, &resume_ack) {
                    let _ = client.publish(topic, QoS::AtMostOnce, false, pkt).await;
                }
            }
            if !is_auto_sync {
                let _ = state.app_handle.emit(
                    "p2p://progress",
                    TransferProgressPayload {
                        transfer_id,
                        file_name,
                        direction: "incoming".to_string(),
                        transferred_bytes: 0,
                        total_bytes,
                        percent: 1.0,
                        speed_bps: 0,
                        status: "transferring".to_string(),
                    },
                );
            }
        }

        RoomEnvelope::WindowSync {
            transfer_id,
            target_id,
            sender_id,
            up_to_chunk,
            is_final,
            sha256,
        } => {
            if sender_id == my_id {
                return;
            }
            if let Some(ref tid) = target_id {
                if tid != &my_id {
                    return;
                }
            }
            if is_final {
                if let Some(asm) = assemblies.get_mut(&transfer_id) {
                    asm.end_signaled = true;
                    if !sha256.is_empty() {
                        asm.expected_sha256 = sha256;
                    }
                }
                try_finalize_assembly_if_complete(
                    state,
                    client,
                    topic,
                    cipher_key,
                    &transfer_id,
                    assemblies,
                    true,
                )
                .await;
            } else if let Some(asm) = assemblies.get(&transfer_id) {
                let missing: Vec<u32> = (0..=up_to_chunk)
                    .filter(|i| !asm.received_chunks.contains_key(i))
                    .take(32)
                    .collect();
                let resp = RoomEnvelope::ChunkStatus {
                    transfer_id,
                    target_sender_id: asm.sender_id.clone(),
                    responder_id: my_id.clone(),
                    complete: missing.is_empty(),
                    missing_chunks: missing,
                    have_chunks: Vec::new(),
                    received_bytes: asm.received_bytes,
                    error: None,
                    notice: None,
                };
                if let Ok(pkt) = encrypt_envelope(cipher_key, &resp) {
                    let _ = client.publish(topic, QoS::AtMostOnce, false, pkt).await;
                }
            }
        }

        RoomEnvelope::ChunkCancel {
            transfer_id,
            sender_id,
        } => {
            if sender_id == my_id {
                return;
            }
            if let Some(tx) = state.active_controls.write().remove(&transfer_id) {
                let _ = tx.send(TransferControl::Stopped);
            }
            if let Some(stx) = state.stream_waiters.read().get(&transfer_id) {
                let _ = stx.send(StreamProgressSignal {
                    responder_id: sender_id.clone(),
                    confirmed_bytes: 0,
                    total_bytes: 0,
                    have_pieces: Vec::new(),
                    done: false,
                    error: Some("对方已停止传输".to_string()),
                    notice: None,
                });
            }
            if let Some(rtx) = state.relay_waiters.read().get(&transfer_id) {
                let _ = rtx.send(RelayProgressSignal {
                    responder_id: sender_id,
                    received_bytes: 0,
                    total_bytes: 0,
                    done: false,
                    error: Some("对方已停止传输".to_string()),
                    notice: None,
                });
            }
            if let Some(stream_arc) = state.stream_receives.write().remove(&transfer_id) {
                let _ = state.app_handle.emit(
                    "p2p://progress",
                    TransferProgressPayload {
                        transfer_id: transfer_id.clone(),
                        file_name: stream_arc.file_name.clone(),
                        direction: "incoming".to_string(),
                        transferred_bytes: stream_arc.confirmed_bytes(),
                        total_bytes: stream_arc.total_bytes,
                        percent: 0.0,
                        speed_bps: 0,
                        status: "cancelled".to_string(),
                    },
                );
            }
            if let Some(asm) = assemblies.remove(&transfer_id) {
                let _ = state.app_handle.emit(
                    "p2p://progress",
                    TransferProgressPayload {
                        transfer_id,
                        file_name: asm.file_name,
                        direction: "incoming".to_string(),
                        transferred_bytes: asm.received_bytes,
                        total_bytes: asm.total_bytes,
                        percent: 0.0,
                        speed_bps: 0,
                        status: "cancelled".to_string(),
                    },
                );
            }
        }

        RoomEnvelope::ChunkEnd {
            transfer_id,
            target_id,
            sender_id,
            sha256,
        } => {
            if sender_id == my_id {
                return;
            }
            if let Some(ref tid) = target_id {
                if tid != &my_id {
                    return;
                }
            }
            if let Some(asm) = assemblies.get_mut(&transfer_id) {
                asm.end_signaled = true;
                if !sha256.is_empty() {
                    asm.expected_sha256 = sha256;
                }
            }
            try_finalize_assembly_if_complete(
                state,
                client,
                topic,
                cipher_key,
                &transfer_id,
                assemblies,
                true,
            )
            .await;
        }

        RoomEnvelope::ChunkStatus {
            transfer_id,
            target_sender_id,
            responder_id,
            complete,
            missing_chunks,
            have_chunks,
            received_bytes,
            error,
            notice,
        } => {
            if target_sender_id != my_id {
                return;
            }
            if let Some(tx) = state.ack_waiters.read().get(&transfer_id) {
                let _ = tx.send(ChunkStatusSignal {
                    responder_id,
                    complete,
                    missing_chunks,
                    have_chunks,
                    received_bytes,
                    error,
                    notice,
                });
            }
        }

        RoomEnvelope::RelayUploadProgress {
            transfer_id,
            target_id,
            sender_id,
            file_name,
            transferred_bytes,
            total_bytes,
            percent,
            speed_bps,
            status,
        } => {
            if sender_id == my_id {
                return;
            }
            if let Some(ref tid) = target_id {
                if tid != &my_id {
                    return;
                }
            }
            // Mirror sender's exact Phase-1 (0% -> 50%) upload progress on receiver! (Item #4)
            let _ = state.app_handle.emit(
                "p2p://progress",
                TransferProgressPayload {
                    transfer_id,
                    file_name,
                    direction: "incoming".to_string(),
                    transferred_bytes,
                    total_bytes,
                    percent: percent.clamp(0.0, 50.0),
                    speed_bps,
                    status,
                },
            );
        }

        RoomEnvelope::RelayProgress {
            transfer_id,
            target_sender_id,
            responder_id,
            received_bytes,
            total_bytes,
            done,
            error,
            notice,
        } => {
            if target_sender_id != my_id {
                return;
            }
            if let Some(tx) = state.relay_waiters.read().get(&transfer_id) {
                let _ = tx.send(RelayProgressSignal {
                    responder_id,
                    received_bytes,
                    total_bytes,
                    done,
                    error,
                    notice,
                });
            }
        }

        RoomEnvelope::RelayFileOffer {
            transfer_id,
            target_id,
            sender_id,
            sender_name,
            kind,
            file_name,
            total_bytes,
            sha256,
            download_url,
            is_auto_sync,
            batch_id,
            target_dir,
            rel_path,
        } => {
            if sender_id == my_id {
                return;
            }
            if let Some(ref tid) = target_id {
                if tid != &my_id {
                    return;
                }
            }
            if !state.p2p_state.is_sender_allowed(&sender_id, &sender_name) {
                log_warn(
                    "privacy",
                    format!("Rejected relay file '{}' from unchecked peer '{}'", file_name, sender_name),
                );
                let reject_env = RoomEnvelope::RelayProgress {
                    transfer_id,
                    target_sender_id: sender_id,
                    responder_id: my_id.clone(),
                    received_bytes: 0,
                    total_bytes,
                    done: false,
                    error: Some("对方未勾选本设备，已拒绝接收".to_string()),
                    notice: None,
                };
                if let Ok(pkt) = encrypt_envelope(cipher_key, &reject_env) {
                    let _ = client.publish(topic, QoS::AtMostOnce, false, pkt).await;
                }
                return;
            }
            // Deduplicate only IN-FLIGHT downloads (NEVER poison cancelled_ids so retries ALWAYS work!)
            {
                let mut inflight = state.in_flight_relays.write();
                if inflight.contains(&transfer_id) {
                    return;
                }
                inflight.insert(transfer_id.clone());
            }

            // Clear any stale cancel entry for this transfer_id so fresh retries start cleanly
            state.cancelled_ids.write().retain(|id| id != &transfer_id);

            let (ctrl_tx, mut ctrl_rx) = watch::channel(TransferControl::Running);
            state
                .active_controls
                .write()
                .insert(transfer_id.clone(), ctrl_tx);

            let dl_state = state.clone();
            let dl_client = client.clone();
            let dl_topic = topic.to_string();
            let dl_key = *cipher_key;

            tauri::async_runtime::spawn(async move {
                // RAII guard ensures transfer_id is ALWAYS removed from in_flight_relays & active_controls!
                struct InFlightGuard(Arc<CloudRoomState>, String);
                impl Drop for InFlightGuard {
                    fn drop(&mut self) {
                        self.0.in_flight_relays.write().remove(&self.1);
                        self.0.active_controls.write().remove(&self.1);
                    }
                }
                let _guard = InFlightGuard(dl_state.clone(), transfer_id.clone());

                use futures_util::StreamExt;
                let started = Instant::now();
                let mut last_sync = Instant::now();
                let mut last_disk_flush = Instant::now();

                let responder_id_owned = my_id.clone();
                let send_rp = |rec: u64, done: bool, err: Option<String>, notice: Option<String>| {
                    let env = RoomEnvelope::RelayProgress {
                        transfer_id: transfer_id.clone(),
                        target_sender_id: sender_id.clone(),
                        responder_id: responder_id_owned.clone(),
                        received_bytes: rec,
                        total_bytes,
                        done,
                        error: err,
                        notice,
                    };
                    let c = dl_client.clone();
                    let t = dl_topic.clone();
                    let k = dl_key;
                    async move {
                        if let Ok(pkt) = encrypt_envelope(&k, &env) {
                            let _ = c.publish(&t, QoS::AtMostOnce, false, pkt).await;
                        }
                    }
                };

                let emit_in = |rec: u64, pct: f32, speed: u64, status: &str| {
                    if !is_auto_sync {
                        let _ = dl_state.app_handle.emit(
                            "p2p://progress",
                            TransferProgressPayload {
                                transfer_id: transfer_id.clone(),
                                file_name: file_name.clone(),
                                direction: "incoming".to_string(),
                                transferred_bytes: rec,
                                total_bytes,
                                percent: pct,
                                speed_bps: speed,
                                status: status.to_string(),
                            },
                        );
                    }
                };

                // Load any previously downloaded encrypted bytes from disk `.relay_part` for true breakpoint resume! (Item #10)
                let relay_part_dir = resume_cache_dir(&dl_state);
                let _ = std::fs::create_dir_all(&relay_part_dir);
                let relay_part_path = relay_part_dir.join(format!("{}.relay_part", transfer_id));
                let mut enc_buf: Vec<u8> = tokio::fs::read(&relay_part_path)
                    .await
                    .unwrap_or_else(|_| Vec::with_capacity(total_bytes as usize + 64));

                let init_rec = (enc_buf.len() as u64).min(total_bytes);
                let init_frac = if total_bytes > 0 {
                    (init_rec as f32 / total_bytes as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let init_synced_bytes = (total_bytes / 2) + (init_rec / 2);
                emit_in(init_synced_bytes.min(total_bytes), (50.0 + init_frac * 49.5).min(99.5), 0, "transferring");
                send_rp(init_rec, false, None, None).await;

                // Pooled HTTPS client + 5-attempt HTTP Range Breakpoint-Resumable Download with 14s stall watchdog & instant receiver Stop!
                let http = shared_relay_http_client();
                let mut download_ok = false;
                let mut last_dl_err = String::new();

                for attempt in 0..5 {
                    if *ctrl_rx.borrow() == TransferControl::Stopped
                        || dl_state.cancelled_ids.read().contains(&transfer_id)
                    {
                        let _ = tokio::fs::write(&relay_part_path, &enc_buf).await;
                        emit_in(enc_buf.len() as u64, 0.0, 0, "cancelled");
                        send_rp(enc_buf.len() as u64, false, Some("对方已停止接收".to_string()), None).await;
                        return;
                    }

                    let mut req = http.get(&download_url);
                    let resume_offset = enc_buf.len() as u64;
                    if resume_offset > 0 {
                        req = req.header(reqwest::header::RANGE, format!("bytes={}-", resume_offset));
                    }
                    match req.send().await {
                        Ok(resp) if resp.status().is_success() || resp.status().as_u16() == 206 => {
                            if resume_offset > 0 && resp.status().as_u16() == 200 {
                                enc_buf.clear();
                            }
                            let mut stream = resp.bytes_stream();
                            let mut stream_broken = false;
                            loop {
                                if *ctrl_rx.borrow() == TransferControl::Stopped
                                    || dl_state.cancelled_ids.read().contains(&transfer_id)
                                {
                                    let _ = tokio::fs::write(&relay_part_path, &enc_buf).await;
                                    emit_in(enc_buf.len() as u64, 0.0, 0, "cancelled");
                                    send_rp(enc_buf.len() as u64, false, Some("对方已停止接收".to_string()), None).await;
                                    return;
                                }
                                let next_item = tokio::select! {
                                    _ = ctrl_rx.changed() => {
                                        continue;
                                    }
                                    res = tokio::time::timeout(Duration::from_secs(14), stream.next()) => {
                                        res
                                    }
                                };
                                match next_item {
                                    Ok(Some(Ok(b))) => {
                                        enc_buf.extend_from_slice(&b);
                                        let rec = (enc_buf.len() as u64).min(total_bytes);
                                        if last_disk_flush.elapsed() >= Duration::from_secs(2) {
                                            last_disk_flush = Instant::now();
                                            let _ = tokio::fs::write(&relay_part_path, &enc_buf).await;
                                        }
                                        if last_sync.elapsed() >= Duration::from_millis(150) {
                                            last_sync = Instant::now();
                                            let elapsed = started.elapsed().as_secs_f64().max(0.05);
                                            let spd = (rec.saturating_sub(init_rec) as f64 / elapsed) as u64;
                                            let frac = if total_bytes > 0 {
                                                (rec as f32 / total_bytes as f32).clamp(0.0, 1.0)
                                            } else {
                                                0.0
                                            };
                                            let synced_bytes = (total_bytes / 2) + (rec / 2);
                                            let synced_pct = (50.0 + frac * 49.5).min(99.5);
                                            emit_in(synced_bytes.min(total_bytes), synced_pct, spd, "transferring");
                                            send_rp(rec, false, None, None).await;
                                        }
                                    }
                                    Ok(Some(Err(e))) => {
                                        let _ = tokio::fs::write(&relay_part_path, &enc_buf).await;
                                        last_dl_err = format!("Relay stream error (attempt {}): {}", attempt + 1, e);
                                        log_warn("transfer", &last_dl_err);
                                        stream_broken = true;
                                        break;
                                    }
                                    Ok(None) => {
                                        break;
                                    }
                                    Err(_) => {
                                        let _ = tokio::fs::write(&relay_part_path, &enc_buf).await;
                                        last_dl_err = format!("Relay download stalled >14s at {} bytes (attempt {}), resuming via Range", enc_buf.len(), attempt + 1);
                                        log_warn("transfer", &last_dl_err);
                                        stream_broken = true;
                                        break;
                                    }
                                }
                            }
                            if !stream_broken {
                                download_ok = true;
                                break;
                            }
                        }
                        Ok(r) => {
                            last_dl_err = format!("Relay HTTP {} (attempt {})", r.status(), attempt + 1);
                            log_warn("transfer", &last_dl_err);
                            if r.status().as_u16() == 416 && !enc_buf.is_empty() {
                                // Range Not Satisfiable usually means we already have 100% on disk!
                                download_ok = true;
                                break;
                            }
                        }
                        Err(e) => {
                            last_dl_err = format!("Relay download failed (attempt {}): {}", attempt + 1, e);
                            log_warn("transfer", &last_dl_err);
                        }
                    }
                    tokio::time::sleep(Duration::from_millis(450 * (attempt + 1) as u64)).await;
                }

                if !download_ok {
                    let _ = tokio::fs::write(&relay_part_path, &enc_buf).await;
                    emit_in(enc_buf.len() as u64, 50.0, 0, "error");
                    send_rp(enc_buf.len() as u64, false, Some(last_dl_err), None).await;
                    return;
                }

                let full_data = match decrypt_raw_bytes(&dl_key, &enc_buf) {
                    Ok((MAGIC_RELAY_BLOB, plain)) => plain,
                    _ => {
                        let _ = tokio::fs::remove_file(&relay_part_path).await;
                        send_rp(0, false, Some("AES-256-GCM decrypt failed".to_string()), None).await;
                        return;
                    }
                };

                if !sha256.is_empty() && !sha256_hex(&full_data).eq_ignore_ascii_case(&sha256) {
                    let _ = tokio::fs::remove_file(&relay_part_path).await;
                    send_rp(0, false, Some("SHA-256 mismatch".to_string()), None).await;
                    return;
                }

                let _ = tokio::fs::remove_file(&relay_part_path).await;

                let (auto_apply, save_dir) = {
                    let p = dl_state.p2p_state.profile.read();
                    (p.auto_apply_clipboard, p.save_dir.clone())
                };
                let now_str = Local::now().format("%H:%M:%S").to_string();
                let mut fallback_notice: Option<String> = None;

                if kind == "image" {
                    let data_url = format!("data:image/png;base64,{}", BASE64.encode(&full_data));
                    if auto_apply {
                        dl_state
                            .p2p_state
                            .suppress_outbound_sync(Duration::from_millis(2800));
                        let _ = write_image_clipboard_internal(&dl_state.app_handle, &data_url);
                        dl_state
                            .p2p_state
                            .suppress_outbound_sync(Duration::from_millis(2800));
                    }
                    dl_state.p2p_state.update_live_clipboard(LiveClipboardState {
                        kind: "image".to_string(),
                        source_device: format!("{} (跨网)", sender_name),
                        sync_state: "received".to_string(),
                        summary: "Image".to_string(),
                        text_preview: None,
                        html_content: None,
                        image_base64: Some(data_url.clone()),
                        file_names: Vec::new(),
                        file_paths: Vec::new(),
                        size_bytes: full_data.len() as u64,
                        updated_at: now_str.clone(),
                    });
                    if !is_auto_sync {
                        dl_state.p2p_state.push_history_pub(TransferRecord {
                            id: transfer_id.clone(),
                            timestamp: now_str,
                            direction: "incoming".to_string(),
                            peer_name: format!("{} (跨网)", sender_name),
                            kind: "image".to_string(),
                            summary: "Image".to_string(),
                            text_content: None,
                            image_base64: Some(data_url),
                            file_path: None,
                            file_paths: Vec::new(),
                            batch_id: None,
                            size_bytes: full_data.len() as u64,
                        });
                    }
                } else {
                    let (dir, dir_notice) = resolve_incoming_dest_dir_with_notice(
                        &dl_state.app_handle,
                        &save_dir,
                        target_dir.as_deref(),
                    )
                    .await;
                    fallback_notice = dir_notice;
                    let safe_name = sanitize_filename_pub(&file_name);
                    let (dest, compat_notice) =
                        build_cross_os_dest_path(&dir, &safe_name, rel_path.as_deref());
                    if let Some(cn) = compat_notice {
                        let _ = dl_state.app_handle.emit("p2p://notice", cn.clone());
                        fallback_notice = Some(match fallback_notice {
                            Some(prev) => format!("{}；{}", prev, cn),
                            None => cn,
                        });
                    }
                    let part_dir = dest.parent().unwrap_or(&dir);
                    let _ = tokio::fs::create_dir_all(part_dir).await;
                    let part_path =
                        part_dir.join(format!(".{}.cineecatch_part", uuid::Uuid::new_v4()));
                    if tokio::fs::write(&part_path, &full_data).await.is_ok()
                        && tokio::fs::rename(&part_path, &dest).await.is_ok()
                    {
                        #[cfg(target_os = "ios")]
                        if !is_auto_sync
                            && target_dir
                                .as_deref()
                                .map(|s| s == "__DOWNLOADS__" || s.eq_ignore_ascii_case("Downloads"))
                                .unwrap_or(false)
                        {
                            let (_, used_fallback) =
                                crate::p2p::resolve_os_downloads_dir_with_flag(&dl_state.app_handle);
                            if used_fallback {
                                crate::p2p::ios_offer_icloud_downloads_export(
                                    &dl_state.app_handle,
                                    &dest,
                                );
                            }
                        }
                        let saved_str = clean_display_path(&dest);
                        if is_auto_sync {
                            if auto_apply {
                                dl_state
                                    .p2p_state
                                    .suppress_outbound_sync(Duration::from_millis(3000));
                                let _ = write_files_clipboard_internal(
                                    &dl_state.app_handle,
                                    std::slice::from_ref(&dest),
                                );
                                dl_state
                                    .p2p_state
                                    .suppress_outbound_sync(Duration::from_millis(3000));
                            }
                            dl_state.p2p_state.update_live_clipboard(LiveClipboardState {
                                kind: "files".to_string(),
                                source_device: format!("{} (跨网)", sender_name),
                                sync_state: "received".to_string(),
                                summary: safe_name.clone(),
                                text_preview: None,
                                html_content: None,
                                image_base64: None,
                                file_names: vec![safe_name],
                                file_paths: vec![saved_str],
                                size_bytes: full_data.len() as u64,
                                updated_at: now_str,
                            });
                        } else {
                            dl_state.p2p_state.push_or_merge_file_history(
                                batch_id,
                                "incoming",
                                &format!("{} (跨网)", sender_name),
                                &safe_name,
                                saved_str,
                                full_data.len() as u64,
                            );
                        }
                    } else {
                        let _ = tokio::fs::remove_file(&part_path).await;
                        send_rp(0, false, Some("Write file failed".to_string()), None).await;
                        return;
                    }
                }

                let elapsed = started.elapsed().as_secs_f64().max(0.05);
                emit_in(
                    full_data.len() as u64,
                    100.0,
                    (full_data.len() as f64 / elapsed) as u64,
                    "completed",
                );
                send_rp(full_data.len() as u64, true, None, fallback_notice).await;
                log_info(
                    "transfer",
                    format!(
                        "Received '{}' via E2EE HTTPS relay ({} bytes, {:.2}s)",
                        file_name,
                        full_data.len(),
                        elapsed
                    ),
                );
            });
        }

        // ===== v0.25.0 1MB PIPELINE CHUNKED STREAMING RECEIVER (Items #7 & #8) =====
        RoomEnvelope::RelayStreamProgress {
            transfer_id,
            target_sender_id,
            responder_id,
            confirmed_bytes,
            total_bytes,
            have_pieces,
            done,
            error,
            notice,
        } => {
            if target_sender_id != my_id {
                return;
            }
            if let Some(tx) = state.stream_waiters.read().get(&transfer_id) {
                let _ = tx.send(StreamProgressSignal {
                    responder_id,
                    confirmed_bytes,
                    total_bytes,
                    have_pieces,
                    done,
                    error,
                    notice,
                });
            }
        }

        RoomEnvelope::RelayStreamStart {
            transfer_id,
            target_id,
            sender_id,
            sender_name,
            kind,
            file_name,
            total_bytes,
            total_pieces,
            sha256,
            is_auto_sync,
            batch_id,
            target_dir,
            rel_path,
        } => {
            if sender_id == my_id {
                return;
            }
            if let Some(ref tid) = target_id {
                if tid != &my_id {
                    return;
                }
            }
            if !state.p2p_state.is_sender_allowed(&sender_id, &sender_name) {
                let rej = RoomEnvelope::RelayStreamProgress {
                    transfer_id,
                    target_sender_id: sender_id,
                    responder_id: my_id.clone(),
                    confirmed_bytes: 0,
                    total_bytes,
                    have_pieces: Vec::new(),
                    done: false,
                    error: Some("对方未勾选本设备，已拒绝接收".to_string()),
                    notice: None,
                };
                if let Ok(pkt) = encrypt_envelope(cipher_key, &rej) {
                    let _ = client.publish(topic, QoS::AtMostOnce, false, pkt).await;
                }
                return;
            }

            state.cancelled_ids.write().retain(|id| id != &transfer_id);

            let stream_arc = if let Some(existing) = state.stream_receives.read().get(&transfer_id).cloned() {
                existing
            } else {
                // Scan any previously persisted 1MB pipeline pieces on disk for instant breakpoint resume!
                let piece_dir = resume_cache_dir(state).join(format!("pipe_{}", transfer_id));
                let _ = std::fs::create_dir_all(&piece_dir);
                let mut completed = HashMap::new();
                for idx in 0..total_pieces {
                    let p = piece_dir.join(format!("{}.bin", idx));
                    if let Ok(meta) = std::fs::metadata(&p) {
                        if meta.len() > 0 {
                            completed.insert(idx, meta.len());
                        }
                    }
                }
                let arc = Arc::new(IncomingPipelineStream {
                    transfer_id: transfer_id.clone(),
                    sender_id: sender_id.clone(),
                    sender_name,
                    kind,
                    file_name: file_name.clone(),
                    total_bytes,
                    total_pieces,
                    expected_sha256: sha256,
                    is_auto_sync,
                    batch_id,
                    target_dir,
                    rel_path,
                    started_at: Instant::now(),
                    completed_pieces: RwLock::new(completed),
                    in_flight_pieces: RwLock::new(HashSet::new()),
                    in_progress_bytes: RwLock::new(HashMap::new()),
                    finalized: std::sync::atomic::AtomicBool::new(false),
                });
                state
                    .stream_receives
                    .write()
                    .insert(transfer_id.clone(), arc.clone());
                let (ctrl_tx, _) = watch::channel(TransferControl::Running);
                state
                    .active_controls
                    .write()
                    .insert(transfer_id.clone(), ctrl_tx);
                arc
            };

            let confirmed = stream_arc.confirmed_bytes();
            let have_pieces = stream_arc.have_pieces_vec();
            let ack_env = RoomEnvelope::RelayStreamProgress {
                transfer_id: transfer_id.clone(),
                target_sender_id: sender_id,
                responder_id: my_id.clone(),
                confirmed_bytes: confirmed,
                total_bytes,
                have_pieces,
                done: false,
                error: None,
                notice: None,
            };
            if let Ok(pkt) = encrypt_envelope(cipher_key, &ack_env) {
                let _ = client.publish(topic, QoS::AtMostOnce, false, pkt).await;
            }
            if !is_auto_sync {
                let pct = if total_bytes > 0 {
                    (confirmed as f32 / total_bytes as f32 * 99.5).min(99.5)
                } else {
                    0.0
                };
                let _ = state.app_handle.emit(
                    "p2p://progress",
                    TransferProgressPayload {
                        transfer_id,
                        file_name,
                        direction: "incoming".to_string(),
                        transferred_bytes: confirmed,
                        total_bytes,
                        percent: pct,
                        speed_bps: 0,
                        status: "transferring".to_string(),
                    },
                );
            }
        }

        RoomEnvelope::RelayPieceOffer {
            transfer_id,
            target_id,
            sender_id,
            piece_index,
            total_pieces: _,
            piece_bytes,
            piece_sha256,
            download_url,
        } => {
            if sender_id == my_id {
                return;
            }
            if let Some(ref tid) = target_id {
                if tid != &my_id {
                    return;
                }
            }
            let Some(stream_arc) = state.stream_receives.read().get(&transfer_id).cloned() else {
                return;
            };
            if stream_arc.completed_pieces.read().contains_key(&piece_index) {
                return;
            }
            {
                let mut inflight = stream_arc.in_flight_pieces.write();
                if inflight.contains(&piece_index) {
                    return;
                }
                inflight.insert(piece_index);
            }

            let dl_state = state.clone();
            let dl_client = client.clone();
            let dl_topic = topic.to_string();
            let dl_key = *cipher_key;
            let responder_id = my_id.clone();

            tauri::async_runtime::spawn(async move {
                use futures_util::StreamExt;
                struct PieceInFlightGuard(Arc<IncomingPipelineStream>, u32);
                impl Drop for PieceInFlightGuard {
                    fn drop(&mut self) {
                        self.0.in_flight_pieces.write().remove(&self.1);
                        self.0.in_progress_bytes.write().remove(&self.1);
                    }
                }
                let _pguard = PieceInFlightGuard(stream_arc.clone(), piece_index);

                let http = shared_relay_http_client();
                let mut enc_buf: Vec<u8> = Vec::with_capacity(piece_bytes as usize + 64);
                let mut last_sync = Instant::now();
                let mut ok = false;

                for attempt in 0..4 {
                    if dl_state.cancelled_ids.read().contains(&transfer_id) {
                        return;
                    }
                    enc_buf.clear();
                    match http.get(&download_url).send().await {
                        Ok(resp) if resp.status().is_success() => {
                            let mut body = resp.bytes_stream();
                            let mut broken = false;
                            while let Some(item) =
                                tokio::time::timeout(Duration::from_secs(14), body.next())
                                    .await
                                    .ok()
                                    .flatten()
                            {
                                if dl_state.cancelled_ids.read().contains(&transfer_id) {
                                    return;
                                }
                                match item {
                                    Ok(b) => {
                                        enc_buf.extend_from_slice(&b);
                                        let approx_plain = (enc_buf.len() as u64).min(piece_bytes);
                                        stream_arc
                                            .in_progress_bytes
                                            .write()
                                            .insert(piece_index, approx_plain);
                                        if last_sync.elapsed() >= Duration::from_millis(160) {
                                            last_sync = Instant::now();
                                            let confirmed = stream_arc.confirmed_bytes();
                                            let elapsed = stream_arc.started_at.elapsed().as_secs_f64().max(0.05);
                                            let spd = (confirmed as f64 / elapsed) as u64;
                                            let pct = if stream_arc.total_bytes > 0 {
                                                (confirmed as f32 / stream_arc.total_bytes as f32 * 99.5).min(99.5)
                                            } else {
                                                0.0
                                            };
                                            if !stream_arc.is_auto_sync {
                                                let _ = dl_state.app_handle.emit(
                                                    "p2p://progress",
                                                    TransferProgressPayload {
                                                        transfer_id: transfer_id.clone(),
                                                        file_name: stream_arc.file_name.clone(),
                                                        direction: "incoming".to_string(),
                                                        transferred_bytes: confirmed,
                                                        total_bytes: stream_arc.total_bytes,
                                                        percent: pct,
                                                        speed_bps: spd,
                                                        status: "transferring".to_string(),
                                                    },
                                                );
                                            }
                                            let prog_env = RoomEnvelope::RelayStreamProgress {
                                                transfer_id: transfer_id.clone(),
                                                target_sender_id: stream_arc.sender_id.clone(),
                                                responder_id: responder_id.clone(),
                                                confirmed_bytes: confirmed,
                                                total_bytes: stream_arc.total_bytes,
                                                have_pieces: Vec::new(),
                                                done: false,
                                                error: None,
                                                notice: None,
                                            };
                                            if let Ok(pkt) = encrypt_envelope(&dl_key, &prog_env) {
                                                let _ = dl_client.publish(&dl_topic, QoS::AtMostOnce, false, pkt).await;
                                            }
                                        }
                                    }
                                    Err(_) => {
                                        broken = true;
                                        break;
                                    }
                                }
                            }
                            if !broken && !enc_buf.is_empty() {
                                ok = true;
                                break;
                            }
                        }
                        _ => {}
                    }
                    tokio::time::sleep(Duration::from_millis(350 * (attempt + 1) as u64)).await;
                }

                if !ok {
                    return;
                }

                let plain_piece = match decrypt_raw_bytes(&dl_key, &enc_buf) {
                    Ok((MAGIC_RELAY_BLOB, p)) => p,
                    _ => return,
                };
                if !piece_sha256.is_empty()
                    && !sha256_hex(&plain_piece).eq_ignore_ascii_case(&piece_sha256)
                {
                    return;
                }

                let piece_dir = resume_cache_dir(&dl_state).join(format!("pipe_{}", transfer_id));
                let _ = tokio::fs::create_dir_all(&piece_dir).await;
                let piece_path = piece_dir.join(format!("{}.bin", piece_index));
                if tokio::fs::write(&piece_path, &plain_piece).await.is_err() {
                    return;
                }

                stream_arc.in_progress_bytes.write().remove(&piece_index);
                stream_arc
                    .completed_pieces
                    .write()
                    .insert(piece_index, plain_piece.len() as u64);

                let confirmed = stream_arc.confirmed_bytes();
                let done_count = stream_arc.completed_pieces.read().len();
                let all_done = done_count >= stream_arc.total_pieces as usize;

                if !all_done {
                    let elapsed = stream_arc.started_at.elapsed().as_secs_f64().max(0.05);
                    let spd = (confirmed as f64 / elapsed) as u64;
                    let pct = if stream_arc.total_bytes > 0 {
                        (confirmed as f32 / stream_arc.total_bytes as f32 * 99.5).min(99.5)
                    } else {
                        0.0
                    };
                    if !stream_arc.is_auto_sync {
                        let _ = dl_state.app_handle.emit(
                            "p2p://progress",
                            TransferProgressPayload {
                                transfer_id: transfer_id.clone(),
                                file_name: stream_arc.file_name.clone(),
                                direction: "incoming".to_string(),
                                transferred_bytes: confirmed,
                                total_bytes: stream_arc.total_bytes,
                                percent: pct,
                                speed_bps: spd,
                                status: "transferring".to_string(),
                            },
                        );
                    }
                    let prog_env = RoomEnvelope::RelayStreamProgress {
                        transfer_id: transfer_id.clone(),
                        target_sender_id: stream_arc.sender_id.clone(),
                        responder_id: responder_id.clone(),
                        confirmed_bytes: confirmed,
                        total_bytes: stream_arc.total_bytes,
                        have_pieces: Vec::new(),
                        done: false,
                        error: None,
                        notice: None,
                    };
                    if let Ok(pkt) = encrypt_envelope(&dl_key, &prog_env) {
                        let _ = dl_client.publish(&dl_topic, QoS::AtMostOnce, false, pkt).await;
                    }
                    return;
                }

                // All pieces written & verified! Atomically assemble final file ONCE!
                if stream_arc
                    .finalized
                    .compare_exchange(
                        false,
                        true,
                        std::sync::atomic::Ordering::SeqCst,
                        std::sync::atomic::Ordering::SeqCst,
                    )
                    .is_err()
                {
                    return;
                }

                let mut full_data = Vec::with_capacity(stream_arc.total_bytes as usize);
                for idx in 0..stream_arc.total_pieces {
                    let p = piece_dir.join(format!("{}.bin", idx));
                    if let Ok(bytes) = tokio::fs::read(&p).await {
                        full_data.extend_from_slice(&bytes);
                    } else {
                        return;
                    }
                }
                if !stream_arc.expected_sha256.is_empty()
                    && !sha256_hex(&full_data).eq_ignore_ascii_case(&stream_arc.expected_sha256)
                {
                    let _ = tokio::fs::remove_dir_all(&piece_dir).await;
                    let err_env = RoomEnvelope::RelayStreamProgress {
                        transfer_id: transfer_id.clone(),
                        target_sender_id: stream_arc.sender_id.clone(),
                        responder_id,
                        confirmed_bytes: 0,
                        total_bytes: stream_arc.total_bytes,
                        have_pieces: Vec::new(),
                        done: false,
                        error: Some("SHA-256 校验失败".to_string()),
                        notice: None,
                    };
                    if let Ok(pkt) = encrypt_envelope(&dl_key, &err_env) {
                        let _ = dl_client.publish(&dl_topic, QoS::AtMostOnce, false, pkt).await;
                    }
                    return;
                }

                let _ = tokio::fs::remove_dir_all(&piece_dir).await;
                dl_state.stream_receives.write().remove(&transfer_id);
                dl_state.active_controls.write().remove(&transfer_id);

                let (auto_apply, save_dir) = {
                    let p = dl_state.p2p_state.profile.read();
                    (p.auto_apply_clipboard, p.save_dir.clone())
                };
                let now_str = Local::now().format("%H:%M:%S").to_string();
                let mut fallback_notice: Option<String> = None;

                if stream_arc.kind == "image" {
                    let data_url = format!("data:image/png;base64,{}", BASE64.encode(&full_data));
                    if auto_apply {
                        dl_state.p2p_state.suppress_outbound_sync(Duration::from_millis(2800));
                        let _ = write_image_clipboard_internal(&dl_state.app_handle, &data_url);
                        dl_state.p2p_state.suppress_outbound_sync(Duration::from_millis(2800));
                    }
                    dl_state.p2p_state.update_live_clipboard(LiveClipboardState {
                        kind: "image".to_string(),
                        source_device: format!("{} (跨网)", stream_arc.sender_name),
                        sync_state: "received".to_string(),
                        summary: "Image".to_string(),
                        text_preview: None,
                        html_content: None,
                        image_base64: Some(data_url.clone()),
                        file_names: Vec::new(),
                        file_paths: Vec::new(),
                        size_bytes: full_data.len() as u64,
                        updated_at: now_str.clone(),
                    });
                    if !stream_arc.is_auto_sync {
                        dl_state.p2p_state.push_history_pub(TransferRecord {
                            id: transfer_id.clone(),
                            timestamp: now_str,
                            direction: "incoming".to_string(),
                            peer_name: format!("{} (跨网)", stream_arc.sender_name),
                            kind: "image".to_string(),
                            summary: "Image".to_string(),
                            text_content: None,
                            image_base64: Some(data_url),
                            file_path: None,
                            file_paths: Vec::new(),
                            batch_id: None,
                            size_bytes: full_data.len() as u64,
                        });
                    }
                } else {
                    let (dir, dir_notice) = resolve_incoming_dest_dir_with_notice(
                        &dl_state.app_handle,
                        &save_dir,
                        stream_arc.target_dir.as_deref(),
                    )
                    .await;
                    fallback_notice = dir_notice;
                    let safe_name = sanitize_filename_pub(&stream_arc.file_name);
                    let (dest, compat_notice) = build_cross_os_dest_path(
                        &dir,
                        &safe_name,
                        stream_arc.rel_path.as_deref(),
                    );
                    if let Some(cn) = compat_notice {
                        let _ = dl_state.app_handle.emit("p2p://notice", cn.clone());
                        fallback_notice = Some(match fallback_notice {
                            Some(prev) => format!("{}；{}", prev, cn),
                            None => cn,
                        });
                    }
                    let is_downloads = stream_arc
                        .target_dir
                        .as_deref()
                        .map(|s| s == "__DOWNLOADS__" || s.eq_ignore_ascii_case("Downloads"))
                        .unwrap_or(false);
                    let written_ok = crate::p2p::write_file_with_ios_bookmark_support(
                        &dl_state.app_handle,
                        &dest,
                        &full_data,
                        is_downloads,
                    )
                    .await;
                    if !written_ok {
                        let err_env = RoomEnvelope::RelayStreamProgress {
                            transfer_id: transfer_id.clone(),
                            target_sender_id: stream_arc.sender_id.clone(),
                            responder_id,
                            confirmed_bytes: 0,
                            total_bytes: stream_arc.total_bytes,
                            have_pieces: Vec::new(),
                            done: false,
                            error: Some("Write file failed".to_string()),
                            notice: None,
                        };
                        if let Ok(pkt) = encrypt_envelope(&dl_key, &err_env) {
                            let _ = dl_client.publish(&dl_topic, QoS::AtMostOnce, false, pkt).await;
                        }
                        return;
                    }
                    let saved_str = clean_display_path(&dest);
                    if stream_arc.is_auto_sync {
                        if auto_apply {
                            dl_state.p2p_state.suppress_outbound_sync(Duration::from_millis(3000));
                            let _ = write_files_clipboard_internal(
                                &dl_state.app_handle,
                                std::slice::from_ref(&dest),
                            );
                            dl_state.p2p_state.suppress_outbound_sync(Duration::from_millis(3000));
                        }
                        dl_state.p2p_state.update_live_clipboard(LiveClipboardState {
                            kind: "files".to_string(),
                            source_device: format!("{} (跨网)", stream_arc.sender_name),
                            sync_state: "received".to_string(),
                            summary: safe_name.clone(),
                            text_preview: None,
                            html_content: None,
                            image_base64: None,
                            file_names: vec![safe_name],
                            file_paths: vec![saved_str],
                            size_bytes: full_data.len() as u64,
                            updated_at: now_str,
                        });
                    } else {
                        dl_state.p2p_state.push_or_merge_file_history(
                            stream_arc.batch_id.clone(),
                            "incoming",
                            &format!("{} (跨网)", stream_arc.sender_name),
                            &safe_name,
                            saved_str,
                            full_data.len() as u64,
                        );
                    }
                }

                let elapsed = stream_arc.started_at.elapsed().as_secs_f64().max(0.05);
                let final_spd = (full_data.len() as f64 / elapsed) as u64;
                if !stream_arc.is_auto_sync {
                    let _ = dl_state.app_handle.emit(
                        "p2p://progress",
                        TransferProgressPayload {
                            transfer_id: transfer_id.clone(),
                            file_name: stream_arc.file_name.clone(),
                            direction: "incoming".to_string(),
                            transferred_bytes: full_data.len() as u64,
                            total_bytes: full_data.len() as u64,
                            percent: 100.0,
                            speed_bps: final_spd,
                            status: "completed".to_string(),
                        },
                    );
                }
                let done_env = RoomEnvelope::RelayStreamProgress {
                    transfer_id: transfer_id.clone(),
                    target_sender_id: stream_arc.sender_id.clone(),
                    responder_id,
                    confirmed_bytes: full_data.len() as u64,
                    total_bytes: full_data.len() as u64,
                    have_pieces: Vec::new(),
                    done: true,
                    error: None,
                    notice: fallback_notice,
                };
                if let Ok(pkt) = encrypt_envelope(&dl_key, &done_env) {
                    let _ = dl_client.publish(&dl_topic, QoS::AtMostOnce, false, pkt).await;
                }
            });
        }
    }
}

#[tauri::command]
pub fn cloud_get_status(cloud: tauri::State<'_, Arc<CloudRoomState>>) -> CloudRoomStatus {
    cloud.get_status()
}

#[tauri::command]
pub fn cloud_ping_presence(cloud: tauri::State<'_, Arc<CloudRoomState>>) {
    cloud.broadcast_presence_now();
}

/// Force full room reconnect + presence refresh (exact same behavior as Switch Passphrase in Settings! Item #7)
#[tauri::command]
pub async fn cloud_reconnect_room(
    cloud: tauri::State<'_, Arc<CloudRoomState>>,
) -> Result<CloudRoomStatus, String> {
    let saved = cloud.settings_state.get();
    let pass = saved.saved_room_passphrase.trim().to_string();
    if pass.len() >= 4 {
        let ep = saved.relay_endpoint.clone();
        let st = cloud.inner().join_room(pass, Some(ep)).await?;
        // Wait briefly for peers to reply to fresh presence broadcast
        tokio::time::sleep(Duration::from_millis(900)).await;
        cloud.broadcast_presence_now();
        Ok(cloud.get_status())
    } else {
        cloud.broadcast_presence_now();
        Ok(cloud.get_status())
    }
}

#[tauri::command]
pub async fn cloud_join_room(
    cloud: tauri::State<'_, Arc<CloudRoomState>>,
    passphrase: String,
    relay_endpoint: Option<String>,
) -> Result<CloudRoomStatus, String> {
    cloud.inner().join_room(passphrase, relay_endpoint).await
}

#[tauri::command]
pub async fn cloud_leave_room(
    cloud: tauri::State<'_, Arc<CloudRoomState>>,
) -> Result<CloudRoomStatus, String> {
    cloud.inner().leave_room().await;
    Ok(cloud.get_status())
}

#[tauri::command]
pub async fn cloud_send_clipboard(
    cloud: tauri::State<'_, Arc<CloudRoomState>>,
    kind: String,
    text: Option<String>,
    image_base64: Option<String>,
    target_id: Option<String>,
    target_label: String,
) -> Result<(), String> {
    cloud
        .send_clipboard_unified(
            &kind,
            text,
            None,
            image_base64,
            target_id,
            target_label,
            false,
        )
        .await
}

#[tauri::command]
pub async fn cloud_send_file(
    cloud: tauri::State<'_, Arc<CloudRoomState>>,
    file_path: String,
    rel_path: Option<String>,
    target_id: Option<String>,
    target_label: String,
    batch_id: Option<String>,
    target_dir: Option<String>,
) -> Result<(), String> {
    cloud
        .send_file_internal_with_rel(
            file_path,
            rel_path,
            target_id,
            target_label,
            false,
            batch_id,
            target_dir,
        )
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_aes256_gcm_envelope_and_binary_chunk_roundtrip() {
        let (topic, key) = derive_topic_and_key("strilen-8866");
        assert!(topic.starts_with("cineecatch/v2/room/"));
        let env = RoomEnvelope::ClipboardText {
            transfer_id: "t1".into(),
            target_id: None,
            sender_id: "s1".into(),
            sender_name: "PC".into(),
            text: "妙捕跨网加密测试 123".into(),
            html: Some("<b>妙捕</b>".into()),
            is_auto_sync: true,
        };
        let enc = encrypt_envelope(&key, &env).unwrap();
        let (magic, plain) = decrypt_raw_bytes(&key, &enc).unwrap();
        assert_eq!(magic, MAGIC_JSON_FRAME);
        let dec: RoomEnvelope = serde_json::from_slice(&plain).unwrap();
        match dec {
            RoomEnvelope::ClipboardText {
                text,
                html,
                is_auto_sync,
                ..
            } => {
                assert_eq!(text, "妙捕跨网加密测试 123");
                assert_eq!(html.as_deref(), Some("<b>妙捕</b>"));
                assert!(is_auto_sync);
            }
            _ => panic!("unexpected variant"),
        }

        let u1 = uuid::Uuid::new_v4();
        let u2 = uuid::Uuid::new_v4();
        let bin = encrypt_binary_chunk(&key, &u1, &u2, 7, b"hello-binary").unwrap();
        let (bmagic, bplain) = decrypt_raw_bytes(&key, &bin).unwrap();
        assert_eq!(bmagic, MAGIC_BIN_CHUNK);
        assert_eq!(&bplain[36..], b"hello-binary");

        // Verify MAGIC_RELAY_BLOB (0xCE) roundtrip for E2EE HTTPS Relay!
        let sample = vec![0x42u8; 64 * 1024];
        let enc_blob = encrypt_raw_bytes(MAGIC_RELAY_BLOB, &key, &sample).unwrap();
        let (rmagic, rplain) = decrypt_raw_bytes(&key, &enc_blob).unwrap();
        assert_eq!(rmagic, MAGIC_RELAY_BLOB);
        assert_eq!(rplain, sample);
    }
}
