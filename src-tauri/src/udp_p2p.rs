use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Key, Nonce,
};
use rand::RngCore;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    net::UdpSocket,
    sync::{mpsc, watch},
};

use crate::p2p::{list_all_lan_ipv4s, TransferControl};

/// 4-byte protocol magic for CineeCatch UDP P2P packets
const UDP_MAGIC: [u8; 4] = *b"CCUP";

/// Packet types
const PKT_PUNCH_PING: u8 = 0x01;
const PKT_PUNCH_ACK: u8 = 0x02;
const PKT_DATA: u8 = 0x03;
const PKT_SACK: u8 = 0x04;
const PKT_DONE_ACK: u8 = 0x05;
const PKT_CANCEL: u8 = 0x06;
const PKT_FIN: u8 = 0x07;

/// Strictly MTU-safe payload size (1180B data + ~45B framing/GCM tag + 28B IP/UDP = ~1253B < 1280 IPv6/PPPoE/5G MTU)
pub const UDP_CHUNK_SIZE: usize = 1180;
const INITIAL_WINDOW_PKTS: usize = 64;
const MIN_WINDOW_PKTS: usize = 16;
const MAX_WINDOW_PKTS: usize = 320;
const MAX_NACKS_PER_SACK: usize = 64;

/// Fast domestic + global RFC 5389 STUN servers (raced in parallel)
const STUN_SERVERS: &[&str] = &[
    "stun.miwifi.com:3478",
    "stun.qq.com:3478",
    "stun.cloudflare.com:3478",
    "stun.l.google.com:19302",
];

const STUN_MAGIC_COOKIE: u32 = 0x2112_A442;

/// Build a 20-byte RFC 5389 STUN Binding Request
pub fn build_stun_binding_request(tx_id: &[u8; 12]) -> [u8; 20] {
    let mut pkt = [0u8; 20];
    // Type: Binding Request (0x0001), Length: 0x0000
    pkt[0] = 0x00;
    pkt[1] = 0x01;
    pkt[2] = 0x00;
    pkt[3] = 0x00;
    pkt[4..8].copy_from_slice(&STUN_MAGIC_COOKIE.to_be_bytes());
    pkt[8..20].copy_from_slice(tx_id);
    pkt
}

/// Parse RFC 5389 STUN Binding Success Response (0x0101) for XOR-MAPPED-ADDRESS (0x0020) or MAPPED-ADDRESS (0x0001)
pub fn parse_stun_binding_response(buf: &[u8], expected_tx_id: &[u8; 12]) -> Option<SocketAddr> {
    if buf.len() < 20 {
        return None;
    }
    let msg_type = u16::from_be_bytes([buf[0], buf[1]]);
    if msg_type != 0x0101 {
        return None;
    }
    let msg_len = u16::from_be_bytes([buf[2], buf[3]]) as usize;
    if buf.len() < 20 + msg_len {
        return None;
    }
    let cookie = u32::from_be_bytes([buf[4], buf[5], buf[6], buf[7]]);
    if cookie != STUN_MAGIC_COOKIE || &buf[8..20] != expected_tx_id {
        return None;
    }

    let mut pos = 20usize;
    let end = 20 + msg_len;
    let mut mapped_fallback: Option<SocketAddr> = None;

    while pos + 4 <= end {
        let attr_type = u16::from_be_bytes([buf[pos], buf[pos + 1]]);
        let attr_len = u16::from_be_bytes([buf[pos + 2], buf[pos + 3]]) as usize;
        pos += 4;
        if pos + attr_len > end {
            break;
        }
        let val = &buf[pos..pos + attr_len];
        if attr_type == 0x0020 && attr_len >= 8 && val[1] == 0x01 {
            // XOR-MAPPED-ADDRESS IPv4
            let xport = u16::from_be_bytes([val[2], val[3]]) ^ ((STUN_MAGIC_COOKIE >> 16) as u16);
            let cookie_bytes = STUN_MAGIC_COOKIE.to_be_bytes();
            let ip = Ipv4Addr::new(
                val[4] ^ cookie_bytes[0],
                val[5] ^ cookie_bytes[1],
                val[6] ^ cookie_bytes[2],
                val[7] ^ cookie_bytes[3],
            );
            return Some(SocketAddr::new(IpAddr::V4(ip), xport));
        } else if attr_type == 0x0001 && attr_len >= 8 && val[1] == 0x01 {
            // MAPPED-ADDRESS IPv4
            let port = u16::from_be_bytes([val[2], val[3]]);
            let ip = Ipv4Addr::new(val[4], val[5], val[6], val[7]);
            mapped_fallback = Some(SocketAddr::new(IpAddr::V4(ip), port));
        }
        // STUN attributes are padded to 4-byte boundaries
        let padded = (attr_len + 3) & !3;
        pos += padded;
    }
    mapped_fallback
}

