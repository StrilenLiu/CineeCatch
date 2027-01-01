import { invoke } from "@tauri-apps/api/core";
import { listen, UnlistenFn } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import { readFile } from "@tauri-apps/plugin-fs";
import type {
  AppCacheStats,
  AppSettings,
  BatchVerifyResult,
  CapturedScreenPayload,
  CloudRoomStatus,
  FsDirListing,
  FsQuickRoot,
  LiveClipboardState,
  LocalDeviceProfile,
  LogEntry,
  MonitorInfo,
  NetworkDiagnosticReport,
  OcrCapabilities,
  OcrResultPayload,
  PeerDevice,
  PlatformInfo,
  QrPortalInfo,
  StagedPathsSummary,
  TransferRecord,
} from "../types";

const rawAppFlavor =
  (import.meta as unknown as { env?: Record<string, string | undefined> }).env
    ?.VITE_APP_FLAVOR;
export const APP_FLAVOR: "cineecatch" | "cineedrop" =
  rawAppFlavor === "cineedrop" ? "cineedrop" : "cineecatch";
export const IS_CINEEDROP = APP_FLAVOR === "cineedrop";

export const isTauriRuntime = (): boolean =>
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

const isIosWebView = (): boolean =>
  typeof navigator !== "undefined" &&
  (/iPhone|iPad|iPod/i.test(navigator.userAgent) ||
    (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1));

