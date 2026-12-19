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

  // Mobile built-in touch drag-box region capture overlay (Item #7)
  const [mobileCropSrc, setMobileCropSrc] = useState<string | null>(null);
  const [mobileBox, setMobileBox] = useState<{
    x: number;
    y: number;
    w: number;
    h: number;
  } | null>(null);
  const mobileDragOriginRef = useRef<{ x: number; y: number } | null>(null);
  const mobileImgRef = useRef<HTMLImageElement | null>(null);

  /** Render current mobile viewport into a crisp PNG dataUrl (fallback when OS blocks cross-app capture) */
  const captureMobileViewportPng = async (): Promise<string> => {
    const vw = Math.max(320, window.innerWidth);
    const vh = Math.max(480, window.innerHeight);
    const dpr = Math.min(window.devicePixelRatio || 2, 2);
    const canvas = document.createElement("canvas");
    canvas.width = Math.round(vw * dpr);
    canvas.height = Math.round(vh * dpr);
    const ctx = canvas.getContext("2d");
    if (!ctx) throw new Error("Canvas unavailable");
    ctx.scale(dpr, dpr);

    const cs = getComputedStyle(document.documentElement);
    const bg = cs.getPropertyValue("--bg-canvas").trim() || "#0b101b";
    ctx.fillStyle = bg;
    ctx.fillRect(0, 0, vw, vh);

    try {
      const clone = document.documentElement.cloneNode(true) as HTMLElement;
      clone.querySelectorAll("script").forEach((s) => s.remove());
      const xhtml = new XMLSerializer().serializeToString(clone);
      const svgStr = `<svg xmlns="http://www.w3.org/2000/svg" width="${vw}" height="${vh}"><foreignObject width="100%" height="100%">${xhtml}</foreignObject></svg>`;
      const svgUrl = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svgStr)}`;
      await new Promise<void>((resolve, reject) => {
        const img = new Image();
        img.onload = () => {
          ctx.drawImage(img, 0, 0, vw, vh);
          resolve();
        };
        img.onerror = () => reject(new Error("svg_err"));
        img.src = svgUrl;
      });
      return canvas.toDataURL("image/png");
    } catch {
      if (currentImage) {
        await new Promise<void>((resolve) => {
          const img = new Image();
          img.onload = () => {
            const scale = Math.min((vw - 24) / img.naturalWidth, (vh - 24) / img.naturalHeight);
            const dw = img.naturalWidth * scale;
            const dh = img.naturalHeight * scale;
            ctx.drawImage(img, (vw - dw) / 2, (vh - dh) / 2, dw, dh);
            resolve();
          };
          img.onerror = () => resolve();
          img.src = currentImage;
        });
      }
      return canvas.toDataURL("image/png");
    }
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
      // Mobile built-in touch drag-box region capture (Item #7)
      try {
        const src = currentImage || (await captureMobileViewportPng());
        setMobileBox(null);
        setMobileCropSrc(src);
      } catch (err) {
        onToast(String(err), "error");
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
      // Mobile full viewport capture directly into preview & clipboard (Item #7)
      setBusy(true);
      try {
        const dataUrl = await captureMobileViewportPng();
        await copyImageToClipboard(dataUrl).catch(() => {});
        onImageCaptured(
          dataUrl,
          lang === "zh" ? "全屏截图" : "Full Screenshot"
        );
        onToast(
          lang === "zh"
            ? "已捕获当前全屏画面并写入剪贴板"
            : "Captured full screen to preview & clipboard",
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