/// Bind an ephemeral UDP socket and discover BOTH local LAN candidates and STUN reflexive public IP:Port
/// within <= 550ms total budget!
pub async fn bind_and_discover_udp_candidates() -> Option<(Arc<UdpSocket>, Vec<String>)> {
    let sock = UdpSocket::bind("0.0.0.0:0").await.ok()?;
    let local_port = sock.local_addr().ok()?.port();
    let sock = Arc::new(sock);

    let mut candidates: Vec<String> = Vec::new();
    for ip in list_all_lan_ipv4s() {
        let cand = format!("{}:{}", ip, local_port);
        if !candidates.contains(&cand) {
            candidates.push(cand);
        }
    }

    let mut tx_id = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut tx_id);
    let stun_req = build_stun_binding_request(&tx_id);

    // Resolve and blast all 4 STUN servers in parallel
    let mut resolve_handles = Vec::with_capacity(STUN_SERVERS.len());
    for &srv in STUN_SERVERS {
        let s = sock.clone();
        resolve_handles.push(tauri::async_runtime::spawn(async move {
            if let Ok(Ok(addrs)) =
                tokio::time::timeout(Duration::from_millis(320), tokio::net::lookup_host(srv))
                    .await
            {
                for addr in addrs {
                    if addr.is_ipv4() {
                        let _ = s.send_to(&stun_req, addr).await;
                        break;
                    }
                }
            }
        }));
    }

    // Collect up to 2 distinct reflexive public addresses within 480ms
    let deadline = Instant::now() + Duration::from_millis(480);
    let mut buf = [0u8; 512];
    let mut found_public = 0usize;
    while Instant::now() < deadline && found_public < 2 {
        let rem = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(rem, sock.recv_from(&mut buf)).await {
            Ok(Ok((n, _from))) => {
                if let Some(pub_addr) = parse_stun_binding_response(&buf[..n], &tx_id) {
                    let s = pub_addr.to_string();
                    if !candidates.contains(&s) {
                        candidates.push(s);
                        found_public += 1;
                    }
                }
            }
            _ => break,
        }
    }

    for h in resolve_handles {
        h.abort();
    }

    Some((sock, candidates))
}

fn compute_ctrl_tag(key: &[u8; 32], transfer_uuid: &[u8; 16], pkt_type: u8, body: &[u8]) -> [u8; 16] {
    let mut h = Sha256::new();
    h.update(b"ccup-mac-v1:");
    h.update(key);
    h.update(transfer_uuid);
    h.update([pkt_type]);
    h.update(body);
    let d = h.finalize();
    let mut out = [0u8; 16];
    out.copy_from_slice(&d[..16]);
    out
}

fn encode_ctrl_packet(
    key: &[u8; 32],
    transfer_uuid: &[u8; 16],
    pkt_type: u8,
    body: &[u8],
) -> Vec<u8> {
    let tag = compute_ctrl_tag(key, transfer_uuid, pkt_type, body);
    let mut out = Vec::with_capacity(4 + 16 + 1 + 16 + body.len());
    out.extend_from_slice(&UDP_MAGIC);
    out.extend_from_slice(transfer_uuid);
    out.push(pkt_type);
    out.extend_from_slice(&tag);
    out.extend_from_slice(body);
    out
}

fn decode_ctrl_packet<'a>(
    key: &[u8; 32],
    expected_uuid: &[u8; 16],
    buf: &'a [u8],
) -> Option<(u8, &'a [u8])> {
    if buf.len() < 37 || buf[0..4] != UDP_MAGIC || &buf[4..20] != expected_uuid {
        return None;
    }
    let pkt_type = buf[20];
    if pkt_type == PKT_DATA {
        return None;
    }
    let tag = &buf[21..37];
    let body = &buf[37..];
    let expected_tag = compute_ctrl_tag(key, expected_uuid, pkt_type, body);
    if tag != expected_tag {
        return None;
    }
    Some((pkt_type, body))
}

fn derive_chunk_nonce(transfer_uuid: &[u8; 16], chunk_idx: u32) -> [u8; 12] {
    let mut nonce = [0u8; 12];
    nonce[0..8].copy_from_slice(&transfer_uuid[0..8]);
    nonce[8..12].copy_from_slice(&chunk_idx.to_be_bytes());
    nonce
}

pub fn encode_data_packet(
    cipher: &Aes256Gcm,
    transfer_uuid: &[u8; 16],
    chunk_idx: u32,
    plaintext: &[u8],
) -> Result<Vec<u8>, String> {
    let nonce_bytes = derive_chunk_nonce(transfer_uuid, chunk_idx);
    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), plaintext)
        .map_err(|_| "UDP 分片加密失败".to_string())?;
    let mut out = Vec::with_capacity(4 + 16 + 1 + 4 + ct.len());
    out.extend_from_slice(&UDP_MAGIC);
    out.extend_from_slice(transfer_uuid);
    out.push(PKT_DATA);
    out.extend_from_slice(&chunk_idx.to_be_bytes());
    out.extend_from_slice(&ct);
    Ok(out)
}

