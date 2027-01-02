import React, { useCallback, useEffect, useState } from "react";
import {
  BookOpen,
  Camera,
  History,
  Palette,
  Radio,
  RefreshCw,
  ScanText,
  Settings,
} from "lucide-react";
import type {
  AppSettings,
  CaptureCompletedEvent,
  CaptureHistoryItem,
  LangCode,
  PlatformInfo,
  TabKey,
  ThemeMode,
} from "./types";
import {
  appendFrontendLog,
  clearCaptureHistoryDisk,
  cloudPingPresence,
  DEFAULT_APP_SETTINGS,
  deleteCaptureHistoryItemDisk,
  getAppSettings,
  getPlatformInfo,
  iosBeginBackgroundKeepalive,
  IS_CINEEDROP,
  loadCaptureHistoryDisk,
  makeId,
  p2pSyncClipboardOnce,
  readImageFromClipboard,
  saveAppSettings,
  saveCaptureHistoryItemDisk,
  startRegionCapture,
  subscribeTauriEvent,
  takePendingSharedFiles,
  takePendingShortcutAction,
} from "./services/tauriBridge";
import { getText } from "./i18n";
import { CaptureOverlayWindow } from "./components/CaptureOverlayWindow";
import { CaptureHubView } from "./components/CaptureHubView";
import { WhiteboardStudioView } from "./components/WhiteboardStudioView";
import { OcrView } from "./components/OcrView";
import { AirSyncView } from "./components/AirSyncView";
import { SettingsModal } from "./components/SettingsModal";
import { UserGuideModal } from "./components/UserGuideModal";
import { ChangelogModal } from "./components/ChangelogModal";

interface ToastItem {
  id: number;
  message: string;
  kind: "success" | "error" | "info";
}

