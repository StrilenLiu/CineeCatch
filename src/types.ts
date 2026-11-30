export type TabKey = "capture" | "whiteboard" | "ocr" | "airsync";

export interface PlatformInfo {
  os: string;
  arch: string;
  is_mobile: boolean;
  supports_screen_capture: boolean;
  supports_global_shortcut: boolean;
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

export interface CapturedScreenPayload {
  image_base64: string;
  width: number;
  height: number;
  scale_factor: number;
  monitor_name: string;
}

export interface CaptureCompletedEvent {
  action: "copy" | "whiteboard" | "ocr" | "p2p" | "preview";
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
}

export interface TransferRecord {
  id: string;
  timestamp: string;
  direction: "incoming" | "outgoing" | "pc_shared";
  peer_name: string;
  kind: "text" | "image" | "file";
  summary: string;
  text_content?: string | null;
  image_base64?: string | null;
  file_path?: string | null;
  size_bytes: number;
}

export interface TransferProgressPayload {
  transfer_id: string;
  file_name: string;
  direction: "incoming" | "outgoing";
  transferred_bytes: number;
  total_bytes: number;
  percent: number;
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

export type BoardBackground = "white" | "grid" | "dots" | "dark";

export interface Point {
  x: number;
  y: number;
}

export interface AnnotationShape {
  id: string;
  tool: Exclude<DrawTool, "select">;
  color: string;
  strokeWidth: number;
  points?: Point[]; // used for pen, highlighter, mosaic brush
  start?: Point; // used for line, arrow, rect, ellipse, text, badge
  end?: Point;
  text?: string;
  badgeNumber?: number;
}