pub fn decode_data_packet(
    cipher: &Aes256Gcm,
    expected_uuid: &[u8; 16],
    buf: &[u8],
) -> Option<(u32, Vec<u8>)> {
    if buf.len() < 25 + 16 || buf[0..4] != UDP_MAGIC || &buf[4..20] != expected_uuid {
        return None;
    }
    if buf[20] != PKT_DATA {
        return None;
    }
    let chunk_idx = u32::from_be_bytes([buf[21], buf[22], buf[23], buf[24]]);
    let nonce_bytes = derive_chunk_nonce(expected_uuid, chunk_idx);
    let plain = cipher
        .decrypt(Nonce::from_slice(&nonce_bytes), &buf[25..])
        .ok()?;
    Some((chunk_idx, plain))
}

fn is_private_ipv4(addr: SocketAddr) -> bool {
    match addr.ip() {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local(),
        _ => false,
    }
}

/// Simultaneous UDP Hole Punching:
/// Blasts authenticated `PUNCH_PING` packets to all peer candidates every 65ms for up to `timeout_ms`.
/// Replies `PUNCH_ACK` immediately to the exact observed source address of any valid peer `PUNCH_PING`.
/// Returns the locked winning `SocketAddr` (preferring RFC1918 LAN IP when both LAN & STUN reply!).
pub async fn punch_udp_tunnel(
    sock: &UdpSocket,
    key: &[u8; 32],
    transfer_uuid: &[u8; 16],
    peer_candidates: &[String],
    timeout_ms: u64,
    mut ctrl_rx: watch::Receiver<TransferControl>,
) -> Option<SocketAddr> {
    let target_addrs: Vec<SocketAddr> = peer_candidates
        .iter()
        .filter_map(|s| s.parse::<SocketAddr>().ok())
        .collect();
    if target_addrs.is_empty() {
        return None;
    }

    let ping_pkt = encode_ctrl_packet(key, transfer_uuid, PKT_PUNCH_PING, b"hi");
    let ack_pkt = encode_ctrl_packet(key, transfer_uuid, PKT_PUNCH_ACK, b"ok");

    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let mut send_ticker = tokio::time::interval(Duration::from_millis(65));
    let mut buf = [0u8; 512];
    let mut established: Option<SocketAddr> = None;
    let mut established_at: Option<Instant> = None;

    // Blast immediately on t=0
    for &addr in &target_addrs {
        let _ = sock.send_to(&ping_pkt, addr).await;
    }

    while Instant::now() < deadline {
        if *ctrl_rx.borrow() == TransferControl::Stopped {
            return None;
        }
        // If we already locked a private LAN address, exit immediately!
        // If we locked a public address, wait 120ms to see if a lower-latency private LAN path also arrives!
        if let Some(addr) = established {
            if is_private_ipv4(addr) {
                return Some(addr);
            }
            if established_at
                .map(|t| t.elapsed() >= Duration::from_millis(120))
                .unwrap_or(false)
            {
                return Some(addr);
            }
        }

        let rem = deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_millis(80));
        tokio::select! {
            _ = ctrl_rx.changed() => {
                if *ctrl_rx.borrow() == TransferControl::Stopped {
                    return None;
                }
            }
            _ = send_ticker.tick() => {
                for &addr in &target_addrs {
                    let _ = sock.send_to(&ping_pkt, addr).await;
                }
                if let Some(addr) = established {
                    let _ = sock.send_to(&ack_pkt, addr).await;
                }
            }
            recv_res = tokio::time::timeout(rem, sock.recv_from(&mut buf)) => {
                if let Ok(Ok((n, from))) = recv_res {
                    if let Some((ptype, _)) = decode_ctrl_packet(key, transfer_uuid, &buf[..n]) {
                        if ptype == PKT_PUNCH_PING {
                            // Reply ACK directly to the NAT-mapped observed address!
                            let _ = sock.send_to(&ack_pkt, from).await;
                            let _ = sock.send_to(&ping_pkt, from).await;
                            if established.is_none() || (is_private_ipv4(from) && !established.map(is_private_ipv4).unwrap_or(false)) {
                                established = Some(from);
                                established_at = Some(Instant::now());
                            }
                        } else if ptype == PKT_PUNCH_ACK {
                            let _ = sock.send_to(&ack_pkt, from).await;
                            if established.is_none() || (is_private_ipv4(from) && !established.map(is_private_ipv4).unwrap_or(false)) {
                                established = Some(from);
                                established_at = Some(Instant::now());
                            }
                        }
                    }
                }
            }
        }
    }

    established
}

#[derive(Debug, Clone)]
pub enum UdpSource {
    Memory(Arc<Vec<u8>>),
    File { path: PathBuf, total_bytes: u64 },
}

impl UdpSource {
    pub fn total_bytes(&self) -> u64 {
        match self {
            UdpSource::Memory(b) => b.len() as u64,
            UdpSource::File { total_bytes, .. } => *total_bytes,
        }
    }
}

struct ChunkReader {
    source: UdpSource,
    file: Option<std::fs::File>,
}

impl ChunkReader {
    fn new(source: UdpSource) -> Result<Self, String> {
        let file = match &source {
            UdpSource::Memory(_) => None,
            UdpSource::File { path, .. } => Some(
                std::fs::File::open(path)
                    .map_err(|e| format!("UDP 打开源文件失败: {}", e))?,
            ),
        };
        Ok(Self { source, file })
    }

