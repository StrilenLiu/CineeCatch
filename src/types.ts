export type TabKey = "capture" | "whiteboard" | "ocr" | "airsync";
export type LangCode = "zh" | "en";
export type ThemeMode = "dark" | "light" | "system";
export type BoardBackground = "dots" | "grid" | "white" | "dark";

export interface PlatformInfo {
  os: string;
  arch: string;
  is_mobile: boolean;
  supports_screen_capture: boolean;
  supports_global_shortcut: boolean;
}

export interface AppSettings {
  close_action: "minimize_to_tray" | "quit";
  auto_start?: boolean;
  start_minimized: boolean;
  enable_system_notifications?: boolean;
  capture_shortcut: string;
  hide_main_on_capture: boolean;
  default_image_format: "png" | "jpg" | "webp";
  default_board_bg: BoardBackground;
  board_export_pure_bg?: boolean;
  language: LangCode;
  theme: ThemeMode;
  ui_mode?: "standard" | "compact";
  saved_room_passphrase: string;
  relay_endpoint: string;
  device_name?: string;
  pin_code?: string;
  save_dir?: string;
  auto_apply_clipboard?: boolean;
  auto_sync_clipboard?: boolean;
  lan_only_mode?: boolean;
  custom_relay_provider?:
    | "none"
    | "cloudflare_r2"
    | "aliyun_oss"
    | "aws_s3"
    | "backblaze_b2"
    | "s3_custom";
  custom_s3_endpoint?: string;
  custom_s3_bucket?: string;
  custom_s3_region?: string;
  custom_s3_access_key?: string;
  custom_s3_secret_key?: string;
  max_history_display?: number;
  hide_offline_peers?: boolean;
  quick_ocr_popup?: boolean;
  capture_monitor_id?: number | null;
  file_picker_mode?: "builtin" | "system";
  last_launched_version?: string;
}

export interface BatchVerifyResult {
  supported: boolean;
  ok: boolean;
  expected_count: number;
  verified_count: number;
  missing_indices: number[];
  mismatched_indices: number[];
}

export interface AppCacheStats {
  total_bytes: number;
  file_count: number;
  resume_bytes: number;
  staged_bytes: number;
  inbox_bytes: number;
  legacy_resume_bytes: number;
}

export interface FsQuickRoot {
  label: string;
  path: string;
  kind: string;
}

export interface FsBrowserEntry {
  name: string;
  path: string;
  is_dir: boolean;
  size_bytes: number;
  modified: string;
}

export interface FsDirListing {
  current_path: string;
  parent_path: string | null;
  entries: FsBrowserEntry[];
}

export interface LiveClipboardState {
  kind: "empty" | "text" | "html" | "image" | "files";
  source_device: string;
  sync_state: "local" | "auto_synced" | "received" | "pushed";
  summary: string;
  text_preview?: string | null;
  html_content?: string | null;
  image_base64?: string | null;
  file_names: string[];
  file_paths: string[];
  size_bytes: number;
  updated_at: string;
}

export interface CloudPeer {
  device_id: string;
  device_name: string;
  os: string;
  last_seen_secs: number;
  peer_checked_me?: boolean;
  online?: boolean;
}

export interface CloudRoomStatus {
  connected: boolean;
  connecting: boolean;
  room_masked: string;
  relay_endpoint: string;
  error?: string | null;
  peers: CloudPeer[];
}

export interface MonitorInfo {
  id: number;
  name: string;
  x: number;
  y: number;
  width: number;
  height: number;
  scale_factor: number;
  is_primary: boolean;
}

export interface SnapRect {
  x: number;
  y: number;
  width: number;
  height: number;
  label: string;
  kind: string;
}

export interface CapturedScreenPayload {
  image_base64: string;
  width: number;
  height: number;
  scale_factor: number;
  monitor_name?: string;
  monitor_x?: number;
  monitor_y?: number;
  cursor_x?: number | null;
  cursor_y?: number | null;
  snap_rects?: SnapRect[];
}

export interface LogEntry {
  timestamp: string;
  level: string;
  module: string;
  message: string;
}

