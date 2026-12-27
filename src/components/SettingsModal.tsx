import React, { useEffect, useState } from "react";
import {
  ArrowLeftRight,
  Bot,
  CheckCircle2,
  ClipboardPaste,
  Cpu,
  Download,
  Eye,
  EyeOff,
  FileText,
  FileUp,
  FolderOpen,
  FolderPlus,
  Globe,
  Image as ImageIcon,
  KeyRound,
  Keyboard,
  Link2Off,
  Loader2,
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
  AppSettings,
  BoardBackground,
  CloudRoomStatus,
  LangCode,
  LocalDeviceProfile,
  LogEntry,
  MonitorInfo,
  OcrCapabilities,
  PlatformInfo,
  QrPortalInfo,
  ThemeMode,
} from "../types";
import {
  clearAppLogs,
  cloudGetStatus,
  cloudJoinRoom,
  cloudLeaveRoom,
  copyTextToClipboard,
  exportAppLogsText,
  getAppLogs,
  getOcrCapabilities,
  iosGetIcloudDownloadsBookmark,
  iosPickFolderWithBookmark,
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

  // Diagnostic Logs Viewer modal (Item #4)
  const [showLogsModal, setShowLogsModal] = useState(false);
  const [logs, setLogs] = useState<LogEntry[]>([]);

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
  // Mobile (iOS/Android) has no mouse hover tooltips, so always keep inline descriptive text visible on mobile!
  const isCompact =
    !platform.is_mobile && (form.ui_mode || "compact") === "compact";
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
    // Always re-mask room passphrase & AI API Key when reopening Settings
    setShowPassphrase(false);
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
    if (platform.supports_screen_capture) {
      listMonitors()
        .then((ms) => setMonitors(ms))
        .catch(() => {});
    }
    if (platform.os === "ios") {
      iosGetIcloudDownloadsBookmark()
        .then((p) => setIosIcloudDownloadsPath(p))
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

  return (
    <div className="modal-backdrop">
      <div
        className="glass-card settings-modal-card"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="card-header-bar settings-modal-header">
          <h3>
            <Settings size={18} className="accent-icon" /> {t.settings.title}{" "}
            (v0.34.0)
          </h3>
        </div>

        <div className="settings-modal-body">
          {/* Section 1: Device Pairing & Cross-Network Connection (Moved from AirSyncView per Item #2) */}
          <div className="settings-section">
            <h4>
              <ShieldCheck size={15} /> {t.settings.connectSection}
            </h4>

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

              <div className="settings-inline-row">
                <div className="passphrase-input-wrap" style={{ flex: 1 }}>
                  <KeyRound size={14} className="key-icon" />
                  <input
                    type={showPassphrase ? "text" : "password"}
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
                  <>
                    <button
                      className="btn btn-sm btn-secondary"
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
                  </>
                ) : (
                  <button
                    className="btn btn-sm btn-primary"
                    disabled={joiningRoom}
                    onClick={handleJoinCloudRoom}
                  >
                    <Globe size={13} /> {t.sync.joinBtn}
                  </button>
                )}
              </div>

              {/* v0.33.0 Item #4: LAN-Only Privacy Switch — Compact Mode hides (禁用公网中转) and puts it as FIRST LINE of hover tooltip! */}
              {(() => {
                const lanOnlyFullLabel = isZh
                  ? "仅限局域网直连（禁用公网中转）"
                  : "LAN-Only Direct Mode (Disable Public Relay)";
                const lanOnlyTooltip = isZh
                  ? "禁用公网中转\n同局域网直传（不限大小）：同网段优先自动直连，文件内容不经过任何公网中转站且不设大小上限（仅检测 FAT32 及以下分区 4GB 上限）。\n跨公网中转说明（关闭此开关时启用）：跨公网 >128KB 文件会在本地用 PBKDF2-HMAC-SHA256 + 每文件独立随机密钥 + AES-256-GCM 端到端加密分片后经免费临时节点（temp.sh / tmpfiles.org / litterbox，上限 2GB、过期自动销毁）中转，第三方仅见乱码密文与传输元数据，看不到文件名和内容。涉密或企业内网文件建议开启此开关彻底禁止公网中转。"
                  : "Disable Public Relay\nUnlimited LAN Direct: Same-LAN transfers stream directly with zero public relay traffic and no file-size cap (only guarding against the 4 GB FAT32 partition limit).\nPublic Relay Transparency (when OFF): Cross-network transfers >128 KB are encrypted locally with PBKDF2-HMAC-SHA256 + per-file random key + AES-256-GCM into temporary auto-expiring public relays (temp.sh / tmpfiles.org / litterbox, up to 2 GB). Relays see only opaque ciphertext and transport metadata—never filenames or content. Enable LAN-Only Mode above to strictly block all public relay uploads for confidential/intranet files.";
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
                    {!isCompact && (
                      <div className="relay-privacy-notes">
                        {platform.is_mobile &&
                        (form.ui_mode || "compact") === "compact" ? (
                          isZh ? (
                            <>
                              <p>
                                • 同局域网直传不限大小（仅受 FAT32 4GB 限制）。
                              </p>
                              <p>
                                • 开启后禁用公网加密中转（跨公网上限 2GB），涉密场景推荐开启。
                              </p>
                            </>
                          ) : (
                            <>
                              <p>
                                • Same-LAN direct transfer has no size cap (FAT32 4 GB limit only).
                              </p>
                              <p>
                                • Enable to block encrypted public relays (2 GB cap) for confidential files.
                              </p>
                            </>
                          )
                        ) : isZh ? (
                          <>
                            <p>
                              <strong>• 同局域网直传（不限大小）</strong>：同一局域网下优先自动直连（正向推送 / 反向拉取），文件内容<strong>不经过任何公网中转站</strong>且不设单文件大小上限（仅当目标目录所在分区为 FAT32 及以下时检测并提示 4GB 上限）。
                            </p>
                            <p>
                              <strong>• 跨公网中转说明（关闭此开关时启用）</strong>：跨公网传输 &gt;128KB 文件会先在本地使用{" "}
                              <strong>PBKDF2-HMAC-SHA256 + 每文件独立随机密钥 + AES-256-GCM</strong>{" "}
                              端到端加密分片，再经公共免费临时节点（<code>temp.sh</code> /{" "}
                              <code>tmpfiles.org</code> / <code>litterbox</code>，单文件上限 2GB、过期自动销毁）中转；第三方节点仅见随机乱码密文与传输元数据（IP/大小/时间），<strong>无法看到文件名与内容</strong>。建议使用 12 位以上复杂口令；若传输公司涉密或严禁出内网文件，请开启上方开关彻底禁止公网中转。
                            </p>
                          </>
                        ) : (
                          <>
                            <p>
                              <strong>• Unlimited LAN Direct</strong>: Devices on the same LAN transfer directly (forward push / reverse pull) without touching any public file relay and with <strong>no file-size cap</strong> (only guarding against the 4 GB FAT32 partition limit).
                            </p>
                            <p>
                              <strong>• Public Relay Transparency (when OFF)</strong>: Cross-network transfers &gt;128 KB are encrypted locally with{" "}
                              <strong>PBKDF2-HMAC-SHA256 + per-file random key + AES-256-GCM</strong>{" "}
                              and streamed through auto-expiring public temporary relays (<code>temp.sh</code> /{" "}
                              <code>tmpfiles.org</code> / <code>litterbox</code>, up to 2 GB). Relays see only opaque ciphertext and transport metadata—never filenames or content. Use a strong 12+ char passphrase, or turn ON LAN-Only Mode above to block all public relay uploads for confidential/intranet files.
                            </p>
                          </>
                        )}
                      </div>
                    )}
                  </div>
                );
              })()}
            </div>

            {/* 1B: Local Device & LAN IP + QR Portal */}
            <div className="settings-connect-card" style={{ marginTop: 8 }}>
              <div className="settings-lan-bar">
                <div className="device-identity">
                  <Radio size={14} className="accent-icon" />
                  <span className="compact-node-info">
                    {t.sync.localLabel}:{" "}
                    <strong>{profile?.device_name || "--"}</strong> ·{" "}
                    {t.sync.lanIpLabel}:{" "}
                    <code>
                      {profile
                        ? `${profile.local_ip}:${profile.http_port}`
                        : "--"}
                    </code>
                  </span>
                </div>
                <div className="action-btn-group">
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
                  className="btn btn-sm btn-secondary"
                  onClick={handleAddManualPeer}
                >
                  <Plus size={14} /> {t.sync.connectBtn}
                </button>
              </div>
            </div>
          </div>

          {/* Section 2: Live Language & Theme + Window Behavior */}
          <div className="settings-section">
            <h4
              title={
                isZh
                  ? "语言与主题实时预览\n配置界面语言、主题风格、界面模式、关闭行为及开机启动偏好"
                  : "Live Preview\nConfigure interface language, theme, interface mode, close behavior, and startup options"
              }
            >
              <Palette size={15} /> {compactText(t.settings.generalSection)}
            </h4>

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

          {/* Section 3: Capture & Whiteboard Defaults */}
          <div className="settings-section">
            <h4>
              <Keyboard size={15} /> {t.settings.captureSection}
            </h4>
            <div className="form-row-2col">
              {platform.supports_screen_capture &&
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
                          selectedMonitorId ??
                          (monitors.length > 1 ? -2 : monitors[0]?.id ?? "")
                        }
                        onChange={(e) =>
                          onSelectMonitorId?.(Number(e.target.value))
                        }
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

              {platform.supports_global_shortcut &&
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

            {platform.supports_screen_capture && (
              <label
                className="checkbox-pill"
                style={{ marginTop: 8 }}
                title={t.settings.hideMainOnCap}
              >
                <input
                  type="checkbox"
                  checked={form.hide_main_on_capture}
                  onChange={(e) =>
                    setForm({ ...form, hide_main_on_capture: e.target.checked })
                  }
                />
                <span>{compactText(t.settings.hideMainOnCap)}</span>
              </label>
            )}
          </div>

          {/* Section 4: AirSync Preferences & Save Directory (Desktop & Mobile "保存目录" picker!) */}
          <div className="settings-section">
            <h4>
              <Globe size={15} /> {t.settings.syncSection}
            </h4>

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
                const relayHiveWss = "HiveMQ Global WSS (8884)";
                const relayTip = `${relayEmqxTls}\n${relayEmqxWss}\n${relayHiveWss}`;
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

            {/* iOS One-Time Security-Scoped Bookmark for Silent iCloud Drive -> Downloads writes (Items #2 & #6) */}
            {platform.os === "ios" && (
              <div
                style={{
                  marginTop: 10,
                  padding: "8px 10px",
                  borderRadius: 9,
                  background: "var(--bg-sunken)",
                  border: "1px solid var(--border-subtle)",
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "space-between",
                  gap: 8,
                  flexWrap: "wrap",
                }}
              >
                <div style={{ flex: 1, minWidth: 160 }}>
                  <div style={{ fontSize: 12.5, fontWeight: 600 }}>
                    {form.language === "zh"
                      ? "iCloud 云盘「下载」目录授权"
                      : "iCloud Drive Downloads Access"}
                  </div>
                  <div className="field-hint-mini" style={{ marginTop: 2 }}>
                    {iosIcloudDownloadsPath
                      ? form.language === "zh"
                        ? `已授权：${iosIcloudDownloadsPath}`
                        : `Authorized: ${iosIcloudDownloadsPath}`
                      : form.language === "zh"
                      ? "点击右侧按钮选择一次「iCloud 云盘 → 下载」，后续收到「下载目录」文件将全自动静默存入"
                      : "Pick iCloud Drive → Downloads once for automatic silent saving"}
                  </div>
                </div>
                <button
                  className="btn btn-sm btn-primary btn-pill"
                  onClick={handleBindIosIcloudDownloads}
                >
                  <FolderOpen size={13} />{" "}
                  {iosIcloudDownloadsPath
                    ? form.language === "zh"
                      ? "重新选择"
                      : "Change"
                    : form.language === "zh"
                    ? "绑定 iCloud 下载"
                    : "Bind iCloud Downloads"}
                </button>
              </div>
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
          </div>

          {/* Section 4.5: OCR Recognition Engine Settings (v0.33.0 Item #8: ZH removes (OCR) into hover tooltip) */}
          <div className="settings-section">
            <h4
              title={
                isZh
                  ? "图转文字 (OCR) 识别引擎"
                  : "OCR Recognition Engine"
              }
            >
              <ScanText size={15} />{" "}
              {isZh ? "图转文字识别引擎" : "OCR Recognition Engine"}
            </h4>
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

          {/* Section 5: Diagnostic Logs (View & Export Logs, v0.33.0 Item #2: hide desc in compact mode into hover tooltip) */}
          <div className="settings-section" title={t.settings.logsDesc}>
            <h4 title={t.settings.logsDesc}>
              <ScrollText size={15} /> {t.settings.logsSection}
            </h4>
            {!isCompact && (
              <p className="field-hint-mini" style={{ marginBottom: 8 }}>
                {t.settings.logsDesc}
              </p>
            )}
            <div className="action-btn-group">
              <button
                className="btn btn-sm btn-secondary"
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

                <div className="action-btn-group" style={{ marginTop: 10 }}>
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
              <div className="action-btn-group">
                <button
                  className="btn btn-sm btn-outline"
                  onClick={handleOpenLogsModal}
                >
                  <RefreshCw size={13} /> {t.sync.refreshBtn}
                </button>
                <button
                  className="btn btn-sm btn-secondary"
                  onClick={handleExportLogs}
                >
                  <Download size={13} /> {t.settings.exportLogsBtn}
                </button>
                <button
                  className="btn btn-sm btn-ghost"
                  onClick={handleClearLogs}
                >
                  <Trash2 size={13} /> {t.settings.clearLogsBtn}
                </button>
                <button
                  className="btn btn-sm btn-ghost"
                  onClick={() => setShowLogsModal(false)}
                >
                  <X size={16} />
                </button>
              </div>
            </div>

            <div className="logs-scroll-box">
              {logs.length === 0 ? (
                <p className="muted-text" style={{ padding: 12 }}>
                  {t.settings.logsEmpty}
                </p>
              ) : (
                logs.map((entry, idx) => (
                  <div
                    key={`${entry.timestamp}-${idx}`}
                    className={`log-line log-${entry.level.toLowerCase()}`}
                  >
                    <span className="log-ts">{entry.timestamp}</span>
                    <span
                      className={`log-level-badge ${entry.level.toLowerCase()}`}
                    >
                      {entry.level}
                    </span>
                    <span className="log-mod">[{entry.module}]</span>
                    <span className="log-msg">{entry.message}</span>
                  </div>
                ))
              )}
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
    </div>
  );
};