    fn read_chunk(&mut self, chunk_idx: u32) -> Result<Vec<u8>, String> {
        let total = self.source.total_bytes();
        let off = (chunk_idx as u64) * (UDP_CHUNK_SIZE as u64);
        if off >= total {
            return Ok(Vec::new());
        }
        let len = ((total - off) as usize).min(UDP_CHUNK_SIZE);
        match &self.source {
            UdpSource::Memory(bytes) => Ok(bytes[off as usize..off as usize + len].to_vec()),
            UdpSource::File { .. } => {
                use std::io::{Read, Seek, SeekFrom};
                let f = self.file.as_mut().ok_or("File handle missing")?;
                f.seek(SeekFrom::Start(off))
                    .map_err(|e| format!("UDP seek 失败: {}", e))?;
                let mut buf = vec![0u8; len];
                f.read_exact(&mut buf)
                    .map_err(|e| format!("UDP 读取分片失败: {}", e))?;
                Ok(buf)
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct UdpSendOutcome {
    pub confirmed_bytes: u64,
    pub final_sha256: String,
    pub notice: Option<String>,
}

/// High-speed reliable AES-256-GCM UDP streaming sender (sliding window + selective NACK + strict DONE_ACK)
pub async fn udp_send_stream<F>(
    sock: Arc<UdpSocket>,
    peer_addr: SocketAddr,
    file_key: [u8; 32],
    transfer_uuid: [u8; 16],
    source: UdpSource,
    expected_sha256: String,
    mut ctrl_rx: watch::Receiver<TransferControl>,
    mut on_progress: F,
) -> Result<UdpSendOutcome, String>
where
    F: FnMut(u64, u64, &str),
{
    let total_bytes = source.total_bytes();
    let total_chunks = total_bytes.div_ceil(UDP_CHUNK_SIZE as u64).max(1) as u32;
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&file_key));
    let mut reader = ChunkReader::new(source)?;

    let mut base_contig: u32 = 0;
    let mut next_to_send: u32 = 0;
    let mut window_pkts: usize = INITIAL_WINDOW_PKTS;
    let mut in_flight: HashMap<u32, Instant> = HashMap::with_capacity(MAX_WINDOW_PKTS);
    let mut retransmit_queue: Vec<u32> = Vec::new();

    let mut last_peer_activity = Instant::now();
    let mut last_fin_sent = Instant::now() - Duration::from_secs(1);
    let mut last_prog_report = Instant::now();
    let mut confirmed_bytes: u64 = 0;
    let started = Instant::now();
    let mut recv_buf = [0u8; 2048];
    let mut consecutive_clean_sacks: u32 = 0;

    let cancel_pkt = encode_ctrl_packet(&file_key, &transfer_uuid, PKT_CANCEL, b"stop");
    let fin_pkt = encode_ctrl_packet(
        &file_key,
        &transfer_uuid,
        PKT_FIN,
        &total_chunks.to_be_bytes(),
    );

    loop {
        // Handle Pause / Stop immediately
        loop {
            let ctrl_now = *ctrl_rx.borrow();
            match ctrl_now {
                TransferControl::Running => break,
                TransferControl::Stopped => {
                    for _ in 0..3 {
                        let _ = sock.send_to(&cancel_pkt, peer_addr).await;
                    }
                    return Err("传输已停止".to_string());
                }
                TransferControl::Paused => {
                    on_progress(confirmed_bytes, 0, "paused");
                    if ctrl_rx.changed().await.is_err() {
                        return Err("传输已停止".to_string());
                    }
                    last_peer_activity = Instant::now();
                }
            }
        }

        // 1. Transmit prioritized retransmissions first, then new packets up to sliding window!
        let mut burst_sent = 0usize;
        while burst_sent < 32 {
            let maybe_idx = if let Some(ridx) = retransmit_queue.pop() {
                if ridx >= base_contig {
                    Some(ridx)
                } else {
                    None
                }
            } else if next_to_send < total_chunks
                && (next_to_send - base_contig) < window_pkts as u32
            {
                let idx = next_to_send;
                next_to_send += 1;
                Some(idx)
            } else {
                None
            };

            let Some(chunk_idx) = maybe_idx else { break };
            let plain = reader.read_chunk(chunk_idx)?;
            let pkt = encode_data_packet(&cipher, &transfer_uuid, chunk_idx, &plain)?;
            let _ = sock.send_to(&pkt, peer_addr).await;
            in_flight.insert(chunk_idx, Instant::now());
            burst_sent += 1;
        }

        // If all chunks sent at least once, periodically send FIN probe so receiver reports any tail loss or DONE_ACK!
        if next_to_send >= total_chunks && last_fin_sent.elapsed() >= Duration::from_millis(120) {
            let _ = sock.send_to(&fin_pkt, peer_addr).await;
            last_fin_sent = Instant::now();
        }

        // 2. Drain ALL immediately available UDP packets without sleeping, then short-wait for SACK/DONE_ACK
        let wait_ms = if burst_sent >= 32 { 1 } else { 15 };
        match tokio::time::timeout(Duration::from_millis(wait_ms), sock.recv_from(&mut recv_buf))
            .await
        {
            Ok(Ok((n, _from))) => {
                if let Some((ptype, body)) =
                    decode_ctrl_packet(&file_key, &transfer_uuid, &recv_buf[..n])
                {
                    last_peer_activity = Instant::now();
                    match ptype {
                        PKT_SACK => {
                            // Format: u32 base_contig | u64 received_bytes | u32 speed_bps | u16 nack_count | [u32 nacks...]
                            if body.len() >= 18 {
                                let new_base =
                                    u32::from_be_bytes([body[0], body[1], body[2], body[3]]);
                                let rec_bytes = u64::from_be_bytes([
                                    body[4], body[5], body[6], body[7], body[8], body[9], body[10],
                                    body[11],
                                ]);
                                let peer_spd =
                                    u32::from_be_bytes([body[12], body[13], body[14], body[15]])
                                        as u64;
                                let nack_cnt = u16::from_be_bytes([body[16], body[17]]) as usize;

                                if new_base > base_contig {
                                    base_contig = new_base;
                                    in_flight.retain(|&k, _| k >= base_contig);
                                }
                                confirmed_bytes = confirmed_bytes.max(rec_bytes).min(total_bytes);

                                let mut added_nacks = 0usize;
                                for i in 0..nack_cnt.min(MAX_NACKS_PER_SACK) {
                                    let off = 18 + i * 4;
                                    if off + 4 > body.len() {
                                        break;
                                    }
                                    let miss = u32::from_be_bytes([
                                        body[off],
                                        body[off + 1],
                                        body[off + 2],
                                        body[off + 3],
                                    ]);
                                    if miss >= base_contig
                                        && miss < total_chunks
                                        && !retransmit_queue.contains(&miss)
                                    {
                                        retransmit_queue.push(miss);
                                        added_nacks += 1;
                                    }
                                }

                                // AIMD congestion control: smoothly scale up on clean SACKs, back off slightly on NACKs
                                if added_nacks == 0 {
                                    consecutive_clean_sacks += 1;
                                    if consecutive_clean_sacks >= 2 {
                                        window_pkts = (window_pkts + 16).min(MAX_WINDOW_PKTS);
                                        consecutive_clean_sacks = 0;
                                    }
                                } else {
                                    consecutive_clean_sacks = 0;
                                    window_pkts = ((window_pkts * 3) / 4).max(MIN_WINDOW_PKTS);
                                }

                                if last_prog_report.elapsed() >= Duration::from_millis(120) {
                                    last_prog_report = Instant::now();
                                    let spd = if peer_spd > 0 {
                                        peer_spd
                                    } else {
                                        (confirmed_bytes as f64
                                            / started.elapsed().as_secs_f64().max(0.05))
                                            as u64
                                    };
                                    on_progress(confirmed_bytes, spd, "transferring");
                                }
                            }
                        }
                        PKT_DONE_ACK => {
                            // Format: u8 ok | u64 confirmed_bytes | 64-byte hex sha256 (or 0) | u16 msg_len | utf8 msg
                            if body.len() >= 11 {
                                let ok_flag = body[0] == 1;
                                let done_bytes = u64::from_be_bytes([
                                    body[1], body[2], body[3], body[4], body[5], body[6], body[7],
                                    body[8],
                                ]);
                                let sha_len = u16::from_be_bytes([body[9], body[10]]) as usize;
                                let sha_end = (11 + sha_len).min(body.len());
                                let sha_str =
                                    String::from_utf8_lossy(&body[11..sha_end]).to_string();
                                let msg_str = if sha_end + 2 <= body.len() {
                                    let mlen =
                                        u16::from_be_bytes([body[sha_end], body[sha_end + 1]])
                                            as usize;
                                    let mend = (sha_end + 2 + mlen).min(body.len());
                                    let s = String::from_utf8_lossy(&body[sha_end + 2..mend])
                                        .to_string();
                                    if s.is_empty() {
                                        None
                                    } else {
                                        Some(s)
                                    }
                                } else {
                                    None
                                };
                                if !ok_flag {
                                    return Err(msg_str
                                        .unwrap_or_else(|| "接收方保存文件失败".to_string()));
                                }
                                if done_bytes == total_bytes
                                    && (expected_sha256.is_empty()
                                        || sha_str.eq_ignore_ascii_case(&expected_sha256))
                                {
                                    return Ok(UdpSendOutcome {
                                        confirmed_bytes: done_bytes,
                                        final_sha256: sha_str,
                                        notice: msg_str,
                                    });
                                }
                            }
                        }
                        PKT_CANCEL => {
                            return Err("对方已停止接收".to_string());
                        }
                        _ => {}
                    }
                }
            }
            _ => {
                // Re-queue timed-out unacked in-flight packets (>420ms old)
                let now = Instant::now();
                let mut timed_out = Vec::new();
                for (&idx, &sent_at) in &in_flight {
                    if idx >= base_contig && now.duration_since(sent_at) > Duration::from_millis(420)
                    {
                        timed_out.push(idx);
                    }
                }
                if !timed_out.is_empty() {
                    timed_out.sort_unstable();
                    for idx in timed_out.into_iter().take(24) {
                        if !retransmit_queue.contains(&idx) {
                            retransmit_queue.push(idx);
                            in_flight.insert(idx, now);
                        }
                    }
                    window_pkts = ((window_pkts * 3) / 4).max(MIN_WINDOW_PKTS);
                }
            }
        }

        if last_peer_activity.elapsed() > Duration::from_secs(18) {
            return Err("UDP P2P 直连超时（网络中断）".to_string());
        }
    }
}

/// High-speed reliable AES-256-GCM UDP streaming receiver (writes directly to disk with zero RAM bloat!)
/// Returns `Ok((actual_sha256, total_written_bytes))` on full receipt; caller commits file & sends `send_udp_done_ack`.
pub async fn udp_recv_stream<F>(
    sock: Arc<UdpSocket>,
    peer_addr: SocketAddr,
    file_key: [u8; 32],
    transfer_uuid: [u8; 16],
    total_bytes: u64,
    temp_file_path: &Path,
    mut cancel_rx: mpsc::UnboundedReceiver<()>,
    mut on_progress: F,
) -> Result<(String, u64), String>
where
    F: FnMut(u64, u64),
{
    let total_chunks = total_bytes.div_ceil(UDP_CHUNK_SIZE as u64).max(1) as u32;
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&file_key));