export interface CaptureCompletedEvent {
  action: "copy" | "whiteboard" | "ocr" | "ocr_quick" | "p2p" | "preview";
  image_base64: string;
  width: number;
  height: number;
}

export interface CaptureHistoryItem {
  id: string;
  timestamp: string;
  image_base64: string;
  width: number;
  height: number;
  label: string;
}

export interface OcrLineItem {
  text: string;
}

export interface OcrResultPayload {
  text: string;
  lines: OcrLineItem[];
  engine: string;
  elapsed_ms: number;
}

export interface OcrCapabilities {
  native_offline_available: boolean;
  native_engine_name: string;
  wasm_offline_available: boolean;
  ai_vision_available: boolean;
}

export interface AiOcrConfig {
  apiBase: string;
  apiKey: string;
  model: string;
  prompt: string;
}

export interface LocalDeviceProfile {
  device_id: string;
  device_name: string;
  os: string;
  local_ip: string;
  http_port: number;
  pin_code: string;
  auto_apply_clipboard: boolean;
  auto_sync_clipboard: boolean;
  save_dir: string;
}

export interface QrPortalInfo {
  url: string;
  svg_qr: string;
  local_ip: string;
  http_port: number;
}

export interface PeerDevice {
  device_id: string;
  device_name: string;
  os: string;
  ip: string;
  http_port: number;
  pin_required: boolean;
  last_seen_secs: number;
  manual: boolean;
  peer_checked_me?: boolean;
}

export interface TransferRecord {
  id: string;
  timestamp: string;
  direction: "incoming" | "outgoing" | "pc_shared";
  peer_name: string;
  kind: "text" | "html" | "image" | "file";
  summary: string;
  text_content?: string | null;
  image_base64?: string | null;
  file_path?: string | null;
  file_paths?: string[];
  batch_id?: string | null;
  size_bytes: number;
}

export interface TransferProgressPayload {
  transfer_id: string;
  file_name: string;
  direction: "incoming" | "outgoing";
  transferred_bytes: number;
  total_bytes: number;
  percent: number;
  speed_bps: number;
  status: "transferring" | "paused" | "stalled" | "completed" | "cancelled" | "error";
  batch_id?: string | null;
  batch_index?: number | null;
  batch_total?: number | null;
  channel_label?: string | null;
  status_detail?: string | null;
}

export interface StagedItemSummary {
  path: string;
  name: string;
  is_dir: boolean;
  file_count: number;
  total_bytes: number;
}

export interface StagedPathsSummary {
  items: StagedItemSummary[];
  total_files: number;
  total_bytes: number;
}

export interface StunServerProbeResult {
  host_port: string;
  label: string;
  region: "cn" | "global" | "dynamic" | string;
  ok: boolean;
  latency_ms?: number | null;
  mapped_addr?: string | null;
  error?: string | null;
}

export interface StunDiagnosticReport {
  nat_type: "cone" | "symmetric" | "restricted" | "blocked" | string;
  nat_label_zh: string;
  nat_label_en: string;
  udp_punch_ready: boolean;
  public_ip?: string | null;
  vpn_proxy_detected: boolean;
  vpn_interface_hint?: string | null;
  used_dynamic_fallback: boolean;
  servers: StunServerProbeResult[];
}

export interface RelayHostProbeDetail {
  host_idx: number;
  name: string;
  region: string;
  ok: boolean;
  latency_ms?: number | null;
  error?: string | null;
}

export interface NetworkDiagnosticReport {
  stun: StunDiagnosticReport;
  relays: RelayHostProbeDetail[];
  mqtt_connected: boolean;
  mqtt_endpoint: string;
  lan_only_mode: boolean;
  byo_provider?: string | null;
  summary_zh: string;
  summary_en: string;
}

export type DrawTool =
  | "select"
  | "pen"
  | "highlighter"
  | "line"
  | "arrow"
  | "rect"
  | "ellipse"
  | "mosaic"
  | "badge"
  | "text";

export interface Point {
  x: number;
  y: number;
}

export interface AnnotationShape {
  id: string;
  tool: Exclude<DrawTool, "select">;
  color: string;
  strokeWidth: number;
  points?: Point[];
  start?: Point;
  end?: Point;
  text?: string;
  badgeNumber?: number;
}
