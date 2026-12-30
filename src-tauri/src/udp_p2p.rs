use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Key, Nonce,
};
use rand::RngCore;
use sha2::{Digest, Sha256};
use socket2::{Domain, Protocol, Socket, Type};
use std::{
    collections::{BTreeMap, HashMap},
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
const PKT_PAUSE: u8 = 0x08;
const PKT_RESUME: u8 = 0x09;

/// Strictly MTU-safe payload size (1180B data + ~45B framing/GCM tag + 28B IP/UDP = ~1253B < 1280 MTU)
pub const UDP_CHUNK_SIZE: usize = 1180;
const INITIAL_WINDOW_PKTS: usize = 96;
const MIN_WINDOW_PKTS: usize = 24;
const MAX_WINDOW_PKTS: usize = 512;
const MAX_NACKS_PER_SACK: usize = 80;

/// Live-verified fast domestic + global RFC 5389 STUN servers (v0.37.0: removed dead miwifi & qq!)
const STUN_SERVERS: &[&str] = &[
    "stun.chat.bilibili.com:3478",
    "stun.nextcloud.com:443",
    "stun.cloudflare.com:3478",
    "stun.l.google.com:19302",
];

const STUN_MAGIC_COOKIE: u32 = 0x2112_A442;

/// Bind a high-throughput UDP socket with:
/// - 4 MB `SO_RCVBUF` & `SO_SNDBUF` (prevents 64KB kernel drop storms!)
/// - Windows `SIO_UDP_CONNRESET` disabled so ICMP Port Unreachable NEVER aborts `recv_from`! (v0.37.0)
pub fn bind_tuned_udp_socket() -> std::io::Result<UdpSocket> {
    let sock = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    let _ = sock.set_recv_buffer_size(4 * 1024 * 1024).or_else(|_| sock.set_recv_buffer_size(1024 * 1024));
    let _ = sock.set_send_buffer_size(4 * 1024 * 1024).or_else(|_| sock.set_send_buffer_size(1024 * 1024));

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::io::AsRawSocket;
        #[link(name = "ws2_32")]
        extern "system" {
            fn WSAIoctl(
                s: usize,
                dw_io_control_code: u32,
                lpv_in_buffer: *const std::ffi::c_void,
                cb_in_buffer: u32,
                lpv_out_buffer: *mut std::ffi::c_void,
                cb_out_buffer: u32,
                lpcb_bytes_returned: *mut u32,
                lp_overlapped: *mut std::ffi::c_void,
                lp_completion_routine: *mut std::ffi::c_void,
            ) -> i32;
        }
        const SIO_UDP_CONNRESET: u32 = 0x9800_000C;
        let enable: u32 = 0;
        let mut bytes_ret: u32 = 0;
        unsafe {
            WSAIoctl(
                sock.as_raw_socket() as usize,
                SIO_UDP_CONNRESET,
                &enable as *const u32 as *const std::ffi::c_void,
                std::mem::size_of::<u32>() as u32,
                std::ptr::null_mut(),
                0,
                &mut bytes_ret as *mut u32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
        }
    }

    let bind_addr: SocketAddr = "0.0.0.0:0".parse().unwrap();
    sock.bind(&bind_addr.into())?;
    sock.set_nonblocking(true)?;
    let std_sock: std::net::UdpSocket = sock.into();
    UdpSocket::from_std(std_sock)
}

/// Build a 20-byte RFC 5389 STUN Binding Request
pub fn build_stun_binding_request(tx_id: &[u8; 12]) -> [u8; 20] {
    let mut pkt = [0u8; 20];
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
            let port = u16::from_be_bytes([val[2], val[3]]);
            let ip = Ipv4Addr::new(val[4], val[5], val[6], val[7]);
            mapped_fallback = Some(SocketAddr::new(IpAddr::V4(ip), port));
        }
        let padded = (attr_len + 3) & !3;
        pos += padded;
    }
    mapped_fallback
}

