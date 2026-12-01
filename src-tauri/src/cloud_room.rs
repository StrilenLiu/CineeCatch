use crate::{
    capture::{write_image_clipboard_internal, write_text_clipboard_internal},
    p2p::{
        resolve_default_save_dir, unique_dest_path_pub, P2pState, TransferProgressPayload,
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
    collections::HashMap,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter};
use tokio::sync::watch;

// 256 KB binary chunks (no Base64 bloat! Fits comfortably under 1MB broker packet cap)
const CHUNK_RAW_BYTES: usize = 256 * 1024;
const MAGIC_JSON_FRAME: u8 = 0xCC;
const MAGIC_BIN_CHUNK: u8 = 0xCB;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudPeer {
    pub device_id: String,
    pub device_name: String,
    pub os: String,
    pub last_seen_secs: u64,
}

#[derive(Debug)]
struct CloudPeerEntry {
    pub device_id: String,
    pub device_name: String,
    pub os: String,
    pub last_seen: Instant,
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
    },
    #[serde(rename = "chunk_end")]
    ChunkEnd {
        transfer_id: String,
        target_id: Option<String>,
        sender_id: String,
    },
    #[serde(rename = "chunk_cancel")]
    ChunkCancel {
        transfer_id: String,
        sender_id: String,
    },
}

struct IncomingAssembly {
    sender_name: String,
    kind: String,
    file_name: String,
    total_bytes: u64,
    total_chunks: u32,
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
    active_cancels: RwLock<HashMap<String, watch::Sender<bool>>>,
    cancelled_ids: RwLock<Vec<String>>,
    app_handle: AppHandle,
    p2p_state: Arc<P2pState>,
    settings_state: Arc<SettingsState>,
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

fn encrypt_raw_bytes(magic: u8, key_bytes: &[u8; 32], plaintext: &[u8]) -> Result<Vec<u8>, String> {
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
    // Backward compatibility with v0.2.0 unprefixed packets (assume JSON frame)
    let (magic, rest) = if packet[0] == MAGIC_JSON_FRAME || packet[0] == MAGIC_BIN_CHUNK {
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

/// Binary chunk plaintext layout:
/// [16 bytes transfer_uuid] [16 bytes sender_uuid] [4 bytes chunk_index BE] [raw_slice...]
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
            active_cancels: RwLock::new(HashMap::new()),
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

    pub fn is_connected_with_peers(&self) -> bool {
        *self.connected.read() && !self.peers.read().is_empty()
    }

    pub fn trigger_cancel(&self, transfer_id: &str) -> bool {
        {
            let mut c = self.cancelled_ids.write();
            c.push(transfer_id.to_string());
            if c.len() > 40 {
                c.remove(0);
            }
        }
        let had_sender = if let Some(tx) = self.active_cancels.write().remove(transfer_id) {
            let _ = tx.send(true);
            true
        } else {
            false
        };

        // Also notify remote peer to drop assembly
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
        peers_map.retain(|_, p| now.duration_since(p.last_seen) < Duration::from_secs(35));

        let mut peers: Vec<CloudPeer> = peers_map
            .values()
            .map(|p| CloudPeer {
                device_id: p.device_id.clone(),
                device_name: p.device_name.clone(),
                os: p.os.clone(),
                last_seen_secs: now.duration_since(p.last_seen).as_secs(),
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
        mqttoptions.set_keep_alive(Duration::from_secs(15));
        mqttoptions.set_clean_session(true);
        mqttoptions.set_inflight(32);
        mqttoptions.set_max_packet_size(1024 * 1024, 1024 * 1024);
        mqttoptions.set_transport(build_rustls_transport(is_wss));

        // Larger bounded channel (256) so burst chunk publishing never stalls the eventloop
        let (client, mut eventloop) = AsyncClient::new(mqttoptions, 256);
        let (stop_tx, mut stop_rx) = watch::channel(false);

        *self.session.write() = Some(ActiveSession {
            client: client.clone(),
            topic: topic.clone(),
            cipher_key,
            stop_tx,
        });

        client
            .subscribe(&topic, QoS::AtLeastOnce)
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
                        let (my_id, my_name, my_os) = {
                            let p = hb_state.p2p_state.profile.read();
                            (p.device_id.clone(), p.device_name.clone(), p.os.clone())
                        };
                        let env = RoomEnvelope::Presence {
                            sender_id: my_id,
                            sender_name: my_name,
                            os: my_os,
                            reply_needed: true,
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
                                let _ = loop_client.subscribe(&loop_topic, QoS::AtLeastOnce).await;

                                let (my_id, my_name, my_os) = {
                                    let p = loop_state.p2p_state.profile.read();
                                    (p.device_id.clone(), p.device_name.clone(), p.os.clone())
                                };
                                if let Ok(pkt) = encrypt_envelope(
                                    &cipher_key,
                                    &RoomEnvelope::Presence {
                                        sender_id: my_id,
                                        sender_name: my_name,
                                        os: my_os,
                                        reply_needed: true,
                                    },
                                ) {
                                    let _ = loop_client.publish(&loop_topic, QoS::AtLeastOnce, false, pkt).await;
                                }
                                loop_state.emit_status();
                            }
                            Ok(Event::Incoming(Incoming::Publish(p))) => {
                                if let Ok((magic, plain)) = decrypt_raw_bytes(&cipher_key, &p.payload) {
                                    if magic == MAGIC_BIN_CHUNK {
                                        handle_binary_chunk(&loop_state, &plain, &mut assemblies);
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
                                assemblies.retain(|_, a| a.started_at.elapsed() < Duration::from_secs(240));
                            }
                            Ok(_) => {}
                            Err(err) => {
                                *loop_state.connected.write() = false;
                                *loop_state.connecting.write() = true;
                                *loop_state.last_error.write() = Some(format!("Reconnecting: {}", err));
                                loop_state.emit_status();
                                tokio::time::sleep(Duration::from_secs(2)).await;
                            }
                        }
                    }
                }
            }
        });

        Ok(self.get_status())
    }

