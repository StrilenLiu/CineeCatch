import React, { useEffect, useRef, useState } from "react";
import {
  Camera,
  Check,
  ClipboardCheck,
  ClipboardPaste,
  Crop,
  Download,
  FolderOpen,
  Palette,
  ScanText,
  Send,
  Sparkles,
  Trash2,
  X,
} from "lucide-react";
import type {
  CaptureHistoryItem,
  LangCode,
  PlatformInfo,
} from "../types";
import {
  captureFullscreen,
  copyImageToClipboard,
  copyTextToClipboard,
  formatCineeCatchFilename,
  listMonitors,
  macosResetScreenCapturePermission,
  pickLocalImageAsDataUrl,
  readImageFromClipboard,
  saveImageWithDialog,
  startRegionCapture,
} from "../services/tauriBridge";
import { getText } from "../i18n";

interface CaptureHubViewProps {
  lang: LangCode;
  captureShortcut: string;
  hideMainDefault: boolean;
  onToggleHideMainOnCapture?: (next: boolean) => void;
  selectedMonitorId?: number | null;
  platform: PlatformInfo;
  shortcutCaptureReq?: { mode: "clip" | "full"; seq: number } | null;
  currentImage: string | null;
  history: CaptureHistoryItem[];
  onImageCaptured: (dataUrl: string, label: string) => void;
  onSelectHistoryImage: (dataUrl: string) => void;
  onDeleteHistoryItem: (id: string) => void;
  onClearHistory: () => void;
  onSendToWhiteboard: (dataUrl: string) => void;
  onSendToOcr: (dataUrl: string) => void;
  onSendToAirSync: (dataUrl: string) => void;
  onToast: (msg: string, kind?: "success" | "error" | "info") => void;
}

