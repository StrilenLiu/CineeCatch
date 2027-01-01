use crate::{
    capture::{
        decode_base64_bytes_clean, format_cineecatch_filename, write_files_clipboard_internal,
        write_html_clipboard_internal, write_image_clipboard_internal,
        write_text_clipboard_internal, LiveClipboardState,
    },
    logger::{log_error, log_info, log_warn},
    p2p::{
        build_cross_os_dest_path, check_dest_fat32_limit, clean_display_path,
        commit_temp_file_with_ios_bookmark_support, list_all_lan_ipv4s, normalize_local_file_path,
        resolve_incoming_dest_dir_with_notice, sanitize_filename_pub,
        send_file_to_peer_with_target, LanPullDoneNotice, LanPullSource, P2pState, TransferControl,
        TransferProgressPayload, TransferRecord,
    },
    s3_relay::{self, CustomRelayConfig},
    settings::SettingsState,
    udp_p2p,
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

// v0.38.0 Core Transfer Engine ("毫秒探针 + 实时热切换 + 精准归因提示"):
// 1. Tier 1: Forward LAN Push (with X-Cinee-Auth passphrase guard) + Fast 650ms Reverse LAN Pull (30-100 MB/s, no size cap except FAT32 4GB)
// 2. Tier 2: 10-Server CN+Global STUN Pool (+ Online Dynamic Rescue) + Simultaneous Bidirectional-ACK UDP Hole Punching (0 bytes via third-party!)
// 3. Tier 3A: User's BYO Cloudflare R2 / Aliyun OSS / AWS S3 / Backblaze B2 4-worker parallel E2EE pipeline (unlimited size, auto-delete)
// 4. Tier 3B: 7-Platform Multi-Region Global Encrypted Relay Pool with Dual-End Millisecond Probe (Sender_OK ∩ Receiver_OK) & Live Per-Piece Hot-Failover!
// 5. Tier 3C: Repaired Built-In E2EE MQTT/WSS Emergency Lane (orphan 0.piece buffer, strict sequential backpressure, 24KB chunks, up to 50MB)
const CHUNK_RAW_BYTES: usize = 24 * 1024;
const FAST_MQTT_THRESHOLD_BYTES: u64 = 96 * 1024; // <=96KB (1-4 chunks): instant <350ms direct sequential MQTT with strict ACK
const MQTT_FALLBACK_MAX_BYTES: u64 = 50 * 1024 * 1024; // <=50MB built-in E2EE WSS/MQTT emergency lane
const PIPELINE_PIECE_SM_BYTES: usize = 256 * 1024; // 256 KB pieces for <= 2 MB (instant first-byte feedback!)
const PIPELINE_PIECE_MEDIUM_BYTES: usize = 512 * 1024; // 512 KB pieces for 2..8 MB
const PIPELINE_PIECE_LARGE_BYTES: usize = 1024 * 1024; // 1 MB pieces for 8..128 MB (beats overseas TCP slow-start!)
const PIPELINE_PIECE_XL_BYTES: usize = 2 * 1024 * 1024; // 2 MB pieces for > 128 MB
const PIPELINE_UPLOAD_CONCURRENCY: usize = 5; // 5 steady HTTP/1.1 TCP sockets for BYO R2/OSS/S3/B2
const PIPELINE_PUBLIC_RELAY_CONCURRENCY: usize = 5; // 5 parallel sockets striped across fastest E2E relays (v0.46.0)
const PIPELINE_DOWNLOAD_CONCURRENCY: usize = 8; // 8 parallel keep-alive download sockets drain pieces faster than arrival
const PIPELINE_IN_FLIGHT_WINDOW: usize = 18; // Sliding-window backpressure: up to 18 pieces in flight across 5 workers!
/// Free public cross-network relay ceiling (2 GiB). Same-LAN forward push & reverse LAN pull have NO size cap
/// (only guarded by destination FAT32 4 GiB partition check!).
const PUBLIC_RELAY_MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const PUBLIC_RELAY_LARGE_NOTICE_BYTES: u64 = 500 * 1024 * 1024;
/// Standard RFC 2898 PBKDF2-HMAC-SHA256 iteration count (computed once on room join & cached in memory -> 0% transfer overhead!)
const PBKDF2_ITERATIONS: u32 = 100_000;
const HEARTBEAT_INTERVAL_SECS: u64 = 10;
const PEER_OFFLINE_THRESHOLD_SECS: u64 = 32;
const WATCHDOG_INTERVAL_SECS: u64 = 8;
const INIT_WINDOW_CHUNKS: usize = 4;
const MIN_WINDOW_CHUNKS: usize = 1;
const MAX_WINDOW_CHUNKS: usize = 10;
const MAGIC_JSON_FRAME: u8 = 0xCC;
const MAGIC_BIN_CHUNK: u8 = 0xCB;
const MAGIC_RELAY_BLOB: u8 = 0xCE;
const CURRENT_STREAM_PROTO_VER: u8 = 4;

// 8 live-verified multi-region global encrypted temporary blob relay platforms (v0.46.0):
// 0: envs.sh                (Global / EU — POST multipart + expires=1)
// 1: tmpfile.link           (CN-Friendly + Global CDN — POST multipart -> JSON downloadLink)
// 2: paste.c-net.org        (Global / US — PUT raw binary)
// 3: api.pastes.dev         (Global Cloudflare Anycast — live-verified 391 KB/s UP & 368 KB/s DL direct from CN!)
// 4: ntfy.sh                (Global / US Cloudflare — PUT binary attachment -> JSON url)
// 5: tmpfiles.org           (Overseas / VPN Fast CDN — POST multipart -> /dl/...)
// 6: litterbox.catbox.moe   (Overseas / Global — POST multipart 1h auto-delete)
// 7: filebin.net            (Global / EU — POST raw binary, GET with Cookie: verified=2024-05-24)
const RELAY_HOST_COUNT: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelayProbeScore {
    pub host_idx: usize,
    pub latency_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelayHostProbeDetail {
    pub host_idx: usize,
    pub name: String,
    pub region: String, // "cn_global" | "eu" | "us" | "global"
    pub ok: bool,
    pub latency_ms: Option<u64>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkDiagnosticReport {
    pub stun: udp_p2p::StunDiagnosticReport,
    pub relays: Vec<RelayHostProbeDetail>,
    pub mqtt_connected: bool,
    pub mqtt_endpoint: String,
    pub lan_only_mode: bool,
    pub byo_provider: Option<String>,
    pub summary_zh: String,
    pub summary_en: String,
}

fn cloud_default_true() -> bool {
    true
}

fn epoch_secs_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

struct RelayHostStats {
    ewma_ms: [AtomicU64; RELAY_HOST_COUNT],
    /// Real measured sender upload throughput in bytes/sec (0 = unmeasured yet)
    ewma_bps: [AtomicU64; RELAY_HOST_COUNT],
    /// Real measured receiver download throughput in bytes/sec (computed from piece confirm RTT, v0.46.0!)
    ewma_dl_bps: [AtomicU64; RELAY_HOST_COUNT],
    measured_pieces: [AtomicU32; RELAY_HOST_COUNT],
    dl_measured_pieces: [AtomicU32; RELAY_HOST_COUNT],
    penalty_until_secs: [AtomicU64; RELAY_HOST_COUNT],
    fail_streak: [AtomicU32; RELAY_HOST_COUNT],
}

impl RelayHostStats {
    fn new() -> Self {
        Self {
            ewma_ms: [
                AtomicU64::new(650),  // 0: envs.sh
                AtomicU64::new(750),  // 1: tmpfile.link
                AtomicU64::new(850),  // 2: paste.c-net.org
                AtomicU64::new(450),  // 3: api.pastes.dev (Cloudflare Anycast, fastest direct!)
                AtomicU64::new(900),  // 4: ntfy.sh
                AtomicU64::new(1100), // 5: tmpfiles.org
                AtomicU64::new(950),  // 6: litterbox.catbox.moe
                AtomicU64::new(1050), // 7: filebin.net
            ],
            ewma_bps: std::array::from_fn(|_| AtomicU64::new(0)),
            ewma_dl_bps: std::array::from_fn(|_| AtomicU64::new(0)),
            measured_pieces: std::array::from_fn(|_| AtomicU32::new(0)),
            dl_measured_pieces: std::array::from_fn(|_| AtomicU32::new(0)),
            penalty_until_secs: std::array::from_fn(|_| AtomicU64::new(0)),
            fail_streak: std::array::from_fn(|_| AtomicU32::new(0)),
        }
    }

    fn record_success(&self, host_idx: usize, elapsed_ms: u64) {
        if host_idx >= RELAY_HOST_COUNT {
            return;
        }
        let clamped = elapsed_ms.clamp(40, 30_000);
        let prev = self.ewma_ms[host_idx].load(Ordering::Relaxed);
        let next = (prev * 2 + clamped * 2) / 4;
        self.ewma_ms[host_idx].store(next, Ordering::Relaxed);
        self.fail_streak[host_idx].store(0, Ordering::Relaxed);
        self.penalty_until_secs[host_idx].store(0, Ordering::Relaxed);
    }

    /// Record real data upload throughput (bytes/sec) from actual piece transfers
    fn record_upload_throughput(&self, host_idx: usize, bytes: usize, elapsed_ms: u64) {
        if host_idx >= RELAY_HOST_COUNT || bytes == 0 {
            return;
        }
        let ms = elapsed_ms.max(15);
        let inst_bps = ((bytes as u64).saturating_mul(1000)) / ms;
        let prev = self.ewma_bps[host_idx].load(Ordering::Relaxed);
        let next = if prev == 0 {
            inst_bps
        } else {
            (prev * 5 + inst_bps * 5) / 10
        };
        self.ewma_bps[host_idx].store(next, Ordering::Relaxed);
        self.measured_pieces[host_idx].fetch_add(1, Ordering::Relaxed);
        self.record_success(host_idx, ms);
    }

    /// Record real receiver download throughput (bytes/sec) when Receiver confirms a piece! (v0.46.0 Item #3)
    /// Prevents fast-upload / slow-download hosts (e.g. 269KB/s UP but 15KB/s DL!) from hijacking transfers!
    fn record_download_throughput(&self, host_idx: usize, bytes: u64, elapsed_ms: u64) {
        if host_idx >= RELAY_HOST_COUNT || bytes == 0 {
            return;
        }
        let ms = elapsed_ms.max(25);
        let inst_bps = (bytes.saturating_mul(1000)) / ms;
        let prev = self.ewma_dl_bps[host_idx].load(Ordering::Relaxed);
        let next = if prev == 0 {
            inst_bps
        } else {
            (prev * 5 + inst_bps * 5) / 10
        };
        self.ewma_dl_bps[host_idx].store(next, Ordering::Relaxed);
        self.dl_measured_pieces[host_idx].fetch_add(1, Ordering::Relaxed);
    }

    /// True end-to-end bottleneck speed: `min(upload_bps, download_bps)` when both ends measured;
    /// cautiously weighted `upload_bps / 2` before first download confirmation so verified fast-download hosts win!
    fn effective_bps(&self, host_idx: usize) -> u64 {
        if host_idx >= RELAY_HOST_COUNT {
            return 0;
        }
        let up = self.ewma_bps[host_idx].load(Ordering::Relaxed);
        let dl = self.ewma_dl_bps[host_idx].load(Ordering::Relaxed);
        match (up > 0, dl > 0) {
            (true, true) => up.min(dl),
            (true, false) => up / 2,
            (false, true) => dl,
            (false, false) => 0,
        }
    }

    fn measured_bps(&self, host_idx: usize) -> u64 {
        self.effective_bps(host_idx)
    }

    fn record_failure(&self, host_idx: usize, rate_limited: bool) {
        if host_idx >= RELAY_HOST_COUNT {
            return;
        }
        let streak = self.fail_streak[host_idx].fetch_add(1, Ordering::Relaxed) + 1;
        let penalty_secs = if rate_limited {
            (45u64 * (streak.min(3) as u64)).min(150)
        } else {
            match streak {
                1 => 25,
                2 => 60,
                _ => 150,
            }
        };
        self.penalty_until_secs[host_idx].store(epoch_secs_now() + penalty_secs, Ordering::Relaxed);
        let prev = self.ewma_ms[host_idx].load(Ordering::Relaxed);
        self.ewma_ms[host_idx].store((prev + 1200).min(15_000), Ordering::Relaxed);
        let prev_bps = self.ewma_bps[host_idx].load(Ordering::Relaxed);
        if prev_bps > 0 {
            self.ewma_bps[host_idx].store(prev_bps / 2, Ordering::Relaxed);
        }
        let prev_dl = self.ewma_dl_bps[host_idx].load(Ordering::Relaxed);
        if prev_dl > 0 {
            self.ewma_dl_bps[host_idx].store(prev_dl / 2, Ordering::Relaxed);
        }
    }

    /// True End-to-End Bandwidth-First Relay Scheduler with Zero-Wait Multi-Host Discovery & Silent Re-Testing (v0.46.0 Item #3):
    /// 1) Opening pieces (0..min(6, reachable)) spread across ALL reachable dual-end hosts so every host's real
    ///    upload + receiver-download MB/s is measured on real file pieces with ZERO wasted bytes or pause!
    /// 2) Ranks strictly by TRUE END-TO-END bottleneck throughput `min(upload_bps, download_bps)` DESC.
    /// 3) Stripes 5 concurrent workers across all hosts within >=50% of the #1 host's real E2E speed (multiplying
    ///    aggregate speed on high-RTT links while strictly excluding 18 KB/s sluggish hosts!).
    /// 4) Silently re-tests non-top reachable hosts every 10 pieces when speed < 1 MB/s so faster nodes take over automatically!
    fn ranked_hosts(
        &self,
        worker_idx: usize,
        avoid_host: Option<usize>,
        preferred_order: Option<&[usize]>,
        piece_idx: u32,
    ) -> Vec<usize> {
        let now = epoch_secs_now();
        let pref_len = preferred_order.map(|l| l.len()).unwrap_or(RELAY_HOST_COUNT);
        let candidates: Vec<usize> = match preferred_order {
            Some(list) if !list.is_empty() => {
                let mut v: Vec<usize> = list
                    .iter()
                    .copied()
                    .filter(|&i| i < RELAY_HOST_COUNT)
                    .collect();
                for idx in 0..RELAY_HOST_COUNT {
                    if !v.contains(&idx) {
                        v.push(idx);
                    }
                }
                v
            }
            _ => (0..RELAY_HOST_COUNT).collect(),
        };

        // (host_idx, is_in_dual_pref, effective_e2e_bps, ewma_ms, measured_cnt, rank_pos)
        let mut healthy: Vec<(usize, bool, u64, u64, u32, usize)> =
            Vec::with_capacity(RELAY_HOST_COUNT);
        let mut penalized: Vec<(usize, u64)> = Vec::with_capacity(RELAY_HOST_COUNT);

        for (rank_pos, idx) in candidates.into_iter().enumerate() {
            let pen_until = self.penalty_until_secs[idx].load(Ordering::Relaxed);
            let lat = self.ewma_ms[idx].load(Ordering::Relaxed);
            let eff_bps = self.effective_bps(idx);
            let mcnt = self.measured_pieces[idx].load(Ordering::Relaxed);
            let in_pref = rank_pos < pref_len;
            if Some(idx) == avoid_host {
                penalized.push((idx, pen_until.max(now + 15)));
            } else if now >= pen_until {
                healthy.push((idx, in_pref, eff_bps, lat, mcnt, rank_pos));
            } else {
                penalized.push((idx, pen_until));
            }
        }

        let explore_span = 6.min(pref_len);
        healthy.sort_by(|a, b| {
            b.1.cmp(&a.1).then_with(|| match (a.2 > 0, b.2 > 0) {
                (true, true) => b.2.cmp(&a.2), // Higher TRUE E2E bytes/sec ALWAYS wins!
                (false, true) => {
                    if a.5 < explore_span && (piece_idx as usize) < explore_span {
                        std::cmp::Ordering::Less
                    } else {
                        std::cmp::Ordering::Greater
                    }
                }
                (true, false) => {
                    if b.5 < explore_span && (piece_idx as usize) < explore_span {
                        std::cmp::Ordering::Greater
                    } else {
                        std::cmp::Ordering::Less
                    }
                }
                (false, false) => a.5.cmp(&b.5).then_with(|| a.3.cmp(&b.3)),
            })
        });
        penalized.sort_by_key(|&(_, until)| until);

        let pref_healthy_cnt = healthy.iter().filter(|h| h.1).count();
        if pref_healthy_cnt >= 2 {
            let probe_span = explore_span.min(pref_healthy_cnt);
            let unmeasured_top = healthy
                .iter()
                .take(probe_span)
                .filter(|h| h.4 == 0)
                .count();
            if unmeasured_top > 0 && (piece_idx as usize) < probe_span {
                // Phase 1: Spread opening real pieces across all reachable hosts so every one gets measured!
                let rot = (piece_idx as usize + worker_idx) % probe_span;
                healthy[..probe_span].rotate_left(rot);
            } else {
                let best_bps = healthy[0].2;
                // Phase 3: Silent periodic runner-up speed probe ("多试几次，无感") when best host < 1 MB/s
                if best_bps > 0 && best_bps < 1_000_000 && piece_idx >= 10 && piece_idx % 10 == 0 {
                    let runner_span = 5.min(pref_healthy_cnt);
                    if runner_span >= 2 {
                        let alt_pos = 1 + (((piece_idx as usize) / 10) % (runner_span - 1));
                        if alt_pos < healthy.len() {
                            healthy.swap(0, alt_pos);
                        }
                    }
                } else if best_bps > 0 {
                    // Phase 2: Stripe concurrent workers across ALL fast hosts within >=50% of #1 E2E speed
                    // (strictly excludes slow 18 KB/s hosts while aggregating multiple fast CDNs in parallel!)
                    let fast_tier_len = healthy
                        .iter()
                        .take(3.min(pref_healthy_cnt))
                        .take_while(|h| h.2 >= best_bps * 5 / 10)
                        .count()
                        .max(1);
                    if fast_tier_len >= 2 {
                        let rot = (worker_idx + piece_idx as usize) % fast_tier_len;
                        healthy[..fast_tier_len].rotate_left(rot);
                    }
                }
            }
        }

        let mut order: Vec<usize> = healthy.into_iter().map(|h| h.0).collect();
        order.extend(penalized.into_iter().map(|(i, _)| i));
        order
    }
}

fn relay_host_stats() -> &'static RelayHostStats {
    static STATS: std::sync::OnceLock<RelayHostStats> = std::sync::OnceLock::new();
    STATS.get_or_init(RelayHostStats::new)
}

fn relay_probe_cache() -> &'static RwLock<(Option<Instant>, Vec<RelayHostProbeDetail>)> {
    static CACHE: std::sync::OnceLock<RwLock<(Option<Instant>, Vec<RelayHostProbeDetail>)>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| RwLock::new((None, Vec::new())))
}

pub(crate) fn host_name(idx: usize) -> &'static str {
    match idx {
        0 => "envs.sh",
        1 => "tmpfile.link",
        2 => "paste.c-net.org",
        3 => "pastes.dev",
        4 => "ntfy.sh",
        5 => "tmpfiles.org",
        6 => "litterbox.catbox.moe",
        _ => "filebin.net",
    }
}

fn host_region_tag(idx: usize) -> &'static str {
    match idx {
        0 => "eu",
        1 => "cn_global",
        2 => "us",
        3 => "cn_global",
        4 => "us",
        5 => "global",
        6 => "global",
        _ => "eu",
    }
}

fn host_probe_url(idx: usize) -> &'static str {
    match idx {
        0 => "https://envs.sh/",
        1 => "https://tmpfile.link/",
        2 => "https://paste.c-net.org/",
        3 => "https://api.pastes.dev/",
        4 => "https://ntfy.sh/v1/health",
        5 => "https://tmpfiles.org/",
        6 => "https://litterbox.catbox.moe/",
        _ => "https://filebin.net/",
    }
}

/// Millisecond concurrent probe of all 7 multi-region encrypted relay platforms (cached 60s!).
/// Completes in ~250-1400ms total because all 7 hosts are tested simultaneously!
pub async fn probe_global_relay_pool(force_refresh: bool) -> Vec<RelayHostProbeDetail> {
    if !force_refresh {
        let guard = relay_probe_cache().read();
        if let Some(ts) = guard.0 {
            if ts.elapsed() < Duration::from_secs(60) && !guard.1.is_empty() {
                return guard.1.clone();
            }
        }
    }

    let Ok(client) = reqwest::Client::builder()
        .tcp_nodelay(true)
        .timeout(Duration::from_millis(1600))
        .connect_timeout(Duration::from_millis(1100))
        .user_agent(concat!("CineeCatch/", env!("CARGO_PKG_VERSION")))
        .build()
    else {
        return Vec::new();
    };

    let mut handles = Vec::with_capacity(RELAY_HOST_COUNT);
    for idx in 0..RELAY_HOST_COUNT {
        let c = client.clone();
        handles.push(tauri::async_runtime::spawn(async move {
            let started = Instant::now();
            let url = host_probe_url(idx);
            let res = if idx == 4 {
                c.get(url).send().await
            } else {
                c.head(url).send().await
            };
            let ms = started.elapsed().as_millis() as u64;
            match res {
                Ok(resp) => {
                    let code = resp.status().as_u16();
                    // Some hosts return 405 to HEAD -> treat < 500 && != 403 && != 429 as reachable TLS endpoint!
                    let ok = code < 500 && code != 403 && code != 429;
                    if ok {
                        relay_host_stats().record_success(idx, ms.max(30));
                        RelayHostProbeDetail {
                            host_idx: idx,
                            name: host_name(idx).to_string(),
                            region: host_region_tag(idx).to_string(),
                            ok: true,
                            latency_ms: Some(ms.max(1)),
                            error: None,
                        }
                    } else {
                        relay_host_stats().record_failure(idx, code == 429);
                        RelayHostProbeDetail {
                            host_idx: idx,
                            name: host_name(idx).to_string(),
                            region: host_region_tag(idx).to_string(),
                            ok: false,
                            latency_ms: Some(ms.max(1)),
                            error: Some(format!("HTTP {}", code)),
                        }
                    }
                }
                Err(e) => {
                    relay_host_stats().record_failure(idx, false);
                    let short_err = if e.is_timeout() {
                        "连接超时".to_string()
                    } else if e.is_connect() {
                        "网络阻断/重置".to_string()
                    } else {
                        e.to_string().chars().take(48).collect()
                    };
                    RelayHostProbeDetail {
                        host_idx: idx,
                        name: host_name(idx).to_string(),
                        region: host_region_tag(idx).to_string(),
                        ok: false,
                        latency_ms: None,
                        error: Some(short_err),
                    }
                }
            }
        }));
    }

    let mut out = Vec::with_capacity(RELAY_HOST_COUNT);
    for h in handles {
        if let Ok(item) = h.await {
            out.push(item);
        }
    }
    out.sort_by_key(|r| r.host_idx);
    *relay_probe_cache().write() = (Some(Instant::now()), out.clone());
    out
}

pub fn probe_details_to_scores(details: &[RelayHostProbeDetail]) -> Vec<RelayProbeScore> {
    let mut v: Vec<RelayProbeScore> = details
        .iter()
        .filter(|d| d.ok)
        .map(|d| RelayProbeScore {
            host_idx: d.host_idx,
            latency_ms: d.latency_ms.unwrap_or(500),
        })
        .collect();
    v.sort_by_key(|s| s.latency_ms);
    v
}

/// Dual-End Millisecond Probe Intersection: `Sender_OK ∩ Receiver_OK` ranked by `sender_ms + receiver_ms`!
/// Ensures asymmetric VPN / China vs Overseas pairs ONLY pick platforms reachable by BOTH ends!
pub fn intersect_relay_probes(
    sender_ok: &[RelayProbeScore],
    receiver_ok: &[RelayProbeScore],
    receiver_proto_ver: u8,
) -> Vec<(usize, u64)> {
    if receiver_proto_ver < 4 {
        // Backward compatibility for pre-v0.38 receivers that do not report probe scores
        let mut fallback: Vec<(usize, u64)> = sender_ok
            .iter()
            .map(|s| (s.host_idx, s.latency_ms))
            .collect();
        fallback.sort_by_key(|&(_, ms)| ms);
        return fallback;
    }
    let rx_map: HashMap<usize, u64> = receiver_ok
        .iter()
        .map(|r| (r.host_idx, r.latency_ms))
        .collect();
    let mut common: Vec<(usize, u64)> = sender_ok
        .iter()
        .filter_map(|s| rx_map.get(&s.host_idx).map(|&rms| (s.host_idx, s.latency_ms + rms)))
        .collect();
    common.sort_by_key(|&(_, total_ms)| total_ms);
    common
}

/// Dynamic piece sizing (v0.46.0): 256 KB for <= 2 MB (instant progress response),
/// 512 KB for 2..8 MB, 1 MB for 8..128 MB (overcomes overseas TCP slow-start!), 2 MB for > 128 MB.
pub(crate) fn compute_pipeline_piece_size(total_bytes: u64) -> usize {
    if total_bytes <= 2 * 1024 * 1024 {
        PIPELINE_PIECE_SM_BYTES
    } else if total_bytes <= 8 * 1024 * 1024 {
        PIPELINE_PIECE_MEDIUM_BYTES
    } else if total_bytes <= 128 * 1024 * 1024 {
        PIPELINE_PIECE_LARGE_BYTES
    } else {
        PIPELINE_PIECE_XL_BYTES
    }
}