    pub async fn send_text(
        &self,
        text: String,
        target_id: Option<String>,
        target_label: String,
    ) -> Result<(), String> {
        let (client, topic, cipher_key) = {
            let guard = self.session.read();
            let sess = guard
                .as_ref()
                .ok_or_else(|| "请先连接跨网加密口令房间".to_string())?;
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
        let size_bytes = text.len() as u64;
        let summary: String = text.chars().take(120).collect();

        *self.p2p_state.last_synced_clipboard.write() = text.clone();

        let env = RoomEnvelope::ClipboardText {
            transfer_id: transfer_id.clone(),
            target_id,
            sender_id: my_id,
            sender_name: my_name,
            text: text.clone(),
        };
        let pkt = encrypt_envelope(&cipher_key, &env)?;
        tokio::time::timeout(
            Duration::from_secs(10),
            client.publish(&topic, QoS::AtLeastOnce, false, pkt),
        )
        .await
        .map_err(|_| "跨网发送超时，请重试".to_string())?
        .map_err(|e| format!("跨网发送失败: {}", e))?;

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
            size_bytes,
        });

        Ok(())
    }

    pub async fn send_binary_chunked(
        &self,
        kind: &str,
        file_name: String,
        raw_bytes: Vec<u8>,
        image_preview_data_url: Option<String>,
        local_file_path: Option<String>,
        target_id: Option<String>,
        target_label: String,
    ) -> Result<(), String> {
        let (client, topic, cipher_key) = {
            let guard = self.session.read();
            let sess = guard
                .as_ref()
                .ok_or_else(|| "请先连接跨网加密口令房间".to_string())?;
            (sess.client.clone(), sess.topic.clone(), sess.cipher_key)
        };
        if !*self.connected.read() {
            return Err("跨网加密通道正在重连，请稍候再试".to_string());
        }

        let total_bytes = raw_bytes.len() as u64;
        if total_bytes > 80 * 1024 * 1024 {
            return Err("跨网加密公共通道单次建议传输 80MB 以内文件".to_string());
        }

        let (my_id, my_name) = {
            let prof = self.p2p_state.profile.read();
            (prof.device_id.clone(), prof.device_name.clone())
        };
        let sender_uuid = uuid::Uuid::parse_str(&my_id).unwrap_or_else(|_| uuid::Uuid::new_v4());
        let transfer_uuid = uuid::Uuid::new_v4();
        let transfer_id = transfer_uuid.to_string();

        let (cancel_tx, mut cancel_rx) = watch::channel(false);
        self.active_cancels
            .write()
            .insert(transfer_id.clone(), cancel_tx);

        let chunks: Vec<&[u8]> = raw_bytes.chunks(CHUNK_RAW_BYTES).collect();
        let total_chunks = chunks.len().max(1) as u32;
        let started = Instant::now();

        let _ = self.app_handle.emit(
            "p2p://progress",
            TransferProgressPayload {
                transfer_id: transfer_id.clone(),
                file_name: file_name.clone(),
                direction: "outgoing".to_string(),
                transferred_bytes: 0,
                total_bytes,
                percent: 1.0,
                speed_bps: 0,
                status: "transferring".to_string(),
            },
        );

        // 1. Send ChunkStart
        let start_env = RoomEnvelope::ChunkStart {
            transfer_id: transfer_id.clone(),
            target_id: target_id.clone(),
            sender_id: my_id.clone(),
            sender_name: my_name,
            kind: kind.to_string(),
            file_name: file_name.clone(),
            total_bytes,
            total_chunks,
        };
        if let Err(e) = tokio::time::timeout(
            Duration::from_secs(12),
            client.publish(
                &topic,
                QoS::AtLeastOnce,
                false,
                encrypt_envelope(&cipher_key, &start_env)?,
            ),
        )
        .await
        {
            self.active_cancels.write().remove(&transfer_id);
            return Err(format!("启动传输超时: {}", e));
        }

        // 2. Stream compact binary encrypted chunks (zero Base64 overhead!)
        let mut sent_bytes: u64 = 0;
        for (idx, slice) in chunks.iter().enumerate() {
            if *cancel_rx.borrow() {
                self.active_cancels.write().remove(&transfer_id);
                let _ = self.app_handle.emit(
                    "p2p://progress",
                    TransferProgressPayload {
                        transfer_id,
                        file_name,
                        direction: "outgoing".to_string(),
                        transferred_bytes: sent_bytes,
                        total_bytes,
                        percent: 0.0,
                        speed_bps: 0,
                        status: "cancelled".to_string(),
                    },
                );
                return Err("传输已取消".to_string());
            }

            let pkt = encrypt_binary_chunk(
                &cipher_key,
                &transfer_uuid,
                &sender_uuid,
                idx as u32,
                slice,
            )?;

            let pub_fut = client.publish(&topic, QoS::AtLeastOnce, false, pkt);
            tokio::select! {
                _ = cancel_rx.changed() => {
                    self.active_cancels.write().remove(&transfer_id);
                    let _ = self.app_handle.emit(
                        "p2p://progress",
                        TransferProgressPayload {
                            transfer_id,
                            file_name,
                            direction: "outgoing".to_string(),
                            transferred_bytes: sent_bytes,
                            total_bytes,
                            percent: 0.0,
                            speed_bps: 0,
                            status: "cancelled".to_string(),
                        },
                    );
                    return Err("传输已取消".to_string());
                }
                res = tokio::time::timeout(Duration::from_secs(15), pub_fut) => {
                    match res {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) => {
                            self.active_cancels.write().remove(&transfer_id);
                            return Err(format!("发送加密分片失败: {}", e));
                        }
                        Err(_) => {
                            self.active_cancels.write().remove(&transfer_id);
                            return Err("网络拥塞导致分片超时，可点击重试".to_string());
                        }
                    }
                }
            }

            sent_bytes += slice.len() as u64;
            let elapsed = started.elapsed().as_secs_f64().max(0.05);
            let speed_bps = (sent_bytes as f64 / elapsed) as u64;
            let percent = if total_bytes > 0 {
                (sent_bytes as f32 / total_bytes as f32 * 100.0).min(99.5)
            } else {
                100.0
            };
            let _ = self.app_handle.emit(
                "p2p://progress",
                TransferProgressPayload {
                    transfer_id: transfer_id.clone(),
                    file_name: file_name.clone(),
                    direction: "outgoing".to_string(),
                    transferred_bytes: sent_bytes,
                    total_bytes,
                    percent,
                    speed_bps,
                    status: "transferring".to_string(),
                },
            );
        }

        // 3. Send ChunkEnd
        let end_env = RoomEnvelope::ChunkEnd {
            transfer_id: transfer_id.clone(),
            target_id,
            sender_id: my_id,
        };
        let _ = tokio::time::timeout(
            Duration::from_secs(12),
            client.publish(
                &topic,
                QoS::AtLeastOnce,
                false,
                encrypt_envelope(&cipher_key, &end_env)?,
            ),
        )
        .await;

        self.active_cancels.write().remove(&transfer_id);
        let elapsed = started.elapsed().as_secs_f64().max(0.05);
        let _ = self.app_handle.emit(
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

        self.p2p_state.push_history_pub(TransferRecord {
            id: transfer_id,
            timestamp: Local::now().format("%H:%M:%S").to_string(),
            direction: "outgoing".to_string(),
            peer_name: format!("{} (跨网)", target_label),
            kind: kind.to_string(),
            summary: if kind == "image" {
                "Image".to_string()
            } else {
                file_name
            },
            text_content: None,
            image_base64: image_preview_data_url,
            file_path: local_file_path,
            size_bytes: total_bytes,
        });

        Ok(())
    }
}