export const CaptureHubView: React.FC<CaptureHubViewProps> = ({
  lang,
  captureShortcut,
  hideMainDefault,
  onToggleHideMainOnCapture,
  selectedMonitorId,
  platform,
  shortcutCaptureReq,
  currentImage,
  history,
  onImageCaptured,
  onSelectHistoryImage,
  onDeleteHistoryItem,
  onClearHistory,
  onSendToWhiteboard,
  onSendToOcr,
  onSendToAirSync,
  onToast,
}) => {
  const t = getText(lang);
  const [selectedMonitor, setSelectedMonitor] = useState<number | null>(null);
  const [hideWindowOnCapture, setHideWindowOnCapture] =
    useState(hideMainDefault);
  const [busy, setBusy] = useState(false);
  const [macosPermNeeded, setMacosPermNeeded] = useState(false);
  const [iosShortcutName, setIosShortcutName] = useState<string>(() => {
    try {
      return localStorage.getItem("cineecatch_ios_shortcut_name") || "CineeCatch截屏";
    } catch {
      return "CineeCatch截屏";
    }
  });
  const [iosShortcutGuideOpen, setIosShortcutGuideOpen] = useState(false);

  const [previewCtxMenu, setPreviewCtxMenu] = useState<{
    x: number;
    y: number;
  } | null>(null);

  useEffect(() => {
    if (!previewCtxMenu) return;
    const close = () => setPreviewCtxMenu(null);
    window.addEventListener("click", close);
    window.addEventListener("scroll", close, true);
    return () => {
      window.removeEventListener("click", close);
      window.removeEventListener("scroll", close, true);
    };
  }, [previewCtxMenu]);

  // Mobile built-in touch drag-box region capture overlay (Item #5 & #7)
  const [mobileCropSrc, setMobileCropSrc] = useState<string | null>(null);
  const [mobileBox, setMobileBox] = useState<{
    x: number;
    y: number;
    w: number;
    h: number;
  } | null>(null);
  const mobileDragOriginRef = useRef<{ x: number; y: number } | null>(null);
  const mobileImgRef = useRef<HTMLImageElement | null>(null);

  const previewLongPressRef = useRef<number | null>(null);
  const clearPreviewLongPress = () => {
    if (previewLongPressRef.current) {
      window.clearTimeout(previewLongPressRef.current);
      previewLongPressRef.current = null;
    }
  };

  /** Instant mobile capture source (Clipboard -> Current Preview -> Clean Viewport Snapshot).
   *  NEVER opens HTML <input type="file"> 3-option sheet and NEVER hangs! (Item #5) */
  const resolveMobileCaptureSource = async (): Promise<string> => {
    try {
      const clipImg = await Promise.race([
        readImageFromClipboard(),
        new Promise<string>((_, rej) => setTimeout(() => rej("timeout"), 1200)),
      ]);
      if (clipImg) return clipImg;
    } catch {
      // No clipboard image or timed out
    }
    if (currentImage) return currentImage;

    const vw = Math.max(360, window.innerWidth);
    const vh = Math.max(640, window.innerHeight);
    const canvas = document.createElement("canvas");
    canvas.width = vw;
    canvas.height = vh;
    const ctx = canvas.getContext("2d");
    if (ctx) {
      const grad = ctx.createLinearGradient(0, 0, vw, vh);
      grad.addColorStop(0, "#0f172a");
      grad.addColorStop(1, "#1e1b4b");
      ctx.fillStyle = grad;
      ctx.fillRect(0, 0, vw, vh);
      ctx.fillStyle = "rgba(148,163,184,0.12)";
      for (let x = 24; x < vw; x += 24) {
        for (let y = 24; y < vh; y += 24) {
          ctx.beginPath();
          ctx.arc(x, y, 1.3, 0, Math.PI * 2);
          ctx.fill();
        }
      }
      ctx.fillStyle = "#e2e8f0";
      ctx.font = "600 17px -apple-system, BlinkMacSystemFont, sans-serif";
      ctx.textAlign = "center";
      ctx.fillText(
        lang === "zh" ? "CineeCatch 移动端画布" : "CineeCatch Mobile Canvas",
        vw / 2,
        vh / 2 - 8
      );
      ctx.fillStyle = "#94a3b8";
      ctx.font = "12.5px -apple-system, BlinkMacSystemFont, sans-serif";
      ctx.fillText(
        lang === "zh"
          ? "提示：可先系统截屏并复制，或点击「导入图像」载入相册截图"
          : "Tip: Copy a system screenshot or tap Import Image",
        vw / 2,
        vh / 2 + 18
      );
    }
    return canvas.toDataURL("image/png");
  };

  const handleConfirmMobileCrop = async () => {
    const imgEl = mobileImgRef.current;
    if (!imgEl || !mobileBox || mobileBox.w < 10 || mobileBox.h < 10) {
      onToast(
        lang === "zh" ? "请在屏幕上拖拽框选截取区域" : "Drag to draw a crop box first",
        "info"
      );
      return;
    }
    const rect = imgEl.getBoundingClientRect();
    const scaleX = imgEl.naturalWidth / Math.max(1, rect.width);
    const scaleY = imgEl.naturalHeight / Math.max(1, rect.height);
    const sx = Math.max(0, Math.round((mobileBox.x - rect.left) * scaleX));
    const sy = Math.max(0, Math.round((mobileBox.y - rect.top) * scaleY));
    const sw = Math.min(
      imgEl.naturalWidth - sx,
      Math.max(1, Math.round(mobileBox.w * scaleX))
    );
    const sh = Math.min(
      imgEl.naturalHeight - sy,
      Math.max(1, Math.round(mobileBox.h * scaleY))
    );
    if (sw < 4 || sh < 4) return;

    const out = document.createElement("canvas");
    out.width = sw;
    out.height = sh;
    const octx = out.getContext("2d");
    if (!octx) return;
    octx.drawImage(imgEl, sx, sy, sw, sh, 0, 0, sw, sh);
    const cropped = out.toDataURL("image/png");
    setMobileCropSrc(null);
    setMobileBox(null);
    onImageCaptured(
      cropped,
      lang === "zh" ? `区域截图 (${sw}×${sh})` : `Region (${sw}×${sh})`
    );
    await copyImageToClipboard(cropped).catch(() => {});
    onToast(
      lang === "zh" ? `已完成区域截图 (${sw}×${sh})` : `Cropped (${sw}×${sh})`,
      "success"
    );
  };

  // Context menu for Recent Captures (Right-click on Desktop / Long-press on Mobile)
  const [ctxMenu, setCtxMenu] = useState<{
    x: number;
    y: number;
    targetId: string;
  } | null>(null);
  const longPressTimerRef = useRef<number | null>(null);

  useEffect(() => {
    setHideWindowOnCapture(hideMainDefault);
  }, [hideMainDefault]);

  useEffect(() => {
    if (platform.supports_screen_capture) {
      listMonitors()
        .then((list) => {
          // Multi-display defaults to Merged Capture (-2); single-display defaults to Display 1 (Item #2)
          if (list.length > 1) {
            setSelectedMonitor(-2);
          } else {
            const primary = list.find((m) => m.is_primary) ?? list[0];
            if (primary) setSelectedMonitor(primary.id);
          }
        })
        .catch(() => {});
    }
  }, [platform.supports_screen_capture]);

  useEffect(() => {
    if (!ctxMenu) return;
    const close = () => setCtxMenu(null);
    window.addEventListener("click", close);
    window.addEventListener("scroll", close, true);
    return () => {
      window.removeEventListener("click", close);
      window.removeEventListener("scroll", close, true);
    };
  }, [ctxMenu]);

  const openContextMenuAt = (clientX: number, clientY: number, id: string) => {
    const x = Math.min(clientX, window.innerWidth - 176);
    const y = Math.min(clientY, window.innerHeight - 96);
    setCtxMenu({ x: Math.max(8, x), y: Math.max(8, y), targetId: id });
  };

  const handleTouchStartItem = (e: React.TouchEvent, id: string) => {
    const touch = e.touches[0];
    if (!touch) return;
    const cx = touch.clientX;
    const cy = touch.clientY;
    if (longPressTimerRef.current) {
      window.clearTimeout(longPressTimerRef.current);
    }
    longPressTimerRef.current = window.setTimeout(() => {
      openContextMenuAt(cx, cy, id);
    }, 460);
  };

  const clearLongPress = () => {
    if (longPressTimerRef.current) {
      window.clearTimeout(longPressTimerRef.current);
      longPressTimerRef.current = null;
    }
  };

  // Auto-handle iOS Shortcuts URL scheme (cineecatch://capture-clip | cineecatch://capture-full) (Item #1)
  useEffect(() => {
    if (!shortcutCaptureReq) return;
    let cancelled = false;
    (async () => {
      // Retry reading UIPasteboard up to 5 times (iOS 16+ Paste banner takes ~300-800ms before image is readable)
      let clipImg = "";
      for (let attempt = 0; attempt < 5; attempt++) {
        await new Promise((r) => setTimeout(r, attempt === 0 ? 220 : 300));
        if (cancelled) return;
        try {
          const got = await Promise.race([
            readImageFromClipboard(),
            new Promise<string>((_, rej) => setTimeout(() => rej("timeout"), 1500)),
          ]);
          if (got) {
            clipImg = got;
            break;
          }
        } catch {
          // retry
        }
      }
      if (cancelled) return;
      if (!clipImg) {
        onToast(
          lang === "zh"
            ? "未检测到剪贴板截图，请确认快捷指令包含「截屏 → 拷贝到剪贴板 → 打开 URL」"
            : "No screenshot in clipboard — ensure Shortcut runs Screenshot → Copy → Open URL",
          "info"
        );
        return;
      }
      if (shortcutCaptureReq.mode === "full") {
        onImageCaptured(
          clipImg,
          lang === "zh" ? "快捷指令全屏截图" : "Shortcut Fullscreen"
        );
        onToast(
          lang === "zh"
            ? "已通过快捷指令自动载入全屏截图"
            : "Loaded fullscreen screenshot via iOS Shortcuts",
          "success"
        );
      } else {
        const defW = Math.round(window.innerWidth * 0.76);
        const defH = Math.round(window.innerHeight * 0.44);
        setMobileBox({
          x: Math.round((window.innerWidth - defW) / 2),
          y: Math.round((window.innerHeight - defH) / 2),
          w: defW,
          h: defH,
        });
        setMobileCropSrc(clipImg);
        onToast(
          lang === "zh"
            ? "已通过快捷指令载入系统截图，请框选区域"
            : "Loaded screenshot via Shortcut — drag to crop",
          "success"
        );
      }
    })();
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [shortcutCaptureReq?.seq]);

  const launchIosShortcutCapture = (mode: "clip" | "full") => {
    const name = (iosShortcutName || "CineeCatch截屏").trim();
    const url = `shortcuts://run-shortcut?name=${encodeURIComponent(name)}&input=text&text=${mode}`;
    window.location.href = url;
  };

  const activeMonitor = selectedMonitorId ?? selectedMonitor;

  const handleRegionCapture = async () => {
    if (!platform.supports_screen_capture) {
      if (platform.os === "ios" && hideWindowOnCapture) {
        // Trigger iOS Shortcuts linkage to bypass iOS sandbox screen-capture limit! (Item #1)
        launchIosShortcutCapture("clip");
        return;
      }
      try {
        const src = await resolveMobileCaptureSource();
        if (!src) return;
        const defW = Math.round(window.innerWidth * 0.72);
        const defH = Math.round(window.innerHeight * 0.42);
        setMobileBox({
          x: Math.round((window.innerWidth - defW) / 2),
          y: Math.round((window.innerHeight - defH) / 2),
          w: defW,
          h: defH,
        });
        setMobileCropSrc(src);
      } catch (err) {
        onToast(String(err), "error");
      }
      return;
    }
    try {
      setMacosPermNeeded(false);
      await startRegionCapture(activeMonitor, hideWindowOnCapture);
    } catch (err) {
      const msg = String(err);
      if (msg.includes("[MACOS_SCREEN_PERM]")) {
        setMacosPermNeeded(true);
      }
      onToast(msg.replace("[MACOS_SCREEN_PERM]", "").trim(), "error");
    }
  };

  const handleFullCapture = async () => {
    if (!platform.supports_screen_capture) {
      if (platform.os === "ios" && hideWindowOnCapture) {
        launchIosShortcutCapture("full");
        return;
      }
      setBusy(true);
      try {
        const dataUrl = await resolveMobileCaptureSource();
        if (!dataUrl) return;
        await copyImageToClipboard(dataUrl).catch(() => {});
        onImageCaptured(
          dataUrl,
          lang === "zh" ? "全屏截图" : "Full Screenshot"
        );
        onToast(
          lang === "zh" ? "已载入全屏截图并写入剪贴板" : "Screenshot loaded & copied",
          "success"
        );
      } catch (err) {
        onToast(String(err), "error");
      } finally {
        setBusy(false);
      }
      return;
    }
    setBusy(true);
    try {
      setMacosPermNeeded(false);
      const snap = await captureFullscreen(
        activeMonitor,
        hideWindowOnCapture
      );
      await copyImageToClipboard(snap.image_base64);
      onImageCaptured(
        snap.image_base64,
        lang === "zh"
          ? `全屏截图 (${snap.width}×${snap.height})`
          : `Fullscreen (${snap.width}×${snap.height})`
      );
      onToast(
        lang === "zh"
          ? "已捕获全屏并写入内存剪贴板 (Ctrl+V 粘贴)"
          : "Captured fullscreen to clipboard (Ctrl+V to paste)",
        "success"
      );
    } catch (err) {
      const msg = String(err);
      if (msg.includes("[MACOS_SCREEN_PERM]")) {
        setMacosPermNeeded(true);
      }
      onToast(msg.replace("[MACOS_SCREEN_PERM]", "").trim(), "error");
    } finally {
      setBusy(false);
    }
  };

  const handlePasteFromClipboard = async () => {
    try {
      const dataUrl = await readImageFromClipboard();
      onImageCaptured(
        dataUrl,
        lang === "zh" ? "剪贴板图像" : "Clipboard Image"
      );
      onToast(
        lang === "zh" ? "已读取剪贴板图像" : "Loaded image from clipboard",
        "success"
      );
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleImportFile = async () => {
    try {
      const picked = await pickLocalImageAsDataUrl();
      if (!picked) return;
      onImageCaptured(picked.dataUrl, picked.name);
      onToast(
        lang === "zh"
          ? `已导入图像：${picked.name}`
          : `Imported image: ${picked.name}`,
        "success"
      );
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleCopyMemory = async () => {
    if (!currentImage) return;
    try {
      await copyImageToClipboard(currentImage);
      onToast(
        lang === "zh"
          ? "已写入内存剪贴板，可直接 Ctrl+V 粘贴"
          : "Copied to clipboard (Ctrl+V to paste)",
        "success"
      );
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleSaveDisk = async () => {
    if (!currentImage) return;
    try {
      const savedPath = await saveImageWithDialog(
        currentImage,
        formatCineeCatchFilename("Capture", "png")
      );
      if (savedPath) {
        onToast(
          lang === "zh"
            ? `已保存至：${savedPath}`
            : `Saved image: ${savedPath}`,
          "success"
        );
      }
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  return (
    <div className="panel-grid capture-layout">
      <section className="glass-card hero-capture-card">
        <div className="hero-header">
          <h2
            title={
              platform.supports_screen_capture
                ? t.capture.descDesktop
                : t.capture.descMobile
            }
          >
            <Sparkles size={18} className="accent-icon" /> {t.capture.title}
          </h2>

          {/* Show Hide-Window toggle on BOTH Desktop & Mobile (Item #4) */}
          <label
            className="toggle-switch-pill"
            title={t.capture.hideWindow}
          >
            <span>{t.capture.hideWindow}</span>
            <span
              className={`ios-toggle ${hideWindowOnCapture ? "on" : ""}`}
              onClick={() => {
                const next = !hideWindowOnCapture;
                setHideWindowOnCapture(next);
                onToggleHideMainOnCapture?.(next);
              }}
            >
              <span className="ios-toggle-knob" />
            </span>
          </label>
        </div>

        <div className="hero-actions-grid cols-4">
          <button
            className="btn btn-primary btn-lg"
            title={
              platform.supports_screen_capture
                ? `${t.capture.regionBtn} (${captureShortcut}) · ${t.capture.descDesktop}`
                : t.capture.descMobile
            }
            onClick={handleRegionCapture}
          >
            <Crop size={17} />
            <span>{t.capture.regionBtn}</span>
          </button>

          <button
            className="btn btn-secondary btn-lg"
            disabled={busy}
            onClick={handleFullCapture}
          >
            <Camera size={17} />
            <span>{busy ? t.capture.capturing : t.capture.fullBtn}</span>
          </button>

          <button
            className="btn btn-outline btn-lg compact-hide-btn"
            onClick={handlePasteFromClipboard}
          >
            <ClipboardPaste size={17} />
            <span>{t.capture.pasteBtn}</span>
          </button>

          <button
            className="btn btn-outline btn-lg compact-hide-btn"
            onClick={handleImportFile}
          >
            <FolderOpen size={17} />
            <span>{t.capture.importBtn}</span>
          </button>
        </div>

        {/* macOS Screen Recording Permission Reset Banner (Item #3) */}
        {platform.os === "macos" && macosPermNeeded && (
          <div className="retry-banner" style={{ marginTop: 10 }}>
            <div className="retry-info">
              <span>
                {lang === "zh"
                  ? "macOS 录屏权限受版本更新签名缓存影响未生效，点击右侧按钮一键重置并重新授权："
                  : "macOS Screen Recording permission needs reset after app upgrade:"}
              </span>
            </div>
            <button
              className="btn btn-sm btn-primary btn-pill"
              onClick={async () => {
                try {
                  const res = await macosResetScreenCapturePermission();
                  onToast(res, "info");
                } catch (e) {
                  onToast(String(e), "error");
                }
              }}
            >
              {lang === "zh" ? "重置录屏权限" : "Reset Permission"}
            </button>
          </div>
        )}

        {/* iOS Shortcuts Linkage Helper (v0.42.0 Item #17: concise single-line hint) */}
        {platform.os === "ios" && (
          <div className="ios-shortcut-helper" style={{ marginTop: 10 }}>
            <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8, flexWrap: "wrap" }}>
              <span className="muted-text" style={{ fontSize: 12 }}>
                {lang === "zh"
                  ? "全屏截图可使用iOS系统截屏快捷键"
                  : "Use iOS system screenshot shortcut for fullscreen capture"}
              </span>
              <div style={{ display: "flex", gap: 6 }}>
                <button
                  className="btn btn-sm btn-outline btn-pill"
                  onClick={() => setIosShortcutGuideOpen((v) => !v)}
                >
                  {iosShortcutGuideOpen
                    ? lang === "zh" ? "收起配置" : "Hide Setup"
                    : lang === "zh" ? "配置快捷指令" : "Setup Shortcut"}
                </button>
                <button
                  className="btn btn-sm btn-outline btn-pill"
                  onClick={() => launchIosShortcutCapture("clip")}
                >
                  {lang === "zh" ? "一键运行截屏" : "Run Shortcut"}
                </button>
              </div>
            </div>
            {iosShortcutGuideOpen && (
              <div className="ios-shortcut-guide-box" style={{ marginTop: 8, padding: "10px 12px", borderRadius: 10, background: "var(--bg-sunken)", border: "1px solid var(--border-subtle)", fontSize: 12, lineHeight: 1.6 }}>
                <div style={{ display: "flex", alignItems: "center", gap: 6, marginBottom: 6 }}>
                  <span>{lang === "zh" ? "快捷指令名称：" : "Shortcut Name:"}</span>
                  <input
                    type="text"
                    value={iosShortcutName}
                    onChange={(e) => {
                      setIosShortcutName(e.target.value);
                      try { localStorage.setItem("cineecatch_ios_shortcut_name", e.target.value); } catch { /* ignore */ }
                    }}
                    style={{ width: 140, padding: "2px 8px", borderRadius: 6, border: "1px solid var(--border-input)", background: "var(--bg-elevated)", color: "var(--text-primary)", fontSize: 12 }}
                  />
                </div>
                <div>
                  {lang === "zh" ? (
                    <>
                      1. 打开系统「快捷指令」App，新建名为 <strong>{iosShortcutName || "CineeCatch截屏"}</strong> 的指令；<br />
                      2. 依次添加 3 个操作：① <strong>等待 1 秒</strong>（可选）→ ② <strong>截屏</strong> → ③ <strong>拷贝到剪贴板</strong> → ④ <strong>打开 URL</strong>：<code>cineecatch://capture-clip</code>（或全屏 <code>cineecatch://capture-full</code>）；<br />
                      3. 可在「设置 → 辅助功能 → 触控 → 轻点背面」绑定该快捷指令，任意界面敲击背面两下即可直接截屏并回传妙捕！
                    </>
                  ) : (
                    <>
                      1. Open Apple Shortcuts and create <strong>{iosShortcutName || "CineeCatch截屏"}</strong>.<br />
                      2. Add actions: ① Wait 1s (optional) → ② Take Screenshot → ③ Copy to Clipboard → ④ Open URL <code>cineecatch://capture-clip</code> (or <code>cineecatch://capture-full</code>).<br />
                      3. Optional: bind to Settings → Accessibility → Touch → Back Tap for instant capture from any app!
                    </>
                  )}
                </div>
                <div style={{ display: "flex", gap: 6, marginTop: 8, flexWrap: "wrap" }}>
                  <button
                    className="btn btn-sm btn-outline btn-pill"
                    onClick={async () => {
                      await copyTextToClipboard("cineecatch://capture-clip");
                      onToast(lang === "zh" ? "已复制回调链接 cineecatch://capture-clip" : "Copied callback URL", "success");
                    }}
                  >
                    {lang === "zh" ? "复制区域回调 URL" : "Copy Clip URL"}
                  </button>
                  <button
                    className="btn btn-sm btn-outline btn-pill"
                    onClick={() => { window.location.href = "shortcuts://create-shortcut"; }}
                  >
                    {lang === "zh" ? "打开快捷指令 App" : "Open Shortcuts"}
                  </button>
                </div>
              </div>
            )}
          </div>
        )}
      </section>

      <section className="glass-card preview-stage-card">
        <div className="card-header-bar">
          <h3>{t.capture.previewTitle}</h3>
        </div>
        {currentImage && (
          <div className="preview-actions-centered">
            <button
              className="btn btn-sm btn-primary"
              onClick={handleCopyMemory}
            >
              <ClipboardCheck size={14} /> {t.capture.copyMem}
            </button>
            <button
              className="btn btn-sm btn-secondary"
              onClick={handleSaveDisk}
            >
              <Download size={14} /> {t.capture.saveFile}
            </button>
            <button
              className="btn btn-sm btn-outline"
              onClick={() => onSendToWhiteboard(currentImage)}
            >
              <Palette size={14} /> {t.capture.toBoard}
            </button>
            <button
              className="btn btn-sm btn-outline"
              onClick={() => onSendToOcr(currentImage)}
            >
              <ScanText size={14} /> {t.capture.toOcr}
            </button>
            <button
              className="btn btn-sm btn-outline"
              onClick={() => onSendToAirSync(currentImage)}
            >
              <Send size={14} /> {t.capture.toSync}
            </button>
          </div>
        )}

        <div
          className="preview-viewport"
          onContextMenu={(e) => {
            e.preventDefault();
            e.stopPropagation();
            setPreviewCtxMenu({
              x: Math.max(8, Math.min(e.clientX, window.innerWidth - 186)),
              y: Math.max(8, Math.min(e.clientY, window.innerHeight - 340)),
            });
          }}
          onTouchStart={(e) => {
            const touch = e.touches[0];
            if (!touch) return;
            clearPreviewLongPress();
            const cx = touch.clientX;
            const cy = touch.clientY;
            previewLongPressRef.current = window.setTimeout(() => {
              setPreviewCtxMenu({
                x: Math.max(8, Math.min(cx, window.innerWidth - 186)),
                y: Math.max(8, Math.min(cy, window.innerHeight - 340)),
              });
            }, 500);
          }}
          onTouchEnd={clearPreviewLongPress}
          onTouchMove={clearPreviewLongPress}
          onTouchCancel={clearPreviewLongPress}
        >
          {currentImage ? (
            <img
              src={currentImage}
              alt="Captured preview"
              className="preview-img"
            />
          ) : (
            <div
              className="empty-placeholder"
              title={
                platform.supports_screen_capture
                  ? t.capture.emptyHintDesktop
                  : t.capture.emptyHintMobile
              }
            >
              <Crop size={40} strokeWidth={1.4} />
              <p>{t.capture.emptyTitle}</p>
            </div>
          )}
        </div>

        {history.length > 0 && (
          <div
            className="history-strip-block"
            title={`${t.capture.recent} (${history.length})`}
          >
            <div className="strip-header-line">
              <span className="strip-title">
                {t.capture.recent} ({history.length})
              </span>
            </div>
            <div className="thumb-list">
              {history.map((item) => (
                <button
                  key={item.id}
                  className={`thumb-card ${
                    currentImage === item.image_base64 ? "active" : ""
                  }`}
                  onClick={() => onSelectHistoryImage(item.image_base64)}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    openContextMenuAt(e.clientX, e.clientY, item.id);
                  }}
                  onTouchStart={(e) => handleTouchStartItem(e, item.id)}
                  onTouchEnd={clearLongPress}
                  onTouchMove={clearLongPress}
                  onTouchCancel={clearLongPress}
                  title={`${item.label} · ${item.timestamp}`}
                >
                  <img src={item.image_base64} alt={item.label} />
                  <span>{item.timestamp}</span>
                </button>
              ))}
            </div>
          </div>
        )}
      </section>

      {/* Mobile Touch Drag-Box Region Capture Overlay (Item #7) */}
      {mobileCropSrc && (
        <div
          className="mobile-crop-overlay"
          onPointerDown={(e) => {
            if ((e.target as HTMLElement).closest(".mobile-crop-bar")) return;
            mobileDragOriginRef.current = { x: e.clientX, y: e.clientY };
            setMobileBox({ x: e.clientX, y: e.clientY, w: 0, h: 0 });
          }}
          onPointerMove={(e) => {
            const origin = mobileDragOriginRef.current;
            if (!origin) return;
            const x = Math.min(origin.x, e.clientX);
            const y = Math.min(origin.y, e.clientY);
            const w = Math.abs(e.clientX - origin.x);
            const h = Math.abs(e.clientY - origin.y);
            setMobileBox({ x, y, w, h });
          }}
          onPointerUp={() => {
            mobileDragOriginRef.current = null;
          }}
        >
          <img
            ref={mobileImgRef}
            src={mobileCropSrc}
            alt="Mobile capture canvas"
            className="mobile-crop-bg-img"
            draggable={false}
          />
          <div className="mobile-crop-hint">
            {lang === "zh"
              ? "手指在屏幕上拖拽画框选取截图区域"
              : "Drag on screen to draw crop box"}
          </div>
          {mobileBox && mobileBox.w > 4 && mobileBox.h > 4 && (
            <div
              className="mobile-crop-selection"
              style={{
                left: mobileBox.x,
                top: mobileBox.y,
                width: mobileBox.w,
                height: mobileBox.h,
              }}
            >
              <span className="mobile-crop-dim">
                {Math.round(mobileBox.w)} × {Math.round(mobileBox.h)}
              </span>
            </div>
          )}
          <div className="mobile-crop-bar">
            <button
              className="btn btn-sm btn-outline"
              onClick={() => {
                setMobileCropSrc(null);
                setMobileBox(null);
              }}
            >
              <X size={15} /> {lang === "zh" ? "取消" : "Cancel"}
            </button>
            <button
              className="btn btn-sm btn-primary"
              disabled={!mobileBox || mobileBox.w < 10 || mobileBox.h < 10}
              onClick={handleConfirmMobileCrop}
            >
              <Check size={15} /> {lang === "zh" ? "确认截取" : "Capture"}
            </button>
          </div>
        </div>
      )}

      {/* Preview Right-Click Context Menu (works BOTH when empty & with image! Items #4 & #20) */}
      {previewCtxMenu && (
        <div
          className="floating-context-menu"
          style={{ left: previewCtxMenu.x, top: previewCtxMenu.y }}
          onClick={(e) => e.stopPropagation()}
        >
          <button
            className="ctx-menu-item"
            onClick={() => {
              setPreviewCtxMenu(null);
              handleRegionCapture();
            }}
          >
            <Crop size={14} /> {t.capture.regionBtn}
          </button>
          <button
            className="ctx-menu-item"
            onClick={() => {
              setPreviewCtxMenu(null);
              handleFullCapture();
            }}
          >
            <Camera size={14} /> {t.capture.fullBtn}
          </button>
          <button
            className="ctx-menu-item"
            onClick={() => {
              setPreviewCtxMenu(null);
              handlePasteFromClipboard();
            }}
          >
            <ClipboardPaste size={14} /> {t.capture.pasteBtn}
          </button>
          <button
            className="ctx-menu-item"
            onClick={() => {
              setPreviewCtxMenu(null);
              handleImportFile();
            }}
          >
            <FolderOpen size={14} /> {t.capture.importBtn}
          </button>

          {currentImage && (
            <>
              <div className="ctx-menu-divider" />
              <button
                className="ctx-menu-item"
                onClick={() => {
                  setPreviewCtxMenu(null);
                  handleCopyMemory();
                }}
              >
                <ClipboardCheck size={14} /> {t.capture.copyMem}
              </button>
              <button
                className="ctx-menu-item"
                onClick={() => {
                  setPreviewCtxMenu(null);
                  handleSaveDisk();
                }}
              >
                <Download size={14} /> {t.capture.saveFile}
              </button>
              <button
                className="ctx-menu-item"
                onClick={() => {
                  setPreviewCtxMenu(null);
                  onSendToWhiteboard(currentImage);
                }}
              >
                <Palette size={14} /> {t.capture.toBoard}
              </button>
              <button
                className="ctx-menu-item"
                onClick={() => {
                  setPreviewCtxMenu(null);
                  onSendToOcr(currentImage);
                }}
              >
                <ScanText size={14} /> {t.capture.toOcr}
              </button>
              <button
                className="ctx-menu-item"
                onClick={() => {
                  setPreviewCtxMenu(null);
                  onSendToAirSync(currentImage);
                }}
              >
                <Send size={14} /> {t.capture.toSync}
              </button>
            </>
          )}
        </div>
      )}

      {ctxMenu && (
        <div
          className="floating-context-menu"
          style={{ left: ctxMenu.x, top: ctxMenu.y }}
          onClick={(e) => e.stopPropagation()}
        >
          <button
            className="ctx-menu-item"
            onClick={() => {
              onDeleteHistoryItem(ctxMenu.targetId);
              setCtxMenu(null);
            }}
          >
            <Trash2 size={14} /> {t.common.ctxDeleteOne}
          </button>
          <button
            className="ctx-menu-item danger"
            onClick={() => {
              onClearHistory();
              setCtxMenu(null);
            }}
          >
            <Trash2 size={14} /> {t.common.ctxClearAll}
          </button>
        </div>
      )}
    </div>
  );
};
