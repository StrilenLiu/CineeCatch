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
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{mpsc, watch, Semaphore};

// v0.27.0 Core Transfer & Real-Time Presence Engine:
// - 100% non-blocking rumqttc eventloop (zero publish/subscribe self-deadlock) + same-cluster MQTTS<->WSS failover
// - Real-time online (color) / offline (gray) persistent room friend-list roster with 6s heartbeat & 24s watchdog
// - Adaptive EWMA fastest-host relay engine (5s connect / 22s piece timeout + 60s penalty on dead/429 hosts)
// - True 1MB (512KB for <=2MB files) 3-worker concurrent pipeline send-while-receive streaming
// - Zero-reupload self-healing re-offer + receiver-confirmed Single-Source-of-Truth 1:1 progress sync (0% -> 100%)
const CHUNK_RAW_BYTES: usize = 32 * 1024;
const PIPELINE_PIECE_BYTES: usize = 1024 * 1024; // 1 MB standard pipeline piece
const PIPELINE_SMALL_PIECE_BYTES: usize = 512 * 1024; // 512 KB for files <= 2 MB so streaming starts immediately
const PIPELINE_UPLOAD_CONCURRENCY: usize = 3;
const PIPELINE_DOWNLOAD_CONCURRENCY: usize = 4;
const HEARTBEAT_INTERVAL_SECS: u64 = 6;
const PEER_OFFLINE_THRESHOLD_SECS: u64 = 24;
const WATCHDOG_INTERVAL_SECS: u64 = 3;
const INIT_WINDOW_CHUNKS: usize = 8;
const MIN_WINDOW_CHUNKS: usize = 2;
const MAX_WINDOW_CHUNKS: usize = 24;
const MAGIC_JSON_FRAME: u8 = 0xCC;
const MAGIC_BIN_CHUNK: u8 = 0xCB;
const MAGIC_RELAY_BLOB: u8 = 0xCE;

const RELAY_HOST_COUNT: usize = 4;

fn cloud_default_true() -> bool {
    true
}

fn epoch_secs_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Adaptive EWMA latency + penalty scoring across our 4 E2EE temporary blob hosts:
/// 0: tmpfiles.org, 1: litterbox.catbox.moe, 2: temp.sh, 3: 0x0.st
/// Automatically locks onto the fastest healthy host(s) from the user's network and skips
/// blocked/throttled hosts for 60–180s instead of stalling every 3rd piece!
struct RelayHostStats {
    ewma_ms: [AtomicU64; RELAY_HOST_COUNT],
    penalty_until_secs: [AtomicU64; RELAY_HOST_COUNT],
    fail_streak: [AtomicU32; RELAY_HOST_COUNT],
}

impl RelayHostStats {
    fn new() -> Self {
        Self {
            ewma_ms: [
                AtomicU64::new(800),
                AtomicU64::new(1100),
                AtomicU64::new(1300),
                AtomicU64::new(1900),
            ],
            penalty_until_secs: [
                AtomicU64::new(0),
                AtomicU64::new(0),
                AtomicU64::new(0),
                AtomicU64::new(0),
            ],
            fail_streak: [
                AtomicU32::new(0),
                AtomicU32::new(0),
                AtomicU32::new(0),
                AtomicU32::new(0),
            ],
        }
    }

    fn record_success(&self, host_idx: usize, elapsed_ms: u64) {
        if host_idx >= RELAY_HOST_COUNT {
            return;
        }
        let clamped = elapsed_ms.clamp(50, 30_000);
        let prev = self.ewma_ms[host_idx].load(Ordering::Relaxed);
        let next = (prev * 3 + clamped) / 4;
        self.ewma_ms[host_idx].store(next, Ordering::Relaxed);
        self.fail_streak[host_idx].store(0, Ordering::Relaxed);
        self.penalty_until_secs[host_idx].store(0, Ordering::Relaxed);
    }

    fn record_failure(&self, host_idx: usize, rate_limited: bool) {
        if host_idx >= RELAY_HOST_COUNT {
            return;
        }
        let streak = self.fail_streak[host_idx].fetch_add(1, Ordering::Relaxed) + 1;
        let base_penalty = if rate_limited { 90u64 } else { 60u64 };
        let penalty_secs = (base_penalty * (streak.min(3) as u64)).min(180);
        self.penalty_until_secs[host_idx].store(epoch_secs_now() + penalty_secs, Ordering::Relaxed);
        // Slightly bump EWMA so recovered hosts re-enter gently
        let prev = self.ewma_ms[host_idx].load(Ordering::Relaxed);
        self.ewma_ms[host_idx].store((prev + 1200).min(15_000), Ordering::Relaxed);
    }

    fn ranked_hosts(&self, worker_idx: usize, avoid_host: Option<usize>) -> Vec<usize> {
        let now = epoch_secs_now();
        let mut healthy: Vec<(usize, u64)> = Vec::with_capacity(RELAY_HOST_COUNT);
        let mut penalized: Vec<(usize, u64)> = Vec::with_capacity(RELAY_HOST_COUNT);

        for idx in 0..RELAY_HOST_COUNT {
            let pen_until = self.penalty_until_secs[idx].load(Ordering::Relaxed);
            let lat = self.ewma_ms[idx].load(Ordering::Relaxed);
            if Some(idx) == avoid_host {
                penalized.push((idx, pen_until.max(now + 10)));
            } else if now >= pen_until {
                healthy.push((idx, lat));
            } else {
                penalized.push((idx, pen_until));
            }
        }

        healthy.sort_by_key(|&(_, lat)| lat);
        penalized.sort_by_key(|&(_, until)| until);

        // Spread parallel workers ONLY across fast healthy hosts (within 2.2x of fastest host)
        // so concurrent uploads maximize aggregate bandwidth without hitting slow/blocked hosts!
        if healthy.len() >= 2 {
            let fastest = healthy[0].1.max(100);
            let fast_tier_len = healthy
                .iter()
                .take_while(|&&(_, lat)| lat <= fastest * 22 / 10)
                .count()
                .max(1);
            if fast_tier_len >= 2 {
                let rot = worker_idx % fast_tier_len;
                healthy[..fast_tier_len].rotate_left(rot);
            }
        }

        let mut order: Vec<usize> = healthy.into_iter().map(|(i, _)| i).collect();
        order.extend(penalized.into_iter().map(|(i, _)| i));
        order
    }
}

fn relay_host_stats() -> &'static RelayHostStats {
    static STATS: std::sync::OnceLock<RelayHostStats> = std::sync::OnceLock::new();
    STATS.get_or_init(RelayHostStats::new)
}

fn host_name(idx: usize) -> &'static str {
    match idx {
        0 => "tmpfiles",
        1 => "litterbox",
        2 => "temp.sh",
        _ => "0x0.st",
    }
}

/// Dynamic piece sizing: 512 KB for files <= 2 MB (instant streaming start),
/// 1 MB for all larger files (high-throughput pipeline).
pub(crate) fn compute_pipeline_piece_size(total_bytes: u64) -> usize {
    if total_bytes <= 2 * 1024 * 1024 {
        PIPELINE_SMALL_PIECE_BYTES
    } else {
        PIPELINE_PIECE_BYTES
    }
}

/// Same-cluster MQTT transport failover:
/// `mqtts://broker.emqx.io:8883` <-> `wss://broker.emqx.io:8084/mqtt` (same EMQX cluster & topics!)
/// `mqtts://broker.hivemq.com:8883` <-> `wss://broker.hivemq.com:8084/mqtt` (same HiveMQ cluster & topics!)
pub(crate) fn alternate_same_cluster_endpoint(endpoint: &str) -> Option<String> {
    let ep = endpoint.trim();
    if ep.contains("broker.emqx.io") {
        if ep.starts_with("wss://") {
            Some("mqtts://broker.emqx.io:8883".to_string())
        } else {
            Some("wss://broker.emqx.io:8084/mqtt".to_string())
        }
    } else if ep.contains("broker.hivemq.com") {
        if ep.starts_with("wss://") {
            Some("mqtts://broker.hivemq.com:8883".to_string())
        } else {
            Some("wss://broker.hivemq.com:8084/mqtt".to_string())
        }
    } else {
        None
    }
}

