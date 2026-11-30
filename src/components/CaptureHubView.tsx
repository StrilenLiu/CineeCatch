import React, { useEffect, useState } from "react";
import {
  Camera,
  ClipboardCheck,
  ClipboardPaste,
  Crop,
  Download,
  FolderOpen,
  Monitor,
  Palette,
  ScanText,
  Send,
  Sparkles,
} from "lucide-react";
import type { CaptureHistoryItem, MonitorInfo, PlatformInfo } from "../types";
import {
  captureFullscreen,
  copyImageToClipboard,
  listMonitors,
  pickLocalImageAsDataUrl,
  readImageFromClipboard,
  saveImageWithDialog,
  startRegionCapture,
} from "../services/tauriBridge";

interface CaptureHubViewProps {
  platform: PlatformInfo;
  currentImage: string | null;
  history: CaptureHistoryItem[];
  onImageCaptured: (dataUrl: string, label: string) => void;
  onSendToWhiteboard: (dataUrl: string) => void;
  onSendToOcr: (dataUrl: string) => void;
  onSendToAirSync: (dataUrl: string) => void;
  onToast: (msg: string, kind?: "success" | "error" | "info") => void;
}

export const CaptureHubView: React.FC<CaptureHubViewProps> = ({
  platform,
  currentImage,
  history,
  onImageCaptured,
  onSendToWhiteboard,
  onSendToOcr,
  onSendToAirSync,
  onToast,
}) => {
  const [monitors, setMonitors] = useState<MonitorInfo[]>([]);
  const [selectedMonitor, setSelectedMonitor] = useState<number | null>(null);
  const [hideWindowOnCapture, setHideWindowOnCapture] = useState(true);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (platform.supports_screen_capture) {
      listMonitors()
        .then((list) => {
          setMonitors(list);
          const primary = list.find((m) => m.is_primary) ?? list[0];
          if (primary) setSelectedMonitor(primary.id);
        })
        .catch(() => {});
    }
  }, [platform.supports_screen_capture]);

  const handleRegionCapture = async () => {
    try {
      await startRegionCapture(selectedMonitor, hideWindowOnCapture);
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleFullCapture = async () => {
    setBusy(true);
    try {
      const snap = await captureFullscreen(selectedMonitor, hideWindowOnCapture);
      await copyImageToClipboard(snap.image_base64);
      onImageCaptured(
        snap.image_base64,
        `全屏截图 (${snap.width}×${snap.height})`
      );
      onToast("已捕获全屏并自动写入内存剪贴板 (可直接 Ctrl+V 粘贴)", "success");
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      setBusy(false);
    }
  };

  const handlePasteFromClipboard = async () => {
    try {
      const dataUrl = await readImageFromClipboard();
      onImageCaptured(dataUrl, "剪贴板内存图像");
      onToast("已从系统内存剪贴板读取图像", "success");
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleImportFile = async () => {
    try {
      const picked = await pickLocalImageAsDataUrl();
      if (!picked) return;
      onImageCaptured(picked.dataUrl, picked.name);
      onToast(`已导入图像：${picked.name}`, "success");
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleCopyMemory = async () => {
    if (!currentImage) return;
    try {
      await copyImageToClipboard(currentImage);
      onToast("已写入系统内存剪贴板，可在任意应用 Ctrl+V 粘贴", "success");
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleSaveDisk = async () => {
    if (!currentImage) return;
    try {
      const savedPath = await saveImageWithDialog(currentImage);
      if (savedPath) {
        onToast(`图像已保存至：${savedPath}`, "success");
      }
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  return (
    <div className="panel-grid capture-layout">
      {/* Top Action Hero Card */}
      <section className="glass-card hero-capture-card">
        <div className="hero-header">
          <div>
            <h2>
              <Sparkles size={20} className="accent-icon" /> 妙捕快截中心
            </h2>
            <p className="muted-text">
              {platform.supports_screen_capture
                ? "支持全局快捷键 Alt+S 随时框选截屏，秒级写入内存剪贴板、涂鸦标注、OCR 提字或隔空投送"
                : "导入系统截图或读取剪贴板图片，一键进入白板涂鸦、OCR 提取文字或隔空快传"}
            </p>
          </div>

          {platform.supports_screen_capture && (
            <div className="capture-options">
              {monitors.length > 0 && (
                <label className="select-pill" title="选择目标显示器">
                  <Monitor size={15} />
                  <select
                    value={selectedMonitor ?? ""}
                    onChange={(e) => setSelectedMonitor(Number(e.target.value))}
                  >
                    {monitors.map((m, idx) => (
                      <option key={m.id} value={m.id}>
                        屏幕 {idx + 1}: {m.width}×{m.height}
                        {m.is_primary ? " (主屏)" : ""}
                      </option>
                    ))}
                  </select>
                </label>
              )}

              <label className="checkbox-pill">
                <input
                  type="checkbox"
                  checked={hideWindowOnCapture}
                  onChange={(e) => setHideWindowOnCapture(e.target.checked)}
                />
                <span>截图时隐藏本窗口</span>
              </label>
            </div>
          )}
        </div>

        <div className="hero-actions-row">
          {platform.supports_screen_capture && (
            <>
              <button className="btn btn-primary btn-lg" onClick={handleRegionCapture}>
                <Crop size={19} />
                <span>区域框选截图 (Alt+S)</span>
              </button>

              <button
                className="btn btn-secondary btn-lg"
                disabled={busy}
                onClick={handleFullCapture}
              >
                <Camera size={19} />
                <span>{busy ? "捕获中..." : "全屏快截并复制"}</span>
              </button>
            </>
          )}

          <button className="btn btn-outline btn-lg" onClick={handlePasteFromClipboard}>
            <ClipboardPaste size={18} />
            <span>粘贴剪贴板图像</span>
          </button>

          <button className="btn btn-outline btn-lg" onClick={handleImportFile}>
            <FolderOpen size={18} />
            <span>导入图片 / 相册截图</span>
          </button>
        </div>
      </section>

      {/* Main Preview & Workflow Handoff */}
      <section className="glass-card preview-stage-card">
        <div className="card-header-bar">
          <h3>当前画幅预览</h3>
          {currentImage && (
            <div className="action-btn-group">
              <button className="btn btn-sm btn-primary" onClick={handleCopyMemory}>
                <ClipboardCheck size={15} /> 复制到内存
              </button>
              <button className="btn btn-sm btn-secondary" onClick={handleSaveDisk}>
                <Download size={15} /> 存为图像文件
              </button>
              <button
                className="btn btn-sm btn-outline"
                onClick={() => onSendToWhiteboard(currentImage)}
              >
                <Palette size={15} /> 白板涂鸦标注
              </button>
              <button
                className="btn btn-sm btn-outline"
                onClick={() => onSendToOcr(currentImage)}
              >
                <ScanText size={15} /> OCR 图转文字
              </button>
              <button
                className="btn btn-sm btn-outline"
                onClick={() => onSendToAirSync(currentImage)}
              >
                <Send size={15} /> 隔空投送
              </button>
            </div>
          )}
        </div>

        <div className="preview-viewport">
          {currentImage ? (
            <img src={currentImage} alt="Captured preview" className="preview-img" />
          ) : (
            <div className="empty-placeholder">
              <Crop size={44} strokeWidth={1.4} />
              <p>暂无捕获图像</p>
              <span>
                按下快捷键 <kbd>Alt</kbd> + <kbd>S</kbd> 框选屏幕，或直接按{" "}
                <kbd>Ctrl</kbd> + <kbd>V</kbd> 从内存剪贴板粘贴图片
              </span>
            </div>
          )}
        </div>

        {history.length > 0 && (
          <div className="history-strip">
            <span className="strip-title">最近捕获 ({history.length})</span>
            <div className="thumb-list">
              {history.map((item) => (
                <button
                  key={item.id}
                  className={`thumb-card ${
                    currentImage === item.image_base64 ? "active" : ""
                  }`}
                  onClick={() => onImageCaptured(item.image_base64, item.label)}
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
    </div>
  );
};