/// Bind a tuned ephemeral UDP socket and discover BOTH local LAN candidates and STUN reflexive public IP:Port.
/// Never breaks on transient socket errors (ICMP Port Unreachable); returns promptly (~80-220ms) once a public addr arrives!
pub async fn bind_and_discover_udp_candidates() -> Option<(Arc<UdpSocket>, Vec<String>)> {
    let sock = bind_tuned_udp_socket().ok()?;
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

    // Resolve and blast all 4 live STUN servers in parallel (800ms DNS timeout!)
    let mut resolve_handles = Vec::with_capacity(STUN_SERVERS.len());
    for &srv in STUN_SERVERS {
        let s = sock.clone();
        resolve_handles.push(tauri::async_runtime::spawn(async move {
            if let Ok(Ok(addrs)) =
                tokio::time::timeout(Duration::from_millis(750), tokio::net::lookup_host(srv))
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

    // Collect up to 2 distinct reflexive public addresses within 850ms;
    // once first public addr arrives, wait at most 140ms extra so latency stays ~80-250ms!
    let mut deadline = Instant::now() + Duration::from_millis(850);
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
                        if found_public == 1 {
                            let short_end = Instant::now() + Duration::from_millis(140);
                            if short_end < deadline {
                                deadline = short_end;
                            }
                        }
                    }
                }
            }
            Ok(Err(_)) => {
                // NEVER break on ICMP Port Unreachable / WSAECONNRESET!
                continue;
            }
            Err(_) => break,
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

pub fn is_private_ipv4(addr: SocketAddr) -> bool {
    match addr.ip() {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local(),
        _ => false,
    }
}

/// Extract first public IPv4 string from candidate list (for hairpinning diagnostics)
pub fn first_public_ip(candidates: &[String]) -> Option<String> {
    for c in candidates {
        if let Ok(a) = c.parse::<SocketAddr>() {
            if !is_private_ipv4(a) {
                return Some(a.ip().to_string());
            }
        }
    }
    None
}

/// Bidirectional Simultaneous UDP Hole Punching (v0.37.0 — Deadlock-Free!):
/// - Blasts `PUNCH_PING` to all peer candidates every 55ms.
/// - NEVER exits prematurely on a single inbound `PUNCH_PING`; requires **explicit bidirectional proof**
///   (`got_ack == true`, i.e., received `PUNCH_ACK` / `SACK` / `DATA` from peer!) before returning!
/// - Sends redundant `PUNCH_ACK` packets on lock so the remote peer ALWAYS finishes punching too!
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
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key));

    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let mut send_ticker = tokio::time::interval(Duration::from_millis(55));
    let mut buf = [0u8; 2048];
    let mut candidate_peer: Option<SocketAddr> = None;
    let mut got_bidirectional_ack = false;
    let mut acked_at: Option<Instant> = None;

    for &addr in &target_addrs {
        let _ = sock.send_to(&ping_pkt, addr).await;
    }

    while Instant::now() < deadline {
        if *ctrl_rx.borrow() == TransferControl::Stopped {
            return None;
        }
        if got_bidirectional_ack {
            if let Some(addr) = candidate_peer {
                // Prefer private LAN immediately once bidirectionally confirmed; otherwise wait 90ms in case LAN arrives
                if is_private_ipv4(addr)
                    || acked_at
                        .map(|t| t.elapsed() >= Duration::from_millis(90))
                        .unwrap_or(false)
                {
                    for _ in 0..3 {
                        let _ = sock.send_to(&ack_pkt, addr).await;
                    }
                    return Some(addr);
                }
            }
        }

        let rem = deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_millis(60));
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
                if let Some(addr) = candidate_peer {
                    let _ = sock.send_to(&ack_pkt, addr).await;
                    let _ = sock.send_to(&ping_pkt, addr).await;
                }
            }
            recv_res = tokio::time::timeout(rem, sock.recv_from(&mut buf)) => {
                match recv_res {
                    Ok(Ok((n, from))) => {
                        if let Some((ptype, _)) = decode_ctrl_packet(key, transfer_uuid, &buf[..n]) {
                            match ptype {
                                PKT_PUNCH_PING => {
                                    // Peer reached us -> reply ACK + PING directly to peer's NAT-mapped source address!
                                    let _ = sock.send_to(&ack_pkt, from).await;
                                    let _ = sock.send_to(&ping_pkt, from).await;
                                    if candidate_peer.is_none()
                                        || (is_private_ipv4(from)
                                            && !candidate_peer.map(is_private_ipv4).unwrap_or(false))
                                    {
                                        candidate_peer = Some(from);
                                    }
                                }
                                PKT_PUNCH_ACK | PKT_SACK => {
                                    let _ = sock.send_to(&ack_pkt, from).await;
                                    if candidate_peer.is_none()
                                        || (is_private_ipv4(from)
                                            && !candidate_peer.map(is_private_ipv4).unwrap_or(false))
                                    {
                                        candidate_peer = Some(from);
                                    }
                                    if !got_bidirectional_ack {
                                        got_bidirectional_ack = true;
                                        acked_at = Some(Instant::now());
                                    }
                                }
                                PKT_CANCEL => return None,
                                _ => {}
                            }
                        } else if decode_data_packet(&cipher, transfer_uuid, &buf[..n]).is_some() {
                            // Peer already started streaming data -> tunnel is definitely open!
                            let _ = sock.send_to(&ack_pkt, from).await;
                            return Some(from);
                        }
                    }
                    Ok(Err(_)) => continue,
                    Err(_) => {}
                }
            }
        }
    }

    if got_bidirectional_ack {
        if let Some(addr) = candidate_peer {
            for _ in 0..2 {
                let _ = sock.send_to(&ack_pkt, addr).await;
            }
            return Some(addr);
        }
    }
    None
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
    cached_block_start: u64,
    cached_block: Vec<u8>,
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
        Ok(Self {
            source,
            file,
            cached_block_start: u64::MAX,
            cached_block: Vec::new(),
        })
    }

    /// 512 KB read-ahead cache cuts OS disk read syscalls by ~400x during high-speed UDP streaming!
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
                if self.cached_block_start != u64::MAX
                    && off >= self.cached_block_start
                    && off + (len as u64) <= self.cached_block_start + (self.cached_block.len() as u64)
                {
                    let rel = (off - self.cached_block_start) as usize;
                    return Ok(self.cached_block[rel..rel + len].to_vec());
                }
                use std::io::{Read, Seek, SeekFrom};
                let f = self.file.as_mut().ok_or("File handle missing")?;
                let block_len = ((total - off) as usize).min(512 * 1024).max(len);
                f.seek(SeekFrom::Start(off))
                    .map_err(|e| format!("UDP seek 失败: {}", e))?;
                self.cached_block.resize(block_len, 0);
                f.read_exact(&mut self.cached_block)
                    .map_err(|e| format!("UDP 读取分片失败: {}", e))?;
                self.cached_block_start = off;
                Ok(self.cached_block[..len].to_vec())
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