    // Pre-create temp file for direct offset writes (zero memory buffering even for multi-GB files!)
    let mut out_file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(temp_file_path)
        .map_err(|e| format!("UDP 创建接收缓存文件失败: {}", e))?;
    let _ = out_file.set_len(total_bytes);

    let mut received_set: Vec<bool> = vec![false; total_chunks as usize];
    let mut base_contig: u32 = 0;
    let mut highest_seen: u32 = 0;
    let mut received_bytes: u64 = 0;
    let mut received_count: u32 = 0;
    let mut pkts_since_sack: u32 = 0;

    let started = Instant::now();
    let mut last_sack_sent = Instant::now();
    let mut last_activity = Instant::now();
    let mut last_prog_cb = Instant::now();
    let mut recv_buf = [0u8; 2048];
    let mut active_peer = peer_addr;

    let send_sack = |_sock: &UdpSocket,
                     _target: SocketAddr,
                     base: u32,
                     highest: u32,
                     rec_bytes: u64,
                     spd: u32,
                     received_set: &[bool]| {
        let mut nacks: Vec<u32> = Vec::new();
        let scan_end = highest.min(total_chunks.saturating_sub(1));
        if scan_end >= base {
            for idx in base..=scan_end {
                if !received_set[idx as usize] {
                    nacks.push(idx);
                    if nacks.len() >= MAX_NACKS_PER_SACK {
                        break;
                    }
                }
            }
        }
        let mut body = Vec::with_capacity(18 + nacks.len() * 4);
        body.extend_from_slice(&base.to_be_bytes());
        body.extend_from_slice(&rec_bytes.to_be_bytes());
        body.extend_from_slice(&spd.to_be_bytes());
        body.extend_from_slice(&(nacks.len() as u16).to_be_bytes());
        for m in nacks {
            body.extend_from_slice(&m.to_be_bytes());
        }
        encode_ctrl_packet(&file_key, &transfer_uuid, PKT_SACK, &body)
    };