export const App: React.FC = () => {
  const isCaptureOverlay =
    typeof window !== "undefined" &&
    new URLSearchParams(window.location.search).get("window") === "capture";

  const [activeTab, setActiveTab] = useState<TabKey>(() => {
    if (IS_CINEEDROP) return "airsync";
    const uaMobile =
      typeof navigator !== "undefined" &&
      /Android|iPhone|iPad|iPod/i.test(navigator.userAgent);
    try {
      const saved = sessionStorage.getItem("cineecatch_active_tab_v1");
      if (
        saved === "whiteboard" ||
        saved === "ocr" ||
        saved === "airsync" ||
        (saved === "capture" && !uaMobile)
      ) {
        return saved;
      }
    } catch {
      // ignore
    }
    return uaMobile ? "airsync" : "capture";
  });

  useEffect(() => {
    if (isCaptureOverlay) return;
    try {
      sessionStorage.setItem("cineecatch_active_tab_v1", activeTab);
    } catch {
      // ignore
    }
  }, [activeTab, isCaptureOverlay]);
  const [platform, setPlatform] = useState<PlatformInfo>({
    os: "windows",
    arch: "x86_64",
    is_mobile: false,
    supports_screen_capture: true,
    supports_global_shortcut: true,
  });

  const [appSettings, setAppSettings] = useState<AppSettings>({
    ...DEFAULT_APP_SETTINGS,
  });
  // Live preview states so changing Language / Theme in Settings takes effect immediately,
  // and reverts cleanly if user clicks Cancel!
  const [activeLang, setActiveLang] = useState<LangCode>("zh");
  const [activeTheme, setActiveTheme] = useState<ThemeMode>("system");

  const [settingsOpen, setSettingsOpen] = useState(false);
  const [guideOpen, setGuideOpen] = useState(false);
  const [changelogOpen, setChangelogOpen] = useState(false);
  const [selectedMonitorId, setSelectedMonitorId] = useState<number | null>(
    null
  );

  const [currentCapture, setCurrentCapture] = useState<string | null>(null);
  const [captureHistory, setCaptureHistory] = useState<CaptureHistoryItem[]>(
    []
  );
  const [whiteboardImage, setWhiteboardImage] = useState<string | null>(null);
  const [ocrImage, setOcrImage] = useState<string | null>(null);
  const [ocrAutoTrigger, setOcrAutoTrigger] = useState(0);
  const [stagedP2pImage, setStagedP2pImage] = useState<string | null>(null);
  const [stagedP2pText, setStagedP2pText] = useState("");
  const [incomingSharedFiles, setIncomingSharedFiles] = useState<string[]>([]);
  const [shortcutCaptureReq, setShortcutCaptureReq] = useState<{
    mode: "clip" | "full";
    seq: number;
  } | null>(null);
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const [globalCtxMenu, setGlobalCtxMenu] = useState<{
    x: number;
    y: number;
  } | null>(null);

  const lang = activeLang || "zh";
  const t = getText(lang);

  // Keep OS window title strictly "CineeCatch v0.50.0" or "CineeDrop v0.50.0" & expose data-lang / data-flavor
  useEffect(() => {
    if (!isCaptureOverlay) {
      document.title = IS_CINEEDROP ? "CineeDrop v0.50.0" : "CineeCatch v0.50.0";
      document.documentElement.dataset.lang = lang;
      document.documentElement.dataset.flavor = IS_CINEEDROP
        ? "cineedrop"
        : "cineecatch";
    }
  }, [isCaptureOverlay, lang]);

  // v0.36.0 Item #9: Pause ALL CSS animations & transitions whenever window is hidden/minimized to tray -> 0% idle GPU!
  useEffect(() => {
    if (isCaptureOverlay) return;
    const syncHidden = () => {
      document.documentElement.dataset.windowHidden =
        document.visibilityState === "hidden" ? "true" : "false";
    };
    syncHidden();
    document.addEventListener("visibilitychange", syncHidden);
    return () => document.removeEventListener("visibilitychange", syncHidden);
  }, [isCaptureOverlay]);

  // Helper: deduplicate incoming shared file paths safely without dropping two different photos that share a generic name! (v0.42.0 Item #14)
  const appendDedupSharedFiles = useCallback((files: string[]) => {
    if (!files || files.length === 0) return;
    setIncomingSharedFiles((prev) => {
      const next = [...prev];
      const incomingFullSet = new Set(files);
      // Replace stale exact-same-name entries from PREVIOUS shares, while preserving ALL distinct paths in THIS batch!
      const incomingNames = new Set(
        files.map((f) => (f.split(/[\\/]/).pop() || f).toLowerCase())
      );
      const keptPrev = next.filter((ex) => {
        if (incomingFullSet.has(ex)) return false;
        const exName = (ex.split(/[\\/]/).pop() || ex).toLowerCase();
        return !incomingNames.has(exName);
      });
      return [...keptPrev, ...files];
    });
    // v0.37.0 Item #16: ALWAYS force-switch to AirSync tab whenever external files arrive (even on cold start!)
    setActiveTab("airsync");
  }, []);

  // Mobile (iOS & Android) Foreground/Background Lifecycle:
  // - iOS entering background: request extended iOS background task time so active transfers stay alive
  // - Returning to foreground / focus on BOTH iOS & Android: drain shared inbox files (WeChat / Gallery / Files "Open With"),
  //   ping encrypted room presence immediately, and one-shot clipboard sync! (v0.45.0 Item #7)
  useEffect(() => {
    if (isCaptureOverlay || (platform.os !== "ios" && platform.os !== "android")) return;
    let lastSyncTs = 0;
    const drainInboxAndShortcuts = () => {
      takePendingSharedFiles()
        .then((files) => {
          if (files && files.length > 0) {
            appendDedupSharedFiles(files);
          }
        })
        .catch(() => {});
      if (platform.os === "ios" && !IS_CINEEDROP && !platform.is_mobile) {
        takePendingShortcutAction()
          .then((act) => {
            if (act) {
              const mode: "clip" | "full" = act === "full" ? "full" : "clip";
              setActiveTab("capture");
              setShortcutCaptureReq({ mode, seq: Date.now() });
            }
          })
          .catch(() => {});
      }
    };
    // Immediate drain right when mobile platform resolves on cold launch!
    drainInboxAndShortcuts();
    const onVisible = () => {
      if (document.visibilityState === "hidden") {
        if (platform.os === "ios") {
          iosBeginBackgroundKeepalive().catch(() => {});
        }
        return;
      }
      if (document.visibilityState !== "visible") return;
      drainInboxAndShortcuts();
      cloudPingPresence().catch(() => {});
      const now = Date.now();
      if (now - lastSyncTs < 2200) return;
      lastSyncTs = now;
      p2pSyncClipboardOnce().catch(() => {});
    };
    document.addEventListener("visibilitychange", onVisible);
    window.addEventListener("focus", drainInboxAndShortcuts);
    // Mobile-only foreground inbox poll for Gallery / WeChat "Share / Open With" (ZERO polling on Desktop!)
    const mobileInboxPoll = window.setInterval(() => {
      if (document.visibilityState === "visible") {
        drainInboxAndShortcuts();
      }
    }, 1500);
    return () => {
      window.clearInterval(mobileInboxPoll);
      document.removeEventListener("visibilitychange", onVisible);
      window.removeEventListener("focus", drainInboxAndShortcuts);
    };
  }, [isCaptureOverlay, platform.os, platform.is_mobile, appendDedupSharedFiles]);

  // Global localized context menu: replaces native WebView English "Reload" with Chinese "刷新" (Item #1)
  useEffect(() => {
    if (isCaptureOverlay) return;
    const onContextMenu = (e: MouseEvent) => {
      if (e.defaultPrevented) return;
      const el = e.target as HTMLElement | null;
      if (
        el &&
        (el.tagName === "INPUT" ||
          el.tagName === "TEXTAREA" ||
          el.isContentEditable)
      ) {
        return;
      }
      e.preventDefault();
      setGlobalCtxMenu({
        x: Math.max(8, Math.min(e.clientX, window.innerWidth - 150)),
        y: Math.max(8, Math.min(e.clientY, window.innerHeight - 60)),
      });
    };
    const closeMenu = () => setGlobalCtxMenu(null);
    const closeOnScroll = (e: Event) => {
      if ((e.target as HTMLElement | null)?.closest?.(".floating-context-menu")) {
        return;
      }
      setGlobalCtxMenu(null);
    };
    window.addEventListener("contextmenu", onContextMenu);
    window.addEventListener("click", closeMenu);
    window.addEventListener("scroll", closeOnScroll, true);
    return () => {
      window.removeEventListener("contextmenu", onContextMenu);
      window.removeEventListener("click", closeMenu);
      window.removeEventListener("scroll", closeOnScroll, true);
    };
  }, [isCaptureOverlay]);

  // Apply Dark / Light / System Theme onto <html data-theme="..."> in real time
  useEffect(() => {
    if (isCaptureOverlay) return;
    const mq = window.matchMedia("(prefers-color-scheme: light)");
    const apply = () => {
      const resolved =
        activeTheme === "system"
          ? mq.matches
            ? "light"
            : "dark"
          : activeTheme || "dark";
      document.documentElement.dataset.theme = resolved;
    };
    apply();
    mq.addEventListener("change", apply);
    return () => mq.removeEventListener("change", apply);
  }, [activeTheme, isCaptureOverlay]);

  const showToast = useCallback(
    (message: string, kind: "success" | "error" | "info" = "info") => {
      const id = Date.now() + Math.random();
      setToasts((prev) => [...prev.slice(-3), { id, message, kind }]);
      // v0.42.0 Item #16: Record every bottom-right toast balloon into persistent rolling cineecatch.log!
      appendFrontendLog(kind === "error" ? "ERROR" : "INFO", "toast", message);
      window.setTimeout(() => {
        setToasts((prev) => prev.filter((item) => item.id !== id));
      }, 3200);
    },
    []
  );

  const pushCaptureRecord = useCallback((dataUrl: string, label: string) => {
    setCurrentCapture(dataUrl);
    const d = new Date();
    const pad = (n: number) => String(n).padStart(2, "0");
    const now = `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(
      d.getHours()
    )}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
    const item: CaptureHistoryItem = {
      id: makeId(),
      timestamp: now,
      image_base64: dataUrl,
      width: 0,
      height: 0,
      label,
    };
    setCaptureHistory((prev) => [item, ...prev].slice(0, 16));
    saveCaptureHistoryItemDisk(item).catch(() => {});
  }, []);

  const handleDeleteCaptureItem = useCallback(
    (id: string) => {
      deleteCaptureHistoryItemDisk(id).catch(() => {});
      setCaptureHistory((prev) => {
        const target = prev.find((x) => x.id === id);
        const remaining = prev.filter((x) => x.id !== id);
        if (target && currentCapture === target.image_base64) {
          setCurrentCapture(remaining[0]?.image_base64 ?? null);
        }
        return remaining;
      });
    },
    [currentCapture]
  );

  const handleClearCaptureHistory = useCallback(() => {
    clearCaptureHistoryDisk().catch(() => {});
    setCaptureHistory([]);
    setCurrentCapture(null);
  }, []);

  useEffect(() => {
    if (isCaptureOverlay) return;

    getPlatformInfo().then((info) => {
      setPlatform(info);
      if (IS_CINEEDROP) {
        setActiveTab("airsync");
        return;
      }
      // Mobile removes Screen Capture tab (Option A: Whiteboard | OCR | AirSync, defaulting to AirSync!)
      if (info.is_mobile) {
        setActiveTab((prev) => (prev === "capture" ? "airsync" : prev));
      }
    });

    getAppSettings().then((cfg) => {
      setAppSettings(cfg);
      setActiveLang(cfg.language || "zh");
      setActiveTheme(cfg.theme || "dark");
      if (cfg.capture_monitor_id !== undefined) {
        setSelectedMonitorId(cfg.capture_monitor_id ?? null);
      }
    });

    if (!IS_CINEEDROP) {
      // v0.36.0 Item #6: Auto-restore persisted Capture Hub history from local storage on launch!
      loadCaptureHistoryDisk()
        .then((items) => {
          if (items && items.length > 0) {
            setCaptureHistory(items);
            setCurrentCapture((cur) => cur ?? items[0].image_base64);
          }
        })
        .catch(() => {});
    }

    let unlistenCapture: (() => void) | null = null;
    let unlistenShortcutCapture: (() => void) | null = null;
    let unlistenNav: (() => void) | null = null;
    let unlistenSettings: (() => void) | null = null;
    let unlistenShared: (() => void) | null = null;
    let unlistenShortcutUrl: (() => void) | null = null;
    let unlistenNotice: (() => void) | null = null;

    subscribeTauriEvent<string>("p2p://notice", (msg) => {
      if (msg) showToast(msg, "info");
    }).then((fn) => (unlistenNotice = fn));

    // iOS Shortcuts URL scheme linkage: cineecatch://capture-clip | cineecatch://capture-full (Item #1)
    const triggerShortcutAction = (raw: string | null | undefined) => {
      if (!raw) return;
      const mode: "clip" | "full" = raw === "full" ? "full" : "clip";
      setActiveTab("capture");
      setShortcutCaptureReq({ mode, seq: Date.now() });
    };
    takePendingShortcutAction()
      .then((act) => triggerShortcutAction(act))
      .catch(() => {});
    subscribeTauriEvent<string>("app://shortcut-capture", (act) => {
      triggerShortcutAction(act);
    }).then((fn) => (unlistenShortcutUrl = fn));

    // Drain any files passed via "Open With CineeCatch" before UI mounted AND on cold-start delays (v0.37.0 Item #16)
    const drainColdStartShared = () => {
      takePendingSharedFiles()
        .then((files) => {
          if (files && files.length > 0) {
            appendDedupSharedFiles(files);
          }
        })
        .catch(() => {});
    };
    drainColdStartShared();
    const coldT1 = window.setTimeout(drainColdStartShared, 350);
    const coldT2 = window.setTimeout(drainColdStartShared, 1100);

    subscribeTauriEvent<string[]>("app://incoming-shared-files", (files) => {
      if (files && files.length > 0) {
        appendDedupSharedFiles(files);
      }
    }).then((fn) => (unlistenShared = fn));

    subscribeTauriEvent<CaptureCompletedEvent>("capture://completed", (ev) => {
      pushCaptureRecord(ev.image_base64, `${ev.width}×${ev.height}`);
      if (ev.action === "copy") {
        showToast(
          "已写入内存剪贴板 (Ctrl+V 粘贴) / Copied to clipboard",
          "success"
        );
      } else if (ev.action === "ocr_quick") {
        showToast(
          "快捷图转文完成，文字已写入剪贴板 (Ctrl+V 粘贴) / Quick OCR text copied",
          "success"
        );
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
      if (IS_CINEEDROP) {
        setActiveTab("airsync");
        return;
      }
      if (
        tab === "capture" ||
        tab === "whiteboard" ||
        tab === "ocr" ||
        tab === "airsync"
      ) {
        setActiveTab(tab);
      }
    }).then((fn) => (unlistenNav = fn));

    subscribeTauriEvent<boolean>("nav://open-settings", () => {
      setSettingsOpen(true);
    }).then((fn) => (unlistenSettings = fn));

    let unlistenGuide: (() => void) | null = null;
    let unlistenChangelog: (() => void) | null = null;
    subscribeTauriEvent<boolean>("nav://open-guide", () => {
      setGuideOpen(true);
    }).then((fn) => (unlistenGuide = fn));
    subscribeTauriEvent<boolean>("nav://open-changelog", () => {
      setChangelogOpen(true);
    }).then((fn) => (unlistenChangelog = fn));

    // When main window is visible & hide_main_on_capture=false, Alt+S routes through
    // the EXACT same frontend startRegionCapture() invoke path as clicking the button! (Item #1)
    subscribeTauriEvent<boolean>("shortcut://region-capture", () => {
      startRegionCapture(selectedMonitorId, false).catch((err) => {
        showToast(String(err), "error");
      });
    }).then((fn) => (unlistenShortcutCapture = fn));

    return () => {
      window.clearTimeout(coldT1);
      window.clearTimeout(coldT2);
      unlistenCapture?.();
      unlistenShortcutCapture?.();
      unlistenNav?.();
      unlistenSettings?.();
      unlistenGuide?.();
      unlistenChangelog?.();
      unlistenShared?.();
      unlistenShortcutUrl?.();
      unlistenNotice?.();
    };
  }, [isCaptureOverlay, pushCaptureRecord, showToast, appendDedupSharedFiles]);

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
        pushCaptureRecord(dataUrl, "Ctrl+V");
        if (activeTab === "whiteboard") {
          setWhiteboardImage(dataUrl);
          showToast(
            lang === "zh" ? "已载入白板底图" : "Pasted onto Whiteboard",
            "success"
          );
        } else if (activeTab === "ocr") {
          setOcrImage(dataUrl);
          setOcrAutoTrigger((n) => n + 1);
        } else if (activeTab === "airsync") {
          setStagedP2pImage(dataUrl);
          showToast(
            lang === "zh" ? "剪贴板图像已就绪" : "Clipboard image staged",
            "success"
          );
        } else {
          showToast(
            lang === "zh" ? "已读取剪贴板图像" : "Loaded clipboard image",
            "success"
          );
        }
      } catch {
        // Ignore plain text paste
      }
    };
    window.addEventListener("paste", onPaste);
    return () => window.removeEventListener("paste", onPaste);
  }, [activeTab, isCaptureOverlay, lang, pushCaptureRecord, showToast]);

  if (isCaptureOverlay) {
    return <CaptureOverlayWindow />;
  }

  const effectiveTab: TabKey = IS_CINEEDROP
    ? "airsync"
    : platform.is_mobile && activeTab === "capture"
    ? "airsync"
    : activeTab;

  const allNavItems: {
    key: TabKey;
    label: string;
    sub: string;
    Icon: React.FC<{ size?: number }>;
  }[] = [
    {
      key: "capture",
      label: t.nav.capture,
      sub: t.nav.captureSub,
      Icon: Camera,
    },
    {
      key: "whiteboard",
      label: t.nav.whiteboard,
      sub: t.nav.whiteboardSub,
      Icon: Palette,
    },
    {
      key: "ocr",
      label: t.nav.ocr,
      sub: t.nav.ocrSub,
      Icon: ScanText,
    },
    {
      key: "airsync",
      label: t.nav.airsync,
      sub: t.nav.airsyncSub,
      Icon: Radio,
    },
  ];
  // Mobile CineeCatch removes Screen Capture tab (Option A: Whiteboard | OCR | AirSync); CineeDrop is pure AirSync!
  const navItems = IS_CINEEDROP
    ? []
    : platform.is_mobile
    ? allNavItems.filter((item) => item.key !== "capture")
    : allNavItems;

  const brandWordmarkEl = IS_CINEEDROP ? (
    <h1 className="brand-wordmark">
      Cinee<span className="brand-drop">Drop</span>
      {lang === "zh" && <span className="brand-cn"> 妙传</span>}
    </h1>
  ) : (
    <h1 className="brand-wordmark">
      Cinee<span className="brand-catch">Catch</span>
      {lang === "zh" && <span className="brand-cn"> 妙捕</span>}
    </h1>
  );

  return (
    <div
      className={`app-shell ${IS_CINEEDROP ? "app-flavor-drop" : ""}`}
      data-ui-mode={appSettings.ui_mode || "standard"}
    >
      {/* Mobile Top Header (also serves as clean single-row top header in CineeDrop pure AirSync mode!) */}
      <header className="mobile-top-header">
        <div className="brand-block">{brandWordmarkEl}</div>
        <div
          className={`mobile-header-actions ${
            IS_CINEEDROP && !platform.is_mobile
              ? "cineedrop-desktop-header-pills"
              : ""
          }`}
        >
          <button
            className={
              IS_CINEEDROP && !platform.is_mobile
                ? "btn btn-sm btn-outline btn-pill"
                : "btn btn-sm btn-ghost"
            }
            title={t.nav.userGuide}
            onClick={() => setGuideOpen(true)}
          >
            <BookOpen size={14} />
            {IS_CINEEDROP && !platform.is_mobile && (
              <span>{t.nav.userGuide}</span>
            )}
          </button>
          <button
            className={
              IS_CINEEDROP && !platform.is_mobile
                ? "btn btn-sm btn-outline btn-pill"
                : "btn btn-sm btn-ghost"
            }
            title={t.nav.changelog}
            onClick={() => setChangelogOpen(true)}
          >
            <History size={14} />
            {IS_CINEEDROP && !platform.is_mobile && (
              <span>{t.nav.changelog}</span>
            )}
          </button>
          <button
            className="btn btn-sm btn-outline btn-pill"
            title={t.nav.settings}
            onClick={() => setSettingsOpen(true)}
          >
            <Settings size={14} /> <span>{t.nav.settings}</span>
          </button>
        </div>
      </header>

      {/* Left Sidebar / Bottom Mobile Navigation (hidden in pure single-page CineeDrop flavor) */}
      {!IS_CINEEDROP && (
        <aside className="app-sidebar">
          <div className="brand-block">{brandWordmarkEl}</div>

          <nav className="nav-menu">
            {navItems.map(({ key, label, sub, Icon }) => (
              <button
                key={key}
                title={`${label} · ${sub}`}
                className={`nav-item ${effectiveTab === key ? "active" : ""}`}
                onClick={() => setActiveTab(key)}
              >
                <Icon size={19} />
                <div className="nav-item-text">
                  <strong>{label}</strong>
                  <span>{sub}</span>
                </div>
              </button>
            ))}
          </nav>

          <div className="sidebar-footer">
            <button
              className="btn btn-outline btn-block sidebar-util-btn"
              onClick={() => setGuideOpen(true)}
            >
              <BookOpen size={15} /> {t.nav.userGuide}
            </button>
            <button
              className="btn btn-outline btn-block sidebar-util-btn"
              onClick={() => setChangelogOpen(true)}
            >
              <History size={15} /> {t.nav.changelog}
            </button>
            <button
              className="btn btn-outline btn-block settings-trigger-btn"
              onClick={() => setSettingsOpen(true)}
            >
              <Settings size={15} /> {t.nav.settings}
            </button>
          </div>
        </aside>
      )}

      {/* Main Workspace */}
      <main className="app-main">
        {!IS_CINEEDROP && !platform.is_mobile && effectiveTab === "capture" && (
          <CaptureHubView
            lang={lang}
            captureShortcut={appSettings.capture_shortcut}
            hideMainDefault={appSettings.hide_main_on_capture}
            onToggleHideMainOnCapture={(nextVal) => {
              const updated = { ...appSettings, hide_main_on_capture: nextVal };
              setAppSettings(updated);
              saveAppSettings(updated).catch(() => {});
            }}
            selectedMonitorId={selectedMonitorId}
            platform={platform}
            shortcutCaptureReq={shortcutCaptureReq}
            currentImage={currentCapture}
            history={captureHistory}
            onImageCaptured={pushCaptureRecord}
            onSelectHistoryImage={(img) => setCurrentCapture(img)}
            onDeleteHistoryItem={handleDeleteCaptureItem}
            onClearHistory={handleClearCaptureHistory}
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

        {/* Keep Whiteboard mounted across tab switches so drawings & undo stack are NEVER lost! */}
        {!IS_CINEEDROP && (
          <div
            style={{
              display: effectiveTab === "whiteboard" ? "flex" : "none",
              flexDirection: "column",
              flex: 1,
              minHeight: 0,
              width: "100%",
            }}
          >
            <WhiteboardStudioView
              lang={lang}
              isVisible={effectiveTab === "whiteboard"}
              defaultBoardBg={appSettings.default_board_bg || "dots"}
              exportPureBg={Boolean(appSettings.board_export_pure_bg)}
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
          </div>
        )}

        {/* Keep OCR mounted across tab switches so recognized text is NEVER lost & NEVER re-runs! (Item #8) */}
        {!IS_CINEEDROP && (
          <div
            style={{
              display: effectiveTab === "ocr" ? "flex" : "none",
              flexDirection: "column",
              flex: 1,
              minHeight: 0,
              width: "100%",
            }}
          >
            <OcrView
              lang={lang}
              isVisible={effectiveTab === "ocr"}
              sourceImage={ocrImage ?? currentCapture}
              autoRunTrigger={ocrAutoTrigger}
              onSetSourceImage={(img) => {
                setOcrImage(img);
                if (img === null) setCurrentCapture(null);
              }}
              onSendImageToWhiteboard={(img) => {
                setWhiteboardImage(img);
                setActiveTab("whiteboard");
              }}
              onSendImageToAirSync={(img) => {
                setStagedP2pImage(img);
                setActiveTab("airsync");
              }}
              onSendTextToAirSync={(text) => {
                setStagedP2pText(text);
                setActiveTab("airsync");
              }}
              onImportFilesToAirSync={(paths) => {
                appendDedupSharedFiles(paths);
              }}
              onToast={showToast}
            />
          </div>
        )}

        {/* Keep AirSync mounted across tab switches so staged WeChat files, queues & progress NEVER reset! */}
        <div
          style={{
            display: effectiveTab === "airsync" ? "flex" : "none",
            flexDirection: "column",
            flex: 1,
            minHeight: 0,
            width: "100%",
          }}
        >
          <AirSyncView
            lang={lang}
            uiMode={appSettings.ui_mode || "standard"}
            isVisible={effectiveTab === "airsync"}
            hideOfflinePeers={appSettings.hide_offline_peers !== false}
            lanOnlyMode={Boolean(appSettings.lan_only_mode)}
            roomPassphrase={appSettings.saved_room_passphrase || ""}
            filePickerMode={appSettings.file_picker_mode}
            localProfileSyncKey={`${appSettings.device_name || ""}|${appSettings.save_dir || ""}|${appSettings.pin_code || ""}|${appSettings.lan_only_mode ? "1" : "0"}|${appSettings.saved_room_passphrase || ""}`}
            hasCustomRelay={
              Boolean(appSettings.custom_relay_provider) &&
              appSettings.custom_relay_provider !== "none" &&
              Boolean(appSettings.custom_s3_bucket?.trim()) &&
              Boolean(appSettings.custom_s3_access_key?.trim())
            }
            maxHistoryDisplay={
              appSettings.max_history_display && appSettings.max_history_display > 0
                ? appSettings.max_history_display
                : platform.is_mobile
                ? 10
                : 20
            }
            platform={platform}
            stagedImage={stagedP2pImage}
            stagedText={stagedP2pText}
            incomingSharedFiles={incomingSharedFiles}
            onClearIncomingSharedFiles={() => setIncomingSharedFiles([])}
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
            onOpenSettings={() => setSettingsOpen(true)}
            onToast={showToast}
          />
        </div>
      </main>

      {/* Modals */}
      <UserGuideModal
        open={guideOpen}
        lang={lang}
        onClose={() => setGuideOpen(false)}
      />

      <ChangelogModal
        open={changelogOpen}
        lang={lang}
        onClose={() => setChangelogOpen(false)}
      />

      <SettingsModal
        open={settingsOpen}
        platform={platform}
        settings={appSettings}
        selectedMonitorId={selectedMonitorId}
        onSelectMonitorId={setSelectedMonitorId}
        onPreviewAppearance={(nextLang, nextTheme) => {
          setActiveLang(nextLang);
          setActiveTheme(nextTheme);
        }}
        onClose={() => setSettingsOpen(false)}
        onSaved={(next) => {
          setAppSettings(next);
          setActiveLang(next.language);
          setActiveTheme(next.theme);
          if (next.capture_monitor_id !== undefined) {
            setSelectedMonitorId(next.capture_monitor_id ?? null);
          }
        }}
        onToast={showToast}
      />

      {/* Global Localized Context Menu (Chinese "刷新" / English "Reload") */}
      {globalCtxMenu && (
        <div
          className="floating-context-menu"
          style={{ left: globalCtxMenu.x, top: globalCtxMenu.y }}
          onClick={(e) => e.stopPropagation()}
        >
          <button
            className="ctx-menu-item"
            onClick={() => {
              setGlobalCtxMenu(null);
              window.location.reload();
            }}
          >
            <RefreshCw size={14} /> {lang === "zh" ? "刷新" : "Reload"}
          </button>
        </div>
      )}

      {/* Toast Stack */}
      <div className="toast-container">
        {toasts.map((toast) => (
          <div key={toast.id} className={`toast-item ${toast.kind}`}>
            {toast.message}
          </div>
        ))}
      </div>
    </div>
  );
};
