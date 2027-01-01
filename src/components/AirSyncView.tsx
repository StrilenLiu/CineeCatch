import React, { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  AlertTriangle,
  ArrowDown,
  ArrowDownLeft,
  ArrowDownToLine,
  ArrowUp,
  ArrowUpRight,
  ArrowUpToLine,
  Camera,
  ClipboardCheck,
  ClipboardList,
  Clock,
  Cloud,
  Copy,
  Download,
  Eraser,
  ExternalLink,
  Eye,
  EyeOff,
  FileText,
  FileUp,
  Folder,
  FolderOpen,
  FolderPlus,
  GripVertical,
  History,
  Images,
  Laptop,
  Loader2,
  Lock,
  Palette,
  Pause,
  Play,
  RefreshCw,
  RotateCcw,
  ScanText,
  ScrollText,
  Send,
  Settings,
  Smartphone,
  Sparkles,
  Square,
  Trash2,
  Wifi,
  X,
  Zap,
} from "lucide-react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import type {
  CloudRoomStatus,
  LangCode,
  LiveClipboardState,
  LocalDeviceProfile,
  PeerDevice,
  PlatformInfo,
  StagedPathsSummary,
  TransferProgressPayload,
  TransferRecord,
} from "../types";
import {
  cancelActiveTransfer,
  cleanupStagedFiles,
  cloudGetStatus,
  cloudPingPresence,
  cloudReconnectRoom,
  cloudRemoveKnownPeer,
  cloudSendClipboard,
  cloudSendFile,
  copyFilesToClipboard,
  copyFilesToDirectory,
  copyImageToClipboard,
  copyTextToClipboard,
  expandPathsRecursive,
  expandPathsWithRel,
  iosGetIcloudDownloadsBookmark,
  iosPickFolderWithBookmark,
  IS_CINEEDROP,
  isTauriRuntime,
  openFileFolder,
  openMultipleFiles,
  openMultipleFolders,
  openReceivedFile,
  p2pClearClipboard,
  p2pClearClipboardAll,
  p2pClearHistory,
  p2pDeleteHistoryItem,
  p2pExportHistoryText,
  p2pGetFullHistory,
  p2pGetStatus,
  p2pSendClipboard,
  p2pSendFile,
  p2pSetSyncPeers,
  pauseActiveTransfer,
  pickDirectoryDialog,
  pickFilesAndFoldersNative,
  pickFilesForTransfer,
  pickFoldersForTransfer,
  pickPhotosNative,
  pushCurrentClipboardAll,
  resumeActiveTransfer,
  saveHistoryWithDialog,
  saveImageWithDialog,
  stageBrowserFilesToTemp,
  startNativeFileDrag,
  subscribeTauriEvent,
  summarizeStagedPaths,
  verifyTransferBatch,
} from "../services/tauriBridge";
import { getText } from "../i18n";
import { UnifiedFileBrowserModal } from "./UnifiedFileBrowserModal";

interface AirSyncViewProps {
  lang: LangCode;
  uiMode?: "standard" | "compact";
  isVisible?: boolean;
  hideOfflinePeers?: boolean;
  lanOnlyMode?: boolean;
  roomPassphrase?: string;
  filePickerMode?: "builtin" | "system";
  localProfileSyncKey?: string;
  hasCustomRelay?: boolean;
  maxHistoryDisplay?: number;
  platform: PlatformInfo;
  stagedImage: string | null;
  stagedText: string;
  incomingSharedFiles?: string[];
  onClearIncomingSharedFiles?: () => void;
  onSetStagedImage: (dataUrl: string | null) => void;
  onSetStagedText: (text: string) => void;
  onOpenImageInWhiteboard: (dataUrl: string) => void;
  onOpenImageInOcr: (dataUrl: string) => void;
  onOpenSettings: () => void;
  onToast: (msg: string, kind?: "success" | "error" | "info") => void;
}

type DirectTarget =
  | { kind: "lan"; peer: PeerDevice }
  | { kind: "cloud"; deviceId: string; deviceName: string };

type RetryJob =
  | {
      kind: "files";
      filePaths: string[];
      directTarget?: DirectTarget;
      errorMsg: string;
    }
  | { kind: "image"; imageBase64: string; errorMsg: string }
  | { kind: "text"; text: string; errorMsg: string }
  | { kind: "clipboard"; errorMsg: string };

type DropHoverTarget =
  | { kind: "peer"; peerId: string }
  | { kind: "live-clipboard" }
  | { kind: "send-files" }
  | null;

interface QueuedTransferJob {
  id: string;
  filePaths: string[];
  relPaths: Record<string, string>;
  directTarget?: DirectTarget;
  snapshotLanIds: string[];
  snapshotCloudIds: string[];
  targetSummary: string;
  targetDir: string | null;
  fileSummary: string;
  pausedByPreempt?: boolean;
  /** Preserved progress percentage when preempt-paused so UI shows exact breakpoint & resumes cleanly (v0.43.0 Item #9) */
  pausedPercent?: number;
  /** When queued for an offline or awaiting-consent peer, automatically starts once peer is online & mutually checked (v0.44.0 Items #11 & #12) */
  waitingForOfflinePeer?: {
    deviceId: string;
    deviceName: string;
    reason?: "offline" | "consent";
  };
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024)
    return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

function formatSpeed(bps?: number): string {
  if (!bps || bps <= 0) return "";
  if (bps < 1024 * 1024) return `${(bps / 1024).toFixed(0)} KB/s`;
  return `${(bps / (1024 * 1024)).toFixed(2)} MB/s`;
}

function formatEta(seconds: number, lang: LangCode): string {
  if (!Number.isFinite(seconds) || seconds < 1) return "";
  const s = Math.ceil(seconds);
  if (s < 60) {
    return lang === "zh" ? `剩余约 ${s} 秒` : `~${s}s left`;
  }
  const mins = Math.floor(s / 60);
  const remS = s % 60;
  if (mins < 60) {
    return lang === "zh"
      ? remS > 0
        ? `剩余约 ${mins} 分 ${remS} 秒`
        : `剩余约 ${mins} 分钟`
      : remS > 0
      ? `~${mins}m ${remS}s left`
      : `~${mins}m left`;
  }
  const hrs = Math.floor(mins / 60);
  const remM = mins % 60;
  return lang === "zh"
    ? remM > 0
      ? `剩余约 ${hrs} 小时 ${remM} 分`
      : `剩余约 ${hrs} 小时`
    : remM > 0
    ? `~${hrs}h ${remM}m left`
    : `~${hrs}h left`;
}

function baseName(p: string): string {
  return p.split(/[\\/]/).pop() || p;
}

/** Extract ONLY top-level selected files/folders from a batch of paths (never listing leaf subfiles/subfolders! Item #3) */
function extractTopLevelFolderItems(
  paths: string[]
): Array<{ label: string; openPath: string }> {
  if (paths.length === 0) return [];
  if (paths.length === 1) {
    return [{ label: baseName(paths[0]), openPath: paths[0] }];
  }
  const splitParts = paths.map((p) => p.replace(/\\/g, "/").split("/"));
  const parentParts = splitParts.map((arr) => arr.slice(0, -1));
  let commonLen = parentParts[0].length;
  for (let i = 1; i < parentParts.length; i++) {
    let k = 0;
    while (k < commonLen && k < parentParts[i].length && parentParts[i][k] === parentParts[0][k]) {
      k++;
    }
    commonLen = k;
  }
  // Check if all files are nested inside ONE single top-level folder (i.e. all share same folder under commonLen)
  const seen = new Map<string, { label: string; openPath: string }>();
  const sep = paths[0].includes("\\") ? "\\" : "/";
  for (let i = 0; i < paths.length; i++) {
    const parts = splitParts[i];
    const topSeg = parts[commonLen] || baseName(paths[i]);
    if (!seen.has(topSeg)) {
      const isFolder = parts.length > commonLen + 1;
      const openPath = isFolder
        ? parts.slice(0, commonLen + 1).join(sep)
        : paths[i];
      seen.set(topSeg, { label: topSeg, openPath });
    }
  }
  return Array.from(seen.values());
}

function hitTestDropElement(
  x: number,
  y: number,
  os: string,
  domFallback?: { x: number; y: number } | null
): Element | null {
  const dpr = window.devicePixelRatio || 1;
  // Verified directly from wry-0.57.4 source:
  // - macOS (wkwebview/drag_drop.rs) & Linux (webkitgtk): ALWAYS delivers pure logical CSS (x, y) — NEVER divide by dpr!
  // - Windows (webview2/drag_drop.rs): ALWAYS delivers physical pixels -> divide by dpr!
  // On macOS, if WebKit's native DOM dragover clientX/clientY is fresh, prefer it for 100% pixel-exact hit-testing! (Item #12)
  const cx =
    domFallback
      ? domFallback.x
      : os === "macos" || os === "linux"
      ? x
      : x / dpr;
  const cy =
    domFallback
      ? domFallback.y
      : os === "macos" || os === "linux"
      ? y
      : y / dpr;

  if (cx < 0 || cy < 0 || cx > window.innerWidth || cy > window.innerHeight) {
    return null;
  }

  // 1. Exact peer card bounding-box hit test (prioritized so cards are never shadowed by container zones)
  const peerCards = Array.from(document.querySelectorAll("[data-drop-peer-id]"));
  for (const card of peerCards) {
    const r = card.getBoundingClientRect();
    if (r.width <= 0 || r.height <= 0) continue;
    if (cx >= r.left - 4 && cx <= r.right + 4 && cy >= r.top - 4 && cy <= r.bottom + 4) {
      return card;
    }
  }
  // 2. DOM elementFromPoint fallback
  const el = document.elementFromPoint(cx, cy);
  if (el) {
    const hit = el.closest("[data-drop-peer-id], [data-drop-zone]");
    if (hit) return hit;
  }
  // 3. Other drop zones bounding-box test
  const otherZones = Array.from(document.querySelectorAll("[data-drop-zone]"));
  for (const z of otherZones) {
    const r = z.getBoundingClientRect();
    if (r.width <= 0 || r.height <= 0) continue;
    if (cx >= r.left - 4 && cx <= r.right + 4 && cy >= r.top - 4 && cy <= r.bottom + 4) {
      return z;
    }
  }
  return null;
}

const PEER_PREFS_STORAGE_KEY = "cineecatch_peer_sync_prefs_v1";
const TARGET_DIRS_STORAGE_KEY = "cineecatch_target_dir_tags_v1";
const ACTIVE_TARGET_DIR_KEY = "cineecatch_active_target_dir_v1";

function formatPrettyOsLabel(rawOs: string): string {
  const s = (rawOs || "").trim();
  const lc = s.toLowerCase();
  if (!s) return "";
  if (lc === "windows") return "Windows";
  if (lc === "macos" || lc === "darwin") return "macOS";
  if (lc === "ios") return "iOS";
  if (lc === "android") return "Android";
  if (lc === "linux") return "Linux";
  return s;
}

function splitPeerDisplayName(
  deviceName: string,
  os: string
): { namePart: string; osPart: string } {
  let clean = (deviceName || "").trim();
  clean = clean
    .replace(/\s*\((windows|macos|ios|android|linux)\)\s*$/i, "")
    .replace(/\s*-\s*(windows|macos|ios|android|linux)\s*$/i, "")
    .trim();
  const prettyOs = formatPrettyOsLabel(os);
  const namePart = clean || "Device";
  if (!prettyOs) return { namePart, osPart: "" };
  return { namePart, osPart: `- ${prettyOs}` };
}

function formatPeerDisplayName(deviceName: string, os: string): string {
  const { namePart, osPart } = splitPeerDisplayName(deviceName, os);
  return osPart ? `${namePart} ${osPart}` : namePart;
}

function loadTargetDirTags(): string[] {
  try {
    const raw = localStorage.getItem(TARGET_DIRS_STORAGE_KEY);
    if (!raw) return [];
    const arr = JSON.parse(raw);
    return Array.isArray(arr)
      ? arr.filter((x) => typeof x === "string" && x.trim().length > 0)
      : [];
  } catch {
    return [];
  }
}

function saveTargetDirTags(tags: string[]) {
  try {
    localStorage.setItem(TARGET_DIRS_STORAGE_KEY, JSON.stringify(tags));
  } catch {
    // ignore
  }
}

function loadActiveTargetDir(): string {
  try {
    return localStorage.getItem(ACTIVE_TARGET_DIR_KEY) || "";
  } catch {
    return "";
  }
}

function saveActiveTargetDir(dir: string) {
  try {
    localStorage.setItem(ACTIVE_TARGET_DIR_KEY, dir);
  } catch {
    // ignore
  }
}

function loadPeerSyncPrefs(): Record<string, boolean> {
  try {
    const raw = localStorage.getItem(PEER_PREFS_STORAGE_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw);
    return parsed && typeof parsed === "object" ? parsed : {};
  } catch {
    return {};
  }
}

function savePeerSyncPref(deviceId: string, checked: boolean) {
  try {
    const prefs = loadPeerSyncPrefs();
    prefs[deviceId] = checked;
    localStorage.setItem(PEER_PREFS_STORAGE_KEY, JSON.stringify(prefs));
  } catch {
    // ignore storage errors
  }
}

function computeCheckedIds(deviceIds: string[]): string[] {
  const prefs = loadPeerSyncPrefs();
  let mutated = false;
  const checked: string[] = [];
  for (const id of deviceIds) {
    if (Object.prototype.hasOwnProperty.call(prefs, id)) {
      if (prefs[id]) checked.push(id);
    } else {
      // v0.38.0 Security #1 (First-Contact Opt-In Consent):
      // Brand-new unknown devices default to UNCHECKED until the user clicks once to trust!
      // Existing previously trusted devices (prefs[id] === true) stay checked seamlessly.
      prefs[id] = false;
      mutated = true;
    }
  }
  if (mutated) {
    try {
      localStorage.setItem(PEER_PREFS_STORAGE_KEY, JSON.stringify(prefs));
    } catch {
      // ignore
    }
  }
  return checked;
}