export function makeId(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  return `id-${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
}

export function formatCineeCatchFilename(typeLabel: string, ext: string): string {
  const now = new Date();
  const yyyy = String(now.getFullYear()).padStart(4, "0");
  const mm = String(now.getMonth() + 1).padStart(2, "0");
  const dd = String(now.getDate()).padStart(2, "0");
  const hh = String(now.getHours()).padStart(2, "0");
  const min = String(now.getMinutes()).padStart(2, "0");
  const ss = String(now.getSeconds()).padStart(2, "0");
  const cleanExt = ext.replace(/^\.+/, "") || "bin";
  const prefix = IS_CINEEDROP ? "CineeDrop" : "CineeCatch";
  return `${prefix} ${typeLabel} ${yyyy}-${mm}-${dd} ${hh}${min}${ss}.${cleanExt}`;
}

export const DEFAULT_APP_SETTINGS: AppSettings = {
  close_action: "minimize_to_tray",
  auto_start: false,
  start_minimized: false,
  enable_system_notifications: false,
  capture_shortcut: "Alt+S",
  hide_main_on_capture: true,
  default_image_format: "png",
  default_board_bg: "dots",
  board_export_pure_bg: false,
  language: "zh",
  theme: "system",
  ui_mode: "compact",
  saved_room_passphrase: "",
  relay_endpoint: "mqtts://broker.emqx.io:8883",
  lan_only_mode: false,
  custom_relay_provider: "none",
  custom_s3_endpoint: "",
  custom_s3_bucket: "",
  custom_s3_region: "",
  custom_s3_access_key: "",
  custom_s3_secret_key: "",
  max_history_display: 20,
  hide_offline_peers: true,
  quick_ocr_popup: true,
  capture_monitor_id: null,
  file_picker_mode: "builtin",
};

export async function getPlatformInfo(): Promise<PlatformInfo> {
  if (!isTauriRuntime()) {
    return {
      os: "web",
      arch: "wasm",
      is_mobile: /Android|iPhone|iPad/i.test(navigator.userAgent),
      supports_screen_capture: false,
      supports_global_shortcut: false,
    };
  }
  return invoke<PlatformInfo>("get_platform_info");
}

export async function getAppSettings(): Promise<AppSettings> {
  if (!isTauriRuntime()) {
    return { ...DEFAULT_APP_SETTINGS };
  }
  return invoke<AppSettings>("get_app_settings");
}

export async function saveAppSettings(
  settings: AppSettings
): Promise<AppSettings> {
  if (!isTauriRuntime()) return settings;
  return invoke<AppSettings>("save_app_settings", { settings });
}

export async function listMonitors(): Promise<MonitorInfo[]> {
  if (!isTauriRuntime()) return [];
  return invoke<MonitorInfo[]>("list_monitors");
}

export async function captureFullscreen(
  monitorId: number | null,
  hideMain: boolean
): Promise<CapturedScreenPayload> {
  return invoke<CapturedScreenPayload>("capture_fullscreen", {
    monitorId,
    hideMain,
  });
}

export async function startRegionCapture(
  monitorId: number | null,
  hideMain: boolean
): Promise<void> {
  return invoke<void>("start_region_capture", {
    monitorId,
    hideMain,
  });
}

export async function getLatestCaptureSnapshot(): Promise<CapturedScreenPayload | null> {
  if (!isTauriRuntime()) return null;
  return invoke<CapturedScreenPayload | null>("get_latest_capture_snapshot");
}

export async function overlayReadyShow(): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke<void>("overlay_ready_show");
}

export async function macosResetScreenCapturePermission(): Promise<string> {
  if (!isTauriRuntime()) return "";
  return invoke<string>("macos_reset_screen_capture_permission");
}

export async function getAppLogs(): Promise<LogEntry[]> {
  if (!isTauriRuntime()) return [];
  return invoke<LogEntry[]>("get_app_logs");
}

export function appendFrontendLog(
  level: "INFO" | "WARN" | "ERROR",
  module: string,
  message: string
): void {
  if (!isTauriRuntime() || !message?.trim()) return;
  invoke<void>("append_frontend_log", { level, module, message }).catch(
    () => {}
  );
}

export async function readLocalImageAsDataUrl(
  filePath: string
): Promise<{ dataUrl: string; name: string }> {
  const [dataUrl, name] = await invoke<[string, string]>(
    "read_local_image_as_data_url",
    { filePath }
  );
  return { dataUrl, name };
}

export async function verifyTransferBatch(params: {
  batchId: string;
  expectedPaths: string[];
  relPaths: Record<string, string>;
  lanIp?: string | null;
  lanPort?: number | null;
  targetId?: string | null;
}): Promise<BatchVerifyResult> {
  if (!isTauriRuntime()) {
    return {
      supported: false,
      ok: true,
      expected_count: params.expectedPaths.length,
      verified_count: params.expectedPaths.length,
      missing_indices: [],
      mismatched_indices: [],
    };
  }
  return invoke<BatchVerifyResult>("verify_transfer_batch", {
    batchId: params.batchId,
    expectedPaths: params.expectedPaths,
    relPaths: params.relPaths,
    lanIp: params.lanIp ?? null,
    lanPort: params.lanPort ?? null,
    targetId: params.targetId ?? null,
  });
}

export async function clearAppLogs(): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke<void>("clear_app_logs");
}

export async function exportAppLogsText(): Promise<string> {
  if (!isTauriRuntime()) return "";
  return invoke<string>("export_app_logs_text");
}

export async function saveLogWithDialog(content: string): Promise<string | null> {
  const defaultName = formatCineeCatchFilename("Log", "log");
  if (!isTauriRuntime()) {
    const blob = new Blob([content], { type: "text/plain;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = defaultName;
    a.click();
    URL.revokeObjectURL(url);
    return defaultName;
  }
  // v0.45.0 Item #14: On iOS, use native UIDocumentPickerViewController Export mode so saving to
  // iCloud Drive, OneDrive, Downloads, or On My iPhone succeeds without sandbox os error 2!
  if (isIosWebView()) {
    try {
      return await invoke<string>("export_text_file_ios", {
        fileName: defaultName,
        content,
      });
    } catch (err) {
      if (String(err).includes("CANCELLED")) return null;
      throw err;
    }
  }
  const filePath = await save({
    defaultPath: defaultName,
    filters: [
      { name: "Log File", extensions: ["log", "txt"] },
    ],
  });
  if (!filePath) return null;
  await invoke<string>("save_text_file", { filePath, content });
  return filePath;
}

export async function finishRegionCapture(
  action: "cancel" | "copy" | "whiteboard" | "ocr" | "ocr_quick" | "p2p" | "preview",
  imageBase64?: string,
  width?: number,
  height?: number
): Promise<void> {
  return invoke<void>("finish_region_capture", {
    action,
    imageBase64: imageBase64 ?? null,
    width: width ?? null,
    height: height ?? null,
  });
}

export async function copyImageToClipboard(imageBase64: string): Promise<void> {
  if (!isTauriRuntime()) {
    const res = await fetch(imageBase64);
    const blob = await res.blob();
    await navigator.clipboard.write([new ClipboardItem({ [blob.type]: blob })]);
    return;
  }
  return invoke<void>("copy_image_to_clipboard", { imageBase64 });
}

export async function readImageFromClipboard(): Promise<string> {
  return invoke<string>("read_image_from_clipboard");
}

export async function copyTextToClipboard(text: string): Promise<void> {
  if (!isTauriRuntime()) {
    await navigator.clipboard.writeText(text);
    return;
  }
  return invoke<void>("copy_text_to_clipboard", { text });
}

export async function readTextFromClipboard(): Promise<string> {
  if (!isTauriRuntime()) {
    return navigator.clipboard.readText();
  }
  return invoke<string>("read_text_from_clipboard");
}

export async function saveImageWithDialog(
  imageBase64: string,
  defaultName = formatCineeCatchFilename("Image", "png")
): Promise<string | null> {
  if (!isTauriRuntime()) {
    const a = document.createElement("a");
    a.href = imageBase64;
    a.download = defaultName;
    a.click();
    return defaultName;
  }
  const filePath = await save({
    defaultPath: defaultName,
    filters: [
      { name: "PNG Image", extensions: ["png"] },
      { name: "JPEG Image", extensions: ["jpg", "jpeg"] },
      { name: "WebP Image", extensions: ["webp"] },
    ],
  });
  if (!filePath) return null;
  return invoke<string>("save_image_file", {
    imageBase64,
    filePath,
  });
}

export async function saveTextWithDialog(
  content: string,
  defaultName = formatCineeCatchFilename("OCR", "txt")
): Promise<string | null> {
  if (!isTauriRuntime()) {
    const blob = new Blob([content], { type: "text/plain;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = defaultName;
    a.click();
    URL.revokeObjectURL(url);
    return defaultName;
  }
  if (isIosWebView()) {
    try {
      return await invoke<string>("export_text_file_ios", {
        fileName: defaultName,
        content,
      });
    } catch (err) {
      if (String(err).includes("CANCELLED")) return null;
      throw err;
    }
  }
  const filePath = await save({
    defaultPath: defaultName,
    filters: [
      { name: "Text File", extensions: ["txt"] },
      { name: "Markdown", extensions: ["md"] },
    ],
  });
  if (!filePath) return null;
  await invoke<string>("save_text_file", { filePath, content });
  return filePath;
}

export async function pickLocalImageAsDataUrl(): Promise<{
  dataUrl: string;
  name: string;
} | null> {
  const isMobileEnv = /Android|iPhone|iPad/i.test(navigator.userAgent);
  if (!isTauriRuntime() || isMobileEnv) {
    return new Promise((resolve) => {
      const input = document.createElement("input");
      input.type = "file";
      input.accept = "image/*";
      input.onchange = () => {
        const f = input.files?.[0];
        if (!f) return resolve(null);
        const reader = new FileReader();
        reader.onload = () =>
          resolve({ dataUrl: String(reader.result), name: f.name });
        reader.readAsDataURL(f);
      };
      input.click();
    });
  }

  const selected = await open({
    multiple: false,
    filters: [
      {
        name: "Images",
        extensions: ["png", "jpg", "jpeg", "webp", "bmp", "gif"],
      },
    ],
  });
  if (!selected || typeof selected !== "string") return null;

  const bytes = await readFile(selected);
  const ext = selected.split(".").pop()?.toLowerCase() ?? "png";
  const mime =
    ext === "jpg" || ext === "jpeg"
      ? "image/jpeg"
      : ext === "webp"
      ? "image/webp"
      : "image/png";

  let binary = "";
  const chunkSize = 0x8000;
  for (let i = 0; i < bytes.length; i += chunkSize) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunkSize));
  }
  const base64 = btoa(binary);
  const name = selected.split(/[\\/]/).pop() ?? "image.png";
  return {
    dataUrl: `data:${mime};base64,${base64}`,
    name,
  };
}

let mobilePickerBusy = false;

async function stageDialogPathsOnMobile(rawPaths: string[]): Promise<string[]> {
  const isMobileEnv = /Android|iPhone|iPad/i.test(navigator.userAgent);
  if (!isMobileEnv) return rawPaths;

  // Fast Rust-side streaming copy first (ZERO JS RAM / ZERO base64 -> prevents iOS black-screen OOM! Item #2)
  try {
    const rustStaged = await invoke<string[]>("stage_mobile_file_paths", {
      paths: rawPaths,
    });
    if (rustStaged && rustStaged.length === rawPaths.length) {
      return rustStaged;
    }
  } catch {
    // Fall back to chunked JS streaming below if URI is Android content://
  }

  const staged: string[] = [];
  for (const raw of rawPaths) {
    try {
      const bytes = await readFile(raw);
      const decoded = decodeURIComponent(raw.replace(/^file:\/\//i, ""));
      const fname = decoded.split(/[\\/]/).pop() || `file_${Date.now()}.bin`;
      const uploadId = makeId();
      const SLICE = 1536 * 1024; // 1.5MB chunks (multiple of 3 bytes for clean base64)
      let stagedPath = "";
      for (let off = 0; off < bytes.length || (bytes.length === 0 && off === 0); off += SLICE) {
        const sub = bytes.subarray(off, Math.min(bytes.length, off + SLICE));
        const parts: string[] = [];
        const step = 0x8000;
        for (let i = 0; i < sub.length; i += step) {
          parts.push(String.fromCharCode(...sub.subarray(i, i + step)));
        }
        stagedPath = await invoke<string>("stage_temp_upload_chunk", {
          uploadId,
          fileName: fname,
          base64Chunk: btoa(parts.join("")),
          append: off > 0,
        });
        if (bytes.length === 0) break;
      }
      staged.push(stagedPath);
    } catch {
      const clean = raw.startsWith("file://")
        ? decodeURIComponent(raw.replace(/^file:\/\//i, ""))
        : raw;
      staged.push(clean);
    }
  }
  return staged;
}

export async function pickFilesForTransfer(): Promise<string[]> {
  if (!isTauriRuntime() || mobilePickerBusy) return [];
  mobilePickerBusy = true;
  try {
    const selected = await open({
      multiple: true,
      directory: false,
    });
    if (!selected) return [];
    const list = Array.isArray(selected) ? selected : [selected];
    return await stageDialogPathsOnMobile(list);
  } finally {
    mobilePickerBusy = false;
  }
}

export async function pickFoldersForTransfer(): Promise<string[]> {
  if (!isTauriRuntime() || mobilePickerBusy) return [];
  mobilePickerBusy = true;
  try {
    const selected = await open({
      multiple: true,
      directory: true,
    });
    if (!selected) return [];
    return Array.isArray(selected) ? selected : [selected];
  } finally {
    mobilePickerBusy = false;
  }
}

export async function expandPathsWithRel(
  paths: string[]
): Promise<Array<[string, string]>> {
  if (!isTauriRuntime()) return paths.map((p) => [p, ""]);
  try {
    return await invoke<Array<[string, string]>>("expand_paths_with_rel", {
      paths,
    });
  } catch {
    return paths.map((p) => [p, ""]);
  }
}

export async function summarizeStagedPaths(
  paths: string[]
): Promise<StagedPathsSummary> {
  if (!isTauriRuntime() || paths.length === 0) {
    return { items: [], total_files: 0, total_bytes: 0 };
  }
  try {
    return await invoke<StagedPathsSummary>("summarize_staged_paths", {
      paths,
    });
  } catch {
    return {
      items: paths.map((p) => ({
        path: p,
        name: p.split(/[\\/]/).pop() || p,
        is_dir: false,
        file_count: 1,
        total_bytes: 0,
      })),
      total_files: paths.length,
      total_bytes: 0,
    };
  }
}

/** Native Photo Library picker (on iOS, Tauri plugin-dialog opens PHPickerViewController directly without 3-option sheet!) */
export async function pickPhotosNative(): Promise<string[]> {
  if (!isTauriRuntime() || mobilePickerBusy) return [];
  mobilePickerBusy = true;
  try {
    const selected = await open({
      multiple: true,
      directory: false,
      filters: [
        {
          name: "Photos",
          extensions: ["png", "jpg", "jpeg", "heic", "webp", "gif", "mov", "mp4"],
        },
      ],
    });
    if (!selected) return [];
    const list = Array.isArray(selected) ? selected : [selected];
    return await stageDialogPathsOnMobile(list);
  } finally {
    mobilePickerBusy = false;
  }
}

export async function copyFilesToDirectory(
  filePaths: string[],
  destDir: string
): Promise<number> {
  if (!isTauriRuntime()) return 0;
  return invoke<number>("copy_files_to_directory", { filePaths, destDir });
}

export async function startNativeFileDrag(filePaths: string[]): Promise<number> {
  if (!isTauriRuntime()) return 0;
  return invoke<number>("start_native_file_drag", { filePaths });
}

export async function stageBrowserFilesToTemp(
  files: FileList | File[]
): Promise<string[]> {
  const arr = Array.from(files);
  const paths: string[] = [];
  const usedNames = new Map<string, number>();
  const SLICE = 1536 * 1024; // 1.5MB streaming chunks so large iOS videos/photos NEVER OOM WKWebView! (Item #2)
  for (const f of arr) {
    const rawName = f.name || `photo_${Date.now()}.jpg`;
    const key = rawName.toLowerCase();
    const seen = usedNames.get(key) ?? 0;
    usedNames.set(key, seen + 1);
    let fname = rawName;
    if (seen > 0) {
      const dot = rawName.lastIndexOf(".");
      fname =
        dot > 0
          ? `${rawName.slice(0, dot)}_${seen}${rawName.slice(dot)}`
          : `${rawName}_${seen}`;
    }
    const uploadId = makeId();
    let stagedPath = "";
    const total = f.size;
    for (let off = 0; off < total || (total === 0 && off === 0); off += SLICE) {
      const blob = f.slice(off, Math.min(total, off + SLICE));
      const buf = await blob.arrayBuffer();
      const bytes = new Uint8Array(buf);
      const parts: string[] = [];
      const chunkSize = 0x8000;
      for (let i = 0; i < bytes.length; i += chunkSize) {
        parts.push(String.fromCharCode(...bytes.subarray(i, i + chunkSize)));
      }
      stagedPath = await invoke<string>("stage_temp_upload_chunk", {
        uploadId,
        fileName: fname,
        base64Chunk: btoa(parts.join("")),
        append: off > 0,
      });
      if (total === 0) break;
    }
    paths.push(stagedPath);
  }
  return paths;
}

export async function cancelActiveTransfer(
  transferId: string,
  batchId?: string | null,
  preserveResume = false
): Promise<boolean> {
  if (!isTauriRuntime()) return false;
  return invoke<boolean>("cancel_active_transfer", {
    transferId,
    batchId: batchId ?? null,
    preserveResume,
  });
}

export async function pauseActiveTransfer(
  transferId: string,
  batchId?: string | null
): Promise<boolean> {
  if (!isTauriRuntime()) return false;
  return invoke<boolean>("pause_active_transfer", {
    transferId,
    batchId: batchId ?? null,
  });
}

export async function resumeActiveTransfer(
  transferId: string,
  batchId?: string | null
): Promise<boolean> {
  if (!isTauriRuntime()) return false;
  return invoke<boolean>("resume_active_transfer", {
    transferId,
    batchId: batchId ?? null,
  });
}

export async function pickFilesAndFoldersNative(): Promise<string[] | null> {
  if (!isTauriRuntime()) return null;
  try {
    return await invoke<string[]>("pick_files_and_folders_native");
  } catch (err) {
    const msg = String(err);
    if (msg.includes("USE_CUSTOM_BROWSER")) return null;
    throw err;
  }
}

export async function getFsQuickRoots(): Promise<FsQuickRoot[]> {
  if (!isTauriRuntime()) return [];
  return invoke<FsQuickRoot[]>("get_fs_quick_roots");
}

export async function listFsEntries(dirPath: string): Promise<FsDirListing> {
  return invoke<FsDirListing>("list_fs_entries", { dirPath });
}

export async function getCacheStats(): Promise<AppCacheStats> {
  if (!isTauriRuntime()) {
    return {
      total_bytes: 0,
      file_count: 0,
      resume_bytes: 0,
      staged_bytes: 0,
      inbox_bytes: 0,
      legacy_resume_bytes: 0,
    };
  }
  return invoke<AppCacheStats>("get_cache_stats");
}

export async function clearAppCache(): Promise<AppCacheStats> {
  if (!isTauriRuntime()) {
    return {
      total_bytes: 0,
      file_count: 0,
      resume_bytes: 0,
      staged_bytes: 0,
      inbox_bytes: 0,
      legacy_resume_bytes: 0,
    };
  }
  return invoke<AppCacheStats>("clear_app_cache");
}

export async function cleanupStagedFiles(paths: string[]): Promise<number> {
  if (!isTauriRuntime() || paths.length === 0) return 0;
  try {
    return await invoke<number>("cleanup_staged_files", { paths });
  } catch {
    return 0;
  }
}

export async function openReceivedFile(filePath: string): Promise<void> {
  return invoke<void>("open_received_file", { filePath });
}

export async function openFileFolder(filePath: string): Promise<void> {
  return invoke<void>("open_file_folder", { filePath });
}

export async function openMultipleFiles(filePaths: string[]): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke<void>("open_multiple_files", { filePaths });
}

export async function openMultipleFolders(filePaths: string[]): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke<void>("open_multiple_folders", { filePaths });
}

export async function p2pSetSyncPeers(
  peerIds: string[],
  blockedKeys?: string[]
): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke<void>("p2p_set_sync_peers", {
    peerIds,
    blockedKeys: blockedKeys ?? null,
  });
}

export async function p2pSyncClipboardOnce(): Promise<boolean> {
  if (!isTauriRuntime()) return false;
  return invoke<boolean>("p2p_sync_clipboard_once");
}

export async function expandPathsRecursive(paths: string[]): Promise<string[]> {
  if (!isTauriRuntime()) return paths;
  return invoke<string[]>("expand_paths_recursive", { paths });
}

export async function copyFilesToClipboard(
  filePaths: string[]
): Promise<LiveClipboardState> {
  return invoke<LiveClipboardState>("copy_files_to_clipboard", { filePaths });
}

export async function listMobileSaveDirs(): Promise<
  Array<{ name: string; path: string }>
> {
  if (!isTauriRuntime()) return [];
  const rows = await invoke<[string, string][]>("list_mobile_save_dirs");
  return rows.map(([name, path]) => ({ name, path }));
}

export async function takePendingSharedFiles(): Promise<string[]> {
  if (!isTauriRuntime()) return [];
  return invoke<string[]>("take_pending_shared_files");
}

export async function pickDirectoryDialog(
  defaultPath?: string
): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  const cleanDefault = defaultPath?.trim() || undefined;
  const selected = await open({
    directory: true,
    multiple: false,
    ...(cleanDefault ? { defaultPath: cleanDefault } : {}),
  });
  if (!selected || typeof selected !== "string") return null;
  return selected;
}

// OCR Commands
export async function getOcrCapabilities(): Promise<OcrCapabilities> {
  if (!isTauriRuntime()) {
    return {
      native_offline_available: false,
      native_engine_name: "Tesseract WASM",
      wasm_offline_available: true,
      ai_vision_available: true,
    };
  }
  return invoke<OcrCapabilities>("get_ocr_capabilities");
}

export async function ocrRecognizeNative(
  imageBase64: string
): Promise<OcrResultPayload> {
  return invoke<OcrResultPayload>("ocr_recognize_native", { imageBase64 });
}

export async function ocrRecognizeAi(params: {
  imageBase64: string;
  apiBase: string;
  apiKey: string;
  model: string;
  prompt?: string;
}): Promise<OcrResultPayload> {
  return invoke<OcrResultPayload>("ocr_recognize_ai", {
    imageBase64: params.imageBase64,
    apiBase: params.apiBase,
    apiKey: params.apiKey,
    model: params.model,
    prompt: params.prompt ?? null,
  });
}

export async function ocrTestAiConnection(params: {
  apiBase: string;
  apiKey: string;
  model: string;
}): Promise<string> {
  if (!isTauriRuntime()) {
    return "Web preview mode";
  }
  return invoke<string>("ocr_test_ai_connection", {
    apiBase: params.apiBase,
    apiKey: params.apiKey,
    model: params.model,
  });
}

export async function ocrRecognizeWasm(
  imageBase64: string,
  lang = "chi_sim+eng",
  onProgress?: (pct: number, statusText: string) => void
): Promise<OcrResultPayload> {
  const start = performance.now();
  const Tesseract = await import("tesseract.js");
  const result = await Tesseract.recognize(imageBase64, lang, {
    logger: (m) => {
      if (onProgress && typeof m.progress === "number") {
        onProgress(Math.round(m.progress * 100), m.status || "Recognizing...");
      }
    },
  });

  const rawText = result.data.text || "";
  const lines = rawText
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter(Boolean)
    .map((text) => ({ text }));

  return {
    text: lines.map((l) => l.text).join("\n"),
    lines,
    engine: `Tesseract WASM (${lang})`,
    elapsed_ms: Math.round(performance.now() - start),
  };
}

// LAN P2P & Live Clipboard Commands
export async function p2pGetStatus(): Promise<{
  profile: LocalDeviceProfile;
  peers: PeerDevice[];
  history: TransferRecord[];
  liveClipboard: LiveClipboardState;
}> {
  if (!isTauriRuntime()) {
    return {
      profile: {
        device_id: "web-preview",
        device_name: "Web Preview",
        os: "web",
        local_ip: "127.0.0.1",
        http_port: 53319,
        pin_code: "",
        auto_apply_clipboard: true,
        auto_sync_clipboard: true,
        save_dir: "./Downloads/CineeCatch",
      },
      peers: [],
      history: [],
      liveClipboard: {
        kind: "empty",
        source_device: "",
        sync_state: "local",
        summary: "",
        file_names: [],
        file_paths: [],
        size_bytes: 0,
        updated_at: "",
      },
    };
  }
  const [profile, peers, history, liveClipboard] = await invoke<
    [LocalDeviceProfile, PeerDevice[], TransferRecord[], LiveClipboardState]
  >("p2p_get_status");
  return { profile, peers, history, liveClipboard };
}

export async function p2pDeleteHistoryItem(
  id: string
): Promise<TransferRecord[]> {
  if (!isTauriRuntime()) return [];
  return invoke<TransferRecord[]>("p2p_delete_history_item", { id });
}

export async function p2pClearHistory(): Promise<TransferRecord[]> {
  if (!isTauriRuntime()) return [];
  return invoke<TransferRecord[]>("p2p_clear_history");
}

export async function p2pClearClipboard(): Promise<LiveClipboardState> {
  if (!isTauriRuntime()) {
    return {
      kind: "empty",
      source_device: "",
      sync_state: "local",
      summary: "",
      file_names: [],
      file_paths: [],
      size_bytes: 0,
      updated_at: "",
    };
  }
  return invoke<LiveClipboardState>("p2p_clear_clipboard");
}

export async function p2pClearClipboardAll(): Promise<LiveClipboardState> {
  if (!isTauriRuntime()) {
    return {
      kind: "empty",
      source_device: "",
      sync_state: "local",
      summary: "",
      file_names: [],
      file_paths: [],
      size_bytes: 0,
      updated_at: "",
    };
  }
  return invoke<LiveClipboardState>("p2p_clear_clipboard_all");
}

export async function pushCurrentClipboardAll(params: {
  targetLanIds: string[];
  targetCloudIds: string[];
  pinCode?: string;
}): Promise<LiveClipboardState> {
  return invoke<LiveClipboardState>("push_current_clipboard_all", {
    targetLanIds: params.targetLanIds,
    targetCloudIds: params.targetCloudIds,
    pinCode: params.pinCode ?? null,
  });
}

export async function p2pGetQrPortal(): Promise<QrPortalInfo> {
  return invoke<QrPortalInfo>("p2p_get_qr_portal");
}

export async function p2pShareToPortal(params: {
  kind: "text" | "image" | "file";
  text?: string;
  imageBase64?: string;
  filePath?: string;
}): Promise<void> {
  return invoke<void>("p2p_share_to_portal", {
    kind: params.kind,
    text: params.text ?? null,
    imageBase64: params.imageBase64 ?? null,
    filePath: params.filePath ?? null,
  });
}

export async function p2pUpdateSettings(params: {
  deviceName: string;
  pinCode: string;
  autoApplyClipboard: boolean;
  autoSyncClipboard: boolean;
  saveDir: string;
}): Promise<LocalDeviceProfile> {
  return invoke<LocalDeviceProfile>("p2p_update_settings", params);
}

export async function p2pAddManualPeer(address: string): Promise<PeerDevice> {
  return invoke<PeerDevice>("p2p_add_manual_peer", { address });
}

export async function p2pSendClipboard(params: {
  ip: string;
  port: number;
  peerName: string;
  kind: "text" | "image";
  text?: string;
  imageBase64?: string;
  pinCode?: string;
}): Promise<void> {
  return invoke<void>("p2p_send_clipboard", {
    ip: params.ip,
    port: params.port,
    peerName: params.peerName,
    kind: params.kind,
    text: params.text ?? null,
    imageBase64: params.imageBase64 ?? null,
    pinCode: params.pinCode ?? null,
  });
}

export async function p2pSendFile(params: {
  ip: string;
  port: number;
  peerName: string;
  targetId?: string | null;
  filePath: string;
  relPath?: string | null;
  pinCode?: string;
  batchId?: string | null;
  batchIndex?: number | null;
  batchTotal?: number | null;
  targetDir?: string | null;
}): Promise<void> {
  return invoke<void>("p2p_send_file", {
    ip: params.ip,
    port: params.port,
    peerName: params.peerName,
    targetId: params.targetId ?? null,
    filePath: params.filePath,
    relPath: params.relPath ?? null,
    pinCode: params.pinCode ?? null,
    batchId: params.batchId ?? null,
    batchIndex: params.batchIndex ?? null,
    batchTotal: params.batchTotal ?? null,
    targetDir: params.targetDir ?? null,
  });
}

// Cross-Network Encrypted Room Commands
export async function cloudGetStatus(): Promise<CloudRoomStatus> {
  if (!isTauriRuntime()) {
    return {
      connected: false,
      connecting: false,
      room_masked: "",
      relay_endpoint: "mqtts://broker.emqx.io:8883",
      error: null,
      peers: [],
    };
  }
  return invoke<CloudRoomStatus>("cloud_get_status");
}

export async function cloudJoinRoom(
  passphrase: string,
  relayEndpoint?: string
): Promise<CloudRoomStatus> {
  return invoke<CloudRoomStatus>("cloud_join_room", {
    passphrase,
    relayEndpoint: relayEndpoint ?? null,
  });
}

export async function cloudLeaveRoom(): Promise<CloudRoomStatus> {
  return invoke<CloudRoomStatus>("cloud_leave_room");
}

export async function cloudSendClipboard(params: {
  kind: "text" | "image";
  text?: string;
  imageBase64?: string;
  targetId?: string | null;
  targetLabel: string;
}): Promise<void> {
  return invoke<void>("cloud_send_clipboard", {
    kind: params.kind,
    text: params.text ?? null,
    imageBase64: params.imageBase64 ?? null,
    targetId: params.targetId ?? null,
    targetLabel: params.targetLabel,
  });
}

export async function cloudSendFile(params: {
  filePath: string;
  relPath?: string | null;
  targetId?: string | null;
  targetLabel: string;
  batchId?: string | null;
  batchIndex?: number | null;
  batchTotal?: number | null;
  targetDir?: string | null;
}): Promise<void> {
  return invoke<void>("cloud_send_file", {
    filePath: params.filePath,
    relPath: params.relPath ?? null,
    targetId: params.targetId ?? null,
    targetLabel: params.targetLabel,
    batchId: params.batchId ?? null,
    batchIndex: params.batchIndex ?? null,
    batchTotal: params.batchTotal ?? null,
    targetDir: params.targetDir ?? null,
  });
}

export async function takePendingShortcutAction(): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  try {
    return await invoke<string | null>("take_pending_shortcut_action");
  } catch {
    return null;
  }
}

export async function iosBeginBackgroundKeepalive(): Promise<void> {
  if (!isTauriRuntime()) return;
  try {
    await invoke<void>("ios_begin_background_keepalive");
  } catch {
    // ignore on non-iOS
  }
}

export async function iosPickFolderWithBookmark(
  purpose: "save_dir" | "icloud_downloads" | "icloud_documents"
): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  try {
    return await invoke<string>("ios_pick_folder_with_bookmark", { purpose });
  } catch (err) {
    const msg = String(err);
    if (msg.includes("CANCELLED")) return null;
    throw err;
  }
}

export async function iosGetIcloudDownloadsBookmark(): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  try {
    return await invoke<string | null>("ios_get_icloud_downloads_bookmark");
  } catch {
    return null;
  }
}

export async function iosGetIcloudDocumentsBookmark(): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  try {
    return await invoke<string | null>("ios_get_icloud_documents_bookmark");
  } catch {
    return null;
  }
}

export async function cloudPingPresence(): Promise<void> {
  if (!isTauriRuntime()) return;
  try {
    await invoke<void>("cloud_ping_presence");
  } catch {
    // ignore
  }
}

export async function cloudRemoveKnownPeer(
  deviceId: string
): Promise<CloudRoomStatus | null> {
  if (!isTauriRuntime()) return null;
  try {
    return await invoke<CloudRoomStatus>("cloud_remove_known_peer", {
      deviceId,
    });
  } catch {
    return null;
  }
}

export async function cloudReconnectRoom(): Promise<CloudRoomStatus | null> {
  if (!isTauriRuntime()) return null;
  try {
    return await invoke<CloudRoomStatus>("cloud_reconnect_room");
  } catch {
    return null;
  }
}

export async function cloudTestCustomRelay(params: {
  provider: string;
  endpoint: string;
  bucket: string;
  region: string;
  accessKey: string;
  secretKey: string;
}): Promise<string> {
  if (!isTauriRuntime()) {
    throw new Error("Only available in desktop/mobile app");
  }
  return invoke<string>("cloud_test_custom_relay", {
    provider: params.provider,
    endpoint: params.endpoint,
    bucket: params.bucket,
    region: params.region,
    accessKey: params.accessKey,
    secretKey: params.secretKey,
  });
}

export async function diagnoseNetworkAndRelays(): Promise<NetworkDiagnosticReport> {
  if (!isTauriRuntime()) {
    throw new Error("Only available in desktop/mobile app");
  }
  return invoke<NetworkDiagnosticReport>("diagnose_network_and_relays");
}

export async function p2pGetFullHistory(): Promise<{
  filePath: string;
  records: TransferRecord[];
}> {
  if (!isTauriRuntime()) {
    return { filePath: "", records: [] };
  }
  const [filePath, records] = await invoke<[string, TransferRecord[]]>(
    "p2p_get_full_history"
  );
  return { filePath, records };
}

export async function p2pExportHistoryText(): Promise<string> {
  if (!isTauriRuntime()) return "";
  return invoke<string>("p2p_export_history_text");
}

export async function saveHistoryWithDialog(
  content: string
): Promise<string | null> {
  const defaultName = formatCineeCatchFilename("History", "txt");
  if (!isTauriRuntime()) {
    const blob = new Blob([content], { type: "text/plain;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = defaultName;
    a.click();
    URL.revokeObjectURL(url);
    return defaultName;
  }
  if (isIosWebView()) {
    try {
      return await invoke<string>("export_text_file_ios", {
        fileName: defaultName,
        content,
      });
    } catch (err) {
      if (String(err).includes("CANCELLED")) return null;
      throw err;
    }
  }
  const filePath = await save({
    defaultPath: defaultName,
    filters: [{ name: "History Text", extensions: ["txt", "log"] }],
  });
  if (!filePath) return null;
  await invoke<string>("save_text_file", { filePath, content });
  return filePath;
}

export async function p2pPushTextAll(text: string): Promise<number> {
  if (!isTauriRuntime()) return 0;
  return invoke<number>("p2p_push_text_all", { text });
}

export async function loadCaptureHistoryDisk(): Promise<
  Array<{
    id: string;
    timestamp: string;
    image_base64: string;
    width: number;
    height: number;
    label: string;
  }>
> {
  if (!isTauriRuntime()) return [];
  try {
    return await invoke("load_capture_history");
  } catch {
    return [];
  }
}

export async function saveCaptureHistoryItemDisk(item: {
  id: string;
  timestamp: string;
  image_base64: string;
  width: number;
  height: number;
  label: string;
}): Promise<void> {
  if (!isTauriRuntime()) return;
  try {
    await invoke("save_capture_history_item", {
      id: item.id,
      timestamp: item.timestamp,
      imageBase64: item.image_base64,
      width: item.width,
      height: item.height,
      label: item.label,
    });
  } catch {
    // ignore
  }
}

export async function deleteCaptureHistoryItemDisk(id: string): Promise<void> {
  if (!isTauriRuntime()) return;
  try {
    await invoke("delete_capture_history_item", { id });
  } catch {
    // ignore
  }
}

export async function clearCaptureHistoryDisk(): Promise<void> {
  if (!isTauriRuntime()) return;
  try {
    await invoke("clear_capture_history");
  } catch {
    // ignore
  }
}

export async function saveWhiteboardAutosaveDisk(params: {
  pngBase64: string | null;
  baseImageBase64: string | null;
  stateJson: string;
}): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  try {
    return await invoke<string>("save_whiteboard_autosave", {
      pngBase64: params.pngBase64,
      baseImageBase64: params.baseImageBase64,
      stateJson: params.stateJson,
    });
  } catch {
    return null;
  }
}

export async function loadWhiteboardAutosaveDisk(): Promise<{
  png_base64: string | null;
  base_image_base64: string | null;
  state_json: string;
  png_path: string;
} | null> {
  if (!isTauriRuntime()) return null;
  try {
    return await invoke("load_whiteboard_autosave");
  } catch {
    return null;
  }
}

export async function subscribeTauriEvent<T>(
  eventName: string,
  handler: (payload: T) => void
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    return () => {};
  }
  return listen<T>(eventName, (event) => handler(event.payload));
}
