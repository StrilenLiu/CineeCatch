import React, { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import {
  Activity,
  AlertTriangle,
  ArrowDownWideNarrow,
  ArrowLeftRight,
  ArrowUpNarrowWide,
  Bot,
  CheckCircle2,
  ChevronDown,
  ClipboardPaste,
  Cloud,
  Cpu,
  Download,
  Eye,
  EyeOff,
  FileText,
  FileUp,
  FolderOpen,
  FolderPlus,
  Globe,
  HardDrive,
  Image as ImageIcon,
  KeyRound,
  Keyboard,
  Link2Off,
  Loader2,
  Minus,
  Monitor,
  Palette,
  Plus,
  Power,
  QrCode as QrCodeIcon,
  Radio,
  RefreshCw,
  ScanText,
  ScrollText,
  Settings,
  ShieldCheck,
  Smartphone,
  Trash2,
  X,
} from "lucide-react";
import type {
  AiOcrConfig,
  AppCacheStats,
  AppSettings,
  BoardBackground,
  CloudRoomStatus,
  LangCode,
  LocalDeviceProfile,
  LogEntry,
  MonitorInfo,
  NetworkDiagnosticReport,
  OcrCapabilities,
  PlatformInfo,
  QrPortalInfo,
  ThemeMode,
} from "../types";
import {
  clearAppCache,
  clearAppLogs,
  cloudGetStatus,
  cloudJoinRoom,
  cloudLeaveRoom,
  cloudTestCustomRelay,
  copyTextToClipboard,
  diagnoseNetworkAndRelays,
  exportAppLogsText,
  getAppLogs,
  getCacheStats,
  getOcrCapabilities,
  iosGetIcloudDocumentsBookmark,
  iosGetIcloudDownloadsBookmark,
  iosPickFolderWithBookmark,
  IS_CINEEDROP,
  listMobileSaveDirs,
  listMonitors,
  ocrTestAiConnection,
  p2pAddManualPeer,
  p2pGetQrPortal,
  p2pGetStatus,
  p2pShareToPortal,
  p2pUpdateSettings,
  pickDirectoryDialog,
  pickFilesForTransfer,
  readImageFromClipboard,
  readTextFromClipboard,
  saveAppSettings,
  saveLogWithDialog,
  subscribeTauriEvent,
} from "../services/tauriBridge";
import { getText } from "../i18n";

interface SettingsModalProps {
  open: boolean;
  platform: PlatformInfo;
  settings: AppSettings;
  selectedMonitorId?: number | null;
  onSelectMonitorId?: (id: number | null) => void;
  onPreviewAppearance: (lang: LangCode, theme: ThemeMode) => void;
  onClose: () => void;
  onSaved: (next: AppSettings) => void;
  onToast: (msg: string, kind?: "success" | "error" | "info") => void;
}

export const SettingsModal: React.FC<SettingsModalProps> = ({
  open,
  platform,
  settings,
  selectedMonitorId,
  onSelectMonitorId,
  onPreviewAppearance,
  onClose,
  onSaved,
  onToast,
}) => {
  const [form, setForm] = useState<AppSettings>(settings);
  const [profile, setProfile] = useState<LocalDeviceProfile | null>(null);
  const [deviceName, setDeviceName] = useState("");
  const [pinCode, setPinCode] = useState("");
  const [saveDir, setSaveDir] = useState("");
  const [autoApply, setAutoApply] = useState(true);
  const [autoSync, setAutoSync] = useState(true);
  const [saving, setSaving] = useState(false);

  // Moved from AirSyncView (Item #2): Cross-Network Room, Local LAN IP + QR, Manual Direct Connect
  const [cloudStatus, setCloudStatus] = useState<CloudRoomStatus>({
    connected: false,
    connecting: false,
    room_masked: "",
    relay_endpoint: "mqtts://broker.emqx.io:8883",
    error: null,
    peers: [],
  });
  const [roomInput, setRoomInput] = useState("");
  const [showPassphrase, setShowPassphrase] = useState(false);
  const [joiningRoom, setJoiningRoom] = useState(false);

  // BYO Cross-Network Fallback (Cloudflare R2 / Aliyun OSS / AWS S3 / Backblaze B2) state
  const [showS3Secret, setShowS3Secret] = useState(false);
  const [testingS3, setTestingS3] = useState(false);
  const [s3TestMsg, setS3TestMsg] = useState<{
    ok: boolean;
    text: string;
  } | null>(null);

  // Live Network, NAT Type, 10-Server STUN & 7-Platform Global Relay Pool Diagnostics (v0.38.0 + v0.44.0 collapsible)
  const [diagnosingNet, setDiagnosingNet] = useState(false);
  const [netDiag, setNetDiag] = useState<NetworkDiagnosticReport | null>(null);
  const [netDiagExpanded, setNetDiagExpanded] = useState(true);
  // v0.44.0 Item #1: Collapsible sections across Settings Modal
  const [collapsedSections, setCollapsedSections] = useState<
    Record<string, boolean>
  >({});
  const toggleSection = (key: string) =>
    setCollapsedSections((prev) => ({ ...prev, [key]: !prev[key] }));

  const handleRunNetDiag = async () => {
    if (diagnosingNet) return;
    setDiagnosingNet(true);
    try {
      const rep = await diagnoseNetworkAndRelays();
      setNetDiag(rep);
      setNetDiagExpanded(true);
      // v0.42.0 Item #12: In Compact Mode, push the full detailed probe summary into the bottom-right toast balloon!
      if ((form.ui_mode || "compact") === "compact") {
        onToast(
          form.language === "zh" ? rep.summary_zh : rep.summary_en,
          rep.stun.udp_punch_ready ? "success" : "info"
        );
      }
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      setDiagnosingNet(false);
    }
  };

  // OCR Engine & AI Vision config (Moved from OcrView per Item #10)
  const [ocrCaps, setOcrCaps] = useState<OcrCapabilities | null>(null);
  const [ocrEngine, setOcrEngine] = useState<"native" | "wasm" | "ai">("native");
  const [ocrWasmLang, setOcrWasmLang] = useState("chi_sim+eng");
  const [aiCfg, setAiCfg] = useState<AiOcrConfig>({
    apiBase: "https://api.openai.com/v1",
    apiKey: "",
    model: "gpt-4o-mini",
    prompt:
      "请精准提取图片中的所有文字内容，保持原有的段落和换行排版，不要输出任何额外的解释。",
  });
  const [showAiKey, setShowAiKey] = useState(false);
  const [testingAi, setTestingAi] = useState(false);
  const [aiTestMsg, setAiTestMsg] = useState<{
    ok: boolean;
    text: string;
  } | null>(null);
  const [manualAddr, setManualAddr] = useState("");
  const [showQrModal, setShowQrModal] = useState(false);
  const [qrPortal, setQrPortal] = useState<QrPortalInfo | null>(null);
  const [monitors, setMonitors] = useState<MonitorInfo[]>([]);

  // Mobile Directory Picker modal (Item #11)
  const [showMobileDirPicker, setShowMobileDirPicker] = useState(false);
  const [mobileDirs, setMobileDirs] = useState<
    Array<{ name: string; path: string }>
  >([]);
  const [newSubdirName, setNewSubdirName] = useState("");
  const [iosIcloudDownloadsPath, setIosIcloudDownloadsPath] = useState<string | null>(null);
  const [iosIcloudDocumentsPath, setIosIcloudDocumentsPath] = useState<string | null>(null);

  // Diagnostic Logs Viewer modal (Item #4 + v0.42.0 Item #16 filter pills + v0.43.0 Item #3 sort toggle)
  const [showLogsModal, setShowLogsModal] = useState(false);
  const [logs, setLogs] = useState<LogEntry[]>([]);
  const [logFilter, setLogFilter] = useState<
    "all" | "toast" | "network" | "errors"
  >("all");
  const [logSortOrder, setLogSortOrder] = useState<"desc" | "asc">("desc");

  // Cache stats & clear (v0.37.0 Item #13)
  const [cacheStats, setCacheStats] = useState<AppCacheStats | null>(null);
  const [loadingCache, setLoadingCache] = useState(false);
  const [clearingCache, setClearingCache] = useState(false);

  const formatCacheBytes = (b: number) => {
    if (b < 1024) return `${b} B`;
    if (b < 1024 * 1024) return `${(b / 1024).toFixed(1)} KB`;
    if (b < 1024 * 1024 * 1024) return `${(b / (1024 * 1024)).toFixed(2)} MB`;
    return `${(b / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  };

  const refreshCacheStats = async () => {
    setLoadingCache(true);
    try {
      const st = await getCacheStats();
      setCacheStats(st);
    } catch {
      // ignore
    } finally {
      setLoadingCache(false);
    }
  };

  const handleClearCache = async () => {
    setClearingCache(true);
    try {
      const before = cacheStats?.total_bytes ?? 0;
      const after = await clearAppCache();
      setCacheStats(after);
      onToast(
        form.language === "zh"
          ? `已清理临时缓存（释放 ${formatCacheBytes(Math.max(0, before - after.total_bytes))}）`
          : `Cleared temporary cache (freed ${formatCacheBytes(Math.max(0, before - after.total_bytes))})`,
        "success"
      );
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      setClearingCache(false);
    }
  };

  const handleOpenLogsModal = async () => {
    try {
      const items = await getAppLogs();
      setLogs(items);
      setShowLogsModal(true);
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleExportLogs = async () => {
    try {
      const content = await exportAppLogsText();
      const saved = await saveLogWithDialog(content);
      if (saved) {
        onToast(
          form.language === "zh"
            ? `日志已导出至：${saved}`
            : `Logs exported to: ${saved}`,
          "success"
        );
      }
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleClearLogs = async () => {
    await clearAppLogs().catch(() => {});
    const items = await getAppLogs().catch(() => []);
    setLogs(items);
  };

  const t = getText(form.language);
  const isCompact = (form.ui_mode || "compact") === "compact";
  const isZh = form.language === "zh";
  const compactText = (s: string) =>
    isCompact
      ? s
          .replace(/\s*[（(][^）)]*[）)]\s*/g, " ")
          .replace(/\s+/g, " ")
          .trim()
      : s;

  const loadNetworkState = async () => {
    try {
      const [{ profile: prof }, cStat] = await Promise.all([
        p2pGetStatus(),
        cloudGetStatus(),
      ]);
      setProfile(prof);
      setDeviceName(prof.device_name);
      setPinCode(prof.pin_code);
      setSaveDir(prof.save_dir);
      setAutoApply(prof.auto_apply_clipboard);
      setAutoSync(prof.auto_sync_clipboard);
      setCloudStatus(cStat);
      if (cStat.room_masked) {
        setRoomInput((prev) => prev || cStat.room_masked);
      } else if (settings.saved_room_passphrase) {
        setRoomInput((prev) => prev || settings.saved_room_passphrase);
      }
    } catch {
      // ignore
    }
  };

  useEffect(() => {
    if (!open) return;
    setForm(settings);
    // Always re-mask room passphrase, S3 Secret & AI API Key when reopening Settings
    setShowPassphrase(false);
    setShowS3Secret(false);
    setS3TestMsg(null);
    setShowAiKey(false);
    setAiTestMsg(null);
    // Load OCR engine preferences from localStorage (Item #10)
    try {
      const savedEng = localStorage.getItem("cineecatch_ocr_engine_cfg_v1");
      if (savedEng) {
        const parsed = JSON.parse(savedEng);
        if (parsed.engineMode) setOcrEngine(parsed.engineMode);
        if (parsed.wasmLang) setOcrWasmLang(parsed.wasmLang);
      }
      const savedAi = localStorage.getItem("cineecatch_ai_ocr_cfg_v1");
      if (savedAi) {
        setAiCfg((prev) => ({ ...prev, ...JSON.parse(savedAi) }));
      }
    } catch {
      // ignore
    }
    getOcrCapabilities()
      .then((c) => {
        setOcrCaps(c);
        const savedEng = localStorage.getItem("cineecatch_ocr_engine_cfg_v1");
        if (!savedEng) {
          setOcrEngine(c.native_offline_available ? "native" : "wasm");
        } else if (!c.native_offline_available) {
          setOcrEngine((prev) => (prev === "native" ? "wasm" : prev));
        }
      })
      .catch(() => {});
    loadNetworkState();
    void refreshCacheStats();
    if (platform.supports_screen_capture) {
      listMonitors()
        .then((ms) => setMonitors(ms))
        .catch(() => {});
    }
    if (platform.os === "ios") {
      iosGetIcloudDownloadsBookmark()
        .then((p) => setIosIcloudDownloadsPath(p))
        .catch(() => {});
      iosGetIcloudDocumentsBookmark()
        .then((p) => setIosIcloudDocumentsPath(p))
        .catch(() => {});
    }
    // Live subscribe to cloud://status so "连接节点中..." immediately updates to "已连接 · 实时检测中"! (Item #17)
    let unlistenCloud: (() => void) | null = null;
    subscribeTauriEvent<CloudRoomStatus>("cloud://status", (st) => {
      setCloudStatus(st);
    }).then((fn) => (unlistenCloud = fn));
    const poll = window.setInterval(() => {
      cloudGetStatus()
        .then((st) => setCloudStatus(st))
        .catch(() => {});
    }, 2500);
    return () => {
      unlistenCloud?.();
      window.clearInterval(poll);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, settings]);

  // v0.41.0 Item #7: Global ESC (cancel/close) & ENTER (save & apply) modal keyboard shortcuts
  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.isComposing) return;
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        if (showLogsModal) {
          setShowLogsModal(false);
        } else if (showMobileDirPicker) {
          setShowMobileDirPicker(false);
        } else {
          onPreviewAppearance(settings.language, settings.theme);
          onClose();
        }
      } else if (e.key === "Enter" && !e.shiftKey && !e.ctrlKey && !e.metaKey) {
        if (showLogsModal || showMobileDirPicker || saving) return;
        const activeEl = document.activeElement as HTMLElement | null;
        const tag = activeEl?.tagName?.toUpperCase() || "";
        // Do not intercept Enter when user is typing in textarea, pressing a specific button, or selecting a dropdown option
        if (tag === "TEXTAREA" || tag === "BUTTON" || tag === "SELECT") return;
        if (
          activeEl?.tagName?.toUpperCase() === "INPUT" &&
          activeEl.getAttribute("data-ignore-modal-enter") === "true"
        ) {
          return;
        }
        e.preventDefault();
        e.stopPropagation();
        void handleSaveAll();
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  });

  if (!open) return null;

  // Cancel / Backdrop / [×] -> revert live language & theme preview back to saved settings
  const handleCancelAndRevert = () => {
    onPreviewAppearance(settings.language, settings.theme);
    onClose();
  };

  const handleLanguageChange = (nextLang: LangCode) => {
    setForm((prev) => {
      onPreviewAppearance(nextLang, prev.theme);
      return { ...prev, language: nextLang };
    });
  };

  const handleThemeChange = (nextTheme: ThemeMode) => {
    setForm((prev) => {
      onPreviewAppearance(prev.language, nextTheme);
      return { ...prev, theme: nextTheme };
    });
  };

  const handleJoinCloudRoom = async () => {
    if (roomInput.trim().length < 4) {
      onToast(
        form.language === "zh"
          ? "请输入至少 4 位配对口令（如 StrilenStyle）"
          : "Passphrase must be at least 4 characters",
        "info"
      );
      return;
    }
    setJoiningRoom(true);
    try {
      const st = await cloudJoinRoom(roomInput.trim(), form.relay_endpoint);
      setCloudStatus(st);
      setForm((prev) => ({
        ...prev,
        saved_room_passphrase: roomInput.trim(),
      }));
      onToast(
        form.language === "zh"
          ? "已接入跨网加密口令频道，另一端输入相同口令即可自动配对！"
          : "Connected to AES-256 encrypted room",
        "success"
      );
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      setJoiningRoom(false);
    }
  };

  const handleLeaveCloudRoom = async () => {
    try {
      const st = await cloudLeaveRoom();
      setCloudStatus(st);
      onToast(
        form.language === "zh" ? "已断开跨网口令连接" : "Disconnected from room",
        "info"
      );
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleAddManualPeer = async () => {
    if (!manualAddr.trim()) return;
    try {
      const added = await p2pAddManualPeer(manualAddr.trim());
      setManualAddr("");
      onToast(
        form.language === "zh"
          ? `已直连设备：${added.device_name}`
          : `Connected to ${added.device_name}`,
        "success"
      );
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const openQrPortalModal = async () => {
    try {
      const info = await p2pGetQrPortal();
      setQrPortal(info);
      setShowQrModal(true);
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleShareToPhonePortal = async (kind: "text" | "image" | "file") => {
    try {
      if (kind === "text") {
        const text = await readTextFromClipboard();
        await p2pShareToPortal({ kind: "text", text });
        onToast(
          form.language === "zh"
            ? "文本已共享至扫码页"
            : "Shared text to QR page",
          "success"
        );
      } else if (kind === "image") {
        const img = await readImageFromClipboard();
        await p2pShareToPortal({ kind: "image", imageBase64: img });
        onToast(
          form.language === "zh"
            ? "图像已共享至扫码页"
            : "Shared image to QR page",
          "success"
        );
      } else {
        const files = await pickFilesForTransfer();
        if (files.length === 0) return;
        for (const fp of files) {
          await p2pShareToPortal({ kind: "file", filePath: fp });
        }
        onToast(
          form.language === "zh"
            ? `已共享 ${files.length} 个文件至扫码页`
            : `Shared ${files.length} file(s) to QR page`,
          "success"
        );
      }
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handlePickSaveFolder = async () => {
    if (!platform.is_mobile) {
      const d = await pickDirectoryDialog(saveDir || profile?.save_dir);
      if (d) setSaveDir(d);
      return;
    }
    // On iOS, open native Files / iCloud Drive folder browser (just like Desktop Finder!) with persistent Security-Scoped Bookmark (Item #4)
    if (platform.os === "ios") {
      try {
        const picked = await iosPickFolderWithBookmark("save_dir");
        if (picked) {
          setSaveDir(picked);
          onToast(
            form.language === "zh"
              ? `已选择目录并授权访问（点击「保存并生效」后生效）`
              : `Folder selected & authorized (tap Save to apply)`,
            "success"
          );
        }
        return;
      } catch (err) {
        onToast(String(err), "error");
      }
    }
    try {
      const dirs = await listMobileSaveDirs();
      setMobileDirs(dirs);
      setNewSubdirName("");
      setShowMobileDirPicker(true);
    } catch {
      setShowMobileDirPicker(true);
    }
  };

  const handleBindIosIcloudDownloads = async () => {
    try {
      const picked = await iosPickFolderWithBookmark("icloud_downloads");
      if (picked) {
        setIosIcloudDownloadsPath(picked);
        onToast(
          form.language === "zh"
            ? "已永久授权 iCloud 云盘下载目录，后续收到「下载目录」文件将自动静默直存！"
            : "Authorized iCloud Downloads folder — future Downloads transfers will save silently!",
          "success"
        );
      }
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleBindIosIcloudDocuments = async () => {
    try {
      const picked = await iosPickFolderWithBookmark("icloud_documents");
      if (picked) {
        setIosIcloudDocumentsPath(picked);
        onToast(
          form.language === "zh"
            ? "已永久授权 iCloud 云盘文档目录，后续收到「默认目录」文件将自动静默直存至 iCloud 文稿！"
            : "Authorized iCloud Documents folder — future Default Folder transfers will save directly to iCloud Drive Documents!",
          "success"
        );
      }
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleCreateMobileSubdir = () => {
    const clean = newSubdirName.trim().replace(/[/\\:*?"<>|]/g, "_");
    if (!clean) return;
    setSaveDir(clean);
    setShowMobileDirPicker(false);
    onToast(
      form.language === "zh"
        ? `已选择目录：${clean}（点击「保存并生效」后生效）`
        : `Selected folder: ${clean} (tap Save to apply)`,
      "info"
    );
  };

  const handleSaveAll = async () => {
    setSaving(true);
    try {
      let updatedSaveDir = saveDir;
      if (profile) {
        const updatedProf = await p2pUpdateSettings({
          deviceName,
          pinCode,
          autoApplyClipboard: autoApply,
          autoSyncClipboard: autoSync,
          saveDir,
        });
        updatedSaveDir = updatedProf.save_dir;
      }
      const savedSettings = await saveAppSettings({
        ...form,
        device_name: deviceName,
        pin_code: pinCode,
        save_dir: updatedSaveDir,
        auto_apply_clipboard: autoApply,
        auto_sync_clipboard: autoSync,
      });
      try {
        localStorage.setItem(
          "cineecatch_ocr_engine_cfg_v1",
          JSON.stringify({ engineMode: ocrEngine, wasmLang: ocrWasmLang })
        );
        localStorage.setItem("cineecatch_ai_ocr_cfg_v1", JSON.stringify(aiCfg));
        window.dispatchEvent(new Event("cineecatch://ocr-settings-changed"));
      } catch {
        // ignore
      }
      onSaved(savedSettings);
      onToast(
        form.language === "zh" ? "设置已保存并生效" : "Settings saved",
        "success"
      );
      onClose();
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      setSaving(false);
    }
  };

  return createPortal(
    <div className="modal-backdrop">
      <div
        className={`glass-card settings-modal-card ${
          platform.is_mobile ? "is-mobile-platform" : ""
        }`}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="card-header-bar settings-modal-header">
          <h3>
            <Settings size={18} className="accent-icon" /> {t.settings.title}{" "}
            (v0.49.0)
          </h3>
        </div>

        <div className="settings-modal-body">
          {/* Section 1: Device Pairing & Cross-Network Connection (Collapsible — v0.44.0 Item #1) */}
          <div className="settings-section">
            <button
              type="button"
              className="settings-section-toggle"
              onClick={() => toggleSection("connect")}
            >
              <h4>
                <ShieldCheck size={15} /> {t.settings.connectSection}
              </h4>
              <ChevronDown
                size={15}
                className={`settings-chevron ${
                  collapsedSections.connect ? "collapsed" : ""
                }`}
              />
            </button>

            {!collapsedSections.connect && (
              <div className="settings-section-body">
            {/* 1A: Cross-Network Encrypted Passphrase Room */}
            <div className="settings-connect-card" title={t.sync.roomDesc}>
              <div
                className="cloud-title-row"
                style={{ marginBottom: isCompact ? 8 : 4 }}
                title={t.sync.roomDesc}
              >
                <strong style={{ fontSize: 13 }}>{t.sync.roomTitle}</strong>
                {cloudStatus.connected ? (
                  <span className="status-pill online">
                    ● {t.sync.connectedBadge}{" "}
                    {cloudStatus.peers.filter((p) => p.online !== false).length}
                  </span>
                ) : cloudStatus.connecting ? (
                  <span className="status-pill wait">
                    <Loader2 size={11} className="spin" />{" "}
                    {t.sync.connectingBadge}
                  </span>
                ) : (
                  <span className="status-pill">{t.sync.disconnectedBadge}</span>
                )}
              </div>
              {!isCompact && (
                <p className="field-hint-mini" style={{ marginBottom: 8 }}>
                  {t.sync.roomDesc}
                </p>
              )}

              <div className="settings-inline-row passphrase-action-row">
                <div className="passphrase-input-wrap" style={{ flex: 1 }}>
                  <KeyRound size={14} className="key-icon" />
                  <input
                    type={showPassphrase ? "text" : "password"}
                    data-ignore-modal-enter="true"
                    placeholder={compactText(t.sync.roomPlaceholder)}
                    title={t.sync.roomPlaceholder}
                    value={roomInput}
                    onChange={(e) => setRoomInput(e.target.value)}
                    onKeyDown={(e) =>
                      e.key === "Enter" && handleJoinCloudRoom()
                    }
                  />
                  <button
                    type="button"
                    className="passphrase-eye-btn"
                    title={
                      showPassphrase
                        ? isZh
                          ? "隐藏口令"
                          : "Hide passphrase"
                        : isZh
                        ? "显示口令"
                        : "Show passphrase"
                    }
                    onClick={() => setShowPassphrase((v) => !v)}
                  >
                    {showPassphrase ? <EyeOff size={15} /> : <Eye size={15} />}
                  </button>
                </div>
                {cloudStatus.connected || cloudStatus.connecting ? (
                  <div className="btn-group-equal-2 passphrase-btns">
                    <button
                      className="btn btn-sm btn-outline"
                      disabled={joiningRoom}
                      onClick={handleJoinCloudRoom}
                    >
                      <ArrowLeftRight size={13} /> {t.sync.switchBtn}
                    </button>
                    <button
                      className="btn btn-sm btn-outline"
                      onClick={handleLeaveCloudRoom}
                    >
                      <Link2Off size={13} /> {t.sync.leaveBtn}
                    </button>
                  </div>
                ) : (
                  <button
                    className="btn btn-sm btn-primary passphrase-join-btn"
                    disabled={joiningRoom}
                    onClick={handleJoinCloudRoom}
                  >
                    <Globe size={13} /> {t.sync.joinBtn}
                  </button>
                )}
              </div>

              {/* v0.38.0 Option B Security #1: Weak Passphrase Guard Hint */}
              {roomInput.trim().length > 0 &&
                (roomInput.trim().length < 8 ||
                  /^\d+$/.test(roomInput.trim())) && (
                  <div className="weak-pass-hint">
                    <AlertTriangle size={13} style={{ flexShrink: 0 }} />
                    <span>
                      {isZh
                        ? "安全提示：当前口令偏短或为纯数字，建议改为 8 位以上字母+数字组合（或沿用系统默认随机口令）；陌生新设备首次接入默认未勾选，需手动点击同意后才允许互传。"
                        : "Security tip: Passphrase is short or digits-only. Use 8+ alphanumeric characters; brand-new unknown devices default to untrusted until manually checked."}
                    </span>
                  </div>
                )}

              {/* v0.38.0 / v0.42.0 / v0.44.0 Item #1: Live Collapsible Network, NAT Type, STUN & Global Relay Pool Probe */}
              <div className="net-diag-card">
                <div className="net-diag-head">
                  <button
                    type="button"
                    className="net-diag-title-btn"
                    onClick={() => {
                      if (netDiag) setNetDiagExpanded((v) => !v);
                    }}
                  >
                    <Activity size={14} className="accent-icon" />
                    <span>
                      {isZh
                        ? "网络穿透与全球中转节点实测探针"
                        : "NAT Traversal & Global Relay Probe"}
                    </span>
                    {netDiag && (
                      <ChevronDown
                        size={14}
                        className={`settings-chevron ${
                          !netDiagExpanded ? "collapsed" : ""
                        }`}
                      />
                    )}
                  </button>
                  <div className="net-diag-head-actions">
                    {netDiag && (
                      <button
                        type="button"
                        className="btn btn-sm btn-outline btn-pill"
                        onClick={() => setNetDiagExpanded((v) => !v)}
                      >
                        {netDiagExpanded
                          ? isZh
                            ? "收起"
                            : "Collapse"
                          : isZh
                          ? "展开"
                          : "Expand"}
                      </button>
                    )}
                    <button
                      type="button"
                      className="btn btn-sm btn-outline btn-pill"
                      disabled={diagnosingNet}
                      onClick={handleRunNetDiag}
                    >
                      {diagnosingNet ? (
                        <Loader2 size={13} className="spin" />
                      ) : (
                        <Activity size={13} />
                      )}{" "}
                      {diagnosingNet
                        ? isZh
                          ? "并发测速中…"
                          : "Probing…"
                        : isZh
                        ? "立即实测"
                        : "Run Probe"}
                    </button>
                  </div>
                </div>

                {netDiag && netDiagExpanded &&
                  (() => {
                    const relayOkCnt = netDiag.relays.filter((r) => r.ok).length;
                    const compactSummary = netDiag.stun.udp_punch_ready
                      ? isZh
                        ? "跨网状态极佳：支持UDP打洞跨网直连"
                        : "Cross-net great: UDP direct ready"
                      : relayOkCnt > 0
                      ? isZh
                        ? `跨网可用：${relayOkCnt}个加密中转待命`
                        : `Cross-net ready: ${relayOkCnt} relay(s) OK`
                      : isZh
                      ? "跨网受限：请检查网络或代理"
                      : "Cross-net limited: check network/VPN";
                    const compactNatLabel = (() => {
                      const raw = isZh
                        ? netDiag.stun.nat_label_zh
                        : netDiag.stun.nat_label_en;
                      if (!isCompact) {
                        return isZh ? raw.replace(/\s+/g, "") : raw;
                      }
                      if (isZh) {
                        if (raw.includes("圆锥型"))
                          return "圆锥型NAT支持UDP打洞跨网直连";
                        if (raw.includes("对称型"))
                          return "对称型NAT自动使用加密中转";
                        if (raw.includes("受限"))
                          return "受限型NAT优先尝试打洞/中转";
                        return raw
                          .replace(/[（(]/g, "")
                          .replace(/[）)]/g, "")
                          .replace(/，[^，。]*$/g, "")
                          .replace(/\s+/g, "")
                          .trim();
                      }
                      return raw.replace(/\s*\([^)]*\)/g, "").trim();
                    })();
                    return (
                      <div className="net-diag-body">
                        <div
                          className={`net-diag-summary ${
                            netDiag.stun.udp_punch_ready
                              ? "ok"
                              : relayOkCnt > 0
                              ? "warn"
                              : "err"
                          }`}
                          title={isZh ? netDiag.summary_zh : netDiag.summary_en}
                        >
                          {isCompact
                            ? compactSummary
                            : isZh
                            ? netDiag.summary_zh
                            : netDiag.summary_en}
                        </div>

                        <div className="net-diag-meta-row">
                          <span
                            title={
                              isZh
                                ? netDiag.stun.nat_label_zh
                                : netDiag.stun.nat_label_en
                            }
                          >
                            <strong>{isZh ? "NAT类型：" : "NAT Type: "}</strong>
                            {compactNatLabel}
                          </span>
                          {netDiag.stun.public_ip && (
                            <span className="net-diag-ip-text">
                              {isZh
                                ? `IP:${netDiag.stun.public_ip}`
                                : `IP: ${netDiag.stun.public_ip}`}
                            </span>
                          )}
                          {netDiag.stun.vpn_proxy_detected && (
                            <span className="net-diag-vpn-tag">
                              VPN / Proxy: {netDiag.stun.vpn_interface_hint}
                            </span>
                          )}
                        </div>

                        <div className="net-diag-subhead">
                          {isZh
                            ? `STUN穿透节点(${
                                netDiag.stun.servers.filter((s) => s.ok).length
                              }/${netDiag.stun.servers.length}可达${
                                netDiag.stun.used_dynamic_fallback && !isCompact
                                  ? "·已触发在线平替"
                                  : ""
                              })`
                            : `STUN Pool (${
                                netDiag.stun.servers.filter((s) => s.ok).length
                              }/${netDiag.stun.servers.length} OK)`}
                        </div>
                        <div className="net-diag-chip-grid">
                          {netDiag.stun.servers.map((s) => {
                            const cls = !s.ok
                              ? "chip-bad"
                              : (s.latency_ms ?? 999) <= 150
                              ? "chip-good"
                              : "chip-mid";
                            return (
                              <span
                                key={s.host_port}
                                className={`net-diag-chip ${cls}`}
                                title={`${s.host_port} (${s.region.toUpperCase()})${
                                  s.mapped_addr ? ` → ${s.mapped_addr}` : ""
                                }${s.error ? ` | ${s.error}` : ""}`}
                              >
                                <i className="net-dot" />
                                <span className="chip-name">{s.label}</span>
                                <span className="chip-ms">
                                  {s.ok ? `${s.latency_ms}ms` : isZh ? "超时" : "ERR"}
                                </span>
                              </span>
                            );
                          })}
                        </div>

                        {!netDiag.lan_only_mode && (
                          <>
                            <div className="net-diag-subhead">
                              {isZh
                                ? isCompact
                                  ? `全球多平台加密中转池(${relayOkCnt}/${netDiag.relays.length}可达)`
                                  : `全球多平台加密中转池(${relayOkCnt}/${netDiag.relays.length}可达·波动时自动热切换)`
                                : `Global Encrypted Relay Pool (${relayOkCnt}/${netDiag.relays.length} OK)`}
                            </div>
                            <div className="net-diag-chip-grid">
                              {netDiag.relays.map((r) => {
                                const cls = !r.ok
                                  ? "chip-bad"
                                  : (r.latency_ms ?? 999) <= 500
                                  ? "chip-good"
                                  : "chip-mid";
                                return (
                                  <span
                                    key={r.name}
                                    className={`net-diag-chip ${cls}`}
                                    title={`${r.name} [${r.region}]${
                                      r.error ? ` | ${r.error}` : ""
                                    }`}
                                  >
                                    <i className="net-dot" />
                                    <span className="chip-name">{r.name}</span>
                                    <span className="chip-ms">
                                      {r.ok
                                        ? `${r.latency_ms}ms`
                                        : r.error || (isZh ? "不可达" : "ERR")}
                                    </span>
                                  </span>
                                );
                              })}
                            </div>
                          </>
                        )}
                      </div>
                    );
                  })()}
              </div>

              {/* v0.33.0 Item #4: LAN-Only Privacy Switch — Compact Mode hides (禁用公网中转) and puts it as FIRST LINE of hover tooltip! */}
              {(() => {
                const lanOnlyFullLabel = isZh
                  ? "仅限局域网直连（禁用公网中转）"
                  : "LAN-Only Direct Mode (Disable Public Relay)";
                const lanOnlyTooltip = isZh
                  ? "禁用公网中转\n1. 同局域网直传（不限大小）：同网段优先自动直连，不经任何公网节点（仅检测 FAT32 4GB 上限）。\n2. 免费 UDP 打洞直连（跨网段/跨路由首选）：跨 Wi-Fi/有线网段或跨公网优先自动 STUN + UDP 端到端加密直连打洞，不经过第三方服务器。\n3. 跨网兜底账号（可选）：若遇对称 NAT 无法打洞，优先使用您在下方配置的自有 Cloudflare R2 / 阿里云 OSS（传完自动删除密文分片，接收方免填账号）。涉密场景建议开启上方开关彻底禁止公网出站。"
                  : "Disable Public Relay\n1. Unlimited LAN Direct: Same-LAN transfers stream directly with zero internet traffic.\n2. Free STUN + UDP Hole Punching P2P Direct: Cross-subnet & cross-network transfers automatically punch direct AES-256-GCM UDP tunnels with zero third-party server traffic.\n3. Optional BYO Cloud Fallback: When symmetric NAT blocks UDP punching, uses your own Cloudflare R2 / Aliyun OSS bucket (receiver needs zero credentials; encrypted pieces auto-delete immediately). Turn ON LAN-Only Mode above to strictly block all internet relays.";
                return (
                  <div className="relay-privacy-callout" title={lanOnlyTooltip}>
                    <div className="relay-privacy-toggle-row">
                      <span style={{ fontSize: 12.5, fontWeight: 600 }}>
                        {compactText(lanOnlyFullLabel)}
                      </span>
                      <span
                        className={`ios-toggle ${form.lan_only_mode ? "on" : ""}`}
                        onClick={() =>
                          setForm({
                            ...form,
                            lan_only_mode: !form.lan_only_mode,
                          })
                        }
                      >
                        <span className="ios-toggle-knob" />
                      </span>
                    </div>
                    {/* Desktop Compact: hidden into hover tooltip; Mobile Compact: ultra-concise 2 single-line bullets (2 lines total!); Standard: full notes */}
                    {(!isCompact || platform.is_mobile) && (
                      <div
                        className={`relay-privacy-notes ${
                          platform.is_mobile && isCompact
                            ? "mobile-compact-notes"
                            : ""
                        }`}
                      >
                        {platform.is_mobile && isCompact ? (
                          isZh ? (
                            <>
                              <p>• 优先局域网与免费 UDP 直连打洞</p>
                              <p>• 开启后禁公网中转，适合涉密文件</p>
                            </>
                          ) : (
                            <>
                              <p>• LAN & free UDP P2P direct first</p>
                              <p>• Blocks public relay for privacy</p>
                            </>
                          )
                        ) : isZh ? (
                          <>
                            <p>
                              <strong>• 优先直连（不限大小）</strong>：同局域网优先自动直连（正向推送 / 反向拉取），跨网段优先自动 <strong>STUN + UDP 打洞端到端加密直连</strong>，文件内容<strong>不经过任何第三方服务器</strong>（仅检测 FAT32 4GB 分区上限）。
                            </p>
                            <p>
                              <strong>• 跨网兜底（关闭此开关时启用）</strong>：仅当遭遇严格对称 NAT 导致打洞无法穿透时，优先通过您在下方配置的自有 <strong>Cloudflare R2（国外免费）或阿里云 OSS（国内高速）</strong> 端到端 AES-256-GCM 密文分片中转，接收方免配置且传完自动删除云端分片。涉密或严禁出内网文件请开启上方开关。
                            </p>
                          </>
                        ) : (
                          <>
                            <p>
                              <strong>• Direct First (No Size Cap)</strong>: Same-LAN HTTP push/pull first, then automatic <strong>STUN + UDP Hole Punching P2P Direct</strong> with AES-256-GCM encryption—zero third-party servers (only guards 4 GB FAT32 partition limit).
                            </p>
                            <p>
                              <strong>• Optional BYO Fallback (when OFF)</strong>: If symmetric NAT blocks UDP punching, streams AES-256-GCM encrypted pieces via your own <strong>Cloudflare R2</strong> or <strong>Aliyun OSS</strong> bucket (receiver needs zero keys; pieces auto-delete immediately). Enable LAN-Only Mode above for strict intranet privacy.
                            </p>
                          </>
                        )}
                      </div>
                    )}
                  </div>
                );
              })()}

              {/* v0.36.0 Item #1: Optional BYO Cross-Network Fallback (Cloudflare R2 / Aliyun OSS / Custom S3) */}
              {!form.lan_only_mode &&
                (() => {
                  const provider = form.custom_relay_provider || "none";
                  const byoTip = isZh
                    ? "跨网兜底账号（可选：Cloudflare R2 / 阿里云 OSS）\n仅在局域网直连和免费 UDP 打洞均未穿透当前对称 NAT 时启用。\n• Cloudflare R2（国外推荐）：每月 10GB 免费存储 + 0 出口流量费。\n• 阿里云 OSS（国内推荐）：满速按量计费，使用 OSS V4 签名。\n• 仅发送方配置即可（接收方免填账号），密文分片送达确认后自动删除不留残留。"
                    : "Optional BYO Cloud Fallback (Cloudflare R2 / Aliyun OSS)\nUsed only when LAN direct and free UDP hole punching cannot traverse symmetric NAT.\n• Cloudflare R2: 10 GB free storage + $0 egress.\n• Aliyun OSS: Full domestic China bandwidth with OSS V4 signing.\n• Sender-only config (receiver needs zero keys); encrypted pieces auto-delete upon receipt.";
                  const selectProvider = (
                    next:
                      | "none"
                      | "cloudflare_r2"
                      | "aliyun_oss"
                      | "aws_s3"
                      | "backblaze_b2"
                      | "s3_custom"
                  ) => {
                    setS3TestMsg(null);
                    setForm((prev) => ({
                      ...prev,
                      custom_relay_provider: next,
                      custom_s3_region:
                        next === "cloudflare_r2"
                          ? prev.custom_s3_region || "auto"
                          : next === "aliyun_oss" && prev.custom_s3_region === "auto"
                          ? ""
                          : next === "aws_s3" && prev.custom_s3_region === "auto"
                          ? "us-east-1"
                          : next === "backblaze_b2" && prev.custom_s3_region === "auto"
                          ? "us-west-004"
                          : prev.custom_s3_region,
                    }));
                  };
                  return (
                    <div className="byo-relay-card" title={byoTip}>
                      <div
                        className="relay-privacy-toggle-row"
                        style={{ marginBottom: 2 }}
                      >
                        <span
                          style={{
                            fontSize: 12.5,
                            fontWeight: 600,
                            display: "inline-flex",
                            alignItems: "center",
                            gap: 5,
                          }}
                        >
                          <Cloud size={14} className="accent-icon" />
                          {compactText(
                            isZh
                              ? "跨网兜底存储账号（可选：Cloudflare R2 / 阿里云 OSS / AWS S3 / B2）"
                              : "Cross-Network Fallback Storage (Optional: R2 / OSS / AWS S3 / B2)"
                          )}
                        </span>
                      </div>

                      <div className="byo-provider-tabs">
                        {(
                          [
                            {
                              id: "none",
                              label: isZh ? "不启用" : "Disabled",
                            },
                            {
                              id: "cloudflare_r2",
                              label: isZh
                                ? "Cloudflare R2 (国外免费)"
                                : "Cloudflare R2",
                            },
                            {
                              id: "aliyun_oss",
                              label: isZh
                                ? "阿里云 OSS (国内高速)"
                                : "Aliyun OSS",
                            },
                            {
                              id: "aws_s3",
                              label: "AWS S3",
                            },
                            {
                              id: "backblaze_b2",
                              label: "Backblaze B2",
                            },
                            {
                              id: "s3_custom",
                              label: isZh ? "自定义 S3" : "Custom S3",
                            },
                          ] as const
                        ).map((tab) => (
                          <button
                            key={tab.id}
                            type="button"
                            className={`byo-provider-tab ${
                              provider === tab.id ? "active" : ""
                            }`}
                            onClick={() => selectProvider(tab.id)}
                          >
                            {compactText(tab.label)}
                          </button>
                        ))}
                      </div>

                      {provider !== "none" && (
                        <>
                          {!isCompact && (
                            <p className="field-hint-mini" style={{ margin: 0 }}>
                              {isZh
                                ? "仅发送方配置即可（接收方免填）；直连打洞未穿透时启用，密文分片送达后自动删除。"
                                : "Sender-only setup (receiver needs zero keys); encrypted pieces auto-delete immediately after delivery."}
                            </p>
                          )}
                          <div className="form-row-2col">
                            <label>
                              <span>Endpoint</span>
                              <input
                                type="text"
                                placeholder={
                                  provider === "aliyun_oss"
                                    ? "https://oss-cn-hangzhou.aliyuncs.com"
                                    : provider === "cloudflare_r2"
                                    ? "https://<AccountID>.r2.cloudflarestorage.com"
                                    : provider === "aws_s3"
                                    ? "https://s3.us-east-1.amazonaws.com"
                                    : provider === "backblaze_b2"
                                    ? "https://s3.us-west-004.backblazeb2.com"
                                    : "https://s3.example.com"
                                }
                                value={form.custom_s3_endpoint || ""}
                                onChange={(e) =>
                                  setForm({
                                    ...form,
                                    custom_s3_endpoint: e.target.value,
                                  })
                                }
                              />
                            </label>
                            <label>
                              <span>Bucket</span>
                              <input
                                type="text"
                                placeholder="cineecatch-relay"
                                value={form.custom_s3_bucket || ""}
                                onChange={(e) =>
                                  setForm({
                                    ...form,
                                    custom_s3_bucket: e.target.value,
                                  })
                                }
                              />
                            </label>
                          </div>
                          <div className="form-row-2col">
                            <label>
                              <span>{isZh ? "区域 (Region)" : "Region"}</span>
                              <input
                                type="text"
                                placeholder={
                                  provider === "aliyun_oss"
                                    ? isZh
                                      ? "如 cn-hangzhou（可留空自动识别）"
                                      : "e.g. cn-hangzhou (auto)"
                                    : "auto"
                                }
                                value={form.custom_s3_region || ""}
                                onChange={(e) =>
                                  setForm({
                                    ...form,
                                    custom_s3_region: e.target.value,
                                  })
                                }
                              />
                            </label>
                            <label>
                              <span>AccessKey ID</span>
                              <input
                                type="text"
                                placeholder={
                                  provider === "aliyun_oss" ? "LTAI5t..." : "Access Key ID"
                                }
                                value={form.custom_s3_access_key || ""}
                                onChange={(e) =>
                                  setForm({
                                    ...form,
                                    custom_s3_access_key: e.target.value,
                                  })
                                }
                              />
                            </label>
                          </div>
                          <label style={{ display: "block" }}>
                            <span>Secret Access Key</span>
                            <div
                              className="settings-inline-row"
                              style={{ marginTop: 4 }}
                            >
                              <div
                                className="passphrase-input-wrap"
                                style={{ flex: 1 }}
                              >
                                <input
                                  type={showS3Secret ? "text" : "password"}
                                  placeholder="Secret Access Key"
                                  style={{ paddingLeft: 10 }}
                                  value={form.custom_s3_secret_key || ""}
                                  onChange={(e) =>
                                    setForm({
                                      ...form,
                                      custom_s3_secret_key: e.target.value,
                                    })
                                  }
                                />
                                <button
                                  type="button"
                                  className="passphrase-eye-btn"
                                  title={
                                    showS3Secret
                                      ? isZh
                                        ? "隐藏密钥"
                                        : "Hide Secret"
                                      : isZh
                                      ? "显示密钥"
                                      : "Show Secret"
                                  }
                                  onClick={() => setShowS3Secret((v) => !v)}
                                >
                                  {showS3Secret ? (
                                    <EyeOff size={15} />
                                  ) : (
                                    <Eye size={15} />
                                  )}
                                </button>
                              </div>
                              <button
                                type="button"
                                className="btn btn-sm btn-secondary"
                                disabled={testingS3}
                                onClick={async () => {
                                  setTestingS3(true);
                                  setS3TestMsg(null);
                                  try {
                                    const msg = await cloudTestCustomRelay({
                                      provider,
                                      endpoint: form.custom_s3_endpoint || "",
                                      bucket: form.custom_s3_bucket || "",
                                      region: form.custom_s3_region || "",
                                      accessKey: form.custom_s3_access_key || "",
                                      secretKey: form.custom_s3_secret_key || "",
                                    });
                                    setS3TestMsg({ ok: true, text: msg });
                                    onToast(msg, "success");
                                  } catch (err) {
                                    const em = String(err);
                                    setS3TestMsg({ ok: false, text: em });
                                    onToast(em, "error");
                                  } finally {
                                    setTestingS3(false);
                                  }
                                }}
                              >
                                {testingS3 ? (
                                  <Loader2 size={13} className="spin" />
                                ) : (
                                  <CheckCircle2 size={13} />
                                )}{" "}
                                {isZh ? "测试连接" : "Test"}
                              </button>
                            </div>
                          </label>
                          {s3TestMsg && (
                            <p
                              className="field-hint-mini"
                              style={{
                                margin: 0,
                                color: s3TestMsg.ok ? "#34d399" : "#f87171",
                                wordBreak: "break-word",
                              }}
                            >
                              {s3TestMsg.text}
                            </p>
                          )}
                        </>
                      )}
                    </div>
                  );
                })()}
            </div>

            {/* 1B: Local Device & LAN IP (Split into 2 vertical lines, buttons right-aligned — v0.37.0 Item #3) */}
            <div className="settings-connect-card" style={{ marginTop: 8 }}>
              <div className="settings-lan-bar">
                <div className="settings-lan-stack">
                  <div className="settings-lan-line">
                    <Radio size={14} className="accent-icon" />
                    <span>
                      {t.sync.localLabel}:{" "}
                      <strong>{profile?.device_name || "--"}</strong>
                    </span>
                  </div>
                  <div className="settings-lan-line">
                    <span style={{ paddingLeft: 20 }}>
                      {t.sync.lanIpLabel}:{" "}
                      <span className="net-diag-ip-text">
                        {profile
                          ? `${profile.local_ip}:${profile.http_port}`
                          : "--"}
                      </span>
                    </span>
                  </div>
                </div>
                <div
                  className={
                    !platform.is_mobile
                      ? "btn-group-equal-2 lan-action-grid"
                      : "action-btn-group"
                  }
                  style={{ flexShrink: 0 }}
                >
                  {!platform.is_mobile && (
                    <button
                      className="btn btn-sm btn-outline"
                      onClick={openQrPortalModal}
                    >
                      <QrCodeIcon size={13} /> {t.sync.qrBtn}
                    </button>
                  )}
                  <button
                    className="btn btn-sm btn-outline"
                    onClick={loadNetworkState}
                  >
                    <RefreshCw size={13} /> {t.sync.refreshBtn}
                  </button>
                </div>
              </div>

              {/* 1C: Manual LAN IP Direct Connect */}
              <div className="settings-inline-row" style={{ marginTop: 8 }}>
                <input
                  type="text"
                  style={{ flex: 1 }}
                  placeholder={compactText(t.sync.manualPlaceholder)}
                  title={t.sync.manualPlaceholder}
                  value={manualAddr}
                  onChange={(e) => setManualAddr(e.target.value)}
                  onKeyDown={(e) => e.key === "Enter" && handleAddManualPeer()}
                />
                <button
                  className="btn btn-sm btn-outline lan-connect-btn"
                  onClick={handleAddManualPeer}
                >
                  <Plus size={14} /> {t.sync.connectBtn}
                </button>
              </div>
            </div>
              </div>
            )}
          </div>

          {/* Section 2: Live Language & Theme + Window Behavior (Collapsible — v0.44.0 Item #1) */}
          <div className="settings-section">
            <button
              type="button"
              className="settings-section-toggle"
              title={
                isZh
                  ? "语言与主题实时预览\n配置界面语言、主题风格、界面模式、关闭行为及开机启动偏好"
                  : "Live Preview\nConfigure interface language, theme, interface mode, close behavior, and startup options"
              }
              onClick={() => toggleSection("general")}
            >
              <h4>
                <Palette size={15} /> {compactText(t.settings.generalSection)}
              </h4>
              <ChevronDown
                size={15}
                className={`settings-chevron ${
                  collapsedSections.general ? "collapsed" : ""
                }`}
              />
            </button>

            {!collapsedSections.general && (
              <div className="settings-section-body">
            <div className="form-row-2col">
              <label
                title={`${t.settings.langZhOption} / ${t.settings.langEnOption}`}
              >
                <span>{t.settings.languageLabel}</span>
                <select
                  className="settings-select"
                  title={`${t.settings.langZhOption} / ${t.settings.langEnOption}`}
                  value={form.language}
                  onChange={(e) =>
                    handleLanguageChange(e.target.value as LangCode)
                  }
                >
                  <option value="zh">{compactText(t.settings.langZhOption)}</option>
                  <option value="en">{compactText(t.settings.langEnOption)}</option>
                </select>
              </label>

              <label
                title={`${t.settings.themeDark} / ${t.settings.themeLight} / ${t.settings.themeSystem}`}
              >
                <span>{t.settings.themeLabel}</span>
                <select
                  className="settings-select"
                  title={`${t.settings.themeDark} / ${t.settings.themeLight} / ${t.settings.themeSystem}`}
                  value={form.theme}
                  onChange={(e) =>
                    handleThemeChange(e.target.value as ThemeMode)
                  }
                >
                  <option value="dark">{compactText(t.settings.themeDark)}</option>
                  <option value="light">{compactText(t.settings.themeLight)}</option>
                  <option value="system">{compactText(t.settings.themeSystem)}</option>
                </select>
              </label>

              {(() => {
                const uiCompactFull = isZh
                  ? "简洁模式 (默认)"
                  : "Compact Mode (Default)";
                const uiStandardFull = isZh
                  ? "标准模式 (详细提示)"
                  : "Standard Mode (Detailed Hints)";
                const uiModeTip = `${uiCompactFull} / ${uiStandardFull}`;
                return (
                  <label title={uiModeTip}>
                    <span>{isZh ? "界面风格模式" : "Interface Mode"}</span>
                    <select
                      className="settings-select"
                      title={uiModeTip}
                      value={form.ui_mode || "compact"}
                      onChange={(e) =>
                        setForm({
                          ...form,
                          ui_mode: e.target.value as "standard" | "compact",
                        })
                      }
                    >
                      <option value="compact">{compactText(uiCompactFull)}</option>
                      <option value="standard">{compactText(uiStandardFull)}</option>
                    </select>
                  </label>
                );
              })()}
            </div>

            {!platform.is_mobile && (
              <>
                <div style={{ marginTop: 11, marginBottom: 5, fontSize: 12 }}>
                  <span>{t.settings.closeBehaviorLabel}</span>
                </div>
                <div className="close-behavior-grid">
                  <label
                    className={`choice-card ${
                      form.close_action === "minimize_to_tray" ? "active" : ""
                    }`}
                    title={`${t.settings.minToTrayTitle}\n${t.settings.minToTrayDesc}`}
                    onClick={() =>
                      setForm({ ...form, close_action: "minimize_to_tray" })
                    }
                  >
                    <input
                      type="radio"
                      name="close_action"
                      checked={form.close_action === "minimize_to_tray"}
                      onChange={() =>
                        setForm({ ...form, close_action: "minimize_to_tray" })
                      }
                    />
                    <div>
                      <strong>{compactText(t.settings.minToTrayTitle)}</strong>
                      {!isCompact && <span>{t.settings.minToTrayDesc}</span>}
                    </div>
                  </label>

                  <label
                    className={`choice-card ${
                      form.close_action === "quit" ? "active" : ""
                    }`}
                    title={`${t.settings.quitAppTitle}\n${t.settings.quitAppDesc}`}
                    onClick={() => setForm({ ...form, close_action: "quit" })}
                  >
                    <input
                      type="radio"
                      name="close_action"
                      checked={form.close_action === "quit"}
                      onChange={() => setForm({ ...form, close_action: "quit" })}
                    />
                    <div>
                      <strong>
                        <Power
                          size={13}
                          style={{ display: "inline", marginRight: 4 }}
                        />
                        {compactText(t.settings.quitAppTitle)}
                      </strong>
                      {!isCompact && <span>{t.settings.quitAppDesc}</span>}
                    </div>
                  </label>
                </div>

                <div
                  className="toggle-switch-row"
                  title={t.settings.autoStart}
                  style={{
                    marginTop: 10,
                    display: "flex",
                    alignItems: "center",
                    justifyContent: "space-between",
                    gap: 10,
                    padding: "7px 10px",
                    borderRadius: 9,
                    background: "var(--bg-sunken)",
                    border: "1px solid var(--border-subtle)",
                  }}
                >
                  <span style={{ fontSize: 12.5 }}>
                    {compactText(t.settings.autoStart)}
                  </span>
                  <span
                    className={`ios-toggle ${form.auto_start ? "on" : ""}`}
                    onClick={() =>
                      setForm({ ...form, auto_start: !form.auto_start })
                    }
                  >
                    <span className="ios-toggle-knob" />
                  </span>
                </div>

                <div
                  className="toggle-switch-row"
                  title={t.settings.startMinimized}
                  style={{
                    marginTop: 7,
                    display: "flex",
                    alignItems: "center",
                    justifyContent: "space-between",
                    gap: 10,
                    padding: "7px 10px",
                    borderRadius: 9,
                    background: "var(--bg-sunken)",
                    border: "1px solid var(--border-subtle)",
                  }}
                >
                  <span style={{ fontSize: 12.5 }}>
                    {compactText(t.settings.startMinimized)}
                  </span>
                  <span
                    className={`ios-toggle ${form.start_minimized ? "on" : ""}`}
                    onClick={() =>
                      setForm({ ...form, start_minimized: !form.start_minimized })
                    }
                  >
                    <span className="ios-toggle-knob" />
                  </span>
                </div>

                {(() => {
                  const notifFull = isZh
                    ? "系统通知推送（快传完成或目录回退时推送系统通知）"
                    : "System Notifications (Notify on AirSync completion / fallback)";
                  return (
                    <div
                      className="toggle-switch-row"
                      title={notifFull}
                      style={{
                        marginTop: 7,
                        display: "flex",
                        alignItems: "center",
                        justifyContent: "space-between",
                        gap: 10,
                        padding: "7px 10px",
                        borderRadius: 9,
                        background: "var(--bg-sunken)",
                        border: "1px solid var(--border-subtle)",
                      }}
                    >
                      <span style={{ fontSize: 12.5 }}>
                        {compactText(notifFull)}
                      </span>
                      <span
                        className={`ios-toggle ${
                          form.enable_system_notifications === true ? "on" : ""
                        }`}
                        onClick={() =>
                          setForm({
                            ...form,
                            enable_system_notifications:
                              form.enable_system_notifications !== true,
                          })
                        }
                      >
                        <span className="ios-toggle-knob" />
                      </span>
                    </div>
                  );
                })()}
              </>
            )}
              </div>
            )}
          </div>

          {/* Section 3: Capture & Whiteboard Defaults (Hidden in CineeDrop; mobile CineeCatch shows Whiteboard & Export only!) */}
          {!IS_CINEEDROP && (
          <div className="settings-section">
            <button
              type="button"
              className="settings-section-toggle"
              onClick={() => toggleSection("capture")}
            >
              <h4>
                {platform.is_mobile ? (
                  <>
                    <Palette size={15} />{" "}
                    {isZh ? "白板与导出设置" : "Whiteboard & Export Defaults"}
                  </>
                ) : (
                  <>
                    <Keyboard size={15} /> {t.settings.captureSection}
                  </>
                )}
              </h4>
              <ChevronDown
                size={15}
                className={`settings-chevron ${
                  collapsedSections.capture ? "collapsed" : ""
                }`}
              />
            </button>
            {!collapsedSections.capture && (
              <div className="settings-section-body">
            <div className="form-row-2col">
              {!platform.is_mobile &&
                platform.supports_screen_capture &&
                monitors.length > 0 &&
                (() => {
                  const splitFull = isZh
                    ? "多屏幕 · 分屏截图（分别截取每块屏）"
                    : "Multi-Display · Split Capture (Capture each screen separately)";
                  const mergedFull = isZh
                    ? "多屏幕 · 合并截图（按排列拼合大图，PNG支持透明）"
                    : "Multi-Display · Merged Canvas (PNG Alpha)";
                  const monFullLabels = monitors.map(
                    (m, idx) =>
                      `${t.capture.screenLabel} ${idx + 1}: ${m.width}×${m.height}${
                        m.is_primary ? ` (${t.capture.primary})` : ""
                      }`
                  );
                  const monitorTip = [
                    ...monFullLabels,
                    ...(monitors.length > 1 ? [splitFull, mergedFull] : []),
                  ].join("\n");
                  return (
                    <label title={monitorTip}>
                      <span>
                        <Monitor
                          size={13}
                          style={{ display: "inline", marginRight: 4 }}
                        />
                        {t.capture.screenLabel}
                      </span>
                      <select
                        className="settings-select"
                        title={monitorTip}
                        value={
                          form.capture_monitor_id ??
                          selectedMonitorId ??
                          (monitors.length > 1 ? -2 : monitors[0]?.id ?? "")
                        }
                        onChange={(e) => {
                          const nextMon = Number(e.target.value);
                          setForm({ ...form, capture_monitor_id: nextMon });
                          onSelectMonitorId?.(nextMon);
                        }}
                      >
                        {monitors.map((m, idx) => (
                          <option key={m.id} value={m.id}>
                            {compactText(monFullLabels[idx])}
                          </option>
                        ))}
                        {monitors.length > 1 && (
                          <>
                            <option value={-1}>{compactText(splitFull)}</option>
                            <option value={-2}>{compactText(mergedFull)}</option>
                          </>
                        )}
                      </select>
                    </label>
                  );
                })()}

              {!platform.is_mobile &&
                platform.supports_global_shortcut &&
                (() => {
                  const altSFull = isZh ? "Alt + S (默认)" : "Alt + S (Default)";
                  const scTip = `${altSFull} / Alt + A / Ctrl + Shift + S / Ctrl + Alt + A / F1`;
                  return (
                    <label title={scTip}>
                      <span>{t.settings.shortcutLabel}</span>
                      <select
                        className="settings-select"
                        title={scTip}
                        value={form.capture_shortcut}
                        onChange={(e) =>
                          setForm({ ...form, capture_shortcut: e.target.value })
                        }
                      >
                        <option value="Alt+S">{compactText(altSFull)}</option>
                        <option value="Alt+A">Alt + A</option>
                        <option value="Ctrl+Shift+S">Ctrl + Shift + S</option>
                        <option value="Ctrl+Alt+A">Ctrl + Alt + A</option>
                        <option value="F1">F1</option>
                      </select>
                    </label>
                  );
                })()}

              {(() => {
                const pngFull = isZh ? "PNG (默认)" : "PNG (Default)";
                const fmtTip = `${pngFull} / JPEG / WebP`;
                return (
                  <label title={fmtTip}>
                    <span>{t.settings.formatLabel}</span>
                    <select
                      className="settings-select"
                      title={fmtTip}
                      value={form.default_image_format}
                      onChange={(e) =>
                        setForm({
                          ...form,
                          default_image_format: e.target.value as
                            | "png"
                            | "jpg"
                            | "webp",
                        })
                      }
                    >
                      <option value="png">{compactText(pngFull)}</option>
                      <option value="jpg">JPEG</option>
                      <option value="webp">WebP</option>
                    </select>
                  </label>
                );
              })()}

              {(() => {
                const bgTip = `${t.settings.boardBgDots} / ${t.settings.boardBgGrid} / ${t.settings.boardBgWhite} / ${t.settings.boardBgDark}`;
                return (
                  <label title={bgTip}>
                    <span>{t.settings.boardBgLabel}</span>
                    <select
                      className="settings-select"
                      title={bgTip}
                      value={form.default_board_bg || "dots"}
                      onChange={(e) =>
                        setForm({
                          ...form,
                          default_board_bg: e.target.value as BoardBackground,
                        })
                      }
                    >
                      <option value="dots">{compactText(t.settings.boardBgDots)}</option>
                      <option value="grid">{compactText(t.settings.boardBgGrid)}</option>
                      <option value="white">{compactText(t.settings.boardBgWhite)}</option>
                      <option value="dark">{compactText(t.settings.boardBgDark)}</option>
                    </select>
                  </label>
                );
              })()}

              {(() => {
                const exportCurFull = isZh
                  ? "跟随当前设定（保留点阵/方格）"
                  : "Keep Current Pattern (Dots / Grid)";
                const exportPureFull = isZh
                  ? "纯净背景（纯白 / 纯黑）"
                  : "Pure Solid Background (White / Black)";
                const exportTip = `${exportCurFull}\n${exportPureFull}`;
                return (
                  <label title={exportTip}>
                    <span>
                      {isZh
                        ? "白板导出图像背景"
                        : "Whiteboard Export Background"}
                    </span>
                    <select
                      className="settings-select"
                      title={exportTip}
                      value={form.board_export_pure_bg ? "pure" : "current"}
                      onChange={(e) =>
                        setForm({
                          ...form,
                          board_export_pure_bg: e.target.value === "pure",
                        })
                      }
                    >
                      <option value="current">{compactText(exportCurFull)}</option>
                      <option value="pure">{compactText(exportPureFull)}</option>
                    </select>
                  </label>
                );
              })()}
            </div>

            {/* v0.42.0 Item #10: Dedicated toggle for Capture Quick OCR result popup (decoupled from Compact/Standard mode!) */}
            {!platform.is_mobile &&
              (() => {
                const qOcrFull = isZh
                  ? "截图快捷图转文弹出文字小窗（关闭则直接复制识别结果到剪贴板）"
                  : "Show Floating Popup for Capture Quick OCR (when OFF, copies text directly to clipboard)";
                return (
                  <div
                    className="toggle-switch-row"
                    title={qOcrFull}
                    style={{
                      marginTop: 10,
                      display: "flex",
                      alignItems: "center",
                      justifyContent: "space-between",
                      gap: 10,
                      padding: "7px 10px",
                      borderRadius: 9,
                      background: "var(--bg-sunken)",
                      border: "1px solid var(--border-subtle)",
                    }}
                  >
                    <span style={{ fontSize: 12.5 }}>
                      {compactText(qOcrFull)}
                    </span>
                    <span
                      className={`ios-toggle ${
                        form.quick_ocr_popup !== false ? "on" : ""
                      }`}
                      onClick={() =>
                        setForm({
                          ...form,
                          quick_ocr_popup: form.quick_ocr_popup === false,
                        })
                      }
                    >
                      <span className="ios-toggle-knob" />
                    </span>
                  </div>
                );
              })()}
              </div>
            )}
          </div>
          )}

          {/* Section 4: AirSync Preferences & Save Directory (Collapsible — v0.44.0 Item #1) */}
          <div className="settings-section">
            <button
              type="button"
              className="settings-section-toggle"
              onClick={() => toggleSection("sync")}
            >
              <h4>
                <Globe size={15} /> {t.settings.syncSection}
              </h4>
              <ChevronDown
                size={15}
                className={`settings-chevron ${
                  collapsedSections.sync ? "collapsed" : ""
                }`}
              />
            </button>

            {!collapsedSections.sync && (
              <div className="settings-section-body">
            <div className="form-row-2col">
              <label>
                <span>{t.settings.deviceNameLabel}</span>
                <input
                  type="text"
                  value={deviceName}
                  onChange={(e) => setDeviceName(e.target.value)}
                />
              </label>

              {(() => {
                const relayEmqxTls = isZh
                  ? "EMQX TLS (8883 · 默认)"
                  : "EMQX TLS (8883 · Default)";
                const relayEmqxWss = "EMQX WebSocket TLS (8084)";
                const relayMosquittoTls = isZh
                  ? "Mosquitto TLS (8883 · 欧洲备用)"
                  : "Mosquitto TLS (8883 · EU Backup)";
                const relayHiveWss = "HiveMQ Global WSS (8884)";
                const relayTip = `${relayEmqxTls}\n${relayEmqxWss}\n${relayMosquittoTls}\n${relayHiveWss}`;
                return (
                  <label title={relayTip}>
                    <span>{t.settings.relayLabel}</span>
                    <select
                      className="settings-select"
                      title={relayTip}
                      value={form.relay_endpoint}
                      onChange={(e) =>
                        setForm({ ...form, relay_endpoint: e.target.value })
                      }
                    >
                      <option value="mqtts://broker.emqx.io:8883">
                        {compactText(relayEmqxTls)}
                      </option>
                      <option value="wss://broker.emqx.io:8084/mqtt">
                        {compactText(relayEmqxWss)}
                      </option>
                      <option value="mqtts://test.mosquitto.org:8883">
                        {compactText(relayMosquittoTls)}
                      </option>
                      <option value="wss://broker.hivemq.com:8884/mqtt">
                        {compactText(relayHiveWss)}
                      </option>
                    </select>
                  </label>
                );
              })()}
            </div>

            <label
              style={{ marginTop: 9 }}
              title={
                platform.is_mobile
                  ? `${t.settings.saveDirLabel}\n${t.settings.saveDirMobileHint}`
                  : t.settings.saveDirLabel
              }
            >
              <span>{compactText(t.settings.saveDirLabel)}</span>
              <div className="input-with-btn">
                <input
                  type="text"
                  placeholder="CineeCatch"
                  value={saveDir}
                  onChange={(e) => setSaveDir(e.target.value)}
                />
                <button
                  className="btn btn-sm btn-outline"
                  onClick={handlePickSaveFolder}
                >
                  <FolderOpen size={13} /> {t.settings.browseBtn}
                </button>
              </div>
              {platform.is_mobile && !isCompact && (
                <span className="field-hint-mini">
                  {t.settings.saveDirMobileHint}
                </span>
              )}
            </label>

            {/* iOS One-Time Security-Scoped Bookmarks for Silent iCloud Drive -> Downloads & Documents writes (v0.44.0 Item #13 + v0.49.0 Item #6) */}
            {platform.os === "ios" && (
              <>
                <div className="ios-icloud-settings-card">
                  <div className="ios-icloud-settings-head">
                    <span className="ios-icloud-settings-title">
                      {form.language === "zh"
                        ? "iCloud云盘下载目录授权"
                        : "iCloud Downloads Access"}
                    </span>
                    <button
                      className="btn btn-sm btn-primary btn-pill"
                      style={{ flexShrink: 0, whiteSpace: "nowrap" }}
                      onClick={handleBindIosIcloudDownloads}
                    >
                      <FolderOpen size={13} />{" "}
                      {iosIcloudDownloadsPath
                        ? form.language === "zh"
                          ? "重新选择"
                          : "Change"
                        : form.language === "zh"
                        ? "绑定目录"
                        : "Bind"}
                    </button>
                  </div>
                  <div className="field-hint-mini ios-icloud-settings-path">
                    {iosIcloudDownloadsPath
                      ? form.language === "zh"
                        ? `已授权：${iosIcloudDownloadsPath}`
                        : `Authorized: ${iosIcloudDownloadsPath}`
                      : form.language === "zh"
                      ? "选择一次「iCloud云盘 → 下载」，后续收到下载目录文件自动直存"
                      : "Pick iCloud Drive → Downloads once for automatic silent saving"}
                  </div>
                </div>

                <div className="ios-icloud-settings-card" style={{ marginTop: 8 }}>
                  <div className="ios-icloud-settings-head">
                    <span className="ios-icloud-settings-title">
                      {form.language === "zh"
                        ? "iCloud云盘文档目录授权"
                        : "iCloud Documents Access"}
                    </span>
                    <button
                      className="btn btn-sm btn-primary btn-pill"
                      style={{ flexShrink: 0, whiteSpace: "nowrap" }}
                      onClick={handleBindIosIcloudDocuments}
                    >
                      <FolderOpen size={13} />{" "}
                      {iosIcloudDocumentsPath
                        ? form.language === "zh"
                          ? "重新选择"
                          : "Change"
                        : form.language === "zh"
                        ? "绑定目录"
                        : "Bind"}
                    </button>
                  </div>
                  <div className="field-hint-mini ios-icloud-settings-path">
                    {iosIcloudDocumentsPath
                      ? form.language === "zh"
                        ? `已授权：${iosIcloudDocumentsPath}`
                        : `Authorized: ${iosIcloudDocumentsPath}`
                      : form.language === "zh"
                      ? "选择一次「iCloud云盘 → 文稿」，后续收到默认目录文件自动直存"
                      : "Pick iCloud Drive → Documents once for direct Default Folder saving"}
                  </div>
                </div>
              </>
            )}

            <div className="toggle-stack" style={{ marginTop: 10 }}>
              <label className="checkbox-pill" title={t.settings.autoSyncClip}>
                <input
                  type="checkbox"
                  checked={autoSync}
                  onChange={(e) => setAutoSync(e.target.checked)}
                />
                <span>{compactText(t.settings.autoSyncClip)}</span>
              </label>

              <label
                className="checkbox-pill"
                style={{ marginTop: 6 }}
                title={t.settings.autoApplyClip}
              >
                <input
                  type="checkbox"
                  checked={autoApply}
                  onChange={(e) => setAutoApply(e.target.checked)}
                />
                <span>{compactText(t.settings.autoApplyClip)}</span>
              </label>
            </div>

            {/* v0.48.0 Item #1: Desktop File Picker Browser Mode (Built-in Unified vs System Native Option B) */}
            {!platform.is_mobile && (() => {
              const pickerTip = isZh
                ? "选择点击「选择文件 文件夹」按钮时使用的文件浏览器：\n• 内置统一浏览器（Windows / Linux 默认）：自研跨平台浏览器，可在同一个窗口内同时单选或多选文件与文件夹。\n• 系统原生浏览器（macOS 默认）：调用操作系统自带文件管理器。macOS 原生即可在同一窗口内混选文件与文件夹；受 Windows / Linux 系统对话框底层限制无法同窗混选，切换为此模式后点击按钮将弹出「选择文件 / 选择文件夹」两项快捷菜单，分别呼出系统原生弹窗。"
                : "Choose which file browser opens when clicking 'Select Files / Folders':\n• Built-in Unified Browser (Windows / Linux default): Custom dialog allowing simultaneous multi-selection of both files and folders in one window.\n• System Native Browser (macOS default): Uses the OS file dialog. macOS natively allows mixing files & folders in one dialog; due to Windows & Linux OS dialog limitations, clicking the button opens a 2-item quick menu ('Select Files' / 'Select Folders') to invoke each native OS dialog.";
              const curPickerMode: "builtin" | "system" =
                form.file_picker_mode === "system" || form.file_picker_mode === "builtin"
                  ? form.file_picker_mode
                  : platform.os === "macos"
                  ? "system"
                  : "builtin";
              return (
                <div className="form-row" style={{ marginTop: 10 }} title={pickerTip}>
                  <label>
                    <span>
                      {isZh ? "文件选择浏览器" : "File Picker Browser"}
                    </span>
                    <select
                      className="settings-select"
                      title={pickerTip}
                      value={curPickerMode}
                      onChange={(e) =>
                        setForm({
                          ...form,
                          file_picker_mode: e.target.value as "builtin" | "system",
                        })
                      }
                    >
                      <option value="builtin">
                        {compactText(
                          isZh
                            ? "内置统一浏览器（Win/Linux 默认，同窗混选文件与文件夹）"
                            : "Built-in Unified Browser (Win/Linux default, mix files & folders)"
                        )}
                      </option>
                      <option value="system">
                        {compactText(
                          isZh
                            ? "系统原生浏览器（macOS 默认；Win/Linux 弹出文件/文件夹菜单）"
                            : "System Native Browser (macOS default; Win/Linux 2-item menu)"
                        )}
                      </option>
                    </select>
                  </label>
                  {!isCompact && (
                    <p className="field-hint-mini" style={{ marginTop: 4 }}>
                      {isZh
                        ? "内置浏览器支持单窗口同时混选文件与文件夹；切为系统原生浏览器时，macOS 直接混选，Windows / Linux 因系统弹窗限制会弹出「选择文件 / 选择文件夹」两项快捷菜单。"
                        : "Built-in browser mixes files & folders in one window; System Native mixes directly on macOS and shows a 'Select Files / Select Folders' quick menu on Windows / Linux."}
                    </p>
                  )}
                </div>
              );
            })()}

            {/* v0.37.0 Item #8: Hide Offline Peers Toggle (Default: ON) */}
            <div
              className="toggle-switch-row"
              title={
                isZh
                  ? "开启后，隔空快传设备列表中自动隐藏已离线设备，仅显示当前在线设备（默认开启）"
                  : "Hide offline devices in the AirSync Connected Devices list (Default: ON)"
              }
              style={{
                marginTop: 10,
                display: "flex",
                alignItems: "center",
                justifyContent: "space-between",
                gap: 10,
                padding: "7px 10px",
                borderRadius: 9,
                background: "var(--bg-sunken)",
                border: "1px solid var(--border-subtle)",
              }}
            >
              <span style={{ fontSize: 12.5 }}>
                {isZh ? "隐藏离线设备" : "Hide Offline Devices"}
              </span>
              <span
                className={`ios-toggle ${
                  form.hide_offline_peers !== false ? "on" : ""
                }`}
                onClick={() =>
                  setForm({
                    ...form,
                    hide_offline_peers: form.hide_offline_peers === false,
                  })
                }
              >
                <span className="ios-toggle-knob" />
              </span>
            </div>

            {/* v0.38.0 Screenshot #1 Fix: Custom theme-matched stepper (zero ugly white native spin-button glare!) */}
            <div
              className="settings-num-row"
              title={
                isZh
                  ? "隔空快传列表最多显示的收发记录条数（桌面默认 20 条，手机默认 10 条；完整历史保存在本地历史收发记录文件中，可随时查看与导出）"
                  : "Maximum number of transfer history items shown in AirSync (Default: 20 Desktop / 10 Mobile; full history is always persisted to disk)"
              }
            >
              <span style={{ fontSize: 12.5 }}>
                {isZh
                  ? "收发记录最多显示条数"
                  : "Max Displayed History Items"}
              </span>
              {(() => {
                const curVal =
                  form.max_history_display ?? (platform.is_mobile ? 10 : 20);
                const applyVal = (next: number) =>
                  setForm({
                    ...form,
                    max_history_display: Math.max(5, Math.min(500, next)),
                  });
                return (
                  <div className="num-stepper-group">
                    <button
                      type="button"
                      className="num-stepper-btn"
                      aria-label="decrease"
                      onClick={() => applyVal(curVal - 5)}
                    >
                      <Minus size={13} />
                    </button>
                    <input
                      type="number"
                      className="themed-num-input"
                      min={5}
                      max={500}
                      step={5}
                      value={curVal}
                      onChange={(e) => {
                        const defVal = platform.is_mobile ? 10 : 20;
                        applyVal(Number(e.target.value) || defVal);
                      }}
                    />
                    <button
                      type="button"
                      className="num-stepper-btn"
                      aria-label="increase"
                      onClick={() => applyVal(curVal + 5)}
                    >
                      <Plus size={13} />
                    </button>
                  </div>
                );
              })()}
            </div>
              </div>
            )}
          </div>

          {/* Section 4.5: OCR Recognition Engine Settings (Hidden in CineeDrop flavor) */}
          {!IS_CINEEDROP && (
          <div className="settings-section">
            <button
              type="button"
              className="settings-section-toggle"
              title={
                isZh
                  ? "图转文字 (OCR) 识别引擎"
                  : "OCR Recognition Engine"
              }
              onClick={() => toggleSection("ocr")}
            >
              <h4>
                <ScanText size={15} />{" "}
                {isZh ? "图转文字识别引擎" : "OCR Recognition Engine"}
              </h4>
              <ChevronDown
                size={15}
                className={`settings-chevron ${
                  collapsedSections.ocr ? "collapsed" : ""
                }`}
              />
            </button>
            {!collapsedSections.ocr && (
              <div className="settings-section-body">
            <div className="engine-selector-bar" style={{ marginBottom: 8 }}>
              {ocrCaps?.native_offline_available && (
                <button
                  type="button"
                  title={t.ocr.nativeEngine}
                  className={`engine-chip ${ocrEngine === "native" ? "active" : ""}`}
                  onClick={() => setOcrEngine("native")}
                >
                  <Cpu size={14} /> {compactText(t.ocr.nativeEngine)}
                </button>
              )}
              <button
                type="button"
                title={t.ocr.wasmEngine}
                className={`engine-chip ${ocrEngine === "wasm" ? "active" : ""}`}
                onClick={() => setOcrEngine("wasm")}
              >
                <Globe size={14} /> {compactText(t.ocr.wasmEngine)}
              </button>
              <button
                type="button"
                title={t.ocr.aiEngine}
                className={`engine-chip ${ocrEngine === "ai" ? "active" : ""}`}
                onClick={() => setOcrEngine("ai")}
              >
                <Bot size={14} /> {compactText(t.ocr.aiEngine)}
              </button>
            </div>

            {ocrEngine === "wasm" &&
              (() => {
                const wasmZh = "中文+EN (chi_sim+eng)";
                const wasmEn = "English (eng)";
                const wasmTw = "繁中+EN (chi_tra+eng)";
                const wasmTip = `${wasmZh} / ${wasmEn} / ${wasmTw}`;
                return (
                  <label
                    style={{ display: "block", marginBottom: 4 }}
                    title={wasmTip}
                  >
                    <span style={{ fontSize: 12 }}>
                      {isZh ? "WASM 识别语言包" : "WASM Language Pack"}
                    </span>
                    <select
                      className="settings-select"
                      title={wasmTip}
                      value={ocrWasmLang}
                      onChange={(e) => setOcrWasmLang(e.target.value)}
                    >
                      <option value="chi_sim+eng">{compactText(wasmZh)}</option>
                      <option value="eng">{compactText(wasmEn)}</option>
                      <option value="chi_tra+eng">{compactText(wasmTw)}</option>
                    </select>
                  </label>
                );
              })()}

            {ocrEngine === "ai" && (
              <div className="ai-config-box">
                <div className="form-row-2col">
                  <label>
                    <span>OpenAI API Base URL</span>
                    <input
                      type="text"
                      placeholder="https://api.openai.com/v1"
                      value={aiCfg.apiBase}
                      onChange={(e) =>
                        setAiCfg({ ...aiCfg, apiBase: e.target.value })
                      }
                    />
                  </label>
                  <label>
                    <span>Vision Model</span>
                    <input
                      type="text"
                      placeholder="gpt-4o-mini / gemini-2.5-flash"
                      value={aiCfg.model}
                      onChange={(e) =>
                        setAiCfg({ ...aiCfg, model: e.target.value })
                      }
                    />
                  </label>
                </div>
                <label style={{ marginTop: 6, display: "block" }}>
                  <span>API Key</span>
                  <div className="settings-inline-row" style={{ marginTop: 4 }}>
                    <div className="passphrase-input-wrap" style={{ flex: 1 }}>
                      <input
                        type={showAiKey ? "text" : "password"}
                        placeholder="sk-..."
                        style={{ paddingLeft: 10 }}
                        value={aiCfg.apiKey}
                        onChange={(e) =>
                          setAiCfg({ ...aiCfg, apiKey: e.target.value })
                        }
                      />
                      <button
                        type="button"
                        className="passphrase-eye-btn"
                        title={
                          showAiKey
                            ? form.language === "zh"
                              ? "隐藏 API Key"
                              : "Hide API Key"
                            : form.language === "zh"
                            ? "显示 API Key"
                            : "Show API Key"
                        }
                        onClick={() => setShowAiKey((v) => !v)}
                      >
                        {showAiKey ? <EyeOff size={15} /> : <Eye size={15} />}
                      </button>
                    </div>
                    <button
                      type="button"
                      className="btn btn-sm btn-secondary"
                      disabled={testingAi}
                      onClick={async () => {
                        setTestingAi(true);
                        setAiTestMsg(null);
                        try {
                          const rawMsg = await ocrTestAiConnection({
                            apiBase: aiCfg.apiBase,
                            apiKey: aiCfg.apiKey,
                            model: aiCfg.model,
                          });
                          const displayMsg =
                            form.language === "en"
                              ? rawMsg
                                  .replace(/连接成功！模型\s*/g, "Connected! Model ")
                                  .replace(/\s*响应正常/g, " OK")
                              : rawMsg;
                          setAiTestMsg({ ok: true, text: displayMsg });
                          onToast(displayMsg, "success");
                        } catch (err) {
                          const em = String(err);
                          setAiTestMsg({ ok: false, text: em });
                          onToast(em, "error");
                        } finally {
                          setTestingAi(false);
                        }
                      }}
                    >
                      {testingAi ? (
                        <Loader2 size={13} className="spin" />
                      ) : (
                        <CheckCircle2 size={13} />
                      )}{" "}
                      {form.language === "zh" ? "测试连接" : "Test"}
                    </button>
                  </div>
                </label>
                {aiTestMsg && (
                  <p
                    className="field-hint-mini"
                    style={{
                      marginTop: 6,
                      color: aiTestMsg.ok ? "#34d399" : "#f87171",
                      wordBreak: "break-word",
                    }}
                  >
                    {aiTestMsg.text}
                  </p>
                )}
              </div>
            )}
              </div>
            )}
          </div>
          )}

          {/* Section 5: Cache Management (Collapsible — v0.44.0 Item #1 & Item #4 equal buttons) */}
          <div
            className="settings-section"
            title={
              isZh
                ? "统计并清理断片传输缓存、共享中转暂存文件与旧版残留分片（不会删除您的历史收发记录、白板画作与软件配置）"
                : "Calculate and clear temporary transfer piece caches & staged share files (preserves transfer history, whiteboard autosave, and settings)"
            }
          >
            <button
              type="button"
              className="settings-section-toggle"
              onClick={() => toggleSection("cache")}
            >
              <h4>
                <HardDrive size={15} />{" "}
                {isZh ? "缓存统计与清理" : "Cache Management"}
              </h4>
              <ChevronDown
                size={15}
                className={`settings-chevron ${
                  collapsedSections.cache ? "collapsed" : ""
                }`}
              />
            </button>
            {!collapsedSections.cache && (
              <div className="settings-section-body">
            <div className="cache-stats-box">
              <div className="cache-stats-meta">
                <strong>
                  {loadingCache
                    ? isZh
                      ? "正在计算缓存..."
                      : "Calculating cache..."
                    : isZh
                    ? `当前临时缓存：${formatCacheBytes(
                        cacheStats?.total_bytes ?? 0
                      )}（${cacheStats?.file_count ?? 0} 个文件）`
                    : `Temporary Cache: ${formatCacheBytes(
                        cacheStats?.total_bytes ?? 0
                      )} (${cacheStats?.file_count ?? 0} file(s))`}
                </strong>
                {!isCompact && (
                  <span>
                    {isZh
                      ? "包含分片续传缓存与待推送暂存文件；清理不会影响收发记录与白板涂鸦"
                      : "Includes resume pieces & staged upload cache; never deletes history or whiteboard"}
                  </span>
                )}
              </div>
              <div className="btn-group-equal-2">
                <button
                  type="button"
                  className="btn btn-sm btn-outline"
                  disabled={loadingCache}
                  onClick={refreshCacheStats}
                >
                  <RefreshCw size={13} />{" "}
                  {isZh ? "重新计算" : "Recalculate"}
                </button>
                <button
                  type="button"
                  className="btn btn-sm btn-outline"
                  disabled={clearingCache || (cacheStats?.file_count ?? 0) === 0}
                  onClick={handleClearCache}
                >
                  <Trash2 size={13} />{" "}
                  {clearingCache
                    ? isZh
                      ? "清理中..."
                      : "Clearing..."
                    : isZh
                    ? "清理缓存"
                    : "Clear Cache"}
                </button>
              </div>
            </div>
              </div>
            )}
          </div>

          {/* Section 6: Diagnostic Logs (Collapsible — v0.44.0 Item #1 & Item #4 equal buttons) */}
          <div className="settings-section" title={t.settings.logsDesc}>
            <button
              type="button"
              className="settings-section-toggle"
              title={t.settings.logsDesc}
              onClick={() => toggleSection("logs")}
            >
              <h4>
                <ScrollText size={15} /> {t.settings.logsSection}
              </h4>
              <ChevronDown
                size={15}
                className={`settings-chevron ${
                  collapsedSections.logs ? "collapsed" : ""
                }`}
              />
            </button>
            {!collapsedSections.logs && (
              <div className="settings-section-body">
            {!isCompact && (
              <p className="field-hint-mini" style={{ marginBottom: 8 }}>
                {t.settings.logsDesc}
              </p>
            )}
            <div className="btn-group-equal-2 logs-settings-btn-row">
              <button
                className="btn btn-sm btn-outline"
                onClick={handleOpenLogsModal}
              >
                <FileText size={13} /> {t.settings.viewLogsBtn}
              </button>
              <button
                className="btn btn-sm btn-outline"
                onClick={handleExportLogs}
              >
                <Download size={13} /> {t.settings.exportLogsBtn}
              </button>
            </div>
              </div>
            )}
          </div>
        </div>

        <div className="settings-modal-footer">
          <button className="btn btn-outline" onClick={handleCancelAndRevert}>
            <X size={15} /> {t.settings.cancel}
          </button>
          <button
            className="btn btn-primary"
            disabled={saving}
            onClick={handleSaveAll}
          >
            <CheckCircle2 size={15} />{" "}
            {saving ? t.settings.saving : t.settings.save}
          </button>
        </div>
      </div>

      {/* QR Code Modal (Desktop) */}
      {showQrModal && qrPortal && (
        <div
          className="modal-backdrop"
          onClick={(e) => {
            e.stopPropagation();
            setShowQrModal(false);
          }}
        >
          <div
            className="glass-card qr-modal-card"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="card-header-bar">
              <h3>
                <Smartphone size={18} className="accent-icon" /> {t.sync.qrBtn}
              </h3>
              <button
                className="btn btn-sm btn-ghost"
                onClick={() => setShowQrModal(false)}
              >
                <X size={16} />
              </button>
            </div>

            <div className="qr-modal-body">
              <div
                className="qr-svg-box"
                dangerouslySetInnerHTML={{ __html: qrPortal.svg_qr }}
              />
              <div className="qr-instructions">
                <p>
                  {form.language === "zh"
                    ? "同一互通 Wi-Fi 下手机相机扫码即可免安装收发；跨网段请使用「跨网加密口令互联」。"
                    : "Scan with your phone on the same Wi-Fi to transfer without an app, or use the Cross-Network Passphrase Room across different networks."}
                </p>
                <div className="qr-url-pill">
                  <code>{qrPortal.url}</code>
                  <button
                    className="btn btn-sm btn-outline"
                    onClick={async () => {
                      await copyTextToClipboard(qrPortal.url);
                      onToast("URL copied", "info");
                    }}
                  >
                    {t.sync.copy}
                  </button>
                </div>

                <div className="btn-group-equal-3" style={{ marginTop: 10 }}>
                  <button
                    className="btn btn-sm btn-secondary"
                    onClick={() => handleShareToPhonePortal("text")}
                  >
                    <ClipboardPaste size={14} /> Text
                  </button>
                  <button
                    className="btn btn-sm btn-secondary"
                    onClick={() => handleShareToPhonePortal("image")}
                  >
                    <ImageIcon size={14} /> Image
                  </button>
                  <button
                    className="btn btn-sm btn-primary"
                    onClick={() => handleShareToPhonePortal("file")}
                  >
                    <FileUp size={14} /> File
                  </button>
                </div>
              </div>
            </div>
          </div>
        </div>
      )}

      {/* Diagnostic Logs Modal (Item #4) */}
      {showLogsModal && (
        <div
          className="modal-backdrop"
          onClick={(e) => {
            e.stopPropagation();
            setShowLogsModal(false);
          }}
        >
          <div
            className="glass-card logs-modal-card"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="card-header-bar">
              <h3>
                <ScrollText size={17} className="accent-icon" />{" "}
                {t.settings.logsModalTitle} ({logs.length})
              </h3>
              <div className="logs-header-actions">
                <div className="btn-group-equal-3">
                  <button
                    className="btn btn-sm btn-outline"
                    onClick={handleOpenLogsModal}
                  >
                    <RefreshCw size={13} /> {t.sync.refreshBtn}
                  </button>
                  <button
                    className="btn btn-sm btn-outline"
                    onClick={handleExportLogs}
                  >
                    <Download size={13} /> {t.settings.exportLogsBtn}
                  </button>
                  <button
                    className="btn btn-sm btn-outline"
                    onClick={handleClearLogs}
                  >
                    <Trash2 size={13} /> {t.settings.clearLogsBtn}
                  </button>
                </div>
                <button
                  className="btn btn-sm btn-ghost modal-close-x-btn"
                  onClick={() => setShowLogsModal(false)}
                >
                  <X size={16} />
                </button>
              </div>
            </div>

            <div className="log-filter-bar">
              {(
                [
                  {
                    id: "all",
                    label: isZh ? "全部" : "All",
                    count: logs.length,
                  },
                  {
                    id: "toast",
                    label: isZh ? "弹窗提示" : "Toasts & Notices",
                    count: logs.filter(
                      (e) => e.module === "toast" || e.module === "notify"
                    ).length,
                  },
                  {
                    id: "network",
                    label: isZh ? "传输网络" : "Transfer & Network",
                    count: logs.filter((e) =>
                      [
                        "transfer",
                        "cloud_room",
                        "storage",
                        "intake",
                        "clipboard",
                      ].includes(e.module)
                    ).length,
                  },
                  {
                    id: "errors",
                    label: isZh ? "仅警告与报错" : "Warnings & Errors",
                    count: logs.filter(
                      (e) =>
                        e.level.toUpperCase() === "WARN" ||
                        e.level.toUpperCase() === "ERROR"
                    ).length,
                  },
                ] as const
              ).map((f) => (
                <button
                  key={f.id}
                  type="button"
                  className={`log-filter-pill ${
                    logFilter === f.id ? "active" : ""
                  }`}
                  onClick={() => setLogFilter(f.id)}
                >
                  {f.label} <span className="log-filter-cnt">{f.count}</span>
                </button>
              ))}
              {/* v0.43.0 Item #3: Ascending / Descending chronological sort pill */}
              <button
                type="button"
                className="log-filter-pill log-sort-pill"
                title={
                  isZh
                    ? logSortOrder === "desc"
                      ? "当前倒序（最新在前），点击切换正序"
                      : "当前正序（最早在前），点击切换倒序"
                    : logSortOrder === "desc"
                    ? "Newest first — click for oldest first"
                    : "Oldest first — click for newest first"
                }
                onClick={() =>
                  setLogSortOrder((prev) => (prev === "desc" ? "asc" : "desc"))
                }
              >
                {logSortOrder === "desc" ? (
                  <>
                    <ArrowDownWideNarrow size={12} />
                    <span>{isZh ? "倒序" : "Newest"}</span>
                  </>
                ) : (
                  <>
                    <ArrowUpNarrowWide size={12} />
                    <span>{isZh ? "正序" : "Oldest"}</span>
                  </>
                )}
              </button>
            </div>

            <div className="logs-scroll-box">
              {(() => {
                const filteredLogs = logs
                  .map((entry, seq) => ({ entry, seq }))
                  .filter(({ entry: e }) => {
                    if (logFilter === "all") return true;
                    if (logFilter === "toast") {
                      return e.module === "toast" || e.module === "notify";
                    }
                    if (logFilter === "network") {
                      return [
                        "transfer",
                        "cloud_room",
                        "storage",
                        "intake",
                        "clipboard",
                      ].includes(e.module);
                    }
                    return (
                      e.level.toUpperCase() === "WARN" ||
                      e.level.toUpperCase() === "ERROR"
                    );
                  })
                  .sort((a, b) => {
                    const cmp = a.entry.timestamp.localeCompare(
                      b.entry.timestamp
                    );
                    const diff = cmp !== 0 ? cmp : a.seq - b.seq;
                    return logSortOrder === "desc" ? -diff : diff;
                  });
                if (filteredLogs.length === 0) {
                  return (
                    <p className="muted-text" style={{ padding: 12 }}>
                      {t.settings.logsEmpty}
                    </p>
                  );
                }
                return filteredLogs.map(({ entry, seq }) => (
                  <div
                    key={`${entry.timestamp}-${seq}`}
                    className={`log-line log-${entry.level.toLowerCase()}`}
                  >
                    <div className="log-meta-row">
                      <span className="log-ts">{entry.timestamp}</span>
                      <span
                        className={`log-level-badge ${entry.level.toLowerCase()}`}
                      >
                        {entry.level}
                      </span>
                      <span className="log-mod">[{entry.module}]</span>
                    </div>
                    <span className="log-msg">{entry.message}</span>
                  </div>
                ));
              })()}
            </div>
          </div>
        </div>
      )}

      {/* Mobile Folder Picker Modal (Item #11) */}
      {showMobileDirPicker && (
        <div
          className="modal-backdrop"
          onClick={(e) => {
            e.stopPropagation();
            setShowMobileDirPicker(false);
          }}
        >
          <div
            className="glass-card mobile-dir-modal"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="card-header-bar">
              <h3>
                <FolderOpen size={17} className="accent-icon" />{" "}
                {t.settings.pickMobileDirTitle}
              </h3>
              <button
                className="btn btn-sm btn-ghost"
                onClick={() => setShowMobileDirPicker(false)}
              >
                <X size={16} />
              </button>
            </div>

            <div className="mobile-dir-list">
              {mobileDirs.map((d) => {
                const active = saveDir === d.path || saveDir === d.name;
                return (
                  <button
                    key={d.path}
                    className={`mobile-dir-row ${active ? "active" : ""}`}
                    onClick={() => {
                      setSaveDir(d.path);
                      setShowMobileDirPicker(false);
                    }}
                  >
                    <FolderOpen size={15} className="accent-icon" />
                    <div className="mobile-dir-meta">
                      <strong>{d.name}</strong>
                      <span>{d.path}</span>
                    </div>
                  </button>
                );
              })}
            </div>

            <div className="settings-inline-row" style={{ marginTop: 10 }}>
              <input
                type="text"
                style={{ flex: 1 }}
                placeholder={t.settings.newSubdirPlaceholder}
                value={newSubdirName}
                onChange={(e) => setNewSubdirName(e.target.value)}
                onKeyDown={(e) =>
                  e.key === "Enter" && handleCreateMobileSubdir()
                }
              />
              <button
                className="btn btn-sm btn-primary"
                onClick={handleCreateMobileSubdir}
              >
                <FolderPlus size={14} /> {t.settings.createAndUse}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>,
    document.body
  );
};