    // Send initial SACK(0) so sender knows receiver is ready to stream immediately!
    let init_sack = send_sack(&sock, active_peer, 0, 0, 0, 0, &received_set);
    let _ = sock.send_to(&init_sack, active_peer).await;

    let cancel_pkt = encode_ctrl_packet(&file_key, &transfer_uuid, PKT_CANCEL, b"stop");

    while received_count < total_chunks {
        tokio::select! {
            _ = cancel_rx.recv() => {
                for _ in 0..3 {
                    let _ = sock.send_to(&cancel_pkt, active_peer).await;
                }
                return Err("传输已停止".to_string());
            }
            res = tokio::time::timeout(Duration::from_millis(35), sock.recv_from(&mut recv_buf)) => {
                match res {
                    Ok(Ok((n, from))) => {
                        if let Some((chunk_idx, plain)) = decode_data_packet(&cipher, &transfer_uuid, &recv_buf[..n]) {
                            active_peer = from;
                            last_activity = Instant::now();
                            if chunk_idx < total_chunks && !received_set[chunk_idx as usize] {
                                use std::io::{Seek, SeekFrom, Write};
                                let off = (chunk_idx as u64) * (UDP_CHUNK_SIZE as u64);
                                out_file
                                    .seek(SeekFrom::Start(off))
                                    .map_err(|e| format!("UDP seek 写入失败: {}", e))?;
                                out_file
                                    .write_all(&plain)
                                    .map_err(|e| format!("UDP 写入磁盘失败: {}", e))?;
                                received_set[chunk_idx as usize] = true;
                                received_count += 1;
                                received_bytes = (received_bytes + plain.len() as u64).min(total_bytes);
                                if chunk_idx > highest_seen {
                                    highest_seen = chunk_idx;
                                }
                                while (base_contig as usize) < received_set.len()
                                    && received_set[base_contig as usize]
                                {
                                    base_contig += 1;
                                }
                                pkts_since_sack += 1;
                            }
                            if pkts_since_sack >= 24 || last_sack_sent.elapsed() >= Duration::from_millis(35) {
                                let spd = (received_bytes as f64 / started.elapsed().as_secs_f64().max(0.05)) as u64;
                                let pkt = send_sack(
                                    &sock,
                                    active_peer,
                                    base_contig,
                                    highest_seen,
                                    received_bytes,
                                    spd.min(u32::MAX as u64) as u32,
                                    &received_set,
                                );
                                let _ = sock.send_to(&pkt, active_peer).await;
                                pkts_since_sack = 0;
                                last_sack_sent = Instant::now();
                                if last_prog_cb.elapsed() >= Duration::from_millis(120) {
                                    last_prog_cb = Instant::now();
                                    on_progress(received_bytes, spd);
                                }
                            }
                        } else if let Some((ptype, _)) = decode_ctrl_packet(&file_key, &transfer_uuid, &recv_buf[..n]) {
                            active_peer = from;
                            last_activity = Instant::now();
                            if ptype == PKT_CANCEL {
                                return Err("发送方已停止传输".to_string());
                            } else if ptype == PKT_FIN {
                                // Sender finished initial pass -> report ALL remaining tail missing chunks up to total_chunks - 1!
                                let spd = (received_bytes as f64 / started.elapsed().as_secs_f64().max(0.05)) as u64;
                                let pkt = send_sack(
                                    &sock,
                                    active_peer,
                                    base_contig,
                                    total_chunks.saturating_sub(1),
                                    received_bytes,
                                    spd.min(u32::MAX as u64) as u32,
                                    &received_set,
                                );
                                let _ = sock.send_to(&pkt, active_peer).await;
                                last_sack_sent = Instant::now();
                            }
                        }
                    }
                    _ => {
                        if last_sack_sent.elapsed() >= Duration::from_millis(50) {
                            let spd = (received_bytes as f64 / started.elapsed().as_secs_f64().max(0.05)) as u64;
                            let pkt = send_sack(
                                &sock,
                                active_peer,
                                base_contig,
                                highest_seen.max(base_contig),
                                received_bytes,
                                spd.min(u32::MAX as u64) as u32,
                                &received_set,
                            );
                            let _ = sock.send_to(&pkt, active_peer).await;
                            last_sack_sent = Instant::now();
                        }
                    }
                }
            }
        }

        if last_activity.elapsed() > Duration::from_secs(18) {
            return Err("UDP P2P 接收超时".to_string());
        }
    }