/// Non-blocking fire-and-forget MQTT publish helper — NEVER awaited inside `eventloop.poll()`!
fn spawn_publish(client: AsyncClient, topic: String, payload: Vec<u8>) {
    tauri::async_runtime::spawn(async move {
        let _ = client.publish(topic, QoS::AtMostOnce, false, payload).await;
    });
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudPeer {
    pub device_id: String,
    pub device_name: String,
    pub os: String,
    pub last_seen_secs: u64,
    #[serde(default = "cloud_default_true")]
    pub peer_checked_me: bool,
    #[serde(default = "cloud_default_true")]
    pub online: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedRoomPeer {
    device_id: String,
    device_name: String,
    os: String,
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
    pub online: bool,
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
    /// Kept ONLY for backward-compatible reception from legacy pre-v0.25 peers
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
    /// Kept ONLY for backward-compatible reception from legacy pre-v0.25 peers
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
    /// 1MB Pipeline Chunked Streaming: session header announcing piece count & metadata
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
    /// 1MB Pipeline Chunked Streaming: per-piece encrypted download offer (fired immediately as each piece uploads!)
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
    /// 1MB Pipeline Chunked Streaming: receiver-confirmed bytes, speed & piece bitmap (SINGLE SOURCE OF TRUTH!)
    #[serde(rename = "relay_stream_progress")]
    RelayStreamProgress {
        transfer_id: String,
        target_sender_id: String,
        #[serde(default)]
        responder_id: String,
        confirmed_bytes: u64,
        total_bytes: u64,
        #[serde(default)]
        speed_bps: u64,
        #[serde(default)]
        have_pieces: Vec<u32>,
        #[serde(default)]
        failed_piece: Option<u32>,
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
    speed_bps: u64,
    have_pieces: Vec<u32>,
    failed_piece: Option<u32>,
    done: bool,
    error: Option<String>,
    notice: Option<String>,
}

#[derive(Debug, Clone)]
struct OfferedPieceRecord {
    download_url: String,
    piece_sha256: String,
    piece_bytes: u64,
    host_idx: usize,
    last_offered_at: Instant,
    reoffer_count: u32,
    reupload_count: u32,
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
    dl_semaphore: Arc<Semaphore>,
    last_progress_emit: parking_lot::Mutex<Instant>,
    finalized: AtomicBool,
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

    /// Emit strictly synchronized progress locally AND to sender via non-blocking MQTT publish.
    /// Globally throttled per stream (120ms) unless `force == true`.
    fn emit_synced_progress(
        &self,
        state: &Arc<CloudRoomState>,
        client: &AsyncClient,
        topic: &str,
        cipher_key: &[u8; 32],
        responder_id: &str,
        force: bool,
        failed_piece: Option<u32>,
    ) {
        if !force {
            let mut guard = self.last_progress_emit.lock();
            if guard.elapsed() < Duration::from_millis(120) {
                return;
            }
            *guard = Instant::now();
        } else {
            *self.last_progress_emit.lock() = Instant::now();
        }

        let confirmed = self.confirmed_bytes();
        let elapsed = self.started_at.elapsed().as_secs_f64().max(0.05);
        let spd = (confirmed as f64 / elapsed) as u64;
        let pct = if self.total_bytes > 0 {
            ((confirmed as f64 / self.total_bytes as f64) * 99.5).min(99.5) as f32
        } else {
            0.0
        };

        if !self.is_auto_sync {
            let _ = state.app_handle.emit(
                "p2p://progress",
                TransferProgressPayload {
                    transfer_id: self.transfer_id.clone(),
                    file_name: self.file_name.clone(),
                    direction: "incoming".to_string(),
                    transferred_bytes: confirmed,
                    total_bytes: self.total_bytes,
                    percent: pct,
                    speed_bps: spd,
                    status: "transferring".to_string(),
                },
            );
        }

        let prog_env = RoomEnvelope::RelayStreamProgress {
            transfer_id: self.transfer_id.clone(),
            target_sender_id: self.sender_id.clone(),
            responder_id: responder_id.to_string(),
            confirmed_bytes: confirmed,
            total_bytes: self.total_bytes,
            speed_bps: spd,
            have_pieces: self.have_pieces_vec(),
            failed_piece,
            done: false,
            error: None,
            notice: None,
        };
        if let Ok(pkt) = encrypt_envelope(cipher_key, &prog_env) {
            spawn_publish(client.clone(), topic.to_string(), pkt);
        }
    }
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
    last_status_push: Instant,
}

enum LegacyMqttTask {
    BinChunk {
        plain: Vec<u8>,
        client: AsyncClient,
        topic: String,
        cipher_key: [u8; 32],
    },
    Envelope {
        env: RoomEnvelope,
        client: AsyncClient,
        topic: String,
        cipher_key: [u8; 32],
    },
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
    stream_waiters: RwLock<HashMap<String, mpsc::UnboundedSender<StreamProgressSignal>>>,
    stream_receives: RwLock<HashMap<String, Arc<IncomingPipelineStream>>>,
    completed_streams: RwLock<HashMap<String, (u64, Option<String>, Instant)>>,
    in_flight_relays: RwLock<HashSet<String>>,
    lan_route_cache: RwLock<HashMap<String, (String, u16, Instant)>>,
    cancelled_ids: RwLock<Vec<String>>,
    app_handle: AppHandle,
    p2p_state: Arc<P2pState>,
    settings_state: Arc<SettingsState>,
}

/// Fast pooled HTTP client dedicated to 1MB pipeline piece uploads & downloads:
/// - 5s connect timeout (dead/blocked hosts fail fast instead of stalling 12-180s!)
/// - 22s per-piece total timeout (plenty for 1MB even on slow links, never hangs forever!)
/// - Pool of 12 persistent HTTP/2 & TLS keep-alive connections per host
fn shared_pipeline_http_client() -> &'static reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(22))
            .connect_timeout(Duration::from_secs(5))
            .tcp_keepalive(Some(Duration::from_secs(15)))
            .pool_max_idle_per_host(12)
            .user_agent(concat!("CineeCatch/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

/// Pooled HTTP client for legacy full-file reception from pre-v0.25 peers
fn shared_legacy_relay_http_client() -> &'static reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(120))
            .connect_timeout(Duration::from_secs(8))
            .tcp_keepalive(Some(Duration::from_secs(15)))
            .pool_max_idle_per_host(8)
            .user_agent(concat!("CineeCatch/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

async fn wait_until_stopped(ctrl_rx: &mut watch::Receiver<TransferControl>) {
    loop {
        if *ctrl_rx.borrow() == TransferControl::Stopped {
            return;
        }
        if ctrl_rx.changed().await.is_err() {
            return;
        }
    }
}

/// Upload one encrypted 1MB (or 512KB) pipeline piece using adaptive fastest-host ranking.
/// Returns `Ok((download_url, host_idx))` so the caller can penalize `host_idx` if the receiver
/// later reports a download failure from that URL!
async fn upload_pipeline_piece_https(
    enc_piece: &[u8],
    worker_idx: usize,
    avoid_host: Option<usize>,
    mut ctrl_rx: watch::Receiver<TransferControl>,
) -> Result<(String, usize), String> {
    let client = shared_pipeline_http_client();
    let stats = relay_host_stats();
    let order = stats.ranked_hosts(worker_idx, avoid_host);
    let mut errors = Vec::new();

    for host_idx in order {
        if *ctrl_rx.borrow() == TransferControl::Stopped {
            return Err("传输已停止".to_string());
        }

        let started = Instant::now();
        let part = reqwest::multipart::Part::bytes(enc_piece.to_vec())
            .file_name("piece.ccenc")
            .mime_str("application/octet-stream")
            .map_err(|e| e.to_string())?;

        let req_fut = match host_idx {
            0 => {
                let form = reqwest::multipart::Form::new().part("file", part);
                client
                    .post("https://tmpfiles.org/api/v1/upload")
                    .multipart(form)
                    .send()
            }
            1 => {
                let form = reqwest::multipart::Form::new()
                    .text("reqtype", "fileupload")
                    .text("time", "1h")
                    .part("fileToUpload", part);
                client
                    .post("https://litterbox.catbox.moe/resources/internals/api.php")
                    .multipart(form)
                    .send()
            }
            2 => {
                let form = reqwest::multipart::Form::new().part("file", part);
                client.post("https://temp.sh/upload").multipart(form).send()
            }
            _ => {
                let form = reqwest::multipart::Form::new().part("file", part);
                client.post("https://0x0.st").multipart(form).send()
            }
        };

        let send_res = tokio::select! {
            _ = wait_until_stopped(&mut ctrl_rx) => {
                return Err("传输已停止".to_string());
            }
            res = req_fut => res,
        };

        match send_res {
            Ok(resp) if resp.status().is_success() => {
                let parsed_url: Option<String> = match host_idx {
                    0 => resp
                        .json::<serde_json::Value>()
                        .await
                        .ok()
                        .and_then(|v| {
                            v.get("data")
                                .and_then(|d| d.get("url"))
                                .and_then(|u| u.as_str())
                                .map(|s| s.to_string())
                        })
                        .map(|raw_url| {
                            if raw_url.contains("tmpfiles.org/dl/") {
                                raw_url.replace("http://", "https://")
                            } else {
                                raw_url
                                    .replace("http://tmpfiles.org/", "https://tmpfiles.org/dl/")
                                    .replace("https://tmpfiles.org/", "https://tmpfiles.org/dl/")
                            }
                        }),
                    2 => resp.text().await.ok().and_then(|txt| {
                        let t = txt.trim();
                        if t.starts_with("https://") || t.starts_with("http://") {
                            Some(t.replace("http://", "https://"))
                        } else {
                            None
                        }
                    }),
                    _ => resp.text().await.ok().and_then(|txt| {
                        let t = txt.trim();
                        if t.starts_with("https://") {
                            Some(t.to_string())
                        } else {
                            None
                        }
                    }),
                };

                if let Some(dl_url) = parsed_url {
                    stats.record_success(host_idx, started.elapsed().as_millis() as u64);
                    return Ok((dl_url, host_idx));
                }
                stats.record_failure(host_idx, false);
                errors.push(format!("{}: invalid response", host_name(host_idx)));
            }
            Ok(resp) => {
                let code = resp.status().as_u16();
                stats.record_failure(host_idx, code == 429);
                errors.push(format!("{}: HTTP {}", host_name(host_idx), code));
            }
            Err(e) => {
                if *ctrl_rx.borrow() == TransferControl::Stopped {
                    return Err("传输已停止".to_string());
                }
                stats.record_failure(host_idx, false);
                errors.push(format!("{}: {}", host_name(host_idx), e));
            }
        }
    }

    Err(errors.join(" | "))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

/// Deterministic BitTorrent-style transfer fingerprint UUID so retries & reconnects
/// resume the exact same piece-bitmap on disk instead of starting from 0%!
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

fn known_peers_store_path(app_handle: &AppHandle) -> PathBuf {
    let dir = app_handle
        .path()
        .app_config_dir()
        .or_else(|_| app_handle.path().app_data_dir())
        .unwrap_or_else(|_| std::env::temp_dir().join("cineecatch_cfg"));
    let _ = std::fs::create_dir_all(&dir);
    dir.join("known_room_peers.json")
}

fn load_known_peers_for_topic(app_handle: &AppHandle, topic: &str) -> Vec<SavedRoomPeer> {
    let path = known_peers_store_path(app_handle);
    let map: HashMap<String, Vec<SavedRoomPeer>> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    map.get(topic).cloned().unwrap_or_default()
}

fn save_known_peers_for_topic(app_handle: &AppHandle, topic: &str, list: Vec<SavedRoomPeer>) {
    let path = known_peers_store_path(app_handle);
    let mut map: HashMap<String, Vec<SavedRoomPeer>> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    map.insert(topic.to_string(), list);
    if let Ok(json) = serde_json::to_string_pretty(&map) {
        let _ = std::fs::write(&path, json);
    }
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

fn build_mqtt_client_and_loop(
    device_id: &str,
    endpoint: &str,
) -> (AsyncClient, rumqttc::EventLoop) {
    let (host, port, is_wss) = parse_relay_endpoint(endpoint);
    let dev_prefix: String = device_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(8)
        .collect();
    let rand_suffix = &uuid::Uuid::new_v4().to_string()[..6];
    let client_id = format!("cc-{}-{}", dev_prefix, rand_suffix);

    let mut mqttoptions = MqttOptions::new(client_id, host, port);
    // 20s keepalive keeps home/mobile NAT pinholes alive AND detects half-open broken sockets fast!
    mqttoptions.set_keep_alive(Duration::from_secs(20));
    mqttoptions.set_clean_session(true);
    mqttoptions.set_inflight(64);
    mqttoptions.set_max_packet_size(512 * 1024, 512 * 1024);
    mqttoptions.set_transport(build_rustls_transport(is_wss));

    AsyncClient::new(mqttoptions, 512)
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
            stream_waiters: RwLock::new(HashMap::new()),
            stream_receives: RwLock::new(HashMap::new()),
            completed_streams: RwLock::new(HashMap::new()),
            in_flight_relays: RwLock::new(HashSet::new()),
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

    fn current_session_tuple(&self) -> Option<(AsyncClient, String, [u8; 32])> {
        self.session
            .read()
            .as_ref()
            .map(|s| (s.client.clone(), s.topic.clone(), s.cipher_key))
    }

    fn build_presence_envelope(&self, reply_needed: bool) -> RoomEnvelope {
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
        RoomEnvelope::Presence {
            sender_id: my_id,
            sender_name: my_name,
            os: my_os,
            reply_needed,
            local_ip: if my_ip.is_empty() || my_ip == "127.0.0.1" {
                None
            } else {
                Some(my_ip)
            },
            local_ips: list_all_lan_ipv4s(),
            http_port: Some(my_port),
            blocked_peers: self.p2p_state.get_blocked_peers_vec(),
        }
    }

    fn persist_current_room_peers(&self) {
        let topic = match self.session.read().as_ref() {
            Some(s) => s.topic.clone(),
            None => return,
        };
        let list: Vec<SavedRoomPeer> = self
            .peers
            .read()
            .values()
            .map(|p| SavedRoomPeer {
                device_id: p.device_id.clone(),
                device_name: p.device_name.clone(),
                os: p.os.clone(),
            })
            .collect();
        let app = self.app_handle.clone();
        tauri::async_runtime::spawn_blocking(move || {
            save_known_peers_for_topic(&app, &topic, list);
        });
    }

    /// Touch a peer's liveness on ANY incoming decrypted packet so active transfers
    /// keep devices vibrantly online and revive offline peers immediately!
    fn touch_peer_online(&self, peer_id: &str) {
        if peer_id.is_empty() {
            return;
        }
        let flipped_online = {
            let mut peers = self.peers.write();
            if let Some(entry) = peers.get_mut(peer_id) {
                let was_offline = !entry.online;
                entry.last_seen = Instant::now();
                entry.online = true;
                was_offline
            } else {
                false
            }
        };
        if flipped_online {
            self.emit_status();
        }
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
            if c.len() > 60 {
                c.remove(0);
            }
        }
        self.ack_waiters.write().remove(transfer_id);
        self.stream_waiters.write().remove(transfer_id);
        self.stream_receives.write().remove(transfer_id);
        let had_sender = if let Some(tx) = self.active_controls.write().remove(transfer_id) {
            let _ = tx.send(TransferControl::Stopped);
            true
        } else {
            false
        };

        if let Some((client, topic, key)) = self.current_session_tuple() {
            let my_id = self.p2p_state.profile.read().device_id.clone();
            if let Ok(pkt) = encrypt_envelope(
                &key,
                &RoomEnvelope::ChunkCancel {
                    transfer_id: transfer_id.to_string(),
                    sender_id: my_id,
                },
            ) {
                spawn_publish(client, topic, pkt);
            }
        }
        had_sender
    }

    pub fn get_status(&self) -> CloudRoomStatus {
        let now = Instant::now();
        let peers_map = self.peers.read();
        let mut peers: Vec<CloudPeer> = peers_map
            .values()
            .map(|p| CloudPeer {
                device_id: p.device_id.clone(),
                device_name: p.device_name.clone(),
                os: p.os.clone(),
                last_seen_secs: now.duration_since(p.last_seen).as_secs(),
                peer_checked_me: !self.p2p_state.is_blocked_by_peer(&p.blocked_peers),
                online: p.online,
            })
            .collect();
        // Sort ONLINE peers first (color), OFFLINE peers after (gray), alphabetically within each group
        peers.sort_by(|a, b| {
            b.online
                .cmp(&a.online)
                .then_with(|| a.device_name.to_lowercase().cmp(&b.device_name.to_lowercase()))
        });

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

    pub fn remove_known_peer(&self, device_id: &str) -> CloudRoomStatus {
        self.peers.write().remove(device_id);
        self.lan_route_cache.write().remove(device_id);
        self.persist_current_room_peers();
        let st = self.get_status();
        let _ = self.app_handle.emit("cloud://status", &st);
        st
    }

    pub fn broadcast_presence_now(&self) {
        self.broadcast_presence_with_reply(true);
    }

    fn broadcast_presence_with_reply(&self, reply_needed: bool) {
        let Some((client, topic, cipher_key)) = self.current_session_tuple() else {
            return;
        };
        let env = self.build_presence_envelope(reply_needed);
        if let Ok(pkt) = encrypt_envelope(&cipher_key, &env) {
            spawn_publish(client, topic, pkt);
        }
    }

    /// Best-effort synchronous Leave notification when desktop app quits so remote friends
    /// immediately turn this device gray Offline (<200ms)!
    pub fn send_leave_sync(&self) {
        let Some((client, topic, cipher_key)) = self.current_session_tuple() else {
            return;
        };
        let my_id = self.p2p_state.profile.read().device_id.clone();
        if let Ok(pkt) = encrypt_envelope(&cipher_key, &RoomEnvelope::Leave { sender_id: my_id }) {
            let _ = client.try_publish(&topic, QoS::AtMostOnce, false, pkt);
            std::thread::sleep(Duration::from_millis(160));
        }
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

        let endpoint = endpoint_override
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| self.settings_state.get().relay_endpoint);

        let (topic, cipher_key) = derive_topic_and_key(&trimmed);

        // Pre-load known devices for this passphrase room as Offline (gray) until their live heartbeat arrives!
        {
            let my_id = self.p2p_state.profile.read().device_id.clone();
            let saved_peers = load_known_peers_for_topic(&self.app_handle, &topic);
            let stale_instant = Instant::now()
                .checked_sub(Duration::from_secs(60))
                .unwrap_or_else(Instant::now);
            let mut peers_map = self.peers.write();
            peers_map.clear();
            for sp in saved_peers {
                if sp.device_id == my_id {
                    continue;
                }
                peers_map.insert(
                    sp.device_id.clone(),
                    CloudPeerEntry {
                        device_id: sp.device_id,
                        device_name: sp.device_name,
                        os: sp.os,
                        local_ip: None,
                        local_ips: Vec::new(),
                        http_port: None,
                        last_seen: stale_instant,
                        blocked_peers: HashSet::new(),
                        online: false,
                    },
                );
            }
        }

        *self.relay_endpoint.write() = endpoint.clone();
        *self.room_code.write() = trimmed.clone();
        *self.connecting.write() = true;
        *self.connected.write() = false;
        *self.last_error.write() = None;
        self.settings_state
            .set_room_passphrase(&trimmed, Some(&endpoint));
        self.emit_status();

        let my_device_id = self.p2p_state.profile.read().device_id.clone();
        let (initial_client, initial_eventloop) =
            build_mqtt_client_and_loop(&my_device_id, &endpoint);
        let (stop_tx, stop_rx) = watch::channel(false);

        *self.session.write() = Some(ActiveSession {
            client: initial_client.clone(),
            topic: topic.clone(),
            cipher_key,
            stop_tx: stop_tx.clone(),
        });

        // Dedicated serialized worker for legacy 32KB MQTT chunk assemblies so `eventloop.poll()` NEVER blocks!
        let (legacy_tx, mut legacy_rx) = mpsc::unbounded_channel::<LegacyMqttTask>();
        let legacy_state = self.clone();
        let mut legacy_stop = stop_rx.clone();
        tauri::async_runtime::spawn(async move {
            let mut assemblies: HashMap<String, IncomingAssembly> = HashMap::new();
            loop {
                tokio::select! {
                    _ = legacy_stop.changed() => break,
                    maybe_task = legacy_rx.recv() => {
                        let Some(task) = maybe_task else { break };
                        match task {
                            LegacyMqttTask::BinChunk { plain, client, topic, cipher_key } => {
                                handle_binary_chunk(&legacy_state, &client, &topic, &cipher_key, &plain, &mut assemblies).await;
                            }
                            LegacyMqttTask::Envelope { env, client, topic, cipher_key } => {
                                handle_legacy_chunk_envelope(&legacy_state, &client, &topic, &cipher_key, env, &mut assemblies).await;
                            }
                        }
                        assemblies.retain(|_, a| a.started_at.elapsed() < Duration::from_secs(600));
                    }
                }
            }
        });

        // 1. Live 6s Presence Heartbeat Task (reads latest session client dynamically across failovers!)
        let hb_state = self.clone();
        let mut hb_stop = stop_rx.clone();
        tauri::async_runtime::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(HEARTBEAT_INTERVAL_SECS));
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let mut tick_count: u64 = 0;
            loop {
                tokio::select! {
                    _ = hb_stop.changed() => break,
                    _ = ticker.tick() => {
                        if !*hb_state.connected.read() {
                            continue;
                        }
                        tick_count += 1;
                        // Routine heartbeats set reply_needed=false to avoid N^2 reply storms;
                        // every ~36s (6th tick) request replies once to self-heal missed peer presence!
                        let ask_reply = tick_count == 1 || tick_count % 6 == 0;
                        hb_state.broadcast_presence_with_reply(ask_reply);
                    }
                }
            }
        });

        // 2. Real-Time 3s Online/Offline Watchdog Task (dims offline peers to gray automatically!)
        let wd_state = self.clone();
        let mut wd_stop = stop_rx.clone();
        tauri::async_runtime::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(WATCHDOG_INTERVAL_SECS));
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    _ = wd_stop.changed() => break,
                    _ = ticker.tick() => {
                        let now = Instant::now();
                        let mut any_went_offline = false;
                        {
                            let mut peers = wd_state.peers.write();
                            for entry in peers.values_mut() {
                                if entry.online
                                    && now.duration_since(entry.last_seen)
                                        > Duration::from_secs(PEER_OFFLINE_THRESHOLD_SECS)
                                {
                                    entry.online = false;
                                    any_went_offline = true;
                                    log_info(
                                        "presence",
                                        format!("Peer '{}' timed out -> offline (gray)", entry.device_name),
                                    );
                                }
                            }
                        }
                        // Clean up stale completed-stream ACK cache (>60s)
                        wd_state
                            .completed_streams
                            .write()
                            .retain(|_, (_, _, ts)| ts.elapsed() < Duration::from_secs(60));
                        if any_went_offline {
                            wd_state.emit_status();
                        }
                    }
                }
            }
        });

        // 3. 100% NON-BLOCKING MQTT Eventloop Task with Same-Cluster MQTTS <-> WSS Failover!
        let loop_state = self.clone();
        let loop_topic = topic;
        let loop_stop_tx = stop_tx;
        let mut loop_stop_rx = stop_rx;
        tauri::async_runtime::spawn(async move {
            let mut active_endpoint = endpoint;
            let mut current_client = initial_client;
            let mut eventloop = initial_eventloop;
            let mut consecutive_errors: u32 = 0;

            loop {
                tokio::select! {
                    _ = loop_stop_rx.changed() => break,
                    ev = eventloop.poll() => {
                        match ev {
                            Ok(Event::Incoming(Incoming::ConnAck(_))) => {
                                consecutive_errors = 0;
                                *loop_state.connecting.write() = false;
                                *loop_state.connected.write() = true;
                                *loop_state.last_error.write() = None;
                                *loop_state.relay_endpoint.write() = active_endpoint.clone();
                                log_info(
                                    "cloud_room",
                                    format!("MQTT connected to {} (non-blocking loop)", active_endpoint),
                                );

                                // Spawn subscribe + initial presence broadcast OUTSIDE eventloop.poll()!
                                let sub_client = current_client.clone();
                                let sub_topic = loop_topic.clone();
                                let presence_pkt = encrypt_envelope(
                                    &cipher_key,
                                    &loop_state.build_presence_envelope(true),
                                )
                                .ok();
                                tauri::async_runtime::spawn(async move {
                                    let _ = sub_client.subscribe(&sub_topic, QoS::AtMostOnce).await;
                                    if let Some(pkt) = presence_pkt {
                                        let _ = sub_client.publish(&sub_topic, QoS::AtMostOnce, false, pkt).await;
                                    }
                                });
                                loop_state.emit_status();
                            }
                            Ok(Event::Incoming(Incoming::Publish(p))) => {
                                if let Ok((magic, plain)) = decrypt_raw_bytes(&cipher_key, &p.payload) {
                                    if magic == MAGIC_BIN_CHUNK {
                                        let _ = legacy_tx.send(LegacyMqttTask::BinChunk {
                                            plain,
                                            client: current_client.clone(),
                                            topic: loop_topic.clone(),
                                            cipher_key,
                                        });
                                    } else if let Ok(env) = serde_json::from_slice::<RoomEnvelope>(&plain) {
                                        dispatch_decrypted_envelope_nonblocking(
                                            &loop_state,
                                            &current_client,
                                            &loop_topic,
                                            &cipher_key,
                                            env,
                                            &legacy_tx,
                                        );
                                    }
                                }
                            }
                            Ok(_) => {}
                            Err(err) => {
                                consecutive_errors += 1;
                                log_warn(
                                    "cloud_room",
                                    format!(
                                        "MQTT link error #{} on {}: {}",
                                        consecutive_errors, active_endpoint, err
                                    ),
                                );
                                *loop_state.connected.write() = false;
                                *loop_state.connecting.write() = true;
                                *loop_state.last_error.write() = Some(format!("Reconnecting: {}", err));
                                loop_state.emit_status();

                                // After 3 consecutive failures, failover to same-cluster alternate transport (MQTTS <-> WSS)!
                                if consecutive_errors >= 3 {
                                    if let Some(alt) = alternate_same_cluster_endpoint(&active_endpoint) {
                                        log_warn(
                                            "cloud_room",
                                            format!(
                                                "Same-cluster MQTT failover: {} -> {}",
                                                active_endpoint, alt
                                            ),
                                        );
                                        active_endpoint = alt;
                                        let dev_id = loop_state.p2p_state.profile.read().device_id.clone();
                                        let (next_client, next_loop) =
                                            build_mqtt_client_and_loop(&dev_id, &active_endpoint);
                                        current_client = next_client.clone();
                                        eventloop = next_loop;
                                        consecutive_errors = 0;
                                        *loop_state.session.write() = Some(ActiveSession {
                                            client: next_client,
                                            topic: loop_topic.clone(),
                                            cipher_key,
                                            stop_tx: loop_stop_tx.clone(),
                                        });
                                    }
                                }

                                let backoff_ms = (800 * (consecutive_errors.clamp(1, 5) as u64)).min(4000);
                                tokio::select! {
                                    _ = loop_stop_rx.changed() => break,
                                    _ = tokio::time::sleep(Duration::from_millis(backoff_ms)) => {}
                                }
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
        let (client, topic, cipher_key) = self
            .current_session_tuple()
            .ok_or_else(|| "请先在设置中连接跨网加密口令房间".to_string())?;
        if !*self.connected.read() {
            return Err("跨网加密通道正在重连，请稍候再试".to_string());
        }

        let (my_id, my_name) = {
            let prof = self.p2p_state.profile.read();
            (prof.device_id.clone(), prof.device_name.clone())
        };
        let transfer_id = uuid::Uuid::new_v4().to_string();
        let size_bytes = (text.len() + html.as_ref().map(|h| h.len()).unwrap_or(0)) as u64;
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
                                        if let Ok(v) = resp.json::<serde_json::Value>().await {
                                            if v.get("device_id").and_then(|x| x.as_str())
                                                == Some(expected_tid.as_str())
                                            {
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
                            format!(
                                "Verified LAN upgrade to {} failed ({}), switching to 1MB E2EE pipeline",
                                name, lan_err
                            ),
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
        let (_, topic, cipher_key) = self
            .current_session_tuple()
            .ok_or_else(|| "请先在设置中连接跨网加密口令房间".to_string())?;
        if !*self.connected.read() {
            return Err("跨网加密通道正在重连，请稍候再试".to_string());
        }

        let total_bytes = raw_bytes.len() as u64;
        if total_bytes > 100 * 1024 * 1024 {
            return Err("跨网加密通道单次建议传输 100MB 以内文件".to_string());
        }

        let payload_sha256 = sha256_hex(&raw_bytes);

        let (my_id, my_name) = {
            let prof = self.p2p_state.profile.read();
            (prof.device_id.clone(), prof.device_name.clone())
        };
        let sender_uuid =
            uuid::Uuid::parse_str(&my_id).unwrap_or_else(|_| uuid::Uuid::new_v4());
        let transfer_uuid = deterministic_transfer_uuid(
            &my_id,
            target_id.as_deref(),
            &file_name,
            total_bytes,
            &payload_sha256,
        );
        let transfer_id = transfer_uuid.to_string();

        let (ctrl_tx, mut ctrl_rx) = watch::channel(TransferControl::Running);
        self.active_controls
            .write()
            .insert(transfer_id.clone(), ctrl_tx);

        let started = Instant::now();
        let high_water_pct_x100 = AtomicU32::new(0);
        let high_water_bytes = AtomicU64::new(0);

        let emit_prog = |transferred: u64, pct: f32, speed: u64, status: &str| {
            if !is_auto_sync {
                let (mono_bytes, mono_pct) = if status == "cancelled" || status == "error" {
                    (transferred, pct)
                } else {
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

        // Start strictly at 0.0% — receiver-confirmed bytes drive BOTH progress bars 1:1 from 0% -> 100%!
        emit_prog(0, 0.0, 0, "transferring");

        let has_online_peers =
            self.peers.read().values().any(|p| p.online) || target_id.is_some();

        // =========================================================================
        // PRIMARY ENGINE: 1MB CONCURRENT PIPELINE SEND-WHILE-RECEIVE STREAMING
        // (NO legacy 0%->50% / 50%->100% single-blob lane! Pure true pipeline!)
        // =========================================================================
        if has_online_peers && total_bytes > CHUNK_RAW_BYTES as u64 {
            let piece_size = compute_pipeline_piece_size(total_bytes);
            let total_pieces = raw_bytes.len().div_ceil(piece_size).max(1) as u32;
            log_info(
                "transfer",
                format!(
                    "Starting 1MB Pipeline E2EE stream '{}' ({} bytes, {} pieces of {} KB, id={})",
                    file_name,
                    total_bytes,
                    total_pieces,
                    piece_size / 1024,
                    &transfer_id[..8]
                ),
            );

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
            let start_stream_pkt = encrypt_envelope(&cipher_key, &stream_start)?;

            // Publish RelayStreamStart and wait up to 6s (5 retries) for receiver's fast handshake (~60ms normally)
            if let Some((c, t, _)) = self.current_session_tuple() {
                spawn_publish(c, t, start_stream_pkt.clone());
            }

            let mut receiver_ready = false;
            let mut confirmed_pieces: HashSet<u32> = HashSet::new();
            let mut pipeline_done = false;
            let mut pipeline_err: Option<String> = None;
            let mut pipeline_notice: Option<String> = None;

            for hs_try in 0..6 {
                if *ctrl_rx.borrow() == TransferControl::Stopped {
                    self.stream_waiters.write().remove(&transfer_id);
                    self.active_controls.write().remove(&transfer_id);
                    emit_prog(0, 0.0, 0, "cancelled");
                    return Err("传输已停止".to_string());
                }
                match tokio::time::timeout(Duration::from_millis(1000), srx.recv()).await {
                    Ok(Some(sp)) => {
                        if let Some(ref exp_tid) = target_id {
                            if !sp.responder_id.is_empty() && sp.responder_id != *exp_tid {
                                continue;
                            }
                        }
                        receiver_ready = true;
                        if let Some(n) = sp.notice {
                            pipeline_notice = Some(n);
                        }
                        if let Some(err) = sp.error {
                            pipeline_err = Some(err);
                            break;
                        }
                        for p in sp.have_pieces {
                            confirmed_pieces.insert(p);
                        }
                        if sp.done {
                            pipeline_done = true;
                            emit_prog(
                                total_bytes,
                                100.0,
                                (total_bytes as f64 / started.elapsed().as_secs_f64().max(0.05))
                                    as u64,
                                "completed",
                            );
                            break;
                        }
                        if sp.confirmed_bytes > 0 && total_bytes > 0 {
                            let pct = ((sp.confirmed_bytes as f64 / total_bytes as f64) * 99.5)
                                .min(99.5) as f32;
                            emit_prog(sp.confirmed_bytes, pct, sp.speed_bps, "transferring");
                        }
                        break;
                    }
                    _ => {
                        if hs_try < 5 {
                            if let Some((c, t, _)) = self.current_session_tuple() {
                                spawn_publish(c, t, start_stream_pkt.clone());
                            }
                        }
                    }
                }
            }

            if !receiver_ready {
                self.stream_waiters.write().remove(&transfer_id);
                self.active_controls.write().remove(&transfer_id);
                emit_prog(0, 0.0, 0, "error");
                return Err("目标设备无响应或已离线，请确认对方在线且已勾选本设备".to_string());
            }

            if let Some(ref err_s) = pipeline_err {
                self.stream_waiters.write().remove(&transfer_id);
                self.active_controls.write().remove(&transfer_id);
                emit_prog(0, 0.0, 0, "error");
                return Err(err_s.clone());
            }

            if !pipeline_done {
                // Concurrent 3-worker pipeline upload queue (supports dynamic piece re-upload on receiver error!)
                // Tuple: (piece_index, optional avoid_host_idx)
                let (offer_queue_tx, offer_queue_rx) =
                    mpsc::unbounded_channel::<(u32, Option<usize>)>();
                let offer_queue_rx = Arc::new(tokio::sync::Mutex::new(offer_queue_rx));
                let (up_err_tx, mut up_err_rx) = mpsc::unbounded_channel::<String>();
                let offered_pieces: Arc<RwLock<HashMap<u32, OfferedPieceRecord>>> =
                    Arc::new(RwLock::new(HashMap::new()));
                let uploaded_count = Arc::new(AtomicU32::new(confirmed_pieces.len() as u32));

                for idx in 0..total_pieces {
                    if !confirmed_pieces.contains(&idx) {
                        let _ = offer_queue_tx.send((idx, None));
                    }
                }

                let raw_arc = Arc::new(raw_bytes.clone());
                let mut worker_handles = Vec::with_capacity(PIPELINE_UPLOAD_CONCURRENCY);
                let live_client = self.current_session_tuple().map(|(c, _, _)| c);

                for worker_idx in 0..PIPELINE_UPLOAD_CONCURRENCY {
                    let q_rx = offer_queue_rx.clone();
                    let raw_ref = raw_arc.clone();
                    let mut w_ctrl = ctrl_rx.clone();
                    let w_client = live_client.clone();
                    let w_topic = topic.clone();
                    let w_key = cipher_key;
                    let w_tid = transfer_id.clone();
                    let w_target = target_id.clone();
                    let w_my_id = my_id.clone();
                    let w_err_tx = up_err_tx.clone();
                    let w_offered = offered_pieces.clone();
                    let w_uploaded = uploaded_count.clone();

                    worker_handles.push(tauri::async_runtime::spawn(async move {
                        if worker_idx > 0 {
                            tokio::time::sleep(Duration::from_millis(120 * worker_idx as u64))
                                .await;
                        }
                        loop {
                            let job = {
                                let mut guard = q_rx.lock().await;
                                guard.recv().await
                            };
                            let Some((pidx, avoid_host)) = job else { break };

                            // Honor Pause / Stop before uploading each 1MB piece!
                            loop {
                                let ctrl_now = *w_ctrl.borrow();
                                match ctrl_now {
                                    TransferControl::Running => break,
                                    TransferControl::Stopped => return,
                                    TransferControl::Paused => {
                                        if w_ctrl.changed().await.is_err() {
                                            return;
                                        }
                                    }
                                }
                            }

                            let start_off = (pidx as usize) * piece_size;
                            let end_off = ((pidx as usize + 1) * piece_size).min(raw_ref.len());
                            let slice = &raw_ref[start_off..end_off];
                            let piece_sha = sha256_hex(slice);
                            let Ok(enc_piece) =
                                encrypt_raw_bytes(MAGIC_RELAY_BLOB, &w_key, slice)
                            else {
                                let _ = w_err_tx.send("分片加密失败".to_string());
                                return;
                            };

                            // Up to 3 adaptive attempts across fastest healthy hosts
                            let mut uploaded: Option<(String, usize)> = None;
                            let mut last_err = String::new();
                            for retry in 0..3 {
                                if *w_ctrl.borrow() == TransferControl::Stopped {
                                    return;
                                }
                                match upload_pipeline_piece_https(
                                    &enc_piece,
                                    worker_idx + retry,
                                    avoid_host,
                                    w_ctrl.clone(),
                                )
                                .await
                                {
                                    Ok(pair) => {
                                        uploaded = Some(pair);
                                        break;
                                    }
                                    Err(e) => {
                                        last_err = e;
                                        if last_err.contains("停止") {
                                            return;
                                        }
                                        tokio::time::sleep(Duration::from_millis(
                                            300 * (retry + 1) as u64,
                                        ))
                                        .await;
                                    }
                                }
                            }

                            match uploaded {
                                Some((dl_url, used_host)) => {
                                    {
                                        let mut map = w_offered.write();
                                        let prev_reup =
                                            map.get(&pidx).map(|r| r.reupload_count).unwrap_or(0);
                                        map.insert(
                                            pidx,
                                            OfferedPieceRecord {
                                                download_url: dl_url.clone(),
                                                piece_sha256: piece_sha.clone(),
                                                piece_bytes: slice.len() as u64,
                                                host_idx: used_host,
                                                last_offered_at: Instant::now(),
                                                reoffer_count: 0,
                                                reupload_count: prev_reup,
                                            },
                                        );
                                    }
                                    w_uploaded.fetch_add(1, Ordering::Relaxed);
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
                                    if let (Some(c), Ok(pkt)) =
                                        (w_client.as_ref(), encrypt_envelope(&w_key, &offer))
                                    {
                                        spawn_publish(c.clone(), w_topic.clone(), pkt);
                                    }
                                }
                                None => {
                                    if !last_err.is_empty() {
                                        let _ = w_err_tx.send(last_err);
                                    }
                                    return;
                                }
                            }
                        }
                    }));
                }
                drop(up_err_tx);

                // Main Pipeline Coordination Loop (FIXED: guarded `if up_err_open` eliminates 100% CPU spin-loop!)
                let mut up_err_open = true;
                let mut idle_ticks = 0u32;

                while idle_ticks < 35 {
                    loop {
                        let ctrl_now = *ctrl_rx.borrow();
                        match ctrl_now {
                            TransferControl::Running => break,
                            TransferControl::Stopped => {
                                drop(offer_queue_tx);
                                for h in &worker_handles {
                                    h.abort();
                                }
                                self.stream_waiters.write().remove(&transfer_id);
                                self.active_controls.write().remove(&transfer_id);
                                emit_prog(0, 0.0, 0, "cancelled");
                                return Err("传输已停止".to_string());
                            }
                            TransferControl::Paused => {
                                emit_prog(
                                    high_water_bytes.load(Ordering::Relaxed),
                                    high_water_pct_x100.load(Ordering::Relaxed) as f32 / 100.0,
                                    0,
                                    "paused",
                                );
                                if ctrl_rx.changed().await.is_err() {
                                    drop(offer_queue_tx);
                                    for h in &worker_handles {
                                        h.abort();
                                    }
                                    self.stream_waiters.write().remove(&transfer_id);
                                    self.active_controls.write().remove(&transfer_id);
                                    return Err("传输已停止".to_string());
                                }
                            }
                        }
                    }

                    tokio::select! {
                        _ = ctrl_rx.changed() => continue,
                        maybe_err = up_err_rx.recv(), if up_err_open => {
                            match maybe_err {
                                Some(err_s) => {
                                    pipeline_err = Some(err_s);
                                    break;
                                }
                                None => {
                                    // All worker senders dropped cleanly — disable this branch so select! NEVER spins!
                                    up_err_open = false;
                                }
                            }
                        }
                        sig = tokio::time::timeout(Duration::from_millis(2000), srx.recv()) => {
                            match sig {
                                Ok(Some(sp)) => {
                                    if let Some(ref exp_tid) = target_id {
                                        if !sp.responder_id.is_empty() && sp.responder_id != *exp_tid {
                                            continue;
                                        }
                                    }
                                    idle_ticks = 0;
                                    for p in sp.have_pieces {
                                        confirmed_pieces.insert(p);
                                    }
                                    if let Some(n) = sp.notice {
                                        pipeline_notice = Some(n);
                                    }
                                    if let Some(err) = sp.error {
                                        pipeline_err = Some(err);
                                        break;
                                    }

                                    // Self-healing piece re-upload if receiver reported a download error on a single piece!
                                    if let Some(bad_pidx) = sp.failed_piece {
                                        if !confirmed_pieces.contains(&bad_pidx) {
                                            let mut avoid_h: Option<usize> = None;
                                            let mut can_reupload = false;
                                            if let Some(rec) = offered_pieces.write().get_mut(&bad_pidx) {
                                                if rec.reupload_count < 2 {
                                                    rec.reupload_count += 1;
                                                    rec.last_offered_at = Instant::now();
                                                    avoid_h = Some(rec.host_idx);
                                                    relay_host_stats().record_failure(rec.host_idx, false);
                                                    can_reupload = true;
                                                }
                                            }
                                            if can_reupload {
                                                log_warn(
                                                    "transfer",
                                                    format!(
                                                        "Receiver requested heal for piece #{}, re-uploading via alternate host",
                                                        bad_pidx
                                                    ),
                                                );
                                                let _ = offer_queue_tx.send((bad_pidx, avoid_h));
                                            }
                                        }
                                    }

                                    let elapsed = started.elapsed().as_secs_f64().max(0.05);
                                    if sp.done {
                                        pipeline_done = true;
                                        emit_prog(
                                            total_bytes,
                                            100.0,
                                            (total_bytes as f64 / elapsed) as u64,
                                            "completed",
                                        );
                                        break;
                                    } else {
                                        // SINGLE SOURCE OF TRUTH: exact receiver-confirmed bytes, pct & speed!
                                        let pct = if total_bytes > 0 {
                                            ((sp.confirmed_bytes as f64 / total_bytes as f64) * 99.5)
                                                .min(99.5) as f32
                                        } else {
                                            0.0
                                        };
                                        let spd = if sp.speed_bps > 0 {
                                            sp.speed_bps
                                        } else {
                                            (sp.confirmed_bytes as f64 / elapsed) as u64
                                        };
                                        emit_prog(
                                            sp.confirmed_bytes.min(total_bytes),
                                            pct,
                                            spd,
                                            "transferring",
                                        );
                                    }
                                }
                                _ => {
                                    idle_ticks += 1;
                                    // Zero-reupload QoS-0 drop recovery: re-publish RelayPieceOffer for any unconfirmed piece!
                                    let mut to_reoffer: Vec<(u32, String, String, u64)> = Vec::new();
                                    let mut to_reupload: Vec<(u32, Option<usize>)> = Vec::new();
                                    {
                                        let mut map = offered_pieces.write();
                                        for (&pidx, rec) in map.iter_mut() {
                                            if confirmed_pieces.contains(&pidx) {
                                                continue;
                                            }
                                            if rec.last_offered_at.elapsed() >= Duration::from_millis(3500) {
                                                rec.last_offered_at = Instant::now();
                                                if rec.reoffer_count < 3 {
                                                    rec.reoffer_count += 1;
                                                    if to_reoffer.len() < 4 {
                                                        to_reoffer.push((
                                                            pidx,
                                                            rec.download_url.clone(),
                                                            rec.piece_sha256.clone(),
                                                            rec.piece_bytes,
                                                        ));
                                                    }
                                                } else if rec.reupload_count < 2 {
                                                    rec.reupload_count += 1;
                                                    rec.reoffer_count = 0;
                                                    relay_host_stats().record_failure(rec.host_idx, false);
                                                    to_reupload.push((pidx, Some(rec.host_idx)));
                                                }
                                            }
                                        }
                                    }

                                    if let Some((c, t, _)) = self.current_session_tuple() {
                                        for (pidx, dl_url, psha, pbytes) in to_reoffer {
                                            let offer = RoomEnvelope::RelayPieceOffer {
                                                transfer_id: transfer_id.clone(),
                                                target_id: target_id.clone(),
                                                sender_id: my_id.clone(),
                                                piece_index: pidx,
                                                total_pieces,
                                                piece_bytes: pbytes,
                                                piece_sha256: psha,
                                                download_url: dl_url,
                                            };
                                            if let Ok(pkt) = encrypt_envelope(&cipher_key, &offer) {
                                                spawn_publish(c.clone(), t.clone(), pkt);
                                            }
                                        }
                                        // Also ping RelayStreamStart so receiver re-emits status or lost `done: true`!
                                        if idle_ticks >= 2
                                            && uploaded_count.load(Ordering::Relaxed) >= total_pieces
                                        {
                                            spawn_publish(c, t, start_stream_pkt.clone());
                                        }
                                    }

                                    for item in to_reupload {
                                        let _ = offer_queue_tx.send(item);
                                    }
                                }
                            }
                        }
                    }
                }

                drop(offer_queue_tx);
                for h in worker_handles {
                    h.abort();
                }
            }

            self.stream_waiters.write().remove(&transfer_id);

            if pipeline_done {
                self.active_controls.write().remove(&transfer_id);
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
                    emit_prog(0, 0.0, 0, "cancelled");
                    return Err(err_s.clone());
                }
                log_warn(
                    "transfer",
                    format!(
                        "All HTTPS relay hosts unavailable ({}), falling back to 32KB AIMD MQTT",
                        err_s
                    ),
                );
            } else {
                self.active_controls.write().remove(&transfer_id);
                emit_prog(
                    high_water_bytes.load(Ordering::Relaxed),
                    high_water_pct_x100.load(Ordering::Relaxed) as f32 / 100.0,
                    0,
                    "error",
                );
                return Err("传输超时中断（已保存断点缓存，点击重试可继续传送）".to_string());
            }
        }

        // =========================================================================
        // TINY PAYLOAD (<=32KB) / FIREWALL FALLBACK: 32KB AIMD MQTT WITH RECEIVER-DRIVEN PROGRESS
        // =========================================================================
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
        if let Some((c, t, _)) = self.current_session_tuple() {
            spawn_publish(c, t, start_pkt.clone());
        }

        let mut already_acked: HashSet<u32> = HashSet::new();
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
            }
        }

        let confirmed_resume_bytes: u64 = already_acked
            .iter()
            .filter_map(|i| chunks.get(*i as usize).map(|s| s.len() as u64))
            .sum();
        if confirmed_resume_bytes > 0 && total_bytes > 0 {
            let resume_pct =
                ((confirmed_resume_bytes as f64 / total_bytes as f64) * 99.0).min(99.0) as f32;
            emit_prog(confirmed_resume_bytes, resume_pct, 0, "transferring");
        }

        let mut window_size: usize = INIT_WINDOW_CHUNKS;
        let mut pace_ms: u64 = 18;
        let mut win_start: usize = 0;
        let mut final_receiver_notice: Option<String> = None;

        while win_start < chunks.len() {
            let win_end = (win_start + window_size).min(chunks.len());
            let is_final_win = win_end == chunks.len();

            if !*self.connected.read() {
                for _ in 0..24 {
                    if *self.connected.read() || *ctrl_rx.borrow() == TransferControl::Stopped {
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
                loop {
                    let ctrl_now = *ctrl_rx.borrow();
                    match ctrl_now {
                        TransferControl::Running => break,
                        TransferControl::Stopped => {
                            self.active_controls.write().remove(&transfer_id);
                            self.ack_waiters.write().remove(&transfer_id);
                            emit_prog(0, 0.0, 0, "cancelled");
                            return Err("传输已停止".to_string());
                        }
                        TransferControl::Paused => {
                            emit_prog(
                                high_water_bytes.load(Ordering::Relaxed),
                                high_water_pct_x100.load(Ordering::Relaxed) as f32 / 100.0,
                                0,
                                "paused",
                            );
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
                if let Some((c, t, _)) = self.current_session_tuple() {
                    spawn_publish(c, t, pkt);
                }
                window_sent_any = true;
                if total_chunks > 1 {
                    tokio::time::sleep(Duration::from_millis(pace_ms)).await;
                }
            }

            if !window_sent_any && !is_final_win {
                win_start = win_end;
                continue;
            }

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
            if let Some((c, t, _)) = self.current_session_tuple() {
                spawn_publish(c, t, sync_pkt.clone());
            }

            if has_online_peers {
                let mut window_acked = false;
                let mut had_loss_in_window = false;
                let mut stall_rounds = 0u32;

                for _round in 0..10 {
                    loop {
                        let ctrl_now = *ctrl_rx.borrow();
                        match ctrl_now {
                            TransferControl::Running => break,
                            TransferControl::Stopped => {
                                self.active_controls.write().remove(&transfer_id);
                                self.ack_waiters.write().remove(&transfer_id);
                                emit_prog(0, 0.0, 0, "cancelled");
                                return Err("传输已停止".to_string());
                            }
                            TransferControl::Paused => {
                                emit_prog(
                                    high_water_bytes.load(Ordering::Relaxed),
                                    high_water_pct_x100.load(Ordering::Relaxed) as f32 / 100.0,
                                    0,
                                    "paused",
                                );
                                if ctrl_rx.changed().await.is_err() {
                                    self.active_controls.write().remove(&transfer_id);
                                    self.ack_waiters.write().remove(&transfer_id);
                                    return Err("传输已停止".to_string());
                                }
                            }
                        }
                    }

                    tokio::select! {
                        _ = ctrl_rx.changed() => continue,
                        msg = tokio::time::timeout(Duration::from_millis(2500), ack_rx.recv()) => {
                            match msg {
                                Ok(Some(sig)) => {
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
                                        let ack_pct = ((sig.received_bytes as f64 / total_bytes as f64) * 99.5).min(99.5) as f32;
                                        emit_prog(
                                            sig.received_bytes.min(total_bytes),
                                            ack_pct,
                                            (sig.received_bytes as f64 / elapsed) as u64,
                                            "transferring",
                                        );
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
                                    window_size = (window_size / 2).max(MIN_WINDOW_CHUNKS);
                                    pace_ms = (pace_ms + 20).min(100);
                                    for miss_idx in sig.missing_chunks {
                                        if let Some(slice) = chunks.get(miss_idx as usize) {
                                            if let Ok(rpkt) = encrypt_binary_chunk(
                                                &cipher_key,
                                                &transfer_uuid,
                                                &sender_uuid,
                                                miss_idx,
                                                slice,
                                            ) {
                                                if let Some((c, t, _)) = self.current_session_tuple() {
                                                    spawn_publish(c, t, rpkt);
                                                }
                                                tokio::time::sleep(Duration::from_millis(pace_ms)).await;
                                            }
                                        }
                                    }
                                    if let Some((c, t, _)) = self.current_session_tuple() {
                                        spawn_publish(c, t, sync_pkt.clone());
                                    }
                                }
                                _ => {
                                    stall_rounds += 1;
                                    had_loss_in_window = true;
                                    window_size = (window_size / 2).max(MIN_WINDOW_CHUNKS);
                                    pace_ms = (pace_ms + 20).min(100);
                                    if stall_rounds >= 2 {
                                        emit_prog(
                                            high_water_bytes.load(Ordering::Relaxed),
                                            high_water_pct_x100.load(Ordering::Relaxed) as f32 / 100.0,
                                            0,
                                            "stalled",
                                        );
                                    }
                                    if let Some((c, t, _)) = self.current_session_tuple() {
                                        spawn_publish(c.clone(), t.clone(), start_pkt.clone());
                                        tokio::time::sleep(Duration::from_millis(60)).await;
                                        spawn_publish(c, t, sync_pkt.clone());
                                    }
                                }
                            }
                        }
                    }
                }

                if !window_acked {
                    self.active_controls.write().remove(&transfer_id);
                    self.ack_waiters.write().remove(&transfer_id);
                    emit_prog(high_water_bytes.load(Ordering::Relaxed), 0.0, 0, "error");
                    return Err("传输超时无响应（已保存断点进度，点击重试可继续续传）".to_string());
                }

                if !had_loss_in_window {
                    window_size = (window_size + 2).min(MAX_WINDOW_CHUNKS);
                    pace_ms = pace_ms.saturating_sub(5).max(12);
                }
            }

            win_start = win_end;
        }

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

/// 100% NON-BLOCKING envelope dispatcher called inside `eventloop.poll()`.
/// Every publish, disk I/O, HTTP request, or clipboard call is dispatched onto spawned tasks!
fn dispatch_decrypted_envelope_nonblocking(
    state: &Arc<CloudRoomState>,
    client: &AsyncClient,
    topic: &str,
    cipher_key: &[u8; 32],
    env: RoomEnvelope,
    legacy_tx: &mpsc::UnboundedSender<LegacyMqttTask>,
) {
    let (my_id, auto_apply) = {
        let p = state.p2p_state.profile.read();
        (p.device_id.clone(), p.auto_apply_clipboard)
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
            let (changed, roster_changed) = {
                let mut peers = state.peers.write();
                let name_lc = sender_name.trim().to_lowercase();
                let os_lc = os.trim().to_lowercase();
                let before_len = peers.len();
                peers.retain(|existing_id, entry| {
                    existing_id == &sender_id
                        || entry.device_name.trim().to_lowercase() != name_lc
                        || entry.os.trim().to_lowercase() != os_lc
                });
                let evicted = peers.len() != before_len;

                let (existed, was_online, blocked_changed, meta_changed) =
                    if let Some(prev) = peers.get(&sender_id) {
                        (
                            true,
                            prev.online,
                            prev.blocked_peers != incoming_blocked,
                            prev.device_name != sender_name || prev.os != os,
                        )
                    } else {
                        (false, false, true, true)
                    };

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
                        online: true,
                    },
                );
                (
                    !existed || !was_online || blocked_changed || meta_changed || evicted,
                    !existed || meta_changed || evicted,
                )
            };

            if roster_changed {
                state.persist_current_room_peers();
            }

            // Background LAN route warming WITH strict device_id verification!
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
                                .timeout(Duration::from_millis(1000))
                                .build()
                            {
                                let futs = probe_ips.into_iter().map(|ip| {
                                    let cc = c.clone();
                                    let expected_pid = pid.clone();
                                    async move {
                                        let url = format!("http://{}:{}/api/v1/info", ip, port);
                                        match cc.get(&url).send().await {
                                            Ok(r) if r.status().is_success() => {
                                                if let Ok(v) = r.json::<serde_json::Value>().await {
                                                    if v.get("device_id").and_then(|x| x.as_str())
                                                        == Some(expected_pid.as_str())
                                                    {
                                                        return Some(ip);
                                                    }
                                                }
                                                None
                                            }
                                            _ => None,
                                        }
                                    }
                                });
                                if let Some(good_ip) = futures_util::future::join_all(futs)
                                    .await
                                    .into_iter()
                                    .flatten()
                                    .next()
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
                let reply = state.build_presence_envelope(false);
                if let Ok(pkt) = encrypt_envelope(cipher_key, &reply) {
                    spawn_publish(client.clone(), topic.to_string(), pkt);
                }
            }
            if changed {
                state.emit_status();
            }
        }

        RoomEnvelope::Leave { sender_id } => {
            if sender_id != my_id {
                let changed = {
                    let mut peers = state.peers.write();
                    if let Some(entry) = peers.get_mut(&sender_id) {
                        let was_online = entry.online;
                        entry.online = false;
                        was_online
                    } else {
                        false
                    }
                };
                if changed {
                    state.emit_status();
                }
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
            state.touch_peer_online(&sender_id);
            if let Some(ref tid) = target_id {
                if tid != &my_id {
                    return;
                }
            }
            if !state.p2p_state.is_sender_allowed(&sender_id, &sender_name) {
                log_warn(
                    "privacy",
                    format!(
                        "Rejected clipboard text from unchecked peer '{}'",
                        sender_name
                    ),
                );
                return;
            }
            let st = state.clone();
            tauri::async_runtime::spawn(async move {
                let html_opt = html.filter(|h| !h.trim().is_empty());
                let is_html = html_opt.is_some();
                let size_bytes =
                    (text.len() + html_opt.as_ref().map(|h| h.len()).unwrap_or(0)) as u64;

                if auto_apply {
                    st.p2p_state
                        .suppress_outbound_sync(Duration::from_millis(2600));
                    if let Some(ref h) = html_opt {
                        let _ = write_html_clipboard_internal(&st.app_handle, h, &text);
                    } else {
                        let _ = write_text_clipboard_internal(&st.app_handle, &text);
                    }
                    st.p2p_state
                        .suppress_outbound_sync(Duration::from_millis(2600));
                }

                let summary: String = text.chars().take(240).collect();
                let now_str = Local::now().format("%H:%M:%S").to_string();

                st.p2p_state.update_live_clipboard(LiveClipboardState {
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
                    st.p2p_state.push_history_pub(TransferRecord {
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
            });
        }

        RoomEnvelope::ChunkCancel {
            transfer_id,
            sender_id,
        } => {
            if sender_id == my_id {
                return;
            }
            state.touch_peer_online(&sender_id);
            if let Some(tx) = state.active_controls.write().remove(&transfer_id) {
                let _ = tx.send(TransferControl::Stopped);
            }
            if let Some(stx) = state.stream_waiters.read().get(&transfer_id) {
                let _ = stx.send(StreamProgressSignal {
                    responder_id: sender_id.clone(),
                    confirmed_bytes: 0,
                    speed_bps: 0,
                    have_pieces: Vec::new(),
                    failed_piece: None,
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
            let _ = legacy_tx.send(LegacyMqttTask::Envelope {
                env: RoomEnvelope::ChunkCancel {
                    transfer_id,
                    sender_id,
                },
                client: client.clone(),
                topic: topic.to_string(),
                cipher_key: *cipher_key,
            });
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
            state.touch_peer_online(&responder_id);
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

        // Legacy 32KB MQTT chunks -> serialized background worker
        env @ (RoomEnvelope::ChunkStart { .. }
        | RoomEnvelope::WindowSync { .. }
        | RoomEnvelope::ChunkEnd { .. }) => {
            let sid = match &env {
                RoomEnvelope::ChunkStart { sender_id, .. }
                | RoomEnvelope::WindowSync { sender_id, .. }
                | RoomEnvelope::ChunkEnd { sender_id, .. } => sender_id.clone(),
                _ => String::new(),
            };
            if sid != my_id {
                state.touch_peer_online(&sid);
            }
            let _ = legacy_tx.send(LegacyMqttTask::Envelope {
                env,
                client: client.clone(),
                topic: topic.to_string(),
                cipher_key: *cipher_key,
            });
        }

        // ===== 1MB PIPELINE STREAMING PROTOCOL =====
        RoomEnvelope::RelayStreamProgress {
            transfer_id,
            target_sender_id,
            responder_id,
            confirmed_bytes,
            total_bytes: _,
            speed_bps,
            have_pieces,
            failed_piece,
            done,
            error,
            notice,
        } => {
            state.touch_peer_online(&responder_id);
            if target_sender_id != my_id {
                return;
            }
            if let Some(tx) = state.stream_waiters.read().get(&transfer_id) {
                let _ = tx.send(StreamProgressSignal {
                    responder_id,
                    confirmed_bytes,
                    speed_bps,
                    have_pieces,
                    failed_piece,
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
            state.touch_peer_online(&sender_id);
            if let Some(ref tid) = target_id {
                if tid != &my_id {
                    return;
                }
            }

            let st = state.clone();
            let c = client.clone();
            let t = topic.to_string();
            let k = *cipher_key;
            let responder_id = my_id;

            tauri::async_runtime::spawn(async move {
                if !st.p2p_state.is_sender_allowed(&sender_id, &sender_name) {
                    let rej = RoomEnvelope::RelayStreamProgress {
                        transfer_id,
                        target_sender_id: sender_id,
                        responder_id,
                        confirmed_bytes: 0,
                        total_bytes,
                        speed_bps: 0,
                        have_pieces: Vec::new(),
                        failed_piece: None,
                        done: false,
                        error: Some("对方未勾选本设备，已拒绝接收".to_string()),
                        notice: None,
                    };
                    if let Ok(pkt) = encrypt_envelope(&k, &rej) {
                        spawn_publish(c, t, pkt);
                    }
                    return;
                }

                // If this transfer ALREADY completed within last 60s (e.g., sender missed `done: true`), reply done immediately!
                if let Some((done_bytes, done_notice, _)) =
                    st.completed_streams.read().get(&transfer_id).cloned()
                {
                    let ack_done = RoomEnvelope::RelayStreamProgress {
                        transfer_id,
                        target_sender_id: sender_id,
                        responder_id,
                        confirmed_bytes: done_bytes,
                        total_bytes: done_bytes,
                        speed_bps: 0,
                        have_pieces: (0..total_pieces).collect(),
                        failed_piece: None,
                        done: true,
                        error: None,
                        notice: done_notice,
                    };
                    if let Ok(pkt) = encrypt_envelope(&k, &ack_done) {
                        spawn_publish(c, t, pkt);
                    }
                    return;
                }

                st.cancelled_ids.write().retain(|id| id != &transfer_id);

                let existing_stream = st.stream_receives.read().get(&transfer_id).cloned();
                let stream_arc = if let Some(existing) = existing_stream {
                    existing
                } else {
                        let piece_dir = resume_cache_dir(&st).join(format!("pipe_{}", transfer_id));
                        let _ = tokio::fs::create_dir_all(&piece_dir).await;
                        let mut completed = HashMap::new();
                        for idx in 0..total_pieces {
                            let p = piece_dir.join(format!("{}.bin", idx));
                            if let Ok(meta) = tokio::fs::metadata(&p).await {
                                if meta.len() > 0 {
                                    completed.insert(idx, meta.len());
                                }
                            }
                        }
                        if completed.len() >= total_pieces as usize {
                            let _ = tokio::fs::remove_dir_all(&piece_dir).await;
                            let _ = tokio::fs::create_dir_all(&piece_dir).await;
                            completed.clear();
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
                            dl_semaphore: Arc::new(Semaphore::new(PIPELINE_DOWNLOAD_CONCURRENCY)),
                            last_progress_emit: parking_lot::Mutex::new(
                                Instant::now()
                                    .checked_sub(Duration::from_secs(1))
                                    .unwrap_or_else(Instant::now),
                            ),
                            finalized: AtomicBool::new(false),
                        });
                        st.stream_receives
                            .write()
                            .insert(transfer_id.clone(), arc.clone());
                        let (ctrl_tx, _) = watch::channel(TransferControl::Running);
                        st.active_controls
                            .write()
                            .insert(transfer_id.clone(), ctrl_tx);
                        arc
                    };

                stream_arc.emit_synced_progress(&st, &c, &t, &k, &responder_id, true, None);
            });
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
            state.touch_peer_online(&sender_id);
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
            let responder_id = my_id;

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

                // Bound concurrent downloads to 4 pieces so iOS/desktop sockets stay smooth & saturated
                let Ok(_permit) = stream_arc.dl_semaphore.clone().acquire_owned().await else {
                    return;
                };

                let http = shared_pipeline_http_client();
                let mut enc_buf: Vec<u8> = Vec::with_capacity(piece_bytes as usize + 64);
                let mut ok = false;

                for attempt in 0..3 {
                    if dl_state.cancelled_ids.read().contains(&transfer_id) {
                        return;
                    }
                    enc_buf.clear();
                    match http.get(&download_url).send().await {
                        Ok(resp) if resp.status().is_success() => {
                            let mut body = resp.bytes_stream();
                            let mut broken = false;
                            while let Some(item) =
                                tokio::time::timeout(Duration::from_secs(12), body.next())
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
                                        stream_arc.emit_synced_progress(
                                            &dl_state,
                                            &dl_client,
                                            &dl_topic,
                                            &dl_key,
                                            &responder_id,
                                            false,
                                            None,
                                        );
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
                        Ok(r) if r.status().as_u16() == 404 || r.status().as_u16() == 410 => {
                            // Gone on relay host — break immediately to ask sender for a fresh piece URL!
                            break;
                        }
                        _ => {}
                    }
                    tokio::time::sleep(Duration::from_millis(250 * (attempt + 1) as u64)).await;
                }

                if !ok {
                    // Actively request sender to re-upload ONLY this single piece via an alternate host!
                    stream_arc.in_progress_bytes.write().remove(&piece_index);
                    stream_arc.emit_synced_progress(
                        &dl_state,
                        &dl_client,
                        &dl_topic,
                        &dl_key,
                        &responder_id,
                        true,
                        Some(piece_index),
                    );
                    return;
                }

                let plain_piece = match decrypt_raw_bytes(&dl_key, &enc_buf) {
                    Ok((MAGIC_RELAY_BLOB, p)) => p,
                    _ => {
                        stream_arc.in_progress_bytes.write().remove(&piece_index);
                        stream_arc.emit_synced_progress(
                            &dl_state,
                            &dl_client,
                            &dl_topic,
                            &dl_key,
                            &responder_id,
                            true,
                            Some(piece_index),
                        );
                        return;
                    }
                };
                if !piece_sha256.is_empty()
                    && !sha256_hex(&plain_piece).eq_ignore_ascii_case(&piece_sha256)
                {
                    stream_arc.in_progress_bytes.write().remove(&piece_index);
                    stream_arc.emit_synced_progress(
                        &dl_state,
                        &dl_client,
                        &dl_topic,
                        &dl_key,
                        &responder_id,
                        true,
                        Some(piece_index),
                    );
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

                let done_count = stream_arc.completed_pieces.read().len();
                let all_done = done_count >= stream_arc.total_pieces as usize;

                if !all_done {
                    stream_arc.emit_synced_progress(
                        &dl_state,
                        &dl_client,
                        &dl_topic,
                        &dl_key,
                        &responder_id,
                        true,
                        None,
                    );
                    return;
                }

                // All pieces written & verified! Atomically assemble final file ONCE!
                if stream_arc
                    .finalized
                    .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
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
                    dl_state.stream_receives.write().remove(&transfer_id);
                    dl_state.active_controls.write().remove(&transfer_id);
                    let err_env = RoomEnvelope::RelayStreamProgress {
                        transfer_id: transfer_id.clone(),
                        target_sender_id: stream_arc.sender_id.clone(),
                        responder_id,
                        confirmed_bytes: 0,
                        total_bytes: stream_arc.total_bytes,
                        speed_bps: 0,
                        have_pieces: Vec::new(),
                        failed_piece: None,
                        done: false,
                        error: Some("SHA-256 校验失败".to_string()),
                        notice: None,
                    };
                    if let Ok(pkt) = encrypt_envelope(&dl_key, &err_env) {
                        spawn_publish(dl_client, dl_topic, pkt);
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
                            speed_bps: 0,
                            have_pieces: Vec::new(),
                            failed_piece: None,
                            done: false,
                            error: Some("Write file failed".to_string()),
                            notice: None,
                        };
                        if let Ok(pkt) = encrypt_envelope(&dl_key, &err_env) {
                            spawn_publish(dl_client, dl_topic, pkt);
                        }
                        return;
                    }
                    let saved_str = clean_display_path(&dest);
                    if stream_arc.is_auto_sync {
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

                // Cache completion for 60s so even if both `done: true` publishes were dropped,
                // sender's retry ping immediately receives `done: true`!
                dl_state.completed_streams.write().insert(
                    transfer_id.clone(),
                    (full_data.len() as u64, fallback_notice.clone(), Instant::now()),
                );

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
                    speed_bps: final_spd,
                    have_pieces: (0..stream_arc.total_pieces).collect(),
                    failed_piece: None,
                    done: true,
                    error: None,
                    notice: fallback_notice,
                };
                if let Ok(pkt) = encrypt_envelope(&dl_key, &done_env) {
                    spawn_publish(dl_client.clone(), dl_topic.clone(), pkt.clone());
                    // Send a second redundancy confirmation 220ms later to guarantee delivery over QoS 0
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(220)).await;
                        let _ = dl_client.publish(&dl_topic, QoS::AtMostOnce, false, pkt).await;
                    });
                }
            });
        }

        // ===== BACKWARD-COMPATIBLE RECEIVER ONLY (for legacy pre-v0.25 senders) =====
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
            state.touch_peer_online(&sender_id);
            if let Some(ref tid) = target_id {
                if tid != &my_id {
                    return;
                }
            }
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

        RoomEnvelope::RelayProgress { .. } => {}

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
            state.touch_peer_online(&sender_id);
            if let Some(ref tid) = target_id {
                if tid != &my_id {
                    return;
                }
            }
            if !state.p2p_state.is_sender_allowed(&sender_id, &sender_name) {
                let reject_env = RoomEnvelope::RelayProgress {
                    transfer_id,
                    target_sender_id: sender_id,
                    responder_id: my_id,
                    received_bytes: 0,
                    total_bytes,
                    done: false,
                    error: Some("对方未勾选本设备，已拒绝接收".to_string()),
                    notice: None,
                };
                if let Ok(pkt) = encrypt_envelope(cipher_key, &reject_env) {
                    spawn_publish(client.clone(), topic.to_string(), pkt);
                }
                return;
            }
            {
                let mut inflight = state.in_flight_relays.write();
                if inflight.contains(&transfer_id) {
                    return;
                }
                inflight.insert(transfer_id.clone());
            }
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
            let responder_id = my_id;

            tauri::async_runtime::spawn(async move {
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
                let http = shared_legacy_relay_http_client();
                let mut enc_buf: Vec<u8> = Vec::with_capacity(total_bytes as usize + 64);

                let send_rp = |rec: u64, done: bool, err: Option<String>, notice: Option<String>| {
                    let env = RoomEnvelope::RelayProgress {
                        transfer_id: transfer_id.clone(),
                        target_sender_id: sender_id.clone(),
                        responder_id: responder_id.clone(),
                        received_bytes: rec,
                        total_bytes,
                        done,
                        error: err,
                        notice,
                    };
                    if let Ok(pkt) = encrypt_envelope(&dl_key, &env) {
                        spawn_publish(dl_client.clone(), dl_topic.clone(), pkt);
                    }
                };

                let mut download_ok = false;
                for attempt in 0..3 {
                    if *ctrl_rx.borrow() == TransferControl::Stopped
                        || dl_state.cancelled_ids.read().contains(&transfer_id)
                    {
                        send_rp(0, false, Some("对方已停止接收".to_string()), None);
                        return;
                    }
                    enc_buf.clear();
                    if let Ok(resp) = http.get(&download_url).send().await {
                        if resp.status().is_success() {
                            let mut stream = resp.bytes_stream();
                            let mut broken = false;
                            loop {
                                let next_item = tokio::select! {
                                    _ = ctrl_rx.changed() => {
                                        if *ctrl_rx.borrow() == TransferControl::Stopped {
                                            send_rp(0, false, Some("对方已停止接收".to_string()), None);
                                            return;
                                        }
                                        continue;
                                    }
                                    res = tokio::time::timeout(Duration::from_secs(14), stream.next()) => res,
                                };
                                match next_item {
                                    Ok(Some(Ok(b))) => {
                                        enc_buf.extend_from_slice(&b);
                                        if last_sync.elapsed() >= Duration::from_millis(160) {
                                            last_sync = Instant::now();
                                            let rec = (enc_buf.len() as u64).min(total_bytes);
                                            send_rp(rec, false, None, None);
                                        }
                                    }
                                    Ok(None) => break,
                                    _ => {
                                        broken = true;
                                        break;
                                    }
                                }
                            }
                            if !broken {
                                download_ok = true;
                                break;
                            }
                        }
                    }
                    tokio::time::sleep(Duration::from_millis(350 * (attempt + 1) as u64)).await;
                }

                if !download_ok {
                    send_rp(0, false, Some("Legacy download failed".to_string()), None);
                    return;
                }

                let Ok((MAGIC_RELAY_BLOB, full_data)) = decrypt_raw_bytes(&dl_key, &enc_buf) else {
                    send_rp(0, false, Some("Decrypt failed".to_string()), None);
                    return;
                };
                if !sha256.is_empty() && !sha256_hex(&full_data).eq_ignore_ascii_case(&sha256) {
                    send_rp(0, false, Some("SHA-256 mismatch".to_string()), None);
                    return;
                }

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
                    }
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
                        fallback_notice = Some(match fallback_notice {
                            Some(prev) => format!("{}；{}", prev, cn),
                            None => cn,
                        });
                    }
                    let is_downloads = target_dir
                        .as_deref()
                        .map(|s| s == "__DOWNLOADS__" || s.eq_ignore_ascii_case("Downloads"))
                        .unwrap_or(false);
                    if !crate::p2p::write_file_with_ios_bookmark_support(
                        &dl_state.app_handle,
                        &dest,
                        &full_data,
                        is_downloads,
                    )
                    .await
                    {
                        send_rp(0, false, Some("Write file failed".to_string()), None);
                        return;
                    }
                    if !is_auto_sync {
                        dl_state.p2p_state.push_or_merge_file_history(
                            batch_id,
                            "incoming",
                            &format!("{} (跨网)", sender_name),
                            &safe_name,
                            clean_display_path(&dest),
                            full_data.len() as u64,
                        );
                    }
                }

                let elapsed = started.elapsed().as_secs_f64().max(0.05);
                if !is_auto_sync {
                    let _ = dl_state.app_handle.emit(
                        "p2p://progress",
                        TransferProgressPayload {
                            transfer_id: transfer_id.clone(),
                            file_name,
                            direction: "incoming".to_string(),
                            transferred_bytes: full_data.len() as u64,
                            total_bytes: full_data.len() as u64,
                            percent: 100.0,
                            speed_bps: (full_data.len() as f64 / elapsed) as u64,
                            status: "completed".to_string(),
                        },
                    );
                }
                send_rp(full_data.len() as u64, true, None, fallback_notice);
            });
        }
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
                    spawn_publish(client.clone(), topic.to_string(), pkt);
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
                spawn_publish(client.clone(), topic.to_string(), pkt);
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
        let is_downloads = asm
            .target_dir
            .as_deref()
            .map(|s| s == "__DOWNLOADS__" || s.eq_ignore_ascii_case("Downloads"))
            .unwrap_or(false);
        let write_ok = crate::p2p::write_file_with_ios_bookmark_support(
            &state.app_handle,
            &dest,
            &full_data,
            is_downloads,
        )
        .await;
        if !write_ok {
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
        spawn_publish(client.clone(), topic.to_string(), pkt);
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
    state.touch_peer_online(&sender_uuid);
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
            if asm.kind == "file" {
                persist_resume_piece_to_disk(state, &transfer_uuid, chunk_index, data);
            }

            if !asm.is_auto_sync && asm.last_status_push.elapsed() >= Duration::from_millis(160) {
                asm.last_status_push = Instant::now();
                let elapsed = asm.started_at.elapsed().as_secs_f64().max(0.05);
                let speed_bps = (asm.received_bytes as f64 / elapsed) as u64;
                let percent = if asm.total_bytes > 0 {
                    ((asm.received_bytes as f64 / asm.total_bytes as f64) * 99.5).min(99.5) as f32
                } else {
                    0.0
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

async fn handle_legacy_chunk_envelope(
    state: &Arc<CloudRoomState>,
    client: &AsyncClient,
    topic: &str,
    cipher_key: &[u8; 32],
    env: RoomEnvelope,
    assemblies: &mut HashMap<String, IncomingAssembly>,
) {
    let my_id = state.p2p_state.profile.read().device_id.clone();
    match env {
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
                let rej = RoomEnvelope::ChunkStatus {
                    transfer_id,
                    target_sender_id: sender_id,
                    responder_id: my_id,
                    complete: false,
                    missing_chunks: Vec::new(),
                    have_chunks: Vec::new(),
                    received_bytes: 0,
                    error: Some("对方未勾选本设备，已拒绝接收".to_string()),
                    notice: None,
                };
                if let Ok(pkt) = encrypt_envelope(cipher_key, &rej) {
                    spawn_publish(client.clone(), topic.to_string(), pkt);
                }
                return;
            }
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
                        last_status_push: Instant::now()
                            .checked_sub(Duration::from_secs(1))
                            .unwrap_or_else(Instant::now),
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
                    responder_id: my_id,
                    complete: existing_chunks.len() == total_chunks as usize,
                    missing_chunks: Vec::new(),
                    have_chunks: existing_chunks,
                    received_bytes: resume_bytes,
                    error: None,
                    notice: None,
                };
                if let Ok(pkt) = encrypt_envelope(cipher_key, &resume_ack) {
                    spawn_publish(client.clone(), topic.to_string(), pkt);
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
                        percent: 0.0,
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
                    responder_id: my_id,
                    complete: missing.is_empty(),
                    missing_chunks: missing,
                    have_chunks: Vec::new(),
                    received_bytes: asm.received_bytes,
                    error: None,
                    notice: None,
                };
                if let Ok(pkt) = encrypt_envelope(cipher_key, &resp) {
                    spawn_publish(client.clone(), topic.to_string(), pkt);
                }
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
        RoomEnvelope::ChunkCancel { transfer_id, .. } => {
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
        _ => {}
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

#[tauri::command]
pub fn cloud_remove_known_peer(
    cloud: tauri::State<'_, Arc<CloudRoomState>>,
    device_id: String,
) -> CloudRoomStatus {
    cloud.remove_known_peer(&device_id)
}

/// Force full room reconnect + presence refresh (exact same behavior as Switch Passphrase in Settings!)
#[tauri::command]
pub async fn cloud_reconnect_room(
    cloud: tauri::State<'_, Arc<CloudRoomState>>,
) -> Result<CloudRoomStatus, String> {
    let saved = cloud.settings_state.get();
    let pass = saved.saved_room_passphrase.trim().to_string();
    if pass.len() >= 4 {
        let ep = saved.relay_endpoint.clone();
        let _ = cloud.inner().join_room(pass, Some(ep)).await?;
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

        let sample = vec![0x42u8; 64 * 1024];
        let enc_blob = encrypt_raw_bytes(MAGIC_RELAY_BLOB, &key, &sample).unwrap();
        let (rmagic, rplain) = decrypt_raw_bytes(&key, &enc_blob).unwrap();
        assert_eq!(rmagic, MAGIC_RELAY_BLOB);
        assert_eq!(rplain, sample);
    }

    #[test]
    fn test_adaptive_host_ranking_penalizes_dead_hosts() {
        let stats = RelayHostStats::new();
        // Host 2 is super fast, Host 0 fails -> Host 2 must jump to #1 and Host 0 must drop to the tail
        stats.record_success(2, 220);
        stats.record_failure(0, false);
        let order = stats.ranked_hosts(0, None);
        assert_eq!(order[0], 2);
        assert_eq!(*order.last().unwrap(), 0);
    }

    #[test]
    fn test_same_cluster_endpoint_failover_and_piece_sizing() {
        assert_eq!(
            alternate_same_cluster_endpoint("mqtts://broker.emqx.io:8883").as_deref(),
            Some("wss://broker.emqx.io:8084/mqtt")
        );
        assert_eq!(
            alternate_same_cluster_endpoint("wss://broker.emqx.io:8084/mqtt").as_deref(),
            Some("mqtts://broker.emqx.io:8883")
        );
        assert_eq!(compute_pipeline_piece_size(1_500_000), 512 * 1024);
        assert_eq!(compute_pipeline_piece_size(5_000_000), 1024 * 1024);
    }
}