/// High-speed reliable AES-256-GCM UDP streaming sender (v0.37.0: zero Windows 15.6ms timer stall, 512-pkt window!)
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

    let ack_pkt = encode_ctrl_packet(&file_key, &transfer_uuid, PKT_PUNCH_ACK, b"ok");
    let cancel_pkt = encode_ctrl_packet(&file_key, &transfer_uuid, PKT_CANCEL, b"stop");
    let pause_pkt = encode_ctrl_packet(&file_key, &transfer_uuid, PKT_PAUSE, b"p");
    let resume_pkt = encode_ctrl_packet(&file_key, &transfer_uuid, PKT_RESUME, b"r");
    let fin_pkt = encode_ctrl_packet(
        &file_key,
        &transfer_uuid,
        PKT_FIN,
        &total_chunks.to_be_bytes(),
    );

    loop {
        // Handle Pause / Stop immediately and notify peer directly over UDP too!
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
                    let _ = sock.send_to(&pause_pkt, peer_addr).await;
                    on_progress(confirmed_bytes, 0, "paused");
                    if ctrl_rx.changed().await.is_err() {
                        return Err("传输已停止".to_string());
                    }
                    if *ctrl_rx.borrow() == TransferControl::Running {
                        let _ = sock.send_to(&resume_pkt, peer_addr).await;
                    }
                    last_peer_activity = Instant::now();
                }
            }
        }

        // 1. Transmit burst until window is full (NO artificial Windows timer sleep between bursts!)
        let mut burst_sent = 0usize;
        while burst_sent < 64 {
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

        if next_to_send >= total_chunks && last_fin_sent.elapsed() >= Duration::from_millis(90) {
            let _ = sock.send_to(&fin_pkt, peer_addr).await;
            last_fin_sent = Instant::now();
        }

        // 2. Non-blocking drain of ALL ready SACK/DONE_ACK packets first!
        let mut processed_any = false;
        let mut done_outcome: Option<Result<UdpSendOutcome, String>> = None;

        let handle_pkt = |n: usize,
                          from: SocketAddr,
                          buf: &[u8],
                          base_contig: &mut u32,
                          in_flight: &mut HashMap<u32, Instant>,
                          confirmed_bytes: &mut u64,
                          retransmit_queue: &mut Vec<u32>,
                          window_pkts: &mut usize,
                          consecutive_clean_sacks: &mut u32,
                          last_peer_activity: &mut Instant,
                          last_prog_report: &mut Instant,
                          on_progress: &mut F,
                          need_reply_ack: &mut Option<SocketAddr>|
         -> Option<Result<UdpSendOutcome, String>> {
            let (ptype, body) = decode_ctrl_packet(&file_key, &transfer_uuid, &buf[..n])?;
            *last_peer_activity = Instant::now();
            match ptype {
                PKT_PUNCH_PING => {
                    *need_reply_ack = Some(from);
                    None
                }
                PKT_SACK => {
                    if body.len() >= 18 {
                        let new_base = u32::from_be_bytes([body[0], body[1], body[2], body[3]]);
                        let rec_bytes = u64::from_be_bytes([
                            body[4], body[5], body[6], body[7], body[8], body[9], body[10], body[11],
                        ]);
                        let peer_spd =
                            u32::from_be_bytes([body[12], body[13], body[14], body[15]]) as u64;
                        let nack_cnt = u16::from_be_bytes([body[16], body[17]]) as usize;

                        if new_base > *base_contig {
                            *base_contig = new_base;
                            in_flight.retain(|&k, _| k >= *base_contig);
                        }
                        *confirmed_bytes = (*confirmed_bytes).max(rec_bytes).min(total_bytes);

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
                            if miss >= *base_contig
                                && miss < total_chunks
                                && !retransmit_queue.contains(&miss)
                            {
                                retransmit_queue.push(miss);
                                added_nacks += 1;
                            }
                        }

                        if added_nacks == 0 {
                            *consecutive_clean_sacks += 1;
                            if *consecutive_clean_sacks >= 2 {
                                *window_pkts = (*window_pkts + 24).min(MAX_WINDOW_PKTS);
                                *consecutive_clean_sacks = 0;
                            }
                        } else {
                            *consecutive_clean_sacks = 0;
                            *window_pkts = ((*window_pkts * 3) / 4).max(MIN_WINDOW_PKTS);
                        }

                        if last_prog_report.elapsed() >= Duration::from_millis(100) {
                            *last_prog_report = Instant::now();
                            let spd = if peer_spd > 0 {
                                peer_spd
                            } else {
                                (*confirmed_bytes as f64 / started.elapsed().as_secs_f64().max(0.05))
                                    as u64
                            };
                            on_progress(*confirmed_bytes, spd, "transferring");
                        }
                    }
                    None
                }
                PKT_DONE_ACK => {
                    if body.len() >= 11 {
                        let ok_flag = body[0] == 1;
                        let done_bytes = u64::from_be_bytes([
                            body[1], body[2], body[3], body[4], body[5], body[6], body[7], body[8],
                        ]);
                        let sha_len = u16::from_be_bytes([body[9], body[10]]) as usize;
                        let sha_end = (11 + sha_len).min(body.len());
                        let sha_str = String::from_utf8_lossy(&body[11..sha_end]).to_string();
                        let msg_str = if sha_end + 2 <= body.len() {
                            let mlen =
                                u16::from_be_bytes([body[sha_end], body[sha_end + 1]]) as usize;
                            let mend = (sha_end + 2 + mlen).min(body.len());
                            let s = String::from_utf8_lossy(&body[sha_end + 2..mend]).to_string();
                            if s.is_empty() {
                                None
                            } else {
                                Some(s)
                            }
                        } else {
                            None
                        };
                        if !ok_flag {
                            return Some(Err(msg_str
                                .unwrap_or_else(|| "接收方保存文件失败".to_string())));
                        }
                        if done_bytes == total_bytes
                            && (expected_sha256.is_empty()
                                || sha_str.eq_ignore_ascii_case(&expected_sha256))
                        {
                            return Some(Ok(UdpSendOutcome {
                                confirmed_bytes: done_bytes,
                                final_sha256: sha_str,
                                notice: msg_str,
                            }));
                        }
                    }
                    None
                }
                PKT_CANCEL => Some(Err("对方已停止接收".to_string())),
                _ => None,
            }
        };

        let mut need_reply_ack: Option<SocketAddr> = None;
        for _ in 0..64 {
            match sock.try_recv_from(&mut recv_buf) {
                Ok((n, from)) => {
                    processed_any = true;
                    if let Some(res) = handle_pkt(
                        n,
                        from,
                        &recv_buf,
                        &mut base_contig,
                        &mut in_flight,
                        &mut confirmed_bytes,
                        &mut retransmit_queue,
                        &mut window_pkts,
                        &mut consecutive_clean_sacks,
                        &mut last_peer_activity,
                        &mut last_prog_report,
                        &mut on_progress,
                        &mut need_reply_ack,
                    ) {
                        done_outcome = Some(res);
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        if let Some(target) = need_reply_ack.take() {
            let _ = sock.send_to(&ack_pkt, target).await;
        }
        if let Some(res) = done_outcome {
            return res;
        }

        // If window still has room to send right now, loop IMMEDIATELY without sleeping!
        let can_send_more = !retransmit_queue.is_empty()
            || (next_to_send < total_chunks && (next_to_send - base_contig) < window_pkts as u32);
        if can_send_more {
            if burst_sent >= 64 && !processed_any {
                tokio::task::yield_now().await;
            }
            continue;
        }

        // Window is full (or waiting for final DONE_ACK): wait asynchronously for incoming SACK/DONE_ACK or timeout
        tokio::select! {
            _ = ctrl_rx.changed() => continue,
            res = tokio::time::timeout(Duration::from_millis(35), sock.recv_from(&mut recv_buf)) => {
                match res {
                    Ok(Ok((n, from))) => {
                        if let Some(outcome) = handle_pkt(
                            n,
                            from,
                            &recv_buf,
                            &mut base_contig,
                            &mut in_flight,
                            &mut confirmed_bytes,
                            &mut retransmit_queue,
                            &mut window_pkts,
                            &mut consecutive_clean_sacks,
                            &mut last_peer_activity,
                            &mut last_prog_report,
                            &mut on_progress,
                            &mut need_reply_ack,
                        ) {
                            return outcome;
                        }
                        if let Some(target) = need_reply_ack.take() {
                            let _ = sock.send_to(&ack_pkt, target).await;
                        }
                    }
                    Ok(Err(_)) => continue,
                    Err(_) => {
                        let now = Instant::now();
                        let mut timed_out = Vec::new();
                        for (&idx, &sent_at) in &in_flight {
                            if idx >= base_contig && now.duration_since(sent_at) > Duration::from_millis(320) {
                                timed_out.push(idx);
                            }
                        }
                        if !timed_out.is_empty() {
                            timed_out.sort_unstable();
                            for idx in timed_out.into_iter().take(48) {
                                if !retransmit_queue.contains(&idx) {
                                    retransmit_queue.push(idx);
                                    in_flight.insert(idx, now);
                                }
                            }
                            window_pkts = ((window_pkts * 3) / 4).max(MIN_WINDOW_PKTS);
                        }
                    }
                }
            }
        }

        if last_peer_activity.elapsed() > Duration::from_secs(16) {
            return Err("UDP P2P 直连超时（网络中断）".to_string());
        }
    }
}

/// High-speed reliable AES-256-GCM UDP streaming receiver (v0.37.0):
/// - Batch drains kernel 4MB UDP buffer via `try_recv_from`
/// - Coalesces sequential chunks in RAM and writes sequentially in 256 KB blocks (zero random 1180B disk stalls!)
/// - Continues responding to late `PUNCH_PING` packets so peer NEVER deadlocks!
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
    use std::io::{BufWriter, Write};

    let total_chunks = total_bytes.div_ceil(UDP_CHUNK_SIZE as u64).max(1) as u32;
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&file_key));

    let raw_file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(temp_file_path)
        .map_err(|e| format!("UDP 创建接收缓存文件失败: {}", e))?;
    let mut writer = BufWriter::with_capacity(512 * 1024, raw_file);
    let mut hasher = Sha256::new();

    // Sequential write frontier: out-of-order packets sit in `reorder_buf` until `write_cursor` catches up!
    // Incremental SHA-256 is computed on the fly -> ZERO second disk read pass after download!
    let mut reorder_buf: BTreeMap<u32, Vec<u8>> = BTreeMap::new();
    let mut received_set: Vec<bool> = vec![false; total_chunks as usize];
    let mut write_cursor: u32 = 0;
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

    let build_sack = |base: u32,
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

    let ack_pkt = encode_ctrl_packet(&file_key, &transfer_uuid, PKT_PUNCH_ACK, b"ok");
    let cancel_pkt = encode_ctrl_packet(&file_key, &transfer_uuid, PKT_CANCEL, b"stop");

    // Send initial SACK(0) so sender knows receiver is ready immediately
    let init_sack = build_sack(0, 0, 0, 0, &received_set);
    let _ = sock.send_to(&init_sack, active_peer).await;

    while write_cursor < total_chunks {
        let mut got_fin = false;
        let mut need_punch_ack = false;

        // Wait for at least 1 packet (or 30ms timeout for periodic SACK)
        let first_pkt = tokio::select! {
            _ = cancel_rx.recv() => {
                for _ in 0..3 {
                    let _ = sock.send_to(&cancel_pkt, active_peer).await;
                }
                return Err("传输已停止".to_string());
            }
            res = tokio::time::timeout(Duration::from_millis(30), sock.recv_from(&mut recv_buf)) => res,
        };

        let mut process_one = |n: usize, from: SocketAddr, buf: &[u8]| -> Result<bool, String> {
            if let Some((chunk_idx, plain)) = decode_data_packet(&cipher, &transfer_uuid, &buf[..n])
            {
                active_peer = from;
                last_activity = Instant::now();
                if chunk_idx < total_chunks && !received_set[chunk_idx as usize] {
                    received_set[chunk_idx as usize] = true;
                    received_count += 1;
                    received_bytes = (received_bytes + plain.len() as u64).min(total_bytes);
                    if chunk_idx > highest_seen {
                        highest_seen = chunk_idx;
                    }
                    if chunk_idx == write_cursor {
                        hasher.update(&plain);
                        writer
                            .write_all(&plain)
                            .map_err(|e| format!("UDP 顺序写盘失败: {}", e))?;
                        write_cursor += 1;
                        while let Some(next_plain) = reorder_buf.remove(&write_cursor) {
                            hasher.update(&next_plain);
                            writer
                                .write_all(&next_plain)
                                .map_err(|e| format!("UDP 顺序写盘失败: {}", e))?;
                            write_cursor += 1;
                        }
                    } else {
                        reorder_buf.insert(chunk_idx, plain);
                    }
                    pkts_since_sack += 1;
                }
            } else if let Some((ptype, _)) =
                decode_ctrl_packet(&file_key, &transfer_uuid, &buf[..n])
            {
                active_peer = from;
                last_activity = Instant::now();
                match ptype {
                    PKT_PUNCH_PING => need_punch_ack = true,
                    PKT_CANCEL => return Err("发送方已停止传输".to_string()),
                    PKT_FIN => got_fin = true,
                    _ => {}
                }
            }
            Ok(write_cursor >= total_chunks)
        };

        match first_pkt {
            Ok(Ok((n, from))) => {
                let mut all_written = process_one(n, from, &recv_buf)?;
                // Batch-drain up to 96 more buffered packets without awaiting!
                for _ in 0..96 {
                    if all_written {
                        break;
                    }
                    match sock.try_recv_from(&mut recv_buf) {
                        Ok((n2, from2)) => {
                            all_written = process_one(n2, from2, &recv_buf)?;
                        }
                        Err(_) => break,
                    }
                }
            }
            Ok(Err(_)) => continue,
            Err(_) => {}
        }

        if need_punch_ack {
            let _ = sock.send_to(&ack_pkt, active_peer).await;
        }

        if got_fin || pkts_since_sack >= 32 || last_sack_sent.elapsed() >= Duration::from_millis(28)
        {
            let spd = (received_bytes as f64 / started.elapsed().as_secs_f64().max(0.05)) as u64;
            let scan_hi = if got_fin {
                total_chunks.saturating_sub(1)
            } else {
                highest_seen.max(write_cursor)
            };
            let pkt = build_sack(
                write_cursor,
                scan_hi,
                received_bytes,
                spd.min(u32::MAX as u64) as u32,
                &received_set,
            );
            let _ = sock.send_to(&pkt, active_peer).await;
            pkts_since_sack = 0;
            last_sack_sent = Instant::now();
            if last_prog_cb.elapsed() >= Duration::from_millis(100) {
                last_prog_cb = Instant::now();
                on_progress(received_bytes, spd);
            }
        }

        if last_activity.elapsed() > Duration::from_secs(16) {
            return Err("UDP P2P 接收超时".to_string());
        }
    }

    writer
        .flush()
        .map_err(|e| format!("UDP 刷盘失败: {}", e))?;
    drop(writer);
    let _ = received_count;
    let sha = hex::encode(hasher.finalize());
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
    for i in 0..5 {
        let _ = sock.send_to(&pkt, peer_addr).await;
        if i < 4 {
            tokio::time::sleep(Duration::from_millis(40)).await;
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

        let mut resp = vec![0u8; 32];
        resp[0..2].copy_from_slice(&0x0101u16.to_be_bytes());
        resp[2..4].copy_from_slice(&12u16.to_be_bytes());
        resp[4..8].copy_from_slice(&STUN_MAGIC_COOKIE.to_be_bytes());
        resp[8..20].copy_from_slice(&tx_id);
        resp[20..22].copy_from_slice(&0x0020u16.to_be_bytes());
        resp[22..24].copy_from_slice(&8u16.to_be_bytes());
        resp[24] = 0x00;
        resp[25] = 0x01;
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

        let mut bad = ping.clone();
        bad[25] ^= 0xFF;
        assert!(decode_ctrl_packet(&key, &uuid, &bad).is_none());
    }

    #[tokio::test]
    async fn test_loopback_udp_hole_punch_and_reliable_stream() {
        let sock_a = Arc::new(bind_tuned_udp_socket().unwrap());
        let sock_b = Arc::new(bind_tuned_udp_socket().unwrap());
        let port_a = sock_a.local_addr().unwrap().port();
        let port_b = sock_b.local_addr().unwrap().port();
        let cands_b = [format!("127.0.0.1:{}", port_b)];
        let cands_a = [format!("127.0.0.1:{}", port_a)];
        let key = [0x5Au8; 32];
        let uuid = *uuid::Uuid::new_v4().as_bytes();
        let (_tx, rx1) = watch::channel(TransferControl::Running);
        let rx2 = rx1.clone();

        let sa = sock_a.clone();
        let sb = sock_b.clone();
        let (res_a, res_b) = tokio::join!(
            punch_udp_tunnel(&sa, &key, &uuid, &cands_b, 1500, rx1),
            punch_udp_tunnel(&sb, &key, &uuid, &cands_a, 1500, rx2)
        );
        let peer_for_a = res_a.expect("A should bidirectionally punch B");
        let peer_for_b = res_b.expect("B should bidirectionally punch A");

        let data: Vec<u8> = (0..512_000usize).map(|i| (i % 251) as u8).collect();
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
            UdpSource::Memory(Arc::new(data)),
            expected_sha.clone(),
            crx,
            |_, _, _| {},
        )
        .await
        .unwrap();

        let (recv_sha, recv_written) = recv_task.await.unwrap();
        assert_eq!(outcome.confirmed_bytes, 512_000);
        assert_eq!(recv_written, 512_000);
        assert_eq!(recv_sha, expected_sha);
        assert_eq!(outcome.final_sha256, expected_sha);
        let _ = std::fs::remove_file(&tmp_path);
    }
}