export const AirSyncView: React.FC<AirSyncViewProps> = ({
  lang,
  uiMode = "standard",
  isVisible = true,
  hideOfflinePeers = true,
  lanOnlyMode = false,
  roomPassphrase = "",
  filePickerMode,
  localProfileSyncKey = "",
  hasCustomRelay = false,
  maxHistoryDisplay,
  platform,
  stagedImage,
  stagedText,
  incomingSharedFiles,
  onClearIncomingSharedFiles,
  onSetStagedImage,
  onSetStagedText,
  onOpenImageInWhiteboard,
  onOpenImageInOcr,
  onOpenSettings,
  onToast,
}) => {
  const t = getText(lang);
  const appBrandZh = IS_CINEEDROP ? "CineeDrop 妙传" : "CineeCatch 妙捕";
  const appBrandEn = IS_CINEEDROP ? "CineeDrop" : "CineeCatch";

  const [localProfile, setLocalProfile] = useState<LocalDeviceProfile | null>(
    null
  );
  const [peers, setPeers] = useState<PeerDevice[]>([]);
  const [refreshing, setRefreshing] = useState(false);
  const [iosIcloudBound, setIosIcloudBound] = useState<string | null>(null);
  const [progCtxMenu, setProgCtxMenu] = useState<{
    x: number;
    y: number;
    transferId: string;
  } | null>(null);
  const [peerCtxMenu, setPeerCtxMenu] = useState<{
    x: number;
    y: number;
    deviceId: string;
    deviceName: string;
  } | null>(null);
  const [showUnifiedBrowser, setShowUnifiedBrowser] = useState(false);
  const [showLocalRoomPass, setShowLocalRoomPass] = useState(false);
  const [filePickerMenu, setFilePickerMenu] = useState<{
    x: number;
    y: number;
  } | null>(null);
  const relPathMapRef = useRef<Map<string, string>>(new Map());
  const peerGridRef = useRef<HTMLDivElement | null>(null);
  const [peerGridLayout, setPeerGridLayout] = useState<{
    cols: number;
    cardWidth: number | null;
  }>({ cols: 3, cardWidth: null });
  const lastDomDragRef = useRef<{ x: number; y: number; ts: number } | null>(null);
  const [history, setHistory] = useState<TransferRecord[]>([]);
  const [showFullHistoryModal, setShowFullHistoryModal] = useState(false);
  const [fullHistoryPath, setFullHistoryPath] = useState("");
  const [fullHistoryList, setFullHistoryList] = useState<TransferRecord[]>([]);
  const isVisibleRef = useRef(isVisible);
  isVisibleRef.current = isVisible;
  const hideOfflinePeersRef = useRef(hideOfflinePeers);
  hideOfflinePeersRef.current = hideOfflinePeers;
  const hasCustomRelayRef = useRef(hasCustomRelay);
  hasCustomRelayRef.current = hasCustomRelay;
  const effectiveMaxHistory =
    maxHistoryDisplay && maxHistoryDisplay > 0
      ? Math.max(5, Math.min(500, maxHistoryDisplay))
      : platform.is_mobile
      ? 10
      : 20;
  const effectiveMaxHistoryRef = useRef(effectiveMaxHistory);
  effectiveMaxHistoryRef.current = effectiveMaxHistory;
  const [liveClip, setLiveClip] = useState<LiveClipboardState>({
    kind: "empty",
    source_device: "",
    sync_state: "local",
    summary: "",
    file_names: [],
    file_paths: [],
    size_bytes: 0,
    updated_at: "",
  });

  const [selectedLanIds, setSelectedLanIds] = useState<string[]>([]);
  const [selectedCloudIds, setSelectedCloudIds] = useState<string[]>([]);

  const [cloudStatus, setCloudStatus] = useState<CloudRoomStatus>({
    connected: false,
    connecting: false,
    room_masked: "",
    relay_endpoint: "mqtts://broker.emqx.io:8883",
    error: null,
    peers: [],
  });

  const [peerPinInput, setPeerPinInput] = useState("");
  const [activeTransfers, setActiveTransfers] = useState<
    Record<string, TransferProgressPayload>
  >({});
  const activeTransfersRef = useRef<Record<string, TransferProgressPayload>>({});
  activeTransfersRef.current = activeTransfers;
  const [incomingInterrupted, setIncomingInterrupted] = useState<{
    fileName: string;
    percent: number;
    errorMsg?: string;
  } | null>(null);
  const resumeFloorByFileRef = useRef<Map<string, number>>(new Map());
  const etaTrackerRef = useRef<
    Map<
      string,
      {
        startedAt: number;
        lastBytes: number;
        lastTs: number;
        ewmaBps: number;
      }
    >
  >(new Map());
  const uiModeRef = useRef<"standard" | "compact">(uiMode);
  uiModeRef.current = uiMode;
  const lastToastedDetailRef = useRef<Map<string, string>>(new Map());
  const peerCardNodesRef = useRef<Map<string, HTMLDivElement>>(new Map());
  const prevPeerRectsRef = useRef<Map<string, DOMRect>>(new Map());
  const [batchProgress, setBatchProgress] = useState<{
    currentIndex: number;
    totalFiles: number;
    currentFileName: string;
  } | null>(null);
  // v0.42.0 Item #9: Parallel multi-device progress tracking (each device has its own live bar + 1 shared overall bar at bottom!)
  const [multiDeviceBatch, setMultiDeviceBatch] = useState<{
    batchBase: string;
    totalFilesPerDevice: number;
    devices: Record<
      string,
      {
        deviceId: string;
        deviceName: string;
        batchId: string;
        currentIndex: number;
        filePct: number;
        completed: boolean;
        failed: boolean;
      }
    >;
  } | null>(null);
  const batchTargetNameMapRef = useRef<Map<string, string>>(new Map());
  const [retryJob, setRetryJob] = useState<RetryJob | null>(null);
  const [lastFileBatch, setLastFileBatch] = useState<{
    filePaths: string[];
    directTarget?: DirectTarget;
  } | null>(null);
  const [sending, setSending] = useState(false);
  const [fileTransferBusy, setFileTransferBusy] = useState(false);
  const [transferQueue, setTransferQueue] = useState<QueuedTransferJob[]>([]);
  const transferQueueRef = useRef<QueuedTransferJob[]>([]);
  const isTransferBusyRef = useRef(false);
  const [activeOutgoingTarget, setActiveOutgoingTarget] = useState<string>("");
  const activeOutgoingRunRef = useRef<{
    job: QueuedTransferJob;
    currentFileIdx: number;
  } | null>(null);
  const activeOutgoingTransferIdRef = useRef<string | null>(null);
  const activeOutgoingBatchIdRef = useRef<string | null>(null);
  const preemptingFlagRef = useRef(false);
  const cancelledTransferIdsRef = useRef<Set<string>>(new Set());
  const cancelledBatchIdsRef = useRef<Set<string>>(new Set());

  // Multi-task queue drag-reorder + preempt state & right-click menu (v0.32.0 Item #4)
  const [queueCtxMenu, setQueueCtxMenu] = useState<{
    x: number;
    y: number;
    jobId: string;
  } | null>(null);
  const [queueDrag, setQueueDrag] = useState<{
    jobId: string;
    fromIndex: number;
    hoverTarget: { kind: "top" } | { kind: "index"; index: number } | null;
  } | null>(null);
  const queueDragStartRef = useRef<{
    jobId: string;
    fromIndex: number;
    startX: number;
    startY: number;
    active: boolean;
  } | null>(null);
  const queueDragRef = useRef(queueDrag);
  queueDragRef.current = queueDrag;

  const activeTransferList = useMemo(
    () => Object.values(activeTransfers),
    [activeTransfers]
  );
  // v0.47.0 Item #5: Group active transfers cleanly by direction (1 unified card for outgoing, 1 for incoming)
  // so directory / multi-file / multi-device transfers list active files cleanly on top + ONE total progress bar at bottom!
  const activeTransferGroups = useMemo(() => {
    const outgoing: TransferProgressPayload[] = [];
    const incoming: TransferProgressPayload[] = [];
    for (const p of activeTransferList) {
      if (p.direction === "outgoing") outgoing.push(p);
      else incoming.push(p);
    }
    const sortEntries = (list: TransferProgressPayload[]) =>
      list.sort((a, b) => {
        const aDone = a.status === "completed" || a.percent >= 100 ? 1 : 0;
        const bDone = b.status === "completed" || b.percent >= 100 ? 1 : 0;
        if (aDone !== bDone) return aDone - bDone;
        const ba = a.batch_id || "";
        const bb = b.batch_id || "";
        if (ba !== bb) return ba.localeCompare(bb);
        const ia = a.batch_index ?? 0;
        const ib = b.batch_index ?? 0;
        if (ia !== ib) return ia - ib;
        return a.transfer_id.localeCompare(b.transfer_id);
      });
    const groups: Array<{
      direction: "outgoing" | "incoming";
      items: TransferProgressPayload[];
    }> = [];
    if (outgoing.length > 0) {
      groups.push({ direction: "outgoing", items: sortEntries(outgoing) });
    }
    if (incoming.length > 0) {
      groups.push({ direction: "incoming", items: sortEntries(incoming) });
    }
    return groups;
  }, [activeTransferList]);
  const hasActiveIncoming = useMemo(
    () => activeTransferList.some((p) => p.direction === "incoming"),
    [activeTransferList]
  );

  // Target Destination Folder Tags (Item #3)
  const [targetDirTags, setTargetDirTags] = useState<string[]>(() =>
    loadTargetDirTags()
  );
  const [activeTargetDir, setActiveTargetDir] = useState<string>(() =>
    loadActiveTargetDir()
  );
  const [addingTargetDir, setAddingTargetDir] = useState(false);
  const [newTargetDirInput, setNewTargetDirInput] = useState("");
  const activeTargetDirRef = useRef<string>(activeTargetDir);
  activeTargetDirRef.current = activeTargetDir;

  // Top-level staged files / folders queue + fast 1-level size & file-count summary (v0.39.0 Item #3)
  const [pendingSharedQueue, setPendingSharedQueue] = useState<string[]>([]);
  const [stagedSummary, setStagedSummary] = useState<StagedPathsSummary | null>(
    null
  );
  const [expandingStaged, setExpandingStaged] = useState(false);

  useEffect(() => {
    if (pendingSharedQueue.length === 0) {
      setStagedSummary(null);
      return;
    }
    let cancelled = false;
    summarizeStagedPaths(pendingSharedQueue)
      .then((res) => {
        if (!cancelled) setStagedSummary(res);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [pendingSharedQueue]);

  const handleSelectTargetDir = (dir: string) => {
    setActiveTargetDir(dir);
    saveActiveTargetDir(dir);
  };

  const handleAddTargetDirTag = (rawPath?: string) => {
    const val = (rawPath ?? newTargetDirInput).trim();
    if (!val) return;
    setTargetDirTags((prev) => {
      const next = prev.includes(val) ? prev : [...prev, val];
      saveTargetDirTags(next);
      return next;
    });
    handleSelectTargetDir(val);
    setNewTargetDirInput("");
    setAddingTargetDir(false);
  };

  const handleRemoveTargetDirTag = (dir: string, e: React.MouseEvent) => {
    e.stopPropagation();
    setTargetDirTags((prev) => {
      const next = prev.filter((x) => x !== dir);
      saveTargetDirTags(next);
      return next;
    });
    if (activeTargetDir === dir) {
      handleSelectTargetDir("");
    }
  };

  // Desktop Drag-and-Drop hover target
  const [dropHover, setDropHover] = useState<DropHoverTarget>(null);

  // Context Menu for Live Shared Clipboard (Item #6)
  const [liveClipCtxMenu, setLiveClipCtxMenu] = useState<{
    x: number;
    y: number;
  } | null>(null);

  // Context Menu for Transfer History (Right-click on Desktop / Long-press on Mobile)
  const [histCtxMenu, setHistCtxMenu] = useState<{
    x: number;
    y: number;
    targetId: string;
  } | null>(null);

  // Context Menu for Target Directory Tags (Item #9: Right-click Copy / Delete + Ctrl+C)
  const [dirTagCtxMenu, setDirTagCtxMenu] = useState<{
    x: number;
    y: number;
    dir: string;
  } | null>(null);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "c") {
        const activeDir = activeTargetDirRef.current.trim();
        if (!activeDir) return;
        const tag = (e.target as HTMLElement | null)?.tagName;
        if (tag === "INPUT" || tag === "TEXTAREA") return;
        if (window.getSelection()?.toString()) return;
        e.preventDefault();
        copyTextToClipboard(activeDir)
          .then(() =>
            onToast(
              lang === "zh"
                ? `已复制目录路径：${activeDir}`
                : `Copied path: ${activeDir}`,
              "success"
            )
          )
          .catch(() => {});
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [lang, onToast]);

  useEffect(() => {
    if (!showFullHistoryModal) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        setShowFullHistoryModal(false);
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [showFullHistoryModal]);

  useEffect(() => {
    if (!dirTagCtxMenu) return;
    const close = () => setDirTagCtxMenu(null);
    const closeOnScroll = (e: Event) => {
      if ((e.target as HTMLElement | null)?.closest?.(".floating-context-menu")) return;
      setDirTagCtxMenu(null);
    };
    window.addEventListener("click", close);
    window.addEventListener("scroll", closeOnScroll, true);
    return () => {
      window.removeEventListener("click", close);
      window.removeEventListener("scroll", closeOnScroll, true);
    };
  }, [dirTagCtxMenu]);

  // Multi-file Open / Open Folder popup menu (Item #8)
  const [batchMenu, setBatchMenu] = useState<{
    x: number;
    y: number;
    mode: "open" | "folder";
    paths: string[];
  } | null>(null);
  const stagedBoxRef = useRef<HTMLDivElement | null>(null);
  const [stagedDash, setStagedDash] = useState({ dash: 5, gap: 4, step: 9 });

  useEffect(() => {
    const el = stagedBoxRef.current;
    if (!el || pendingSharedQueue.length === 0) return;
    const recalc = () => {
      const rect = el.getBoundingClientRect();
      const r = 10;
      const w = Math.max(20, rect.width - 1);
      const h = Math.max(20, rect.height - 1);
      const perimeter = 2 * (w + h - 4 * r) + 2 * Math.PI * r;
      const count = Math.max(8, Math.round(perimeter / 9));
      const period = perimeter / count;
      setStagedDash({
        dash: period * 0.56,
        gap: period * 0.44,
        step: period,
      });
    };
    recalc();
    const ro = new ResizeObserver(recalc);
    ro.observe(el);
    return () => ro.disconnect();
  }, [pendingSharedQueue.length]);

  const longPressTimerRef = useRef<number | null>(null);
  const histMenuRef = useRef<HTMLDivElement | null>(null);
  useLayoutEffect(() => {
    const el = histMenuRef.current;
    if (!histCtxMenu || !el) return;
    const rect = el.getBoundingClientRect();
    const nx = Math.max(8, Math.min(histCtxMenu.x, window.innerWidth - rect.width - 8));
    const ny = Math.max(8, Math.min(histCtxMenu.y, window.innerHeight - rect.height - 8));
    if (Math.abs(nx - histCtxMenu.x) > 1 || Math.abs(ny - histCtxMenu.y) > 1) {
      setHistCtxMenu({ ...histCtxMenu, x: nx, y: ny });
    }
  }, [histCtxMenu]);
  // Pointer-based native OS file drag-out (bypasses WebView2 HTML5 OLE drag collision! Item #12)
  const nativeDragStartRef = useRef<{ x: number; y: number; paths: string[] } | null>(null);

  // Refs for latest state inside Tauri drag-drop listener
  const peersRef = useRef<PeerDevice[]>([]);
  const cloudStatusRef = useRef<CloudRoomStatus>(cloudStatus);
  const selectedLanRef = useRef<string[]>([]);
  const selectedCloudRef = useRef<string[]>([]);
  peersRef.current = peers;
  cloudStatusRef.current = cloudStatus;
  selectedLanRef.current = selectedLanIds;
  selectedCloudRef.current = selectedCloudIds;

  // Mobile hidden file/photo/camera inputs
  const photoInputRef = useRef<HTMLInputElement | null>(null);
  const cameraInputRef = useRef<HTMLInputElement | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  // Sync checked & unchecked (blocked) peers to Rust backend for mutual visibility & clipboard sync (Items #2 & #7)
  useEffect(() => {
    const merged = Array.from(
      new Set([...selectedLanIds, ...selectedCloudIds])
    );
    const blocked = new Set<string>();
    const prefs = loadPeerSyncPrefs();
    for (const [id, enabled] of Object.entries(prefs)) {
      if (enabled === false) blocked.add(id);
    }
    for (const p of peers) {
      if (!selectedLanIds.includes(p.device_id)) {
        blocked.add(p.device_id);
        blocked.add(`${p.device_name.trim().toLowerCase()}::${p.os.trim().toLowerCase()}`);
      }
    }
    for (const cp of cloudStatus.peers) {
      if (cp.online !== false && !selectedCloudIds.includes(cp.device_id)) {
        blocked.add(cp.device_id);
        blocked.add(`${cp.device_name.trim().toLowerCase()}::${cp.os.trim().toLowerCase()}`);
      }
    }
    p2pSetSyncPeers(merged, Array.from(blocked)).catch(() => {});
  }, [selectedLanIds, selectedCloudIds, peers, cloudStatus.peers]);

  const refreshStatus = async () => {
    try {
      const [
        { profile, peers: pList, history: hist, liveClipboard },
        cStat,
      ] = await Promise.all([p2pGetStatus(), cloudGetStatus()]);
      if (profile) setLocalProfile(profile);
      setPeers(pList);
      setHistory(hist);
      setLiveClip(liveClipboard);
      setCloudStatus(cStat);

      // Strictly obey persisted user check/uncheck preferences (never auto-recheck an unchecked device!)
      setSelectedLanIds(computeCheckedIds(pList.map((p) => p.device_id)));
      setSelectedCloudIds(
        computeCheckedIds(cStat.peers.map((cp) => cp.device_id))
      );
    } catch {
      // ignore
    }
  };

  const handleFullRefreshReconnect = async () => {
    if (refreshing) return;
    setRefreshing(true);
    try {
      await cloudReconnectRoom();
      await refreshStatus();
      const onlineKeys = new Set<string>();
      for (const p of peersRef.current) {
        onlineKeys.add(p.device_name.trim().toLowerCase());
      }
      for (const cp of cloudStatusRef.current.peers) {
        if (cp.online !== false) {
          onlineKeys.add(cp.device_name.trim().toLowerCase());
        }
      }
      const onlineNow = onlineKeys.size;
      onToast(
        lang === "zh"
          ? `刷新完成（当前在线 ${onlineNow} 台设备）`
          : `Refreshed (${onlineNow} online device(s))`,
        "success"
      );
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      setRefreshing(false);
    }
  };

  useEffect(() => {
    if (platform.os === "ios") {
      iosGetIcloudDownloadsBookmark()
        .then((p) => setIosIcloudBound(p))
        .catch(() => {});
    }
  }, [platform.os]);

  useEffect(() => {
    refreshStatus().then(() => {});
    // v0.36.0 Item #9: Real-time push events drive all updates; gentle 15s fallback ONLY when window & tab are visible!
    const timer = window.setInterval(() => {
      if (document.visibilityState === "visible" && isVisibleRef.current) {
        refreshStatus();
      }
    }, 15000);
    const onVis = () => {
      if (document.visibilityState === "visible" && isVisibleRef.current) {
        refreshStatus();
      }
    };
    document.addEventListener("visibilitychange", onVis);

    let unlistenPeers: (() => void) | null = null;
    let unlistenCloud: (() => void) | null = null;
    let unlistenTransfer: (() => void) | null = null;
    let unlistenProgress: (() => void) | null = null;
    let unlistenBatchCancelled: (() => void) | null = null;
    let unlistenLiveClip: (() => void) | null = null;

    subscribeTauriEvent<PeerDevice[]>("p2p://peers-updated", (list) => {
      setPeers(list);
      setSelectedLanIds(computeCheckedIds(list.map((p) => p.device_id)));
    }).then((fn) => (unlistenPeers = fn));

    subscribeTauriEvent<CloudRoomStatus>("cloud://status", (st) => {
      setCloudStatus(st);
      setSelectedCloudIds(
        computeCheckedIds(st.peers.map((cp) => cp.device_id))
      );
    }).then((fn) => (unlistenCloud = fn));

    subscribeTauriEvent<LiveClipboardState>("p2p://live-clipboard", (lc) => {
      setLiveClip(lc);
    }).then((fn) => (unlistenLiveClip = fn));

    subscribeTauriEvent<TransferRecord>("p2p://transfer", (rec) => {
      setHistory((prev) =>
        [rec, ...prev.filter((r) => r.id !== rec.id)].slice(
          0,
          effectiveMaxHistoryRef.current
        )
      );
      if (rec.direction === "incoming") {
        onToast(
          lang === "zh"
            ? `收到「${rec.peer_name}」：${rec.summary}`
            : `Received from ${rec.peer_name}: ${rec.summary}`,
          "success"
        );
      }
      setTimeout(() => {
        setActiveTransfers((prev) => {
          let changed = false;
          const next = { ...prev };
          for (const [id, p] of Object.entries(next)) {
            const hasMoreInBatch =
              p.batch_total != null &&
              p.batch_total > 1 &&
              (p.batch_index ?? 0) + 1 < p.batch_total;
            if (
              !hasMoreInBatch &&
              p.direction === rec.direction &&
              (p.status === "completed" || p.percent >= 100)
            ) {
              delete next[id];
              changed = true;
            }
          }
          return changed ? next : prev;
        });
      }, 900);
    }).then((fn) => (unlistenTransfer = fn));

    // Bidirectional whole-batch cancellation sync (v0.37.0 Item #9)
    subscribeTauriEvent<string>("p2p://batch-cancelled", (bid) => {
      if (!bid) return;
      cancelledBatchIdsRef.current.add(bid);
      setActiveTransfers((prev) => {
        let changed = false;
        const next = { ...prev };
        for (const [id, p] of Object.entries(next)) {
          if (p.batch_id === bid) {
            cancelledTransferIdsRef.current.add(id);
            resumeFloorByFileRef.current.delete(id);
            delete next[id];
            changed = true;
          }
        }
        return changed ? next : prev;
      });
      if (
        activeOutgoingBatchIdRef.current === bid &&
        activeOutgoingTransferIdRef.current
      ) {
        const tid = activeOutgoingTransferIdRef.current;
        activeOutgoingTransferIdRef.current = null;
        cancelActiveTransfer(tid, bid).catch(() => {});
      }
    }).then((fn) => (unlistenBatchCancelled = fn));

    subscribeTauriEvent<TransferProgressPayload>("p2p://progress", (prog) => {
      const tid = prog.transfer_id;
      if (prog.status === "cancelled") {
        // Strict immediate bidirectional cancel cleanup (v0.37.0 Items #5 & #9):
        // Never allow late zombie progress packets for a cancelled transfer to resurrect its bar!
        cancelledTransferIdsRef.current.add(tid);
        if (prog.batch_id) {
          cancelledBatchIdsRef.current.add(prog.batch_id);
        }
        if (cancelledTransferIdsRef.current.size > 160) {
          const first = cancelledTransferIdsRef.current.values().next().value;
          if (first) cancelledTransferIdsRef.current.delete(first);
        }
        resumeFloorByFileRef.current.delete(tid);
        etaTrackerRef.current.delete(tid);
        if (activeOutgoingTransferIdRef.current === tid) {
          activeOutgoingTransferIdRef.current = null;
        }
        setActiveTransfers((prev) => {
          const next = { ...prev };
          let changed = false;
          if (next[tid]) {
            delete next[tid];
            changed = true;
          }
          if (prog.batch_id) {
            for (const [id, p] of Object.entries(next)) {
              if (p.batch_id === prog.batch_id) {
                delete next[id];
                changed = true;
              }
            }
          }
          return changed ? next : prev;
        });
        return;
      }

      if (
        cancelledTransferIdsRef.current.has(tid) ||
        (prog.batch_id && cancelledBatchIdsRef.current.has(prog.batch_id))
      ) {
        return;
      }

      if (prog.status === "error") {
        cancelledTransferIdsRef.current.add(tid);
        resumeFloorByFileRef.current.delete(tid);
        etaTrackerRef.current.delete(tid);
        lastToastedDetailRef.current.delete(tid);
        if (activeOutgoingTransferIdRef.current === tid) {
          activeOutgoingTransferIdRef.current = null;
        }
        if (prog.direction === "incoming") {
          setIncomingInterrupted({
            fileName: prog.file_name,
            percent: Math.max(
              prog.percent,
              resumeFloorByFileRef.current.get(tid) || 0
            ),
            errorMsg: prog.status_detail || undefined,
          });
          if (prog.status_detail) {
            onToast(
              lang === "zh"
                ? `接收「${prog.file_name || "文件"}」失败：${prog.status_detail}`
                : `Receive failed (${prog.file_name || "file"}): ${prog.status_detail}`,
              "error"
            );
          }
        }
        setActiveTransfers((prev) => {
          if (!prev[tid]) return prev;
          const next = { ...prev };
          delete next[tid];
          return next;
        });
      } else if (prog.status === "completed" || prog.percent >= 100) {
        resumeFloorByFileRef.current.delete(tid);
        etaTrackerRef.current.delete(tid);
        lastToastedDetailRef.current.delete(tid);
        if (activeOutgoingTransferIdRef.current === tid) {
          activeOutgoingTransferIdRef.current = null;
        }
        if (prog.direction === "incoming") {
          setIncomingInterrupted(null);
        }
        const hasMoreInBatch =
          prog.batch_total != null &&
          prog.batch_total > 1 &&
          (prog.batch_index ?? 0) + 1 < prog.batch_total;
        let hasOtherActiveInSameBatch = false;
        setActiveTransfers((prev) => {
          const next: Record<string, TransferProgressPayload> = { ...prev };
          // v0.47.0 Item #5: Immediately evict ANY earlier completed subfiles in the same (direction, batch_id)
          // so rapid small files inside a folder NEVER pile up into dozens of lingering 100% progress cards!
          for (const [oldId, oldP] of Object.entries(next)) {
            if (oldId === tid) continue;
            const sameDir = oldP.direction === prog.direction;
            const sameBatch =
              prog.batch_id && oldP.batch_id
                ? oldP.batch_id === prog.batch_id
                : !prog.batch_id && !oldP.batch_id;
            if (!sameDir || !sameBatch) continue;
            if (oldP.status === "completed" || oldP.percent >= 100) {
              resumeFloorByFileRef.current.delete(oldId);
              etaTrackerRef.current.delete(oldId);
              lastToastedDetailRef.current.delete(oldId);
              delete next[oldId];
            } else {
              hasOtherActiveInSameBatch = true;
            }
          }
          next[tid] = {
            ...prog,
            file_name: prog.file_name || prev[tid]?.file_name || "",
            total_bytes: prog.total_bytes || prev[tid]?.total_bytes || 0,
            batch_id: prog.batch_id ?? prev[tid]?.batch_id ?? null,
            batch_index: prog.batch_index ?? prev[tid]?.batch_index ?? null,
            batch_total: prog.batch_total ?? prev[tid]?.batch_total ?? null,
            channel_label: prog.channel_label ?? prev[tid]?.channel_label ?? null,
          };
          return next;
        });
        // v0.37.0 Item #6 + v0.47.0 Item #5: Keep ONLY the single latest completed subfile as a seamless non-flicker
        // bridge while waiting for file k+1; if another file in the same batch is already transferring, clear promptly!
        const clearDelayMs =
          hasMoreInBatch && !hasOtherActiveInSameBatch ? 12000 : 500;
        setTimeout(() => {
          setActiveTransfers((prev) => {
            if (!prev[tid]) return prev;
            const next = { ...prev };
            delete next[tid];
            return next;
          });
        }, clearDelayMs);
      } else {
        if (prog.direction === "outgoing") {
          activeOutgoingTransferIdRef.current = tid;
        } else if (prog.direction === "incoming") {
          setIncomingInterrupted(null);
        }
        // v0.40.0 Item #1: Smooth EWMA speed tracking per transfer_id for jitter-free ETA prediction!
        if (prog.status === "transferring" && prog.transferred_bytes > 0) {
          const now = Date.now();
          const prevTrack = etaTrackerRef.current.get(tid);
          if (!prevTrack) {
            etaTrackerRef.current.set(tid, {
              startedAt: now,
              lastBytes: prog.transferred_bytes,
              lastTs: now,
              ewmaBps: prog.speed_bps > 0 ? prog.speed_bps : 0,
            });
          } else {
            const dtSec = (now - prevTrack.lastTs) / 1000;
            const dBytes = prog.transferred_bytes - prevTrack.lastBytes;
            let sampleBps = prog.speed_bps > 0 ? prog.speed_bps : 0;
            if (dtSec >= 0.25 && dBytes > 0) {
              const instBps = dBytes / dtSec;
              sampleBps = sampleBps > 0 ? instBps * 0.6 + sampleBps * 0.4 : instBps;
            }
            if (sampleBps > 0) {
              prevTrack.ewmaBps =
                prevTrack.ewmaBps > 0
                  ? prevTrack.ewmaBps * 0.72 + sampleBps * 0.28
                  : sampleBps;
            }
            if (dBytes > 0) {
              prevTrack.lastBytes = prog.transferred_bytes;
              prevTrack.lastTs = now;
            }
          }
        }
        // v0.39.0 Item #2: In Compact Mode, move channel-switch / retry / verification narration into bottom toast balloons (deduplicated)!
        if (uiModeRef.current === "compact" && prog.status_detail) {
          const prevToasted = lastToastedDetailRef.current.get(tid);
          if (prevToasted !== prog.status_detail) {
            lastToastedDetailRef.current.set(tid, prog.status_detail);
            onToast(prog.status_detail, "info");
          }
        }
        setActiveTransfers((prev) => {
          const existing = prev[tid];
          const cleaned: Record<string, TransferProgressPayload> = { ...prev };
          // Seamless handoff (Item #6 + v0.42.0 Item #9 + v0.47.0 Item #5): evict any completed entries
          // in the SAME (direction, batch_id) on every active tick so tiny completed subfiles never linger!
          for (const [oldId, oldP] of Object.entries(cleaned)) {
            if (oldId === tid) continue;
            const sameBatchFinished =
              oldP.direction === prog.direction &&
              (oldP.status === "completed" || oldP.percent >= 100) &&
              (prog.batch_id && oldP.batch_id
                ? oldP.batch_id === prog.batch_id
                : !prog.batch_id && !oldP.batch_id);
            const staleSameFileRetry =
              !existing &&
              prog.direction === "incoming" &&
              oldP.direction === "incoming" &&
              prog.file_name &&
              oldP.file_name === prog.file_name &&
              oldP.batch_id === prog.batch_id;
            if (sameBatchFinished || staleSameFileRetry) {
              if (staleSameFileRetry) cancelledTransferIdsRef.current.add(oldId);
              resumeFloorByFileRef.current.delete(oldId);
              etaTrackerRef.current.delete(oldId);
              lastToastedDetailRef.current.delete(oldId);
              delete cleaned[oldId];
            }
          }
          // Sync live per-device percentage into multiDeviceBatch overall bar!
          if (prog.direction === "outgoing" && prog.batch_id) {
            const bid = prog.batch_id;
            const bIdx = prog.batch_index ?? 0;
            const pctNow = Math.min(100, Math.max(0, prog.percent));
            setMultiDeviceBatch((mb) => {
              if (!mb) return mb;
              const entryKey = Object.keys(mb.devices).find(
                (k) => mb.devices[k].batchId === bid
              );
              if (!entryKey) return mb;
              const cur = mb.devices[entryKey];
              if (cur.completed) return mb;
              const nextIdx = Math.max(cur.currentIndex, bIdx);
              const nextPct =
                nextIdx > cur.currentIndex
                  ? pctNow
                  : Math.max(cur.filePct, pctNow);
              if (nextIdx === cur.currentIndex && Math.abs(nextPct - cur.filePct) < 0.2) {
                return mb;
              }
              return {
                ...mb,
                devices: {
                  ...mb.devices,
                  [entryKey]: {
                    ...cur,
                    currentIndex: nextIdx,
                    filePct: nextPct,
                  },
                },
              };
            });
          }
          // Strict monotonic guard keyed by transfer_id so brand-new transfers always start strictly at 0.0%
          const prevFloor = resumeFloorByFileRef.current.get(tid) || 0;
          const samePrev = existing ? existing.percent : 0;
          const nextPct =
            prog.status === "transferring"
              ? Math.max(prog.percent, prevFloor, samePrev)
              : existing
              ? Math.max(prog.percent, samePrev)
              : prog.percent;
          resumeFloorByFileRef.current.set(tid, nextPct);
          return {
            ...cleaned,
            [tid]: {
              ...prog,
              file_name: prog.file_name || existing?.file_name || "",
              total_bytes: prog.total_bytes || existing?.total_bytes || 0,
              batch_id: prog.batch_id ?? existing?.batch_id ?? null,
              batch_index: prog.batch_index ?? existing?.batch_index ?? null,
              batch_total: prog.batch_total ?? existing?.batch_total ?? null,
              channel_label: prog.channel_label ?? existing?.channel_label ?? null,
              status_detail: prog.status_detail ?? existing?.status_detail ?? null,
              percent: nextPct,
              transferred_bytes: existing
                ? Math.max(existing.transferred_bytes, prog.transferred_bytes)
                : prog.transferred_bytes,
            },
          };
        });
      }
    }).then((fn) => (unlistenProgress = fn));

    return () => {
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", onVis);
      unlistenPeers?.();
      unlistenCloud?.();
      unlistenTransfer?.();
      unlistenProgress?.();
      unlistenBatchCancelled?.();
      unlistenLiveClip?.();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Re-sync history limit & local device profile immediately when settings change or user returns to AirSync tab
  useEffect(() => {
    if (isVisible) {
      refreshStatus().catch(() => {});
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isVisible, effectiveMaxHistory, localProfileSyncKey]);

  // Desktop Zone-Aware Drag-and-Drop (Item #12: macOS native DOM dragover coord assist + exact wry logical coords)
  useEffect(() => {
    if (platform.is_mobile || !isTauriRuntime()) return;
    let unlistenDrag: (() => void) | null = null;
    let disposed = false;

    const onDomDragOver = (e: DragEvent) => {
      if (typeof e.clientX === "number" && typeof e.clientY === "number" && (e.clientX > 0 || e.clientY > 0)) {
        lastDomDragRef.current = { x: e.clientX, y: e.clientY, ts: Date.now() };
      }
    };
    window.addEventListener("dragover", onDomDragOver, true);
    window.addEventListener("dragenter", onDomDragOver, true);

    const getFreshDomCoord = () => {
      if (platform.os !== "macos") return null;
      const d = lastDomDragRef.current;
      return d && Date.now() - d.ts < 280 ? { x: d.x, y: d.y } : null;
    };

    getCurrentWebview()
      .onDragDropEvent(async (event) => {
        // v0.42.0 Item #15: ONLY intercept drag-drop when AirSync is the active visible tab!
        if (disposed || !isVisibleRef.current) return;
        const payload = event.payload;
        if (payload.type === "leave") {
          setDropHover(null);
          lastDomDragRef.current = null;
          return;
        }
        if (payload.type === "over" || payload.type === "enter") {
          const hit = hitTestDropElement(
            payload.position.x,
            payload.position.y,
            platform.os,
            getFreshDomCoord()
          );
          if (!hit) {
            setDropHover(null);
            return;
          }
          const peerId = hit.getAttribute("data-drop-peer-id");
          const zone = hit.getAttribute("data-drop-zone");
          if (peerId) {
            setDropHover({ kind: "peer", peerId });
          } else if (zone === "live-clipboard") {
            setDropHover({ kind: "live-clipboard" });
          } else if (zone === "send-files") {
            setDropHover({ kind: "send-files" });
          } else {
            setDropHover(null);
          }
          return;
        }
        if (payload.type === "drop") {
          setDropHover(null);
          const droppedPaths = payload.paths || [];
          if (droppedPaths.length === 0) return;

          const hit = hitTestDropElement(
            payload.position.x,
            payload.position.y,
            platform.os,
            getFreshDomCoord()
          );
          lastDomDragRef.current = null;
          const peerId = hit?.getAttribute("data-drop-peer-id");
          const peerKind = hit?.getAttribute("data-drop-peer-kind");
          const zone = hit?.getAttribute("data-drop-zone");

          // Zone 1: Dropped onto Live Shared Clipboard -> auto-decode image OR write files to clipboard!
          if (zone === "live-clipboard") {
            try {
              const lc = await copyFilesToClipboard(droppedPaths);
              setLiveClip(lc);
              onToast(
                lc.kind === "image"
                  ? lang === "zh"
                    ? "已自动读取图像内容写入系统剪贴板并同步"
                    : "Decoded image into OS clipboard & synced"
                  : lang === "zh"
                  ? `已将 ${droppedPaths.length} 个文件写入剪贴板并同步给已勾选设备`
                  : `Copied ${droppedPaths.length} file(s) to Live Clipboard`,
                "success"
              );
            } catch (err) {
              onToast(String(err), "error");
            }
            return;
          }

          // Zone 3: Dropped onto "选择文件 文件夹" button -> stage ONLY 1st-level explicitly dropped items! (v0.39.0 Item #3)
          if (zone === "send-files") {
            stageFilesIntoCache(droppedPaths);
            onToast(
              lang === "zh"
                ? `已载入 ${droppedPaths.length} 个项目至待推送区，点击「推送文件」发送`
                : `Staged ${droppedPaths.length} item(s) — click Push Files to send`,
              "success"
            );
            return;
          }

          // Expand any dropped directories into concrete file list WITH relative paths preserved! (Item #7)
          let expanded: string[] = droppedPaths;
          try {
            const pairs = await expandPathsWithRel(droppedPaths);
            if (pairs.length > 0) {
              expanded = pairs.map(([abs, rel]) => {
                if (rel) relPathMapRef.current.set(abs, rel);
                return abs;
              });
            }
          } catch {
            // fallback to raw paths
          }
          if (expanded.length === 0) return;

          // Zone 2: Dropped onto a specific Connected Device -> send directly to that device!
          if (peerId && peerKind === "lan") {
            const p = peersRef.current.find((x) => x.device_id === peerId);
            if (p) {
              await executeSendFilePaths(expanded, { kind: "lan", peer: p });
              return;
            }
          } else if (peerId && peerKind === "cloud") {
            const cp = cloudStatusRef.current.peers.find(
              (x) => x.device_id === peerId
            );
            if (cp) {
              // v0.43.0 Item #13: Dropping files onto an offline device queues them to auto-send once online!
              await executeSendFilePaths(expanded, {
                kind: "cloud",
                deviceId: cp.device_id,
                deviceName: cp.device_name,
              });
              return;
            }
          }

          // Anywhere else -> send to checked peers
          await executeSendFilePaths(expanded);
        }
      })
      .then((fn) => {
        if (disposed) fn();
        else unlistenDrag = fn;
      })
      .catch(() => {});

    return () => {
      disposed = true;
      window.removeEventListener("dragover", onDomDragOver, true);
      window.removeEventListener("dragenter", onDomDragOver, true);
      unlistenDrag?.();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [platform.is_mobile, platform.os, lang]);

  // Handle "Open With CineeCatch" incoming shared files from WeChat / Files App (Items #5 & #15)
  // Stages directly into the Temporary Staged Files Cache Box so user sees them immediately & taps "推送文件"!
  useEffect(() => {
    if (!incomingSharedFiles || incomingSharedFiles.length === 0) return;
    const filesToStage = [...incomingSharedFiles];
    onClearIncomingSharedFiles?.();

    (async () => {
      let expanded = filesToStage;
      try {
        const res = await expandPathsRecursive(filesToStage);
        if (res.length > 0) expanded = res;
      } catch {
        // keep original paths if expand fails
      }
      if (expanded.length === 0) return;

      setPendingSharedQueue((prev) => {
        const next = [...prev];
        for (const f of expanded) {
          const fname = baseName(f).toLowerCase();
          const filtered = next.filter(
            (ex) => baseName(ex).toLowerCase() !== fname
          );
          filtered.push(f);
          next.length = 0;
          next.push(...filtered);
        }
        return next;
      });
      refreshStatus().catch(() => {});
      onToast(
        lang === "zh"
          ? `已载入 ${expanded.length} 个共享文件，点击「推送文件」即可发送`
          : `Loaded ${expanded.length} shared file(s) — tap Push Files to send`,
        "success"
      );
    })();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [incomingSharedFiles]);

  useEffect(() => {
    if (
      !histCtxMenu &&
      !batchMenu &&
      !liveClipCtxMenu &&
      !progCtxMenu &&
      !peerCtxMenu &&
      !queueCtxMenu &&
      !filePickerMenu
    )
      return;
    const close = () => {
      setHistCtxMenu(null);
      setBatchMenu(null);
      setLiveClipCtxMenu(null);
      setProgCtxMenu(null);
      setPeerCtxMenu(null);
      setQueueCtxMenu(null);
      setFilePickerMenu(null);
    };
    const closeOnKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") close();
    };
    // NEVER close floating menus when scrolling INSIDE the menu itself! (Item #4)
    const closeOnScroll = (e: Event) => {
      if ((e.target as HTMLElement | null)?.closest?.(".floating-context-menu")) {
        return;
      }
      close();
    };
    window.addEventListener("click", close);
    window.addEventListener("keydown", closeOnKey);
    window.addEventListener("scroll", closeOnScroll, true);
    return () => {
      window.removeEventListener("click", close);
      window.removeEventListener("keydown", closeOnKey);
      window.removeEventListener("scroll", closeOnScroll, true);
    };
  }, [histCtxMenu, batchMenu, liveClipCtxMenu, progCtxMenu, peerCtxMenu, queueCtxMenu, filePickerMenu]);

  const openHistMenuAt = (clientX: number, clientY: number, id: string) => {
    const x = Math.min(clientX, window.innerWidth - 176);
    const y = Math.min(clientY, window.innerHeight - 96);
    setBatchMenu(null);
    setHistCtxMenu({ x: Math.max(8, x), y: Math.max(8, y), targetId: id });
  };

  const openBatchMenuAt = (
    e: React.MouseEvent,
    mode: "open" | "folder",
    paths: string[]
  ) => {
    e.stopPropagation();
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const x = Math.min(rect.left, window.innerWidth - 260);
    const y = Math.min(rect.bottom + 6, window.innerHeight - 240);
    setHistCtxMenu(null);
    setBatchMenu({
      x: Math.max(8, x),
      y: Math.max(8, y),
      mode,
      paths,
    });
  };

  const handleTouchStartHist = (e: React.TouchEvent, id: string) => {
    const touch = e.touches[0];
    if (!touch) return;
    const cx = touch.clientX;
    const cy = touch.clientY;
    if (longPressTimerRef.current) {
      window.clearTimeout(longPressTimerRef.current);
    }
    longPressTimerRef.current = window.setTimeout(() => {
      openHistMenuAt(cx, cy, id);
    }, 460);
  };

  const clearLongPress = () => {
    if (longPressTimerRef.current) {
      window.clearTimeout(longPressTimerRef.current);
      longPressTimerRef.current = null;
    }
  };

  const handleDeleteOneHistory = async (id: string) => {
    const updated = await p2pDeleteHistoryItem(id);
    setHistory(updated);
    setHistCtxMenu(null);
  };

  const handleClearAllHistory = async () => {
    const updated = await p2pClearHistory();
    setHistory(updated);
    setHistCtxMenu(null);
    onToast(
      lang === "zh" ? "已清空全部收发记录" : "Cleared transfer history",
      "info"
    );
  };

  // Transfer Controls: Pause / Resume / Stop / Retry + Queue Management (v0.37.0 Item #9 bidirectional sync)
  const handlePauseTransfer = async (transferId: string) => {
    try {
      const bid = activeTransfers[transferId]?.batch_id ?? null;
      await pauseActiveTransfer(transferId, bid);
      setActiveTransfers((prev) => {
        const cur = prev[transferId];
        if (!cur) return prev;
        return {
          ...prev,
          [transferId]: { ...cur, status: "paused", speed_bps: 0 },
        };
      });
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleResumeTransfer = async (transferId: string) => {
    try {
      const bid = activeTransfers[transferId]?.batch_id ?? null;
      await resumeActiveTransfer(transferId, bid);
      setActiveTransfers((prev) => {
        const cur = prev[transferId];
        if (!cur) return prev;
        return {
          ...prev,
          [transferId]: { ...cur, status: "transferring" },
        };
      });
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleStopTransfer = async (transferId: string) => {
    try {
      const curProg = activeTransfers[transferId];
      const targetDir = curProg?.direction;
      const bid =
        curProg?.batch_id ??
        (targetDir === "outgoing" ? activeOutgoingBatchIdRef.current : null);
      cancelledTransferIdsRef.current.add(transferId);
      if (bid) {
        cancelledBatchIdsRef.current.add(bid);
      }
      resumeFloorByFileRef.current.delete(transferId);
      if (activeOutgoingTransferIdRef.current === transferId) {
        activeOutgoingTransferIdRef.current = null;
      }
      setActiveTransfers((prev) => {
        const next = { ...prev };
        let changed = false;
        if (next[transferId]) {
          delete next[transferId];
          changed = true;
        }
        if (bid) {
          for (const [id, p] of Object.entries(next)) {
            if (p.batch_id === bid) {
              delete next[id];
              changed = true;
            }
          }
        }
        return changed ? next : prev;
      });
      await cancelActiveTransfer(transferId, bid);
      const queuedLeft =
        targetDir === "outgoing" ? transferQueueRef.current.length : 0;
      onToast(
        queuedLeft > 0
          ? lang === "zh"
            ? `已停止当前任务，自动开始下一个排队任务（队列剩余 ${queuedLeft} 个）`
            : `Stopped current task — starting next queued task (${queuedLeft} remaining)`
          : lang === "zh"
          ? "已停止传输（双方进度已同步清理）"
          : "Transfer stopped on both ends",
        "info"
      );
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleRetryStalledTransfer = async (transferId: string) => {
    const bid = activeTransfers[transferId]?.batch_id ?? null;
    cancelledTransferIdsRef.current.add(transferId);
    if (bid) cancelledBatchIdsRef.current.add(bid);
    resumeFloorByFileRef.current.delete(transferId);
    if (activeOutgoingTransferIdRef.current === transferId) {
      activeOutgoingTransferIdRef.current = null;
    }
    setActiveTransfers((prev) => {
      if (!prev[transferId]) return prev;
      const next = { ...prev };
      delete next[transferId];
      return next;
    });
    await cancelActiveTransfer(transferId, bid).catch(() => {});
    if (lastFileBatch) {
      executeSendFilePaths(
        lastFileBatch.filePaths,
        lastFileBatch.directTarget,
        { prepend: true }
      );
    }
  };

  // v0.47.0 Item #5: Unified group controls acting cleanly on all active file rows in a single transfer card
  const handlePauseTransferGroup = async (items: TransferProgressPayload[]) => {
    const activeItems = items.filter(
      (p) => p.status !== "completed" && p.status !== "paused"
    );
    const targets = activeItems.length > 0 ? activeItems : items;
    await Promise.all(targets.map((p) => handlePauseTransfer(p.transfer_id)));
  };

  const handleResumeTransferGroup = async (items: TransferProgressPayload[]) => {
    const pausedItems = items.filter((p) => p.status === "paused");
    const targets = pausedItems.length > 0 ? pausedItems : items;
    await Promise.all(targets.map((p) => handleResumeTransfer(p.transfer_id)));
  };

  const handleStopTransferGroup = async (items: TransferProgressPayload[]) => {
    if (items.length <= 1 && items[0]) {
      await handleStopTransfer(items[0].transfer_id);
      return;
    }
    try {
      const targetDir = items[0]?.direction;
      const bids = new Set<string>();
      const tids = new Set<string>();
      for (const p of items) {
        tids.add(p.transfer_id);
        cancelledTransferIdsRef.current.add(p.transfer_id);
        resumeFloorByFileRef.current.delete(p.transfer_id);
        if (activeOutgoingTransferIdRef.current === p.transfer_id) {
          activeOutgoingTransferIdRef.current = null;
        }
        if (p.batch_id) {
          bids.add(p.batch_id);
          cancelledBatchIdsRef.current.add(p.batch_id);
        }
      }
      if (targetDir === "outgoing" && activeOutgoingBatchIdRef.current) {
        bids.add(activeOutgoingBatchIdRef.current);
        cancelledBatchIdsRef.current.add(activeOutgoingBatchIdRef.current);
      }
      setActiveTransfers((prev) => {
        const next = { ...prev };
        let changed = false;
        for (const [id, p] of Object.entries(next)) {
          if (tids.has(id) || (p.batch_id && bids.has(p.batch_id))) {
            delete next[id];
            changed = true;
          }
        }
        return changed ? next : prev;
      });
      await Promise.all(
        items.map((p) =>
          cancelActiveTransfer(
            p.transfer_id,
            p.batch_id ??
              (p.direction === "outgoing" ? activeOutgoingBatchIdRef.current : null)
          ).catch(() => {})
        )
      );
      const queuedLeft =
        targetDir === "outgoing" ? transferQueueRef.current.length : 0;
      onToast(
        queuedLeft > 0
          ? lang === "zh"
            ? `已停止当前任务，自动开始下一个排队任务（队列剩余 ${queuedLeft} 个）`
            : `Stopped current task — starting next queued task (${queuedLeft} remaining)`
          : lang === "zh"
          ? "已停止传输（双方进度已同步清理）"
          : "Transfer stopped on both ends",
        "info"
      );
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleRetryTransferGroup = async (items: TransferProgressPayload[]) => {
    for (const p of items) {
      cancelledTransferIdsRef.current.add(p.transfer_id);
      if (p.batch_id) cancelledBatchIdsRef.current.add(p.batch_id);
      resumeFloorByFileRef.current.delete(p.transfer_id);
      if (activeOutgoingTransferIdRef.current === p.transfer_id) {
        activeOutgoingTransferIdRef.current = null;
      }
    }
    setActiveTransfers((prev) => {
      const next = { ...prev };
      for (const p of items) delete next[p.transfer_id];
      return next;
    });
    await Promise.all(
      items.map((p) =>
        cancelActiveTransfer(p.transfer_id, p.batch_id ?? null).catch(() => {})
      )
    );
    if (lastFileBatch) {
      executeSendFilePaths(
        lastFileBatch.filePaths,
        lastFileBatch.directTarget,
        { prepend: true }
      );
    }
  };

  const handleMoveQueuedJob = (jobId: string, toIndex: number) => {
    const list = [...transferQueueRef.current];
    const fromIdx = list.findIndex((j) => j.id === jobId);
    if (fromIdx === -1) return;
    const clamped = Math.max(0, Math.min(list.length - 1, toIndex));
    if (fromIdx === clamped) return;
    const [moved] = list.splice(fromIdx, 1);
    list.splice(clamped, 0, moved);
    transferQueueRef.current = list;
    setTransferQueue(list);
  };

  /**
   * Drag-to-Top / Prioritize Immediately (v0.32.0 Item #4 & v0.43.0 Item #9):
   * Preempt-pauses the currently transferring top job while PRESERVING its Receiver piece cache (`pipe_<resume_key>`)
   * and current progress percentage so resuming continues seamlessly from the saved breakpoint!
   */
  const handlePreemptWithQueuedJob = async (jobId: string) => {
    const list = [...transferQueueRef.current];
    const idx = list.findIndex((j) => j.id === jobId);
    if (idx === -1) return;
    if (list[idx].waitingForOfflinePeer) {
      onToast(
        lang === "zh"
          ? `「${list[idx].waitingForOfflinePeer?.deviceName}」当前离线，待对方上线后将自动优先发送`
          : `"${list[idx].waitingForOfflinePeer?.deviceName}" is offline — will auto-start when online`,
        "info"
      );
      return;
    }
    const [chosen] = list.splice(idx, 1);
    const priorityJob: QueuedTransferJob = { ...chosen, pausedByPreempt: false };

    const running = activeOutgoingRunRef.current;
    if (running && isTransferBusyRef.current) {
      const curTid = activeOutgoingTransferIdRef.current;
      const curBid = activeOutgoingBatchIdRef.current;
      // Capture live progress percentage before preempting so queue card reflects exact saved breakpoint!
      let livePct = 0;
      if (curTid && activeTransfersRef.current[curTid]) {
        livePct = activeTransfersRef.current[curTid].percent || 0;
      } else {
        for (const p of Object.values(activeTransfersRef.current)) {
          if (p.direction === "outgoing" && p.percent > livePct) {
            livePct = p.percent;
          }
        }
      }
      const remFiles = running.job.filePaths.slice(running.currentFileIdx);
      const pausedFiles = remFiles.length > 0 ? remFiles : running.job.filePaths;
      const pausedSummary =
        pausedFiles.length === 1
          ? baseName(pausedFiles[0])
          : lang === "zh"
          ? `${baseName(pausedFiles[0])} 等 ${pausedFiles.length} 个文件`
          : `${baseName(pausedFiles[0])} (+${pausedFiles.length - 1} files)`;
      const pausedJob: QueuedTransferJob = {
        ...running.job,
        id: `qjob-paused-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
        filePaths: pausedFiles,
        fileSummary: pausedSummary,
        pausedByPreempt: true,
        pausedPercent: livePct > 0.2 ? Math.min(99.5, livePct) : undefined,
      };
      transferQueueRef.current = [priorityJob, pausedJob, ...list];
      setTransferQueue([...transferQueueRef.current]);
      preemptingFlagRef.current = true;

      if (curTid) {
        cancelledTransferIdsRef.current.add(curTid);
        resumeFloorByFileRef.current.delete(curTid);
        activeOutgoingTransferIdRef.current = null;
        setActiveTransfers((prev) => {
          if (!prev[curTid]) return prev;
          const next = { ...prev };
          delete next[curTid];
          return next;
        });
        // preserveResume = true keeps Receiver's `pipe_<resume_key>` intact for instant breakpoint resume!
        await cancelActiveTransfer(curTid, curBid, true).catch(() => {});
      }
      onToast(
        lang === "zh"
          ? pausedJob.pausedPercent
            ? `已将「${priorityJob.fileSummary}」置顶立即传输，原任务已保留 ${pausedJob.pausedPercent.toFixed(1)}% 断点进度（恢复后断点续传）`
            : `已将「${priorityJob.fileSummary}」置顶立即传输，原任务已暂停并排至队列第 1 位（支持断点续传）`
          : pausedJob.pausedPercent
          ? `Prioritized "${priorityJob.fileSummary}" — paused previous task at ${pausedJob.pausedPercent.toFixed(1)}% (will resume from breakpoint)`
          : `Prioritized "${priorityJob.fileSummary}" — previous task paused at Queue #1`,
        "info"
      );
    } else {
      transferQueueRef.current = [priorityJob, ...list];
      setTransferQueue([...transferQueueRef.current]);
      void drainTransferQueue();
    }
  };

  // Pointer-based drag-to-reorder & drag-to-top preemption for queued transfers (v0.32.0 Item #4)
  useEffect(() => {
    const onPointerMove = (e: PointerEvent) => {
      const st = queueDragStartRef.current;
      if (!st) return;
      if ((e.buttons & 1) === 0) {
        queueDragStartRef.current = null;
        setQueueDrag(null);
        return;
      }
      if (!st.active) {
        if (Math.hypot(e.clientX - st.startX, e.clientY - st.startY) < 6) {
          return;
        }
        st.active = true;
      }

      let hoverTarget: { kind: "top" } | { kind: "index"; index: number } | null = null;
      const activeBanner = document.querySelector("[data-active-outgoing-banner='true']");
      if (activeBanner) {
        const ar = activeBanner.getBoundingClientRect();
        if (e.clientY <= ar.bottom + 8 && e.clientY >= ar.top - 40) {
          hoverTarget = { kind: "top" };
        }
      }

      if (!hoverTarget) {
        const rows = Array.from(
          document.querySelectorAll<HTMLElement>("[data-queue-item-index]")
        );
        if (rows.length > 0) {
          let chosenIdx = rows.length - 1;
          for (let i = 0; i < rows.length; i++) {
            const r = rows[i].getBoundingClientRect();
            if (e.clientY < r.top + r.height / 2) {
              chosenIdx = i;
              break;
            }
          }
          hoverTarget = { kind: "index", index: chosenIdx };
        }
      }

      setQueueDrag({
        jobId: st.jobId,
        fromIndex: st.fromIndex,
        hoverTarget,
      });
    };

    const onPointerUp = () => {
      const st = queueDragStartRef.current;
      const dragState = queueDragRef.current;
      queueDragStartRef.current = null;
      setQueueDrag(null);
      if (!st || !st.active || !dragState || !dragState.hoverTarget) return;

      if (dragState.hoverTarget.kind === "top") {
        void handlePreemptWithQueuedJob(st.jobId);
      } else if (dragState.hoverTarget.index !== st.fromIndex) {
        handleMoveQueuedJob(st.jobId, dragState.hoverTarget.index);
      }
    };

    window.addEventListener("pointermove", onPointerMove);
    window.addEventListener("pointerup", onPointerUp);
    window.addEventListener("pointercancel", onPointerUp);
    return () => {
      window.removeEventListener("pointermove", onPointerMove);
      window.removeEventListener("pointerup", onPointerUp);
      window.removeEventListener("pointercancel", onPointerUp);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [lang]);

  const handleRemoveQueuedJob = (jobId: string) => {
    transferQueueRef.current = transferQueueRef.current.filter(
      (j) => j.id !== jobId
    );
    setTransferQueue([...transferQueueRef.current]);
  };

  const handleClearTransferQueue = () => {
    const count = transferQueueRef.current.length;
    if (count === 0) return;
    transferQueueRef.current = [];
    setTransferQueue([]);
    onToast(
      lang === "zh"
        ? `已清空 ${count} 个排队中的传输任务`
        : `Cleared ${count} queued transfer(s)`,
      "info"
    );
  };

  const toggleMergedPeer = (
    lanId: string | undefined,
    cloudId: string | undefined,
    currentlySelected: boolean
  ) => {
    const nextChecked = !currentlySelected;
    if (lanId) {
      savePeerSyncPref(lanId, nextChecked);
      setSelectedLanIds((prev) =>
        nextChecked
          ? prev.includes(lanId)
            ? prev
            : [...prev, lanId]
          : prev.filter((x) => x !== lanId)
      );
    }
    if (cloudId) {
      savePeerSyncPref(cloudId, nextChecked);
      setSelectedCloudIds((prev) =>
        nextChecked
          ? prev.includes(cloudId)
            ? prev
            : [...prev, cloudId]
          : prev.filter((x) => x !== cloudId)
      );
    }
  };

  // Unified Force-Push Clipboard Content
  const handleForcePushClipboard = async () => {
    const mutualLan = peers
      .filter((p) => selectedLanIds.includes(p.device_id) && p.peer_checked_me !== false)
      .map((p) => p.device_id);
    const mutualCloud = cloudStatus.peers
      .filter(
        (cp) =>
          cp.online !== false &&
          selectedCloudIds.includes(cp.device_id) &&
          cp.peer_checked_me !== false
      )
      .map((cp) => cp.device_id);
    if (mutualLan.length === 0 && mutualCloud.length === 0) {
      onToast(
        lang === "zh"
          ? "需双方互相勾选设备后才能推送（隐私安全保护）"
          : "Both devices must check each other before pushing",
        "info"
      );
      return;
    }
    setSending(true);
    setRetryJob(null);
    try {
      const nextLive = await pushCurrentClipboardAll({
        targetLanIds: mutualLan,
        targetCloudIds: mutualCloud,
        pinCode: peerPinInput || undefined,
      });
      setLiveClip(nextLive);
      onToast(
        lang === "zh"
          ? "已强推当前剪贴板内容至已勾选设备并记入收发记录"
          : "Pushed clipboard content & logged to history",
        "success"
      );
    } catch (err) {
      const msg = String(err);
      setRetryJob({ kind: "clipboard", errorMsg: msg });
      onToast(msg, "error");
    } finally {
      setSending(false);
    }
  };

  const executeSendText = async (text: string) => {
    setSending(true);
    setRetryJob(null);
    try {
      if (!text.trim()) {
        onToast(lang === "zh" ? "发送内容为空" : "Text is empty", "info");
        return;
      }

      const lanTargets = peers.filter(
        (p) => selectedLanIds.includes(p.device_id) && p.peer_checked_me !== false
      );
      const cloudTargets = cloudStatus.peers.filter(
        (cp) =>
          cp.online !== false &&
          selectedCloudIds.includes(cp.device_id) &&
          cp.peer_checked_me !== false
      );

      let sentCount = 0;

      for (const peer of lanTargets) {
        await p2pSendClipboard({
          ip: peer.ip,
          port: peer.http_port,
          peerName: peer.device_name,
          kind: "text",
          text,
          pinCode: peerPinInput || undefined,
        });
        sentCount++;
      }

      if (cloudStatus.connected && cloudTargets.length > 0) {
        for (const cp of cloudTargets) {
          await cloudSendClipboard({
            kind: "text",
            text,
            targetId: cp.device_id,
            targetLabel: cp.device_name,
          });
          sentCount++;
        }
      }

      if (sentCount === 0) {
        onToast(
          lang === "zh"
            ? "需双方互相勾选设备后才能发送（隐私安全保护）"
            : "Both devices must check each other before sending",
          "info"
        );
      } else {
        onToast(
          lang === "zh"
            ? "文本已加密发送至目标设备"
            : "Text sent to target devices",
          "success"
        );
      }
    } catch (err) {
      const msg = String(err);
      setRetryJob({ kind: "text", text, errorMsg: msg });
      onToast(msg, "error");
    } finally {
      setSending(false);
    }
  };

  const executeSendImage = async (img: string) => {
    setSending(true);
    setRetryJob(null);
    try {
      const lanTargets = peers.filter(
        (p) => selectedLanIds.includes(p.device_id) && p.peer_checked_me !== false
      );
      const cloudTargets = cloudStatus.peers.filter(
        (cp) =>
          cp.online !== false &&
          selectedCloudIds.includes(cp.device_id) &&
          cp.peer_checked_me !== false
      );

      let sentCount = 0;

      for (const peer of lanTargets) {
        await p2pSendClipboard({
          ip: peer.ip,
          port: peer.http_port,
          peerName: peer.device_name,
          kind: "image",
          imageBase64: img,
          pinCode: peerPinInput || undefined,
        });
        sentCount++;
      }

      if (cloudStatus.connected && cloudTargets.length > 0) {
        for (const cp of cloudTargets) {
          await cloudSendClipboard({
            kind: "image",
            imageBase64: img,
            targetId: cp.device_id,
            targetLabel: cp.device_name,
          });
          sentCount++;
        }
      }

      if (sentCount === 0) {
        onToast(
          lang === "zh"
            ? "需双方互相勾选设备后才能发送（隐私安全保护）"
            : "Both devices must check each other before sending",
          "info"
        );
      } else {
        onToast(
          lang === "zh"
            ? "图像已推送至对方系统剪贴板"
            : "Image sent to peer clipboard",
          "success"
        );
      }
    } catch (err) {
      const msg = String(err);
      setRetryJob({ kind: "image", imageBase64: img, errorMsg: msg });
      onToast(msg, "error");
    } finally {
      setSending(false);
    }
  };

  const runSingleFileJob = async (job: QueuedTransferJob) => {
    const files = job.filePaths;
    const directTarget = job.directTarget;
    if (files.length === 0) return;

    const currentPeers = peersRef.current;
    const currentCloud = cloudStatusRef.current;

    let lanTargets: PeerDevice[] = [];
    let cloudTargets: CloudRoomStatus["peers"] = [];

    if (directTarget) {
      if (directTarget.kind === "lan") {
        const fresh = currentPeers.find(
          (p) => p.device_id === directTarget.peer.device_id
        );
        lanTargets = [fresh || directTarget.peer];
      } else {
        const fresh = currentCloud.peers.find(
          (cp) => cp.device_id === directTarget.deviceId && cp.online !== false
        );
        if (fresh) {
          cloudTargets = [fresh];
        } else if (currentCloud.connected) {
          cloudTargets = [
            {
              device_id: directTarget.deviceId,
              device_name: directTarget.deviceName,
              os: "",
              last_seen_secs: 0,
              online: true,
              peer_checked_me: true,
            },
          ];
        }
      }
    } else {
      lanTargets = currentPeers.filter((p) =>
        job.snapshotLanIds.includes(p.device_id)
      );
      cloudTargets = currentCloud.peers.filter(
        (cp) =>
          cp.online !== false &&
          (job.snapshotCloudIds.includes(cp.device_id) ||
            job.snapshotLanIds.includes(cp.device_id))
      );
    }

    if (lanTargets.length === 0 && cloudTargets.length === 0) {
      onToast(
        lang === "zh"
          ? `排队任务「${job.fileSummary} → ${job.targetSummary}」目标设备已离线，已跳过`
          : `Queued transfer "${job.fileSummary} → ${job.targetSummary}" skipped (target offline)`,
        "info"
      );
      return;
    }

    // Build deduplicated unified target list so multi-device sends launch in parallel with dedicated per-device progress bars! (v0.42.0 Item #9)
    type UnifiedTarget = {
      deviceId: string;
      deviceName: string;
      os: string;
      lanPeer?: PeerDevice;
      cloudPeer?: CloudRoomStatus["peers"][number];
    };
    const unifiedMap = new Map<string, UnifiedTarget>();
    for (const lp of lanTargets) {
      const k = lp.device_id || lp.device_name.trim().toLowerCase();
      unifiedMap.set(k, {
        deviceId: lp.device_id,
        deviceName: lp.device_name,
        os: lp.os || "",
        lanPeer: lp,
      });
    }
    for (const cp of cloudTargets) {
      const existing =
        unifiedMap.get(cp.device_id) ||
        Array.from(unifiedMap.values()).find(
          (u) =>
            u.deviceName.trim().toLowerCase() ===
            cp.device_name.trim().toLowerCase()
        );
      if (existing) {
        existing.cloudPeer = cp;
        if (!existing.os && cp.os) existing.os = cp.os;
      } else {
        unifiedMap.set(cp.device_id, {
          deviceId: cp.device_id,
          deviceName: cp.device_name,
          os: cp.os || "",
          cloudPeer: cp,
        });
      }
    }
    const targetList = Array.from(unifiedMap.values());
    const isMultiDevice = targetList.length > 1;
    const batchBase = `batch-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`;
    const primaryBatchId = files.length > 1 || isMultiDevice ? batchBase : null;

    // Register per-device batchId -> targetName mapping for accurate per-device bar labeling
    batchTargetNameMapRef.current.clear();
    if (isMultiDevice) {
      const devMap: Record<
        string,
        {
          deviceId: string;
          deviceName: string;
          batchId: string;
          currentIndex: number;
          filePct: number;
          completed: boolean;
          failed: boolean;
        }
      > = {};
      for (const tgt of targetList) {
        const dbid = `${batchBase}::${tgt.deviceId}`;
        batchTargetNameMapRef.current.set(dbid, tgt.deviceName);
        devMap[tgt.deviceId] = {
          deviceId: tgt.deviceId,
          deviceName: tgt.deviceName,
          batchId: dbid,
          currentIndex: 0,
          filePct: 0,
          completed: false,
          failed: false,
        };
      }
      setMultiDeviceBatch({
        batchBase,
        totalFilesPerDevice: files.length,
        devices: devMap,
      });
    } else {
      setMultiDeviceBatch(null);
      if (primaryBatchId && targetList[0]) {
        batchTargetNameMapRef.current.set(primaryBatchId, targetList[0].deviceName);
      }
    }

    setLastFileBatch({ filePaths: files, directTarget });
    setActiveOutgoingTarget(job.targetSummary);
    activeOutgoingBatchIdRef.current = primaryBatchId;
    activeOutgoingRunRef.current = { job, currentFileIdx: 0 };
    preemptingFlagRef.current = false;
    setRetryJob(null);
    let currentIdx = 0;

    // v0.42.0 Item #6: Transient error classifier for intelligent automatic retry with progressive backoff
    const isNonRetryableError = (errStr: string): boolean => {
      const lc = errStr.toLowerCase();
      return (
        errStr.includes("停止") ||
        lc.includes("cancel") ||
        errStr.includes("FAT32") ||
        errStr.includes("未勾选") ||
        errStr.includes("未信任") ||
        errStr.includes("口令不匹配") ||
        errStr.includes("仅限局域网") ||
        errStr.includes("权限") ||
        errStr.includes("磁盘空间") ||
        errStr.includes("不存在")
      );
    };

    try {
      const targetDirToUse = job.targetDir;

      // Proactively warn sender if selected target directory syntax doesn't match target peer's OS (skip built-in __DOWNLOADS__!)
      if (targetDirToUse && targetDirToUse !== "__DOWNLOADS__") {
        const isWinPath = /^[A-Za-z]:/.test(targetDirToUse);
        const isUnixPath =
          targetDirToUse.startsWith("/") && !targetDirToUse.startsWith("//");
        const allTargetOses = targetList.map((u) => u.os.toLowerCase());
        const hasNonWinTarget = allTargetOses.some(
          (os) => os && !os.includes("win")
        );
        const hasWinTarget = allTargetOses.some((os) => os.includes("win"));
        if ((isWinPath && hasNonWinTarget) || (isUnixPath && hasWinTarget)) {
          onToast(
            lang === "zh"
              ? `提示：目标目录「${targetDirToUse}」与对方系统不兼容，将自动保存至对方默认目录`
              : `Note: "${targetDirToUse}" is incompatible with target OS; saving to peer's default folder`,
            "info"
          );
        }
      }

      const sendOneFileToTarget = async (
        tgt: UnifiedTarget,
        filePath: string,
        fileIndex: number,
        totalFiles: number,
        deviceBatchId: string | null
      ) => {
        const relPath =
          job.relPaths[filePath] || relPathMapRef.current.get(filePath) || null;

        const attemptSend = async () => {
          if (tgt.lanPeer) {
            try {
              await p2pSendFile({
                ip: tgt.lanPeer.ip,
                port: tgt.lanPeer.http_port,
                peerName: tgt.deviceName,
                targetId: tgt.deviceId,
                filePath,
                relPath,
                pinCode: peerPinInput || undefined,
                batchId: deviceBatchId,
                batchIndex: fileIndex,
                batchTotal: totalFiles,
                targetDir: targetDirToUse,
              });
              return;
            } catch (lanErr) {
              if (!tgt.cloudPeer) throw lanErr;
            }
          }
          if (tgt.cloudPeer || directTarget?.kind === "cloud") {
            await cloudSendFile({
              filePath,
              relPath,
              targetId: tgt.deviceId,
              targetLabel: tgt.deviceName,
              batchId: deviceBatchId,
              batchIndex: fileIndex,
              batchTotal: totalFiles,
              targetDir: targetDirToUse,
            });
          }
        };

        // v0.42.0 Item #6: Automatic 3-round retry with progressive backoff & route healing (1.5s / 3.5s / 6.0s)
        const backoffMs = [1500, 3500, 6000];
        let lastErr: unknown = null;
        for (let attempt = 0; attempt <= backoffMs.length; attempt++) {
          if (
            (primaryBatchId && cancelledBatchIdsRef.current.has(primaryBatchId)) ||
            (deviceBatchId && cancelledBatchIdsRef.current.has(deviceBatchId))
          ) {
            throw new Error("传输已停止");
          }
          try {
            await attemptSend();
            return;
          } catch (err) {
            lastErr = err;
            const errStr = String(err);
            if (isNonRetryableError(errStr) || attempt >= backoffMs.length) {
              throw err;
            }
            const waitMs = backoffMs[attempt];
            onToast(
              lang === "zh"
                ? `「${baseName(filePath)} → ${tgt.deviceName}」网络波动，${(waitMs / 1000).toFixed(1)} 秒后自动重试（第 ${attempt + 1}/${backoffMs.length} 次）…`
                : `"${baseName(filePath)} → ${tgt.deviceName}" interrupted, auto-retrying in ${(waitMs / 1000).toFixed(1)}s (${attempt + 1}/${backoffMs.length})…`,
              "info"
            );
            cloudPingPresence().catch(() => {});
            await new Promise((r) => setTimeout(r, waitMs));
          }
        }
        throw lastErr;
      };

      const sendAllFilesToOneTarget = async (tgt: UnifiedTarget) => {
        const deviceBatchId = isMultiDevice
          ? `${batchBase}::${tgt.deviceId}`
          : primaryBatchId;

        for (let i = 0; i < files.length; i++) {
          if (
            (primaryBatchId && cancelledBatchIdsRef.current.has(primaryBatchId)) ||
            (deviceBatchId && cancelledBatchIdsRef.current.has(deviceBatchId))
          ) {
            throw new Error("传输已停止");
          }
          if (!isMultiDevice) {
            currentIdx = i;
            if (activeOutgoingRunRef.current) {
              activeOutgoingRunRef.current.currentFileIdx = i;
            }
            if (files.length > 1) {
              setBatchProgress({
                currentIndex: i,
                totalFiles: files.length,
                currentFileName: baseName(files[i]),
              });
            } else {
              setBatchProgress(null);
            }
          }

          await sendOneFileToTarget(tgt, files[i], i, files.length, deviceBatchId);

          if (isMultiDevice) {
            setMultiDeviceBatch((mb) => {
              if (!mb || !mb.devices[tgt.deviceId]) return mb;
              return {
                ...mb,
                devices: {
                  ...mb.devices,
                  [tgt.deviceId]: {
                    ...mb.devices[tgt.deviceId],
                    currentIndex: i,
                    filePct: 100,
                  },
                },
              };
            });
          }

          if (i + 1 < files.length) {
            await new Promise((r) => setTimeout(r, 150));
          }
        }

        // v0.42.0 Item #14: End-of-Batch Manifest Verification (file count, names/rel_paths, and sizes verified on Receiver!)
        // If ANY file was dropped or size-mismatched, automatically re-send ONLY the missing/mismatched file(s) and re-verify!
        if (files.length >= 2 && deviceBatchId) {
          for (let vRound = 0; vRound < 2; vRound++) {
            const vRes = await verifyTransferBatch({
              batchId: deviceBatchId,
              expectedPaths: files,
              relPaths: job.relPaths,
              lanIp: tgt.lanPeer?.ip ?? null,
              lanPort: tgt.lanPeer?.http_port ?? null,
              targetId: tgt.deviceId,
            }).catch(() => null);
            if (!vRes || !vRes.supported || vRes.ok) {
              break;
            }
            const badIndices = Array.from(
              new Set([...vRes.missing_indices, ...vRes.mismatched_indices])
            ).filter((idx) => idx >= 0 && idx < files.length);
            if (badIndices.length === 0) break;
            onToast(
              lang === "zh"
                ? `批次校验检测到「${tgt.deviceName}」缺失/异常 ${badIndices.length} 个文件，正在自动补发…`
                : `Batch verify detected ${badIndices.length} missing/mismatched file(s) on ${tgt.deviceName}, auto-resending…`,
              "info"
            );
            for (const missIdx of badIndices) {
              await sendOneFileToTarget(
                tgt,
                files[missIdx],
                missIdx,
                files.length,
                deviceBatchId
              );
            }
            if (vRound === 1) {
              const finalCheck = await verifyTransferBatch({
                batchId: deviceBatchId,
                expectedPaths: files,
                relPaths: job.relPaths,
                lanIp: tgt.lanPeer?.ip ?? null,
                lanPort: tgt.lanPeer?.http_port ?? null,
                targetId: tgt.deviceId,
              }).catch(() => null);
              if (finalCheck && finalCheck.supported && !finalCheck.ok) {
                throw new Error(
                  lang === "zh"
                    ? `批次完整性校验未通过（${tgt.deviceName} 仅确认 ${finalCheck.verified_count}/${finalCheck.expected_count} 个文件）`
                    : `Batch verification incomplete (${tgt.deviceName} verified ${finalCheck.verified_count}/${finalCheck.expected_count} files)`
                );
              }
            }
          }
        }

        if (isMultiDevice) {
          setMultiDeviceBatch((mb) => {
            if (!mb || !mb.devices[tgt.deviceId]) return mb;
            return {
              ...mb,
              devices: {
                ...mb.devices,
                [tgt.deviceId]: {
                  ...mb.devices[tgt.deviceId],
                  currentIndex: Math.max(0, files.length - 1),
                  filePct: 100,
                  completed: true,
                },
              },
            };
          });
        }
      };

      if (isMultiDevice) {
        const results = await Promise.allSettled(
          targetList.map((tgt) =>
            sendAllFilesToOneTarget(tgt).catch((err) => {
              setMultiDeviceBatch((mb) => {
                if (!mb || !mb.devices[tgt.deviceId]) return mb;
                return {
                  ...mb,
                  devices: {
                    ...mb.devices,
                    [tgt.deviceId]: {
                      ...mb.devices[tgt.deviceId],
                      failed: true,
                    },
                  },
                };
              });
              throw { tgt, err };
            })
          )
        );
        const failures = results.filter(
          (r): r is PromiseRejectedResult => r.status === "rejected"
        );
        const okCount = results.length - failures.length;
        if (failures.length > 0) {
          const firstReason = failures[0].reason as {
            tgt?: UnifiedTarget;
            err?: unknown;
          };
          const errMsg = firstReason?.err
            ? String(firstReason.err)
            : String(failures[0].reason);
          if (okCount === 0) {
            throw new Error(errMsg);
          }
          onToast(
            lang === "zh"
              ? `已完成 ${okCount}/${results.length} 台设备传输；部分设备失败：${errMsg}`
              : `Completed ${okCount}/${results.length} device(s); partial failure: ${errMsg}`,
            "error"
          );
        } else {
          onToast(
            lang === "zh"
              ? `已完成 ${files.length} 个文件的无损校验传输（全部 ${results.length} 台设备已核验完成）`
              : `Verified & sent ${files.length} file(s) to all ${results.length} device(s)`,
            "success"
          );
        }
      } else {
        await sendAllFilesToOneTarget(targetList[0]);
        onToast(
          lang === "zh"
            ? `已完成 ${files.length} 个文件的无损校验传输（→ ${job.targetSummary}）`
            : `Sent ${files.length} file(s) with SHA-256 & manifest verification (→ ${job.targetSummary})`,
          "success"
        );
      }
    } catch (err) {
      const msg = String(err);
      const isPreempt = preemptingFlagRef.current;
      const isCancelled = msg.includes("停止") || msg.includes("cancel");
      if (!isPreempt && !isCancelled) {
        const remaining = files.slice(currentIdx);
        setRetryJob({
          kind: "files",
          filePaths: remaining.length > 0 ? remaining : files,
          directTarget,
          errorMsg: msg,
        });
        onToast(msg, "error");
      } else if (!isPreempt && msg.includes("对方已停止")) {
        onToast(
          lang === "zh"
            ? "对方已停止本次文件接收（双方进度已同步清理）"
            : "Peer stopped the transfer (both sides cleared)",
          "info"
        );
      }
    } finally {
      activeOutgoingRunRef.current = null;
      activeOutgoingBatchIdRef.current = null;
      preemptingFlagRef.current = false;
      setBatchProgress(null);
      setTimeout(() => {
        setMultiDeviceBatch((mb) => (mb?.batchBase === batchBase ? null : mb));
      }, 900);
      // v0.37.0 Item #15: Automatically remove temporary staged copies inside shared_inbox / cineecatch_staged after transfer completes
      // (safely ignores original user files outside cache directories!).
      if (!preemptingFlagRef.current) {
        cleanupStagedFiles(files).catch(() => {});
      }
    }
  };

  const drainTransferQueue = async () => {
    if (isTransferBusyRef.current) return;
    isTransferBusyRef.current = true;
    setFileTransferBusy(true);
    try {
      while (transferQueueRef.current.length > 0) {
        // v0.43.0 Item #13: Skip jobs parked waiting for an offline peer so online transfers never stall!
        const readyIdx = transferQueueRef.current.findIndex(
          (j) => !j.waitingForOfflinePeer
        );
        if (readyIdx === -1) break;
        const [nextJob] = transferQueueRef.current.splice(readyIdx, 1);
        setTransferQueue([...transferQueueRef.current]);
        await runSingleFileJob(nextJob);
        if (transferQueueRef.current.some((j) => !j.waitingForOfflinePeer)) {
          await new Promise((r) => setTimeout(r, 220));
        }
      }
    } finally {
      isTransferBusyRef.current = false;
      setFileTransferBusy(false);
      setActiveOutgoingTarget("");
      setBatchProgress(null);
      setTimeout(() => {
        if (!isTransferBusyRef.current) {
          setActiveTransfers((prev) => {
            let changed = false;
            const next = { ...prev };
            for (const [id, p] of Object.entries(next)) {
              if (p.direction === "outgoing") {
                delete next[id];
                changed = true;
              }
            }
            return changed ? next : prev;
          });
        }
      }, 900);
    }
  };

  // v0.43.0 Item #13: Auto-wake any queued offline-peer transfer the instant that device comes back online!
  useEffect(() => {
    const queue = transferQueueRef.current;
    if (!queue.some((j) => j.waitingForOfflinePeer)) return;
    let wokeAny = false;
    const wokeNames: string[] = [];
    const nextQueue = queue.map((job) => {
      const wait = job.waitingForOfflinePeer;
      if (!wait) return job;
      const lanMatch = peers.find(
        (p) =>
          (p.device_id === wait.deviceId ||
            p.device_name.trim().toLowerCase() ===
              wait.deviceName.trim().toLowerCase()) &&
          p.peer_checked_me !== false
      );
      const cloudMatch = cloudStatus.peers.find(
        (cp) =>
          cp.online !== false &&
          (cp.device_id === wait.deviceId ||
            cp.device_name.trim().toLowerCase() ===
              wait.deviceName.trim().toLowerCase()) &&
          cp.peer_checked_me !== false
      );
      if (!lanMatch && !cloudMatch) return job;
      wokeAny = true;
      if (!wokeNames.includes(wait.deviceName)) {
        wokeNames.push(wait.deviceName);
      }
      return {
        ...job,
        waitingForOfflinePeer: undefined,
        directTarget: lanMatch
          ? ({ kind: "lan", peer: lanMatch } as DirectTarget)
          : cloudMatch
          ? ({
              kind: "cloud",
              deviceId: cloudMatch.device_id,
              deviceName: cloudMatch.device_name,
            } as DirectTarget)
          : job.directTarget,
        snapshotLanIds: lanMatch ? [lanMatch.device_id] : [],
        snapshotCloudIds: cloudMatch ? [cloudMatch.device_id] : [],
      };
    });
    if (wokeAny) {
      transferQueueRef.current = nextQueue;
      setTransferQueue(nextQueue);
      onToast(
        lang === "zh"
          ? `「${wokeNames.join("、")}」已上线，自动开始发送排队文件！`
          : `${wokeNames.join(", ")} came online — auto-starting queued transfer!`,
        "success"
      );
      void drainTransferQueue();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [peers, cloudStatus.peers]);

  const executeSendFilePaths = (
    files: string[],
    directTarget?: DirectTarget,
    options?: { prepend?: boolean }
  ): boolean => {
    if (files.length === 0) return false;

    const currentPeers = peersRef.current;
    const currentCloud = cloudStatusRef.current;
    const selLan = selectedLanRef.current;
    const selCloud = selectedCloudRef.current;
    const hideOfflineNow = hideOfflinePeersRef.current;

    const lanTargets = directTarget
      ? directTarget.kind === "lan" &&
        selLan.includes(directTarget.peer.device_id) &&
        directTarget.peer.peer_checked_me !== false
        ? [directTarget.peer]
        : []
      : currentPeers.filter(
          (p) => selLan.includes(p.device_id) && p.peer_checked_me !== false
        );

    const cloudTargets = directTarget
      ? directTarget.kind === "cloud"
        ? currentCloud.peers.filter(
            (cp) =>
              cp.online !== false &&
              cp.device_id === directTarget.deviceId &&
              selCloud.includes(cp.device_id) &&
              cp.peer_checked_me !== false
          )
        : []
      : currentCloud.peers.filter(
          (cp) =>
            cp.online !== false &&
            selCloud.includes(cp.device_id) &&
            cp.peer_checked_me !== false
        );

    // v0.44.0 Item #11: Strict Sender-Checked & Hidden-Offline Isolation Principle!
    // 1. If sender enabled "隐藏离线设备", hidden offline devices are NEVER targeted & NEVER enter the queue!
    // 2. Even when visible, sender MUST have explicitly checked the peer (`selCloud`/`selLan`)!
    // 3. Also supports queuing checked online peers currently waiting for peer consent (`peer_checked_me === false`).
    const pendingWaitingTargets: Array<{
      deviceId: string;
      deviceName: string;
      reason: "offline" | "consent";
    }> = [];
    const seenWaitIds = new Set<string>();
    const addWaitTarget = (
      deviceId: string,
      deviceName: string,
      reason: "offline" | "consent"
    ) => {
      if (seenWaitIds.has(deviceId)) return;
      seenWaitIds.add(deviceId);
      pendingWaitingTargets.push({ deviceId, deviceName, reason });
    };

    if (!hideOfflineNow) {
      const offlinePeers = directTarget
        ? directTarget.kind === "cloud"
          ? currentCloud.peers.filter(
              (cp) =>
                cp.online === false &&
                cp.device_id === directTarget.deviceId &&
                selCloud.includes(cp.device_id)
            )
          : []
        : currentCloud.peers.filter(
            (cp) => cp.online === false && selCloud.includes(cp.device_id)
          );
      for (const ocp of offlinePeers) {
        addWaitTarget(ocp.device_id, ocp.device_name, "offline");
      }
    }

    // Checked online peers awaiting reciprocal checkmark from the remote peer
    const consentLan = directTarget
      ? directTarget.kind === "lan" &&
        selLan.includes(directTarget.peer.device_id) &&
        directTarget.peer.peer_checked_me === false
        ? [directTarget.peer]
        : []
      : currentPeers.filter(
          (p) => selLan.includes(p.device_id) && p.peer_checked_me === false
        );
    for (const lp of consentLan) {
      addWaitTarget(lp.device_id, lp.device_name, "consent");
    }
    const consentCloud = directTarget
      ? directTarget.kind === "cloud"
        ? currentCloud.peers.filter(
            (cp) =>
              cp.online !== false &&
              cp.device_id === directTarget.deviceId &&
              selCloud.includes(cp.device_id) &&
              cp.peer_checked_me === false
          )
        : []
      : currentCloud.peers.filter(
          (cp) =>
            cp.online !== false &&
            selCloud.includes(cp.device_id) &&
            cp.peer_checked_me === false
        );
    for (const cp of consentCloud) {
      addWaitTarget(cp.device_id, cp.device_name, "consent");
    }

    if (
      lanTargets.length === 0 &&
      cloudTargets.length === 0 &&
      pendingWaitingTargets.length === 0
    ) {
      onToast(
        lang === "zh"
          ? "请先勾选目标设备后再传输文件（隐藏的离线设备不会接收推送）"
          : "Please check target device(s) before transferring files",
        "info"
      );
      return false;
    }

    const relPaths: Record<string, string> = {};
    for (const fp of files) {
      const rp = relPathMapRef.current.get(fp);
      if (rp) relPaths[fp] = rp;
    }

    const fileSummary =
      files.length === 1
        ? baseName(files[0])
        : lang === "zh"
        ? `${baseName(files[0])} 等 ${files.length} 个文件`
        : `${baseName(files[0])} (+${files.length - 1} files)`;

    // Queue checked offline / awaiting-consent peer targets with clear Keep-App-Open reminder! (v0.44.0 Items #11 & #12)
    if (pendingWaitingTargets.length > 0) {
      for (const wt of pendingWaitingTargets) {
        const offlineJob: QueuedTransferJob = {
          id: `qjob-wait-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
          filePaths: [...files],
          relPaths,
          directTarget: {
            kind: "cloud",
            deviceId: wt.deviceId,
            deviceName: wt.deviceName,
          },
          snapshotLanIds: [],
          snapshotCloudIds: [wt.deviceId],
          targetSummary: wt.deviceName,
          targetDir: activeTargetDirRef.current.trim() || null,
          fileSummary,
          waitingForOfflinePeer: {
            deviceId: wt.deviceId,
            deviceName: wt.deviceName,
            reason: wt.reason,
          },
        };
        transferQueueRef.current.push(offlineJob);
      }
      setTransferQueue([...transferQueueRef.current]);
      const names = pendingWaitingTargets.map((x) => x.deviceName).join("、");
      const anyOffline = pendingWaitingTargets.some((x) => x.reason === "offline");
      onToast(
        lang === "zh"
          ? anyOffline
            ? `「${names}」当前离线，已加入排队队列（待上线后立即发送；请保持本机 ${appBrandZh} 运行，关闭程序队列将失效）`
            : `「${names}」尚未回勾确认，已加入排队队列（对方勾选后立即发送；请保持本机运行）`
          : anyOffline
          ? `"${names}" is offline — queued to auto-send when online (keep ${appBrandEn} open; closing cancels the queue)`
          : `"${names}" hasn't checked back yet — queued to auto-send once mutually checked`,
        "info"
      );
    }

    if (lanTargets.length === 0 && cloudTargets.length === 0) {
      return true;
    }

    // Build human-readable deduplicated target label for online devices
    const targetNames: string[] = [];
    const seenNames = new Set<string>();
    const addTargetName = (name: string) => {
      const clean = (name || "").trim();
      if (!clean) return;
      const k = clean.toLowerCase();
      if (!seenNames.has(k)) {
        seenNames.add(k);
        targetNames.push(clean);
      }
    };
    if (directTarget) {
      addTargetName(
        directTarget.kind === "lan"
          ? directTarget.peer.device_name
          : directTarget.deviceName
      );
    } else {
      for (const p of lanTargets) addTargetName(p.device_name);
      for (const cp of cloudTargets) addTargetName(cp.device_name);
    }
    const targetSummary =
      targetNames.length <= 1
        ? targetNames[0] || (lang === "zh" ? "目标设备" : "Peer")
        : lang === "zh"
        ? `${targetNames[0]} 等 ${targetNames.length} 台设备`
        : `${targetNames[0]} (+${targetNames.length - 1})`;

    const job: QueuedTransferJob = {
      id: `qjob-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
      filePaths: [...files],
      relPaths,
      directTarget,
      snapshotLanIds: lanTargets.map((p) => p.device_id),
      snapshotCloudIds: cloudTargets.map((cp) => cp.device_id),
      targetSummary,
      targetDir: activeTargetDirRef.current.trim() || null,
      fileSummary,
    };

    if (isTransferBusyRef.current) {
      if (options?.prepend) {
        transferQueueRef.current.unshift(job);
      } else {
        transferQueueRef.current.push(job);
      }
      const pos = options?.prepend ? 1 : transferQueueRef.current.length;
      setTransferQueue([...transferQueueRef.current]);
      onToast(
        lang === "zh"
          ? `已加入传输队列（第 ${pos} 顺位：${job.fileSummary} → ${job.targetSummary}），当前任务完成后自动开始`
          : `Queued (#${pos}: ${job.fileSummary} → ${job.targetSummary}) — will start automatically`,
        "info"
      );
      return true;
    }

    transferQueueRef.current.push(job);
    setTransferQueue([...transferQueueRef.current]);
    void drainTransferQueue();
    return true;
  };

  // v0.42.0 Item #14: Deduplicate strictly by full path (NEVER drop 2 distinct iOS photos that share a generic filename like image.jpg!)
  const stageFilesIntoCache = (files: string[]) => {
    if (files.length === 0) return;
    setPendingSharedQueue((prev) => {
      const next = [...prev];
      const existingSet = new Set(next);
      for (const f of files) {
        if (!existingSet.has(f)) {
          existingSet.add(f);
          next.push(f);
        }
      }
      return next;
    });
  };

  // v0.39.0 Item #3: Keep ONLY 1st-level explicitly chosen files & folders in the Staged Files Cache!
  // Folders show as 1 compact chip with recursive file count & total size; expand only when clicking "Push Files"!
  const handleUnifiedSelectionConfirmed = async (selectedPaths: string[]) => {
    if (selectedPaths.length === 0) return;
    stageFilesIntoCache(selectedPaths);
    onToast(
      lang === "zh"
        ? `已载入 ${selectedPaths.length} 个项目至待推送区`
        : `Staged ${selectedPaths.length} item(s) ready to push`,
      "success"
    );
  };

  const handleDirectPickFilesAndFolders = async (
    e?: React.MouseEvent<HTMLButtonElement>
  ) => {
    const effMode: "builtin" | "system" =
      filePickerMode === "system" || filePickerMode === "builtin"
        ? filePickerMode
        : platform.os === "macos"
        ? "system"
        : "builtin";

    if (effMode === "builtin") {
      setFilePickerMenu(null);
      setShowUnifiedBrowser(true);
      return;
    }

    // System Native Browser mode:
    // - macOS: NSOpenPanel natively supports simultaneous file + folder selection
    // - Windows / Linux: Option B 2-item quick popup menu ("选择文件" / "选择文件夹")
    if (platform.os === "macos") {
      try {
        const nativePicked = await pickFilesAndFoldersNative();
        if (nativePicked === null) {
          setShowUnifiedBrowser(true);
          return;
        }
        if (nativePicked.length > 0) {
          await handleUnifiedSelectionConfirmed(nativePicked);
        }
      } catch {
        setShowUnifiedBrowser(true);
      }
      return;
    }

    if (e) {
      e.stopPropagation();
      const rect = e.currentTarget.getBoundingClientRect();
      const menuW = 172;
      const menuH = 92;
      const x = Math.max(
        8,
        Math.min(
          e.clientX > 0 ? e.clientX - menuW / 2 : rect.left + (rect.width - menuW) / 2,
          window.innerWidth - menuW - 8
        )
      );
      const y =
        rect.bottom + menuH + 10 <= window.innerHeight
          ? rect.bottom + 6
          : Math.max(8, rect.top - menuH - 6);
      setHistCtxMenu(null);
      setBatchMenu(null);
      setLiveClipCtxMenu(null);
      setProgCtxMenu(null);
      setPeerCtxMenu(null);
      setQueueCtxMenu(null);
      setFilePickerMenu((prev) => (prev ? null : { x, y }));
      return;
    }

    const picked = await pickFilesForTransfer().catch(() => []);
    if (picked.length > 0) {
      await handleUnifiedSelectionConfirmed(picked);
    }
  };

  const handleMobileFilesChosen = async (
    e: React.ChangeEvent<HTMLInputElement>
  ) => {
    const fileList = e.target.files;
    if (!fileList || fileList.length === 0) return;
    try {
      const stagedPaths = await stageBrowserFilesToTemp(fileList);
      e.target.value = "";
      stageFilesIntoCache(stagedPaths);
    } catch (err) {
      e.target.value = "";
      onToast(String(err), "error");
    }
  };

  const handleRetryFailedJob = async () => {
    if (!retryJob) return;
    if (retryJob.kind === "files") {
      await executeSendFilePaths(retryJob.filePaths, retryJob.directTarget);
    } else if (retryJob.kind === "image") {
      await executeSendImage(retryJob.imageBase64);
    } else if (retryJob.kind === "clipboard") {
      await handleForcePushClipboard();
    } else {
      await executeSendText(retryJob.text);
    }
  };

  const renderLiveKindLabel = (kind: LiveClipboardState["kind"]) => {
    if (kind === "html") return t.sync.kindHtml;
    if (kind === "image") return t.sync.kindImage;
    if (kind === "files") return t.sync.kindFiles;
    return t.sync.kindText;
  };

  const renderLiveStateLabel = (st: LiveClipboardState["sync_state"]) => {
    if (st === "auto_synced") return t.sync.stateAutoSynced;
    if (st === "received") return t.sync.stateReceived;
    if (st === "pushed") return t.sync.statePushed;
    return t.sync.stateLocal;
  };

  // Strictly deduplicate physical devices across LAN + Cloud by device_id & device_name
  // Real-time friend-list logic: Online peers first (vibrant color), Offline peers after (dimmed grayscale)!
  const mergedPeers = useMemo(() => {
    const map = new Map<
      string,
      {
        key: string;
        device_name: string;
        os: string;
        online: boolean;
        lanPeer?: PeerDevice;
        cloudPeer?: {
          device_id: string;
          device_name: string;
          os: string;
          peer_checked_me?: boolean;
          online?: boolean;
        };
      }
    >();
    const pickRicherOs = (a: string, b: string) => {
      const aa = (a || "").trim();
      const bb = (b || "").trim();
      if (!aa) return bb;
      if (!bb) return aa;
      if (bb.toLowerCase() === "linux" && aa.length > bb.length) return aa;
      if (aa.toLowerCase() === "linux" && bb.length > aa.length) return bb;
      return bb.length > aa.length ? bb : aa;
    };
    for (const p of peers) {
      const key = p.device_name.trim().toLowerCase();
      const existing = map.get(key);
      if (existing) {
        existing.lanPeer = p;
        existing.online = true;
        existing.os = pickRicherOs(existing.os, p.os);
      } else {
        map.set(key, {
          key,
          device_name: p.device_name,
          os: p.os,
          online: true,
          lanPeer: p,
        });
      }
    }
    for (const cp of cloudStatus.peers) {
      const cpOnline = cp.online !== false;
      const key = cp.device_name.trim().toLowerCase();
      const existing =
        map.get(key) ||
        Array.from(map.values()).find(
          (m) =>
            m.lanPeer?.device_id === cp.device_id ||
            m.cloudPeer?.device_id === cp.device_id
        );
      if (existing) {
        existing.cloudPeer = cp;
        existing.online = existing.online || cpOnline;
        existing.os = pickRicherOs(existing.os, cp.os);
      } else {
        map.set(key, {
          key,
          device_name: cp.device_name,
          os: cp.os,
          online: cpOnline,
          cloudPeer: cp,
        });
      }
    }
    const all = Array.from(map.values());
    const visible = hideOfflinePeers ? all.filter((m) => m.online) : all;
    const isMutualOf = (m: (typeof all)[number]) => {
      if (!m.online) return false;
      const lanSel = m.lanPeer
        ? selectedLanIds.includes(m.lanPeer.device_id)
        : false;
      const cloudSel = m.cloudPeer
        ? selectedCloudIds.includes(m.cloudPeer.device_id)
        : false;
      const isSelected = lanSel || cloudSel;
      const peerCheckedMe =
        (m.lanPeer ? m.lanPeer.peer_checked_me !== false : false) ||
        (m.cloudPeer ? m.cloudPeer.peer_checked_me !== false : false);
      return isSelected && peerCheckedMe;
    };
    // v0.37.0 Item #10: Mutually checked active devices ALWAYS sort first, then other online peers, then offline!
    return visible.sort((a, b) => {
      const aMutual = isMutualOf(a);
      const bMutual = isMutualOf(b);
      if (aMutual !== bMutual) return aMutual ? -1 : 1;
      if (a.online !== b.online) return a.online ? -1 : 1;
      return a.device_name.localeCompare(b.device_name);
    });
  }, [peers, cloudStatus.peers, hideOfflinePeers, selectedLanIds, selectedCloudIds]);

  const totalPeerCount = mergedPeers.length;
  const onlinePeerCount = mergedPeers.filter((m) => m.online).length;
  // v0.44.0 Item #8: Outer Connected Devices frame gets flowing colored border whenever >=1 peer is mutually active!
  const hasMutualActivePeer = mergedPeers.some((mp) => {
    if (!mp.online) return false;
    const lanSel = mp.lanPeer ? selectedLanIds.includes(mp.lanPeer.device_id) : false;
    const cloudSel = mp.cloudPeer
      ? selectedCloudIds.includes(mp.cloudPeer.device_id)
      : false;
    const peerCheckedMe =
      (mp.lanPeer ? mp.lanPeer.peer_checked_me !== false : false) ||
      (mp.cloudPeer ? mp.cloudPeer.peer_checked_me !== false : false);
    return (lanSel || cloudSel) && peerCheckedMe;
  });
  // v0.44.0 Item #9: Target Folder outer frame + active directory pill get flowing colored border when staged files exist!
  const hasStagedFiles = pendingSharedQueue.length > 0;
  const peerOrderSig = useMemo(
    () => mergedPeers.map((m) => m.key).join("|"),
    [mergedPeers]
  );

  // v0.39.0 Item #6: Smooth FLIP layout animation when checking/unchecking reorders device cards!
  useLayoutEffect(() => {
    const nextRects = new Map<string, DOMRect>();
    for (const [key, node] of peerCardNodesRef.current.entries()) {
      if (!node.isConnected) continue;
      nextRects.set(key, node.getBoundingClientRect());
    }
    const prevRects = prevPeerRectsRef.current;
    const animatedNodes: HTMLDivElement[] = [];

    for (const [key, nextRect] of nextRects.entries()) {
      const prevRect = prevRects.get(key);
      const node = peerCardNodesRef.current.get(key);
      if (!prevRect || !node) continue;
      const dx = prevRect.left - nextRect.left;
      const dy = prevRect.top - nextRect.top;
      if (Math.abs(dx) > 0.5 || Math.abs(dy) > 0.5) {
        node.style.transition = "none";
        node.style.transform = `translate3d(${dx}px, ${dy}px, 0)`;
        animatedNodes.push(node);
      }
    }

    if (animatedNodes.length > 0) {
      // Force a single synchronous reflow before transitioning back to natural grid position
      void animatedNodes[0].getBoundingClientRect();
      const rafId = window.requestAnimationFrame(() => {
        for (const node of animatedNodes) {
          node.style.transition =
            "transform 340ms cubic-bezier(0.22, 1, 0.36, 1)";
          node.style.transform = "translate3d(0, 0, 0)";
        }
      });
      const cleanupTimer = window.setTimeout(() => {
        for (const node of animatedNodes) {
          node.style.transition = "";
          node.style.transform = "";
        }
      }, 380);
      prevPeerRectsRef.current = nextRects;
      return () => {
        window.cancelAnimationFrame(rafId);
        window.clearTimeout(cleanupTimer);
      };
    }

    prevPeerRectsRef.current = nextRects;
  }, [peerOrderSig, peerGridLayout.cardWidth]);

  // Measure longest peer card width so ALL device cards share strictly equal width & height,
  // then decide 3 -> 2 -> 1 columns per row based on container width! (Item #4)
  useLayoutEffect(() => {
    const el = peerGridRef.current;
    if (!el || mergedPeers.length === 0) return;

    const recompute = () => {
      const containerW = el.clientWidth;
      if (containerW <= 0) return;
      const canvas = document.createElement("canvas");
      const ctx = canvas.getContext("2d");
      if (ctx) {
        ctx.font = '600 12.5px "Inter", "Segoe UI", "PingFang SC", "Microsoft YaHei", system-ui, sans-serif';
      }
      let maxTextW = 0;
      for (const mp of mergedPeers) {
        const title = formatPeerDisplayName(mp.device_name, mp.os);
        const w = ctx ? ctx.measureText(title).width : title.length * 8;
        if (w > maxTextW) maxTextW = w;
      }
      // Card chrome: left icon (32) + gaps (18) + checkbox (18) + horizontal padding (24) + safety margin (14) = 106px
      const naturalCardW = Math.ceil(Math.max(200, maxTextW + 106));
      const gap = 8;
      const maxColsPossible = Math.max(
        1,
        Math.min(3, mergedPeers.length, Math.floor((containerW + gap) / (naturalCardW + gap)))
      );
      const cardW = Math.min(
        naturalCardW,
        Math.floor((containerW - gap * (maxColsPossible - 1)) / maxColsPossible)
      );
      setPeerGridLayout((prev) =>
        prev.cols === maxColsPossible && prev.cardWidth === cardW
          ? prev
          : { cols: maxColsPossible, cardWidth: cardW }
      );
    };

    recompute();
    const ro = new ResizeObserver(recompute);
    ro.observe(el);
    return () => ro.disconnect();
  }, [mergedPeers]);

  return (
    <div className="airsync-layout">
      {/* Hidden inputs for iOS / Android Photo Album (multi) & Camera */}
      <input
        ref={photoInputRef}
        type="file"
        accept="image/*,video/*"
        multiple
        style={{ display: "none" }}
        onChange={handleMobileFilesChosen}
      />
      <input
        ref={cameraInputRef}
        type="file"
        accept="image/*"
        capture="environment"
        style={{ display: "none" }}
        onChange={handleMobileFilesChosen}
      />
      <input
        ref={fileInputRef}
        type="file"
        multiple
        style={{ display: "none" }}
        onChange={handleMobileFilesChosen}
      />

      {/* TOP-MOST SECTION (v0.47.0 Item #2 / v0.48.0 Item #4): Local Device Info Card
          - Standard Mode: device name & OS badge match Connected Devices typography; passphrase hidden by default w/ eye icon
          - Compact Mode: shows "本机：Name - OS" matching peer card format
          - Hover tooltip NEVER includes passphrase */}
      {localProfile && (() => {
        const prettyLocalOs = formatPrettyOsLabel(localProfile.os || platform.os);
        const localDisplayWithOs = formatPeerDisplayName(
          localProfile.device_name,
          localProfile.os || platform.os
        );
        const isLocalMobile =
          platform.is_mobile ||
          /ios|android/i.test(localProfile.os || platform.os || "");
        const lanAddr = `${localProfile.local_ip || "127.0.0.1"}:${localProfile.http_port}`;
        const connLabel = lanOnlyMode
          ? lang === "zh"
            ? "仅限局域网直连"
            : "LAN Only"
          : cloudStatus.connected
          ? lang === "zh"
            ? "跨网加密 · 已连接"
            : "Encrypted · Online"
          : cloudStatus.connecting
          ? lang === "zh"
            ? "跨网连接中..."
            : "Connecting..."
          : lang === "zh"
          ? "跨网未连接"
          : "Cloud Offline";
        const connTone = lanOnlyMode
          ? "lan-only"
          : cloudStatus.connected
          ? "online"
          : cloudStatus.connecting
          ? "connecting"
          : "offline";
        const hasRoomPass =
          !lanOnlyMode && Boolean(roomPassphrase.trim() || cloudStatus.room_masked);
        // Hover tooltip strictly excludes passphrase (v0.48.0 Item #4)
        const fullHoverTip = [
          `${t.sync.localLabel}: ${localDisplayWithOs}`,
          `${t.sync.lanIpLabel}: ${lanAddr}`,
          `${lang === "zh" ? "连接状态" : "Status"}: ${connLabel}`,
          localProfile.save_dir
            ? `${lang === "zh" ? "默认接收目录" : "Save Folder"}: ${localProfile.save_dir}`
            : "",
        ]
          .filter(Boolean)
          .join("\n");

        if (uiMode === "compact") {
          return (
            <section
              className="glass-card local-device-card local-device-compact"
              title={fullHoverTip}
            >
              <div className="local-device-compact-row">
                {isLocalMobile ? (
                  <Smartphone size={16} className="accent-icon" />
                ) : (
                  <Laptop size={16} className="accent-icon" />
                )}
                <span className="local-device-k">
                  {lang === "zh" ? `${t.sync.localLabel}：` : `${t.sync.localLabel}:`}
                </span>
                <strong className="local-device-name">
                  {localDisplayWithOs}
                </strong>
              </div>
            </section>
          );
        }

        return (
          <section
            className="glass-card local-device-card local-device-standard"
            title={fullHoverTip}
          >
            <div className="local-device-head">
              <div className="local-device-identity">
                {isLocalMobile ? (
                  <Smartphone size={16} className="accent-icon" />
                ) : (
                  <Laptop size={16} className="accent-icon" />
                )}
                <span className="local-device-k">
                  {lang === "zh" ? `${t.sync.localLabel}：` : `${t.sync.localLabel}:`}
                </span>
                <strong className="local-device-name">
                  {localProfile.device_name}
                </strong>
                {prettyLocalOs && (
                  <span className="local-device-os-pill">{prettyLocalOs}</span>
                )}
              </div>
              <span className={`local-device-status-pill ${connTone}`}>
                <span className="local-status-dot" />
                {connLabel}
              </span>
            </div>
            <div className="local-device-meta-row">
              <button
                type="button"
                className="local-meta-chip local-meta-copyable"
                title={
                  lang === "zh"
                    ? `点击复制本机局域网地址：${lanAddr}`
                    : `Click to copy LAN address: ${lanAddr}`
                }
                onClick={() => {
                  copyTextToClipboard(lanAddr)
                    .then(() =>
                      onToast(
                        lang === "zh"
                          ? `已复制本机地址：${lanAddr}`
                          : `Copied address: ${lanAddr}`,
                        "success"
                      )
                    )
                    .catch(() => {});
                }}
              >
                <span className="local-meta-label">IP:</span>
                <span className="local-meta-val">
                  {localProfile.local_ip || "127.0.0.1"}
                </span>
                <span className="local-meta-sep">·</span>
                <span className="local-meta-label">
                  {lang === "zh" ? "端口:" : "Port:"}
                </span>
                <span className="local-meta-val">{localProfile.http_port}</span>
                <Copy size={11} className="local-meta-copy-ico" />
              </button>
              {hasRoomPass && (
                <span className="local-meta-chip local-meta-pass-chip">
                  <Cloud size={11} className="accent-icon" />
                  <span className="local-meta-label">
                    {lang === "zh" ? "口令:" : "Pass:"}
                  </span>
                  <span className="local-meta-val">
                    {showLocalRoomPass
                      ? roomPassphrase.trim() || cloudStatus.room_masked
                      : "••••••••"}
                  </span>
                  <button
                    type="button"
                    className="local-pass-eye-btn"
                    title={
                      showLocalRoomPass
                        ? lang === "zh"
                          ? "隐藏口令"
                          : "Hide passphrase"
                        : lang === "zh"
                        ? "显示口令"
                        : "Show passphrase"
                    }
                    onClick={(ev) => {
                      ev.stopPropagation();
                      setShowLocalRoomPass((v) => !v);
                    }}
                  >
                    {showLocalRoomPass ? <EyeOff size={12} /> : <Eye size={12} />}
                  </button>
                </span>
              )}
              {localProfile.pin_code && (
                <span className="local-meta-chip">
                  <Lock size={11} className="accent-icon" />
                  <span className="local-meta-val">
                    {lang === "zh" ? "局域网 PIN 已保护" : "LAN PIN Protected"}
                  </span>
                </span>
              )}
              {!platform.is_mobile && localProfile.save_dir && (
                <span
                  className="local-meta-chip local-meta-dir"
                  title={localProfile.save_dir}
                >
                  <FolderOpen size={11} className="accent-icon" />
                  <span className="local-meta-label">
                    {lang === "zh" ? "接收目录:" : "Save:"}
                  </span>
                  <span className="local-meta-val">{localProfile.save_dir}</span>
                </span>
              )}
            </div>
          </section>
        );
      })()}

      {/* TOP SECTION: Connected Devices (v0.44.0 Item #8: outer frame flows whenever >=1 device is mutually active) */}
      <section
        className={`glass-card top-peers-card ${
          hasMutualActivePeer ? "flowing-active-border" : ""
        }`}
      >
        <div className="card-header-bar" style={{ marginBottom: 6 }}>
          <h3 title={t.sync.peersSyncHint}>
            <Wifi size={16} className="accent-icon" /> {t.sync.peersTitle} (
            {totalPeerCount > onlinePeerCount
              ? lang === "zh"
                ? `${onlinePeerCount} 在线 / ${totalPeerCount}`
                : `${onlinePeerCount} online / ${totalPeerCount}`
              : onlinePeerCount}
            )
          </h3>
          <button
            className="btn btn-sm btn-outline btn-pill btn-header-refresh"
            title={t.sync.refreshBtn}
            disabled={refreshing}
            onClick={handleFullRefreshReconnect}
          >
            {refreshing ? (
              <>
                <Loader2 size={13} className="spin" />{" "}
                {lang === "zh" ? "刷新中..." : "Refreshing..."}
              </>
            ) : (
              <>
                <RefreshCw size={13} /> {t.sync.refreshBtn}
              </>
            )}
          </button>
        </div>

        {totalPeerCount === 0 ? (
          <div className="empty-peers-inline" title={t.sync.noPeersHint}>
            <strong>{t.sync.noPeersTitle}</strong>
            <button
              className="btn btn-sm btn-primary btn-pill"
              onClick={onOpenSettings}
            >
              <Settings size={13} /> {t.sync.openConnectSettings}
            </button>
          </div>
        ) : (
          <div
            ref={peerGridRef}
            className="peer-grid peer-grid-uniform"
            style={
              peerGridLayout.cardWidth
                ? ({
                    "--peer-card-w": `${peerGridLayout.cardWidth}px`,
                  } as React.CSSProperties)
                : undefined
            }
          >
            {mergedPeers.map((mp) => {
              const isOnline = mp.online;
              const lanSel = mp.lanPeer
                ? selectedLanIds.includes(mp.lanPeer.device_id)
                : false;
              const cloudSel = mp.cloudPeer
                ? selectedCloudIds.includes(mp.cloudPeer.device_id)
                : false;
              // v0.44.0 Item #15: Offline peers ALSO display their checkmark when checked while staying dimmed grayscale!
              const isSelected = lanSel || cloudSel;
              const peerCheckedMe =
                isOnline &&
                ((mp.lanPeer ? mp.lanPeer.peer_checked_me !== false : false) ||
                  (mp.cloudPeer ? mp.cloudPeer.peer_checked_me !== false : false));
              const isMutualActive = isOnline && isSelected && peerCheckedMe;
              const peerWantsMe = isOnline && !isSelected && peerCheckedMe;
              const waitingForPeer = isOnline && isSelected && !peerCheckedMe;
              const osLc = mp.os.toLowerCase();
              const isMobile = osLc.includes("android") || osLc.includes("ios");
              const { namePart, osPart } = splitPeerDisplayName(mp.device_name, mp.os);
              const dropId = mp.lanPeer?.device_id || mp.cloudPeer?.device_id || mp.key;
              const dropKind = mp.lanPeer ? "lan" : "cloud";
              const isDropTarget =
                dropHover?.kind === "peer" && dropHover.peerId === dropId;
              const channelTip = !isOnline
                ? lang === "zh"
                  ? "离线 · 可直接拖入文件或勾选后发送，设备上线后立即自动发送（右键可移除）"
                  : "Offline — drop or send files to auto-queue until online (right-click to remove)"
                : mp.lanPeer && mp.cloudPeer
                ? `${t.sync.lanTag} (${mp.lanPeer.ip}:${mp.lanPeer.http_port}) + ${t.sync.cloudTag} AES-256`
                : mp.lanPeer
                ? `${t.sync.lanTag} · ${mp.lanPeer.ip}:${mp.lanPeer.http_port}`
                : `${t.sync.cloudTag} · AES-256`;

              const statusClass = !isOnline
                ? isSelected
                  ? "peer-offline selected-offline"
                  : "peer-offline"
                : isMutualActive
                ? "selected mutual-flowing"
                : peerWantsMe
                ? "unchecked peer-invited"
                : waitingForPeer
                ? "unchecked peer-waiting"
                : "unchecked";

              return (
                <div
                  key={mp.key}
                  ref={(el) => {
                    if (el) peerCardNodesRef.current.set(mp.key, el);
                    else peerCardNodesRef.current.delete(mp.key);
                  }}
                  data-drop-peer-id={dropId}
                  data-drop-peer-kind={dropKind}
                  title={
                    !isOnline
                      ? channelTip
                      : `${channelTip} · ${mp.os.toUpperCase()} · ${
                          isMutualActive
                            ? lang === "zh"
                              ? "双方已互相勾选，可实时互传"
                              : "Mutually checked & active"
                            : peerWantsMe
                            ? lang === "zh"
                              ? "对方已勾选您，点击勾选即可同意互传"
                              : "Peer checked you — click to accept & sync"
                            : waitingForPeer
                            ? lang === "zh"
                              ? "您已勾选对方，等待对方勾选后即可互传"
                              : "Waiting for peer to check you back"
                            : t.sync.peersSyncHint
                        }`
                  }
                  className={`peer-item ${
                    mp.cloudPeer && !mp.lanPeer ? "cloud-peer" : ""
                  } compact-peer ${statusClass} ${
                    isDropTarget ? "drop-active" : ""
                  }`}
                  onClick={() => {
                    if (!isOnline) {
                      toggleMergedPeer(
                        mp.lanPeer?.device_id,
                        mp.cloudPeer?.device_id,
                        isSelected
                      );
                      if (!isSelected) {
                        onToast(
                          lang === "zh"
                            ? `已勾选离线设备「${mp.device_name}」：发送文件将自动排队，待上线后立即开始传输`
                            : `Checked offline "${mp.device_name}": sent files will queue until it comes online`,
                          "info"
                        );
                      }
                      return;
                    }
                    toggleMergedPeer(
                      mp.lanPeer?.device_id,
                      mp.cloudPeer?.device_id,
                      isSelected
                    );
                  }}
                  onContextMenu={(e) => {
                    if (isOnline || !mp.cloudPeer) return;
                    e.preventDefault();
                    e.stopPropagation();
                    setPeerCtxMenu({
                      x: Math.max(8, Math.min(e.clientX, window.innerWidth - 180)),
                      y: Math.max(8, Math.min(e.clientY, window.innerHeight - 80)),
                      deviceId: mp.cloudPeer.device_id,
                      deviceName: mp.device_name,
                    });
                  }}
                >
                  <div
                    className={`peer-icon ${
                      mp.cloudPeer && !mp.lanPeer ? "cloud" : ""
                    }`}
                  >
                    {isMobile ? <Smartphone size={17} /> : <Laptop size={17} />}
                  </div>
                  <div className="peer-meta">
                    <div className="peer-title">
                      <strong className="peer-name-part">{namePart}</strong>
                      {osPart && <strong className="peer-os-part">{osPart}</strong>}
                      {mp.lanPeer?.pin_required && isOnline && (
                        <Lock size={12} className="warn-icon" />
                      )}
                    </div>
                    {!isOnline ? (
                      isDropTarget ? (
                        <span className="peer-consent-badge invite">
                          {lang === "zh"
                            ? "松开加入队列 · 上线后自动发送"
                            : "Drop to queue until online"}
                        </span>
                      ) : isSelected ? (
                        <span className="peer-consent-badge offline">
                          {lang === "zh"
                            ? "离线 · 发送后自动排队待上线"
                            : "Offline · Sends will queue"}
                        </span>
                      ) : (
                        <span className="peer-consent-badge offline">
                          {lang === "zh" ? "离线" : "Offline"}
                        </span>
                      )
                    ) : isDropTarget ? (
                      isMutualActive ? (
                        <span>{t.sync.dropPeerHint}</span>
                      ) : (
                        <span className="peer-drop-warn-hint">
                          {lang === "zh"
                            ? "需要双方互相勾选后才能互传"
                            : "Both devices must check each other to transfer"}
                        </span>
                      )
                    ) : peerWantsMe ? (
                      <span className="peer-consent-badge invite">
                        {lang === "zh" ? "对方已勾选 · 点此同意信任" : "Peer checked you · Click to trust"}
                      </span>
                    ) : waitingForPeer ? (
                      <span className="peer-consent-badge waiting">
                        {lang === "zh" ? "等待对方勾选" : "Waiting for peer"}
                      </span>
                    ) : !isSelected ? (
                      <span className="peer-consent-badge new-peer">
                        {lang === "zh" ? "未信任 · 点此勾选开启互传" : "Untrusted · Click to trust"}
                      </span>
                    ) : null}
                  </div>
                  <input
                    type="checkbox"
                    checked={isSelected}
                    readOnly
                  />
                </div>
              );
            })}
          </div>
        )}

        {peers.some((p) => p.pin_required) && (
          <div className="pin-override-row" style={{ marginTop: 8 }}>
            <Lock size={13} />
            <input
              type="password"
              placeholder="LAN PIN"
              value={peerPinInput}
              onChange={(e) => setPeerPinInput(e.target.value)}
            />
          </div>
        )}
      </section>

      {/* STANDALONE SECTION: Peer Receive Folder (v0.44.0 Item #9: flows when staged files are waiting in cache!) */}
      <section
        className={`glass-card target-dir-standalone-card ${
          hasStagedFiles ? "flowing-active-border" : ""
        }`}
        title={t.sync.targetDirTooltip}
      >
        <div className="target-dir-header">
          <span className="target-dir-label">
            <FolderOpen size={14} className="accent-icon" />{" "}
            <strong>{t.sync.targetDirTitle}</strong>
          </span>
          <div className="target-dir-header-actions">
            {platform.os === "ios" && (
              <button
                className={`btn btn-sm btn-outline btn-pill target-dir-add-btn ios-icloud-hdr-btn ${
                  iosIcloudBound ? "bound" : ""
                }`}
                title={
                  iosIcloudBound
                    ? `iCloud: ${iosIcloudBound}`
                    : lang === "zh"
                    ? "授权一次「iCloud 云盘 → 下载」目录，后续收到下载目录文件将全自动直存"
                    : "Authorize iCloud Drive → Downloads once for silent auto-save"
                }
                onClick={async () => {
                  try {
                    const p = await iosPickFolderWithBookmark("icloud_downloads");
                    if (p) {
                      setIosIcloudBound(p);
                      onToast(
                        lang === "zh"
                          ? "已绑定 iCloud 云盘下载目录，后续收到文件将自动直存！"
                          : "Bound iCloud Drive Downloads folder!",
                        "success"
                      );
                    }
                  } catch (err) {
                    if (!String(err).includes("CANCELLED")) {
                      onToast(String(err), "error");
                    }
                  }
                }}
              >
                <Cloud size={12} />
                <span className="ios-icloud-prefix">iCloud</span>
                <span>
                  {iosIcloudBound
                    ? lang === "zh"
                      ? "已授权"
                      : "OK"
                    : lang === "zh"
                    ? "授权"
                    : "Bind"}
                </span>
              </button>
            )}
            <button
              className="btn btn-sm btn-outline btn-pill target-dir-add-btn"
              onClick={() => setAddingTargetDir((v) => !v)}
            >
              <FolderPlus size={13} /> {t.sync.targetDirAdd}
            </button>
          </div>
        </div>

        <div className="target-dir-chips">
          <button
            className={`dir-tag-chip ${
              activeTargetDir === ""
                ? hasStagedFiles
                  ? "active dir-pill-flowing"
                  : "active"
                : ""
            }`}
            onClick={() => handleSelectTargetDir("")}
          >
            {t.sync.targetDirDefault}
          </button>
          <button
            className={`dir-tag-chip ${
              activeTargetDir === "__DOWNLOADS__"
                ? hasStagedFiles
                  ? "active dir-pill-flowing"
                  : "active"
                : ""
            }`}
            title={
              lang === "zh"
                ? "保存到各系统默认下载目录（iOS 优先保存至 iCloud 云盘下载目录）"
                : "Save to each OS default Downloads folder (iCloud Drive Downloads on iOS)"
            }
            onClick={() =>
              handleSelectTargetDir(
                activeTargetDir === "__DOWNLOADS__" ? "" : "__DOWNLOADS__"
              )
            }
          >
            {lang === "zh" ? "下载目录" : "Downloads"}
          </button>
          {/* v0.44.0 Item #3: Cross-platform Photo Library preset (Desktop Pictures / Mobile Photo Album) */}
          <button
            className={`dir-tag-chip ${
              activeTargetDir === "__PHOTOS__"
                ? hasStagedFiles
                  ? "active dir-pill-flowing"
                  : "active"
                : ""
            }`}
            title={
              lang === "zh"
                ? "保存到对方照片图库（桌面版存入系统图片目录，手机版自动存入手机相册）"
                : "Save to peer Photo Library (Desktop Pictures / Mobile Photos Album)"
            }
            onClick={() =>
              handleSelectTargetDir(
                activeTargetDir === "__PHOTOS__" ? "" : "__PHOTOS__"
              )
            }
          >
            {lang === "zh" ? "照片图库" : "Photos"}
          </button>
          {targetDirTags.map((dir) => (
            <div
              key={dir}
              className={`dir-tag-chip ${
                activeTargetDir === dir
                  ? hasStagedFiles
                    ? "active dir-pill-flowing"
                    : "active"
                  : ""
              }`}
              title={`${dir} (${lang === "zh" ? "点选后 Ctrl+C 复制，右键可复制/删除" : "Ctrl+C to copy, right-click for menu"})`}
              onClick={() =>
                handleSelectTargetDir(activeTargetDir === dir ? "" : dir)
              }
              onContextMenu={(e) => {
                e.preventDefault();
                e.stopPropagation();
                handleSelectTargetDir(dir);
                setDirTagCtxMenu({
                  x: Math.max(8, Math.min(e.clientX, window.innerWidth - 150)),
                  y: Math.max(8, Math.min(e.clientY, window.innerHeight - 96)),
                  dir,
                });
              }}
              onTouchStart={(e) => {
                const touch = e.touches[0];
                if (!touch) return;
                clearLongPress();
                const cx = touch.clientX;
                const cy = touch.clientY;
                longPressTimerRef.current = window.setTimeout(() => {
                  handleSelectTargetDir(dir);
                  setDirTagCtxMenu({
                    x: Math.max(8, Math.min(cx, window.innerWidth - 150)),
                    y: Math.max(8, Math.min(cy, window.innerHeight - 96)),
                    dir,
                  });
                }, 450);
              }}
              onTouchEnd={clearLongPress}
              onTouchMove={clearLongPress}
              onTouchCancel={clearLongPress}
            >
              <span className="dir-tag-text">{dir}</span>
              <span
                className="dir-tag-del"
                title={lang === "zh" ? "删除标签" : "Delete tag"}
                onClick={(e) => handleRemoveTargetDirTag(dir, e)}
              >
                ×
              </span>
            </div>
          ))}
        </div>

        {addingTargetDir && (
          <div className="target-dir-creator">
            <input
              type="text"
              autoFocus
              placeholder={t.sync.targetDirPlaceholder}
              value={newTargetDirInput}
              onChange={(e) => setNewTargetDirInput(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") handleAddTargetDirTag();
                if (e.key === "Escape") setAddingTargetDir(false);
              }}
            />
            {!platform.is_mobile && (
              <button
                className="btn btn-sm btn-outline btn-pill target-dir-action-btn"
                title={t.settings.browseBtn}
                onClick={async () => {
                  const picked = await pickDirectoryDialog(activeTargetDir || undefined);
                  if (picked) handleAddTargetDirTag(picked);
                }}
              >
                <FolderOpen size={13} />
              </button>
            )}
            <button
              className="btn btn-sm btn-primary btn-pill target-dir-action-btn"
              onClick={() => handleAddTargetDirTag()}
            >
              +
            </button>
          </div>
        )}
      </section>

      {/* Live File Streaming Progress Card(s) — v0.47.0 Item #5: ONE unified card per direction listing
          concurrent files sequentially above ONE single Overall Total Progress Bar + unified controls! */}
      {activeTransferGroups.map((group) => {
        const isOutgoing = group.direction === "outgoing";
        const isPreemptHovered =
          isOutgoing && queueDrag?.hoverTarget?.kind === "top";
        const anyStalled = group.items.some((p) => p.status === "stalled");
        const allPaused = group.items.every((p) => p.status === "paused");

        // Compute ONE unified bottom Overall Total Progress Bar (multi-device, multi-file folder batch, or parallel files)
        let overallBar: { label: string; countText: string; pct: number } | null = null;
        if (isOutgoing && multiDeviceBatch) {
          const devList = Object.values(multiDeviceBatch.devices);
          if (devList.length >= 2) {
            const totalSlots = devList.length * multiDeviceBatch.totalFilesPerDevice;
            const doneDevices = devList.filter((d) => d.completed).length;
            let sumFrac = 0;
            for (const d of devList) {
              if (d.completed) {
                sumFrac += multiDeviceBatch.totalFilesPerDevice;
              } else {
                sumFrac +=
                  d.currentIndex + Math.min(99.5, Math.max(0, d.filePct)) / 100;
              }
            }
            const allDone = doneDevices === devList.length;
            const overallPct = allDone
              ? 100
              : Math.min(99.9, (sumFrac / Math.max(1, totalSlots)) * 100);
            overallBar = {
              label: lang === "zh" ? "总进度" : "Overall",
              countText:
                lang === "zh"
                  ? `${doneDevices} / ${devList.length} 台设备已完成`
                  : `${doneDevices} / ${devList.length} devices done`,
              pct: overallPct,
            };
          }
        }
        if (!overallBar) {
          let maxBatchTotal = 0;
          for (const p of group.items) {
            if (p.batch_total && p.batch_total > maxBatchTotal) {
              maxBatchTotal = p.batch_total;
            }
          }
          if (
            maxBatchTotal <= 1 &&
            isOutgoing &&
            batchProgress &&
            batchProgress.totalFiles > 1
          ) {
            maxBatchTotal = batchProgress.totalFiles;
          }
          if (maxBatchTotal > 1) {
            let minIdx = Number.POSITIVE_INFINITY;
            let maxIdx = 0;
            const byIndex = new Map<number, number>();
            for (const p of group.items) {
              const idx =
                p.batch_index != null
                  ? p.batch_index
                  : isOutgoing && batchProgress
                  ? batchProgress.currentIndex
                  : 0;
              if (idx < minIdx) minIdx = idx;
              if (idx > maxIdx) maxIdx = idx;
              const prevPct = byIndex.get(idx) ?? 0;
              byIndex.set(idx, Math.max(prevPct, Math.min(100, p.percent)));
            }
            if (!Number.isFinite(minIdx)) minIdx = 0;
            let activeFracSum = 0;
            for (const pctVal of byIndex.values()) {
              activeFracSum += pctVal / 100;
            }
            const completedBefore = Math.max(0, minIdx);
            const overallPct = Math.min(
              100,
              ((completedBefore + activeFracSum) / maxBatchTotal) * 100
            );
            overallBar = {
              label: lang === "zh" ? "总进度" : "Overall",
              countText: `${Math.min(maxIdx + 1, maxBatchTotal)} / ${maxBatchTotal}`,
              pct: overallPct,
            };
          } else if (group.items.length > 1) {
            const sumTotal = group.items.reduce(
              (acc, p) => acc + Math.max(0, p.total_bytes || 0),
              0
            );
            const sumDone = group.items.reduce(
              (acc, p) => acc + Math.max(0, p.transferred_bytes || 0),
              0
            );
            const overallPct =
              sumTotal > 0
                ? Math.min(100, (sumDone / sumTotal) * 100)
                : group.items.reduce((a, p) => a + Math.min(100, p.percent), 0) /
                  group.items.length;
            overallBar = {
              label: lang === "zh" ? "总进度" : "Overall",
              countText:
                lang === "zh"
                  ? `${group.items.length} 个文件同时传输 · ${formatBytes(sumDone)} / ${formatBytes(sumTotal)}`
                  : `${group.items.length} files · ${formatBytes(sumDone)} / ${formatBytes(sumTotal)}`,
              pct: overallPct,
            };
          }
        }

        const primaryTid = group.items[0]?.transfer_id || "";

        return (
          <div
            key={`group-${group.direction}`}
            data-active-outgoing-banner={isOutgoing ? "true" : undefined}
            className={`glass-card transfer-progress-banner flowing-active-border ${
              anyStalled ? "stalled" : ""
            } ${isPreemptHovered ? "queue-preempt-drop-active" : ""}`}
            onContextMenu={(e) => {
              if (!primaryTid) return;
              e.preventDefault();
              e.stopPropagation();
              setHistCtxMenu(null);
              setBatchMenu(null);
              setLiveClipCtxMenu(null);
              setQueueCtxMenu(null);
              setProgCtxMenu({
                x: Math.max(8, Math.min(e.clientX, window.innerWidth - 186)),
                y: Math.max(8, Math.min(e.clientY, window.innerHeight - 220)),
                transferId: primaryTid,
              });
            }}
          >
            {isPreemptHovered && (
              <div className="queue-preempt-ribbon">
                <Zap size={12} />{" "}
                {lang === "zh"
                  ? "松开立即优先传输（当前任务将暂停并排至队列第 1 位）"
                  : "Release to start immediately (current task pauses at Queue #1)"}
              </div>
            )}

            <div className="prog-file-rows">
              {group.items.map((prog, rowIdx) => (
                <div
                  key={prog.transfer_id}
                  className={`prog-file-row ${rowIdx > 0 ? "prog-file-row-sub" : ""}`}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    setHistCtxMenu(null);
                    setBatchMenu(null);
                    setLiveClipCtxMenu(null);
                    setQueueCtxMenu(null);
                    setProgCtxMenu({
                      x: Math.max(8, Math.min(e.clientX, window.innerWidth - 186)),
                      y: Math.max(8, Math.min(e.clientY, window.innerHeight - 220)),
                      transferId: prog.transfer_id,
                    });
                  }}
                >
                  <div className="prog-info">
                    <span className="prog-filename">
                      {prog.direction === "outgoing"
                        ? t.sync.sendingProg
                        : t.sync.receivingProg}
                      : <strong>{prog.file_name}</strong>
                      {prog.direction === "outgoing" &&
                        (prog.batch_id &&
                        batchTargetNameMapRef.current.get(prog.batch_id) ? (
                          <span className="prog-target-tag">
                            → {batchTargetNameMapRef.current.get(prog.batch_id)}
                          </span>
                        ) : activeOutgoingTarget ? (
                          <span className="prog-target-tag">
                            → {activeOutgoingTarget}
                          </span>
                        ) : null)}
                      {prog.channel_label && (
                        <span
                          className={`prog-channel-pill ${
                            prog.channel_label.includes("局域网")
                              ? "ch-lan"
                              : prog.channel_label.includes("UDP")
                              ? "ch-udp"
                              : prog.channel_label.includes("应急")
                              ? "ch-emergency"
                              : "ch-relay"
                          }`}
                        >
                          {prog.channel_label}
                        </span>
                      )}
                      {isOutgoing &&
                        multiDeviceBatch &&
                        (prog.batch_total ?? 1) > 1 && (
                          <span className="prog-row-subcount">
                            ({Math.min((prog.batch_index ?? 0) + 1, prog.batch_total ?? 1)}/
                            {prog.batch_total})
                          </span>
                        )}
                      {rowIdx === 0 &&
                        isOutgoing &&
                        transferQueue.length > 0 && (
                          <span className="queue-inline-badge">
                            <Clock size={11} />{" "}
                            {lang === "zh"
                              ? `后续 ${transferQueue.length} 个任务排队中`
                              : `${transferQueue.length} queued`}
                          </span>
                        )}
                      {prog.status === "paused" && (
                        <span className="status-pill wait" style={{ marginLeft: 8 }}>
                          {t.sync.paused}
                        </span>
                      )}
                      {prog.status === "stalled" && (
                        <span className="status-pill warn" style={{ marginLeft: 8 }}>
                          {t.sync.stalled}
                        </span>
                      )}
                    </span>
                    <div className="prog-metrics">
                      {formatSpeed(prog.speed_bps) && (
                        <span className="speed-pill">
                          {formatSpeed(prog.speed_bps)}
                        </span>
                      )}
                      {(() => {
                        if (
                          prog.status !== "transferring" ||
                          prog.total_bytes <= 0 ||
                          prog.transferred_bytes <= 0 ||
                          prog.percent >= 99.5
                        ) {
                          return null;
                        }
                        const track = etaTrackerRef.current.get(prog.transfer_id);
                        const elapsedSec = track
                          ? Math.max(0.5, (Date.now() - track.startedAt) / 1000)
                          : 0;
                        const avgBps =
                          elapsedSec >= 1 && prog.transferred_bytes > 0
                            ? prog.transferred_bytes / elapsedSec
                            : 0;
                        const effBps =
                          track && track.ewmaBps > 0
                            ? track.ewmaBps
                            : prog.speed_bps > 0
                            ? prog.speed_bps
                            : avgBps;
                        if (effBps <= 0) return null;
                        const remBytes = Math.max(
                          0,
                          prog.total_bytes - prog.transferred_bytes
                        );
                        const etaSec = remBytes / effBps;
                        const isLarge = prog.total_bytes >= 5 * 1024 * 1024;
                        if (etaSec < (isLarge ? 2 : 3)) return null;
                        const etaText = formatEta(etaSec, lang);
                        if (!etaText) return null;
                        return (
                          <span className="eta-pill">
                            <Clock size={11} /> {etaText}
                          </span>
                        );
                      })()}
                      <span>
                        {formatBytes(prog.transferred_bytes)} /{" "}
                        {formatBytes(prog.total_bytes)} ({prog.percent.toFixed(1)}%)
                      </span>
                    </div>
                  </div>

                  {uiMode === "standard" && prog.status_detail && (
                    <div className="prog-detail-line">{prog.status_detail}</div>
                  )}

                  <div className="prog-track">
                    <div
                      className="prog-fill prog-fill-flowing"
                      style={{ width: `${Math.min(100, prog.percent)}%` }}
                    />
                  </div>
                </div>
              ))}
            </div>

            {overallBar && (
              <div className="prog-batch-block prog-batch-unified">
                <div className="prog-batch-info">
                  <span>
                    {overallBar.label}: <strong>{overallBar.countText}</strong>
                  </span>
                  <span>{overallBar.pct.toFixed(1)}%</span>
                </div>
                <div className="prog-track prog-track-batch">
                  <div
                    className="prog-fill prog-fill-batch prog-fill-flowing"
                    style={{ width: `${overallBar.pct}%` }}
                  />
                </div>
              </div>
            )}

            {/* Unified capsule-pill neutral outline buttons at the bottom of the single transfer card */}
            <div className="prog-controls-centered">
              {allPaused ? (
                <button
                  className="btn btn-sm btn-outline btn-pill"
                  onClick={() => handleResumeTransferGroup(group.items)}
                >
                  <Play size={12} /> {t.sync.resumeBtn}
                </button>
              ) : (
                <button
                  className="btn btn-sm btn-outline btn-pill"
                  onClick={() => handlePauseTransferGroup(group.items)}
                >
                  <Pause size={12} /> {t.sync.pauseBtn}
                </button>
              )}
              {isOutgoing ? (
                lastFileBatch && (
                  <button
                    className="btn btn-sm btn-outline btn-pill"
                    onClick={() => handleRetryTransferGroup(group.items)}
                  >
                    <RotateCcw size={12} /> {t.sync.retryBtn}
                  </button>
                )
              ) : (
                <button
                  className="btn btn-sm btn-outline btn-pill"
                  onClick={async () => {
                    await refreshStatus();
                    onToast(
                      lang === "zh"
                        ? "已刷新连接通道，等待断点续传"
                        : "Link refreshed for resumable receive",
                      "info"
                    );
                  }}
                >
                  <RotateCcw size={12} />{" "}
                  {lang === "zh" ? "刷新重连" : "Reconnect"}
                </button>
              )}
              <button
                className="btn btn-sm btn-outline btn-pill"
                onClick={() => handleStopTransferGroup(group.items)}
              >
                <Square size={12} /> {t.sync.stopBtn}
              </button>
            </div>
          </div>
        );
      })}

      {/* Queued File Transfer Tasks Stack (v0.32.0 Item #4: Drag-to-Reorder, Drag-to-Top Preemption & Context Menu) */}
      {transferQueue.length > 0 && (
        <div className="glass-card transfer-queue-card">
          <div className="transfer-queue-header">
            <div className="transfer-queue-title">
              <Clock size={14} className="accent-icon" />
              <strong>
                {lang === "zh"
                  ? `排队等待传输 (${transferQueue.length} 个任务)`
                  : `Queued Transfers (${transferQueue.length})`}
              </strong>
              <span className="transfer-queue-hint">
                {lang === "zh"
                  ? "可拖动调整顺序（拖到最顶部立即优先），右键更多选项"
                  : "Drag to reorder (drop onto top bar to start immediately) · Right-click for options"}
              </span>
            </div>
            <button
              className="btn btn-sm btn-outline btn-pill"
              onClick={handleClearTransferQueue}
            >
              <Trash2 size={12} /> {lang === "zh" ? "清空队列" : "Clear Queue"}
            </button>
          </div>

          <div className="transfer-queue-list">
            {transferQueue.map((job, idx) => {
              const dirLabel =
                job.targetDir === "__DOWNLOADS__"
                  ? lang === "zh"
                    ? "下载目录"
                    : "Downloads"
                  : job.targetDir === "__PHOTOS__"
                  ? lang === "zh"
                    ? "照片图库"
                    : "Photos"
                  : job.targetDir
                  ? baseName(job.targetDir)
                  : "";
              const isDraggingThis = queueDrag?.jobId === job.id;
              const isHoverIndex =
                queueDrag &&
                queueDrag.jobId !== job.id &&
                queueDrag.hoverTarget?.kind === "index" &&
                queueDrag.hoverTarget.index === idx;
              const dropIndicatorClass = isHoverIndex
                ? queueDrag.fromIndex > idx
                  ? "queue-drop-before"
                  : "queue-drop-after"
                : "";
              return (
                <div
                  key={job.id}
                  data-queue-item-index={idx}
                  className={`transfer-queue-item queue-draggable-item ${
                    isDraggingThis ? "queue-item-dragging" : ""
                  } ${dropIndicatorClass}`}
                  onPointerDown={(e) => {
                    if (e.button !== 0) return;
                    if ((e.target as HTMLElement).closest("button")) return;
                    queueDragStartRef.current = {
                      jobId: job.id,
                      fromIndex: idx,
                      startX: e.clientX,
                      startY: e.clientY,
                      active: false,
                    };
                  }}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    setHistCtxMenu(null);
                    setBatchMenu(null);
                    setLiveClipCtxMenu(null);
                    setProgCtxMenu(null);
                    setPeerCtxMenu(null);
                    setQueueCtxMenu({
                      x: Math.max(8, Math.min(e.clientX, window.innerWidth - 236)),
                      y: Math.max(8, Math.min(e.clientY, window.innerHeight - 260)),
                      jobId: job.id,
                    });
                  }}
                  onTouchStart={(e) => {
                    const touch = e.touches[0];
                    if (!touch) return;
                    clearLongPress();
                    const cx = touch.clientX;
                    const cy = touch.clientY;
                    longPressTimerRef.current = window.setTimeout(() => {
                      setHistCtxMenu(null);
                      setBatchMenu(null);
                      setLiveClipCtxMenu(null);
                      setProgCtxMenu(null);
                      setQueueCtxMenu({
                        x: Math.max(8, Math.min(cx, window.innerWidth - 236)),
                        y: Math.max(8, Math.min(cy, window.innerHeight - 260)),
                        jobId: job.id,
                      });
                    }, 480);
                  }}
                  onTouchEnd={clearLongPress}
                  onTouchMove={clearLongPress}
                  onTouchCancel={clearLongPress}
                >
                  <div className="queue-item-head">
                    <div className="queue-item-left">
                      <GripVertical size={13} className="queue-drag-grip" />
                      <span className="queue-rank-pill">
                        {lang === "zh" ? `排队 #${idx + 1}` : `#${idx + 1}`}
                      </span>
                      {job.waitingForOfflinePeer && (
                        <span className="status-pill wait">
                          {job.waitingForOfflinePeer.reason === "consent"
                            ? lang === "zh"
                              ? "待确认"
                              : "Pending"
                            : lang === "zh"
                            ? "待上线"
                            : "Offline"}
                        </span>
                      )}
                      {job.pausedByPreempt && (
                        <span className="status-pill wait">
                          {lang === "zh" ? "已暂停" : "Paused"}
                        </span>
                      )}
                      <span className="queue-item-name" title={job.fileSummary}>
                        {job.fileSummary}
                      </span>
                      <span className="queue-item-target">
                        → {job.targetSummary}
                      </span>
                      {dirLabel && (
                        <span className="queue-item-dir" title={job.targetDir || ""}>
                          · {dirLabel}
                        </span>
                      )}
                    </div>
                    <div className="queue-item-right">
                      <span className="queue-status-text">
                        {job.waitingForOfflinePeer
                          ? job.waitingForOfflinePeer.reason === "consent"
                            ? lang === "zh"
                              ? `等待「${job.waitingForOfflinePeer.deviceName}」回勾后自动发送`
                              : `Waiting for ${job.waitingForOfflinePeer.deviceName} to check back`
                            : lang === "zh"
                            ? `等待「${job.waitingForOfflinePeer.deviceName}」上线后自动发送`
                            : `Waiting for ${job.waitingForOfflinePeer.deviceName} to come online`
                          : job.pausedByPreempt
                          ? lang === "zh"
                            ? job.pausedPercent
                              ? `已暂停 · 进度 ${job.pausedPercent.toFixed(1)}%（断点续传）`
                              : "已暂停 · 排后等待（断点续传）"
                            : job.pausedPercent
                            ? `Paused · ${job.pausedPercent.toFixed(1)}% (resumable)`
                            : "Paused · Resumable"
                          : lang === "zh"
                          ? "等待中 · 0%"
                          : "Waiting · 0%"}
                      </span>
                      <button
                        className="queue-remove-btn"
                        title={lang === "zh" ? "取消此排队任务" : "Remove from queue"}
                        onClick={() => handleRemoveQueuedJob(job.id)}
                      >
                        <X size={13} />
                      </button>
                    </div>
                  </div>
                  {job.waitingForOfflinePeer && (
                    <div className="queue-offline-keepopen-hint">
                      {lang === "zh"
                        ? hasCustomRelayRef.current
                          ? `提示：离线排队由本机托管触发，请保持 ${appBrandZh} 运行（关闭程序将取消此排队任务；暂不支持关机后微信式离线托管）`
                          : `提示：离线排队需保持本机 ${appBrandZh} 运行，待对方上线即自动开始发送；关闭程序后此排队任务将自动消失`
                        : `Note: Keep ${appBrandEn} open while waiting — closing the app discards this local wait queue.`}
                    </div>
                  )}
                  <div className="prog-track prog-track-queued">
                    {job.pausedByPreempt && (job.pausedPercent ?? 0) > 0 ? (
                      <div
                        className="prog-fill-queued-paused"
                        style={{ width: `${Math.min(100, job.pausedPercent!)}%` }}
                      />
                    ) : (
                      <div className="prog-fill-queued-idle" />
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      )}

      {/* Receiver Interruption Retry Banner (Item #11) */}
      {incomingInterrupted && !hasActiveIncoming && (
        <div className="glass-card retry-banner">
          <div className="retry-info">
            <AlertTriangle size={15} className="warn-icon" />
            <span>
              <strong>
                {lang === "zh" ? "接收中断" : "Receive Interrupted"}:
              </strong>{" "}
              {incomingInterrupted.fileName}
              {incomingInterrupted.percent > 0
                ? ` (${incomingInterrupted.percent.toFixed(0)}%)`
                : ""}{" "}
              —{" "}
              {incomingInterrupted.errorMsg ||
                (lang === "zh"
                  ? "已保留断点缓存，可刷新连接或请发送方重试续传"
                  : "Breakpoint cached; refresh to resume")}
            </span>
          </div>
          <div className="action-btn-group">
            <button
              className="btn btn-sm btn-primary"
              onClick={async () => {
                await refreshStatus();
                onToast(
                  lang === "zh"
                    ? "已刷新通道并就绪断点续传"
                    : "Link refreshed & ready to resume",
                  "info"
                );
              }}
            >
              <RotateCcw size={13} /> {t.sync.retryBtn}
            </button>
            <button
              className="btn btn-sm btn-ghost"
              onClick={() => setIncomingInterrupted(null)}
            >
              <X size={14} />
            </button>
          </div>
        </div>
      )}

      {/* Retry Banner when transfer was interrupted or stopped */}
      {retryJob && activeTransferList.length === 0 && (
        <div className="glass-card retry-banner">
          <div className="retry-info">
            <AlertTriangle size={15} className="warn-icon" />
            <span>
              <strong>{t.sync.failed}:</strong> {retryJob.errorMsg}
            </span>
          </div>
          <div className="action-btn-group">
            <button
              className="btn btn-sm btn-primary"
              disabled={sending}
              onClick={handleRetryFailedJob}
            >
              <RotateCcw size={13} /> {t.sync.retryBtn}
            </button>
            <button
              className="btn btn-sm btn-ghost"
              onClick={() => setRetryJob(null)}
            >
              <X size={14} />
            </button>
          </div>
        </div>
      )}

      {/* MAIN WORKBENCH: Live Shared Clipboard + Action Buttons + Text Composer + History */}
      <section className="glass-card beam-composer-card">
        {/* 1. Exclusive Top Zone: Live Real-Time Shared Clipboard (Flowing border when non-empty + Clear pill btn! Items #14 & #22) */}
        <div
          data-drop-zone="live-clipboard"
          className={`live-clipboard-zone ${
            liveClip.kind !== "empty" ? "flowing-active-border" : ""
          } ${dropHover?.kind === "live-clipboard" ? "drop-active" : ""}`}
          onContextMenu={(e) => {
            if (liveClip.kind === "empty") return;
            e.preventDefault();
            e.stopPropagation();
            setHistCtxMenu(null);
            setBatchMenu(null);
            setLiveClipCtxMenu({
              x: Math.max(8, Math.min(e.clientX, window.innerWidth - 196)),
              y: Math.max(8, Math.min(e.clientY, window.innerHeight - 280)),
            });
          }}
          onTouchStart={(e) => {
            if (liveClip.kind === "empty") return;
            const touch = e.touches[0];
            if (!touch) return;
            clearLongPress();
            const cx = touch.clientX;
            const cy = touch.clientY;
            longPressTimerRef.current = window.setTimeout(() => {
              setHistCtxMenu(null);
              setBatchMenu(null);
              setLiveClipCtxMenu({
                x: Math.max(8, Math.min(cx, window.innerWidth - 196)),
                y: Math.max(8, Math.min(cy, window.innerHeight - 280)),
              });
            }, 500);
          }}
          onTouchEnd={clearLongPress}
          onTouchMove={clearLongPress}
          onTouchCancel={clearLongPress}
          title={
            liveClip.kind !== "empty"
              ? `${liveClip.source_device ? `${liveClip.source_device} · ` : ""}${formatBytes(
                  liveClip.size_bytes
                )}${liveClip.updated_at ? ` · ${liveClip.updated_at}` : ""}`
              : t.sync.liveClipEmpty
          }
        >
          <div className="live-clip-header">
            <div className="live-clip-title-left">
              <Sparkles size={14} className="accent-icon" />
              <strong>{t.sync.liveClipTitle}</strong>
              {dropHover?.kind === "live-clipboard" ? (
                <span className="clip-sync-tag synced">
                  {t.sync.dropClipHint}
                </span>
              ) : (
                liveClip.kind !== "empty" && (
                  <>
                    <span className="clip-kind-tag">
                      {renderLiveKindLabel(liveClip.kind)}
                    </span>
                    <span
                      className={`clip-sync-tag ${
                        liveClip.sync_state === "received" ||
                        liveClip.sync_state === "auto_synced" ||
                        liveClip.sync_state === "pushed"
                          ? "synced"
                          : ""
                      }`}
                    >
                      {renderLiveStateLabel(liveClip.sync_state)}
                    </span>
                  </>
                )
              )}
            </div>
            {liveClip.kind !== "empty" && (
              <div className="action-btn-group">
                <button
                  className="btn btn-sm btn-outline btn-pill"
                  onClick={async () => {
                    try {
                      if (liveClip.kind === "image" && liveClip.image_base64) {
                        await copyImageToClipboard(liveClip.image_base64);
                      } else if (liveClip.kind === "files" && liveClip.file_paths.length > 0) {
                        await copyFilesToClipboard(liveClip.file_paths);
                      } else {
                        await copyTextToClipboard(
                          liveClip.text_preview || liveClip.summary
                        );
                      }
                      onToast(
                        lang === "zh" ? "已复制到本机剪贴板" : "Copied to clipboard",
                        "success"
                      );
                    } catch (err) {
                      onToast(String(err), "error");
                    }
                  }}
                >
                  <Copy size={12} /> {t.sync.copy}
                </button>
                <button
                  className="btn btn-sm btn-outline btn-pill"
                  title={
                    lang === "zh"
                      ? "仅清空本机剪贴板内容"
                      : "Clear local device clipboard only"
                  }
                  onClick={async () => {
                    const empty = await p2pClearClipboard();
                    setLiveClip(empty);
                    onToast(
                      lang === "zh" ? "已清空本机剪贴板" : "Local clipboard cleared",
                      "info"
                    );
                  }}
                >
                  <Trash2 size={12} /> {lang === "zh" ? "清空" : "Clear"}
                </button>
                <button
                  className="btn btn-sm btn-outline btn-pill"
                  title={
                    lang === "zh"
                      ? "一键同步清空本机及所有在线互联设备的剪贴板内容（局域网与跨网设备均即时生效）"
                      : "Clear clipboard simultaneously on this device and ALL online connected devices (LAN & cross-network)"
                  }
                  onClick={async () => {
                    try {
                      const empty = await p2pClearClipboardAll();
                      setLiveClip(empty);
                      onToast(
                        lang === "zh"
                          ? "已清空本机及所有在线互联设备的剪贴板"
                          : "Cleared clipboard on this device and all online peers",
                        "info"
                      );
                    } catch (err) {
                      onToast(String(err), "error");
                    }
                  }}
                >
                  <Eraser size={12} />{" "}
                  {lang === "zh" ? "清空所有" : "Clear All"}
                </button>
              </div>
            )}
          </div>

          {liveClip.kind === "empty" ? (
            <p className="live-clip-empty">{t.sync.liveClipEmpty}</p>
          ) : (
            <div className="live-clip-content">
              {(liveClip.kind === "text" || liveClip.kind === "html") && (
                <p className="transfer-snippet">
                  {liveClip.text_preview || liveClip.summary}
                </p>
              )}

              {liveClip.kind === "image" && liveClip.image_base64 && (
                <div className="live-clip-img-row">
                  <img
                    src={liveClip.image_base64}
                    alt="Clipboard preview"
                    className="live-clip-thumb"
                  />
                  <div className="action-btn-group">
                    {!IS_CINEEDROP && (
                      <>
                        <button
                          className="btn btn-sm btn-outline btn-pill"
                          onClick={() =>
                            onOpenImageInWhiteboard(liveClip.image_base64!)
                          }
                        >
                          <Palette size={13} /> {t.capture.toBoard}
                        </button>
                        <button
                          className="btn btn-sm btn-outline btn-pill"
                          onClick={() => onOpenImageInOcr(liveClip.image_base64!)}
                        >
                          <ScanText size={13} /> {t.capture.toOcr}
                        </button>
                      </>
                    )}
                    <button
                      className="btn btn-sm btn-outline btn-pill"
                      onClick={() =>
                        saveImageWithDialog(liveClip.image_base64!)
                      }
                    >
                      <Download size={13} /> {t.capture.saveFile}
                    </button>
                  </div>
                </div>
              )}

              {liveClip.kind === "files" && (
                <div className="live-clip-files-row">
                  <div className="file-chips-wrap">
                    {liveClip.file_names.map((fn, idx) => (
                      <span key={idx} className="file-chip-item">
                        <FileText size={13} /> {fn}
                      </span>
                    ))}
                  </div>
                  {liveClip.file_paths.length > 0 && (
                    <div className="action-btn-group">
                      <button
                        className="btn btn-sm btn-outline btn-pill"
                        onClick={(e) => {
                          if (liveClip.file_paths.length > 1) {
                            openBatchMenuAt(e, "open", liveClip.file_paths);
                          } else {
                            openReceivedFile(liveClip.file_paths[0]).catch(
                              (err) => onToast(String(err), "error")
                            );
                          }
                        }}
                      >
                        <ExternalLink size={13} /> {t.sync.openFile}
                      </button>
                      <button
                        className="btn btn-sm btn-outline btn-pill"
                        onClick={(e) => {
                          if (liveClip.file_paths.length > 1) {
                            openBatchMenuAt(e, "folder", liveClip.file_paths);
                          } else {
                            openFileFolder(liveClip.file_paths[0]).catch(
                              (err) => onToast(String(err), "error")
                            );
                          }
                        }}
                      >
                        <FolderOpen size={13} /> {t.sync.openFolder}
                      </button>
                    </div>
                  )}
                </div>
              )}
            </div>
          )}
        </div>

        {/* 2. Standard Full-Width Action Buttons: Blue when clipboard non-empty, disabled gray when empty! (Item #13) */}
        <div className="quick-beam-2col">
          <button
            className={`btn btn-block sync-wide-std-btn ${
              liveClip.kind !== "empty" ? "btn-primary" : "btn-disabled-gray"
            }`}
            title={t.sync.pushClipSub}
            disabled={sending || liveClip.kind === "empty"}
            onClick={handleForcePushClipboard}
          >
            <ClipboardList size={16} />
            <span>{t.sync.pushClipTitle}</span>
          </button>

          {platform.is_mobile ? (
            <div className="mobile-direct-send-3col">
              <button
                className="btn btn-primary"
                onClick={async () => {
                  // v0.45.0 Item #7: On Android 10-16 Scoped Storage, HTML <input type="file"> reads real bytes cleanly
                  // (avoids raw `content://.../image%3A...` 0 B URI failures from plugin-dialog on Android 13 tablets!)
                  if (platform.os === "android") {
                    photoInputRef.current?.click();
                    return;
                  }
                  try {
                    const photos = await pickPhotosNative();
                    if (photos.length > 0) {
                      stageFilesIntoCache(photos);
                    }
                  } catch {
                    photoInputRef.current?.click();
                  }
                }}
              >
                <Images size={15} />
                <span>{t.sync.albumMulti}</span>
              </button>
              <button
                className="btn btn-secondary"
                onClick={() => cameraInputRef.current?.click()}
              >
                <Camera size={15} />
                <span>{t.sync.cameraShot}</span>
              </button>
              <button
                className="btn btn-outline"
                onClick={async () => {
                  if (platform.os === "android") {
                    fileInputRef.current?.click();
                    return;
                  }
                  try {
                    const files = await pickFilesForTransfer();
                    if (files.length > 0) {
                      stageFilesIntoCache(files);
                    }
                  } catch {
                    fileInputRef.current?.click();
                  }
                }}
              >
                <FileUp size={15} />
                <span>{t.sync.browseFile}</span>
              </button>
            </div>
          ) : (
            <button
              data-drop-zone="send-files"
              className={`btn btn-primary btn-block sync-wide-std-btn ${
                dropHover?.kind === "send-files" ? "drop-active" : ""
              }`}
              title={t.sync.sendFileSub}
              onClick={(e) => handleDirectPickFilesAndFolders(e)}
            >
              <FileUp size={16} />
              <span>
                {dropHover?.kind === "send-files"
                  ? lang === "zh"
                    ? "松开即可载入待推送区"
                    : "Release to stage files"
                  : lang === "zh"
                  ? "选择文件 文件夹"
                  : "Select Files / Folders"}
              </span>
            </button>
          )}
        </div>

        {/* Temporary Staged Files Cache Box with Mathematically Exact ZERO-Seam Dashed SVG Border (Item #2) */}
        {pendingSharedQueue.length > 0 && (
          <div
            ref={stagedBoxRef}
            className="staged-files-cache-box flowing-dashed-border"
          >
            <svg
              className="flowing-dash-svg"
              aria-hidden="true"
              preserveAspectRatio="none"
            >
              <defs>
                {IS_CINEEDROP ? (
                  <linearGradient id="ccDashGrad" x1="-100%" y1="0%" x2="100%" y2="0%">
                    <stop offset="0%" stopColor="#65e27a" />
                    <stop offset="14%" stopColor="#22d39b" />
                    <stop offset="28%" stopColor="#1ed8c8" />
                    <stop offset="44%" stopColor="#0fa5e9" />
                    <stop offset="58%" stopColor="#2568eb" />
                    <stop offset="70%" stopColor="#4353e8" />
                    <stop offset="84%" stopColor="#0fa5e9" />
                    <stop offset="93%" stopColor="#22d39b" />
                    <stop offset="100%" stopColor="#65e27a" />
                    <animate attributeName="x1" values="-100%;0%;-100%" dur="4.2s" repeatCount="indefinite" />
                    <animate attributeName="x2" values="100%;200%;100%" dur="4.2s" repeatCount="indefinite" />
                  </linearGradient>
                ) : (
                  <linearGradient id="ccDashGrad" x1="-100%" y1="0%" x2="100%" y2="0%">
                    <stop offset="0%" stopColor="#38bdf8" />
                    <stop offset="25%" stopColor="#6366f1" />
                    <stop offset="50%" stopColor="#a855f7" />
                    <stop offset="75%" stopColor="#6366f1" />
                    <stop offset="100%" stopColor="#38bdf8" />
                    <animate attributeName="x1" values="-100%;0%;-100%" dur="4s" repeatCount="indefinite" />
                    <animate attributeName="x2" values="100%;200%;100%" dur="4s" repeatCount="indefinite" />
                  </linearGradient>
                )}
              </defs>
              <rect
                x="0.5"
                y="0.5"
                width="calc(100% - 1px)"
                height="calc(100% - 1px)"
                rx="10"
                ry="10"
                fill="none"
                stroke="url(#ccDashGrad)"
                strokeWidth="1"
                strokeDasharray={`${stagedDash.dash.toFixed(3)} ${stagedDash.gap.toFixed(3)}`}
                style={
                  {
                    "--dash-step": `-${stagedDash.step.toFixed(3)}px`,
                  } as React.CSSProperties
                }
                className="flowing-dash-rect"
              />
            </svg>
            <div className="staged-files-header">
              <span className="staged-files-title">
                <FileUp size={14} className="accent-icon" />{" "}
                {(() => {
                  const topCount = pendingSharedQueue.length;
                  const totalFiles = stagedSummary?.total_files ?? topCount;
                  const totalBytes = stagedSummary?.total_bytes ?? 0;
                  const sizeSuffix = stagedSummary
                    ? lang === "zh"
                      ? `，共 ${formatBytes(totalBytes)}`
                      : `, ${formatBytes(totalBytes)}`
                    : "";
                  if (lang === "zh") {
                    return totalFiles > topCount
                      ? `待推送文件缓存 (${topCount} 项 · 含 ${totalFiles} 个文件${sizeSuffix})`
                      : `待推送文件缓存 (${topCount} 项${sizeSuffix})`;
                  }
                  return totalFiles > topCount
                    ? `Staged (${topCount} item(s) · ${totalFiles} files${sizeSuffix})`
                    : `Staged (${topCount} item(s)${sizeSuffix})`;
                })()}
              </span>
            </div>
            <div className="file-chips-wrap">
              {pendingSharedQueue.map((fp, idx) => {
                const info = stagedSummary?.items.find((it) => it.path === fp);
                const isDir = info?.is_dir ?? false;
                const chipMeta = info
                  ? isDir
                    ? lang === "zh"
                      ? `${info.file_count} 文件 · ${formatBytes(info.total_bytes)}`
                      : `${info.file_count} files · ${formatBytes(info.total_bytes)}`
                    : formatBytes(info.total_bytes)
                  : "";
                return (
                  <span key={`${fp}-${idx}`} className="file-chip-item" title={fp}>
                    {isDir ? (
                      <Folder size={12} className="accent-icon" />
                    ) : (
                      <FileText size={12} />
                    )}{" "}
                    {info?.name || baseName(fp)}
                    {chipMeta && (
                      <span className="staged-chip-meta">({chipMeta})</span>
                    )}
                    <span
                      className="dir-tag-del"
                      style={{ marginLeft: 4 }}
                      onClick={() => {
                        cleanupStagedFiles([fp]).catch(() => {});
                        setPendingSharedQueue((prev) =>
                          prev.filter((_, i) => i !== idx)
                        );
                      }}
                    >
                      ×
                    </span>
                  </span>
                );
              })}
            </div>
            <div className="staged-files-actions">
              <button
                className="btn btn-sm btn-primary btn-pill"
                disabled={expandingStaged}
                onClick={async () => {
                  const rawEntries = [...pendingSharedQueue];
                  setExpandingStaged(true);
                  try {
                    const pairs = await expandPathsWithRel(rawEntries);
                    const expandedFiles = pairs.map(([abs, rel]) => {
                      if (rel) relPathMapRef.current.set(abs, rel);
                      return abs;
                    });
                    if (expandedFiles.length === 0) {
                      onToast(
                        lang === "zh"
                          ? "所选项目中没有可传送的文件"
                          : "No transferable files found in selection",
                        "info"
                      );
                      return;
                    }
                    const accepted = executeSendFilePaths(expandedFiles);
                    if (accepted) {
                      setPendingSharedQueue([]);
                    }
                  } finally {
                    setExpandingStaged(false);
                  }
                }}
              >
                <Send size={14} />{" "}
                {expandingStaged
                  ? lang === "zh"
                    ? "扫描目录中..."
                    : "Scanning..."
                  : fileTransferBusy
                  ? lang === "zh"
                    ? "加入传输队列"
                    : "Add to Queue"
                  : lang === "zh"
                  ? "推送文件"
                  : "Push Files"}
              </button>
              <button
                className="btn btn-sm btn-outline btn-pill"
                onClick={() => {
                  const toClean = [...pendingSharedQueue];
                  setPendingSharedQueue([]);
                  cleanupStagedFiles(toClean).catch(() => {});
                }}
              >
                <Trash2 size={14} /> {lang === "zh" ? "移除文件" : "Remove Files"}
              </button>
            </div>
          </div>
        )}

        {/* Staged Image Bar (from Capture / Whiteboard handoff) */}
        {stagedImage && (
          <div className="staged-image-bar">
            <img src={stagedImage} alt="Staged screenshot" />
            <div className="staged-image-info">
              <strong>{t.sync.stagedTitle}</strong>
              <span>{t.sync.stagedSub}</span>
            </div>
            <div className="staged-image-actions">
              <button
                className="btn btn-sm btn-primary"
                disabled={sending}
                onClick={() => executeSendImage(stagedImage)}
              >
                <Send size={13} /> {t.sync.sendNow}
              </button>
              <button
                className="btn btn-sm btn-ghost"
                onClick={() => onSetStagedImage(null)}
              >
                {t.sync.remove}
              </button>
            </div>
          </div>
        )}

        {/* 3. Resizable Text Composer: Flowing border & blue button when non-empty, disabled gray when empty! (Item #16) */}
        <div className="text-composer-stack">
          <div
            className={`beam-textarea-wrap ${
              stagedText.trim() ? "flowing-active-border" : ""
            }`}
          >
            <textarea
              rows={3}
              className="resizable-beam-textarea"
              title={t.sync.textPlaceholder}
              placeholder={
                uiMode === "compact"
                  ? ""
                  : lang === "zh"
                  ? "暂无文字"
                  : "No text yet"
              }
              value={stagedText}
              onChange={(e) => onSetStagedText(e.target.value)}
            />
          </div>
          <button
            className={`btn btn-block sync-wide-std-btn ${
              stagedText.trim() ? "btn-primary" : "btn-disabled-gray"
            }`}
            title={t.sync.sendTextSub}
            disabled={sending || !stagedText.trim()}
            onClick={() => executeSendText(stagedText)}
          >
            <Send size={15} /> {t.sync.sendTextBtn}
          </button>
        </div>

        {/* 4. Transfer History with Icon, Detailed Hover Tooltips, Native Pointer Drag-Out & Full History File Viewer (Items #5 & #6) */}
        <div className="transfer-history-section">
          <div className="history-header-row">
            <h4 className="history-title-with-icon" title={t.sync.historyHint}>
              <History size={15} className="accent-icon" /> {t.sync.historyTitle} (
              {Math.min(history.length, effectiveMaxHistory)})
            </h4>
            {history.length > 0 && (
              <span className="meta-tag history-hint-tag">{t.sync.historyHint}</span>
            )}
          </div>

          <div className="transfer-list">
            {history.length === 0 ? (
              <p className="muted-text empty-hist" title={t.sync.emptyHistory}>
                {lang === "zh" ? "暂无收发记录" : "No transfer records"}
              </p>
            ) : (
              history.slice(0, effectiveMaxHistory).map((item) => {
                const allPaths =
                  item.file_paths && item.file_paths.length > 0
                    ? item.file_paths
                    : item.file_path
                    ? [item.file_path]
                    : [];
                const isMulti = allPaths.length > 1;

                const canDragImage =
                  item.kind === "image" && Boolean(item.image_base64) && !platform.is_mobile;
                const canDragFiles =
                  item.kind === "file" && allPaths.length > 0 && !platform.is_mobile;

                // v0.36.0 Item #5: Detailed hover balloon tooltip for every Transfer History row
                const dirTipLabel =
                  item.direction === "incoming"
                    ? lang === "zh"
                      ? "接收来自"
                      : "Received from"
                    : item.direction === "pc_shared"
                    ? lang === "zh"
                      ? "扫码共享"
                      : "QR Shared"
                    : lang === "zh"
                    ? "发送至"
                    : "Sent to";
                const kindTipLabel =
                  item.kind === "file"
                    ? lang === "zh"
                      ? `文件 (${allPaths.length || 1} 项)`
                      : `File (${allPaths.length || 1})`
                    : item.kind === "image"
                    ? lang === "zh"
                      ? "图像"
                      : "Image"
                    : lang === "zh"
                    ? "文本"
                    : "Text";
                const detailLines = [
                  `${dirTipLabel}: ${item.peer_name}`,
                  `${lang === "zh" ? "时间" : "Time"}: ${item.timestamp}`,
                  `${lang === "zh" ? "类型 / 大小" : "Type / Size"}: ${kindTipLabel} · ${formatBytes(
                    item.size_bytes
                  )}`,
                ];
                if (item.kind === "file" && allPaths.length > 0) {
                  const shown = allPaths.slice(0, 8);
                  detailLines.push(
                    `${lang === "zh" ? "路径" : "Path(s)"}:\n${shown.join("\n")}${
                      allPaths.length > 8
                        ? `\n... (+${allPaths.length - 8})`
                        : ""
                    }`
                  );
                } else if (item.text_content) {
                  const preview =
                    item.text_content.length > 260
                      ? `${item.text_content.slice(0, 260)}...`
                      : item.text_content;
                  detailLines.push(
                    `${lang === "zh" ? "内容" : "Content"}: ${preview}`
                  );
                }
                const rowTooltip = detailLines.join("\n");

                return (
                  <div
                    key={item.id}
                    title={rowTooltip}
                    className={`transfer-row ${canDragFiles ? "native-draggable-row" : ""}`}
                    draggable={canDragImage}
                    onPointerDown={(e) => {
                      if (!canDragFiles || e.button !== 0) return;
                      if ((e.target as HTMLElement).closest("button")) return;
                      nativeDragStartRef.current = {
                        x: e.clientX,
                        y: e.clientY,
                        paths: allPaths,
                      };
                    }}
                    onPointerMove={(e) => {
                      const st = nativeDragStartRef.current;
                      if (!st) return;
                      if ((e.buttons & 1) === 0) {
                        nativeDragStartRef.current = null;
                        return;
                      }
                      if (Math.hypot(e.clientX - st.x, e.clientY - st.y) >= 6) {
                        const pathsToDrag = st.paths;
                        nativeDragStartRef.current = null;
                        startNativeFileDrag(pathsToDrag).catch((err) => {
                          onToast(String(err), "error");
                        });
                      }
                    }}
                    onPointerUp={() => {
                      nativeDragStartRef.current = null;
                    }}
                    onPointerCancel={() => {
                      nativeDragStartRef.current = null;
                    }}
                    onDragStart={(e) => {
                      if (canDragImage && item.image_base64) {
                        const fname = `CineeCatch_${item.timestamp.replace(/:/g, "")}.png`;
                        e.dataTransfer.setData(
                          "DownloadURL",
                          `image/png:${fname}:${item.image_base64}`
                        );
                        e.dataTransfer.effectAllowed = "copy";
                      }
                    }}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      e.stopPropagation();
                      openHistMenuAt(e.clientX, e.clientY, item.id);
                    }}
                    onTouchStart={(e) => handleTouchStartHist(e, item.id)}
                    onTouchEnd={clearLongPress}
                    onTouchMove={clearLongPress}
                    onTouchCancel={clearLongPress}
                  >
                    <div
                      className={`dir-badge ${
                        item.direction === "incoming" ? "incoming" : "outgoing"
                      }`}
                    >
                      {item.direction === "incoming" ? (
                        <ArrowDownLeft size={14} />
                      ) : (
                        <ArrowUpRight size={14} />
                      )}
                    </div>
                    <div className="transfer-body">
                      <div className="transfer-head">
                        <strong>
                          {(() => {
                            const localizedPeer =
                              lang === "en"
                                ? item.peer_name
                                    .replace(/\(跨网\)/g, "(Cloud)")
                                    .replace(/跨网设备/g, "Cloud Peer")
                                : item.peer_name;
                            return item.direction === "incoming"
                              ? `${t.sync.from} ${localizedPeer}`
                              : item.direction === "pc_shared"
                              ? t.sync.sharedQr
                              : `${t.sync.to} ${localizedPeer}`;
                          })()}
                        </strong>
                        <span className="meta-tag">
                          {item.timestamp} · {formatBytes(item.size_bytes)}
                        </span>
                      </div>

                      {(item.kind === "text" || item.kind === "html") && (
                        <p className="transfer-snippet">{item.text_content}</p>
                      )}

                      {item.kind === "image" && item.image_base64 && (
                        <img
                          src={item.image_base64}
                          alt="Transferred"
                          className="transfer-img-thumb"
                        />
                      )}

                      {item.kind === "file" && (
                        <p className="transfer-filepath">
                          📄 {item.summary}
                          {!isMulti && allPaths[0] && <code>{allPaths[0]}</code>}
                          {isMulti && (
                            <span className="batch-count-pill">
                              {allPaths.length} files
                            </span>
                          )}
                        </p>
                      )}
                    </div>

                    <div className="transfer-actions">
                      {(item.kind === "text" || item.kind === "html") &&
                        item.text_content && (
                          <button
                            className="btn btn-sm btn-outline btn-pill"
                            onClick={async () => {
                              await copyTextToClipboard(item.text_content!);
                              onToast(
                                lang === "zh"
                                  ? "已复制到剪贴板"
                                  : "Copied to clipboard",
                                "success"
                              );
                            }}
                          >
                            <ClipboardCheck size={14} /> {t.sync.copy}
                          </button>
                        )}

                      {item.kind === "image" && item.image_base64 && (
                        <>
                          <button
                            className="btn btn-sm btn-outline btn-pill"
                            title={t.sync.copy}
                            onClick={async () => {
                              await copyImageToClipboard(item.image_base64!);
                              onToast(
                                lang === "zh"
                                  ? "图像已写入剪贴板"
                                  : "Image copied",
                                "success"
                              );
                            }}
                          >
                            <ClipboardCheck size={14} />
                          </button>
                          <button
                            className="btn btn-sm btn-outline btn-pill"
                            title={t.capture.toBoard}
                            onClick={() =>
                              onOpenImageInWhiteboard(item.image_base64!)
                            }
                          >
                            <Palette size={14} />
                          </button>
                          <button
                            className="btn btn-sm btn-outline btn-pill"
                            title={t.capture.toOcr}
                            onClick={() =>
                              onOpenImageInOcr(item.image_base64!)
                            }
                          >
                            <ScanText size={14} />
                          </button>
                          <button
                            className="btn btn-sm btn-outline btn-pill"
                            title={t.capture.saveFile}
                            onClick={() =>
                              saveImageWithDialog(item.image_base64!)
                            }
                          >
                            <Download size={14} />
                          </button>
                        </>
                      )}

                      {item.kind === "file" && allPaths.length > 0 && (
                        <>
                          <button
                            className="btn btn-sm btn-outline btn-pill"
                            onClick={(e) => {
                              if (isMulti) {
                                openBatchMenuAt(e, "open", allPaths);
                              } else {
                                openReceivedFile(allPaths[0]).catch((err) =>
                                  onToast(String(err), "error")
                                );
                              }
                            }}
                          >
                            <ExternalLink size={13} /> {t.sync.openFile}
                          </button>
                          <button
                            className="btn btn-sm btn-outline btn-pill"
                            onClick={(e) => {
                              const topFolders = extractTopLevelFolderItems(allPaths);
                              if (topFolders.length > 1) {
                                openBatchMenuAt(
                                  e,
                                  "folder",
                                  topFolders.map((it) => it.openPath)
                                );
                              } else if (topFolders.length === 1) {
                                openFileFolder(topFolders[0].openPath).catch((err) =>
                                  onToast(String(err), "error")
                                );
                              }
                            }}
                          >
                            <FolderOpen size={14} /> {t.sync.openFolder}
                          </button>
                          {item.direction === "outgoing" && (
                            <button
                              className="btn btn-sm btn-outline btn-pill"
                              title={t.sync.resendBtn}
                              onClick={() => executeSendFilePaths(allPaths)}
                            >
                              <RotateCcw size={13} /> {t.sync.resendBtn}
                            </button>
                          )}
                        </>
                      )}
                    </div>
                  </div>
                );
              })
            )}
          </div>

          {/* v0.36.0 Item #6: Full-width bottom button to view & export full persisted Transfer History file */}
          <button
            type="button"
            className="history-more-file-btn"
            onClick={async () => {
              try {
                const { filePath, records } = await p2pGetFullHistory();
                setFullHistoryPath(filePath);
                setFullHistoryList(records);
                setShowFullHistoryModal(true);
              } catch (err) {
                onToast(String(err), "error");
              }
            }}
          >
            <ScrollText size={14} />
            <span>
              {lang === "zh"
                ? "更多记录请查看历史收发记录文件"
                : "View full transfer history file"}
            </span>
          </button>
        </div>
      </section>

      {/* Target Directory Tag Context Menu (Item #9: Copy & Delete) */}
      {dirTagCtxMenu && (
        <div
          className="floating-context-menu"
          style={{ left: dirTagCtxMenu.x, top: dirTagCtxMenu.y }}
          onClick={(e) => e.stopPropagation()}
        >
          <button
            className="ctx-menu-item"
            onClick={() => {
              const target = dirTagCtxMenu.dir;
              setDirTagCtxMenu(null);
              copyTextToClipboard(target)
                .then(() =>
                  onToast(
                    lang === "zh"
                      ? `已复制目录路径：${target}`
                      : `Copied path: ${target}`,
                    "success"
                  )
                )
                .catch((err) => onToast(String(err), "error"));
            }}
          >
            <Copy size={14} /> {lang === "zh" ? "复制" : "Copy"}
          </button>
          <button
            className="ctx-menu-item danger"
            onClick={(e) => {
              const target = dirTagCtxMenu.dir;
              setDirTagCtxMenu(null);
              handleRemoveTargetDirTag(target, e);
            }}
          >
            <Trash2 size={14} /> {lang === "zh" ? "删除" : "Delete"}
          </button>
        </div>
      )}

      {/* Live Shared Clipboard Right-Click Context Menu (Item #6) */}
      {liveClipCtxMenu && liveClip.kind !== "empty" && (
        <div
          className="floating-context-menu"
          style={{ left: liveClipCtxMenu.x, top: liveClipCtxMenu.y }}
          onClick={(e) => e.stopPropagation()}
        >
          {liveClip.kind === "image" && liveClip.image_base64 && (
            <>
              <button
                className="ctx-menu-item"
                onClick={async () => {
                  setLiveClipCtxMenu(null);
                  await copyImageToClipboard(liveClip.image_base64!).catch((e) =>
                    onToast(String(e), "error")
                  );
                  onToast(
                    lang === "zh" ? "图像已复制到剪贴板" : "Image copied",
                    "success"
                  );
                }}
              >
                <ClipboardCheck size={14} /> {t.capture.copyMem}
              </button>
              <button
                className="ctx-menu-item"
                onClick={() => {
                  setLiveClipCtxMenu(null);
                  saveImageWithDialog(liveClip.image_base64!).catch((e) =>
                    onToast(String(e), "error")
                  );
                }}
              >
                <Download size={14} /> {t.capture.saveFile}
              </button>
              <button
                className="ctx-menu-item"
                onClick={() => {
                  setLiveClipCtxMenu(null);
                  onOpenImageInWhiteboard(liveClip.image_base64!);
                }}
              >
                <Palette size={14} /> {t.capture.toBoard}
              </button>
              <button
                className="ctx-menu-item"
                onClick={() => {
                  setLiveClipCtxMenu(null);
                  onOpenImageInOcr(liveClip.image_base64!);
                }}
              >
                <ScanText size={14} /> {t.capture.toOcr}
              </button>
              <button
                className="ctx-menu-item"
                onClick={() => {
                  setLiveClipCtxMenu(null);
                  executeSendImage(liveClip.image_base64!);
                }}
              >
                <Send size={14} /> {t.capture.toSync}
              </button>
            </>
          )}

          {(liveClip.kind === "text" || liveClip.kind === "html") &&
            (liveClip.text_preview || liveClip.summary) && (
              <>
                <button
                  className="ctx-menu-item"
                  onClick={async () => {
                    setLiveClipCtxMenu(null);
                    await copyTextToClipboard(
                      liveClip.text_preview || liveClip.summary
                    );
                    onToast(
                      lang === "zh" ? "文本已复制到剪贴板" : "Text copied",
                      "success"
                    );
                  }}
                >
                  <ClipboardCheck size={14} /> {t.sync.copy}
                </button>
                <button
                  className="ctx-menu-item"
                  onClick={() => {
                    setLiveClipCtxMenu(null);
                    executeSendText(liveClip.text_preview || liveClip.summary);
                  }}
                >
                  <Send size={14} /> {t.capture.toSync}
                </button>
              </>
            )}

          {liveClip.kind === "files" && liveClip.file_paths.length > 0 && (
            <>
              <button
                className="ctx-menu-item"
                onClick={async () => {
                  setLiveClipCtxMenu(null);
                  await copyFilesToClipboard(liveClip.file_paths).catch((e) =>
                    onToast(String(e), "error")
                  );
                  onToast(
                    lang === "zh" ? "文件已写入剪贴板" : "Files copied",
                    "success"
                  );
                }}
              >
                <ClipboardCheck size={14} />{" "}
                {lang === "zh" ? "复制剪贴板" : "Copy to Clipboard"}
              </button>
              {!platform.is_mobile && (
                <button
                  className="ctx-menu-item"
                  onClick={async () => {
                    setLiveClipCtxMenu(null);
                    const dir = await pickDirectoryDialog(activeTargetDir || undefined);
                    if (!dir) return;
                    try {
                      const cnt = await copyFilesToDirectory(
                        liveClip.file_paths,
                        dir
                      );
                      onToast(
                        lang === "zh"
                          ? `已保存 ${cnt} 个文件至：${dir}`
                          : `Saved ${cnt} file(s) to: ${dir}`,
                        "success"
                      );
                    } catch (err) {
                      onToast(String(err), "error");
                    }
                  }}
                >
                  <FolderPlus size={14} />{" "}
                  {lang === "zh" ? "保存到指定位置" : "Save to Folder"}
                </button>
              )}
              <button
                className="ctx-menu-item"
                onClick={() => {
                  setLiveClipCtxMenu(null);
                  executeSendFilePaths(liveClip.file_paths);
                }}
              >
                <Send size={14} /> {t.capture.toSync}
              </button>
            </>
          )}

          <div className="ctx-menu-divider" />
          <button
            className="ctx-menu-item danger"
            onClick={async () => {
              setLiveClipCtxMenu(null);
              const empty = await p2pClearClipboard();
              setLiveClip(empty);
              onToast(
                lang === "zh" ? "已清空剪贴板" : "Clipboard cleared",
                "info"
              );
            }}
          >
            <Trash2 size={14} /> {lang === "zh" ? "清空剪贴板" : "Clear Clipboard"}
          </button>
          <button
            className="ctx-menu-item"
            onClick={() => {
              setLiveClipCtxMenu(null);
              window.location.reload();
            }}
          >
            <RefreshCw size={14} /> {lang === "zh" ? "刷新" : "Reload"}
          </button>
        </div>
      )}

      {/* History Right-Click / Long-Press Context Menu (Item #6: Full Actions + Copy to Folder + Forward!) */}
      {histCtxMenu && (() => {
        const rec = history.find((h) => h.id === histCtxMenu.targetId);
        const recPaths = rec
          ? rec.file_paths && rec.file_paths.length > 0
            ? rec.file_paths
            : rec.file_path
            ? [rec.file_path]
            : []
          : [];
        return (
          <div
            ref={histMenuRef}
            className="floating-context-menu"
            style={{
              left: histCtxMenu.x,
              top: histCtxMenu.y,
            }}
            onClick={(e) => e.stopPropagation()}
          >
            {rec && (
              <>
                <button
                  className="ctx-menu-item"
                  onClick={async () => {
                    setHistCtxMenu(null);
                    try {
                      if (rec.kind === "image" && rec.image_base64) {
                        await copyImageToClipboard(rec.image_base64);
                      } else if (rec.kind === "file" && recPaths.length > 0) {
                        await copyFilesToClipboard(recPaths);
                      } else if (rec.text_content) {
                        await copyTextToClipboard(rec.text_content);
                      }
                      onToast(
                        lang === "zh" ? "已复制到系统剪贴板" : "Copied to clipboard",
                        "success"
                      );
                    } catch (err) {
                      onToast(String(err), "error");
                    }
                  }}
                >
                  <ClipboardCheck size={14} />{" "}
                  {lang === "zh" ? "复制剪贴板" : "Copy to Clipboard"}
                </button>

                {/* v0.45.0 Item #9: Split into "Send to Other Devices" (stage into cache) & "Send to Current Devices" (immediate) */}
                <button
                  className="ctx-menu-item"
                  onClick={() => {
                    setHistCtxMenu(null);
                    if (rec.kind === "file" && recPaths.length > 0) {
                      stageFilesIntoCache(recPaths);
                      onToast(
                        lang === "zh"
                          ? "已放入待推送文件缓存区，请勾选目标设备后点击推送"
                          : "Staged in Pending Queue — select target device(s) and click Send",
                        "info"
                      );
                    } else if (rec.kind === "image" && rec.image_base64) {
                      onSetStagedImage(rec.image_base64);
                      onToast(
                        lang === "zh"
                          ? "图像已载入待发送区，请选择目标设备后发送"
                          : "Image staged — select target device(s) to send",
                        "info"
                      );
                    } else if (rec.text_content) {
                      onSetStagedText(rec.text_content);
                      onToast(
                        lang === "zh"
                          ? "文本已填入发送框，请选择目标设备后发送"
                          : "Text loaded into composer — select target device(s) to send",
                        "info"
                      );
                    }
                  }}
                >
                  <Send size={14} />{" "}
                  {lang === "zh" ? "传送到其它设备" : "Send to Other Devices"}
                </button>

                <button
                  className="ctx-menu-item"
                  onClick={async () => {
                    setHistCtxMenu(null);
                    if (rec.kind === "image" && rec.image_base64) {
                      await executeSendImage(rec.image_base64);
                    } else if (rec.kind === "file" && recPaths.length > 0) {
                      await executeSendFilePaths(recPaths);
                    } else if (rec.text_content) {
                      await executeSendText(rec.text_content);
                    }
                  }}
                >
                  <Zap size={14} />{" "}
                  {lang === "zh" ? "传送到当前设备" : "Send to Current Devices"}
                </button>

                {rec.kind === "image" && rec.image_base64 && (
                  <>
                    <button
                      className="ctx-menu-item"
                      onClick={() => {
                        setHistCtxMenu(null);
                        saveImageWithDialog(rec.image_base64!).catch((e) =>
                          onToast(String(e), "error")
                        );
                      }}
                    >
                      <Download size={14} /> {t.capture.saveFile}
                    </button>
                    {!IS_CINEEDROP && (
                      <>
                        <button
                          className="ctx-menu-item"
                          onClick={() => {
                            setHistCtxMenu(null);
                            onOpenImageInWhiteboard(rec.image_base64!);
                          }}
                        >
                          <Palette size={14} /> {t.capture.toBoard}
                        </button>
                        <button
                          className="ctx-menu-item"
                          onClick={() => {
                            setHistCtxMenu(null);
                            onOpenImageInOcr(rec.image_base64!);
                          }}
                        >
                          <ScanText size={14} /> {t.capture.toOcr}
                        </button>
                      </>
                    )}
                  </>
                )}

                {rec.kind === "file" && recPaths.length > 0 && (
                  <>
                    {!platform.is_mobile && (
                      <button
                        className="ctx-menu-item"
                        onClick={async () => {
                          setHistCtxMenu(null);
                          const dir = await pickDirectoryDialog(activeTargetDir || undefined);
                          if (!dir) return;
                          try {
                            const count = await copyFilesToDirectory(recPaths, dir);
                            onToast(
                              lang === "zh"
                                ? `已复制 ${count} 个文件至：${dir}`
                                : `Copied ${count} file(s) to: ${dir}`,
                              "success"
                            );
                          } catch (err) {
                            onToast(String(err), "error");
                          }
                        }}
                      >
                        <FolderPlus size={14} />{" "}
                        {lang === "zh" ? "保存到指定位置" : "Save to Folder"}
                      </button>
                    )}
                    <button
                      className="ctx-menu-item"
                      onClick={() => {
                        setHistCtxMenu(null);
                        if (recPaths.length === 1) {
                          openReceivedFile(recPaths[0]).catch((e) =>
                            onToast(String(e), "error")
                          );
                        } else {
                          openMultipleFiles(recPaths).catch((e) =>
                            onToast(String(e), "error")
                          );
                        }
                      }}
                    >
                      <ExternalLink size={14} /> {t.sync.openFile}
                    </button>
                    <button
                      className="ctx-menu-item"
                      onClick={() => {
                        setHistCtxMenu(null);
                        const topFolders = extractTopLevelFolderItems(recPaths);
                        if (topFolders.length === 1) {
                          openFileFolder(topFolders[0].openPath).catch((e) =>
                            onToast(String(e), "error")
                          );
                        } else if (topFolders.length > 1) {
                          openMultipleFolders(
                            topFolders.map((it) => it.openPath)
                          ).catch((e) => onToast(String(e), "error"));
                        }
                      }}
                    >
                      <FolderOpen size={14} /> {t.sync.openFolder}
                    </button>
                    <button
                      className="ctx-menu-item"
                      onClick={() => {
                        setHistCtxMenu(null);
                        executeSendFilePaths(recPaths);
                      }}
                    >
                      <RotateCcw size={14} /> {t.sync.resendBtn}
                    </button>
                  </>
                )}
                <div className="ctx-menu-divider" />
              </>
            )}
            <button
              className="ctx-menu-item"
              onClick={() => handleDeleteOneHistory(histCtxMenu.targetId)}
            >
              <Trash2 size={14} /> {t.common.ctxDeleteOne}
            </button>
            <button
              className="ctx-menu-item danger"
              onClick={handleClearAllHistory}
            >
              <Trash2 size={14} /> {t.common.ctxClearAll}
            </button>
          </div>
        );
      })()}

      {/* Transfer Progress Bar Right-Click Context Menu (Item #11) */}
      {progCtxMenu &&
        (() => {
          const ctxProg = activeTransfers[progCtxMenu.transferId];
          if (!ctxProg) return null;
          return (
            <div
              className="floating-context-menu"
              style={{ left: progCtxMenu.x, top: progCtxMenu.y }}
              onClick={(e) => e.stopPropagation()}
            >
              {ctxProg.status === "paused" ? (
                <button
                  className="ctx-menu-item"
                  onClick={() => {
                    const tid = ctxProg.transfer_id;
                    setProgCtxMenu(null);
                    handleResumeTransfer(tid);
                  }}
                >
                  <Play size={14} /> {t.sync.resumeBtn}
                </button>
              ) : (
                <button
                  className="ctx-menu-item"
                  onClick={() => {
                    const tid = ctxProg.transfer_id;
                    setProgCtxMenu(null);
                    handlePauseTransfer(tid);
                  }}
                >
                  <Pause size={14} /> {t.sync.pauseBtn}
                </button>
              )}
              {ctxProg.direction === "outgoing" && lastFileBatch && (
                <>
                  <button
                    className="ctx-menu-item"
                    onClick={() => {
                      const tid = ctxProg.transfer_id;
                      setProgCtxMenu(null);
                      handleRetryStalledTransfer(tid);
                    }}
                  >
                    <RotateCcw size={14} /> {t.sync.retryBtn}
                  </button>
                  <button
                    className="ctx-menu-item"
                    onClick={() => {
                      setProgCtxMenu(null);
                      executeSendFilePaths(
                        lastFileBatch.filePaths,
                        lastFileBatch.directTarget
                      );
                    }}
                  >
                    <Send size={14} /> {t.sync.resendBtn}
                  </button>
                </>
              )}
              <button
                className="ctx-menu-item danger"
                onClick={() => {
                  const tid = ctxProg.transfer_id;
                  setProgCtxMenu(null);
                  handleStopTransfer(tid);
                }}
              >
                <Square size={14} /> {t.sync.stopBtn}
              </button>
              {transferQueue.length > 0 && (
                <button
                  className="ctx-menu-item danger"
                  onClick={() => {
                    setProgCtxMenu(null);
                    handleClearTransferQueue();
                  }}
                >
                  <Trash2 size={14} />{" "}
                  {lang === "zh" ? "清空排队队列" : "Clear Queue"}
                </button>
              )}
              <div className="ctx-menu-divider" />
              <button
                className="ctx-menu-item"
                onClick={() => {
                  setProgCtxMenu(null);
                  handleFullRefreshReconnect();
                }}
              >
                <RefreshCw size={14} />{" "}
                {lang === "zh" ? "刷新重连" : "Refresh & Reconnect"}
              </button>
            </div>
          );
        })()}

      {/* Queued Transfer Task Right-Click Context Menu (v0.32.0 Item #4) */}
      {queueCtxMenu &&
        (() => {
          const idx = transferQueue.findIndex((j) => j.id === queueCtxMenu.jobId);
          if (idx === -1) return null;
          const total = transferQueue.length;
          return (
            <div
              className="floating-context-menu"
              style={{ left: queueCtxMenu.x, top: queueCtxMenu.y }}
              onClick={(e) => e.stopPropagation()}
            >
              <button
                className="ctx-menu-item accent-item"
                onClick={() => {
                  const jid = queueCtxMenu.jobId;
                  setQueueCtxMenu(null);
                  void handlePreemptWithQueuedJob(jid);
                }}
              >
                <Zap size={14} />{" "}
                {lang === "zh"
                  ? "立即优先传输（置顶并暂停当前）"
                  : "Start Now (Preempt Current)"}
              </button>
              {idx > 0 && (
                <>
                  <button
                    className="ctx-menu-item"
                    onClick={() => {
                      const jid = queueCtxMenu.jobId;
                      setQueueCtxMenu(null);
                      handleMoveQueuedJob(jid, 0);
                    }}
                  >
                    <ArrowUpToLine size={14} />{" "}
                    {lang === "zh" ? "提到最前（队列首位）" : "Move to Front"}
                  </button>
                  <button
                    className="ctx-menu-item"
                    onClick={() => {
                      const jid = queueCtxMenu.jobId;
                      setQueueCtxMenu(null);
                      handleMoveQueuedJob(jid, idx - 1);
                    }}
                  >
                    <ArrowUp size={14} />{" "}
                    {lang === "zh" ? "提前一位" : "Move Up"}
                  </button>
                </>
              )}
              {idx < total - 1 && (
                <>
                  <button
                    className="ctx-menu-item"
                    onClick={() => {
                      const jid = queueCtxMenu.jobId;
                      setQueueCtxMenu(null);
                      handleMoveQueuedJob(jid, idx + 1);
                    }}
                  >
                    <ArrowDown size={14} />{" "}
                    {lang === "zh" ? "推后一位" : "Move Down"}
                  </button>
                  <button
                    className="ctx-menu-item"
                    onClick={() => {
                      const jid = queueCtxMenu.jobId;
                      setQueueCtxMenu(null);
                      handleMoveQueuedJob(jid, total - 1);
                    }}
                  >
                    <ArrowDownToLine size={14} />{" "}
                    {lang === "zh" ? "推到最后" : "Move to Back"}
                  </button>
                </>
              )}
              <div className="ctx-menu-divider" />
              <button
                className="ctx-menu-item danger"
                onClick={() => {
                  const jid = queueCtxMenu.jobId;
                  setQueueCtxMenu(null);
                  handleRemoveQueuedJob(jid);
                }}
              >
                <X size={14} />{" "}
                {lang === "zh" ? "取消此排队任务" : "Cancel Queued Task"}
              </button>
              {total > 1 && (
                <button
                  className="ctx-menu-item danger"
                  onClick={() => {
                    setQueueCtxMenu(null);
                    handleClearTransferQueue();
                  }}
                >
                  <Trash2 size={14} />{" "}
                  {lang === "zh" ? "清空全部排队队列" : "Clear All Queued"}
                </button>
              )}
            </div>
          );
        })()}

      {/* Offline Peer Right-Click Context Menu */}
      {peerCtxMenu && (
        <div
          className="floating-context-menu"
          style={{ left: peerCtxMenu.x, top: peerCtxMenu.y }}
          onClick={(e) => e.stopPropagation()}
        >
          <button
            className="ctx-menu-item danger"
            onClick={async () => {
              const target = peerCtxMenu;
              setPeerCtxMenu(null);
              const nextStatus = await cloudRemoveKnownPeer(target.deviceId);
              if (nextStatus) setCloudStatus(nextStatus);
              onToast(
                lang === "zh"
                  ? `已移除离线设备「${target.deviceName}」`
                  : `Removed offline device "${target.deviceName}"`,
                "info"
              );
            }}
          >
            <Trash2 size={14} />{" "}
            {lang === "zh" ? "移除离线设备" : "Remove Offline Device"}
          </button>
        </div>
      )}

      {/* Batch Multi-File Open / Open Folder Popup Menu (Item #3 & #4) */}
      {batchMenu && (
        <div
          className="floating-context-menu batch-files-menu"
          style={{ left: batchMenu.x, top: batchMenu.y }}
          onClick={(e) => e.stopPropagation()}
        >
          <button
            className="ctx-menu-item accent-item"
            onClick={() => {
              const fn =
                batchMenu.mode === "open"
                  ? openMultipleFiles
                  : openMultipleFolders;
              fn(batchMenu.paths).catch((err) => onToast(String(err), "error"));
              setBatchMenu(null);
            }}
          >
            {batchMenu.mode === "open" ? (
              <>
                <ExternalLink size={14} /> {t.sync.openAllFiles} (
                {batchMenu.paths.length})
              </>
            ) : (
              <>
                <FolderOpen size={14} /> {t.sync.openAllFolders}
              </>
            )}
          </button>
          <div className="ctx-menu-divider" />
          <div className="batch-menu-scroll">
            {batchMenu.paths.map((fp, idx) => (
              <button
                key={`${fp}-${idx}`}
                className="ctx-menu-item"
                title={fp}
                onClick={() => {
                  const fn =
                    batchMenu.mode === "open"
                      ? openReceivedFile
                      : openFileFolder;
                  fn(fp).catch((err) => onToast(String(err), "error"));
                  setBatchMenu(null);
                }}
              >
                {batchMenu.mode === "open" ? (
                  <FileText size={13} />
                ) : (
                  <FolderOpen size={13} />
                )}
                <span className="ctx-filename-truncate">{baseName(fp)}</span>
              </button>
            ))}
          </div>
        </div>
      )}
      {/* Full Transfer History Modal — Portaled to document.body to prevent iOS WKWebView overflow clipping (v0.39.0 Item #7) */}
      {showFullHistoryModal &&
        createPortal(
          <div
            className="modal-backdrop"
            onClick={() => setShowFullHistoryModal(false)}
          >
            <div
              className="glass-card full-history-modal-card"
              onClick={(e) => e.stopPropagation()}
            >
              <div className="card-header-bar settings-modal-header">
                <h3>
                  <ScrollText size={18} className="accent-icon" />{" "}
                  {lang === "zh"
                    ? `历史收发记录 (${fullHistoryList.length} 条)`
                    : `Transfer History File (${fullHistoryList.length})`}
                </h3>
                <div className="logs-header-actions">
                  <div className="btn-group-equal-2">
                    <button
                      className="btn btn-sm btn-outline"
                      onClick={async () => {
                        const { filePath, records } = await p2pGetFullHistory();
                        setFullHistoryPath(filePath);
                        setFullHistoryList(records);
                      }}
                    >
                      <RefreshCw size={13} />{" "}
                      {lang === "zh" ? "刷新" : "Refresh"}
                    </button>
                    <button
                      className="btn btn-sm btn-outline"
                      onClick={async () => {
                        try {
                          const txt = await p2pExportHistoryText();
                          const saved = await saveHistoryWithDialog(txt);
                          if (saved) {
                            onToast(
                              lang === "zh"
                                ? `历史收发记录已导出至：${saved}`
                                : `History exported to: ${saved}`,
                              "success"
                            );
                          }
                        } catch (err) {
                          onToast(String(err), "error");
                        }
                      }}
                    >
                      <Download size={13} />{" "}
                      {lang === "zh" ? "导出另存" : "Export"}
                    </button>
                  </div>
                  <button
                    className="btn btn-sm btn-ghost modal-close-x-btn"
                    onClick={() => setShowFullHistoryModal(false)}
                  >
                    <X size={16} />
                  </button>
                </div>
              </div>
              {fullHistoryPath && (
                <div className="full-history-path-bar">
                  {lang === "zh" ? "本地文件：" : "File: "}
                  <code>{fullHistoryPath}</code>
                </div>
              )}
              <div className="full-history-list-body">
              {fullHistoryList.length === 0 ? (
                <p className="muted-text" style={{ padding: 16 }}>
                  {lang === "zh"
                    ? "暂无历史收发记录"
                    : "No persisted transfer history yet"}
                </p>
              ) : (
                fullHistoryList.map((item) => {
                  const allPaths =
                    item.file_paths && item.file_paths.length > 0
                      ? item.file_paths
                      : item.file_path
                      ? [item.file_path]
                      : [];
                  const isMulti = allPaths.length > 1;
                  const canDragImage =
                    item.kind === "image" &&
                    Boolean(item.image_base64) &&
                    !platform.is_mobile;
                  const canDragFiles =
                    item.kind === "file" &&
                    allPaths.length > 0 &&
                    !platform.is_mobile;
                  const dirTipLabel =
                    item.direction === "incoming"
                      ? lang === "zh"
                        ? "接收来自"
                        : "Received from"
                      : item.direction === "pc_shared"
                      ? lang === "zh"
                        ? "扫码共享"
                        : "QR Shared"
                      : lang === "zh"
                      ? "发送至"
                      : "Sent to";
                  const kindTipLabel =
                    item.kind === "file"
                      ? lang === "zh"
                        ? `文件 (${allPaths.length || 1} 项)`
                        : `File (${allPaths.length || 1})`
                      : item.kind === "image"
                      ? lang === "zh"
                        ? "图像"
                        : "Image"
                      : lang === "zh"
                      ? "文本"
                      : "Text";
                  const detailLines = [
                    `${dirTipLabel}: ${item.peer_name}`,
                    `${lang === "zh" ? "时间" : "Time"}: ${item.timestamp}`,
                    `${lang === "zh" ? "类型 / 大小" : "Type / Size"}: ${kindTipLabel} · ${formatBytes(
                      item.size_bytes
                    )}`,
                  ];
                  if (item.kind === "file" && allPaths.length > 0) {
                    const shown = allPaths.slice(0, 8);
                    detailLines.push(
                      `${lang === "zh" ? "路径" : "Path(s)"}:\n${shown.join("\n")}${
                        allPaths.length > 8
                          ? `\n... (+${allPaths.length - 8})`
                          : ""
                      }`
                    );
                  } else if (item.text_content) {
                    const preview =
                      item.text_content.length > 260
                        ? `${item.text_content.slice(0, 260)}...`
                        : item.text_content;
                    detailLines.push(
                      `${lang === "zh" ? "内容" : "Content"}: ${preview}`
                    );
                  }
                  const rowTooltip = detailLines.join("\n");

                  return (
                    <div
                      key={item.id}
                      title={!platform.is_mobile ? rowTooltip : undefined}
                      className={`transfer-row ${
                        canDragFiles ? "native-draggable-row" : ""
                      }`}
                      draggable={canDragImage}
                      onPointerDown={(e) => {
                        if (!canDragFiles || e.button !== 0) return;
                        if ((e.target as HTMLElement).closest("button")) return;
                        nativeDragStartRef.current = {
                          x: e.clientX,
                          y: e.clientY,
                          paths: allPaths,
                        };
                      }}
                      onPointerMove={(e) => {
                        const st = nativeDragStartRef.current;
                        if (!st) return;
                        if ((e.buttons & 1) === 0) {
                          nativeDragStartRef.current = null;
                          return;
                        }
                        if (Math.hypot(e.clientX - st.x, e.clientY - st.y) >= 6) {
                          const pathsToDrag = st.paths;
                          nativeDragStartRef.current = null;
                          startNativeFileDrag(pathsToDrag).catch((err) => {
                            onToast(String(err), "error");
                          });
                        }
                      }}
                      onPointerUp={() => {
                        nativeDragStartRef.current = null;
                      }}
                      onPointerCancel={() => {
                        nativeDragStartRef.current = null;
                      }}
                      onDragStart={(e) => {
                        if (canDragImage && item.image_base64) {
                          const fname = `CineeCatch_${item.timestamp.replace(/:/g, "")}.png`;
                          e.dataTransfer.setData(
                            "DownloadURL",
                            `image/png:${fname}:${item.image_base64}`
                          );
                          e.dataTransfer.effectAllowed = "copy";
                        }
                      }}
                    >
                      <div
                        className={`dir-badge ${
                          item.direction === "incoming" ? "incoming" : "outgoing"
                        }`}
                      >
                        {item.direction === "incoming" ? (
                          <ArrowDownLeft size={14} />
                        ) : (
                          <ArrowUpRight size={14} />
                        )}
                      </div>
                      <div className="transfer-body">
                        <div className="transfer-head">
                          <strong>
                            {(() => {
                              const localizedPeer =
                                lang === "en"
                                  ? item.peer_name
                                      .replace(/\(跨网\)/g, "(Cloud)")
                                      .replace(/跨网设备/g, "Cloud Peer")
                                  : item.peer_name;
                              return item.direction === "incoming"
                                ? `${t.sync.from} ${localizedPeer}`
                                : item.direction === "pc_shared"
                                ? t.sync.sharedQr
                                : `${t.sync.to} ${localizedPeer}`;
                            })()}
                          </strong>
                          <span className="meta-tag">
                            {item.timestamp} · {formatBytes(item.size_bytes)}
                          </span>
                        </div>
                        {(item.kind === "text" || item.kind === "html") && (
                          <p className="transfer-snippet">{item.text_content}</p>
                        )}
                        {item.kind === "image" && item.image_base64 && (
                          <img
                            src={item.image_base64}
                            alt="Transferred"
                            className="transfer-img-thumb"
                          />
                        )}
                        {item.kind === "file" && (
                          <p className="transfer-filepath">
                            📄 {item.summary}
                            {!isMulti && allPaths[0] && <code>{allPaths[0]}</code>}
                            {isMulti && (
                              <span className="batch-count-pill">
                                {allPaths.length} files
                              </span>
                            )}
                          </p>
                        )}
                      </div>
                      <div className="transfer-actions">
                        {(item.kind === "text" || item.kind === "html") &&
                          item.text_content && (
                            <button
                              className="btn btn-sm btn-outline btn-pill"
                              onClick={async () => {
                                await copyTextToClipboard(item.text_content!);
                                onToast(
                                  lang === "zh"
                                    ? "已复制到剪贴板"
                                    : "Copied to clipboard",
                                  "success"
                                );
                              }}
                            >
                              <ClipboardCheck size={14} /> {t.sync.copy}
                            </button>
                          )}
                        {item.kind === "image" && item.image_base64 && (
                          <>
                            <button
                              className="btn btn-sm btn-outline btn-pill"
                              title={t.sync.copy}
                              onClick={async () => {
                                await copyImageToClipboard(item.image_base64!);
                                onToast(
                                  lang === "zh"
                                    ? "图像已写入剪贴板"
                                    : "Image copied",
                                  "success"
                                );
                              }}
                            >
                              <ClipboardCheck size={14} />
                            </button>
                            <button
                              className="btn btn-sm btn-outline btn-pill"
                              title={t.capture.saveFile}
                              onClick={() =>
                                saveImageWithDialog(item.image_base64!)
                              }
                            >
                              <Download size={14} />
                            </button>
                          </>
                        )}
                        {item.kind === "file" && allPaths.length > 0 && (
                          <>
                            <button
                              className="btn btn-sm btn-outline btn-pill"
                              onClick={(e) => {
                                if (isMulti) {
                                  openBatchMenuAt(e, "open", allPaths);
                                } else {
                                  openReceivedFile(allPaths[0]).catch((err) =>
                                    onToast(String(err), "error")
                                  );
                                }
                              }}
                            >
                              <ExternalLink size={13} /> {t.sync.openFile}
                            </button>
                            <button
                              className="btn btn-sm btn-outline btn-pill"
                              onClick={(e) => {
                                const topFolders =
                                  extractTopLevelFolderItems(allPaths);
                                if (topFolders.length > 1) {
                                  openBatchMenuAt(
                                    e,
                                    "folder",
                                    topFolders.map((it) => it.openPath)
                                  );
                                } else if (topFolders.length === 1) {
                                  openFileFolder(topFolders[0].openPath).catch(
                                    (err) => onToast(String(err), "error")
                                  );
                                }
                              }}
                            >
                              <FolderOpen size={14} /> {t.sync.openFolder}
                            </button>
                          </>
                        )}
                      </div>
                    </div>
                  );
                })
              )}
              </div>
            </div>
          </div>,
          document.body
        )}

      {/* Option B (v0.48.0 Item #1): System Native File / Folder 2-Item Quick Menu for Windows & Linux */}
      {filePickerMenu &&
        createPortal(
          <div
            className="floating-context-menu"
            style={{
              left: filePickerMenu.x,
              top: filePickerMenu.y,
              minWidth: 168,
            }}
            onClick={(e) => e.stopPropagation()}
          >
            <button
              className="ctx-menu-item"
              onClick={async () => {
                setFilePickerMenu(null);
                const files = await pickFilesForTransfer().catch(() => []);
                if (files.length > 0) {
                  await handleUnifiedSelectionConfirmed(files);
                }
              }}
            >
              <FileUp size={14} />{" "}
              {lang === "zh" ? "选择文件" : "Select Files"}
            </button>
            <button
              className="ctx-menu-item"
              onClick={async () => {
                setFilePickerMenu(null);
                const folders = await pickFoldersForTransfer().catch(() => []);
                if (folders.length > 0) {
                  await handleUnifiedSelectionConfirmed(folders);
                }
              }}
            >
              <FolderOpen size={14} />{" "}
              {lang === "zh" ? "选择文件夹" : "Select Folders"}
            </button>
          </div>,
          document.body
        )}

      {/* Unified File & Folder Browser Modal for Windows & Linux (v0.37.0 Item #5) */}
      <UnifiedFileBrowserModal
        open={showUnifiedBrowser}
        lang={lang}
        onClose={() => setShowUnifiedBrowser(false)}
        onConfirm={handleUnifiedSelectionConfirmed}
      />
    </div>
  );
};
