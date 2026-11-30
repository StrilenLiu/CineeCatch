import React, { useCallback, useEffect, useState } from "react";
import { Camera, Palette, Radio, ScanText } from "lucide-react";
import type {
  CaptureCompletedEvent,
  CaptureHistoryItem,
  PlatformInfo,
  TabKey,
} from "./types";
import {
  getPlatformInfo,
  readImageFromClipboard,
  startRegionCapture,
  subscribeTauriEvent,
} from "./services/tauriBridge";
import { CaptureOverlayWindow } from "./components/CaptureOverlayWindow";
import { CaptureHubView } from "./components/CaptureHubView";
import { WhiteboardStudioView } from "./components/WhiteboardStudioView";
import { OcrView } from "./components/OcrView";
import { AirSyncView } from "./components/AirSyncView";

interface ToastItem {
  id: number;
  message: string;
  kind: "success" | "error" | "info";
}

export const App: React.FC = () => {
  const isCaptureOverlay =
    typeof window !== "undefined" &&
    new URLSearchParams(window.location.search).get("window") === "capture";

  const [activeTab, setActiveTab] = useState<TabKey>("capture");
  const [platform, setPlatform] = useState<PlatformInfo>({
    os: "windows",
    arch: "x86_64",
    is_mobile: false,
    supports_screen_capture: true,
    supports_global_shortcut: true,
  });

  const [currentCapture, setCurrentCapture] = useState<string | null>(null);
  const [captureHistory, setCaptureHistory] = useState<CaptureHistoryItem[]>([]);
  const [whiteboardImage, setWhiteboardImage] = useState<string | null>(null);
  const [ocrImage, setOcrImage] = useState<string | null>(null);
  const [ocrAutoTrigger, setOcrAutoTrigger] = useState(0);
  const [stagedP2pImage, setStagedP2pImage] = useState<string | null>(null);
  const [stagedP2pText, setStagedP2pText] = useState("");
  const [toasts, setToasts] = useState<ToastItem[]>([]);

  const showToast = useCallback(
    (message: string, kind: "success" | "error" | "info" = "info") => {
      const id = Date.now() + Math.random();
      setToasts((prev) => [...prev.slice(-3), { id, message, kind }]);
      window.setTimeout(() => {
        setToasts((prev) => prev.filter((t) => t.id !== id));
      }, 3400);
    },
    []
  );

  const pushCaptureRecord = useCallback((dataUrl: string, label: string) => {
    setCurrentCapture(dataUrl);
    const now = new Date().toLocaleTimeString("zh-CN", { hour12: false });
    setCaptureHistory((prev) =>
      [
        {
          id: crypto.randomUUID(),
          timestamp: now,
          image_base64: dataUrl,
          width: 0,
          height: 0,
          label,
        },
        ...prev,
      ].slice(0, 12)
    );
  }, []);

  useEffect(() => {
    if (isCaptureOverlay) return;

    getPlatformInfo().then((info) => {
      setPlatform(info);
    });

    let unlistenCapture: (() => void) | null = null;
    let unlistenNav: (() => void) | null = null;

    subscribeTauriEvent<CaptureCompletedEvent>("capture://completed", (ev) => {
      pushCaptureRecord(ev.image_base64, `框选截图 (${ev.width}×${ev.height})`);
      if (ev.action === "copy") {
        showToast("框选截图已写入系统内存剪贴板 (Ctrl+V 可直接粘贴)", "success");
      } else if (ev.action === "whiteboard") {
        setWhiteboardImage(ev.image_base64);
        setActiveTab("whiteboard");
      } else if (ev.action === "ocr") {
        setOcrImage(ev.image_base64);
        setActiveTab("ocr");
        setOcrAutoTrigger((n) => n + 1);
      } else if (ev.action === "p2p") {
        setStagedP2pImage(ev.image_base64);
        setActiveTab("airsync");
      } else {
        setActiveTab("capture");
      }
    }).then((fn) => (unlistenCapture = fn));

    subscribeTauriEvent<string>("nav://switch-tab", (tab) => {
      if (tab === "capture" || tab === "whiteboard" || tab === "ocr" || tab === "airsync") {
        setActiveTab(tab);
      }
    }).then((fn) => (unlistenNav = fn));

    return () => {
      unlistenCapture?.();
      unlistenNav?.();
    };
  }, [isCaptureOverlay, pushCaptureRecord, showToast]);

  // Global Ctrl+V image paste convenience when not typing in an input/textarea
  useEffect(() => {
    if (isCaptureOverlay) return;
    const onPaste = async (e: ClipboardEvent) => {
      const target = e.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.isContentEditable)
      ) {
        return;
      }
      try {
        const dataUrl = await readImageFromClipboard();
        pushCaptureRecord(dataUrl, "Ctrl+V 剪贴板图像");
        if (activeTab === "whiteboard") {
          setWhiteboardImage(dataUrl);
          showToast("已将剪贴板图像载入白板底图", "success");
        } else if (activeTab === "ocr") {
          setOcrImage(dataUrl);
          setOcrAutoTrigger((n) => n + 1);
        } else if (activeTab === "airsync") {
          setStagedP2pImage(dataUrl);
          showToast("剪贴板图像已就绪，可一键隔空发送", "success");
        } else {
          showToast("已读取内存剪贴板图像", "success");
        }
      } catch {
        // Ignore if clipboard holds plain text instead of image
      }
    };
    window.addEventListener("paste", onPaste);
    return () => window.removeEventListener("paste", onPaste);
  }, [activeTab, isCaptureOverlay, pushCaptureRecord, showToast]);

  if (isCaptureOverlay) {
    return <CaptureOverlayWindow />;
  }

  const navItems: { key: TabKey; label: string; sub: string; Icon: React.FC<{ size?: number }> }[] =
    [
      { key: "capture", label: "截图快捕", sub: "截屏与内存粘贴", Icon: Camera },
      { key: "whiteboard", label: "白板涂鸦", sub: "标注与自由画布", Icon: Palette },
      { key: "ocr", label: "图转文字", sub: "离线与AI识别", Icon: ScanText },
      { key: "airsync", label: "隔空快传", sub: "跨端剪贴板/文件", Icon: Radio },
    ];

  return (
    <div className="app-shell">
      {/* Sidebar / Bottom Mobile Navigation */}
      <aside className="app-sidebar">
        <div className="brand-block">
          <div className="brand-logo">捕</div>
          <div className="brand-text">
            <h1>妙捕 CineeCatch</h1>
            <span>跨端截图 · 白板 · OCR · 快传</span>
          </div>
        </div>

        <nav className="nav-menu">
          {navItems.map(({ key, label, sub, Icon }) => (
            <button
              key={key}
              className={`nav-item ${activeTab === key ? "active" : ""}`}
              onClick={() => setActiveTab(key)}
            >
              <Icon size={20} />
              <div className="nav-item-text">
                <strong>{label}</strong>
                <span>{sub}</span>
              </div>
            </button>
          ))}
        </nav>

        {platform.supports_screen_capture && (
          <div className="sidebar-footer">
            <button
              className="btn btn-primary btn-block quick-shot-btn"
              onClick={() => startRegionCapture(null, true).catch((e) => showToast(String(e), "error"))}
            >
              <Camera size={16} /> 快速截图 (Alt+S)
            </button>
          </div>
        )}
      </aside>

      {/* Main Workspace */}
      <main className="app-main">
        {activeTab === "capture" && (
          <CaptureHubView
            platform={platform}
            currentImage={currentCapture}
            history={captureHistory}
            onImageCaptured={pushCaptureRecord}
            onSendToWhiteboard={(img) => {
              setWhiteboardImage(img);
              setActiveTab("whiteboard");
            }}
            onSendToOcr={(img) => {
              setOcrImage(img);
              setActiveTab("ocr");
              setOcrAutoTrigger((n) => n + 1);
            }}
            onSendToAirSync={(img) => {
              setStagedP2pImage(img);
              setActiveTab("airsync");
            }}
            onToast={showToast}
          />
        )}

        {activeTab === "whiteboard" && (
          <WhiteboardStudioView
            baseImage={whiteboardImage}
            onClearBaseImage={() => setWhiteboardImage(null)}
            onSetBaseImage={(img) => setWhiteboardImage(img)}
            onSendToOcr={(img) => {
              setOcrImage(img);
              setActiveTab("ocr");
              setOcrAutoTrigger((n) => n + 1);
            }}
            onSendToAirSync={(img) => {
              setStagedP2pImage(img);
              setActiveTab("airsync");
            }}
            onToast={showToast}
          />
        )}

        {activeTab === "ocr" && (
          <OcrView
            sourceImage={ocrImage ?? currentCapture}
            autoRunTrigger={ocrAutoTrigger}
            onSetSourceImage={(img) => setOcrImage(img)}
            onSendTextToAirSync={(text) => {
              setStagedP2pText(text);
              setActiveTab("airsync");
            }}
            onToast={showToast}
          />
        )}

        {activeTab === "airsync" && (
          <AirSyncView
            stagedImage={stagedP2pImage}
            stagedText={stagedP2pText}
            onSetStagedImage={setStagedP2pImage}
            onSetStagedText={setStagedP2pText}
            onOpenImageInWhiteboard={(img) => {
              setWhiteboardImage(img);
              setActiveTab("whiteboard");
            }}
            onOpenImageInOcr={(img) => {
              setOcrImage(img);
              setActiveTab("ocr");
              setOcrAutoTrigger((n) => n + 1);
            }}
            onToast={showToast}
          />
        )}
      </main>

      {/* Toast Stack */}
      <div className="toast-container">
        {toasts.map((t) => (
          <div key={t.id} className={`toast-item ${t.kind}`}>
            {t.message}
          </div>
        ))}
      </div>
    </div>
  );
};