fn handle_binary_chunk(
    state: &Arc<CloudRoomState>,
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

    if let Some(asm) = assemblies.get_mut(&transfer_uuid) {
        if !asm.received_chunks.contains_key(&chunk_index) {
            asm.received_bytes += data.len() as u64;
            asm.received_chunks.insert(chunk_index, data.to_vec());

            let elapsed = asm.started_at.elapsed().as_secs_f64().max(0.05);
            let speed_bps = (asm.received_bytes as f64 / elapsed) as u64;
            let percent = if asm.total_bytes > 0 {
                (asm.received_bytes as f32 / asm.total_bytes as f32 * 100.0).min(99.5)
            } else {
                100.0
            };
            let _ = state.app_handle.emit(
                "p2p://progress",
                TransferProgressPayload {
                    transfer_id: transfer_uuid,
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
}

async fn handle_decrypted_envelope(
    state: &Arc<CloudRoomState>,
    client: &AsyncClient,
    topic: &str,
    cipher_key: &[u8; 32],
    env: RoomEnvelope,
    assemblies: &mut HashMap<String, IncomingAssembly>,
) {
    let (my_id, my_name, my_os, auto_apply, save_dir) = {
        let p = state.p2p_state.profile.read();
        (
            p.device_id.clone(),
            p.device_name.clone(),
            p.os.clone(),
            p.auto_apply_clipboard,
            p.save_dir.clone(),
        )
    };

    match env {
        RoomEnvelope::Presence {
            sender_id,
            sender_name,
            os,
            reply_needed,
        } => {
            if sender_id == my_id {
                return;
            }
            let is_new = {
                let mut peers = state.peers.write();
                let existed = peers.contains_key(&sender_id);
                peers.insert(
                    sender_id.clone(),
                    CloudPeerEntry {
                        device_id: sender_id,
                        device_name: sender_name,
                        os,
                        last_seen: Instant::now(),
                    },
                );
                !existed
            };

            if reply_needed {
                let reply = RoomEnvelope::Presence {
                    sender_id: my_id,
                    sender_name: my_name,
                    os: my_os,
                    reply_needed: false,
                };
                if let Ok(pkt) = encrypt_envelope(cipher_key, &reply) {
                    let _ = client.publish(topic, QoS::AtMostOnce, false, pkt).await;
                }
            }
            if is_new {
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
        } => {
            if sender_id == my_id {
                return;
            }
            if let Some(ref tid) = target_id {
                if tid != &my_id {
                    return;
                }
            }
            let size_bytes = text.len() as u64;
            *state.p2p_state.last_synced_clipboard.write() = text.clone();
            if auto_apply {
                let _ = write_text_clipboard_internal(&state.app_handle, &text);
            }
            let summary: String = text.chars().take(120).collect();
            state.p2p_state.push_history_pub(TransferRecord {
                id: transfer_id,
                timestamp: Local::now().format("%H:%M:%S").to_string(),
                direction: "incoming".to_string(),
                peer_name: format!("{} (跨网)", sender_name),
                kind: "text".to_string(),
                summary,
                text_content: Some(text),
                image_base64: None,
                file_path: None,
                size_bytes,
            });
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
        } => {
            if sender_id == my_id {
                return;
            }
            if let Some(ref tid) = target_id {
                if tid != &my_id {
                    return;
                }
            }
            assemblies.insert(
                transfer_id.clone(),
                IncomingAssembly {
                    sender_name,
                    kind,
                    file_name: file_name.clone(),
                    total_bytes,
                    total_chunks,
                    received_chunks: HashMap::new(),
                    received_bytes: 0,
                    started_at: Instant::now(),
                },
            );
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

        RoomEnvelope::ChunkCancel {
            transfer_id,
            sender_id,
        } => {
            if sender_id == my_id {
                return;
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
        } => {
            if sender_id == my_id {
                return;
            }
            if let Some(ref tid) = target_id {
                if tid != &my_id {
                    return;
                }
            }
            if let Some(mut asm) = assemblies.remove(&transfer_id) {
                let mut full_data = Vec::with_capacity(asm.total_bytes as usize);
                for idx in 0..asm.total_chunks {
                    if let Some(part) = asm.received_chunks.remove(&idx) {
                        full_data.extend_from_slice(&part);
                    }
                }

                let elapsed = asm.started_at.elapsed().as_secs_f64().max(0.05);
                let _ = state.app_handle.emit(
                    "p2p://progress",
                    TransferProgressPayload {
                        transfer_id: transfer_id.clone(),
                        file_name: asm.file_name.clone(),
                        direction: "incoming".to_string(),
                        transferred_bytes: full_data.len() as u64,
                        total_bytes: full_data.len() as u64,
                        percent: 100.0,
                        speed_bps: (full_data.len() as f64 / elapsed) as u64,
                        status: "completed".to_string(),
                    },
                );

                if asm.kind == "image" {
                    let b64 = BASE64.encode(&full_data);
                    let data_url = format!("data:image/png;base64,{}", b64);
                    if auto_apply {
                        let _ = write_image_clipboard_internal(&state.app_handle, &data_url);
                    }
                    state.p2p_state.push_history_pub(TransferRecord {
                        id: transfer_id,
                        timestamp: Local::now().format("%H:%M:%S").to_string(),
                        direction: "incoming".to_string(),
                        peer_name: format!("{} (跨网)", asm.sender_name),
                        kind: "image".to_string(),
                        summary: "Image".to_string(),
                        text_content: None,
                        image_base64: Some(data_url),
                        file_path: None,
                        size_bytes: full_data.len() as u64,
                    });
                } else {
                    let mut dir = PathBuf::from(&save_dir);
                    if tokio::fs::create_dir_all(&dir).await.is_err() {
                        dir = resolve_default_save_dir(&state.app_handle);
                        let _ = tokio::fs::create_dir_all(&dir).await;
                    }
                    let safe_name: String = asm
                        .file_name
                        .chars()
                        .map(|c| match c {
                            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
                            _ => c,
                        })
                        .collect();
                    let dest = unique_dest_path_pub(&dir, &safe_name);
                    if tokio::fs::write(&dest, &full_data).await.is_ok() {
                        let saved_str = dest.to_string_lossy().to_string();
                        state.p2p_state.push_history_pub(TransferRecord {
                            id: transfer_id,
                            timestamp: Local::now().format("%H:%M:%S").to_string(),
                            direction: "incoming".to_string(),
                            peer_name: format!("{} (跨网)", asm.sender_name),
                            kind: "file".to_string(),
                            summary: safe_name,
                            text_content: None,
                            image_base64: None,
                            file_path: Some(saved_str),
                            size_bytes: full_data.len() as u64,
                        });
                    }
                }
            }
        }
    }
}

#[tauri::command]
pub fn cloud_get_status(cloud: tauri::State<'_, Arc<CloudRoomState>>) -> CloudRoomStatus {
    cloud.get_status()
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
    if kind == "text" {
        let t = text.unwrap_or_default();
        if t.trim().is_empty() {
            return Err("待发送文本为空".to_string());
        }
        cloud.send_text(t, target_id, target_label).await
    } else {
        let img_str = image_base64.unwrap_or_default();
        let clean = if let Some(idx) = img_str.find("base64,") {
            &img_str[idx + 7..]
        } else {
            img_str.as_str()
        };
        let raw_bytes = BASE64
            .decode(clean.trim())
            .map_err(|e| format!("Base64 解码失败: {}", e))?;
        let data_url = if img_str.starts_with("data:image/") {
            img_str
        } else {
            format!("data:image/png;base64,{}", clean.trim())
        };
        cloud
            .send_binary_chunked(
                "image",
                format!("CineeCatch_{}.png", Local::now().format("%H%M%S")),
                raw_bytes,
                Some(data_url),
                None,
                target_id,
                target_label,
            )
            .await
    }
}

#[tauri::command]
pub async fn cloud_send_file(
    cloud: tauri::State<'_, Arc<CloudRoomState>>,
    file_path: String,
    target_id: Option<String>,
    target_label: String,
) -> Result<(), String> {
    let path = PathBuf::from(&file_path);
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file.bin")
        .to_string();
    let raw_bytes = tokio::fs::read(&path)
        .await
        .map_err(|e| format!("读取文件失败: {}", e))?;

    cloud
        .send_binary_chunked(
            "file",
            file_name,
            raw_bytes,
            None,
            Some(file_path),
            target_id,
            target_label,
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
        };
        let enc = encrypt_envelope(&key, &env).unwrap();
        let (magic, plain) = decrypt_raw_bytes(&key, &enc).unwrap();
        assert_eq!(magic, MAGIC_JSON_FRAME);
        let dec: RoomEnvelope = serde_json::from_slice(&plain).unwrap();
        match dec {
            RoomEnvelope::ClipboardText { text, .. } => assert_eq!(text, "妙捕跨网加密测试 123"),
            _ => panic!("unexpected variant"),
        }

        let u1 = uuid::Uuid::new_v4();
        let u2 = uuid::Uuid::new_v4();
        let bin = encrypt_binary_chunk(&key, &u1, &u2, 7, b"hello-binary").unwrap();
        let (bmagic, bplain) = decrypt_raw_bytes(&key, &bin).unwrap();
        assert_eq!(bmagic, MAGIC_BIN_CHUNK);
        assert_eq!(&bplain[36..], b"hello-binary");
    }
}