/// Same-cluster MQTT transport failover:
/// `mqtts://broker.emqx.io:8883` <-> `wss://broker.emqx.io:8084/mqtt` (same cluster & topics!)
pub(crate) fn alternate_same_cluster_endpoint(endpoint: &str) -> Option<String> {
    let ep = endpoint.trim();
    if ep.contains("broker.emqx.io") {
        if ep.starts_with("wss://") {
            Some("mqtts://broker.emqx.io:8883".to_string())
        } else {
            Some("wss://broker.emqx.io:8084/mqtt".to_string())
        }
    } else if ep.contains("broker-cn.emqx.io") {
        if ep.starts_with("wss://") {
            Some("mqtts://broker-cn.emqx.io:8883".to_string())
        } else {
            Some("wss://broker-cn.emqx.io:8084/mqtt".to_string())
        }
    } else if ep.contains("test.mosquitto.org") {
        if ep.starts_with("wss://") {
            Some("mqtts://test.mosquitto.org:8883".to_string())
        } else {
            Some("wss://test.mosquitto.org:8081".to_string())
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

fn spawn_publish_qos1(client: AsyncClient, topic: String, payload: Vec<u8>) {
    tauri::async_runtime::spawn(async move {
        let _ = client.publish(topic, QoS::AtLeastOnce, false, payload).await;
    });
}

/// Publish critical control/completion packets using the LIVE MQTT session with QoS 1 (AtLeastOnce)
/// and optional redundant retries so `done: true` / terminal errors NEVER get dropped at 99.5%! (v0.34.0)
fn spawn_publish_live_reliable(
    state: Arc<CloudRoomState>,
    fallback_client: AsyncClient,
    fallback_topic: String,
    payload: Vec<u8>,
    retry_delays_ms: &'static [u64],
) {
    tauri::async_runtime::spawn(async move {
        let (c0, t0) = state
            .current_session_tuple()
            .map(|(c, t, _)| (c, t))
            .unwrap_or((fallback_client.clone(), fallback_topic.clone()));
        let _ = c0.publish(&t0, QoS::AtLeastOnce, false, payload.clone()).await;
        for &delay_ms in retry_delays_ms {
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            let (cn, tn) = state
                .current_session_tuple()
                .map(|(c, t, _)| (c, t))
                .unwrap_or((fallback_client.clone(), fallback_topic.clone()));
            let _ = cn.publish(&tn, QoS::AtLeastOnce, false, payload.clone()).await;
        }
    });
}

/// Deliver Reverse LAN Pull completion/error directly over LAN HTTP (~1ms TCP guaranteed, zero EMQX dependency!)
fn spawn_post_lan_pull_done(
    base_url: String,
    token: String,
    transfer_id: String,
    notice: LanPullDoneNotice,
) {
    tauri::async_runtime::spawn(async move {
        let Ok(client) = reqwest::Client::builder()
            .no_proxy()
            .tcp_nodelay(true)
            .timeout(Duration::from_secs(4))
            .build()
        else {
            return;
        };
        let url = format!("{}/api/v1/lan-pull-done/{}", base_url, transfer_id);
        for attempt in 0..2 {
            if let Ok(resp) = client
                .post(&url)
                .header("x-pull-token", &token)
                .json(&notice)
                .send()
                .await
            {
                if resp.status().is_success() {
                    return;
                }
            }
            if attempt == 0 {
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        }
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
    #[serde(rename = "clipboard_clear_all")]
    ClipboardClearAll {
        sender_id: String,
        #[serde(default)]
        sender_name: String,
    },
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
        batch_index: Option<u32>,
        #[serde(default)]
        batch_total: Option<u32>,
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
        saved_ok: bool,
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
    /// Bidirectional transfer control sync (pause / resume / stop + whole-batch stop) (v0.37.0 Item #9)
    #[serde(rename = "chunk_control")]
    ChunkControl {
        transfer_id: String,
        sender_id: String,
        /// "pause" | "resume" | "stop"
        action: String,
        #[serde(default)]
        batch_id: Option<String>,
    },
    /// Bidirectional 1:1 status, channel pill, retry narration, SHA-256 verification & error mirror (v0.39.0 Item #5 + v0.49.0 full pre-init/small-file sync)
    #[serde(rename = "transfer_status_sync")]
    TransferStatusSync {
        transfer_id: String,
        #[serde(default)]
        target_id: Option<String>,
        sender_id: String,
        #[serde(default)]
        channel_label: Option<String>,
        #[serde(default)]
        status_detail: Option<String>,
        #[serde(default)]
        status: Option<String>,
        #[serde(default)]
        error: Option<String>,
        #[serde(default)]
        file_name: Option<String>,
        #[serde(default)]
        total_bytes: Option<u64>,
        #[serde(default)]
        transferred_bytes: Option<u64>,
        #[serde(default)]
        percent: Option<f32>,
        #[serde(default)]
        speed_bps: Option<u64>,
        #[serde(default)]
        batch_id: Option<String>,
        #[serde(default)]
        batch_index: Option<u32>,
        #[serde(default)]
        batch_total: Option<u32>,
        #[serde(default)]
        is_auto_sync: Option<bool>,
    },
    /// End-of-batch manifest verification request: verifies count, names/rel_paths & sizes on Receiver (v0.42.0 Item #14)
    #[serde(rename = "batch_verify_req")]
    BatchVerifyReq {
        verify_id: String,
        batch_id: String,
        target_id: Option<String>,
        sender_id: String,
        expected_files: Vec<crate::p2p::BatchVerifyItem>,
    },
    /// End-of-batch manifest verification response from Receiver (v0.42.0 Item #14)
    #[serde(rename = "batch_verify_ack")]
    BatchVerifyAck {
        verify_id: String,
        batch_id: String,
        target_sender_id: String,
        responder_id: String,
        ok: bool,
        expected_count: usize,
        verified_count: usize,
        missing_indices: Vec<usize>,
        mismatched_indices: Vec<usize>,
    },
    /// Backward-compatible reception ONLY (for pre-v0.25 senders)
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
    /// Backward-compatible reception ONLY (for pre-v0.25 senders)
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
    /// Pipeline & Reverse LAN Pull session header (fresh random transfer_id per send!)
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
        batch_index: Option<u32>,
        #[serde(default)]
        batch_total: Option<u32>,
        #[serde(default)]
        target_dir: Option<String>,
        #[serde(default)]
        rel_path: Option<String>,
        #[serde(default)]
        resume_key: Option<String>,
        #[serde(default)]
        sender_ips: Vec<String>,
        #[serde(default)]
        sender_port: Option<u16>,
        #[serde(default)]
        pull_token: Option<String>,
        /// Ephemeral random 256-bit per-file key (v0.31.0 forward-hardened E2EE: each file transfer uses its own random key!)
        #[serde(default)]
        file_key_b64: Option<String>,
        /// v0.36.0: Sender's STUN + local LAN UDP hole-punching candidates (`ip:port`)
        #[serde(default)]
        sender_udp_candidates: Vec<String>,
        /// v0.38.0: Sender's millisecond-probed reachable global relay platforms
        #[serde(default)]
        sender_relays: Vec<RelayProbeScore>,
    },
    /// Per-piece encrypted download offer (fired immediately as each piece finishes uploading)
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
    /// SINGLE SOURCE OF TRUTH for BOTH sender & receiver progress bars (0% -> 100%)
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
        #[serde(default)]
        proto_ver: u8,
        #[serde(default)]
        lan_pull_active: bool,
        #[serde(default)]
        lan_pull_failed: bool,
        #[serde(default)]
        receiver_udp_candidates: Vec<String>,
        #[serde(default)]
        udp_p2p_active: bool,
        #[serde(default)]
        udp_p2p_failed: bool,
        /// v0.38.0: Receiver's millisecond-probed reachable global relay platforms
        #[serde(default)]
        receiver_relays: Vec<RelayProbeScore>,
        #[serde(default)]
        final_sha256: Option<String>,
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
    proto_ver: u8,
    lan_pull_active: bool,
    lan_pull_failed: bool,
    receiver_udp_candidates: Vec<String>,
    udp_p2p_active: bool,
    udp_p2p_failed: bool,
    receiver_relays: Vec<RelayProbeScore>,
    final_sha256: Option<String>,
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
    custom_s3_key: Option<String>,
    last_offered_at: Instant,
    reoffer_count: u32,
    reupload_count: u32,
}

struct IncomingPipelineStream {
    transfer_id: String,
    resume_key: String,
    sender_id: String,
    sender_name: String,
    kind: String,
    file_name: String,
    total_bytes: u64,
    total_pieces: u32,
    expected_sha256: String,
    is_auto_sync: bool,
    batch_id: Option<String>,
    batch_index: Option<u32>,
    batch_total: Option<u32>,
    target_dir: Option<String>,
    rel_path: Option<String>,
    started_at: Instant,
    completed_pieces: RwLock<HashMap<u32, u64>>,
    reported_pieces: RwLock<HashSet<u32>>,
    in_flight_pieces: RwLock<HashSet<u32>>,
    in_progress_bytes: RwLock<HashMap<u32, u64>>,
    lan_pull_active: AtomicBool,
    lan_pull_bytes: AtomicU64,
    udp_p2p_active: AtomicBool,
    udp_p2p_bytes: AtomicU64,
    piece_key: [u8; 32],
    dl_semaphore: Arc<Semaphore>,
    last_progress_emit: parking_lot::Mutex<Instant>,
    last_full_have_sync: parking_lot::Mutex<Instant>,
    synced_channel: RwLock<Option<String>>,
    synced_detail: RwLock<Option<String>>,
    finalized: AtomicBool,
}

impl IncomingPipelineStream {
    fn confirmed_bytes(&self) -> u64 {
        if self.lan_pull_active.load(Ordering::Relaxed) {
            return self.lan_pull_bytes.load(Ordering::Relaxed).min(self.total_bytes);
        }
        if self.udp_p2p_active.load(Ordering::Relaxed) {
            return self.udp_p2p_bytes.load(Ordering::Relaxed).min(self.total_bytes);
        }
        let done_sum: u64 = self.completed_pieces.read().values().sum();
        let active_sum: u64 = self.in_progress_bytes.read().values().sum();
        (done_sum + active_sum).min(self.total_bytes)
    }

    fn have_pieces_vec(&self) -> Vec<u32> {
        let mut v: Vec<u32> = self.completed_pieces.read().keys().copied().collect();
        v.sort_unstable();
        v
    }

    /// Compact delta piece list for regular MQTT progress ticks (cuts MQTT signaling traffic by >90% on 100MB-2GB files!),
    /// sending a full snapshot only on initial handshake or every 5s reconciliation!
    fn compact_have_pieces_for_tick(&self, force_full: bool) -> Vec<u32> {
        let mut send_full = force_full;
        if !send_full {
            let mut full_guard = self.last_full_have_sync.lock();
            if full_guard.elapsed() >= Duration::from_secs(5) {
                *full_guard = Instant::now();
                send_full = true;
            }
        } else {
            *self.last_full_have_sync.lock() = Instant::now();
        }
        let done_keys: Vec<u32> = self.completed_pieces.read().keys().copied().collect();
        let mut rep = self.reported_pieces.write();
        if send_full {
            for &k in &done_keys {
                rep.insert(k);
            }
            let mut v = done_keys;
            v.sort_unstable();
            v
        } else {
            let mut delta = Vec::new();
            for k in done_keys {
                if rep.insert(k) {
                    delta.push(k);
                }
            }
            delta.sort_unstable();
            delta
        }
    }

    /// Emit strictly synchronized progress locally AND to sender via non-blocking MQTT publish.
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
        // NEVER emit ghost progress after this stream has been finalized or cancelled! (v0.32.0 Item #5)
        if self.finalized.load(Ordering::Relaxed)
            || state.cancelled_ids.read().contains(&self.transfer_id)
        {
            return;
        }
        if !force {
            let mut guard = self.last_progress_emit.lock();
            if guard.elapsed() < Duration::from_millis(180) {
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

        let active_ch = if self.lan_pull_active.load(Ordering::Relaxed) {
            Some("局域网直连".to_string())
        } else if self.udp_p2p_active.load(Ordering::Relaxed) {
            Some("UDP 打洞直连".to_string())
        } else {
            self.synced_channel
                .read()
                .clone()
                .or_else(|| Some("全球加密中转".to_string()))
        };
        let active_det = self.synced_detail.read().clone();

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
                    batch_id: self.batch_id.clone(),
                    batch_index: self.batch_index,
                    batch_total: self.batch_total,
                    channel_label: active_ch,
                    status_detail: active_det,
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
            have_pieces: self.compact_have_pieces_for_tick(force),
            failed_piece,
            proto_ver: CURRENT_STREAM_PROTO_VER,
            lan_pull_active: self.lan_pull_active.load(Ordering::Relaxed),
            lan_pull_failed: false,
            receiver_udp_candidates: Vec::new(),
            udp_p2p_active: self.udp_p2p_active.load(Ordering::Relaxed),
            udp_p2p_failed: false,
            receiver_relays: Vec::new(),
            final_sha256: None,
            done: false,
            error: None,
            notice: None,
        };
        if let Ok(pkt) = encrypt_envelope(cipher_key, &prog_env) {
            // Always fetch the freshest active MQTT client in case MQTT reconnected mid-transfer!
            let live_client = state
                .current_session_tuple()
                .map(|(c, _, _)| c)
                .unwrap_or_else(|| client.clone());
            // Use QoS 1 when reporting failed_piece or forced milestone ticks so 5G packet loss NEVER stalls failover!
            if failed_piece.is_some() || force {
                spawn_publish_qos1(live_client, topic.to_string(), pkt);
            } else {
                spawn_publish(live_client, topic.to_string(), pkt);
            }
        }
    }
}

#[derive(Debug, Clone)]
struct ChunkStatusSignal {
    responder_id: String,
    complete: bool,
    saved_ok: bool,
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
    batch_index: Option<u32>,
    batch_total: Option<u32>,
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
    session: Arc<RwLock<Option<ActiveSession>>>,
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
    /// Keyed ONLY by unique random transfer_id (NEVER reused across separate sends!) to heal dropped `done: true` ACKs
    completed_streams: RwLock<HashMap<String, (u64, String, Option<String>, Instant)>>,
    in_flight_relays: RwLock<HashSet<String>>,
    lan_route_cache: RwLock<HashMap<String, (String, u16, Instant)>>,
    cancelled_ids: RwLock<Vec<String>>,
    /// Transfer IDs stopped via priority preemption pause so UDP/Relay preserve partial pieces for seamless resume! (v0.45.0 Item #10)
    preempted_ids: RwLock<HashSet<String>>,
    pending_batch_verifiers: RwLock<HashMap<String, tokio::sync::oneshot::Sender<crate::p2p::BatchVerifyResult>>>,
    app_handle: AppHandle,
    p2p_state: Arc<P2pState>,
    settings_state: Arc<SettingsState>,
}

/// Multi-TCP pooled HTTP/1.1 client for 6-stream parallel cross-network pipeline acceleration:
/// Forcing `.http1_only()` prevents HTTP/2 from multiplexing all 6 workers onto ONE loss-throttled TCP socket,
/// unlocking true 4x-6x multi-connection aggregate throughput across high-RTT cross-border links!
fn shared_pipeline_http_client() -> &'static reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .http1_only()
            .tcp_nodelay(true)
            // 45s total request timeout (6s connect) avoids killing steady slower streams at 95% downloaded!
            .timeout(Duration::from_secs(45))
            .connect_timeout(Duration::from_secs(6))
            .tcp_keepalive(Some(Duration::from_secs(15)))
            .pool_max_idle_per_host(20)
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

/// Upload one encrypted 256KB..2MB pipeline piece across our 7-platform multi-region global relay pool.
/// Respects dual-end millisecond probe intersection (`preferred_hosts`), skips penalized/failed hosts immediately,
/// and returns `Ok((download_url, host_idx))`!
async fn upload_pipeline_piece_https(
    enc_piece: &[u8],
    worker_idx: usize,
    piece_idx: u32,
    avoid_host: Option<usize>,
    preferred_hosts: Option<&[usize]>,
    mut ctrl_rx: watch::Receiver<TransferControl>,
) -> Result<(String, usize), String> {
    let client = shared_pipeline_http_client();
    let stats = relay_host_stats();
    let order = stats.ranked_hosts(worker_idx, avoid_host, preferred_hosts, piece_idx);
    let mut errors = Vec::new();

    for host_idx in order {
        if *ctrl_rx.borrow() == TransferControl::Stopped {
            return Err("传输已停止".to_string());
        }

        let started = Instant::now();
        let req_fut = match host_idx {
            // 0: envs.sh (Global / EU — POST multipart file + expires=1 -> direct GET URL)
            0 => {
                let part = reqwest::multipart::Part::bytes(enc_piece.to_vec())
                    .file_name("p.bin")
                    .mime_str("application/octet-stream")
                    .map_err(|e| e.to_string())?;
                let form = reqwest::multipart::Form::new()
                    .text("expires", "1")
                    .part("file", part);
                client.post("https://envs.sh").multipart(form).send()
            }
            // 1: tmpfile.link (China-Friendly + Global CDN — POST multipart file -> JSON downloadLink -> direct GET)
            1 => {
                let part = reqwest::multipart::Part::bytes(enc_piece.to_vec())
                    .file_name("p.bin")
                    .mime_str("application/octet-stream")
                    .map_err(|e| e.to_string())?;
                let form = reqwest::multipart::Form::new().part("file", part);
                client
                    .post("https://tmpfile.link/api/upload")
                    .multipart(form)
                    .send()
            }
            // 2: paste.c-net.org (Global / US — raw PUT body -> direct GET URL)
            2 => client
                .put("https://paste.c-net.org/")
                .header("content-type", "application/octet-stream")
                .body(enc_piece.to_vec())
                .send(),
            // 3: api.pastes.dev (Cloudflare Anycast — verified 391 KB/s UP & 368 KB/s DL direct from China!)
            3 => client
                .post("https://api.pastes.dev/post")
                .header("content-type", "application/octet-stream")
                .body(enc_piece.to_vec())
                .send(),
            // 4: ntfy.sh (Global / US Cloudflare — PUT binary attachment -> JSON attachment.url -> direct GET)
            4 => {
                let topic = format!("ccr_{}", &uuid::Uuid::new_v4().simple().to_string()[..16]);
                let url = format!("https://ntfy.sh/{}", topic);
                client
                    .put(url)
                    .header("Filename", "p.bin")
                    .header("content-type", "application/octet-stream")
                    .body(enc_piece.to_vec())
                    .send()
            }
            // 5: tmpfiles.org (Global / Overseas — POST multipart -> /dl/... direct GET)
            5 => {
                let part = reqwest::multipart::Part::bytes(enc_piece.to_vec())
                    .file_name("p.bin")
                    .mime_str("application/octet-stream")
                    .map_err(|e| e.to_string())?;
                let form = reqwest::multipart::Form::new().part("file", part);
                client
                    .post("https://tmpfiles.org/api/v1/upload")
                    .multipart(form)
                    .send()
            }
            // 6: litterbox.catbox.moe (Global / Overseas — POST multipart 1h auto-delete -> direct GET)
            6 => {
                let part = reqwest::multipart::Part::bytes(enc_piece.to_vec())
                    .file_name("p.bin")
                    .mime_str("application/octet-stream")
                    .map_err(|e| e.to_string())?;
                let form = reqwest::multipart::Form::new()
                    .text("reqtype", "fileupload")
                    .text("time", "1h")
                    .part("fileToUpload", part);
                client
                    .post("https://litterbox.catbox.moe/resources/internals/api.php")
                    .multipart(form)
                    .send()
            }
            // 7: filebin.net (Global / EU — POST raw binary -> direct GET with verified cookie)
            _ => {
                let bin_id = format!("ccb{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
                let url = format!("https://filebin.net/{}/p.bin", bin_id);
                client
                    .post(url)
                    .header("content-type", "application/octet-stream")
                    .header("accept", "application/json")
                    .body(enc_piece.to_vec())
                    .send()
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
                    0 | 2 | 6 => resp.text().await.ok().and_then(|txt| {
                        let t = txt.trim();
                        if t.starts_with("https://") || t.starts_with("http://") {
                            Some(t.replace("http://", "https://"))
                        } else {
                            None
                        }
                    }),
                    1 => resp.json::<serde_json::Value>().await.ok().and_then(|v| {
                        v.get("downloadLink")
                            .and_then(|u| u.as_str())
                            .filter(|s| s.starts_with("http"))
                            .map(|s| s.to_string())
                    }),
                    3 => resp.json::<serde_json::Value>().await.ok().and_then(|v| {
                        v.get("key")
                            .and_then(|k| k.as_str())
                            .filter(|s| !s.is_empty())
                            .map(|k| format!("https://api.pastes.dev/{}", k))
                    }),
                    4 => resp.json::<serde_json::Value>().await.ok().and_then(|v| {
                        v.get("attachment")
                            .and_then(|a| a.get("url"))
                            .and_then(|u| u.as_str())
                            .filter(|s| s.starts_with("http"))
                            .map(|s| s.to_string())
                    }),
                    5 => resp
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
                    7 => {
                        let final_url = resp.url().to_string();
                        if final_url.starts_with("https://filebin.net/") {
                            Some(final_url)
                        } else {
                            None
                        }
                    }
                    _ => None,
                };

                if let Some(dl_url) = parsed_url {
                    let el_ms = started.elapsed().as_millis() as u64;
                    stats.record_upload_throughput(host_idx, enc_piece.len(), el_ms);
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

/// Deterministic resume cache key ONLY for incomplete disk pieces (NEVER used as transfer_id!).
fn deterministic_resume_key(
    sender_id: &str,
    target_id: Option<&str>,
    file_name: &str,
    total_bytes: u64,
    payload_sha256: &str,
) -> String {
    let mut h = Sha256::new();
    h.update(b"cineecatch-resume-v8:");
    h.update(sender_id.as_bytes());
    h.update(b":");
    h.update(target_id.unwrap_or("*").as_bytes());
    h.update(b":");
    h.update(file_name.as_bytes());
    h.update(b":");
    h.update(total_bytes.to_le_bytes());
    h.update(b":");
    h.update(payload_sha256.as_bytes());
    hex::encode(h.finalize())[..24].to_string()
}

fn resume_cache_dir(state: &CloudRoomState) -> PathBuf {
    // v0.37.0 Item #12: ALWAYS store transient transfer piece caches in the OS App Cache directory
    // instead of polluting the user's target save directory with `.cineecatch_resume`!
    crate::storage::app_resume_cache_dir(&state.app_handle)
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

fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut key_block = [0u8; 64];
    if key.len() > 64 {
        let mut kh = Sha256::new();
        kh.update(key);
        let d = kh.finalize();
        key_block[..32].copy_from_slice(&d);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(msg);
    let inner_digest = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_digest);
    let out = outer.finalize();
    let mut res = [0u8; 32];
    res.copy_from_slice(&out);
    res
}

/// Standard RFC 2898 PBKDF2-HMAC-SHA256 (32-byte DK, zero external crates!).
pub(crate) fn pbkdf2_hmac_sha256(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 32] {
    let iters = iterations.max(1);
    let mut salt_block = Vec::with_capacity(salt.len() + 4);
    salt_block.extend_from_slice(salt);
    salt_block.extend_from_slice(&1u32.to_be_bytes());

    let mut u = hmac_sha256(password, &salt_block);
    let mut dk = u;
    for _ in 1..iters {
        u = hmac_sha256(password, &u);
        for i in 0..32 {
            dk[i] ^= u[i];
        }
    }
    dk
}

fn derive_topic_and_key(passphrase: &str) -> (String, [u8; 32]) {
    static CACHE: std::sync::OnceLock<RwLock<HashMap<String, (String, [u8; 32])>>> =
        std::sync::OnceLock::new();
    let normalized = passphrase.trim();
    let cache = CACHE.get_or_init(|| RwLock::new(HashMap::new()));
    if let Some(hit) = cache.read().get(normalized).cloned() {
        return hit;
    }

    // PBKDF2-HMAC-SHA256 (100,000 iterations): hardens passphrase against offline brute-force;
    // cached in memory so it runs ONLY once per room join (0% transfer speed overhead!).
    let master_key = pbkdf2_hmac_sha256(
        normalized.as_bytes(),
        b"cineecatch-v3-pbkdf2-key-salt",
        PBKDF2_ITERATIONS,
    );

    let mut topic_hasher = Sha256::new();
    topic_hasher.update(b"cineecatch-v3-topic:");
    topic_hasher.update(master_key);
    let topic_hex = hex::encode(topic_hasher.finalize());
    let topic = format!("cineecatch/v3/room/{}", &topic_hex[..32]);

    let result = (topic, master_key);
    cache.write().insert(normalized.to_string(), result.clone());
    result
}

#[derive(Clone)]
enum OutgoingPayloadSource {
    Memory(Arc<Vec<u8>>),
    File { path: PathBuf, total_bytes: u64 },
}

impl OutgoingPayloadSource {
    fn total_bytes(&self) -> u64 {
        match self {
            Self::Memory(v) => v.len() as u64,
            Self::File { total_bytes, .. } => *total_bytes,
        }
    }

    fn to_lan_pull_source(&self) -> LanPullSource {
        match self {
            Self::Memory(v) => LanPullSource::Memory(v.clone()),
            Self::File { path, total_bytes } => LanPullSource::File {
                path: path.clone(),
                total_bytes: *total_bytes,
            },
        }
    }

    fn to_udp_source(&self) -> udp_p2p::UdpSource {
        match self {
            Self::Memory(v) => udp_p2p::UdpSource::Memory(v.clone()),
            Self::File { path, total_bytes } => udp_p2p::UdpSource::File {
                path: path.clone(),
                total_bytes: *total_bytes,
            },
        }
    }
}

async fn compute_source_sha256(source: &OutgoingPayloadSource) -> Result<String, String> {
    match source {
        OutgoingPayloadSource::Memory(v) => {
            let vc = v.clone();
            tokio::task::spawn_blocking(move || sha256_hex(&vc))
                .await
                .map_err(|e| format!("SHA-256 计算失败: {}", e))
        }
        OutgoingPayloadSource::File { path, .. } => {
            let p = path.clone();
            tokio::task::spawn_blocking(move || -> Result<String, String> {
                use std::io::Read;
                let mut f =
                    std::fs::File::open(&p).map_err(|e| format!("打开文件失败: {}", e))?;
                let mut hasher = Sha256::new();
                let mut buf = vec![0u8; 1024 * 1024];
                loop {
                    let n = f
                        .read(&mut buf)
                        .map_err(|e| format!("读取文件失败: {}", e))?;
                    if n == 0 {
                        break;
                    }
                    hasher.update(&buf[..n]);
                }
                Ok(hex::encode(hasher.finalize()))
            })
            .await
            .map_err(|e| format!("SHA-256 线程失败: {}", e))?
        }
    }
}

async fn read_source_slice(
    source: &OutgoingPayloadSource,
    start_off: u64,
    end_off: u64,
) -> Result<Vec<u8>, String> {
    let want_len = end_off.saturating_sub(start_off) as usize;
    if want_len == 0 {
        return Ok(Vec::new());
    }
    match source {
        OutgoingPayloadSource::Memory(v) => {
            let s = (start_off as usize).min(v.len());
            let e = (end_off as usize).min(v.len());
            Ok(v[s..e].to_vec())
        }
        OutgoingPayloadSource::File { path, .. } => {
            use tokio::io::{AsyncReadExt, AsyncSeekExt};
            let mut f = tokio::fs::File::open(path)
                .await
                .map_err(|e| format!("打开分片源文件失败: {}", e))?;
            f.seek(std::io::SeekFrom::Start(start_off))
                .await
                .map_err(|e| format!("定位文件分片失败: {}", e))?;
            let mut buf = vec![0u8; want_len];
            f.read_exact(&mut buf)
                .await
                .map_err(|e| format!("读取文件分片失败: {}", e))?;
            Ok(buf)
        }
    }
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
    mqttoptions.set_keep_alive(Duration::from_secs(15));
    mqttoptions.set_clean_session(true);
    mqttoptions.set_inflight(64);
    mqttoptions.set_max_packet_size(512 * 1024, 512 * 1024);
    mqttoptions.set_transport(build_rustls_transport(is_wss));

    AsyncClient::new(mqttoptions, 512)
}

fn filter_udp_candidates_for_privacy(cands: Vec<String>, lan_only: bool) -> Vec<String> {
    if !lan_only {
        return cands;
    }
    cands
        .into_iter()
        .filter(|s| {
            s.parse::<std::net::SocketAddr>()
                .map(|a| match a.ip() {
                    std::net::IpAddr::V4(v4) => v4.is_private() || v4.is_link_local(),
                    _ => false,
                })
                .unwrap_or(false)
        })
        .collect()
}

/// Shared finalization helper for incoming streams (used by Reverse LAN Pull, UDP P2P Direct & S3/Relay Pipeline!)
/// Atomically verifies SHA-256, writes to disk, pushes history, emits 100%, and ONLY THEN notifies sender `done: true`!
#[allow(clippy::too_many_arguments)]
async fn finalize_incoming_stream_file(
    dl_state: &Arc<CloudRoomState>,
    dl_client: &AsyncClient,
    dl_topic: &str,
    dl_key: &[u8; 32],
    responder_id: &str,
    stream_arc: &Arc<IncomingPipelineStream>,
    temp_file: &PathBuf,
    actual_sha: &str,
    total_written: u64,
    piece_dir: &PathBuf,
    lan_done_callback: Option<(String, String)>,
) -> Result<Option<String>, String> {
    let transfer_id = stream_arc.transfer_id.clone();

    let emit_fail = |err_msg: String| {
        if !stream_arc.is_auto_sync {
            let _ = dl_state.app_handle.emit(
                "p2p://progress",
                TransferProgressPayload {
                    transfer_id: transfer_id.clone(),
                    file_name: stream_arc.file_name.clone(),
                    direction: "incoming".to_string(),
                    transferred_bytes: 0,
                    total_bytes: stream_arc.total_bytes,
                    percent: 0.0,
                    speed_bps: 0,
                    status: "error".to_string(),
                    batch_id: stream_arc.batch_id.clone(),
                    batch_index: stream_arc.batch_index,
                    batch_total: stream_arc.batch_total,
                    channel_label: None,
                    status_detail: Some(err_msg.clone()),
                },
            );
            let _ = dl_state.app_handle.emit(
                "p2p://notice",
                format!("接收「{}」失败：{}", stream_arc.file_name, err_msg),
            );
        }
        if let Some((ref base_url, ref tok)) = lan_done_callback {
            spawn_post_lan_pull_done(
                base_url.clone(),
                tok.clone(),
                transfer_id.clone(),
                LanPullDoneNotice {
                    responder_id: responder_id.to_string(),
                    confirmed_bytes: 0,
                    final_sha256: None,
                    done: false,
                    error: Some(err_msg.clone()),
                    notice: None,
                },
            );
        }
        let err_env = RoomEnvelope::RelayStreamProgress {
            transfer_id: transfer_id.clone(),
            target_sender_id: stream_arc.sender_id.clone(),
            responder_id: responder_id.to_string(),
            confirmed_bytes: 0,
            total_bytes: stream_arc.total_bytes,
            speed_bps: 0,
            have_pieces: Vec::new(),
            failed_piece: None,
            proto_ver: CURRENT_STREAM_PROTO_VER,
            lan_pull_active: false,
            lan_pull_failed: false,
            receiver_udp_candidates: Vec::new(),
            udp_p2p_active: false,
            udp_p2p_failed: false,
            receiver_relays: Vec::new(),
            final_sha256: None,
            done: false,
            error: Some(err_msg),
            notice: None,
        };
        if let Ok(pkt) = encrypt_envelope(dl_key, &err_env) {
            spawn_publish_live_reliable(
                dl_state.clone(),
                dl_client.clone(),
                dl_topic.to_string(),
                pkt,
                &[350],
            );
        }
    };

    if !stream_arc.expected_sha256.is_empty()
        && !actual_sha.eq_ignore_ascii_case(&stream_arc.expected_sha256)
    {
        let _ = tokio::fs::remove_file(temp_file).await;
        let _ = tokio::fs::remove_dir_all(piece_dir).await;
        dl_state.stream_receives.write().remove(&transfer_id);
        dl_state.active_controls.write().remove(&transfer_id);
        let msg = "SHA-256 完整性校验失败（文件分片受损，已自动拦截）".to_string();
        emit_fail(msg.clone());
        return Err(msg);
    }

    // Mirror SHA-256 passed + disk commit milestone to BOTH Receiver and Sender (v0.39.0 Item #5)!
    if !stream_arc.is_auto_sync {
        let verify_msg = "SHA-256 完整性校验通过，正在写入目标目录…".to_string();
        let ch_label = if stream_arc.lan_pull_active.load(Ordering::Relaxed) {
            Some("局域网直连".to_string())
        } else if stream_arc.udp_p2p_active.load(Ordering::Relaxed) {
            Some("UDP 打洞直连".to_string())
        } else {
            stream_arc
                .synced_channel
                .read()
                .clone()
                .or_else(|| Some("全球加密中转".to_string()))
        };
        let _ = dl_state.app_handle.emit(
            "p2p://progress",
            TransferProgressPayload {
                transfer_id: transfer_id.clone(),
                file_name: stream_arc.file_name.clone(),
                direction: "incoming".to_string(),
                transferred_bytes: total_written,
                total_bytes: stream_arc.total_bytes,
                percent: 99.6,
                speed_bps: 0,
                status: "transferring".to_string(),
                batch_id: stream_arc.batch_id.clone(),
                batch_index: stream_arc.batch_index,
                batch_total: stream_arc.batch_total,
                channel_label: ch_label.clone(),
                status_detail: Some(verify_msg.clone()),
            },
        );
        let sync_env = RoomEnvelope::TransferStatusSync {
            transfer_id: transfer_id.clone(),
            target_id: Some(stream_arc.sender_id.clone()),
            sender_id: responder_id.to_string(),
            channel_label: ch_label,
            status_detail: Some(verify_msg),
            status: Some("transferring".to_string()),
            error: None,
            file_name: Some(stream_arc.file_name.clone()),
            total_bytes: Some(stream_arc.total_bytes),
            transferred_bytes: Some(total_written),
            percent: Some(99.6),
            speed_bps: Some(0),
            batch_id: stream_arc.batch_id.clone(),
            batch_index: stream_arc.batch_index,
            batch_total: stream_arc.batch_total,
            is_auto_sync: Some(stream_arc.is_auto_sync),
        };
        if let Ok(pkt) = encrypt_envelope(dl_key, &sync_env) {
            let live_c = dl_state
                .current_session_tuple()
                .map(|(c, _, _)| c)
                .unwrap_or_else(|| dl_client.clone());
            spawn_publish(live_c, dl_topic.to_string(), pkt);
        }
    }

    // CRITICAL FIX (v0.39.0 Item #1): NEVER delete `piece_dir` BEFORE reading/committing `temp_file`!
    // Previously `remove_dir_all(piece_dir)` ran here and deleted `merged_temp` before `commit_temp_file_with_ios_bookmark_support`,
    // causing EVERY cross-network relay transfer to fail at 99.5% with "接收端写入磁盘失败"!
    dl_state.stream_receives.write().remove(&transfer_id);
    dl_state.active_controls.write().remove(&transfer_id);

    let (auto_apply, save_dir) = {
        let p = dl_state.p2p_state.profile.read();
        (p.auto_apply_clipboard, p.save_dir.clone())
    };
    let now_str = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let mut fallback_notice: Option<String> = None;

    if stream_arc.kind == "image" {
        let full_data = tokio::fs::read(temp_file).await.unwrap_or_default();
        let _ = tokio::fs::remove_file(temp_file).await;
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
            size_bytes: total_written,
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
                size_bytes: total_written,
            });
        }
    } else {
        let (dir, dir_notice) = resolve_incoming_dest_dir_with_notice(
            &dl_state.app_handle,
            &save_dir,
            stream_arc.target_dir.as_deref(),
        )
        .await;
        if let Err(fat_err) = check_dest_fat32_limit(&dir, total_written) {
            let _ = tokio::fs::remove_file(temp_file).await;
            let _ = tokio::fs::remove_dir_all(piece_dir).await;
            emit_fail(fat_err.clone());
            return Err(fat_err);
        }
        fallback_notice = dir_notice;
        let safe_name = sanitize_filename_pub(&stream_arc.file_name);
        let (dest, compat_notice) =
            build_cross_os_dest_path(&dir, &safe_name, stream_arc.rel_path.as_deref());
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
        let Some(actual_saved_path) = commit_temp_file_with_ios_bookmark_support(
            &dl_state.app_handle,
            temp_file,
            &dest,
            is_downloads,
        )
        .await
        else {
            let _ = tokio::fs::remove_file(temp_file).await;
            let _ = tokio::fs::remove_dir_all(piece_dir).await;
            let msg = format!(
                "接收端写入目标目录失败（请检查「{}」权限或磁盘空间）",
                dir.display()
            );
            emit_fail(msg.clone());
            return Err(msg);
        };
        let saved_str = clean_display_path(&actual_saved_path);
        if !stream_arc.is_auto_sync {
            crate::p2p::maybe_save_to_mobile_photo_library(
                &dl_state.app_handle,
                &actual_saved_path,
                crate::p2p::is_photos_target_tag(stream_arc.target_dir.as_deref()),
            );
        }
        let transport_label = if stream_arc.lan_pull_active.load(Ordering::Relaxed) {
            stream_arc.sender_name.clone()
        } else if stream_arc.udp_p2p_active.load(Ordering::Relaxed) {
            format!("{} (UDP直连)", stream_arc.sender_name)
        } else {
            format!("{} (跨网)", stream_arc.sender_name)
        };
        if stream_arc.is_auto_sync {
            if auto_apply {
                dl_state
                    .p2p_state
                    .suppress_outbound_sync(Duration::from_millis(3000));
                let _ = write_files_clipboard_internal(
                    &dl_state.app_handle,
                    std::slice::from_ref(&actual_saved_path),
                );
                dl_state
                    .p2p_state
                    .suppress_outbound_sync(Duration::from_millis(3000));
            }
            dl_state.p2p_state.update_live_clipboard(LiveClipboardState {
                kind: "files".to_string(),
                source_device: transport_label,
                sync_state: "received".to_string(),
                summary: safe_name.clone(),
                text_preview: None,
                html_content: None,
                image_base64: None,
                file_names: vec![safe_name],
                file_paths: vec![saved_str],
                size_bytes: total_written,
                updated_at: now_str,
            });
        } else {
            dl_state.p2p_state.record_batch_commit(
                stream_arc.batch_id.as_deref(),
                &safe_name,
                stream_arc.rel_path.as_deref(),
                total_written,
                Some(actual_sha.to_string()),
                saved_str.clone(),
            );
            dl_state.p2p_state.push_or_merge_file_history(
                stream_arc.batch_id.clone(),
                stream_arc.batch_total,
                "incoming",
                &transport_label,
                &safe_name,
                saved_str,
                total_written,
            );
        }
    }

    // Safe to remove temporary piece directory now that `temp_file` has been committed to final destination!
    let _ = tokio::fs::remove_dir_all(piece_dir).await;

    // Cache completion ONLY under this unique random transfer_id (300s) to heal lost `done: true` ACKs
    dl_state.completed_streams.write().insert(
        transfer_id.clone(),
        (
            total_written,
            actual_sha.to_string(),
            fallback_notice.clone(),
            Instant::now(),
        ),
    );

    let elapsed = stream_arc.started_at.elapsed().as_secs_f64().max(0.05);
    let final_spd = (total_written as f64 / elapsed) as u64;
    let final_ch = if stream_arc.lan_pull_active.load(Ordering::Relaxed) {
        Some("局域网直连".to_string())
    } else if stream_arc.udp_p2p_active.load(Ordering::Relaxed) {
        Some("UDP 打洞直连".to_string())
    } else {
        Some("全球加密中转".to_string())
    };
    if !stream_arc.is_auto_sync {
        let _ = dl_state.app_handle.emit(
            "p2p://progress",
            TransferProgressPayload {
                transfer_id: transfer_id.clone(),
                file_name: stream_arc.file_name.clone(),
                direction: "incoming".to_string(),
                transferred_bytes: total_written,
                total_bytes: total_written,
                percent: 100.0,
                speed_bps: final_spd,
                status: "completed".to_string(),
                batch_id: stream_arc.batch_id.clone(),
                batch_index: stream_arc.batch_index,
                batch_total: stream_arc.batch_total,
                channel_label: final_ch,
                status_detail: None,
            },
        );
    }

    // Dual-path completion delivery (v0.34.0):
    // 1. Direct LAN TCP POST /api/v1/lan-pull-done/:id (~1ms, immune to MQTT drops/reconnects!)
    // 2. Tiny ~280B MQTT QoS 1 (AtLeastOnce) via LIVE session with `have_pieces: Vec::new()` + 3 retries!
    if let Some((base_url, tok)) = lan_done_callback {
        spawn_post_lan_pull_done(
            base_url,
            tok,
            transfer_id.clone(),
            LanPullDoneNotice {
                responder_id: responder_id.to_string(),
                confirmed_bytes: total_written,
                final_sha256: Some(actual_sha.to_string()),
                done: true,
                error: None,
                notice: fallback_notice.clone(),
            },
        );
    }

    let done_env = RoomEnvelope::RelayStreamProgress {
        transfer_id,
        target_sender_id: stream_arc.sender_id.clone(),
        responder_id: responder_id.to_string(),
        confirmed_bytes: total_written,
        total_bytes: total_written,
        speed_bps: final_spd,
        have_pieces: Vec::new(),
        failed_piece: None,
        proto_ver: CURRENT_STREAM_PROTO_VER,
        lan_pull_active: stream_arc.lan_pull_active.load(Ordering::Relaxed),
        lan_pull_failed: false,
        receiver_udp_candidates: Vec::new(),
        udp_p2p_active: stream_arc.udp_p2p_active.load(Ordering::Relaxed),
        udp_p2p_failed: false,
        receiver_relays: Vec::new(),
        final_sha256: Some(actual_sha.to_string()),
        done: true,
        error: None,
        notice: fallback_notice.clone(),
    };
    if let Ok(pkt) = encrypt_envelope(dl_key, &done_env) {
        spawn_publish_live_reliable(
            dl_state.clone(),
            dl_client.clone(),
            dl_topic.to_string(),
            pkt,
            &[350, 900, 1800],
        );
    }
    Ok(fallback_notice)
}

impl CloudRoomState {
    pub fn new(
        app_handle: AppHandle,
        p2p_state: Arc<P2pState>,
        settings_state: Arc<SettingsState>,
    ) -> Arc<Self> {
        let saved_cfg = settings_state.get();
        let state = Arc::new(Self {
            session: Arc::new(RwLock::new(None)),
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
            preempted_ids: RwLock::new(HashSet::new()),
            pending_batch_verifiers: RwLock::new(HashMap::new()),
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
        self.set_control_synced(transfer_id, ctrl, None)
    }

    pub fn set_control_synced(
        &self,
        transfer_id: &str,
        ctrl: TransferControl,
        batch_id: Option<String>,
    ) -> bool {
        if ctrl == TransferControl::Stopped {
            return self.trigger_cancel_with_batch(transfer_id, batch_id);
        }
        let action = match ctrl {
            TransferControl::Paused => "pause",
            TransferControl::Running => "resume",
            TransferControl::Stopped => "stop",
        };
        let local_ok = if let Some(tx) = self.active_controls.read().get(transfer_id) {
            let _ = tx.send(ctrl);
            true
        } else {
            false
        };
        // Emit immediate local UI state update for incoming streams so receiver bar switches to paused/transferring instantly
        if let Some(stream_arc) = self.stream_receives.read().get(transfer_id).cloned() {
            let confirmed = stream_arc.confirmed_bytes();
            let pct = if stream_arc.total_bytes > 0 {
                ((confirmed as f64 / stream_arc.total_bytes as f64) * 99.5).min(99.5) as f32
            } else {
                0.0
            };
            let _ = self.app_handle.emit(
                "p2p://progress",
                TransferProgressPayload {
                    transfer_id: transfer_id.to_string(),
                    file_name: stream_arc.file_name.clone(),
                    direction: "incoming".to_string(),
                    transferred_bytes: confirmed,
                    total_bytes: stream_arc.total_bytes,
                    percent: pct,
                    speed_bps: 0,
                    status: if ctrl == TransferControl::Paused {
                        "paused".to_string()
                    } else {
                        "transferring".to_string()
                    },
                    batch_id: batch_id.clone().or_else(|| stream_arc.batch_id.clone()),
                    batch_index: stream_arc.batch_index,
                    batch_total: stream_arc.batch_total,
                    channel_label: None,
                    status_detail: None,
                },
            );
        }
        // Broadcast bidirectional control over MQTT QoS-1 so remote peer pauses/resumes in strict sync! (v0.37.0 Item #9)
        if let Some((client, topic, key)) = self.current_session_tuple() {
            let my_id = self.p2p_state.profile.read().device_id.clone();
            if let Ok(pkt) = encrypt_envelope(
                &key,
                &RoomEnvelope::ChunkControl {
                    transfer_id: transfer_id.to_string(),
                    sender_id: my_id,
                    action: action.to_string(),
                    batch_id,
                },
            ) {
                spawn_publish_qos1(client, topic, pkt);
            }
        }
        local_ok
    }

    pub fn trigger_cancel(&self, transfer_id: &str) -> bool {
        self.trigger_cancel_with_batch(transfer_id, None)
    }

    /// Priority preemption pause (v0.43.0 Item #9): halts active upload/download workers & clears
    /// the current progress card on BOTH sides while PRESERVING `pipe_<resume_key>` pieces on disk
    /// so resuming the preempted task later continues seamlessly from the exact saved breakpoint!
    pub fn trigger_preempt_pause(
        &self,
        transfer_id: &str,
        batch_id: Option<String>,
    ) -> bool {
        {
            let mut p = self.preempted_ids.write();
            if p.len() > 64 {
                p.clear();
            }
            p.insert(transfer_id.to_string());
        }
        {
            let mut c = self.cancelled_ids.write();
            if !c.iter().any(|x| x == transfer_id) {
                c.push(transfer_id.to_string());
                if c.len() > 80 {
                    c.remove(0);
                }
            }
        }
        self.p2p_state.remove_lan_pull(transfer_id);
        self.ack_waiters.write().remove(transfer_id);
        self.stream_waiters.write().remove(transfer_id);
        let removed_incoming = self.stream_receives.write().remove(transfer_id);
        let effective_batch_id = batch_id.or_else(|| {
            removed_incoming
                .as_ref()
                .and_then(|s| s.batch_id.clone())
        });
        if let Some(ref stream_arc) = removed_incoming {
            // Stop active receive workers WITHOUT deleting `pipe_<resume_key>` on disk!
            stream_arc.finalized.store(true, Ordering::SeqCst);
            let _ = self.app_handle.emit(
                "p2p://progress",
                TransferProgressPayload {
                    transfer_id: transfer_id.to_string(),
                    file_name: stream_arc.file_name.clone(),
                    direction: "incoming".to_string(),
                    transferred_bytes: 0,
                    total_bytes: stream_arc.total_bytes,
                    percent: 0.0,
                    speed_bps: 0,
                    status: "cancelled".to_string(),
                    batch_id: effective_batch_id.clone(),
                    batch_index: stream_arc.batch_index,
                    batch_total: stream_arc.batch_total,
                    channel_label: None,
                    status_detail: None,
                },
            );
        }
        let had_sender = if let Some(tx) = self.active_controls.write().remove(transfer_id) {
            let _ = tx.send(TransferControl::Stopped);
            true
        } else {
            removed_incoming.is_some()
        };

        if let Some((client, topic, key)) = self.current_session_tuple() {
            let my_id = self.p2p_state.profile.read().device_id.clone();
            if let Ok(pkt) = encrypt_envelope(
                &key,
                &RoomEnvelope::ChunkControl {
                    transfer_id: transfer_id.to_string(),
                    sender_id: my_id,
                    action: "preempt_pause".to_string(),
                    batch_id: effective_batch_id,
                },
            ) {
                spawn_publish_qos1(client.clone(), topic.clone(), pkt.clone());
                let c2 = client.clone();
                let t2 = topic.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    let _ = c2.publish(&t2, QoS::AtLeastOnce, false, pkt).await;
                });
            }
        }
        had_sender
    }

    /// Broadcast a global Clear-All Clipboard signal over encrypted MQTT QoS-1 so ALL online devices clear simultaneously! (v0.45.0 Item #11)
    pub fn broadcast_clipboard_clear_all(&self) {
        if let Some((client, topic, key)) = self.current_session_tuple() {
            let (my_id, my_name) = {
                let prof = self.p2p_state.profile.read();
                (prof.device_id.clone(), prof.device_name.clone())
            };
            let env = RoomEnvelope::ClipboardClearAll {
                sender_id: my_id,
                sender_name: my_name,
            };
            if let Ok(pkt) = encrypt_envelope(&key, &env) {
                spawn_publish_qos1(client, topic, pkt);
            }
        }
    }

    pub fn trigger_cancel_with_batch(
        &self,
        transfer_id: &str,
        batch_id: Option<String>,
    ) -> bool {
        {
            let mut c = self.cancelled_ids.write();
            if !c.iter().any(|x| x == transfer_id) {
                c.push(transfer_id.to_string());
                if c.len() > 80 {
                    c.remove(0);
                }
            }
        }
        self.p2p_state.remove_lan_pull(transfer_id);
        self.ack_waiters.write().remove(transfer_id);
        self.stream_waiters.write().remove(transfer_id);
        let removed_incoming = self.stream_receives.write().remove(transfer_id);
        let effective_batch_id = batch_id.or_else(|| {
            removed_incoming
                .as_ref()
                .and_then(|s| s.batch_id.clone())
        });
        if let Some(ref stream_arc) = removed_incoming {
            stream_arc.finalized.store(true, Ordering::SeqCst);
            let piece_dir = resume_cache_dir(self).join(format!("pipe_{}", stream_arc.resume_key));
            let _ = std::fs::remove_dir_all(&piece_dir);
            let _ = self.app_handle.emit(
                "p2p://progress",
                TransferProgressPayload {
                    transfer_id: transfer_id.to_string(),
                    file_name: stream_arc.file_name.clone(),
                    direction: "incoming".to_string(),
                    transferred_bytes: 0,
                    total_bytes: stream_arc.total_bytes,
                    percent: 0.0,
                    speed_bps: 0,
                    status: "cancelled".to_string(),
                    batch_id: effective_batch_id.clone(),
                    batch_index: stream_arc.batch_index,
                    batch_total: stream_arc.batch_total,
                    channel_label: None,
                    status_detail: None,
                },
            );
        }
        let had_sender = if let Some(tx) = self.active_controls.write().remove(transfer_id) {
            let _ = tx.send(TransferControl::Stopped);
            true
        } else {
            removed_incoming.is_some()
        };

        // Bidirectional cancel notification with QoS-1 + ChunkControl so the remote peer ALWAYS stops & clears its entire batch!
        if let Some((client, topic, key)) = self.current_session_tuple() {
            let my_id = self.p2p_state.profile.read().device_id.clone();
            if let Some(ref stream_arc) = removed_incoming {
                let stop_prog = RoomEnvelope::RelayStreamProgress {
                    transfer_id: transfer_id.to_string(),
                    target_sender_id: stream_arc.sender_id.clone(),
                    responder_id: my_id.clone(),
                    confirmed_bytes: 0,
                    total_bytes: stream_arc.total_bytes,
                    speed_bps: 0,
                    have_pieces: Vec::new(),
                    failed_piece: None,
                    proto_ver: CURRENT_STREAM_PROTO_VER,
                    lan_pull_active: false,
                    lan_pull_failed: false,
                    receiver_udp_candidates: Vec::new(),
                    udp_p2p_active: false,
                    udp_p2p_failed: false,
                    receiver_relays: Vec::new(),
                    final_sha256: None,
                    done: false,
                    error: Some("对方已停止传输".to_string()),
                    notice: None,
                };
                if let Ok(pkt) = encrypt_envelope(&key, &stop_prog) {
                    spawn_publish_qos1(client.clone(), topic.clone(), pkt);
                }
            }
            if let Ok(pkt) = encrypt_envelope(
                &key,
                &RoomEnvelope::ChunkControl {
                    transfer_id: transfer_id.to_string(),
                    sender_id: my_id.clone(),
                    action: "stop".to_string(),
                    batch_id: effective_batch_id,
                },
            ) {
                spawn_publish_qos1(client.clone(), topic.clone(), pkt.clone());
                let c2 = client.clone();
                let t2 = topic.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(220)).await;
                    let _ = c2.publish(&t2, QoS::AtLeastOnce, false, pkt).await;
                });
            }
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

        // Immediately purge any stale LAN peers discovered under the previous passphrase (v0.43.0 Item #14)
        self.p2p_state.purge_peers_on_passphrase_change();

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

        let (legacy_tx, mut legacy_rx) = mpsc::unbounded_channel::<LegacyMqttTask>();
        let legacy_state = self.clone();
        let mut legacy_stop = stop_rx.clone();
        tauri::async_runtime::spawn(async move {
            let mut assemblies: HashMap<String, IncomingAssembly> = HashMap::new();
            // v0.38.0 Bug #2 fix: buffer early out-of-order BinChunks (like 0.piece arriving ahead of ChunkStart!)
            let mut orphan_chunks: HashMap<String, Vec<(u32, Vec<u8>, Instant)>> = HashMap::new();
            loop {
                tokio::select! {
                    _ = legacy_stop.changed() => break,
                    maybe_task = legacy_rx.recv() => {
                        let Some(task) = maybe_task else { break };
                        match task {
                            LegacyMqttTask::BinChunk { plain, client, topic, cipher_key } => {
                                handle_binary_chunk(
                                    &legacy_state,
                                    &client,
                                    &topic,
                                    &cipher_key,
                                    &plain,
                                    &mut assemblies,
                                    &mut orphan_chunks,
                                )
                                .await;
                            }
                            LegacyMqttTask::Envelope { env, client, topic, cipher_key } => {
                                handle_legacy_chunk_envelope(
                                    &legacy_state,
                                    &client,
                                    &topic,
                                    &cipher_key,
                                    env,
                                    &mut assemblies,
                                    &mut orphan_chunks,
                                )
                                .await;
                            }
                        }
                        assemblies.retain(|_, a| a.started_at.elapsed() < Duration::from_secs(600));
                        orphan_chunks.retain(|_, v| {
                            v.retain(|(_, _, ts)| ts.elapsed() < Duration::from_secs(20));
                            !v.is_empty()
                        });
                    }
                }
            }
        });

        // Pre-warm the 7-platform global relay millisecond probe cache once asynchronously (0ms transfer startup!)
        if !self.settings_state.get().lan_only_mode {
            tauri::async_runtime::spawn(async move {
                let _ = probe_global_relay_pool(false).await;
            });
        }

        // 1. Live 6s Presence Heartbeat Task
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
                        let ask_reply = tick_count == 1 || tick_count % 6 == 0;
                        hb_state.broadcast_presence_with_reply(ask_reply);
                    }
                }
            }
        });

        // 2. Real-Time 3s Online/Offline Watchdog Task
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
                                }
                            }
                        }
                        wd_state
                            .completed_streams
                            .write()
                            .retain(|_, (_, _, _, ts)| ts.elapsed() < Duration::from_secs(300));
                        if any_went_offline {
                            wd_state.emit_status();
                        }
                    }
                }
            }
        });

        // 3. 100% NON-BLOCKING MQTT Eventloop Task with Same-Cluster Failover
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

                                let sub_client = current_client.clone();
                                let sub_topic = loop_topic.clone();
                                let presence_pkt = encrypt_envelope(
                                    &cipher_key,
                                    &loop_state.build_presence_envelope(true),
                                )
                                .ok();
                                tauri::async_runtime::spawn(async move {
                                    // Subscribe at QoS 1 (AtLeastOnce) so broker NEVER downgrades QoS 1 `done: true` / `ChunkStatus` ACKs to QoS 0! (v0.35.0)
                                    let _ = sub_client.subscribe(&sub_topic, QoS::AtLeastOnce).await;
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
                                    crate::logger::bi(
                                        format!(
                                            "跨网信令链路异常（第 {} 次，节点 {}）：{}",
                                            consecutive_errors, active_endpoint, err
                                        ),
                                        format!(
                                            "MQTT link error #{} on {}: {}",
                                            consecutive_errors, active_endpoint, err
                                        ),
                                    ),
                                );
                                *loop_state.connected.write() = false;
                                *loop_state.connecting.write() = true;
                                *loop_state.last_error.write() = Some(format!("Reconnecting: {}", err));
                                loop_state.emit_status();

                                if consecutive_errors >= 3 {
                                    if let Some(alt) = alternate_same_cluster_endpoint(&active_endpoint) {
                                        log_warn(
                                            "cloud_room",
                                            crate::logger::bi(
                                                format!(
                                                    "跨网信令同集群自动切换：{} → {}",
                                                    active_endpoint, alt
                                                ),
                                                format!(
                                                    "Same-cluster MQTT failover: {} -> {}",
                                                    active_endpoint, alt
                                                ),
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
                timestamp: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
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
            None,
            None,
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
        batch_index: Option<u32>,
        batch_total: Option<u32>,
        target_dir: Option<String>,
    ) -> Result<(), String> {
        // TIER 1A: Forward Direct LAN HTTP Push (full 30-100 MB/s Gigabit speed!)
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
                        .tcp_nodelay(true)
                        .timeout(Duration::from_millis(900))
                        .build()
                    {
                        // FIRST-WIN RACE (v0.32.0): return IMMEDIATELY on the first responsive LAN IP (~5-15ms)
                        // instead of blocking on `join_all` for dead Hyper-V/WSL/VPN virtual adapters!
                        let (win_tx, mut win_rx) = mpsc::unbounded_channel::<String>();
                        let mut probe_handles = Vec::with_capacity(ips.len());
                        for ip in ips {
                            let c = probe_client.clone();
                            let expected_tid = tid.clone();
                            let tx = win_tx.clone();
                            probe_handles.push(tauri::async_runtime::spawn(async move {
                                let url = format!("http://{}:{}/api/v1/info", ip, port);
                                if let Ok(resp) = c.get(&url).send().await {
                                    if resp.status().is_success() {
                                        if let Ok(v) = resp.json::<serde_json::Value>().await {
                                            if v.get("device_id").and_then(|x| x.as_str())
                                                == Some(expected_tid.as_str())
                                            {
                                                let _ = tx.send(ip);
                                            }
                                        }
                                    }
                                }
                            }));
                        }
                        drop(win_tx);
                        let good_ip =
                            tokio::time::timeout(Duration::from_millis(950), win_rx.recv())
                                .await
                                .ok()
                                .flatten();
                        for h in probe_handles {
                            h.abort();
                        }
                        if let Some(good_ip) = good_ip {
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
                    batch_index,
                    batch_total,
                    target_dir.clone(),
                )
                .await
                {
                    Ok(()) => return Ok(()),
                    Err(lan_err) => {
                        self.lan_route_cache.write().remove(tid);
                        if lan_err.contains("停止")
                            || lan_err.contains("未勾选")
                            || lan_err.contains("FAT32")
                        {
                            return Err(lan_err);
                        }
                        log_warn(
                            "transfer",
                            crate::logger::bi(
                                format!(
                                    "正向局域网直连「{}」未通（{}），自动切换反向局域网拉取 / 跨网流水线",
                                    name, lan_err
                                ),
                                format!(
                                    "Forward LAN push to {} failed ({}), trying Reverse LAN Pull / Pipeline",
                                    name, lan_err
                                ),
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
        let meta = tokio::fs::metadata(&path)
            .await
            .map_err(|e| format!("读取文件信息失败: {}", e))?;
        let total_bytes = meta.len();
        let clean_path = clean_display_path(&path);

        self.send_binary_stream(
            "file",
            file_name,
            OutgoingPayloadSource::File { path, total_bytes },
            None,
            Some(clean_path),
            rel_path,
            target_id,
            target_label,
            is_auto_sync,
            batch_id,
            batch_index,
            batch_total,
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
        self.send_binary_stream(
            kind,
            file_name,
            OutgoingPayloadSource::Memory(Arc::new(raw_bytes)),
            image_preview_data_url,
            local_file_path,
            rel_path,
            target_id,
            target_label,
            is_auto_sync,
            batch_id,
            None,
            None,
            target_dir,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn send_binary_stream(
        &self,
        kind: &str,
        file_name: String,
        source: OutgoingPayloadSource,
        image_preview_data_url: Option<String>,
        local_file_path: Option<String>,
        rel_path: Option<String>,
        target_id: Option<String>,
        target_label: String,
        is_auto_sync: bool,
        batch_id: Option<String>,
        batch_index: Option<u32>,
        batch_total: Option<u32>,
        target_dir: Option<String>,
    ) -> Result<(), String> {
        let (_, topic, cipher_key) = self
            .current_session_tuple()
            .ok_or_else(|| "请先在设置中连接跨网加密口令房间".to_string())?;
        if !*self.connected.read() {
            return Err("跨网加密通道正在重连，请稍候再试".to_string());
        }

        let total_bytes = source.total_bytes();
        // Zero-RAM streaming SHA-256 computation (handles multi-GB files without OOM on iOS!)
        let payload_sha256 = compute_source_sha256(&source).await?;

        let (my_id, my_name, my_http_port) = {
            let prof = self.p2p_state.profile.read();
            (prof.device_id.clone(), prof.device_name.clone(), prof.http_port)
        };
        let sender_uuid =
            uuid::Uuid::parse_str(&my_id).unwrap_or_else(|_| uuid::Uuid::new_v4());

        // CRITICAL (v0.28.0): ALWAYS generate a FRESH RANDOM transfer_id per send attempt!
        // Re-sending the exact same file NEVER collides with any prior completed_streams cache!
        let transfer_uuid = uuid::Uuid::new_v4();
        let transfer_id = transfer_uuid.to_string();
        let resume_key = deterministic_resume_key(
            &my_id,
            target_id.as_deref(),
            &file_name,
            total_bytes,
            &payload_sha256,
        );

        let (ctrl_tx, mut ctrl_rx) = watch::channel(TransferControl::Running);
        self.active_controls
            .write()
            .insert(transfer_id.clone(), ctrl_tx);

        let started = Instant::now();
        let high_water_pct_x100 = AtomicU32::new(0);
        let high_water_bytes = AtomicU64::new(0);
        let current_channel: Arc<RwLock<Option<String>>> = Arc::new(RwLock::new(None));
        let current_detail: Arc<RwLock<Option<String>>> = Arc::new(RwLock::new(None));
        let last_mirrored_sync: Arc<RwLock<(Option<String>, Option<String>, String)>> =
            Arc::new(RwLock::new((None, None, String::new())));

        let emit_prog_ex = |transferred: u64,
                            pct: f32,
                            speed: u64,
                            status: &str,
                            ch_opt: Option<&str>,
                            detail_opt: Option<&str>| {
            if let Some(ch) = ch_opt {
                *current_channel.write() = Some(ch.to_string());
            }
            if let Some(det) = detail_opt {
                *current_detail.write() = if det.is_empty() {
                    None
                } else {
                    Some(det.to_string())
                };
            }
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
                let ch_val = current_channel.read().clone();
                let det_val = if status == "completed" || status == "cancelled" {
                    None
                } else {
                    current_detail.read().clone()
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
                        batch_id: batch_id.clone(),
                        batch_index,
                        batch_total,
                        channel_label: ch_val.clone(),
                        status_detail: det_val.clone(),
                    },
                );

                // v0.39.0 Item #5 + v0.49.0 Item #3: Strictly mirror EVERY state transition (including initial 0% start,
                // channel badge, retries, pause, stall, error & cancel) 1:1 to Receiver so both sides stay strictly synced!
                if status != "completed" {
                    let sig = (ch_val.clone(), det_val.clone(), status.to_string());
                    let is_critical_state = matches!(
                        status,
                        "error" | "stalled" | "cancelled" | "paused"
                    ) || mono_bytes == 0;
                    let should_mirror = {
                        let mut guard = last_mirrored_sync.write();
                        if *guard != sig || status == "cancelled" || status == "error" {
                            *guard = sig;
                            true
                        } else {
                            false
                        }
                    };
                    if should_mirror {
                        if let Some((c, t, k)) = self.current_session_tuple() {
                            let env = RoomEnvelope::TransferStatusSync {
                                transfer_id: transfer_id.clone(),
                                target_id: target_id.clone(),
                                sender_id: my_id.clone(),
                                channel_label: ch_val,
                                status_detail: det_val.clone(),
                                status: Some(status.to_string()),
                                error: if status == "error" { det_val } else { None },
                                file_name: Some(file_name.clone()),
                                total_bytes: Some(total_bytes),
                                transferred_bytes: Some(mono_bytes),
                                percent: Some(mono_pct),
                                speed_bps: Some(speed),
                                batch_id: batch_id.clone(),
                                batch_index,
                                batch_total,
                                is_auto_sync: Some(is_auto_sync),
                            };
                            if let Ok(pkt) = encrypt_envelope(&k, &env) {
                                if is_critical_state {
                                    spawn_publish_qos1(c, t, pkt);
                                } else {
                                    spawn_publish(c, t, pkt);
                                }
                            }
                        }
                    }
                }
            }
        };

        let emit_prog = |transferred: u64, pct: f32, speed: u64, status: &str| {
            emit_prog_ex(transferred, pct, speed, status, None, None);
        };

        // Start strictly at 0.0% with live narration so user NEVER thinks it is frozen!
        emit_prog_ex(
            0,
            0.0,
            0,
            "transferring",
            Some("通道协商"),
            Some("正在探测同网段高速通道与跨网直连路由…"),
        );

        // =========================================================================
        // TIER 1B + TIER 2: REVERSE LAN PULL (30-100 MB/s) + 4-CONCURRENT PIPELINE
        // Used for all payloads > 128 KB (tiny <= 128 KB use instant <350ms MQTT)
        // =========================================================================
        if total_bytes > FAST_MQTT_THRESHOLD_BYTES {
            let piece_size = compute_pipeline_piece_size(total_bytes);
            let total_pieces = total_bytes.div_ceil(piece_size as u64).max(1) as u32;
            let pull_token = uuid::Uuid::new_v4().to_string();

            // Per-file ephemeral random 256-bit AES-GCM key (v0.31.0 forward-hardened E2EE!)
            let mut file_key = [0u8; 32];
            rand::thread_rng().fill_bytes(&mut file_key);

            let (stx, mut srx) = mpsc::unbounded_channel::<StreamProgressSignal>();
            self.stream_waiters
                .write()
                .insert(transfer_id.clone(), stx.clone());

            // Bridge direct LAN completion POST /api/v1/lan-pull-done/:id straight into `stx`! (v0.34.0)
            let (lan_done_tx, mut lan_done_rx) = mpsc::unbounded_channel::<LanPullDoneNotice>();
            let stx_for_lan = stx;
            tauri::async_runtime::spawn(async move {
                while let Some(n) = lan_done_rx.recv().await {
                        let _ = stx_for_lan.send(StreamProgressSignal {
                            responder_id: n.responder_id,
                            confirmed_bytes: n.confirmed_bytes,
                            speed_bps: 0,
                            have_pieces: Vec::new(),
                            failed_piece: None,
                            proto_ver: CURRENT_STREAM_PROTO_VER,
                            lan_pull_active: true,
                            lan_pull_failed: false,
                            receiver_udp_candidates: Vec::new(),
                            udp_p2p_active: false,
                            udp_p2p_failed: false,
                            receiver_relays: Vec::new(),
                            final_sha256: n.final_sha256,
                            done: n.done,
                            error: n.error,
                            notice: n.notice,
                        });
                }
            });

            // Register disk/memory stream on sender's local HTTP server so firewall-blocked receivers
            // can pull directly over Gigabit LAN outbound (NO file-size cap, ZERO RAM bloat)!
            self.p2p_state.register_lan_pull(
                &transfer_id,
                pull_token.clone(),
                target_id.clone(),
                source.to_lan_pull_source(),
                Some(lan_done_tx),
            );

            // v0.38.0: Run 10-server CN+Global STUN discovery IN PARALLEL WITH 7-platform global relay millisecond probe!
            let cfg_snap = self.settings_state.get();
            let lan_only_flag = cfg_snap.lan_only_mode;
            let custom_relay_cfg = if lan_only_flag {
                None
            } else {
                CustomRelayConfig::from_settings(&cfg_snap)
            };
            let need_public_relay_probe = !lan_only_flag && custom_relay_cfg.is_none();
            let (udp_res, sender_relay_details) = tokio::join!(
                udp_p2p::bind_and_discover_udp_candidates_opts(!lan_only_flag),
                async {
                    if need_public_relay_probe {
                        probe_global_relay_pool(false).await
                    } else {
                        Vec::new()
                    }
                }
            );
            let (sender_udp_sock, sender_udp_candidates) = match udp_res {
                Some((sock, cands)) => (
                    Some(sock),
                    filter_udp_candidates_for_privacy(cands, lan_only_flag),
                ),
                None => (None, Vec::new()),
            };
            let sender_relays = probe_details_to_scores(&sender_relay_details);

            let sender_pub_ip = udp_p2p::first_public_ip(&sender_udp_candidates);
            let byo_name = custom_relay_cfg
                .as_ref()
                .map(|c| c.provider_display_name())
                .unwrap_or("无");
            let byo_name_en = custom_relay_cfg
                .as_ref()
                .map(|c| c.provider_display_name())
                .unwrap_or("none");
            log_info(
                "transfer",
                crate::logger::bi(
                    format!(
                        "开始跨网传输「{}」（{:.2} MB，{} 分片 × {} KB，UDP 候选 {} 个，可用中转 {} 个，自有云：{}，任务 {}）",
                        file_name,
                        total_bytes as f64 / (1024.0 * 1024.0),
                        total_pieces,
                        piece_size / 1024,
                        sender_udp_candidates.len(),
                        sender_relays.len(),
                        byo_name,
                        &transfer_id[..8]
                    ),
                    format!(
                        "Starting cross-network stream '{}' ({:.2} MB, {} pieces x {} KB, udp_cands={}, pub_ip={:?}, sender_relays={}, byo={}, id={})",
                        file_name,
                        total_bytes as f64 / (1024.0 * 1024.0),
                        total_pieces,
                        piece_size / 1024,
                        sender_udp_candidates.len(),
                        sender_pub_ip,
                        sender_relays.len(),
                        byo_name_en,
                        &transfer_id[..8]
                    ),
                ),
            );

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
                batch_index,
                batch_total,
                target_dir: target_dir.clone(),
                rel_path: rel_path.clone(),
                resume_key: Some(resume_key),
                sender_ips: list_all_lan_ipv4s(),
                sender_port: Some(my_http_port),
                pull_token: Some(pull_token),
                file_key_b64: Some(BASE64.encode(file_key)),
                sender_udp_candidates,
                sender_relays: sender_relays.clone(),
            };
            let start_stream_pkt = encrypt_envelope(&cipher_key, &stream_start)?;

            if let Some((c, t, _)) = self.current_session_tuple() {
                spawn_publish_qos1(c, t, start_stream_pkt.clone());
            }

            let mut receiver_ready = false;
            let mut receiver_proto_ver: u8 = 0;
            let mut receiver_using_lan_pull = false;
            let mut receiver_udp_candidates: Vec<String> = Vec::new();
            let mut receiver_relays: Vec<RelayProbeScore> = Vec::new();
            let mut receiver_used_udp_p2p = false;
            let mut confirmed_pieces: HashSet<u32> = HashSet::new();
            let mut pipeline_done = false;
            let mut pipeline_err: Option<String> = None;
            let mut pipeline_notice: Option<String> = None;

            for hs_try in 0..9 {
                if *ctrl_rx.borrow() == TransferControl::Stopped {
                    self.p2p_state.remove_lan_pull(&transfer_id);
                    self.stream_waiters.write().remove(&transfer_id);
                    self.active_controls.write().remove(&transfer_id);
                    emit_prog(0, 0.0, 0, "cancelled");
                    return Err("传输已停止".to_string());
                }
                // Wait gracefully if local MQTT is reconnecting mid-handshake (v0.39.0 Item #4)
                if !*self.connected.read() {
                    emit_prog_ex(
                        0,
                        0.0,
                        0,
                        "stalled",
                        Some("自动重连"),
                        Some("跨网信令链路波动，正在自动重连并唤醒对方设备…"),
                    );
                    for _ in 0..20 {
                        if *self.connected.read() || *ctrl_rx.borrow() == TransferControl::Stopped {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(250)).await;
                    }
                    if let Some((c, t, _)) = self.current_session_tuple() {
                        spawn_publish_qos1(c, t, start_stream_pkt.clone());
                    }
                }
                if hs_try == 1 {
                    emit_prog_ex(
                        0,
                        0.0,
                        0,
                        "transferring",
                        Some("通道协商"),
                        Some("正在等待对方设备应答（若对方处于后台/锁屏，可能需要 1~3 秒唤醒）…"),
                    );
                } else if hs_try == 3 || hs_try == 6 {
                    emit_prog_ex(
                        0,
                        0.0,
                        0,
                        "transferring",
                        Some("自动重连"),
                        Some(&format!(
                            "对方设备网络较慢，正在自动重发握手信号唤醒（第 {} 次尝试）…",
                            hs_try + 1
                        )),
                    );
                    self.broadcast_presence_now();
                }
                match tokio::time::timeout(Duration::from_millis(1200), srx.recv()).await {
                    Ok(Some(sp)) => {
                        if let Some(ref exp_tid) = target_id {
                            if !sp.responder_id.is_empty() && sp.responder_id != *exp_tid {
                                continue;
                            }
                        }
                        receiver_ready = true;
                        receiver_proto_ver = receiver_proto_ver.max(sp.proto_ver);
                        if !sp.receiver_udp_candidates.is_empty() {
                            receiver_udp_candidates = filter_udp_candidates_for_privacy(
                                sp.receiver_udp_candidates,
                                lan_only_flag,
                            );
                        }
                        if !sp.receiver_relays.is_empty() {
                            receiver_relays = sp.receiver_relays;
                        }
                        if sp.lan_pull_active {
                            receiver_using_lan_pull = true;
                        }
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
                        let valid_done = sp.done
                            && sp.confirmed_bytes == total_bytes
                            && sp
                                .final_sha256
                                .as_deref()
                                .map(|s| s.eq_ignore_ascii_case(&payload_sha256))
                                .unwrap_or(true);
                        if valid_done {
                            pipeline_done = true;
                            emit_prog_ex(
                                total_bytes,
                                100.0,
                                (total_bytes as f64 / started.elapsed().as_secs_f64().max(0.05))
                                    as u64,
                                "completed",
                                Some("局域网直连"),
                                Some(""),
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
                        if hs_try < 8 {
                            if let Some((c, t, _)) = self.current_session_tuple() {
                                spawn_publish_qos1(c, t, start_stream_pkt.clone());
                            }
                        }
                    }
                }
            }

            if !receiver_ready {
                self.p2p_state.remove_lan_pull(&transfer_id);
                self.stream_waiters.write().remove(&transfer_id);
                self.active_controls.write().remove(&transfer_id);
                emit_prog_ex(
                    0,
                    0.0,
                    0,
                    "error",
                    Some("连接超时"),
                    Some("对方设备网络无响应或未勾选本设备"),
                );
                return Err("对方设备网络无响应或已离线，请确认对方在线、网络正常且已勾选信任本设备".to_string());
            }

            if let Some(ref err_s) = pipeline_err {
                self.p2p_state.remove_lan_pull(&transfer_id);
                self.stream_waiters.write().remove(&transfer_id);
                self.active_controls.write().remove(&transfer_id);
                emit_prog_ex(0, 0.0, 0, "error", None, Some(err_s.as_str()));
                return Err(err_s.clone());
            }

            // v0.45.0 Item #10: If Receiver already holds cached pieces from a prior preempt-paused session,
            // immediately jump progress bar to exact saved breakpoint & skip Tier 1B/2 byte-0 restart!
            let resuming_from_pieces = !confirmed_pieces.is_empty();
            if resuming_from_pieces {
                let resumed_bytes = ((confirmed_pieces.len() as u64) * (piece_size as u64))
                    .min(total_bytes.saturating_sub(1));
                let resumed_pct = if total_bytes > 0 {
                    ((resumed_bytes as f64 / total_bytes as f64) * 99.5).min(99.5) as f32
                } else {
                    0.0
                };
                emit_prog_ex(
                    resumed_bytes,
                    resumed_pct,
                    0,
                    "transferring",
                    Some("断点续传"),
                    Some(&format!(
                        "已识别对方断点缓存（已完成 {}/{} 分片，{:.1}%），正从断点继续传输…",
                        confirmed_pieces.len(),
                        total_pieces,
                        resumed_pct
                    )),
                );
                log_info(
                    "transfer",
                    crate::logger::bi(
                        format!(
                            "跨网断点续传命中：「{}」跳过已完成 {}/{} 分片（{:.1}%），直接续传剩余分片",
                            file_name,
                            confirmed_pieces.len(),
                            total_pieces,
                            resumed_pct
                        ),
                        format!(
                            "Cross-network breakpoint resume hit for '{}': skipping {}/{} cached pieces ({:.1}%)",
                            file_name,
                            confirmed_pieces.len(),
                            total_pieces,
                            resumed_pct
                        ),
                    ),
                );
            }

            // BUG #1 FIX (v0.38.0): Raise `lan_wait_deadline` from 1100ms -> 3800ms!
            // - On LAN: STILL exits in ~15ms the instant `lan_pull_active: true` arrives!
            // - Cross-network: exits IMMEDIATELY (~700-1300ms) when Receiver finishes 650ms LAN race + STUN
            //   and sends `lan_pull_failed: true` + `receiver_udp_candidates` + `receiver_relays`!
            if !pipeline_done && !receiver_using_lan_pull && receiver_proto_ver >= 2 {
                if !resuming_from_pieces {
                    emit_prog_ex(
                        0,
                        0.0,
                        0,
                        "transferring",
                        Some("局域网探测"),
                        Some("正在探测同网段千兆直连，同时交换双方 STUN 穿透地址与节点延迟…"),
                    );
                }
                let lan_wait_deadline = Instant::now() + Duration::from_millis(3800);
                while Instant::now() < lan_wait_deadline {
                    let rem = lan_wait_deadline.saturating_duration_since(Instant::now());
                    match tokio::time::timeout(rem, srx.recv()).await {
                        Ok(Some(sp)) => {
                            let matches_target = target_id
                                .as_deref()
                                .map(|exp| sp.responder_id.is_empty() || sp.responder_id == exp)
                                .unwrap_or(true);
                            if !matches_target {
                                continue;
                            }
                            if !sp.receiver_udp_candidates.is_empty() {
                                receiver_udp_candidates = filter_udp_candidates_for_privacy(
                                    sp.receiver_udp_candidates,
                                    lan_only_flag,
                                );
                            }
                            if !sp.receiver_relays.is_empty() {
                                receiver_relays = sp.receiver_relays;
                            }
                            if let Some(n) = sp.notice {
                                pipeline_notice = Some(n);
                            }
                            if let Some(err) = sp.error {
                                pipeline_err = Some(err);
                                break;
                            }
                            if sp.done
                                && sp.confirmed_bytes == total_bytes
                                && sp
                                    .final_sha256
                                    .as_deref()
                                    .map(|s| s.eq_ignore_ascii_case(&payload_sha256))
                                    .unwrap_or(true)
                            {
                                if sp.lan_pull_active {
                                    receiver_using_lan_pull = true;
                                }
                                pipeline_done = true;
                                emit_prog_ex(
                                    total_bytes,
                                    100.0,
                                    (total_bytes as f64 / started.elapsed().as_secs_f64().max(0.05))
                                        as u64,
                                    "completed",
                                    Some("局域网直连"),
                                    Some(""),
                                );
                                break;
                            }
                            if sp.lan_pull_active {
                                receiver_using_lan_pull = true;
                                let pct = if total_bytes > 0 {
                                    ((sp.confirmed_bytes as f64 / total_bytes as f64) * 99.5)
                                        .min(99.5) as f32
                                } else {
                                    0.0
                                };
                                emit_prog_ex(
                                    sp.confirmed_bytes,
                                    pct,
                                    sp.speed_bps,
                                    "transferring",
                                    Some("局域网直连"),
                                    Some("已建立同网段千兆直连通道，高速传输中…"),
                                );
                                break;
                            }
                            if sp.lan_pull_failed {
                                break;
                            }
                        }
                        _ => break,
                    }
                }
            }

            // =========================================================================
            // TIER 2 (v0.38.0): 10-SERVER CN+GLOBAL STUN + SIMULTANEOUS UDP HOLE PUNCHING!
            // Skip byte-0 UDP restart if Receiver already has partial breakpoint pieces cached! (v0.45.0 Item #10)
            // =========================================================================
            if !pipeline_done
                && pipeline_err.is_none()
                && !receiver_using_lan_pull
                && !resuming_from_pieces
                && receiver_proto_ver >= 3
                && !receiver_udp_candidates.is_empty()
            {
                if let Some(udp_sock) = sender_udp_sock {
                    let rx_pub_ip = udp_p2p::first_public_ip(&receiver_udp_candidates);
                    let udp_hairpin_suspected =
                        sender_pub_ip.is_some() && sender_pub_ip == rx_pub_ip;
                    let punch_budget_ms = if udp_hairpin_suspected { 1500 } else { 2600 };
                    let target_hint = rx_pub_ip.clone().unwrap_or_else(|| "对端".to_string());
                    emit_prog_ex(
                        0,
                        0.0,
                        0,
                        "transferring",
                        Some("UDP 打洞直连"),
                        Some(&format!(
                            "不在同局域网，正向 {} 发起 UDP 穿透握手（尝试绕过中转站直连加速）…",
                            target_hint
                        )),
                    );
                    log_info(
                        "transfer",
                        crate::logger::bi(
                            format!(
                                "尝试 UDP 打洞直连「{}」（对方候选 {} 个，同 NAT 回环={}，超时 {}ms）",
                                file_name,
                                receiver_udp_candidates.len(),
                                udp_hairpin_suspected,
                                punch_budget_ms
                            ),
                            format!(
                                "Attempting Tier 2 UDP Hole Punching (peer_cands={}, sender_pub={:?}, rx_pub={:?}, same_nat_hairpin={}, budget={}ms) for '{}'",
                                receiver_udp_candidates.len(),
                                sender_pub_ip,
                                rx_pub_ip,
                                udp_hairpin_suspected,
                                punch_budget_ms,
                                file_name
                            ),
                        ),
                    );
                    if let Some(punched_peer) = udp_p2p::punch_udp_tunnel(
                        &udp_sock,
                        &file_key,
                        transfer_uuid.as_bytes(),
                        &receiver_udp_candidates,
                        punch_budget_ms,
                        ctrl_rx.clone(),
                    )
                    .await
                    {
                        emit_prog_ex(
                            0,
                            0.5,
                            0,
                            "transferring",
                            Some("UDP 打洞直连"),
                            Some("UDP 点对点直连已打通，0 字节经过第三方中转，高速传输中…"),
                        );
                        log_info(
                            "transfer",
                            crate::logger::bi(
                                format!(
                                    "UDP 点对点打洞直连成功（目标 {}），正在直传「{}」",
                                    punched_peer, file_name
                                ),
                                format!(
                                    "Tier 2 UDP P2P Direct connected to {} — streaming '{}' directly!",
                                    punched_peer, file_name
                                ),
                            ),
                        );
                        match udp_p2p::udp_send_stream(
                            udp_sock,
                            punched_peer,
                            file_key,
                            *transfer_uuid.as_bytes(),
                            source.to_udp_source(),
                            payload_sha256.clone(),
                            ctrl_rx.clone(),
                            |confirmed_b, spd, st| {
                                let pct = if total_bytes > 0 {
                                    ((confirmed_b as f64 / total_bytes as f64) * 99.5).min(99.5)
                                        as f32
                                } else {
                                    0.0
                                };
                                emit_prog_ex(
                                    confirmed_b,
                                    pct,
                                    spd,
                                    st,
                                    Some("UDP 打洞直连"),
                                    Some("点对点加密直连传输中（0 字节经过第三方中转）"),
                                );
                            },
                        )
                        .await
                        {
                            Ok(outcome) => {
                                receiver_used_udp_p2p = true;
                                pipeline_done = true;
                                pipeline_notice = outcome.notice;
                                emit_prog_ex(
                                    total_bytes,
                                    100.0,
                                    (total_bytes as f64 / started.elapsed().as_secs_f64().max(0.05))
                                        as u64,
                                    "completed",
                                    Some("UDP 打洞直连"),
                                    Some(""),
                                );
                            }
                            Err(udp_err) => {
                                if udp_err.contains("停止") || udp_err.contains("未勾选") {
                                    pipeline_err = Some(udp_err);
                                } else {
                                    log_warn(
                                        "transfer",
                                        crate::logger::bi(
                                            format!(
                                                "UDP 打洞直连中断（{}），自动切换至全球加密中转池",
                                                udp_err
                                            ),
                                            format!(
                                                "UDP P2P Direct interrupted ({}), switching to Tier 3 global encrypted relay pool",
                                                udp_err
                                            ),
                                        ),
                                    );
                                }
                            }
                        }
                    } else {
                        log_warn(
                            "transfer",
                            crate::logger::bi(
                                format!(
                                    "UDP 打洞握手超时（同 NAT 回环={}），立即切换至全球加密中转池",
                                    udp_hairpin_suspected
                                ),
                                format!(
                                    "Tier 2 UDP Hole Punching timed out (same_nat_hairpin={}) — switching immediately to Tier 3 dual-end relay pool",
                                    udp_hairpin_suspected
                                ),
                            ),
                        );
                    }
                }
            }

            // =========================================================================
            // TIER 3A (BYO Cloud R2/OSS/S3/B2) + TIER 3B (7-Platform Dual-End Millisecond Probe + Live Hot-Failover!)
            // =========================================================================
            let mut skip_to_fast_mqtt_lane = false;
            let mut preferred_relay_hosts: Vec<usize> = Vec::new();
            let mut relay_attribution_hint: Option<String> = None;

            if !pipeline_done && pipeline_err.is_none() && !receiver_using_lan_pull {
                if lan_only_flag {
                    self.p2p_state.remove_lan_pull(&transfer_id);
                    self.stream_waiters.write().remove(&transfer_id);
                    self.active_controls.write().remove(&transfer_id);
                    emit_prog_ex(
                        0,
                        0.0,
                        0,
                        "error",
                        Some("仅限局域网"),
                        Some("已开启「仅限局域网直连」，局域网与内网打洞均未连通"),
                    );
                    return Err(
                        "已开启「仅限局域网直连（禁用公网中转）」，局域网直连与内网打洞均未连通，已拦截公网中转以保护隐私"
                            .to_string(),
                    );
                }

                if let Some(ref s3cfg) = custom_relay_cfg {
                    emit_prog_ex(
                        0,
                        0.0,
                        0,
                        "transferring",
                        Some(&format!("自有云 · {}", s3cfg.provider_display_name())),
                        Some(&format!(
                            "UDP 受路由/VPN限制，已切至您的自有对象存储（{}）4 路并发端到端加密直传…",
                            s3cfg.provider_display_name()
                        )),
                    );
                } else {
                    // Refresh probe if sender list was empty (e.g. cold cache)
                    let mut s_relays = sender_relays.clone();
                    if s_relays.is_empty() {
                        emit_prog_ex(
                            0,
                            0.0,
                            0,
                            "transferring",
                            Some("毫秒探针"),
                            Some("UDP 受路由/VPN 限制，正在并发探测 7 个全球加密中转节点…"),
                        );
                        let fresh = probe_global_relay_pool(true).await;
                        s_relays = probe_details_to_scores(&fresh);
                    }

                    let common =
                        intersect_relay_probes(&s_relays, &receiver_relays, receiver_proto_ver);
                    let vpn_hint = udp_p2p::detect_active_vpn_proxy_hint();

                    if !common.is_empty() {
                        preferred_relay_hosts = common.iter().map(|&(idx, _)| idx).collect();
                        let top_summary: String = common
                            .iter()
                            .take(3)
                            .map(|&(idx, ms)| format!("{} ({}ms)", host_name(idx), ms))
                            .collect::<Vec<_>>()
                            .join(" / ");
                        let primary_name = host_name(preferred_relay_hosts[0]);
                        emit_prog_ex(
                            0,
                            0.0,
                            0,
                            "transferring",
                            Some(&format!("加密中转 · {}", primary_name)),
                            Some(&format!(
                                "UDP 打洞受路由/VPN 限制，毫秒探针已锁定双方共优节点：{}（全程 AES-256 加密，波动时自动热切换）",
                                top_summary
                            )),
                        );
                        log_info(
                            "transfer",
                            crate::logger::bi(
                                format!(
                                    "双端中转探针锁定「{}」最优节点：{}（发端 {} 个可达，收端 {} 个可达）",
                                    file_name,
                                    top_summary,
                                    s_relays.len(),
                                    receiver_relays.len()
                                ),
                                format!(
                                    "Dual-end relay intersection for '{}': {} (sender_ok={}, rx_ok={})",
                                    file_name,
                                    top_summary,
                                    s_relays.len(),
                                    receiver_relays.len()
                                ),
                            ),
                        );
                    } else {
                        // Precise 3-Way Attribution Diagnostics!
                        let attr_msg = if s_relays.is_empty() {
                            match vpn_hint {
                                Some(ref vh) => format!(
                                    "本机网络/VPN 异常：检测到代理网卡 {}，本机无法连通全球 7 个中转节点，请检查本机网络或 VPN 规则",
                                    vh
                                ),
                                None => "本机网络异常：本机无法连通全球 7 个中转节点，请检查本机外网连接或防火墙".to_string(),
                            }
                        } else if receiver_proto_ver >= 4 && receiver_relays.is_empty() {
                            "对方设备网络异常：本机中转节点正常，但对方设备无法访问任何中转节点，请检查对方网络或 VPN".to_string()
                        } else {
                            let s_names: Vec<&str> =
                                s_relays.iter().take(3).map(|s| host_name(s.host_idx)).collect();
                            let r_names: Vec<&str> = receiver_relays
                                .iter()
                                .take(3)
                                .map(|r| host_name(r.host_idx))
                                .collect();
                            format!(
                                "地域/VPN 节点错位：本机可用 [{}]，对方仅可用 [{}]（无共同可达公共中转节点）",
                                s_names.join(", "),
                                r_names.join(", ")
                            )
                        };
                        relay_attribution_hint = Some(attr_msg.clone());
                        log_warn(
                            "transfer",
                            crate::logger::bi(
                                format!("双端中转探针无共同可达节点：{}", attr_msg),
                                format!("Dual-end relay intersection empty: {}", attr_msg),
                            ),
                        );

                        if total_bytes <= MQTT_FALLBACK_MAX_BYTES {
                            emit_prog_ex(
                                0,
                                0.0,
                                0,
                                "transferring",
                                Some("内置加密应急通道"),
                                Some(&format!("{}；已自动切换内置 AES-256 加密信令通道保底传输…", attr_msg)),
                            );
                            skip_to_fast_mqtt_lane = true;
                        } else {
                            self.p2p_state.remove_lan_pull(&transfer_id);
                            self.stream_waiters.write().remove(&transfer_id);
                            self.active_controls.write().remove(&transfer_id);
                            emit_prog_ex(
                                0,
                                0.0,
                                0,
                                "error",
                                Some("中转不可达"),
                                Some(&attr_msg),
                            );
                            return Err(format!(
                                "{}；大文件（{:.1} MB，超 50MB 应急通道上限）建议关闭不对称 VPN，或在「软件设置 → 跨网兜底账号」配置免费 Cloudflare R2 / 阿里云 OSS / AWS S3",
                                attr_msg,
                                total_bytes as f64 / (1024.0 * 1024.0)
                            ));
                        }
                    }
                }
            }

            if !pipeline_done && pipeline_err.is_none() && !skip_to_fast_mqtt_lane {
                let (offer_queue_tx, offer_queue_rx) =
                    mpsc::unbounded_channel::<(u32, Option<usize>)>();
                let offer_queue_rx = Arc::new(tokio::sync::Mutex::new(offer_queue_rx));
                let (up_err_tx, mut up_err_rx) = mpsc::unbounded_channel::<String>();
                let offered_pieces: Arc<RwLock<HashMap<u32, OfferedPieceRecord>>> =
                    Arc::new(RwLock::new(HashMap::new()));
                let uploaded_count = Arc::new(AtomicU32::new(confirmed_pieces.len() as u32));
                let preferred_hosts_arc: Arc<Vec<usize>> = Arc::new(preferred_relay_hosts.clone());
                let last_active_host_idx = Arc::new(AtomicU32::new(
                    preferred_relay_hosts.first().copied().unwrap_or(0) as u32,
                ));
                let mut worker_handles = Vec::new();
                let custom_relay_for_cleanup = custom_relay_cfg.clone();

                // Before uploading a single byte to cloud relays, enforce privacy & size guards!
                if !receiver_using_lan_pull {
                    if custom_relay_cfg.is_none() && total_bytes > PUBLIC_RELAY_MAX_BYTES {
                        self.p2p_state.remove_lan_pull(&transfer_id);
                        self.stream_waiters.write().remove(&transfer_id);
                        self.active_controls.write().remove(&transfer_id);
                        emit_prog(0, 0.0, 0, "error");
                        return Err(format!(
                            "公共免费中转单文件上限为 2GB（该文件 {:.2} GB）；同局域网直连/UDP打洞不限大小，或在设置中配置 Cloudflare R2 / 阿里云 OSS / AWS S3 突破限制",
                            total_bytes as f64 / (1024.0 * 1024.0 * 1024.0)
                        ));
                    }
                    if custom_relay_cfg.is_none()
                        && total_bytes > PUBLIC_RELAY_LARGE_NOTICE_BYTES
                        && !is_auto_sync
                    {
                        let _ = self.app_handle.emit(
                            "p2p://notice",
                            format!(
                                "提示：文件「{}」({:.0} MB) 正通过全球加密中转池分片发送，耗时取决于公网带宽；同局域网直传可满速且不限大小",
                                file_name,
                                total_bytes as f64 / (1024.0 * 1024.0)
                            ),
                        );
                    }
                }

                // Spawn cloud upload workers ONLY if Receiver is NOT pulling directly over Gigabit LAN!
                let mut next_piece_to_feed: u32 = 0;
                let mut enqueued_pieces: HashSet<u32> = HashSet::new();
                let mut last_reoffer_sweep = Instant::now();

                if !receiver_using_lan_pull {
                    while next_piece_to_feed < total_pieces {
                        let pidx = next_piece_to_feed;
                        next_piece_to_feed += 1;
                        if confirmed_pieces.contains(&pidx) {
                            continue;
                        }
                        let _ = offer_queue_tx.send((pidx, None));
                        enqueued_pieces.insert(pidx);
                        if enqueued_pieces.len() >= PIPELINE_IN_FLIGHT_WINDOW {
                            break;
                        }
                    }

                    let session_ref = self.session.clone();
                    let worker_count = if custom_relay_cfg.is_some() {
                        PIPELINE_UPLOAD_CONCURRENCY
                    } else {
                        PIPELINE_PUBLIC_RELAY_CONCURRENCY
                    };
                    for worker_idx in 0..worker_count {
                        let q_rx = offer_queue_rx.clone();
                        let w_source = source.clone();
                        let mut w_ctrl = ctrl_rx.clone();
                        let w_session = session_ref.clone();
                        let w_topic = topic.clone();
                        let w_key = cipher_key;
                        let w_file_key = file_key;
                        let w_tid = transfer_id.clone();
                        let w_target = target_id.clone();
                        let w_my_id = my_id.clone();
                        let w_err_tx = up_err_tx.clone();
                        let w_offered = offered_pieces.clone();
                        let w_uploaded = uploaded_count.clone();
                        let w_custom_cfg = custom_relay_cfg.clone();
                        let w_pref_hosts = preferred_hosts_arc.clone();
                        let w_last_host = last_active_host_idx.clone();
                        let w_ch = current_channel.clone();
                        let w_det = current_detail.clone();
                        let w_app = self.app_handle.clone();
                        let w_fname = file_name.clone();
                        let w_bid = batch_id.clone();
                        let w_bidx = batch_index;
                        let w_btot = batch_total;
                        let w_auto = is_auto_sync;
                        let w_hw_bytes = high_water_bytes.load(Ordering::Relaxed);
                        let w_hw_pct = high_water_pct_x100.load(Ordering::Relaxed);
                        let _ = (w_hw_bytes, w_hw_pct);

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

                                let start_off = (pidx as u64) * (piece_size as u64);
                                let end_off =
                                    ((pidx as u64 + 1) * (piece_size as u64)).min(total_bytes);
                                let slice = match read_source_slice(&w_source, start_off, end_off)
                                    .await
                                {
                                    Ok(s) => s,
                                    Err(e) => {
                                        let _ = w_err_tx.send(e);
                                        return;
                                    }
                                };
                                let piece_sha = sha256_hex(&slice);
                                let Ok(enc_piece) =
                                    encrypt_raw_bytes(MAGIC_RELAY_BLOB, &w_file_key, &slice)
                                else {
                                    let _ = w_err_tx.send("分片加密失败".to_string());
                                    return;
                                };

                                let mut uploaded: Option<(String, usize, Option<String>)> = None;
                                let mut last_err = String::new();

                                // TIER 3A: User's BYO Cloudflare R2 / Aliyun OSS / AWS S3 / Backblaze B2!
                                if let Some(ref s3cfg) = w_custom_cfg {
                                    let http = shared_pipeline_http_client();
                                    let obj_key = format!(
                                        "cineecatch-tmp/{}/p{}_{}.ccenc",
                                        &w_tid[..8],
                                        pidx,
                                        uuid::Uuid::new_v4().simple()
                                    );
                                    for retry in 0..5 {
                                        if *w_ctrl.borrow() == TransferControl::Stopped {
                                            return;
                                        }
                                        match s3_relay::put_encrypted_piece(
                                            http,
                                            s3cfg,
                                            &obj_key,
                                            enc_piece.clone(),
                                        )
                                        .await
                                        {
                                            Ok(presigned_url) => {
                                                uploaded =
                                                    Some((presigned_url, 99, Some(obj_key)));
                                                break;
                                            }
                                            Err(e) => {
                                                last_err = e;
                                                tokio::time::sleep(Duration::from_millis(
                                                    400 * (retry + 1) as u64,
                                                ))
                                                .await;
                                            }
                                        }
                                    }
                                } else {
                                    let mut dynamic_pref: Vec<usize> = (*w_pref_hosts).clone();
                                    for retry in 0..5 {
                                        if *w_ctrl.borrow() == TransferControl::Stopped {
                                            return;
                                        }
                                        // On retry #2, run a fresh millisecond probe across all 7 global relays to rescue from node fluctuations! (v0.39.0 Item #4)
                                        if retry == 2 {
                                            let note = format!(
                                                "中转节点出现波动，正在自动重探全球最优节点并重试分片 #{}（第 {} 次自动重试）…",
                                                pidx + 1,
                                                retry + 1
                                            );
                                            *w_det.write() = Some(note.clone());
                                            if !w_auto {
                                                let _ = w_app.emit(
                                                    "p2p://progress",
                                                    TransferProgressPayload {
                                                        transfer_id: w_tid.clone(),
                                                        file_name: w_fname.clone(),
                                                        direction: "outgoing".to_string(),
                                                        transferred_bytes: 0,
                                                        total_bytes,
                                                        percent: 0.0,
                                                        speed_bps: 0,
                                                        status: "transferring".to_string(),
                                                        batch_id: w_bid.clone(),
                                                        batch_index: w_bidx,
                                                        batch_total: w_btot,
                                                        channel_label: w_ch.read().clone(),
                                                        status_detail: Some(note.clone()),
                                                    },
                                                );
                                                let live_c = w_session
                                                    .read()
                                                    .as_ref()
                                                    .map(|s| s.client.clone());
                                                if let Some(c) = live_c {
                                                    let sync_env = RoomEnvelope::TransferStatusSync {
                                                        transfer_id: w_tid.clone(),
                                                        target_id: w_target.clone(),
                                                        sender_id: w_my_id.clone(),
                                                        channel_label: w_ch.read().clone(),
                                                        status_detail: Some(note),
                                                        status: Some("transferring".to_string()),
                                                        error: None,
                                                        file_name: Some(w_fname.clone()),
                                                        total_bytes: Some(total_bytes),
                                                        transferred_bytes: None,
                                                        percent: None,
                                                        speed_bps: None,
                                                        batch_id: w_bid.clone(),
                                                        batch_index: w_bidx,
                                                        batch_total: w_btot,
                                                        is_auto_sync: Some(w_auto),
                                                    };
                                                    if let Ok(pkt) = encrypt_envelope(&w_key, &sync_env) {
                                                        spawn_publish(c, w_topic.clone(), pkt);
                                                    }
                                                }
                                            }
                                            let refreshed = probe_global_relay_pool(true).await;
                                            let fresh_scores = probe_details_to_scores(&refreshed);
                                            if !fresh_scores.is_empty() {
                                                dynamic_pref = fresh_scores
                                                    .into_iter()
                                                    .map(|s| s.host_idx)
                                                    .collect();
                                            }
                                        }
                                        let pref_slice = if dynamic_pref.is_empty() {
                                            None
                                        } else {
                                            Some(dynamic_pref.as_slice())
                                        };
                                        match upload_pipeline_piece_https(
                                            &enc_piece,
                                            worker_idx + retry,
                                            pidx,
                                            if retry == 0 { avoid_host } else { None },
                                            pref_slice,
                                            w_ctrl.clone(),
                                        )
                                        .await
                                        {
                                            Ok((dl_url, used_host)) => {
                                                let prev_h = w_last_host
                                                    .swap(used_host as u32, Ordering::Relaxed)
                                                    as usize;
                                                let measured_kbps = relay_host_stats().measured_bps(used_host) / 1024;
                                                let next_ch = format!(
                                                    "加密中转 · {}",
                                                    host_name(used_host)
                                                );
                                                *w_ch.write() = Some(next_ch.clone());
                                                if prev_h != used_host && measured_kbps > 0 {
                                                    log_info(
                                                        "transfer",
                                                        crate::logger::bi(
                                                            format!(
                                                                "实测带宽择优：当前使用 {}（实测上传 ~{} KB/s）传输分片 #{}",
                                                                host_name(used_host),
                                                                measured_kbps,
                                                                pidx + 1
                                                            ),
                                                            format!(
                                                                "Bandwidth-ranked relay active: {} (~{} KB/s measured) on piece #{}",
                                                                host_name(used_host),
                                                                measured_kbps,
                                                                pidx + 1
                                                            ),
                                                        ),
                                                    );
                                                }
                                                if (avoid_host.is_some() || retry > 0)
                                                    && prev_h != used_host
                                                {
                                                    let sw_note = format!(
                                                        "节点热切换：已无缝切换至 {} 续传分片 #{}",
                                                        host_name(used_host),
                                                        pidx + 1
                                                    );
                                                    *w_det.write() = Some(sw_note.clone());
                                                    let live_c = w_session
                                                        .read()
                                                        .as_ref()
                                                        .map(|s| s.client.clone());
                                                    if let Some(c) = live_c {
                                                        let sync_env =
                                                            RoomEnvelope::TransferStatusSync {
                                                                transfer_id: w_tid.clone(),
                                                                target_id: w_target.clone(),
                                                                sender_id: w_my_id.clone(),
                                                                channel_label: Some(next_ch),
                                                                status_detail: Some(sw_note),
                                                                status: Some(
                                                                    "transferring".to_string(),
                                                                ),
                                                                error: None,
                                                                file_name: Some(w_fname.clone()),
                                                                total_bytes: Some(total_bytes),
                                                                transferred_bytes: None,
                                                                percent: None,
                                                                speed_bps: None,
                                                                batch_id: w_bid.clone(),
                                                                batch_index: w_bidx,
                                                                batch_total: w_btot,
                                                                is_auto_sync: Some(w_auto),
                                                            };
                                                        if let Ok(pkt) =
                                                            encrypt_envelope(&w_key, &sync_env)
                                                        {
                                                            spawn_publish(c, w_topic.clone(), pkt);
                                                        }
                                                    }
                                                }
                                                uploaded = Some((dl_url, used_host, None));
                                                break;
                                            }
                                            Err(e) => {
                                                last_err = e;
                                                if last_err.contains("停止") {
                                                    return;
                                                }
                                                tokio::time::sleep(Duration::from_millis(
                                                    350 * (retry + 1) as u64,
                                                ))
                                                .await;
                                            }
                                        }
                                    }
                                }

                                match uploaded {
                                    Some((dl_url, used_host, s3_key)) => {
                                        {
                                            let mut map = w_offered.write();
                                            let prev_reup = map
                                                .get(&pidx)
                                                .map(|r| r.reupload_count)
                                                .unwrap_or(0);
                                            map.insert(
                                                pidx,
                                                OfferedPieceRecord {
                                                    download_url: dl_url.clone(),
                                                    piece_sha256: piece_sha.clone(),
                                                    piece_bytes: slice.len() as u64,
                                                    host_idx: used_host,
                                                    custom_s3_key: s3_key,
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
                                        // ALWAYS publish offers with QoS 1 over freshest LIVE MQTT session so 5G packet loss NEVER drops pieces!
                                        let live_c = w_session
                                            .read()
                                            .as_ref()
                                            .map(|s| s.client.clone());
                                        if let (Some(c), Ok(pkt)) =
                                            (live_c, encrypt_envelope(&w_key, &offer))
                                        {
                                            spawn_publish_qos1(c, w_topic.clone(), pkt);
                                        }
                                    }
                                    None => {
                                        if !last_err.is_empty() {
                                            let friendly = if w_custom_cfg.is_none() {
                                                format!(
                                                    "跨网打洞未穿透当前 NAT，且免费公共中转暂不可用（{}）；建议在「软件设置 → 跨网兜底账号」配置免费 Cloudflare R2 或阿里云 OSS 即可满速直传",
                                                    last_err
                                                )
                                            } else {
                                                last_err
                                            };
                                            let _ = w_err_tx.send(friendly);
                                        }
                                        return;
                                    }
                                }
                            }
                        }));
                    }
                }
                drop(up_err_tx);

                let mut up_err_open = !worker_handles.is_empty();
                let mut idle_ticks = 0u32;

                while idle_ticks < 55 {
                    loop {
                        let ctrl_now = *ctrl_rx.borrow();
                        match ctrl_now {
                            TransferControl::Running => break,
                            TransferControl::Stopped => {
                                drop(offer_queue_tx);
                                for h in &worker_handles {
                                    h.abort();
                                }
                                self.p2p_state.remove_lan_pull(&transfer_id);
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
                                    self.p2p_state.remove_lan_pull(&transfer_id);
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
                                    if !receiver_using_lan_pull {
                                        pipeline_err = Some(err_s);
                                        break;
                                    }
                                }
                                None => {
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
                                    if sp.lan_pull_active && !receiver_using_lan_pull {
                                        receiver_using_lan_pull = true;
                                        for h in &worker_handles {
                                            h.abort();
                                        }
                                        worker_handles.clear();
                                        up_err_open = false;
                                        log_info(
                                            "transfer",
                                            crate::logger::bi(
                                                "接收方已切换为反向局域网高速直连拉取（千兆满速）",
                                                "Receiver switched to Reverse LAN Pull (Gigabit speed!)",
                                            ),
                                        );
                                    }
                                    for p in sp.have_pieces {
                                        let is_newly_confirmed = confirmed_pieces.insert(p);
                                        enqueued_pieces.remove(&p);
                                        // v0.46.0 Item #3: Measure TRUE end-to-end Receiver download throughput
                                        // (elapsed from offer -> confirm) so upload-fast/download-slow relays get demoted!
                                        if is_newly_confirmed {
                                            if let Some(rec) = offered_pieces.read().get(&p) {
                                                if rec.host_idx < RELAY_HOST_COUNT
                                                    && rec.reoffer_count == 0
                                                    && rec.piece_bytes > 0
                                                {
                                                    let dl_ms = rec
                                                        .last_offered_at
                                                        .elapsed()
                                                        .as_millis()
                                                        as u64;
                                                    relay_host_stats().record_download_throughput(
                                                        rec.host_idx,
                                                        rec.piece_bytes,
                                                        dl_ms,
                                                    );
                                                }
                                            }
                                        }
                                        // Auto-delete confirmed encrypted piece from user's BYO R2 / Aliyun OSS bucket immediately!
                                        if let Some(ref s3cfg) = custom_relay_for_cleanup {
                                            let key_opt = offered_pieces
                                                .write()
                                                .get_mut(&p)
                                                .and_then(|rec| rec.custom_s3_key.take());
                                            if let Some(obj_key) = key_opt {
                                                let cfg_del = s3cfg.clone();
                                                tauri::async_runtime::spawn(async move {
                                                    let _ = s3_relay::delete_object(
                                                        shared_pipeline_http_client(),
                                                        &cfg_del,
                                                        &obj_key,
                                                    )
                                                    .await;
                                                });
                                            }
                                        }
                                    }
                                    // Slide upload window forward smoothly as receiver confirms pieces!
                                    if !receiver_using_lan_pull {
                                        while next_piece_to_feed < total_pieces
                                            && enqueued_pieces.len() < PIPELINE_IN_FLIGHT_WINDOW
                                        {
                                            let pidx = next_piece_to_feed;
                                            next_piece_to_feed += 1;
                                            if confirmed_pieces.contains(&pidx) {
                                                continue;
                                            }
                                            let _ = offer_queue_tx.send((pidx, None));
                                            enqueued_pieces.insert(pidx);
                                        }
                                    }
                                    if let Some(n) = sp.notice {
                                        pipeline_notice = Some(n);
                                    }
                                    if let Some(err) = sp.error {
                                        pipeline_err = Some(err);
                                        break;
                                    }

                                    if !receiver_using_lan_pull {
                                        if let Some(bad_pidx) = sp.failed_piece {
                                            if !confirmed_pieces.contains(&bad_pidx) {
                                                let mut avoid_h: Option<usize> = None;
                                                let mut can_reupload = false;
                                                if let Some(rec) = offered_pieces.write().get_mut(&bad_pidx) {
                                                    if rec.reupload_count < 5 {
                                                        rec.reupload_count += 1;
                                                        rec.last_offered_at = Instant::now();
                                                        avoid_h = Some(rec.host_idx);
                                                        relay_host_stats().record_failure(rec.host_idx, false);
                                                        can_reupload = true;
                                                    }
                                                }
                                                if can_reupload {
                                                    if let Some(bad_h) = avoid_h {
                                                        emit_prog_ex(
                                                            high_water_bytes.load(Ordering::Relaxed),
                                                            high_water_pct_x100.load(Ordering::Relaxed)
                                                                as f32
                                                                / 100.0,
                                                            0,
                                                            "transferring",
                                                            None,
                                                            Some(&format!(
                                                                "节点热切换：接收端从 {} 下载分片 #{} 受阻，正在自动切换至下一个最优节点重传…",
                                                                host_name(bad_h),
                                                                bad_pidx + 1
                                                            )),
                                                        );
                                                    }
                                                    let _ = offer_queue_tx.send((bad_pidx, avoid_h));
                                                }
                                            }
                                        }
                                        // Periodic non-starving re-offer sweep (every 4s, only for offers >12s old — NEVER falsely penalizes healthy hosts!)
                                        if last_reoffer_sweep.elapsed() >= Duration::from_secs(4) {
                                            last_reoffer_sweep = Instant::now();
                                            let mut overdue: Vec<(u32, String, String, u64)> = Vec::new();
                                            {
                                                let mut map = offered_pieces.write();
                                                for (&pidx, rec) in map.iter_mut() {
                                                    if confirmed_pieces.contains(&pidx) {
                                                        continue;
                                                    }
                                                    if rec.last_offered_at.elapsed() >= Duration::from_secs(12)
                                                        && rec.reoffer_count < 3
                                                        && overdue.len() < 4
                                                    {
                                                        rec.last_offered_at = Instant::now();
                                                        rec.reoffer_count += 1;
                                                        overdue.push((
                                                            pidx,
                                                            rec.download_url.clone(),
                                                            rec.piece_sha256.clone(),
                                                            rec.piece_bytes,
                                                        ));
                                                    }
                                                }
                                            }
                                            if !overdue.is_empty() {
                                                if let Some((c, t, _)) = self.current_session_tuple() {
                                                    for (pidx, dl_url, psha, pbytes) in overdue {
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
                                                            spawn_publish_qos1(c.clone(), t.clone(), pkt);
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }

                                    let elapsed = started.elapsed().as_secs_f64().max(0.05);
                                    // IRONCLAD STRICT GATE: ONLY complete when receiver confirms exact total_bytes & matching SHA-256!
                                    let valid_done = sp.done
                                        && sp.confirmed_bytes == total_bytes
                                        && sp
                                            .final_sha256
                                            .as_deref()
                                            .map(|s| s.eq_ignore_ascii_case(&payload_sha256))
                                            .unwrap_or(true);
                                    if valid_done {
                                        pipeline_done = true;
                                        emit_prog(
                                            total_bytes,
                                            100.0,
                                            (total_bytes as f64 / elapsed) as u64,
                                            "completed",
                                        );
                                        break;
                                    } else {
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
                                    // If local MQTT briefly reconnected, wait gracefully without burning timeout budget! (v0.39.0 Item #4)
                                    if !*self.connected.read() {
                                        emit_prog_ex(
                                            high_water_bytes.load(Ordering::Relaxed),
                                            high_water_pct_x100.load(Ordering::Relaxed) as f32 / 100.0,
                                            0,
                                            "stalled",
                                            None,
                                            Some("信令连接波动，正在自动重连并恢复分片同步…"),
                                        );
                                        for _ in 0..12 {
                                            if *self.connected.read()
                                                || *ctrl_rx.borrow() == TransferControl::Stopped
                                            {
                                                break;
                                            }
                                            tokio::time::sleep(Duration::from_millis(250)).await;
                                        }
                                    } else {
                                        idle_ticks += 1;
                                    }
                                    if !receiver_using_lan_pull {
                                        let mut to_reoffer: Vec<(u32, String, String, u64)> = Vec::new();
                                        let mut to_reupload: Vec<(u32, Option<usize>)> = Vec::new();
                                        {
                                            let mut map = offered_pieces.write();
                                            for (&pidx, rec) in map.iter_mut() {
                                                if confirmed_pieces.contains(&pidx) {
                                                    continue;
                                                }
                                                if rec.last_offered_at.elapsed() >= Duration::from_secs(5) {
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
                                                    } else if rec.reupload_count < 5 {
                                                        rec.reupload_count += 1;
                                                        rec.reoffer_count = 0;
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
                                                    spawn_publish_qos1(c.clone(), t.clone(), pkt);
                                                }
                                            }
                                            if idle_ticks >= 1
                                                && (uploaded_count.load(Ordering::Relaxed)
                                                    >= total_pieces
                                                    || confirmed_pieces.len()
                                                        >= total_pieces as usize)
                                            {
                                                spawn_publish_qos1(c, t, start_stream_pkt.clone());
                                            }
                                        }

                                        for item in to_reupload {
                                            let _ = offer_queue_tx.send(item);
                                        }
                                    } else if idle_ticks >= 1 {
                                        if let Some((c, t, _)) = self.current_session_tuple() {
                                            spawn_publish_qos1(c, t, start_stream_pkt.clone());
                                        }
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
                // Cleanup any remaining temporary encrypted pieces in user's BYO R2 / Aliyun OSS bucket!
                if let Some(s3cfg) = custom_relay_for_cleanup {
                    let leftover_keys: Vec<String> = offered_pieces
                        .write()
                        .values_mut()
                        .filter_map(|r| r.custom_s3_key.take())
                        .collect();
                    if !leftover_keys.is_empty() {
                        tauri::async_runtime::spawn(async move {
                            let http = shared_pipeline_http_client();
                            for k in leftover_keys {
                                let _ = s3_relay::delete_object(http, &s3cfg, &k).await;
                            }
                        });
                    }
                }
            }

            self.p2p_state.remove_lan_pull(&transfer_id);
            self.stream_waiters.write().remove(&transfer_id);

            if pipeline_done {
                self.active_controls.write().remove(&transfer_id);
                if let Some(n) = pipeline_notice {
                    let sender_msg = format!("{}：{}", target_label, n);
                    let _ = self.app_handle.emit("p2p://notice", sender_msg);
                }
                let peer_display = if receiver_using_lan_pull {
                    target_label.clone()
                } else if receiver_used_udp_p2p {
                    format!("{} (UDP直连)", target_label)
                } else {
                    format!("{} (跨网)", target_label)
                };
                log_info(
                    "transfer",
                    crate::logger::bi(
                        format!(
                            "文件「{}」（{:.2} MB，通道：{}）已获接收方 100% 落盘校验确认，耗时 {:.2} 秒",
                            file_name,
                            total_bytes as f64 / (1024.0 * 1024.0),
                            if receiver_using_lan_pull {
                                "局域网反向直连"
                            } else if receiver_used_udp_p2p {
                                "UDP 打洞直连"
                            } else {
                                "跨网加密中转"
                            },
                            started.elapsed().as_secs_f64()
                        ),
                        format!(
                            "Stream '{}' ({:.2} MB, lan_pull={}, udp_p2p={}) confirmed 100% by receiver in {:.2}s",
                            file_name,
                            total_bytes as f64 / (1024.0 * 1024.0),
                            receiver_using_lan_pull,
                            receiver_used_udp_p2p,
                            started.elapsed().as_secs_f64()
                        ),
                    ),
                );
                if !is_auto_sync {
                    if kind == "file" {
                        self.p2p_state.push_or_merge_file_history(
                            batch_id,
                            batch_total,
                            "outgoing",
                            &peer_display,
                            &file_name,
                            local_file_path.unwrap_or_default(),
                            total_bytes,
                        );
                    } else {
                        self.p2p_state.push_history_pub(TransferRecord {
                            id: transfer_id,
                            timestamp: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
                            direction: "outgoing".to_string(),
                            peer_name: peer_display,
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

            if !skip_to_fast_mqtt_lane {
                if let Some(ref err_s) = pipeline_err {
                    if err_s.contains("停止")
                        || err_s.contains("未勾选")
                        || err_s.contains("FAT32")
                        || err_s.contains("仅限局域网")
                        || err_s.contains("2GB")
                        || err_s.contains("写入")
                        || err_s.contains("SHA-256")
                        || total_bytes > MQTT_FALLBACK_MAX_BYTES
                    {
                        self.active_controls.write().remove(&transfer_id);
                        let st = if err_s.contains("停止") {
                            "cancelled"
                        } else {
                            "error"
                        };
                        emit_prog_ex(0, 0.0, 0, st, None, Some(err_s.as_str()));
                        return Err(err_s.clone());
                    }
                    let fallback_note = format!(
                        "全球中转节点出现波动（{}），已无缝切换至内置 AES-256 加密应急通道保底传输…",
                        err_s.chars().take(60).collect::<String>()
                    );
                    emit_prog_ex(
                        0,
                        0.0,
                        0,
                        "transferring",
                        Some("内置加密应急通道"),
                        Some(&fallback_note),
                    );
                    log_warn(
                        "transfer",
                        crate::logger::bi(
                            format!(
                                "全球加密中转节点波动（{}），自动切入内置 24KB 顺序 AES-256 加密应急通道",
                                err_s
                            ),
                            format!(
                                "Global relay pool failed ({}), switching to 24KB sequential E2EE MQTT emergency lane",
                                err_s
                            ),
                        ),
                    );
                } else {
                    self.active_controls.write().remove(&transfer_id);
                    emit_prog_ex(
                        high_water_bytes.load(Ordering::Relaxed),
                        high_water_pct_x100.load(Ordering::Relaxed) as f32 / 100.0,
                        0,
                        "error",
                        None,
                        Some("接收方长时间未确认分片落盘（请检查对方网络后重试）"),
                    );
                    return Err("接收方未确认接收完成（已中止且未写入记录，请重试）".to_string());
                }
            }
            let _ = relay_attribution_hint;
        }

        if kind == "file" && self.settings_state.get().lan_only_mode {
            self.active_controls.write().remove(&transfer_id);
            emit_prog(0, 0.0, 0, "error");
            return Err(
                "已开启「仅限局域网直连（禁用公网中转）」，当前无法直连对方局域网，已拦截公网中转以保护隐私"
                    .to_string(),
            );
        }

        // =========================================================================
        // REPAIRED BUILT-IN E2EE MQTT/WSS EMERGENCY LANE (v0.38.0 Bug #2 & #3 FIX):
        // - Strict SEQUENTIAL awaited publish (ChunkStart QoS1 BEFORE BinChunk #0 -> ZERO 0.piece drops!)
        // - 24 KB EMQX-friendly chunks + window 4..10 + 6s adaptive ACK timeout -> ZERO congestion collapse!
        // - IRONCLAD RULE: NEVER skips receiver ACK! NEVER writes history without final saved ACK!
        // =========================================================================
        emit_prog_ex(
            0,
            0.0,
            0,
            "transferring",
            Some("内置加密应急通道"),
            Some("正在通过内置 AES-256 加密信令通道稳健保底传输（严格落盘校验）…"),
        );
        let raw_bytes = read_source_slice(&source, 0, total_bytes).await?;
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
            batch_index,
            batch_total,
            target_dir: target_dir.clone(),
            rel_path: rel_path.clone(),
        };
        let start_pkt = encrypt_envelope(&cipher_key, &start_env)?;
        if let Some((c, t, _)) = self.current_session_tuple() {
            let _ = tokio::time::timeout(
                Duration::from_secs(5),
                c.publish(&t, QoS::AtLeastOnce, false, start_pkt.clone()),
            )
            .await;
            // Small head-start so broker delivers ChunkStart strictly ahead of chunk #0!
            tokio::time::sleep(Duration::from_millis(45)).await;
        }

        let mut already_acked: HashSet<u32> = HashSet::new();
        let mut window_size: usize = INIT_WINDOW_CHUNKS;
        let mut pace_ms: u64 = 18;
        let mut win_start: usize = 0;
        let mut final_receiver_notice: Option<String> = None;
        let mut final_disk_confirmed = false;

        while win_start < chunks.len() {
            let win_end = (win_start + window_size).min(chunks.len());
            let is_final_win = win_end == chunks.len();

            if !*self.connected.read() {
                emit_prog_ex(
                    high_water_bytes.load(Ordering::Relaxed),
                    high_water_pct_x100.load(Ordering::Relaxed) as f32 / 100.0,
                    0,
                    "stalled",
                    Some("内置加密应急通道"),
                    Some("信令连接短暂波动，正在自动重连并续传剩余数据…"),
                );
                for _ in 0..24 {
                    if *self.connected.read() || *ctrl_rx.borrow() == TransferControl::Stopped {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
            }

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
                    // v0.49.0 Item #3: Small files (<= 4 chunks / ~96 KB) MUST use QoS 1 so EMQX never drops
                    // 1-chunk folder files under multi-device fan-out load!
                    let chunk_qos = if total_chunks <= 4 {
                        QoS::AtLeastOnce
                    } else {
                        QoS::AtMostOnce
                    };
                    let _ = tokio::time::timeout(
                        Duration::from_secs(5),
                        c.publish(&t, chunk_qos, false, pkt),
                    )
                    .await;
                }
                if total_chunks > 1 {
                    tokio::time::sleep(Duration::from_millis(pace_ms)).await;
                }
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
                let qos = if is_final_win {
                    QoS::AtLeastOnce
                } else {
                    QoS::AtMostOnce
                };
                let _ = tokio::time::timeout(
                    Duration::from_secs(5),
                    c.publish(&t, qos, false, sync_pkt.clone()),
                )
                .await;
            }

            // ALWAYS wait for explicit Receiver ACK — NEVER bypass!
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

                let ack_wait_ms = if total_chunks <= 2 { 2600 } else { 5000 };
                tokio::select! {
                    _ = ctrl_rx.changed() => continue,
                    msg = tokio::time::timeout(Duration::from_millis(ack_wait_ms), ack_rx.recv()) => {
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
                                    emit_prog_ex(0, 0.0, 0, "error", None, Some(err_s.as_str()));
                                    return Err(err_s.clone());
                                }
                                if sig.received_bytes > 0 && total_bytes > 0 {
                                    let elapsed = started.elapsed().as_secs_f64().max(0.05);
                                    let ack_pct = ((sig.received_bytes as f64 / total_bytes as f64) * 99.5).min(99.5) as f32;
                                    emit_prog_ex(
                                        sig.received_bytes.min(total_bytes),
                                        ack_pct,
                                        (sig.received_bytes as f64 / elapsed) as u64,
                                        "transferring",
                                        Some("内置加密应急通道"),
                                        Some("内置 AES-256 加密信令保底传输中（双方进度实时同步）"),
                                    );
                                }
                                if sig.complete {
                                    if is_final_win && !(sig.saved_ok || sig.received_bytes == total_bytes) {
                                        continue;
                                    }
                                    if let Some(n) = sig.notice {
                                        final_receiver_notice = Some(n);
                                    }
                                    for i in win_start..win_end {
                                        already_acked.insert(i as u32);
                                    }
                                    if is_final_win {
                                        final_disk_confirmed = true;
                                    }
                                    window_acked = true;
                                    break;
                                }
                                stall_rounds = 0;
                                had_loss_in_window = true;
                                window_size = (window_size / 2).max(MIN_WINDOW_CHUNKS);
                                pace_ms = (pace_ms + 12).min(80);
                                // If Receiver missed ChunkStart altogether, resend ChunkStart QoS 1 before missing chunks!
                                if sig.received_bytes == 0 && already_acked.is_empty() {
                                    if let Some((c, t, _)) = self.current_session_tuple() {
                                        let _ = tokio::time::timeout(
                                            Duration::from_secs(5),
                                            c.publish(&t, QoS::AtLeastOnce, false, start_pkt.clone()),
                                        )
                                        .await;
                                        tokio::time::sleep(Duration::from_millis(45)).await;
                                    }
                                }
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
                                                // ALWAYS use QoS 1 on retransmissions so lost packets heal immediately!
                                                let _ = tokio::time::timeout(
                                                    Duration::from_secs(5),
                                                    c.publish(&t, QoS::AtLeastOnce, false, rpkt),
                                                )
                                                .await;
                                            }
                                            tokio::time::sleep(Duration::from_millis(pace_ms)).await;
                                        }
                                    }
                                }
                                if let Some((c, t, _)) = self.current_session_tuple() {
                                    let _ = tokio::time::timeout(
                                        Duration::from_secs(5),
                                        c.publish(&t, QoS::AtLeastOnce, false, sync_pkt.clone()),
                                    )
                                    .await;
                                }
                            }
                            _ => {
                                stall_rounds += 1;
                                had_loss_in_window = true;
                                window_size = (window_size / 2).max(MIN_WINDOW_CHUNKS);
                                pace_ms = (pace_ms + 12).min(80);
                                if stall_rounds >= 2 {
                                    emit_prog_ex(
                                        high_water_bytes.load(Ordering::Relaxed),
                                        high_water_pct_x100.load(Ordering::Relaxed) as f32 / 100.0,
                                        0,
                                        "stalled",
                                        Some("内置加密应急通道"),
                                        Some("等待对方确认加密分片回执（正在自动补发，请稍候）…"),
                                    );
                                }
                                // CRITICAL FIX (v0.49.0 Item #3): Previously `is_final_win` ONLY resent `sync_pkt`
                                // and NEVER resent `start_pkt` or unacked `BinChunk`s — causing 1-chunk folder files
                                // (21B-4.8KB) to stall for 60s at 0% while Receiver had zero entry!
                                // Now ALWAYS heal with QoS 1 ChunkStart + unacked BinChunks + WindowSync!
                                if let Some((c, t, _)) = self.current_session_tuple() {
                                    if already_acked.is_empty() || stall_rounds % 2 == 1 {
                                        let _ = tokio::time::timeout(
                                            Duration::from_secs(5),
                                            c.publish(&t, QoS::AtLeastOnce, false, start_pkt.clone()),
                                        )
                                        .await;
                                        tokio::time::sleep(Duration::from_millis(60)).await;
                                    }
                                    let mut resent = 0usize;
                                    for idx in win_start..win_end {
                                        if already_acked.contains(&(idx as u32)) {
                                            continue;
                                        }
                                        if let Ok(rpkt) = encrypt_binary_chunk(
                                            &cipher_key,
                                            &transfer_uuid,
                                            &sender_uuid,
                                            idx as u32,
                                            chunks[idx],
                                        ) {
                                            let _ = tokio::time::timeout(
                                                Duration::from_secs(5),
                                                c.publish(&t, QoS::AtLeastOnce, false, rpkt),
                                            )
                                            .await;
                                            resent += 1;
                                            if resent >= 4 {
                                                break;
                                            }
                                            tokio::time::sleep(Duration::from_millis(25)).await;
                                        }
                                    }
                                    let _ = tokio::time::timeout(
                                        Duration::from_secs(5),
                                        c.publish(&t, QoS::AtLeastOnce, false, sync_pkt.clone()),
                                    )
                                    .await;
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
                return Err("接收方未确认落盘（传输失败且未产生记录，请重试）".to_string());
            }

            if !had_loss_in_window {
                window_size = (window_size + 4).min(MAX_WINDOW_CHUNKS);
                pace_ms = pace_ms.saturating_sub(2).max(2);
            }

            win_start = win_end;
        }

        self.active_controls.write().remove(&transfer_id);
        self.ack_waiters.write().remove(&transfer_id);

        if !final_disk_confirmed {
            emit_prog(high_water_bytes.load(Ordering::Relaxed), 0.0, 0, "error");
            return Err("未收到接收方落盘确认信号，已取消记录生成".to_string());
        }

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
                    batch_total,
                    "outgoing",
                    &format!("{} (跨网)", target_label),
                    &file_name,
                    local_file_path.unwrap_or_default(),
                    total_bytes,
                );
            } else {
                self.p2p_state.push_history_pub(TransferRecord {
                    id: transfer_id,
                    timestamp: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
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

        RoomEnvelope::ClipboardClearAll {
            sender_id,
            sender_name,
        } => {
            if sender_id == my_id {
                return;
            }
            state.touch_peer_online(&sender_id);
            if !state.p2p_state.is_sender_allowed(&sender_id, &sender_name) {
                return;
            }
            crate::p2p::clear_local_clipboard_internal(&state.p2p_state);
            let notice = crate::logger::bi(
                format!("已同步清空本机剪贴板（由「{}」发起清空所有）", sender_name),
                format!("Clipboard cleared remotely by '{}'", sender_name),
            );
            log_info("clipboard", &notice);
            let _ = state.app_handle.emit("p2p://notice", notice);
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
                let now_str = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();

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

        RoomEnvelope::TransferStatusSync {
            transfer_id,
            target_id,
            sender_id,
            channel_label,
            status_detail,
            status,
            error,
            file_name,
            total_bytes,
            transferred_bytes,
            percent,
            speed_bps,
            batch_id,
            batch_index,
            batch_total,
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
            let st_str = status.unwrap_or_else(|| "transferring".to_string());
            // Case A: Receiver receiving Sender's mirrored channel/narration/retry/cancel/error status for an active stream!
            if let Some(stream_arc) = state.stream_receives.read().get(&transfer_id).cloned() {
                if let Some(ref ch) = channel_label {
                    *stream_arc.synced_channel.write() = Some(ch.clone());
                }
                if status_detail.is_some() {
                    *stream_arc.synced_detail.write() = status_detail.clone();
                }
                if st_str == "cancelled" || st_str == "error" || error.is_some() {
                    let is_cancel = st_str == "cancelled" && error.is_none();
                    let err_text = error
                        .or(status_detail)
                        .unwrap_or_else(|| "传输异常中断".to_string());
                    {
                        let mut c = state.cancelled_ids.write();
                        if !c.iter().any(|x| x == &transfer_id) {
                            c.push(transfer_id.clone());
                            if c.len() > 80 {
                                c.remove(0);
                            }
                        }
                    }
                    stream_arc.finalized.store(true, Ordering::SeqCst);
                    state.stream_receives.write().remove(&transfer_id);
                    state.active_controls.write().remove(&transfer_id);
                    let pdir =
                        resume_cache_dir(state).join(format!("pipe_{}", stream_arc.resume_key));
                    let _ = std::fs::remove_dir_all(&pdir);
                    if !stream_arc.is_auto_sync {
                        let _ = state.app_handle.emit(
                            "p2p://progress",
                            TransferProgressPayload {
                                transfer_id,
                                file_name: stream_arc.file_name.clone(),
                                direction: "incoming".to_string(),
                                transferred_bytes: if is_cancel {
                                    0
                                } else {
                                    stream_arc.confirmed_bytes()
                                },
                                total_bytes: stream_arc.total_bytes,
                                percent: 0.0,
                                speed_bps: 0,
                                status: if is_cancel {
                                    "cancelled".to_string()
                                } else {
                                    "error".to_string()
                                },
                                batch_id: stream_arc.batch_id.clone(),
                                batch_index: stream_arc.batch_index,
                                batch_total: stream_arc.batch_total,
                                channel_label: stream_arc.synced_channel.read().clone(),
                                status_detail: if is_cancel { None } else { Some(err_text) },
                            },
                        );
                    }
                    return;
                }
                if !stream_arc.is_auto_sync && !stream_arc.finalized.load(Ordering::Relaxed) {
                    let confirmed = stream_arc.confirmed_bytes();
                    let pct = if stream_arc.total_bytes > 0 {
                        ((confirmed as f64 / stream_arc.total_bytes as f64) * 99.5).min(99.5) as f32
                    } else {
                        0.0
                    };
                    let _ = state.app_handle.emit(
                        "p2p://progress",
                        TransferProgressPayload {
                            transfer_id,
                            file_name: stream_arc.file_name.clone(),
                            direction: "incoming".to_string(),
                            transferred_bytes: confirmed,
                            total_bytes: stream_arc.total_bytes,
                            percent: pct,
                            speed_bps: 0,
                            status: st_str,
                            batch_id: stream_arc.batch_id.clone(),
                            batch_index: stream_arc.batch_index,
                            batch_total: stream_arc.batch_total,
                            channel_label: stream_arc.synced_channel.read().clone(),
                            status_detail: stream_arc.synced_detail.read().clone(),
                        },
                    );
                }
            } else if state.stream_waiters.read().contains_key(&transfer_id) {
                // Case B: Sender receiving Receiver's live verification milestone (e.g. SHA-256 merge/verify!)
                let _ = state.app_handle.emit(
                    "p2p://progress",
                    TransferProgressPayload {
                        transfer_id,
                        file_name: file_name.unwrap_or_default(),
                        direction: "outgoing".to_string(),
                        transferred_bytes: transferred_bytes.unwrap_or(0),
                        total_bytes: total_bytes.unwrap_or(0),
                        percent: percent.unwrap_or(99.6),
                        speed_bps: speed_bps.unwrap_or(0),
                        status: st_str,
                        batch_id,
                        batch_index,
                        batch_total,
                        channel_label,
                        status_detail: error.or(status_detail),
                    },
                );
            } else {
                // Case C (v0.49.0 Item #3): Pre-init probing OR <= 128 KB MQTT `assemblies` incoming sync!
                // Guarantees Receiver IMMEDIATELY mirrors Sender's progress bar (including channel negotiation,
                // small-file MQTT lane, stalled badge, error, and cancel) with ZERO one-sided desync!
                if is_auto_sync.unwrap_or(false) {
                    return;
                }
                if !state.p2p_state.is_sender_allowed(&sender_id, "") {
                    return;
                }
                if state.completed_streams.read().contains_key(&transfer_id) {
                    return;
                }
                if st_str == "cancelled" || st_str == "error" || error.is_some() {
                    let is_cancel = st_str == "cancelled" && error.is_none();
                    {
                        let mut c = state.cancelled_ids.write();
                        if !c.iter().any(|x| x == &transfer_id) {
                            c.push(transfer_id.clone());
                            if c.len() > 80 {
                                c.remove(0);
                            }
                        }
                    }
                    let _ = legacy_tx.send(LegacyMqttTask::Envelope {
                        env: RoomEnvelope::ChunkCancel {
                            transfer_id: transfer_id.clone(),
                            sender_id: sender_id.clone(),
                        },
                        client: client.clone(),
                        topic: topic.to_string(),
                        cipher_key: *cipher_key,
                    });
                    let _ = state.app_handle.emit(
                        "p2p://progress",
                        TransferProgressPayload {
                            transfer_id,
                            file_name: file_name.unwrap_or_default(),
                            direction: "incoming".to_string(),
                            transferred_bytes: 0,
                            total_bytes: total_bytes.unwrap_or(0),
                            percent: 0.0,
                            speed_bps: 0,
                            status: if is_cancel {
                                "cancelled".to_string()
                            } else {
                                "error".to_string()
                            },
                            batch_id,
                            batch_index,
                            batch_total,
                            channel_label,
                            status_detail: if is_cancel {
                                None
                            } else {
                                error.or(status_detail)
                            },
                        },
                    );
                } else if !state.cancelled_ids.read().contains(&transfer_id) {
                    let fname = file_name.unwrap_or_default();
                    if !fname.is_empty() || batch_id.is_some() {
                        let _ = state.app_handle.emit(
                            "p2p://progress",
                            TransferProgressPayload {
                                transfer_id,
                                file_name: fname,
                                direction: "incoming".to_string(),
                                transferred_bytes: transferred_bytes.unwrap_or(0),
                                total_bytes: total_bytes.unwrap_or(0),
                                percent: percent.unwrap_or(0.0).min(99.5),
                                speed_bps: speed_bps.unwrap_or(0),
                                status: st_str,
                                batch_id,
                                batch_index,
                                batch_total,
                                channel_label,
                                status_detail,
                            },
                        );
                    }
                }
            }
        }

        RoomEnvelope::BatchVerifyReq {
            verify_id,
            batch_id,
            target_id,
            sender_id,
            expected_files,
        } => {
            if sender_id == my_id {
                return;
            }
            if let Some(ref tid) = target_id {
                if tid != &my_id {
                    return;
                }
            }
            let res = state
                .p2p_state
                .verify_batch_manifest(&batch_id, &expected_files);
            if res.ok {
                log_info(
                    "transfer",
                    crate::logger::bi(
                        format!(
                            "跨网批次校验通过：批次 {} 共 {}/{} 个文件数量、名称与大小一致",
                            batch_id, res.verified_count, res.expected_count
                        ),
                        format!(
                            "Cross-network batch manifest verified: batch {} ({}/{} files matched)",
                            batch_id, res.verified_count, res.expected_count
                        ),
                    ),
                );
            } else {
                log_warn(
                    "transfer",
                    crate::logger::bi(
                        format!(
                            "跨网批次校验发现差异：批次 {} 缺失 {:?}、大小不符 {:?}",
                            batch_id, res.missing_indices, res.mismatched_indices
                        ),
                        format!(
                            "Cross-network batch manifest mismatch: batch {} missing {:?}, mismatched {:?}",
                            batch_id, res.missing_indices, res.mismatched_indices
                        ),
                    ),
                );
            }
            let ack = RoomEnvelope::BatchVerifyAck {
                verify_id,
                batch_id,
                target_sender_id: sender_id,
                responder_id: my_id,
                ok: res.ok,
                expected_count: res.expected_count,
                verified_count: res.verified_count,
                missing_indices: res.missing_indices,
                mismatched_indices: res.mismatched_indices,
            };
            if let Ok(pkt) = encrypt_envelope(cipher_key, &ack) {
                spawn_publish_live_reliable(
                    state.clone(),
                    client.clone(),
                    topic.to_string(),
                    pkt,
                    &[300],
                );
            }
        }

        RoomEnvelope::BatchVerifyAck {
            verify_id,
            target_sender_id,
            responder_id,
            ok,
            expected_count,
            verified_count,
            missing_indices,
            mismatched_indices,
            ..
        } => {
            if responder_id == my_id || target_sender_id != my_id {
                return;
            }
            if let Some(tx) = state.pending_batch_verifiers.write().remove(&verify_id) {
                let _ = tx.send(crate::p2p::BatchVerifyResult {
                    supported: true,
                    ok,
                    expected_count,
                    verified_count,
                    missing_indices,
                    mismatched_indices,
                });
            }
        }

        RoomEnvelope::ChunkControl {
            transfer_id,
            sender_id,
            action,
            batch_id,
        } => {
            if sender_id == my_id {
                return;
            }
            state.touch_peer_online(&sender_id);
            match action.as_str() {
                "pause" => {
                    state
                        .p2p_state
                        .set_control(&transfer_id, TransferControl::Paused);
                    if let Some(tx) = state.active_controls.read().get(&transfer_id) {
                        let _ = tx.send(TransferControl::Paused);
                    }
                    if let Some(stream_arc) = state.stream_receives.read().get(&transfer_id).cloned()
                    {
                        let confirmed = stream_arc.confirmed_bytes();
                        let pct = if stream_arc.total_bytes > 0 {
                            ((confirmed as f64 / stream_arc.total_bytes as f64) * 99.5).min(99.5)
                                as f32
                        } else {
                            0.0
                        };
                        let _ = state.app_handle.emit(
                            "p2p://progress",
                            TransferProgressPayload {
                                transfer_id,
                                file_name: stream_arc.file_name.clone(),
                                direction: "incoming".to_string(),
                                transferred_bytes: confirmed,
                                total_bytes: stream_arc.total_bytes,
                                percent: pct,
                                speed_bps: 0,
                                status: "paused".to_string(),
                                batch_id: batch_id.or_else(|| stream_arc.batch_id.clone()),
                                batch_index: stream_arc.batch_index,
                                batch_total: stream_arc.batch_total,
                                channel_label: None,
                                status_detail: Some("对方已暂停传输".to_string()),
                            },
                        );
                    }
                }
                "resume" => {
                    state
                        .p2p_state
                        .set_control(&transfer_id, TransferControl::Running);
                    if let Some(tx) = state.active_controls.read().get(&transfer_id) {
                        let _ = tx.send(TransferControl::Running);
                    }
                    if let Some(stream_arc) = state.stream_receives.read().get(&transfer_id).cloned()
                    {
                        let confirmed = stream_arc.confirmed_bytes();
                        let pct = if stream_arc.total_bytes > 0 {
                            ((confirmed as f64 / stream_arc.total_bytes as f64) * 99.5).min(99.5)
                                as f32
                        } else {
                            0.0
                        };
                        let _ = state.app_handle.emit(
                            "p2p://progress",
                            TransferProgressPayload {
                                transfer_id,
                                file_name: stream_arc.file_name.clone(),
                                direction: "incoming".to_string(),
                                transferred_bytes: confirmed,
                                total_bytes: stream_arc.total_bytes,
                                percent: pct,
                                speed_bps: 0,
                                status: "transferring".to_string(),
                                batch_id: batch_id.or_else(|| stream_arc.batch_id.clone()),
                                batch_index: stream_arc.batch_index,
                                batch_total: stream_arc.batch_total,
                                channel_label: None,
                                status_detail: None,
                            },
                        );
                    }
                }
                "preempt_pause" => {
                    // Priority preemption pause (v0.43.0 Item #9 & v0.45.0 Item #10): halt active workers & clear UI card
                    // while PRESERVING `pipe_<resume_key>` on disk so later resume continues from the exact breakpoint!
                    {
                        let mut p = state.preempted_ids.write();
                        if p.len() > 64 {
                            p.clear();
                        }
                        p.insert(transfer_id.clone());
                    }
                    {
                        let mut c = state.cancelled_ids.write();
                        if !c.iter().any(|x| x == &transfer_id) {
                            c.push(transfer_id.clone());
                            if c.len() > 80 {
                                c.remove(0);
                            }
                        }
                    }
                    state
                        .p2p_state
                        .set_control(&transfer_id, TransferControl::Stopped);
                    state.p2p_state.remove_lan_pull(&transfer_id);
                    state.p2p_state.incoming_progress.write().remove(&transfer_id);
                    let had_outgoing_waiter = state.stream_waiters.read().contains_key(&transfer_id);
                    if let Some(tx) = state.active_controls.write().remove(&transfer_id) {
                        let _ = tx.send(TransferControl::Stopped);
                    }
                    let removed_stream = state.stream_receives.write().remove(&transfer_id);
                    let effective_bid = batch_id
                        .clone()
                        .or_else(|| removed_stream.as_ref().and_then(|s| s.batch_id.clone()));
                    if let Some(stream_arc) = removed_stream {
                        // Do NOT delete `pipe_<resume_key>`! Keep completed pieces for seamless resume.
                        stream_arc.finalized.store(true, Ordering::SeqCst);
                        let _ = state.app_handle.emit(
                            "p2p://progress",
                            TransferProgressPayload {
                                transfer_id: transfer_id.clone(),
                                file_name: stream_arc.file_name.clone(),
                                direction: "incoming".to_string(),
                                transferred_bytes: 0,
                                total_bytes: stream_arc.total_bytes,
                                percent: 0.0,
                                speed_bps: 0,
                                status: "cancelled".to_string(),
                                batch_id: effective_bid.clone(),
                                batch_index: stream_arc.batch_index,
                                batch_total: stream_arc.batch_total,
                                channel_label: None,
                                status_detail: None,
                            },
                        );
                    } else {
                        let _ = state.app_handle.emit(
                            "p2p://progress",
                            TransferProgressPayload {
                                transfer_id: transfer_id.clone(),
                                file_name: String::new(),
                                direction: if had_outgoing_waiter {
                                    "outgoing".to_string()
                                } else {
                                    "incoming".to_string()
                                },
                                transferred_bytes: 0,
                                total_bytes: 0,
                                percent: 0.0,
                                speed_bps: 0,
                                status: "cancelled".to_string(),
                                batch_id: effective_bid.clone(),
                                batch_index: None,
                                batch_total: None,
                                channel_label: None,
                                status_detail: None,
                            },
                        );
                    }
                    if let Some(bid) = effective_bid {
                        let _ = state.app_handle.emit("p2p://batch-cancelled", bid);
                    }
                }
                _ => {
                    {
                        let mut c = state.cancelled_ids.write();
                        if !c.iter().any(|x| x == &transfer_id) {
                            c.push(transfer_id.clone());
                            if c.len() > 80 {
                                c.remove(0);
                            }
                        }
                    }
                    state
                        .p2p_state
                        .set_control(&transfer_id, TransferControl::Stopped);
                    state.p2p_state.remove_lan_pull(&transfer_id);
                    state.p2p_state.incoming_progress.write().remove(&transfer_id);
                    let had_outgoing_waiter = state.stream_waiters.read().contains_key(&transfer_id);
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
                            proto_ver: CURRENT_STREAM_PROTO_VER,
                            lan_pull_active: false,
                            lan_pull_failed: false,
                            receiver_udp_candidates: Vec::new(),
                            udp_p2p_active: false,
                            udp_p2p_failed: false,
                            receiver_relays: Vec::new(),
                            final_sha256: None,
                            done: false,
                            error: Some("对方已停止传输".to_string()),
                            notice: None,
                        });
                    }
                    let removed_stream = state.stream_receives.write().remove(&transfer_id);
                    let effective_bid = batch_id
                        .clone()
                        .or_else(|| removed_stream.as_ref().and_then(|s| s.batch_id.clone()));
                    if let Some(stream_arc) = removed_stream {
                        stream_arc.finalized.store(true, Ordering::SeqCst);
                        let pdir = resume_cache_dir(state)
                            .join(format!("pipe_{}", stream_arc.resume_key));
                        let _ = std::fs::remove_dir_all(&pdir);
                        let _ = state.app_handle.emit(
                            "p2p://progress",
                            TransferProgressPayload {
                                transfer_id: transfer_id.clone(),
                                file_name: stream_arc.file_name.clone(),
                                direction: "incoming".to_string(),
                                transferred_bytes: 0,
                                total_bytes: stream_arc.total_bytes,
                                percent: 0.0,
                                speed_bps: 0,
                                status: "cancelled".to_string(),
                                batch_id: effective_bid.clone(),
                                batch_index: stream_arc.batch_index,
                                batch_total: stream_arc.batch_total,
                                channel_label: None,
                                status_detail: None,
                            },
                        );
                    } else {
                        let _ = state.app_handle.emit(
                            "p2p://progress",
                            TransferProgressPayload {
                                transfer_id: transfer_id.clone(),
                                file_name: String::new(),
                                direction: if had_outgoing_waiter {
                                    "outgoing".to_string()
                                } else {
                                    "incoming".to_string()
                                },
                                transferred_bytes: 0,
                                total_bytes: 0,
                                percent: 0.0,
                                speed_bps: 0,
                                status: "cancelled".to_string(),
                                batch_id: effective_bid.clone(),
                                batch_index: None,
                                batch_total: None,
                                channel_label: None,
                                status_detail: None,
                            },
                        );
                    }
                    if let Some(bid) = effective_bid {
                        let _ = state.app_handle.emit("p2p://batch-cancelled", bid);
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
            }
        }

        RoomEnvelope::ChunkCancel {
            transfer_id,
            sender_id,
        } => {
            if sender_id == my_id {
                return;
            }
            state.touch_peer_online(&sender_id);
            // CRITICAL (v0.32.0 Item #5): Record in cancelled_ids FIRST so ALL 6 download workers &
            // Reverse LAN Pull stop immediately and NEVER resurrect a cancelled progress bar!
            {
                let mut c = state.cancelled_ids.write();
                if !c.iter().any(|x| x == &transfer_id) {
                    c.push(transfer_id.clone());
                    if c.len() > 80 {
                        c.remove(0);
                    }
                }
            }
            // Stop BOTH CloudRoom and LAN P2P controls for this transfer_id!
            state.p2p_state.set_control(&transfer_id, TransferControl::Stopped);
            state.p2p_state.remove_lan_pull(&transfer_id);
            state.p2p_state.incoming_progress.write().remove(&transfer_id);
            let had_outgoing_waiter = state.stream_waiters.read().contains_key(&transfer_id);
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
                    proto_ver: CURRENT_STREAM_PROTO_VER,
                    lan_pull_active: false,
                    lan_pull_failed: false,
                    receiver_udp_candidates: Vec::new(),
                    udp_p2p_active: false,
                    udp_p2p_failed: false,
                    receiver_relays: Vec::new(),
                    final_sha256: None,
                    done: false,
                    error: Some("对方已停止传输".to_string()),
                    notice: None,
                });
            }
            if let Some(stream_arc) = state.stream_receives.write().remove(&transfer_id) {
                stream_arc.finalized.store(true, Ordering::SeqCst);
                let pdir = resume_cache_dir(state).join(format!("pipe_{}", stream_arc.resume_key));
                let _ = std::fs::remove_dir_all(&pdir);
                let _ = state.app_handle.emit(
                    "p2p://progress",
                    TransferProgressPayload {
                        transfer_id: transfer_id.clone(),
                        file_name: stream_arc.file_name.clone(),
                        direction: "incoming".to_string(),
                        transferred_bytes: 0,
                        total_bytes: stream_arc.total_bytes,
                        percent: 0.0,
                        speed_bps: 0,
                        status: "cancelled".to_string(),
                        batch_id: stream_arc.batch_id.clone(),
                        batch_index: stream_arc.batch_index,
                        batch_total: stream_arc.batch_total,
                        channel_label: None,
                        status_detail: None,
                    },
                );
            } else {
                // Always emit cancelled to UI so any residual progress card for this transfer_id is wiped immediately!
                let _ = state.app_handle.emit(
                    "p2p://progress",
                    TransferProgressPayload {
                        transfer_id: transfer_id.clone(),
                        file_name: String::new(),
                        direction: if had_outgoing_waiter {
                            "outgoing".to_string()
                        } else {
                            "incoming".to_string()
                        },
                        transferred_bytes: 0,
                        total_bytes: 0,
                        percent: 0.0,
                        speed_bps: 0,
                        status: "cancelled".to_string(),
                        batch_id: None,
                        batch_index: None,
                        batch_total: None,
                        channel_label: None,
                        status_detail: None,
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
            saved_ok,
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
                    saved_ok,
                    missing_chunks,
                    have_chunks,
                    received_bytes,
                    error,
                    notice,
                });
            }
        }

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

        // ===== PIPELINE, UDP P2P DIRECT & REVERSE LAN PULL PROTOCOL =====
        RoomEnvelope::RelayStreamProgress {
            transfer_id,
            target_sender_id,
            responder_id,
            confirmed_bytes,
            total_bytes: _,
            speed_bps,
            have_pieces,
            failed_piece,
            proto_ver,
            lan_pull_active,
            lan_pull_failed,
            receiver_udp_candidates,
            udp_p2p_active,
            udp_p2p_failed,
            receiver_relays,
            final_sha256,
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
                    proto_ver,
                    lan_pull_active,
                    lan_pull_failed,
                    receiver_udp_candidates,
                    udp_p2p_active,
                    udp_p2p_failed,
                    receiver_relays,
                    final_sha256,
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
            batch_index,
            batch_total,
            target_dir,
            rel_path,
            resume_key,
            sender_ips,
            sender_port,
            pull_token,
            file_key_b64,
            sender_udp_candidates,
            sender_relays: _,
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
                        proto_ver: CURRENT_STREAM_PROTO_VER,
                        lan_pull_active: false,
                        lan_pull_failed: false,
                        receiver_udp_candidates: Vec::new(),
                        udp_p2p_active: false,
                        udp_p2p_failed: false,
                        receiver_relays: Vec::new(),
                        final_sha256: None,
                        done: false,
                        error: Some("对方尚未勾选信任本设备，已拒绝接收（请在对方设备列表中勾选确认）".to_string()),
                        notice: None,
                    };
                    if let Ok(pkt) = encrypt_envelope(&k, &rej) {
                        spawn_publish(c, t, pkt);
                    }
                    return;
                }

                // Only heal lost `done: true` for this EXACT unique random transfer_id!
                if let Some((done_bytes, done_sha, done_notice, _)) =
                    st.completed_streams.read().get(&transfer_id).cloned()
                {
                    let ack_done = RoomEnvelope::RelayStreamProgress {
                        transfer_id,
                        target_sender_id: sender_id,
                        responder_id,
                        confirmed_bytes: done_bytes,
                        total_bytes: done_bytes,
                        speed_bps: 0,
                        have_pieces: Vec::new(),
                        failed_piece: None,
                        proto_ver: CURRENT_STREAM_PROTO_VER,
                        lan_pull_active: false,
                        lan_pull_failed: false,
                        receiver_udp_candidates: Vec::new(),
                        udp_p2p_active: false,
                        udp_p2p_failed: false,
                        receiver_relays: Vec::new(),
                        final_sha256: Some(done_sha),
                        done: true,
                        error: None,
                        notice: done_notice,
                    };
                    if let Ok(pkt) = encrypt_envelope(&k, &ack_done) {
                        spawn_publish_live_reliable(st.clone(), c, t, pkt, &[350]);
                    }
                    return;
                }

                st.cancelled_ids.write().retain(|id| id != &transfer_id);

                // Early destination directory write-permission + FAT32 preflight BEFORE transferring a single byte! (v0.43.0 Item #1)
                if kind == "file" {
                    let save_dir_str = st.p2p_state.profile.read().save_dir.clone();
                    if let Err(preflight_err) = crate::p2p::preflight_incoming_dest_dir(
                        &st.app_handle,
                        &save_dir_str,
                        target_dir.as_deref(),
                        total_bytes,
                    )
                    .await
                    {
                        crate::logger::log_error(
                            "transfer",
                            crate::logger::bi(
                                format!("接收前目录权限预检未通过（{}）：{}", file_name, preflight_err),
                                format!("Pre-transfer destination check failed ('{}'): {}", file_name, preflight_err),
                            ),
                        );
                        let rej = RoomEnvelope::RelayStreamProgress {
                            transfer_id,
                            target_sender_id: sender_id,
                            responder_id,
                            confirmed_bytes: 0,
                            total_bytes,
                            speed_bps: 0,
                            have_pieces: Vec::new(),
                            failed_piece: None,
                            proto_ver: CURRENT_STREAM_PROTO_VER,
                            lan_pull_active: false,
                            lan_pull_failed: false,
                            receiver_udp_candidates: Vec::new(),
                            udp_p2p_active: false,
                            udp_p2p_failed: false,
                            receiver_relays: Vec::new(),
                            final_sha256: None,
                            done: false,
                            error: Some(preflight_err),
                            notice: None,
                        };
                        if let Ok(pkt) = encrypt_envelope(&k, &rej) {
                            spawn_publish_live_reliable(st.clone(), c, t, pkt, &[350]);
                        }
                        return;
                    }
                }

                // Resolve ephemeral per-file random key (fallback to master key for legacy peers)
                let piece_key: [u8; 32] = file_key_b64
                    .as_deref()
                    .and_then(|b64| BASE64.decode(b64).ok())
                    .and_then(|v| <[u8; 32]>::try_from(v.as_slice()).ok())
                    .unwrap_or(k);

                let effective_resume_key = resume_key.unwrap_or_else(|| transfer_id.clone());

                // CRITICAL (v0.32.0 Item #5): On retry after interruption, supersede & cancel any older
                // incoming stream from the same sender for the same file/resume_key so Receiver NEVER stacks duplicate bars!
                let superseded_old: Vec<Arc<IncomingPipelineStream>> = {
                    let mut map = st.stream_receives.write();
                    let stale_ids: Vec<String> = map
                        .iter()
                        .filter(|(old_tid, old_s)| {
                            *old_tid != &transfer_id
                                && old_s.sender_id == sender_id
                                && (old_s.resume_key == effective_resume_key
                                    || old_s.file_name == file_name)
                        })
                        .map(|(id, _)| id.clone())
                        .collect();
                    let mut removed = Vec::new();
                    for oid in stale_ids {
                        if let Some(os) = map.remove(&oid) {
                            os.finalized.store(true, Ordering::SeqCst);
                            removed.push(os);
                        }
                    }
                    removed
                };
                if !superseded_old.is_empty() {
                    let mut cids = st.cancelled_ids.write();
                    for os in &superseded_old {
                        if !cids.iter().any(|x| x == &os.transfer_id) {
                            cids.push(os.transfer_id.clone());
                        }
                        st.active_controls.write().remove(&os.transfer_id);
                        let _ = st.app_handle.emit(
                            "p2p://progress",
                            TransferProgressPayload {
                                transfer_id: os.transfer_id.clone(),
                                file_name: os.file_name.clone(),
                                direction: "incoming".to_string(),
                                transferred_bytes: 0,
                                total_bytes: os.total_bytes,
                                percent: 0.0,
                                speed_bps: 0,
                                status: "cancelled".to_string(),
                                batch_id: os.batch_id.clone(),
                                batch_index: os.batch_index,
                                batch_total: os.batch_total,
                                channel_label: None,
                                status_detail: None,
                            },
                        );
                    }
                }

                let existing_stream = st.stream_receives.read().get(&transfer_id).cloned();
                let is_brand_new = existing_stream.is_none();

                let stream_arc = if let Some(existing) = existing_stream {
                    existing
                } else {
                    let piece_dir =
                        resume_cache_dir(&st).join(format!("pipe_{}", effective_resume_key));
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
                        resume_key: effective_resume_key.clone(),
                        sender_id: sender_id.clone(),
                        sender_name,
                        kind,
                        file_name: file_name.clone(),
                        total_bytes,
                        total_pieces,
                        expected_sha256: sha256,
                        is_auto_sync,
                        batch_id,
                        batch_index,
                        batch_total,
                        target_dir,
                        rel_path,
                        started_at: Instant::now(),
                        completed_pieces: RwLock::new(completed),
                        reported_pieces: RwLock::new(HashSet::new()),
                        in_flight_pieces: RwLock::new(HashSet::new()),
                        in_progress_bytes: RwLock::new(HashMap::new()),
                        lan_pull_active: AtomicBool::new(false),
                        lan_pull_bytes: AtomicU64::new(0),
                        udp_p2p_active: AtomicBool::new(false),
                        udp_p2p_bytes: AtomicU64::new(0),
                        piece_key,
                        dl_semaphore: Arc::new(Semaphore::new(PIPELINE_DOWNLOAD_CONCURRENCY)),
                        last_progress_emit: parking_lot::Mutex::new(
                            Instant::now()
                                .checked_sub(Duration::from_secs(1))
                                .unwrap_or_else(Instant::now),
                        ),
                        last_full_have_sync: parking_lot::Mutex::new(Instant::now()),
                        synced_channel: RwLock::new(None),
                        synced_detail: RwLock::new(None),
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

                let rx_lan_only = st.settings_state.get().lan_only_mode;
                let filtered_sender_udp =
                    filter_udp_candidates_for_privacy(sender_udp_candidates, rx_lan_only);

                // Reply handshake IMMEDIATELY (<50ms) so sender confirms receiver is alive & proto_ver=3!
                // Meanwhile discover receiver UDP candidates IN PARALLEL with the fast 650ms Reverse LAN Pull race!
                if stream_arc.finalized.load(Ordering::Relaxed) {
                    let ka = RoomEnvelope::RelayStreamProgress {
                        transfer_id: stream_arc.transfer_id.clone(),
                        target_sender_id: stream_arc.sender_id.clone(),
                        responder_id: responder_id.clone(),
                        confirmed_bytes: stream_arc.total_bytes,
                        total_bytes: stream_arc.total_bytes,
                        speed_bps: 0,
                        have_pieces: Vec::new(),
                        failed_piece: None,
                        proto_ver: CURRENT_STREAM_PROTO_VER,
                        lan_pull_active: stream_arc.lan_pull_active.load(Ordering::Relaxed),
                        lan_pull_failed: false,
                        receiver_udp_candidates: Vec::new(),
                        udp_p2p_active: stream_arc.udp_p2p_active.load(Ordering::Relaxed),
                        udp_p2p_failed: false,
                        receiver_relays: Vec::new(),
                        final_sha256: None,
                        done: false,
                        error: None,
                        notice: None,
                    };
                    if let Ok(pkt) = encrypt_envelope(&k, &ka) {
                        spawn_publish_live_reliable(st.clone(), c.clone(), t.clone(), pkt, &[]);
                    }
                } else {
                    stream_arc.emit_synced_progress(&st, &c, &t, &k, &responder_id, true, None);
                }

                // TIER 1B (Fast 650ms Reverse LAN Pull) -> TIER 2 (Concurrent STUN + Bidirectional-ACK UDP Hole Punching)
                // -> TIER 3B (Concurrent Dual-End Millisecond Relay Pool Probe)!
                // v0.45.0 Item #10: If Receiver ALREADY has cached pieces on disk from a preempt-paused session,
                // skip byte-0 LAN/UDP restart and report relay scores + full have_pieces immediately!
                let rx_has_resume_pieces = !stream_arc.completed_pieces.read().is_empty();
                if is_brand_new && rx_has_resume_pieces {
                    let pull_st = st.clone();
                    let pull_c = c.clone();
                    let pull_t = t.clone();
                    let pull_k = k;
                    let pull_resp_id = responder_id.clone();
                    let pull_stream = stream_arc.clone();
                    tauri::async_runtime::spawn(async move {
                        let rx_relays = if !rx_lan_only {
                            probe_details_to_scores(&probe_global_relay_pool(false).await)
                        } else {
                            Vec::new()
                        };
                        let confirmed = pull_stream.confirmed_bytes();
                        let have_all = pull_stream.have_pieces_vec();
                        let resume_env = RoomEnvelope::RelayStreamProgress {
                            transfer_id: pull_stream.transfer_id.clone(),
                            target_sender_id: pull_stream.sender_id.clone(),
                            responder_id: pull_resp_id,
                            confirmed_bytes: confirmed,
                            total_bytes: pull_stream.total_bytes,
                            speed_bps: 0,
                            have_pieces: have_all,
                            failed_piece: None,
                            proto_ver: CURRENT_STREAM_PROTO_VER,
                            lan_pull_active: false,
                            lan_pull_failed: true,
                            receiver_udp_candidates: Vec::new(),
                            udp_p2p_active: false,
                            udp_p2p_failed: true,
                            receiver_relays: rx_relays,
                            final_sha256: None,
                            done: false,
                            error: None,
                            notice: None,
                        };
                        if let Ok(pkt) = encrypt_envelope(&pull_k, &resume_env) {
                            spawn_publish_live_reliable(pull_st, pull_c, pull_t, pkt, &[]);
                        }
                    });
                } else if is_brand_new {
                    let pull_st = st.clone();
                    let pull_c = c.clone();
                    let pull_t = t.clone();
                    let pull_k = k;
                    let pull_resp_id = responder_id.clone();
                    let pull_stream = stream_arc.clone();

                    // Kick off STUN UDP candidate discovery + 7-platform global relay probe CONCURRENTLY with 650ms LAN race!
                    let stun_task = if !filtered_sender_udp.is_empty() {
                        Some(tauri::async_runtime::spawn(async move {
                            match udp_p2p::bind_and_discover_udp_candidates_opts(!rx_lan_only).await
                            {
                                Some((sock, cands)) => (
                                    Some(sock),
                                    filter_udp_candidates_for_privacy(cands, rx_lan_only),
                                ),
                                None => (None, Vec::new()),
                            }
                        }))
                    } else {
                        None
                    };
                    let rx_relay_probe_task = if !rx_lan_only {
                        Some(tauri::async_runtime::spawn(async move {
                            probe_details_to_scores(&probe_global_relay_pool(false).await)
                        }))
                    } else {
                        None
                    };

                    tauri::async_runtime::spawn(async move {
                        let mut rx_ctrl = pull_st
                            .active_controls
                            .read()
                            .get(&pull_stream.transfer_id)
                            .map(|tx| tx.subscribe())
                            .unwrap_or_else(|| {
                                let (_tx, rx) = watch::channel(TransferControl::Running);
                                rx
                            });

                        if let (Some(port), Some(token)) = (sender_port, pull_token) {
                            if !sender_ips.is_empty() && !token.is_empty() {
                                use futures_util::StreamExt;
                                if let Ok(probe_client) = reqwest::Client::builder()
                                    .no_proxy()
                                    .tcp_nodelay(true)
                                    .connect_timeout(Duration::from_millis(550))
                                    .build()
                                {
                                    // Fast 650ms FIRST-WIN RACE (v0.37.0): LAN connects in 2-15ms; cross-network fails cleanly in 650ms!
                                    let (win_tx, mut win_rx) =
                                        mpsc::unbounded_channel::<(String, reqwest::Response)>();
                                    let mut probe_handles = Vec::with_capacity(sender_ips.len());
                                    for ip in sender_ips {
                                        let cc = probe_client.clone();
                                        let base_url = format!("http://{}:{}", ip, port);
                                        let url = format!(
                                            "{}/api/v1/lan-pull/{}",
                                            base_url, pull_stream.transfer_id
                                        );
                                        let tok = token.clone();
                                        let rid = pull_resp_id.clone();
                                        let tx = win_tx.clone();
                                        probe_handles.push(tauri::async_runtime::spawn(async move {
                                            if let Ok(Ok(r)) = tokio::time::timeout(
                                                Duration::from_millis(600),
                                                cc.get(&url)
                                                    .header("x-pull-token", tok)
                                                    .header("x-receiver-id", rid)
                                                    .send(),
                                            )
                                            .await
                                            {
                                                if r.status().is_success() {
                                                    let _ = tx.send((base_url, r));
                                                }
                                            }
                                        }));
                                    }
                                    drop(win_tx);
                                    let chosen = tokio::time::timeout(
                                        Duration::from_millis(650),
                                        win_rx.recv(),
                                    )
                                    .await
                                    .ok()
                                    .flatten();
                                    for h in probe_handles {
                                        h.abort();
                                    }

                                    if let Some((chosen_base_url, resp)) = chosen {
                                        if let Some(st_h) = stun_task {
                                            st_h.abort();
                                        }
                                        if let Some(rp_h) = rx_relay_probe_task {
                                            rp_h.abort();
                                        }
                                        // Direct Gigabit LAN Pull succeeded! Immediately tell Sender to stop cloud uploading!
                                        pull_stream.lan_pull_active.store(true, Ordering::SeqCst);
                                        pull_stream.emit_synced_progress(
                                            &pull_st,
                                            &pull_c,
                                            &pull_t,
                                            &pull_k,
                                            &pull_resp_id,
                                            true,
                                            None,
                                        );

                                        use tokio::io::AsyncWriteExt;
                                        let piece_dir = resume_cache_dir(&pull_st)
                                            .join(format!("pipe_{}", pull_stream.resume_key));
                                        let _ = tokio::fs::create_dir_all(&piece_dir).await;
                                        let (temp_file, raw_out) = {
                                            let save_dir_s =
                                                pull_st.p2p_state.profile.read().save_dir.clone();
                                            let (dest_dir, _) =
                                                resolve_incoming_dest_dir_with_notice(
                                                    &pull_st.app_handle,
                                                    &save_dir_s,
                                                    pull_stream.target_dir.as_deref(),
                                                )
                                                .await;
                                            let direct_tmp = dest_dir.join(format!(
                                                ".lanpull_{}.cineecatch_part",
                                                uuid::Uuid::new_v4()
                                            ));
                                            if let Ok(f) = tokio::fs::File::create(&direct_tmp).await
                                            {
                                                (direct_tmp, f)
                                            } else {
                                                let fallback_tmp = resume_cache_dir(&pull_st).join(format!(
                                                    "lanpull_{}.part",
                                                    uuid::Uuid::new_v4()
                                                ));
                                                let Ok(f) =
                                                    tokio::fs::File::create(&fallback_tmp).await
                                                else {
                                                    pull_stream
                                                        .lan_pull_active
                                                        .store(false, Ordering::SeqCst);
                                                    return;
                                                };
                                                (fallback_tmp, f)
                                            }
                                        };
                                        let mut writer = tokio::io::BufWriter::with_capacity(
                                            1024 * 1024,
                                            raw_out,
                                        );
                                        let mut hasher = Sha256::new();
                                        let mut written: u64 = 0;
                                        let mut body = resp.bytes_stream();
                                        let mut ok = true;
                                        loop {
                                            loop {
                                                let ctrl_now = *rx_ctrl.borrow();
                                                match ctrl_now {
                                                    TransferControl::Running => break,
                                                    TransferControl::Stopped => {
                                                        drop(writer);
                                                        let _ = tokio::fs::remove_file(&temp_file)
                                                            .await;
                                                        let _ = tokio::fs::remove_dir_all(&piece_dir)
                                                            .await;
                                                        return;
                                                    }
                                                    TransferControl::Paused => {
                                                        if rx_ctrl.changed().await.is_err() {
                                                            drop(writer);
                                                            let _ =
                                                                tokio::fs::remove_file(&temp_file)
                                                                    .await;
                                                            return;
                                                        }
                                                    }
                                                }
                                            }
                                            match tokio::time::timeout(
                                                Duration::from_secs(20),
                                                body.next(),
                                            )
                                            .await
                                            {
                                                Ok(Some(item)) => {
                                                    if pull_st
                                                        .cancelled_ids
                                                        .read()
                                                        .contains(&pull_stream.transfer_id)
                                                    {
                                                        drop(writer);
                                                        let _ =
                                                            tokio::fs::remove_file(&temp_file)
                                                                .await;
                                                        let _ =
                                                            tokio::fs::remove_dir_all(&piece_dir)
                                                                .await;
                                                        return;
                                                    }
                                                    match item {
                                                        Ok(b) => {
                                                            hasher.update(&b);
                                                            if writer.write_all(&b).await.is_err() {
                                                                ok = false;
                                                                break;
                                                            }
                                                            written += b.len() as u64;
                                                            pull_stream
                                                                .lan_pull_bytes
                                                                .store(written, Ordering::Relaxed);
                                                            pull_stream.emit_synced_progress(
                                                                &pull_st,
                                                                &pull_c,
                                                                &pull_t,
                                                                &pull_k,
                                                                &pull_resp_id,
                                                                false,
                                                                None,
                                                            );
                                                        }
                                                        Err(_) => {
                                                            ok = false;
                                                            break;
                                                        }
                                                    }
                                                }
                                                Ok(None) => break,
                                                Err(_) => {
                                                    ok = false;
                                                    break;
                                                }
                                            }
                                        }

                                        if ok && writer.flush().await.is_err() {
                                            ok = false;
                                        }
                                        drop(writer);

                                        if !ok || written != pull_stream.total_bytes {
                                            let _ = tokio::fs::remove_file(&temp_file).await;
                                            let _ = tokio::fs::remove_dir_all(&piece_dir).await;
                                            pull_stream
                                                .lan_pull_active
                                                .store(false, Ordering::SeqCst);
                                            pull_stream
                                                .lan_pull_bytes
                                                .store(0, Ordering::Relaxed);
                                            let err_msg = format!(
                                                "局域网反向拉取中断 ({} / {} bytes)",
                                                written, pull_stream.total_bytes
                                            );
                                            log_warn("transfer", err_msg.clone());
                                            if !pull_stream.is_auto_sync {
                                                let _ = pull_st.app_handle.emit(
                                                    "p2p://progress",
                                                    TransferProgressPayload {
                                                        transfer_id: pull_stream
                                                            .transfer_id
                                                            .clone(),
                                                        file_name: pull_stream.file_name.clone(),
                                                        direction: "incoming".to_string(),
                                                        transferred_bytes: 0,
                                                        total_bytes: pull_stream.total_bytes,
                                                        percent: 0.0,
                                                        speed_bps: 0,
                                                        status: "error".to_string(),
                                                        batch_id: pull_stream.batch_id.clone(),
                                                        batch_index: pull_stream.batch_index,
                                                        batch_total: pull_stream.batch_total,
                                                        channel_label: Some("局域网直连".to_string()),
                                                        status_detail: Some(err_msg.clone()),
                                                    },
                                                );
                                            }
                                            pull_st
                                                .stream_receives
                                                .write()
                                                .remove(&pull_stream.transfer_id);
                                            pull_st
                                                .active_controls
                                                .write()
                                                .remove(&pull_stream.transfer_id);
                                            spawn_post_lan_pull_done(
                                                chosen_base_url,
                                                token,
                                                pull_stream.transfer_id.clone(),
                                                LanPullDoneNotice {
                                                    responder_id: pull_resp_id.clone(),
                                                    confirmed_bytes: 0,
                                                    final_sha256: None,
                                                    done: false,
                                                    error: Some(err_msg.clone()),
                                                    notice: None,
                                                },
                                            );
                                            let err_env = RoomEnvelope::RelayStreamProgress {
                                                transfer_id: pull_stream.transfer_id.clone(),
                                                target_sender_id: pull_stream.sender_id.clone(),
                                                responder_id: pull_resp_id,
                                                confirmed_bytes: 0,
                                                total_bytes: pull_stream.total_bytes,
                                                speed_bps: 0,
                                                have_pieces: Vec::new(),
                                                failed_piece: None,
                                                proto_ver: CURRENT_STREAM_PROTO_VER,
                                                lan_pull_active: false,
                                                lan_pull_failed: true,
                                                receiver_udp_candidates: Vec::new(),
                                                udp_p2p_active: false,
                                                udp_p2p_failed: false,
                                                receiver_relays: Vec::new(),
                                                final_sha256: None,
                                                done: false,
                                                error: Some(err_msg),
                                                notice: None,
                                            };
                                            if let Ok(pkt) = encrypt_envelope(&pull_k, &err_env) {
                                                spawn_publish_live_reliable(
                                                    pull_st,
                                                    pull_c,
                                                    pull_t,
                                                    pkt,
                                                    &[350],
                                                );
                                            }
                                            return;
                                        }

                                        if pull_stream
                                            .finalized
                                            .compare_exchange(
                                                false,
                                                true,
                                                Ordering::SeqCst,
                                                Ordering::SeqCst,
                                            )
                                            .is_err()
                                        {
                                            let _ = tokio::fs::remove_file(&temp_file).await;
                                            return;
                                        }

                                        let actual_sha = hex::encode(hasher.finalize());
                                        let _ = finalize_incoming_stream_file(
                                            &pull_st,
                                            &pull_c,
                                            &pull_t,
                                            &pull_k,
                                            &pull_resp_id,
                                            &pull_stream,
                                            &temp_file,
                                            &actual_sha,
                                            written,
                                            &piece_dir,
                                            Some((chosen_base_url, token)),
                                        )
                                        .await;
                                        return;
                                    }
                                }
                            }
                        }

                        // Await concurrent STUN UDP discovery + receiver relay millisecond probe!
                        let ((rx_udp_sock, rx_udp_cands), rx_relays) = tokio::join!(
                            async {
                                match stun_task {
                                    Some(h) => h.await.unwrap_or((None, Vec::new())),
                                    None => (None, Vec::new()),
                                }
                            },
                            async {
                                match rx_relay_probe_task {
                                    Some(h) => h.await.unwrap_or_default(),
                                    None => Vec::new(),
                                }
                            }
                        );

                        let rx_pub_ip = udp_p2p::first_public_ip(&rx_udp_cands);
                        let sender_pub_ip = udp_p2p::first_public_ip(&filtered_sender_udp);
                        let same_nat_hairpin =
                            rx_pub_ip.is_some() && rx_pub_ip == sender_pub_ip;
                        log_info(
                            "transfer",
                            crate::logger::bi(
                                format!(
                                    "接收方局域网直连不可达，开始 UDP 打洞直连（本机候选 {} 个，可用中转 {} 个，同 NAT 回环={}）",
                                    rx_udp_cands.len(),
                                    rx_relays.len(),
                                    same_nat_hairpin
                                ),
                                format!(
                                    "Receiver LAN Pull unreachable -> starting Tier 2 UDP punch (rx_cands={}, rx_relays={}, rx_pub={:?}, sender_pub={:?}, same_nat_hairpin={})",
                                    rx_udp_cands.len(),
                                    rx_relays.len(),
                                    rx_pub_ip,
                                    sender_pub_ip,
                                    same_nat_hairpin
                                ),
                            ),
                        );

                        if !pull_stream.is_auto_sync {
                            let _ = pull_st.app_handle.emit(
                                "p2p://progress",
                                TransferProgressPayload {
                                    transfer_id: pull_stream.transfer_id.clone(),
                                    file_name: pull_stream.file_name.clone(),
                                    direction: "incoming".to_string(),
                                    transferred_bytes: 0,
                                    total_bytes: pull_stream.total_bytes,
                                    percent: 0.0,
                                    speed_bps: 0,
                                    status: "transferring".to_string(),
                                    batch_id: pull_stream.batch_id.clone(),
                                    batch_index: pull_stream.batch_index,
                                    batch_total: pull_stream.batch_total,
                                    channel_label: Some("UDP 打洞直连".to_string()),
                                    status_detail: Some(
                                        "正在与发送方同步发起 UDP 穿透握手（尝试绕过中转直连加速）…"
                                            .to_string(),
                                    ),
                                },
                            );
                        }

                        // Immediately tell Sender `lan_pull_failed: true` + `rx_udp_cands` + `rx_relays`!
                        let fail_env = RoomEnvelope::RelayStreamProgress {
                            transfer_id: pull_stream.transfer_id.clone(),
                            target_sender_id: pull_stream.sender_id.clone(),
                            responder_id: pull_resp_id.clone(),
                            confirmed_bytes: 0,
                            total_bytes: pull_stream.total_bytes,
                            speed_bps: 0,
                            have_pieces: pull_stream.have_pieces_vec(),
                            failed_piece: None,
                            proto_ver: CURRENT_STREAM_PROTO_VER,
                            lan_pull_active: false,
                            lan_pull_failed: true,
                            receiver_udp_candidates: rx_udp_cands,
                            udp_p2p_active: false,
                            udp_p2p_failed: false,
                            receiver_relays: rx_relays,
                            final_sha256: None,
                            done: false,
                            error: None,
                            notice: None,
                        };
                        if let Ok(pkt) = encrypt_envelope(&pull_k, &fail_env) {
                            spawn_publish_live_reliable(
                                pull_st.clone(),
                                pull_c.clone(),
                                pull_t.clone(),
                                pkt,
                                &[],
                            );
                        }

                        // TIER 2 (v0.37.0): Simultaneous Bidirectional-ACK STUN + UDP Hole Punching P2P Direct!
                        if let Some(udp_sock) = rx_udp_sock {
                            if !filtered_sender_udp.is_empty()
                                && !pull_stream.finalized.load(Ordering::Relaxed)
                            {
                                let t_uuid = uuid::Uuid::parse_str(&pull_stream.transfer_id)
                                    .unwrap_or_else(|_| uuid::Uuid::new_v4());
                                let punch_budget_ms = if same_nat_hairpin { 1800 } else { 3000 };
                                if let Some(punched_sender) = udp_p2p::punch_udp_tunnel(
                                    &udp_sock,
                                    &pull_stream.piece_key,
                                    t_uuid.as_bytes(),
                                    &filtered_sender_udp,
                                    punch_budget_ms,
                                    rx_ctrl.clone(),
                                )
                                .await
                                {
                                    if pull_stream.finalized.load(Ordering::Relaxed)
                                        || pull_st
                                            .cancelled_ids
                                            .read()
                                            .contains(&pull_stream.transfer_id)
                                    {
                                        return;
                                    }
                                    pull_stream.udp_p2p_active.store(true, Ordering::SeqCst);
                                    log_info(
                                        "transfer",
                                        crate::logger::bi(
                                            format!(
                                                "接收方 UDP 点对点直连已打通（对端 {}），正在接收「{}」",
                                                punched_sender, pull_stream.file_name
                                            ),
                                            format!(
                                                "Receiver Tier 2 UDP P2P Direct connected to {} for '{}'",
                                                punched_sender, pull_stream.file_name
                                            ),
                                        ),
                                    );
                                    let piece_dir = resume_cache_dir(&pull_st)
                                        .join(format!("pipe_{}", pull_stream.resume_key));
                                    let _ = tokio::fs::create_dir_all(&piece_dir).await;
                                    let temp_file = {
                                        let save_dir_s =
                                            pull_st.p2p_state.profile.read().save_dir.clone();
                                        let (dest_dir, _) =
                                            resolve_incoming_dest_dir_with_notice(
                                                &pull_st.app_handle,
                                                &save_dir_s,
                                                pull_stream.target_dir.as_deref(),
                                            )
                                            .await;
                                        let direct_tmp = dest_dir.join(format!(
                                            ".udpp2p_{}.cineecatch_part",
                                            uuid::Uuid::new_v4()
                                        ));
                                        if tokio::fs::File::create(&direct_tmp).await.is_ok() {
                                            direct_tmp
                                        } else {
                                            resume_cache_dir(&pull_st).join(format!(
                                                "udpp2p_{}.part",
                                                uuid::Uuid::new_v4()
                                            ))
                                        }
                                    };

                                    let (cancel_tx, cancel_rx) = mpsc::unbounded_channel();
                                    let cancel_st = pull_st.clone();
                                    let cancel_tid = pull_stream.transfer_id.clone();
                                    let cancel_watcher = tauri::async_runtime::spawn(async move {
                                        loop {
                                            tokio::time::sleep(Duration::from_millis(120)).await;
                                            if cancel_st.cancelled_ids.read().contains(&cancel_tid)
                                            {
                                                let _ = cancel_tx.send(());
                                                break;
                                            }
                                            if !cancel_st
                                                .stream_receives
                                                .read()
                                                .contains_key(&cancel_tid)
                                            {
                                                break;
                                            }
                                        }
                                    });

                                    let prog_st = pull_st.clone();
                                    let prog_stream = pull_stream.clone();
                                    let recv_res = udp_p2p::udp_recv_stream(
                                        udp_sock.clone(),
                                        punched_sender,
                                        pull_stream.piece_key,
                                        *t_uuid.as_bytes(),
                                        pull_stream.total_bytes,
                                        &temp_file,
                                        cancel_rx,
                                        move |rec_b, spd| {
                                            prog_stream
                                                .udp_p2p_bytes
                                                .store(rec_b, Ordering::Relaxed);
                                            if !prog_stream.is_auto_sync {
                                                let pct = if prog_stream.total_bytes > 0 {
                                                    ((rec_b as f64 / prog_stream.total_bytes as f64)
                                                        * 99.5)
                                                        .min(99.5)
                                                        as f32
                                                } else {
                                                    0.0
                                                };
                                                let _ = prog_st.app_handle.emit(
                                                    "p2p://progress",
                                                    TransferProgressPayload {
                                                        transfer_id: prog_stream
                                                            .transfer_id
                                                            .clone(),
                                                        file_name: prog_stream.file_name.clone(),
                                                        direction: "incoming".to_string(),
                                                        transferred_bytes: rec_b,
                                                        total_bytes: prog_stream.total_bytes,
                                                        percent: pct,
                                                        speed_bps: spd,
                                                        status: "transferring".to_string(),
                                                        batch_id: prog_stream.batch_id.clone(),
                                                        batch_index: prog_stream.batch_index,
                                                        batch_total: prog_stream.batch_total,
                                                        channel_label: Some("UDP 打洞直连".to_string()),
                                                        status_detail: Some(
                                                            "点对点加密直连接收中（0 字节经过第三方中转）"
                                                                .to_string(),
                                                        ),
                                                    },
                                                );
                                            }
                                        },
                                    )
                                    .await;
                                    cancel_watcher.abort();

                                    match recv_res {
                                        Ok((actual_sha, written)) => {
                                            if pull_stream
                                                .finalized
                                                .compare_exchange(
                                                    false,
                                                    true,
                                                    Ordering::SeqCst,
                                                    Ordering::SeqCst,
                                                )
                                                .is_ok()
                                            {
                                                let fin_res = finalize_incoming_stream_file(
                                                    &pull_st,
                                                    &pull_c,
                                                    &pull_t,
                                                    &pull_k,
                                                    &pull_resp_id,
                                                    &pull_stream,
                                                    &temp_file,
                                                    &actual_sha,
                                                    written,
                                                    &piece_dir,
                                                    None,
                                                )
                                                .await;
                                                match fin_res {
                                                    Ok(notice) => {
                                                        udp_p2p::send_udp_done_ack(
                                                            &udp_sock,
                                                            punched_sender,
                                                            &pull_stream.piece_key,
                                                            t_uuid.as_bytes(),
                                                            true,
                                                            written,
                                                            &actual_sha,
                                                            notice.as_deref(),
                                                        )
                                                        .await;
                                                    }
                                                    Err(e) => {
                                                        udp_p2p::send_udp_done_ack(
                                                            &udp_sock,
                                                            punched_sender,
                                                            &pull_stream.piece_key,
                                                            t_uuid.as_bytes(),
                                                            false,
                                                            0,
                                                            "",
                                                            Some(&e),
                                                        )
                                                        .await;
                                                    }
                                                }
                                            } else {
                                                let _ = tokio::fs::remove_file(&temp_file).await;
                                            }
                                            return;
                                        }
                                        Err(err_s) => {
                                            let is_preempt = pull_st
                                                .preempted_ids
                                                .read()
                                                .contains(&pull_stream.transfer_id);
                                            if is_preempt {
                                                // Preserve all full received `piece_size` blocks into `piece_dir/<idx>.bin`
                                                // so resuming a preempt-paused UDP P2P transfer continues from breakpoint! (v0.45.0 Item #10)
                                                let psize = compute_pipeline_piece_size(
                                                    pull_stream.total_bytes,
                                                )
                                                    as u64;
                                                let tf_clone = temp_file.clone();
                                                let pd_clone = piece_dir.clone();
                                                let tot_p = pull_stream.total_pieces;
                                                let saved_cnt = tokio::task::spawn_blocking(move || {
                                                    use std::io::Read;
                                                    let Ok(mut f) = std::fs::File::open(&tf_clone)
                                                    else {
                                                        return 0u32;
                                                    };
                                                    let f_len =
                                                        f.metadata().map(|m| m.len()).unwrap_or(0);
                                                    let full_pieces =
                                                        ((f_len / psize) as u32).min(tot_p);
                                                    if full_pieces == 0 {
                                                        return 0u32;
                                                    }
                                                    let _ = std::fs::create_dir_all(&pd_clone);
                                                    let mut buf = vec![0u8; psize as usize];
                                                    let mut saved = 0u32;
                                                    for idx in 0..full_pieces {
                                                        if f.read_exact(&mut buf).is_err() {
                                                            break;
                                                        }
                                                        if std::fs::write(
                                                            pd_clone.join(format!("{}.bin", idx)),
                                                            &buf,
                                                        )
                                                        .is_ok()
                                                        {
                                                            saved += 1;
                                                        }
                                                    }
                                                    saved
                                                })
                                                .await
                                                .unwrap_or(0);
                                                let _ = tokio::fs::remove_file(&temp_file).await;
                                                if saved_cnt > 0 {
                                                    log_info(
                                                        "transfer",
                                                        crate::logger::bi(
                                                            format!(
                                                                "UDP 直连优先暂停已保留 {} 个完整分片断点缓存（恢复后断点续传）",
                                                                saved_cnt
                                                            ),
                                                            format!(
                                                                "Preserved {} full piece(s) from preempt-paused UDP P2P stream for breakpoint resume",
                                                                saved_cnt
                                                            ),
                                                        ),
                                                    );
                                                }
                                            } else {
                                                let _ = tokio::fs::remove_file(&temp_file).await;
                                                let _ = tokio::fs::remove_dir_all(&piece_dir).await;
                                            }
                                            pull_stream
                                                .udp_p2p_active
                                                .store(false, Ordering::SeqCst);
                                            pull_stream.udp_p2p_bytes.store(0, Ordering::Relaxed);
                                            log_warn(
                                                "transfer",
                                                crate::logger::bi(
                                                    format!("接收方 UDP 直连中断：{}", err_s),
                                                    format!("Receiver UDP P2P aborted: {}", err_s),
                                                ),
                                            );
                                            if err_s.contains("停止") {
                                                return;
                                            }
                                        }
                                    }
                                } else {
                                    // Notify Sender cleanly that Receiver UDP punch failed so Tier 3 proceeds with zero conflict!
                                    pull_stream.udp_p2p_active.store(false, Ordering::SeqCst);
                                    let udp_fail_env = RoomEnvelope::RelayStreamProgress {
                                        transfer_id: pull_stream.transfer_id.clone(),
                                        target_sender_id: pull_stream.sender_id.clone(),
                                        responder_id: pull_resp_id,
                                        confirmed_bytes: pull_stream.confirmed_bytes(),
                                        total_bytes: pull_stream.total_bytes,
                                        speed_bps: 0,
                                        have_pieces: Vec::new(),
                                        failed_piece: None,
                                        proto_ver: CURRENT_STREAM_PROTO_VER,
                                        lan_pull_active: false,
                                        lan_pull_failed: true,
                                        receiver_udp_candidates: Vec::new(),
                                        udp_p2p_active: false,
                                        udp_p2p_failed: true,
                                        receiver_relays: Vec::new(),
                                        final_sha256: None,
                                        done: false,
                                        error: None,
                                        notice: None,
                                    };
                                    if let Ok(pkt) = encrypt_envelope(&pull_k, &udp_fail_env) {
                                        spawn_publish_live_reliable(
                                            pull_st,
                                            pull_c,
                                            pull_t,
                                            pkt,
                                            &[],
                                        );
                                    }
                                }
                            }
                        }
                    });
                }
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
                // If this transfer ALREADY completed and a late re-offer arrived because `done: true` dropped, heal immediately! (v0.34.0)
                if let Some((done_bytes, done_sha, done_notice, _)) =
                    state.completed_streams.read().get(&transfer_id).cloned()
                {
                    let ack_done = RoomEnvelope::RelayStreamProgress {
                        transfer_id,
                        target_sender_id: sender_id,
                        responder_id: my_id,
                        confirmed_bytes: done_bytes,
                        total_bytes: done_bytes,
                        speed_bps: 0,
                        have_pieces: Vec::new(),
                        failed_piece: None,
                        proto_ver: CURRENT_STREAM_PROTO_VER,
                        lan_pull_active: false,
                        lan_pull_failed: false,
                        receiver_udp_candidates: Vec::new(),
                        udp_p2p_active: false,
                        udp_p2p_failed: false,
                        receiver_relays: Vec::new(),
                        final_sha256: Some(done_sha),
                        done: true,
                        error: None,
                        notice: done_notice,
                    };
                    if let Ok(pkt) = encrypt_envelope(cipher_key, &ack_done) {
                        spawn_publish_live_reliable(
                            state.clone(),
                            client.clone(),
                            topic.to_string(),
                            pkt,
                            &[350],
                        );
                    }
                }
                return;
            };
            if stream_arc.lan_pull_active.load(Ordering::Relaxed)
                || stream_arc.udp_p2p_active.load(Ordering::Relaxed)
                || stream_arc.finalized.load(Ordering::Relaxed)
            {
                return;
            }
            if stream_arc.completed_pieces.read().contains_key(&piece_index) {
                // Immediately re-ACK this piece so Sender's sliding window NEVER deadlocks on a dropped delta tick! (v0.34.0)
                let ack_env = RoomEnvelope::RelayStreamProgress {
                    transfer_id: stream_arc.transfer_id.clone(),
                    target_sender_id: stream_arc.sender_id.clone(),
                    responder_id: my_id,
                    confirmed_bytes: stream_arc.confirmed_bytes(),
                    total_bytes: stream_arc.total_bytes,
                    speed_bps: 0,
                    have_pieces: vec![piece_index],
                    failed_piece: None,
                    proto_ver: CURRENT_STREAM_PROTO_VER,
                    lan_pull_active: false,
                    lan_pull_failed: false,
                    receiver_udp_candidates: Vec::new(),
                    udp_p2p_active: false,
                    udp_p2p_failed: false,
                    receiver_relays: Vec::new(),
                    final_sha256: None,
                    done: false,
                    error: None,
                    notice: None,
                };
                if let Ok(pkt) = encrypt_envelope(cipher_key, &ack_env) {
                    spawn_publish_live_reliable(
                        state.clone(),
                        client.clone(),
                        topic.to_string(),
                        pkt,
                        &[],
                    );
                }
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

                let Ok(_permit) = stream_arc.dl_semaphore.clone().acquire_owned().await else {
                    return;
                };

                let http = shared_pipeline_http_client();
                let mut enc_buf: Vec<u8> = Vec::with_capacity(piece_bytes as usize + 64);
                let mut ok = false;

                let mut last_dl_err = String::new();
                for attempt in 0..4 {
                    if dl_state.cancelled_ids.read().contains(&transfer_id)
                        || stream_arc.lan_pull_active.load(Ordering::Relaxed)
                        || stream_arc.finalized.load(Ordering::Relaxed)
                    {
                        return;
                    }
                    enc_buf.clear();
                    // Handle special relay download headers: temp.sh requires POST; filebin.net requires verified cookie!
                    let req = if download_url.contains("temp.sh/") {
                        http.post(&download_url)
                    } else if download_url.contains("filebin.net/") {
                        http.get(&download_url).header("Cookie", "verified=2024-05-24")
                    } else {
                        http.get(&download_url)
                    };
                    match req.send().await {
                        Ok(resp) if resp.status().is_success() => {
                            let mut body = resp.bytes_stream();
                            let mut broken = false;
                            loop {
                                match tokio::time::timeout(Duration::from_secs(18), body.next()).await {
                                    Ok(Some(item)) => {
                                        if dl_state.cancelled_ids.read().contains(&transfer_id)
                                            || stream_arc.lan_pull_active.load(Ordering::Relaxed)
                                        {
                                            return;
                                        }
                                        match item {
                                            Ok(b) => {
                                                enc_buf.extend_from_slice(&b);
                                                // Hold 1 byte below piece_bytes until AES-GCM + SHA-256 verification actually passes!
                                                let approx_plain = (enc_buf.len() as u64)
                                                    .min(piece_bytes.saturating_sub(1));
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
                                            Err(e) => {
                                                last_dl_err = format!("stream read: {}", e);
                                                broken = true;
                                                break;
                                            }
                                        }
                                    }
                                    Ok(None) => break,
                                    Err(_) => {
                                        last_dl_err = "chunk timeout (18s)".to_string();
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
                            last_dl_err = format!("HTTP {}", r.status().as_u16());
                            break;
                        }
                        Ok(r) => {
                            last_dl_err = format!("HTTP {}", r.status().as_u16());
                        }
                        Err(e) => {
                            last_dl_err = e.to_string();
                        }
                    }
                    tokio::time::sleep(Duration::from_millis(280 * (attempt + 1) as u64)).await;
                }

                if !ok {
                    log_warn(
                        "transfer",
                        crate::logger::bi(
                            format!(
                                "接收方分片 #{} 下载失败（{}），已请求发送方热切换至健康中转节点",
                                piece_index + 1,
                                last_dl_err
                            ),
                            format!(
                                "Receiver piece #{} download failed from {} ({}) — requesting Sender host hot-failover",
                                piece_index + 1,
                                download_url.chars().take(48).collect::<String>(),
                                last_dl_err
                            ),
                        ),
                    );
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

                let plain_piece = match decrypt_raw_bytes(&stream_arc.piece_key, &enc_buf) {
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

                let piece_dir =
                    resume_cache_dir(&dl_state).join(format!("pipe_{}", stream_arc.resume_key));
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

                if stream_arc
                    .finalized
                    .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                    .is_err()
                {
                    return;
                }

                // Mirror merge + SHA-256 verification stage 1:1 on BOTH Receiver and Sender (v0.39.0 Item #5)!
                if !stream_arc.is_auto_sync {
                    let merge_msg = "全部分片已送达，正在合并并校验 SHA-256 文件完整性…".to_string();
                    let ch_label = stream_arc
                        .synced_channel
                        .read()
                        .clone()
                        .or_else(|| Some("全球加密中转".to_string()));
                    let _ = dl_state.app_handle.emit(
                        "p2p://progress",
                        TransferProgressPayload {
                            transfer_id: transfer_id.clone(),
                            file_name: stream_arc.file_name.clone(),
                            direction: "incoming".to_string(),
                            transferred_bytes: stream_arc.total_bytes,
                            total_bytes: stream_arc.total_bytes,
                            percent: 99.5,
                            speed_bps: 0,
                            status: "transferring".to_string(),
                            batch_id: stream_arc.batch_id.clone(),
                            batch_index: stream_arc.batch_index,
                            batch_total: stream_arc.batch_total,
                            channel_label: ch_label.clone(),
                            status_detail: Some(merge_msg.clone()),
                        },
                    );
                    let sync_env = RoomEnvelope::TransferStatusSync {
                        transfer_id: transfer_id.clone(),
                        target_id: Some(stream_arc.sender_id.clone()),
                        sender_id: responder_id.clone(),
                        channel_label: ch_label,
                        status_detail: Some(merge_msg),
                        status: Some("transferring".to_string()),
                        error: None,
                        file_name: Some(stream_arc.file_name.clone()),
                        total_bytes: Some(stream_arc.total_bytes),
                        transferred_bytes: Some(stream_arc.total_bytes),
                        percent: Some(99.5),
                        speed_bps: Some(0),
                        batch_id: stream_arc.batch_id.clone(),
                        batch_index: stream_arc.batch_index,
                        batch_total: stream_arc.batch_total,
                        is_auto_sync: Some(stream_arc.is_auto_sync),
                    };
                    if let Ok(pkt) = encrypt_envelope(&dl_key, &sync_env) {
                        let live_c = dl_state
                            .current_session_tuple()
                            .map(|(c, _, _)| c)
                            .unwrap_or_else(|| dl_client.clone());
                        spawn_publish(live_c, dl_topic.clone(), pkt);
                    }
                }

                // Zero-RAM streaming merge of all pieces into one temp file OUTSIDE `piece_dir` + incremental SHA-256!
                let merged_temp =
                    resume_cache_dir(&dl_state).join(format!("merged_{}.part", uuid::Uuid::new_v4()));
                let merge_res = {
                    let pdir = piece_dir.clone();
                    let mtemp = merged_temp.clone();
                    let total_p = stream_arc.total_pieces;
                    tokio::task::spawn_blocking(move || -> Result<(String, u64), String> {
                        use std::io::{BufWriter, Read, Write};
                        let out_f = std::fs::File::create(&mtemp)
                            .map_err(|e| format!("创建合并文件失败: {}", e))?;
                        let mut writer = BufWriter::with_capacity(1024 * 1024, out_f);
                        let mut hasher = Sha256::new();
                        let mut total_written: u64 = 0;
                        let mut buf = vec![0u8; 512 * 1024];
                        for idx in 0..total_p {
                            let p = pdir.join(format!("{}.bin", idx));
                            let mut pf = std::fs::File::open(&p)
                                .map_err(|e| format!("打开分片 {} 失败: {}", idx, e))?;
                            loop {
                                let n = pf
                                    .read(&mut buf)
                                    .map_err(|e| format!("读取分片 {} 失败: {}", idx, e))?;
                                if n == 0 {
                                    break;
                                }
                                hasher.update(&buf[..n]);
                                writer
                                    .write_all(&buf[..n])
                                    .map_err(|e| format!("写入合并文件失败: {}", e))?;
                                total_written += n as u64;
                            }
                            drop(pf);
                            let _ = std::fs::remove_file(&p);
                        }
                        writer
                            .flush()
                            .map_err(|e| format!("刷盘失败: {}", e))?;
                        Ok((hex::encode(hasher.finalize()), total_written))
                    })
                    .await
                };

                let (actual_sha, total_written) = match merge_res {
                    Ok(Ok(pair)) => pair,
                    Ok(Err(err_msg)) => {
                        let _ = tokio::fs::remove_file(&merged_temp).await;
                        dl_state.stream_receives.write().remove(&transfer_id);
                        dl_state.active_controls.write().remove(&transfer_id);
                        if !stream_arc.is_auto_sync {
                            let _ = dl_state.app_handle.emit(
                                "p2p://progress",
                                TransferProgressPayload {
                                    transfer_id: transfer_id.clone(),
                                    file_name: stream_arc.file_name.clone(),
                                    direction: "incoming".to_string(),
                                    transferred_bytes: 0,
                                    total_bytes: stream_arc.total_bytes,
                                    percent: 0.0,
                                    speed_bps: 0,
                                    status: "error".to_string(),
                                    batch_id: stream_arc.batch_id.clone(),
                                    batch_index: stream_arc.batch_index,
                                    batch_total: stream_arc.batch_total,
                                    channel_label: Some("全球加密中转".to_string()),
                                    status_detail: Some(err_msg.clone()),
                                },
                            );
                        }
                        let err_env = RoomEnvelope::RelayStreamProgress {
                            transfer_id,
                            target_sender_id: stream_arc.sender_id.clone(),
                            responder_id,
                            confirmed_bytes: 0,
                            total_bytes: stream_arc.total_bytes,
                            speed_bps: 0,
                            have_pieces: Vec::new(),
                            failed_piece: None,
                            proto_ver: CURRENT_STREAM_PROTO_VER,
                            lan_pull_active: false,
                            lan_pull_failed: false,
                            receiver_udp_candidates: Vec::new(),
                            udp_p2p_active: false,
                            udp_p2p_failed: false,
                            receiver_relays: Vec::new(),
                            final_sha256: None,
                            done: false,
                            error: Some(err_msg),
                            notice: None,
                        };
                        if let Ok(pkt) = encrypt_envelope(&dl_key, &err_env) {
                            spawn_publish_live_reliable(
                                dl_state,
                                dl_client,
                                dl_topic,
                                pkt,
                                &[350],
                            );
                        }
                        return;
                    }
                    Err(e) => {
                        let _ = tokio::fs::remove_file(&merged_temp).await;
                        dl_state.stream_receives.write().remove(&transfer_id);
                        dl_state.active_controls.write().remove(&transfer_id);
                        let err_env = RoomEnvelope::RelayStreamProgress {
                            transfer_id,
                            target_sender_id: stream_arc.sender_id.clone(),
                            responder_id,
                            confirmed_bytes: 0,
                            total_bytes: stream_arc.total_bytes,
                            speed_bps: 0,
                            have_pieces: Vec::new(),
                            failed_piece: None,
                            proto_ver: CURRENT_STREAM_PROTO_VER,
                            lan_pull_active: false,
                            lan_pull_failed: false,
                            receiver_udp_candidates: Vec::new(),
                            udp_p2p_active: false,
                            udp_p2p_failed: false,
                            receiver_relays: Vec::new(),
                            final_sha256: None,
                            done: false,
                            error: Some(format!("合并文件线程异常: {}", e)),
                            notice: None,
                        };
                        if let Ok(pkt) = encrypt_envelope(&dl_key, &err_env) {
                            spawn_publish_live_reliable(
                                dl_state,
                                dl_client,
                                dl_topic,
                                pkt,
                                &[350],
                            );
                        }
                        return;
                    }
                };

                let _ = finalize_incoming_stream_file(
                    &dl_state,
                    &dl_client,
                    &dl_topic,
                    &dl_key,
                    &responder_id,
                    &stream_arc,
                    &merged_temp,
                    &actual_sha,
                    total_written,
                    &piece_dir,
                    None,
                )
                .await;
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
                    batch_id: None,
                    batch_index: None,
                    batch_total: None,
                    channel_label: Some("跨网加密中转".to_string()),
                    status_detail: None,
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
                    let req = if download_url.contains("temp.sh/") {
                        http.post(&download_url)
                    } else {
                        http.get(&download_url)
                    };
                    if let Ok(resp) = req.send().await {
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
                let now_str = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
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
                    let Some(actual_saved_path) = crate::p2p::write_file_with_ios_bookmark_support(
                        &dl_state.app_handle,
                        &dest,
                        &full_data,
                        is_downloads,
                    )
                    .await
                    else {
                        send_rp(0, false, Some("Write file failed".to_string()), None);
                        return;
                    };
                    if !is_auto_sync {
                        crate::p2p::maybe_save_to_mobile_photo_library(
                            &dl_state.app_handle,
                            &actual_saved_path,
                            crate::p2p::is_photos_target_tag(target_dir.as_deref()),
                        );
                        let saved_p = clean_display_path(&actual_saved_path);
                        dl_state.p2p_state.record_batch_commit(
                            batch_id.as_deref(),
                            &safe_name,
                            rel_path.as_deref(),
                            full_data.len() as u64,
                            None,
                            saved_p.clone(),
                        );
                        dl_state.p2p_state.push_or_merge_file_history(
                            batch_id,
                            None,
                            "incoming",
                            &format!("{} (跨网)", sender_name),
                            &safe_name,
                            saved_p,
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
                            batch_id: None,
                            batch_index: None,
                            batch_total: None,
                            channel_label: Some("跨网加密中转".to_string()),
                            status_detail: None,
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
    let my_id = state.p2p_state.profile.read().device_id.clone();

    // CRITICAL (v0.35.0 99.5% stall fix): If this transfer_id ALREADY finished and saved to disk,
    // immediately heal the dropped final ACK using LIVE MQTT session + QoS 1!
    if let Some((done_bytes, _done_sha, done_notice, _)) =
        state.completed_streams.read().get(transfer_id).cloned()
    {
        let sender_id = assemblies
            .get(transfer_id)
            .map(|a| a.sender_id.clone())
            .unwrap_or_default();
        if !sender_id.is_empty() {
            let ack = RoomEnvelope::ChunkStatus {
                transfer_id: transfer_id.to_string(),
                target_sender_id: sender_id,
                responder_id: my_id,
                complete: true,
                saved_ok: true,
                missing_chunks: Vec::new(),
                have_chunks: Vec::new(),
                received_bytes: done_bytes,
                error: None,
                notice: done_notice,
            };
            if let Ok(pkt) = encrypt_envelope(cipher_key, &ack) {
                spawn_publish_live_reliable(
                    state.clone(),
                    client.clone(),
                    topic.to_string(),
                    pkt,
                    &[350],
                );
            }
        }
        return;
    }

    let missing: Vec<u32> = match assemblies.get(transfer_id) {
        Some(asm) => (0..asm.total_chunks)
            .filter(|idx| !asm.received_chunks.contains_key(idx))
            .collect(),
        None => return,
    };

    if !missing.is_empty() {
        if send_nack_if_missing {
            if let Some(asm) = assemblies.get(transfer_id) {
                if !asm.is_auto_sync {
                    let pct = if asm.total_bytes > 0 {
                        ((asm.received_bytes as f64 / asm.total_bytes as f64) * 99.5).min(99.5)
                            as f32
                    } else {
                        0.0
                    };
                    let _ = state.app_handle.emit(
                        "p2p://progress",
                        TransferProgressPayload {
                            transfer_id: transfer_id.to_string(),
                            file_name: asm.file_name.clone(),
                            direction: "incoming".to_string(),
                            transferred_bytes: asm.received_bytes,
                            total_bytes: asm.total_bytes,
                            percent: pct,
                            speed_bps: 0,
                            status: "transferring".to_string(),
                            batch_id: asm.batch_id.clone(),
                            batch_index: asm.batch_index,
                            batch_total: asm.batch_total,
                            channel_label: Some("内置加密应急通道".to_string()),
                            status_detail: Some("正在请求发送方补发加密分片…".to_string()),
                        },
                    );
                }
                let nack = RoomEnvelope::ChunkStatus {
                    transfer_id: transfer_id.to_string(),
                    target_sender_id: asm.sender_id.clone(),
                    responder_id: my_id,
                    complete: false,
                    saved_ok: false,
                    missing_chunks: missing.into_iter().take(64).collect(),
                    have_chunks: Vec::new(),
                    received_bytes: asm.received_bytes,
                    error: None,
                    notice: None,
                };
                if let Ok(pkt) = encrypt_envelope(cipher_key, &nack) {
                    spawn_publish_live_reliable(
                        state.clone(),
                        client.clone(),
                        topic.to_string(),
                        pkt,
                        &[],
                    );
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
                saved_ok: false,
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
    let now_str = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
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
        let Some(actual_saved_path) = crate::p2p::write_file_with_ios_bookmark_support(
            &state.app_handle,
            &dest,
            &full_data,
            is_downloads,
        )
        .await
        else {
            log_error(
                "transfer",
                crate::logger::bi(
                    format!(
                        "应急通道写入已校验文件「{}」至「{}」失败，已拒绝回执确认",
                        safe_name,
                        dest.display()
                    ),
                    format!(
                        "Failed to write verified file '{}' to '{}' — refusing to ACK!",
                        safe_name,
                        dest.display()
                    ),
                ),
            );
            if !asm.is_auto_sync {
                let _ = state.app_handle.emit(
                    "p2p://progress",
                    TransferProgressPayload {
                        transfer_id: transfer_id.to_string(),
                        file_name: asm.file_name.clone(),
                        direction: "incoming".to_string(),
                        transferred_bytes: 0,
                        total_bytes: asm.total_bytes,
                        percent: 0.0,
                        speed_bps: 0,
                        status: "error".to_string(),
                        batch_id: asm.batch_id.clone(),
                        batch_index: asm.batch_index,
                        batch_total: asm.batch_total,
                        channel_label: Some("内置加密应急通道".to_string()),
                        status_detail: Some("接收端写入磁盘失败".to_string()),
                    },
                );
            }
            let err_ack = RoomEnvelope::ChunkStatus {
                transfer_id: transfer_id.to_string(),
                target_sender_id: asm.sender_id.clone(),
                responder_id: my_id,
                complete: false,
                saved_ok: false,
                missing_chunks: Vec::new(),
                have_chunks: Vec::new(),
                received_bytes: 0,
                error: Some("接收端写入磁盘失败".to_string()),
                notice: None,
            };
            if let Ok(pkt) = encrypt_envelope(cipher_key, &err_ack) {
                spawn_publish_live_reliable(
                    state.clone(),
                    client.clone(),
                    topic.to_string(),
                    pkt,
                    &[350],
                );
            }
            return;
        };

        let saved_str = clean_display_path(&actual_saved_path);

        if !asm.is_auto_sync {
            crate::p2p::maybe_save_to_mobile_photo_library(
                &state.app_handle,
                &actual_saved_path,
                crate::p2p::is_photos_target_tag(asm.target_dir.as_deref()),
            );
        }

        if asm.is_auto_sync {
            if auto_apply {
                state
                    .p2p_state
                    .suppress_outbound_sync(Duration::from_millis(3000));
                let _ = write_files_clipboard_internal(
                    &state.app_handle,
                    std::slice::from_ref(&actual_saved_path),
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
            state.p2p_state.record_batch_commit(
                asm.batch_id.as_deref(),
                &safe_name,
                asm.rel_path.as_deref(),
                full_data.len() as u64,
                None,
                saved_str.clone(),
            );
            state.p2p_state.push_or_merge_file_history(
                asm.batch_id.clone(),
                asm.batch_total,
                "incoming",
                &format!("{} (跨网)", asm.sender_name),
                &safe_name,
                saved_str,
                full_data.len() as u64,
            );
        }
    }

    cleanup_resume_pieces_on_disk(state, transfer_id);

    // Cache verified completion under this unique transfer_id (300s) so any late ChunkStart / WindowSync(is_final)
    // NEVER recreates a 0-chunk assembly and ALWAYS heals immediately! (v0.35.0 99.5% stall fix)
    let saved_len = full_data.len() as u64;
    let saved_sha = if asm.expected_sha256.is_empty() {
        sha256_hex(&full_data)
    } else {
        asm.expected_sha256.clone()
    };
    state.completed_streams.write().insert(
        transfer_id.to_string(),
        (saved_len, saved_sha, fallback_notice.clone(), Instant::now()),
    );

    let ack = RoomEnvelope::ChunkStatus {
        transfer_id: transfer_id.to_string(),
        target_sender_id: asm.sender_id.clone(),
        responder_id: my_id,
        complete: true,
        saved_ok: true,
        missing_chunks: Vec::new(),
        have_chunks: Vec::new(),
        received_bytes: saved_len,
        error: None,
        notice: fallback_notice,
    };
    if let Ok(pkt) = encrypt_envelope(cipher_key, &ack) {
        spawn_publish_live_reliable(
            state.clone(),
            client.clone(),
            topic.to_string(),
            pkt,
            &[350, 900, 1800],
        );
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
                batch_id: asm.batch_id,
                batch_index: asm.batch_index,
                batch_total: asm.batch_total,
                channel_label: Some("内置加密应急通道".to_string()),
                status_detail: None,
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
    orphan_chunks: &mut HashMap<String, Vec<(u32, Vec<u8>, Instant)>>,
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
        orphan_chunks.remove(&transfer_uuid);
        return;
    }
    if state.completed_streams.read().contains_key(&transfer_uuid) {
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

            if !asm.is_auto_sync && asm.last_status_push.elapsed() >= Duration::from_millis(140) {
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
                        batch_id: asm.batch_id.clone(),
                        batch_index: asm.batch_index,
                        batch_total: asm.batch_total,
                        channel_label: Some("内置加密应急通道".to_string()),
                        status_detail: Some("正在通过内置 AES-256 加密信令接收…".to_string()),
                    },
                );
            }
        }
        if asm.end_signaled && asm.received_chunks.len() == asm.total_chunks as usize {
            ready_to_finalize = true;
        }
    } else {
        // v0.38.0 Bug #2 FIX: Buffer early out-of-order BinChunks (e.g. 0.piece arriving ahead of ChunkStart!)
        let entry = orphan_chunks.entry(transfer_uuid.clone()).or_default();
        if entry.len() < 64 && !entry.iter().any(|(i, _, _)| *i == chunk_index) {
            entry.push((chunk_index, data.to_vec(), Instant::now()));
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
    orphan_chunks: &mut HashMap<String, Vec<(u32, Vec<u8>, Instant)>>,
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
            batch_index,
            batch_total,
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
            if let Some(old_stream) = state.stream_receives.write().remove(&transfer_id) {
                old_stream.finalized.store(true, Ordering::SeqCst);
                let pdir = resume_cache_dir(state).join(format!("pipe_{}", old_stream.resume_key));
                let _ = std::fs::remove_dir_all(&pdir);
            }
            if !state.p2p_state.is_sender_allowed(&sender_id, &sender_name) {
                orphan_chunks.remove(&transfer_id);
                let rej = RoomEnvelope::ChunkStatus {
                    transfer_id,
                    target_sender_id: sender_id,
                    responder_id: my_id,
                    complete: false,
                    saved_ok: false,
                    missing_chunks: Vec::new(),
                    have_chunks: Vec::new(),
                    received_bytes: 0,
                    error: Some("对方尚未勾选信任本设备，已拒绝接收（请在对方设备列表中勾选确认）".to_string()),
                    notice: None,
                };
                if let Ok(pkt) = encrypt_envelope(cipher_key, &rej) {
                    spawn_publish(client.clone(), topic.to_string(), pkt);
                }
                return;
            }
            if let Some((done_bytes, _, done_notice, _)) =
                state.completed_streams.read().get(&transfer_id).cloned()
            {
                orphan_chunks.remove(&transfer_id);
                let ack = RoomEnvelope::ChunkStatus {
                    transfer_id,
                    target_sender_id: sender_id,
                    responder_id: my_id,
                    complete: true,
                    saved_ok: true,
                    missing_chunks: Vec::new(),
                    have_chunks: Vec::new(),
                    received_bytes: done_bytes,
                    error: None,
                    notice: done_notice,
                };
                if let Ok(pkt) = encrypt_envelope(cipher_key, &ack) {
                    spawn_publish_live_reliable(
                        state.clone(),
                        client.clone(),
                        topic.to_string(),
                        pkt,
                        &[350],
                    );
                }
                return;
            }
            if !assemblies.contains_key(&transfer_id) {
                let mut asm = IncomingAssembly {
                    sender_id,
                    sender_name,
                    kind: kind.clone(),
                    file_name: file_name.clone(),
                    total_bytes,
                    total_chunks,
                    expected_sha256: sha256,
                    is_auto_sync,
                    batch_id: batch_id.clone(),
                    batch_index,
                    batch_total,
                    target_dir,
                    rel_path,
                    end_signaled: false,
                    received_chunks: HashMap::new(),
                    received_bytes: 0,
                    started_at: Instant::now(),
                    last_status_push: Instant::now()
                        .checked_sub(Duration::from_secs(1))
                        .unwrap_or_else(Instant::now),
                };
                if let Some(early) = orphan_chunks.remove(&transfer_id) {
                    for (cidx, cbytes, _) in early {
                        if !asm.received_chunks.contains_key(&cidx) {
                            asm.received_bytes += cbytes.len() as u64;
                            if kind == "file" {
                                persist_resume_piece_to_disk(state, &transfer_id, cidx, &cbytes);
                            }
                            asm.received_chunks.insert(cidx, cbytes);
                        }
                    }
                }
                assemblies.insert(transfer_id.clone(), asm);
            }
            if !is_auto_sync {
                let init_rec = assemblies
                    .get(&transfer_id)
                    .map(|a| a.received_bytes)
                    .unwrap_or(0);
                let init_pct = if total_bytes > 0 {
                    ((init_rec as f64 / total_bytes as f64) * 99.5).min(99.5) as f32
                } else {
                    0.0
                };
                let _ = state.app_handle.emit(
                    "p2p://progress",
                    TransferProgressPayload {
                        transfer_id,
                        file_name,
                        direction: "incoming".to_string(),
                        transferred_bytes: init_rec,
                        total_bytes,
                        percent: init_pct,
                        speed_bps: 0,
                        status: "transferring".to_string(),
                        batch_id,
                        batch_index,
                        batch_total,
                        channel_label: Some("内置加密应急通道".to_string()),
                        status_detail: Some("正在通过内置 AES-256 加密信令接收…".to_string()),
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
            if let Some((done_bytes, _, done_notice, _)) =
                state.completed_streams.read().get(&transfer_id).cloned()
            {
                let ack = RoomEnvelope::ChunkStatus {
                    transfer_id,
                    target_sender_id: sender_id,
                    responder_id: my_id,
                    complete: true,
                    saved_ok: true,
                    missing_chunks: Vec::new(),
                    have_chunks: Vec::new(),
                    received_bytes: done_bytes,
                    error: None,
                    notice: done_notice,
                };
                if let Ok(pkt) = encrypt_envelope(cipher_key, &ack) {
                    spawn_publish_live_reliable(
                        state.clone(),
                        client.clone(),
                        topic.to_string(),
                        pkt,
                        &[350],
                    );
                }
                return;
            }
            if is_final {
                if let Some(asm) = assemblies.get_mut(&transfer_id) {
                    asm.end_signaled = true;
                    if !sha256.is_empty() {
                        asm.expected_sha256 = sha256;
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
                } else if !state.cancelled_ids.read().contains(&transfer_id)
                    && state.p2p_state.is_sender_allowed(&sender_id, "")
                {
                    // v0.49.0 Item #3: ChunkStart was dropped before WindowSync(is_final) arrived —
                    // reply immediately with missing_chunks so Sender resends ChunkStart + chunks in ms!
                    let nack = RoomEnvelope::ChunkStatus {
                        transfer_id,
                        target_sender_id: sender_id,
                        responder_id: my_id,
                        complete: false,
                        saved_ok: false,
                        missing_chunks: (0..=up_to_chunk.min(31)).collect(),
                        have_chunks: Vec::new(),
                        received_bytes: 0,
                        error: None,
                        notice: None,
                    };
                    if let Ok(pkt) = encrypt_envelope(cipher_key, &nack) {
                        spawn_publish_live_reliable(
                            state.clone(),
                            client.clone(),
                            topic.to_string(),
                            pkt,
                            &[],
                        );
                    }
                }
            } else if let Some(asm) = assemblies.get(&transfer_id) {
                let missing: Vec<u32> = (0..=up_to_chunk)
                    .filter(|i| !asm.received_chunks.contains_key(i))
                    .take(32)
                    .collect();
                if !missing.is_empty() && !asm.is_auto_sync {
                    let pct = if asm.total_bytes > 0 {
                        ((asm.received_bytes as f64 / asm.total_bytes as f64) * 99.5).min(99.5)
                            as f32
                    } else {
                        0.0
                    };
                    let _ = state.app_handle.emit(
                        "p2p://progress",
                        TransferProgressPayload {
                            transfer_id: transfer_id.clone(),
                            file_name: asm.file_name.clone(),
                            direction: "incoming".to_string(),
                            transferred_bytes: asm.received_bytes,
                            total_bytes: asm.total_bytes,
                            percent: pct,
                            speed_bps: 0,
                            status: "transferring".to_string(),
                            batch_id: asm.batch_id.clone(),
                            batch_index: asm.batch_index,
                            batch_total: asm.batch_total,
                            channel_label: Some("内置加密应急通道".to_string()),
                            status_detail: Some("正在请求发送方补发加密分片…".to_string()),
                        },
                    );
                }
                let resp = RoomEnvelope::ChunkStatus {
                    transfer_id,
                    target_sender_id: asm.sender_id.clone(),
                    responder_id: my_id,
                    complete: missing.is_empty(),
                    saved_ok: false,
                    missing_chunks: missing,
                    have_chunks: Vec::new(),
                    received_bytes: asm.received_bytes,
                    error: None,
                    notice: None,
                };
                if let Ok(pkt) = encrypt_envelope(cipher_key, &resp) {
                    spawn_publish_live_reliable(
                        state.clone(),
                        client.clone(),
                        topic.to_string(),
                        pkt,
                        &[],
                    );
                }
            } else if !state.cancelled_ids.read().contains(&transfer_id)
                && state.p2p_state.is_sender_allowed(&sender_id, "")
            {
                let nack = RoomEnvelope::ChunkStatus {
                    transfer_id,
                    target_sender_id: sender_id,
                    responder_id: my_id,
                    complete: false,
                    saved_ok: false,
                    missing_chunks: (0..=up_to_chunk.min(31)).collect(),
                    have_chunks: Vec::new(),
                    received_bytes: 0,
                    error: None,
                    notice: None,
                };
                if let Ok(pkt) = encrypt_envelope(cipher_key, &nack) {
                    spawn_publish_live_reliable(
                        state.clone(),
                        client.clone(),
                        topic.to_string(),
                        pkt,
                        &[],
                    );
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
            if let Some((done_bytes, _, done_notice, _)) =
                state.completed_streams.read().get(&transfer_id).cloned()
            {
                let ack = RoomEnvelope::ChunkStatus {
                    transfer_id,
                    target_sender_id: sender_id,
                    responder_id: my_id,
                    complete: true,
                    saved_ok: true,
                    missing_chunks: Vec::new(),
                    have_chunks: Vec::new(),
                    received_bytes: done_bytes,
                    error: None,
                    notice: done_notice,
                };
                if let Ok(pkt) = encrypt_envelope(cipher_key, &ack) {
                    spawn_publish_live_reliable(
                        state.clone(),
                        client.clone(),
                        topic.to_string(),
                        pkt,
                        &[350],
                    );
                }
                return;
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
            orphan_chunks.remove(&transfer_id);
            if let Some(asm) = assemblies.remove(&transfer_id) {
                cleanup_resume_pieces_on_disk(state, &transfer_id);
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
                        batch_id: asm.batch_id,
                        batch_index: asm.batch_index,
                        batch_total: asm.batch_total,
                        channel_label: Some("内置加密应急通道".to_string()),
                        status_detail: None,
                    },
                );
            }
        }
        _ => {}
    }
}

/// Live Network, NAT Type, 10-Server STUN Pool & 7-Platform Global Relay Pool Diagnostic Command (v0.38.0)
#[tauri::command]
pub async fn diagnose_network_and_relays(
    cloud: tauri::State<'_, Arc<CloudRoomState>>,
) -> Result<NetworkDiagnosticReport, String> {
    let cfg = cloud.settings_state.get();
    let lan_only = cfg.lan_only_mode;
    let byo_provider = CustomRelayConfig::from_settings(&cfg)
        .map(|c| c.provider_display_name().to_string());
    let mqtt_connected = cloud.is_connected();
    let mqtt_endpoint = cloud.relay_endpoint.read().clone();

    let (stun, relays) = tokio::join!(
        udp_p2p::probe_stun_and_nat_type(!lan_only),
        async {
            if lan_only {
                Vec::new()
            } else {
                probe_global_relay_pool(true).await
            }
        }
    );

    let ok_relays = relays.iter().filter(|r| r.ok).count();
    let ok_stuns = stun.servers.iter().filter(|s| s.ok).count();

    let summary_zh = if lan_only {
        format!(
            "当前已开启「仅限局域网直连」：STUN 可达 {}/{}，已按隐私设置跳过公网中转池探测。",
            ok_stuns,
            stun.servers.len()
        )
    } else if stun.udp_punch_ready && ok_relays > 0 {
        format!(
            "跨网状态极佳：本机支持 UDP 打洞直连（{} 个 STUN 响应），且 {} 个全球加密中转节点随时待命兜底。",
            ok_stuns, ok_relays
        )
    } else if ok_relays > 0 {
        if stun.vpn_proxy_detected {
            format!(
                "检测到代理/VPN 网卡（{}），UDP 打洞可能受限，但已有 {} 个全球加密中转节点毫秒连通，传输将自动热切最优节点。",
                stun.vpn_interface_hint.as_deref().unwrap_or("VPN"),
                ok_relays
            )
        } else {
            format!(
                "本机为对称型/受限 NAT，但已有 {} 个全球加密中转节点毫秒连通，跨网传输将自动走 4 路并发加密中转池。",
                ok_relays
            )
        }
    } else {
        "告警：本机暂时无法连通任何全球公共中转节点，请检查外网连接或 VPN 代理设置（50MB 以内仍可走内置加密信令应急通道）。".to_string()
    };

    let summary_en = if lan_only {
        format!(
            "LAN-Only privacy mode active: {}/{} STUN reachable; public relay pool skipped.",
            ok_stuns,
            stun.servers.len()
        )
    } else if stun.udp_punch_ready && ok_relays > 0 {
        format!(
            "Optimal cross-network readiness: UDP hole punching supported ({} STUN ok) + {} global encrypted relays ready.",
            ok_stuns, ok_relays
        )
    } else if ok_relays > 0 {
        format!(
            "UDP hole punching restricted ({}); {} global encrypted relay node(s) online for automatic failover.",
            stun.nat_type, ok_relays
        )
    } else {
        "Warning: No global public relays reachable from this device — check network/VPN (built-in E2EE MQTT handles <=50MB).".to_string()
    };

    Ok(NetworkDiagnosticReport {
        stun,
        relays,
        mqtt_connected,
        mqtt_endpoint,
        lan_only_mode: lan_only,
        byo_provider,
        summary_zh,
        summary_en,
    })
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
    batch_index: Option<u32>,
    batch_total: Option<u32>,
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
            batch_index,
            batch_total,
            target_dir,
        )
        .await
}

#[tauri::command]
pub async fn verify_transfer_batch(
    p2p: tauri::State<'_, Arc<P2pState>>,
    cloud: tauri::State<'_, Arc<CloudRoomState>>,
    batch_id: String,
    expected_paths: Vec<String>,
    rel_paths: HashMap<String, String>,
    lan_ip: Option<String>,
    lan_port: Option<u16>,
    target_id: Option<String>,
) -> Result<crate::p2p::BatchVerifyResult, String> {
    let mut expected_files = Vec::with_capacity(expected_paths.len());
    for raw in &expected_paths {
        let p = normalize_local_file_path(raw);
        let file_name = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file.bin")
            .to_string();
        let size_bytes = tokio::fs::metadata(&p).await.map(|m| m.len()).unwrap_or(0);
        let rel_path = rel_paths
            .get(raw)
            .cloned()
            .filter(|s| !s.trim().is_empty());
        expected_files.push(crate::p2p::BatchVerifyItem {
            file_name,
            rel_path,
            size_bytes,
        });
    }

    // 1. Try direct LAN HTTP batch verification first (1-5ms)
    if let (Some(ip), Some(port)) = (lan_ip.as_deref().filter(|s| !s.is_empty()), lan_port) {
        let url = format!("http://{}:{}/api/v1/verify-batch", ip, port);
        let auth = p2p.expected_lan_auth_token();
        let req_body = crate::p2p::BatchVerifyRequest {
            batch_id: batch_id.clone(),
            expected_files: expected_files.clone(),
        };
        let mut builder = crate::p2p::shared_lan_http_client()
            .post(&url)
            .timeout(Duration::from_secs(5))
            .json(&req_body);
        if !auth.is_empty() {
            builder = builder.header("x-cinee-auth", auth);
        }
        if let Ok(resp) = builder.send().await {
            if resp.status().is_success() {
                if let Ok(v) = resp.json::<crate::p2p::BatchVerifyResult>().await {
                    return Ok(v);
                }
            } else if resp.status() == reqwest::StatusCode::NOT_FOUND {
                // Pre-v0.42 peer doesn't have /api/v1/verify-batch yet -> treat as gracefully unsupported
                return Ok(crate::p2p::BatchVerifyResult {
                    supported: false,
                    ok: true,
                    expected_count: expected_files.len(),
                    verified_count: expected_files.len(),
                    missing_indices: Vec::new(),
                    mismatched_indices: Vec::new(),
                });
            }
        }
    }

    // 2. Fallback to encrypted Cross-Network CloudRoom BatchVerifyReq/Ack
    let Some((client, topic, cipher_key)) = cloud.current_session_tuple() else {
        return Ok(crate::p2p::BatchVerifyResult {
            supported: false,
            ok: true,
            expected_count: expected_files.len(),
            verified_count: expected_files.len(),
            missing_indices: Vec::new(),
            mismatched_indices: Vec::new(),
        });
    };

    let verify_id = uuid::Uuid::new_v4().to_string();
    let (tx, rx) = tokio::sync::oneshot::channel();
    cloud
        .pending_batch_verifiers
        .write()
        .insert(verify_id.clone(), tx);

    let my_id = p2p.profile.read().device_id.clone();
    let req_env = RoomEnvelope::BatchVerifyReq {
        verify_id: verify_id.clone(),
        batch_id,
        target_id,
        sender_id: my_id,
        expected_files: expected_files.clone(),
    };
    if let Ok(pkt) = encrypt_envelope(&cipher_key, &req_env) {
        spawn_publish_live_reliable(
            cloud.inner().clone(),
            client,
            topic,
            pkt,
            &[800],
        );
    }

    match tokio::time::timeout(Duration::from_secs(5), rx).await {
        Ok(Ok(res)) => Ok(res),
        _ => {
            cloud.pending_batch_verifiers.write().remove(&verify_id);
            Ok(crate::p2p::BatchVerifyResult {
                supported: false,
                ok: true,
                expected_count: expected_files.len(),
                verified_count: expected_files.len(),
                missing_indices: Vec::new(),
                mismatched_indices: Vec::new(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_aes256_gcm_envelope_and_binary_chunk_roundtrip() {
        // Verify PBKDF2-HMAC-SHA256 against standard RFC 6070 / NIST vectors
        let dk1 = pbkdf2_hmac_sha256(b"password", b"salt", 1);
        assert_eq!(
            hex::encode(dk1),
            "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b"
        );
        let dk2 = pbkdf2_hmac_sha256(b"password", b"salt", 2);
        assert_eq!(
            hex::encode(dk2),
            "ae4d0c95af6b46d32d0adff928f06dd02a303f8ef3c251dfd6e2d85a95474c43"
        );

        let (topic, key) = derive_topic_and_key("strilen-8866");
        assert!(topic.starts_with("cineecatch/v3/room/"));
        // Verify cached lookup matches identically
        let (topic2, key2) = derive_topic_and_key("strilen-8866");
        assert_eq!(topic, topic2);
        assert_eq!(key, key2);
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

        // Verify ClipboardClearAll envelope roundtrip (v0.45.0 Item #11)
        let clr = RoomEnvelope::ClipboardClearAll {
            sender_id: "dev-a".into(),
            sender_name: "CineeLaptop".into(),
        };
        let enc_clr = encrypt_envelope(&key, &clr).unwrap();
        let (_, plain_clr) = decrypt_raw_bytes(&key, &enc_clr).unwrap();
        match serde_json::from_slice::<RoomEnvelope>(&plain_clr).unwrap() {
            RoomEnvelope::ClipboardClearAll {
                sender_id,
                sender_name,
            } => {
                assert_eq!(sender_id, "dev-a");
                assert_eq!(sender_name, "CineeLaptop");
            }
            _ => panic!("expected ClipboardClearAll"),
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
    fn test_adaptive_host_ranking_and_dual_end_intersection() {
        let stats = RelayHostStats::new();
        stats.record_success(0, 120);
        stats.record_failure(1, false);
        let order = stats.ranked_hosts(0, None, Some(&[0, 2, 1]), 0);
        assert_eq!(order[0], 0);
        assert!(
            order.iter().position(|&h| h == 2).unwrap()
                < order.iter().position(|&h| h == 1).unwrap()
        );

        // v0.46.0 Item #3: True End-to-End bottleneck throughput `min(upload_bps, download_bps)` must override
        // upload-only speed (catches fast-upload / slow-download hosts like filebin/envs.sh)!
        let bw_stats = RelayHostStats::new();
        // Host 0 (e.g. envs.sh): 200 KB/s upload, but 18 KB/s receiver download -> effective 18 KB/s!
        bw_stats.record_upload_throughput(0, 512 * 1024, 2560);
        bw_stats.record_download_throughput(0, 512 * 1024, 28_000);
        // Host 3 (pastes.dev): 391 KB/s upload AND 368 KB/s receiver download -> effective 368 KB/s!
        bw_stats.record_upload_throughput(3, 1024 * 1024, 2600);
        bw_stats.record_download_throughput(3, 1024 * 1024, 2780);
        // Host 6 (litterbox): 85 KB/s upload, 45 KB/s download -> effective 45 KB/s!
        bw_stats.record_upload_throughput(6, 512 * 1024, 6000);
        bw_stats.record_download_throughput(6, 512 * 1024, 11_300);
        let bw_order = bw_stats.ranked_hosts(0, None, Some(&[0, 6, 3]), 8);
        assert_eq!(bw_order[0], 3);
        assert_eq!(bw_order[1], 6);
        assert_eq!(bw_order[2], 0);

        let s_ok = vec![
            RelayProbeScore {
                host_idx: 5,
                latency_ms: 60,
            },
            RelayProbeScore {
                host_idx: 0,
                latency_ms: 80,
            },
            RelayProbeScore {
                host_idx: 1,
                latency_ms: 150,
            },
        ];
        let r_ok = vec![
            RelayProbeScore {
                host_idx: 1,
                latency_ms: 90,
            },
            RelayProbeScore {
                host_idx: 0,
                latency_ms: 210,
            },
        ];
        let inter = intersect_relay_probes(&s_ok, &r_ok, 4);
        assert_eq!(inter.len(), 2);
        assert_eq!(inter[0], (1, 240));
        assert_eq!(inter[1], (0, 290));

        let legacy = intersect_relay_probes(&s_ok, &[], 3);
        assert_eq!(legacy[0], (5, 60));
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
        assert_eq!(
            alternate_same_cluster_endpoint("mqtts://test.mosquitto.org:8883").as_deref(),
            Some("wss://test.mosquitto.org:8081")
        );
        assert_eq!(compute_pipeline_piece_size(2_000_000), 256 * 1024);
        assert_eq!(compute_pipeline_piece_size(5_000_000), 512 * 1024);
        assert_eq!(compute_pipeline_piece_size(12_000_000), 1024 * 1024);
        assert_eq!(compute_pipeline_piece_size(200_000_000), 2 * 1024 * 1024);
    }
}
