import React, { useEffect, useRef, useState } from "react";
import {
  Camera,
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
} from "lucide-react";
import type {
  CaptureHistoryItem,
  LangCode,
  PlatformInfo,
} from "../types";
import {
  captureFullscreen,
  copyImageToClipboard,
  formatCineeCatchFilename,
  listMonitors,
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
  selectedMonitorId?: number | null;
  platform: PlatformInfo;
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
  selectedMonitorId,
  platform,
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
          const primary = list.find((m) => m.is_primary) ?? list[0];
          if (primary) setSelectedMonitor(primary.id);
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

  const activeMonitor = selectedMonitorId ?? selectedMonitor;

  const handleRegionCapture = async () => {
    if (!platform.supports_screen_capture) {
      // Mobile: pick a screenshot/photo or send current image to Whiteboard for region annotation
      if (currentImage) {
        onSendToWhiteboard(currentImage);
        onToast(
          lang === "zh"
            ? "已进入白板标注（移动端系统不支持跨应用截屏，可先系统截屏再导入）"
            : "Opened in Whiteboard (mobile OS restricts cross-app screen capture)",
          "info"
        );
        return;
      }
      const picked = await pickLocalImageAsDataUrl();
      if (picked) {
        onImageCaptured(picked.dataUrl, picked.name);
        onSendToWhiteboard(picked.dataUrl);
      }
      return;
    }
    try {
      await startRegionCapture(activeMonitor, hideWindowOnCapture);
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleFullCapture = async () => {
    if (!platform.supports_screen_capture) {
      // Mobile: try clipboard screenshot first, otherwise open photo picker for latest system screenshot
      try {
        const dataUrl = await readImageFromClipboard();
        onImageCaptured(
          dataUrl,
          lang === "zh" ? "系统截图" : "System Screenshot"
        );
        onToast(
          lang === "zh"
            ? "已捕获剪贴板中的系统截图"
            : "Loaded screenshot from clipboard",
          "success"
        );
        return;
      } catch {
        const picked = await pickLocalImageAsDataUrl();
        if (picked) {
          onImageCaptured(picked.dataUrl, picked.name);
          onToast(
            lang === "zh"
              ? `已载入截图：${picked.name}`
              : `Loaded screenshot: ${picked.name}`,
            "success"
          );
        } else {
          onToast(
            lang === "zh"
              ? "移动端受系统限制无法跨应用截屏，请先使用手机系统截屏后再导入"
              : "Mobile OS restricts cross-app capture; take a system screenshot then import",
            "info"
          );
        }
        return;
      }
    }
    setBusy(true);
    try {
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
      onToast(String(err), "error");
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

          {platform.supports_screen_capture && (
            <label
              className="toggle-switch-pill"
              title={t.capture.hideWindow}
            >
              <span>{t.capture.hideWindow}</span>
              <span
                className={`ios-toggle ${hideWindowOnCapture ? "on" : ""}`}
                onClick={() => setHideWindowOnCapture((v) => !v)}
              >
                <span className="ios-toggle-knob" />
              </span>
            </label>
          )}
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
            className="btn btn-outline btn-lg"
            onClick={handlePasteFromClipboard}
          >
            <ClipboardPaste size={17} />
            <span>{t.capture.pasteBtn}</span>
          </button>

          <button className="btn btn-outline btn-lg" onClick={handleImportFile}>
            <FolderOpen size={17} />
            <span>{t.capture.importBtn}</span>
          </button>
        </div>
      </section>

      <section className="glass-card preview-stage-card">
        <div className="card-header-bar">
          <h3>{t.capture.previewTitle}</h3>
          {currentImage && (
            <div className="action-btn-group">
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
        </div>

        <div className="preview-viewport">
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
          <div className="history-strip-block">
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