    use std::io::Write;
    out_file
        .flush()
        .map_err(|e| format!("UDP 刷盘失败: {}", e))?;
    drop(out_file);

    // Compute exact streaming SHA-256 over the written file on blocking thread
    let path_owned = temp_file_path.to_path_buf();
    let sha = tokio::task::spawn_blocking(move || -> Result<String, String> {
        use std::io::Read;
        let mut f = std::fs::File::open(&path_owned)
            .map_err(|e| format!("校验读取失败: {}", e))?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 512 * 1024];
        loop {
            let n = f.read(&mut buf).map_err(|e| format!("校验失败: {}", e))?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        Ok(hex::encode(hasher.finalize()))
    })
    .await
    .map_err(|e| format!("校验线程异常: {}", e))??;

    Ok((sha, received_bytes))
}

/// Send redundant authenticated UDP `DONE_ACK` packets directly over the punched UDP tunnel!
pub async fn send_udp_done_ack(
    sock: &UdpSocket,
    peer_addr: SocketAddr,
    file_key: &[u8; 32],
    transfer_uuid: &[u8; 16],
    ok: bool,
    confirmed_bytes: u64,
    sha256: &str,
    msg: Option<&str>,
) {
    let sha_bytes = sha256.as_bytes();
    let msg_bytes = msg.unwrap_or("").as_bytes();
    let mut body = Vec::with_capacity(11 + sha_bytes.len() + 2 + msg_bytes.len());
    body.push(if ok { 1 } else { 0 });
    body.extend_from_slice(&confirmed_bytes.to_be_bytes());
    body.extend_from_slice(&(sha_bytes.len() as u16).to_be_bytes());
    body.extend_from_slice(sha_bytes);
    body.extend_from_slice(&(msg_bytes.len() as u16).to_be_bytes());
    body.extend_from_slice(msg_bytes);

    let pkt = encode_ctrl_packet(file_key, transfer_uuid, PKT_DONE_ACK, &body);
    for i in 0..4 {
        let _ = sock.send_to(&pkt, peer_addr).await;
        if i < 3 {
            tokio::time::sleep(Duration::from_millis(45)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_stun_rfc5389_xor_mapped_address_parse() {
        let tx_id = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
        let req = build_stun_binding_request(&tx_id);
        assert_eq!(req.len(), 20);
        assert_eq!(&req[0..2], &[0x00, 0x01]);
        assert_eq!(&req[4..8], &STUN_MAGIC_COOKIE.to_be_bytes());

        // Construct RFC 5389 Binding Success Response with XOR-MAPPED-ADDRESS = 203.0.113.42:54321
        let mut resp = vec![0u8; 32];
        resp[0..2].copy_from_slice(&0x0101u16.to_be_bytes());
        resp[2..4].copy_from_slice(&12u16.to_be_bytes()); // attr len = 4 + 8
        resp[4..8].copy_from_slice(&STUN_MAGIC_COOKIE.to_be_bytes());
        resp[8..20].copy_from_slice(&tx_id);
        // Attr header: XOR-MAPPED-ADDRESS (0x0020), len 8
        resp[20..22].copy_from_slice(&0x0020u16.to_be_bytes());
        resp[22..24].copy_from_slice(&8u16.to_be_bytes());
        resp[24] = 0x00;
        resp[25] = 0x01; // IPv4
        let xport = 54321u16 ^ ((STUN_MAGIC_COOKIE >> 16) as u16);
        resp[26..28].copy_from_slice(&xport.to_be_bytes());
        let cb = STUN_MAGIC_COOKIE.to_be_bytes();
        resp[28] = 203 ^ cb[0];
        resp[29] = 0 ^ cb[1];
        resp[30] = 113 ^ cb[2];
        resp[31] = 42 ^ cb[3];

        let parsed = parse_stun_binding_response(&resp, &tx_id).unwrap();
        assert_eq!(parsed, "203.0.113.42:54321".parse::<SocketAddr>().unwrap());
    }

    #[test]
    fn test_udp_packet_encryption_and_ctrl_auth() {
        let key = [0xABu8; 32];
        let uuid = [0x11u8; 16];
        let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key));
        let payload = b"CineeCatch UDP P2P Direct Payload 12345";
        let pkt = encode_data_packet(&cipher, &uuid, 42, payload).unwrap();
        assert!(pkt.len() < 1250);
        let (idx, plain) = decode_data_packet(&cipher, &uuid, &pkt).unwrap();
        assert_eq!(idx, 42);
        assert_eq!(plain, payload);

        let ping = encode_ctrl_packet(&key, &uuid, PKT_PUNCH_PING, b"hi");
        let (ptype, body) = decode_ctrl_packet(&key, &uuid, &ping).unwrap();
        assert_eq!(ptype, PKT_PUNCH_PING);
        assert_eq!(body, b"hi");

        // Tampered MAC must be rejected
        let mut bad = ping.clone();
        bad[25] ^= 0xFF;
        assert!(decode_ctrl_packet(&key, &uuid, &bad).is_none());
    }

    #[tokio::test]
    async fn test_loopback_udp_hole_punch_and_reliable_stream() {
        let sock_a = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
        let sock_b = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
        let addr_a = sock_a.local_addr().unwrap().to_string();
        let addr_b = sock_b.local_addr().unwrap().to_string();
        let key = [0x5Au8; 32];
        let uuid = *uuid::Uuid::new_v4().as_bytes();
        let (_tx, rx1) = watch::channel(TransferControl::Running);
        let rx2 = rx1.clone();

        let sa = sock_a.clone();
        let sb = sock_b.clone();
        let cands_b = [addr_b];
        let cands_a = [addr_a];
        let (res_a, res_b) = tokio::join!(
            punch_udp_tunnel(&sa, &key, &uuid, &cands_b, 1500, rx1),
            punch_udp_tunnel(&sb, &key, &uuid, &cands_a, 1500, rx2)
        );
        let peer_for_a = res_a.expect("A should punch B");
        let peer_for_b = res_b.expect("B should punch A");

        // Transfer 200 KB sample payload end-to-end with SHA-256 verification
        let data: Vec<u8> = (0..200_000usize).map(|i| (i % 251) as u8).collect();
        let data_len = data.len() as u64;
        let mut hasher = Sha256::new();
        hasher.update(&data);
        let expected_sha = hex::encode(hasher.finalize());
        let tmp_path = std::env::temp_dir().join(format!("ccup_test_{}.bin", uuid::Uuid::new_v4()));
        let (_cancel_tx, cancel_rx) = mpsc::unbounded_channel();
        let (_ctx, crx) = watch::channel(TransferControl::Running);

        let sb_recv = sock_b.clone();
        let tmp_clone = tmp_path.clone();
        let recv_task = tokio::spawn(async move {
            let (sha, written) = udp_recv_stream(
                sb_recv.clone(),
                peer_for_b,
                key,
                uuid,
                data_len,
                &tmp_clone,
                cancel_rx,
                |_, _| {},
            )
            .await
            .unwrap();
            send_udp_done_ack(&sb_recv, peer_for_b, &key, &uuid, true, written, &sha, None).await;
            (sha, written)
        });

        let outcome = udp_send_stream(
            sock_a.clone(),
            peer_for_a,
            key,
            uuid,
            UdpSource::Memory(Arc::new(data.clone())),
            expected_sha.clone(),
            crx,
            |_, _, _| {},
        )
        .await
        .unwrap();

        let (recv_sha, recv_written) = recv_task.await.unwrap();
        assert_eq!(outcome.confirmed_bytes, 200_000);
        assert_eq!(recv_written, 200_000);
        assert_eq!(recv_sha, expected_sha);
        assert_eq!(outcome.final_sha256, expected_sha);
        let _ = std::fs::remove_file(&tmp_path);
    }
}
