import React, { useEffect, useRef, useState } from "react";
import {
  ArrowUpRight,
  Check,
  ChevronDown,
  Circle,
  Copy,
  Download,
  Grid,
  Hash,
  Highlighter,
  Loader2,
  Maximize2,
  Pencil,
  ScanText,
  Send,
  Square,
  Type,
  Undo2,
  WrapText,
  X,
} from "lucide-react";
import type {
  AnnotationShape,
  CapturedScreenPayload,
  DrawTool,
  Point,
  SnapRect,
} from "../types";
import {
  copyTextToClipboard,
  finishRegionCapture,
  formatCineeCatchFilename,
  getAppSettings,
  getLatestCaptureSnapshot,
  makeId,
  ocrRecognizeNative,
  overlayReadyShow,
  p2pPushTextAll,
  saveImageWithDialog,
  subscribeTauriEvent,
} from "../services/tauriBridge";
import { drawSingleShape } from "../utils/canvasEngine";

function mergeBrokenLinesSmart(raw: string): string {
  return raw
    .split(/\n{2,}/)
    .map((para) =>
      para
        .split("\n")
        .map((line) => line.trim())
        .filter(Boolean)
        .reduce((acc, line) => {
          if (!acc) return line;
          const prevChar = acc[acc.length - 1];
          const nextChar = line[0];
          const isCjk = (ch: string) => /[\u4e00-\u9fff\u3000-\u303f\uff00-\uffef]/.test(ch);
          return isCjk(prevChar) || isCjk(nextChar) ? `${acc}${line}` : `${acc} ${line}`;
        }, "")
    )
    .join("\n\n");
}

interface CropBox {
  x: number;
  y: number;
  w: number;
  h: number;
}

type HandleKind =
  | "nw"
  | "n"
  | "ne"
  | "e"
  | "se"
  | "s"
  | "sw"
  | "w"
  | "move"
  | null;

type DragAction =
  | { type: "create"; origin: Point; snapFallback: CropBox | null }
  | { type: "move"; origin: Point; startCrop: CropBox }
  | {
      type: "resize";
      handle: Exclude<HandleKind, "move" | null>;
      origin: Point;
      startCrop: CropBox;
    }
  | null;

const COLORS = [
  "#ff3b30",
  "#ff9500",
  "#ffcc00",
  "#34c759",
  "#007aff",
  "#af52de",
  "#ffffff",
];

const HANDLE_HIT = 10;

function hitTestHandle(pt: Point, crop: CropBox): HandleKind {
  const { x, y, w, h } = crop;
  const r = x + w;
  const b = y + h;
  const mx = x + w / 2;
  const my = y + h / 2;

  const near = (ax: number, ay: number) =>
    Math.abs(pt.x - ax) <= HANDLE_HIT && Math.abs(pt.y - ay) <= HANDLE_HIT;

  if (near(x, y)) return "nw";
  if (near(r, y)) return "ne";
  if (near(x, b)) return "sw";
  if (near(r, b)) return "se";
  if (near(mx, y) || (Math.abs(pt.y - y) <= 6 && pt.x > x + HANDLE_HIT && pt.x < r - HANDLE_HIT))
    return "n";
  if (near(mx, b) || (Math.abs(pt.y - b) <= 6 && pt.x > x + HANDLE_HIT && pt.x < r - HANDLE_HIT))
    return "s";
  if (near(x, my) || (Math.abs(pt.x - x) <= 6 && pt.y > y + HANDLE_HIT && pt.y < b - HANDLE_HIT))
    return "w";
  if (near(r, my) || (Math.abs(pt.x - r) <= 6 && pt.y > y + HANDLE_HIT && pt.y < b - HANDLE_HIT))
    return "e";

  if (pt.x >= x && pt.x <= r && pt.y >= y && pt.y <= b) return "move";
  return null;
}

function cursorForHandle(h: HandleKind, hasTool: boolean): string {
  if (hasTool) return "crosshair";
  switch (h) {
    case "nw":
    case "se":
      return "nwse-resize";
    case "ne":
    case "sw":
      return "nesw-resize";
    case "n":
    case "s":
      return "ns-resize";
    case "e":
    case "w":
      return "ew-resize";
    case "move":
      return "move";
    default:
      return "crosshair";
  }
}

export const CaptureOverlayWindow: React.FC = () => {
  const [snapshot, setSnapshot] = useState<CapturedScreenPayload | null>(null);
  const [imgEl, setImgEl] = useState<HTMLImageElement | null>(null);
  const [crop, setCrop] = useState<CropBox | null>(null);
  const [hoverSnap, setHoverSnap] = useState<
    (CropBox & { label: string; kind: string }) | null
  >(null);
  const [dragAction, setDragAction] = useState<DragAction>(null);
  const [hoverHandle, setHoverHandle] = useState<HandleKind>(null);
  const [cursorPos, setCursorPos] = useState<Point>({ x: 0, y: 0 });
  const [loupePoint, setLoupePoint] = useState<Point | null>(null);
  const [pixelInfo, setPixelInfo] = useState<{
    px: number;
    py: number;
    hex: string;
    rgb: string;
  } | null>(null);

  const [activeTool, setActiveTool] = useState<
    Exclude<DrawTool, "select"> | null
  >(null);
  const [strokeColor, setStrokeColor] = useState("#ff3b30");
  const [strokeWidth, setStrokeWidth] = useState(3);
  const [widthMenuOpen, setWidthMenuOpen] = useState(false);
  const [viewportTick, setViewportTick] = useState(0);
  const [shapes, setShapes] = useState<AnnotationShape[]>([]);
  const [draftShape, setDraftShape] = useState<AnnotationShape | null>(null);
  const [badgeCounter, setBadgeCounter] = useState(1);
  const [textInputPos, setTextInputPos] = useState<Point | null>(null);
  const [textInputVal, setTextInputVal] = useState("");
  const [quickOcrBusy, setQuickOcrBusy] = useState(false);
  const [uiMode, setUiMode] = useState<"standard" | "compact">("compact");
  const [uiLang, setUiLang] = useState<"zh" | "en">("zh");
  const [quickOcrOpen, setQuickOcrOpen] = useState(false);
  const [quickOcrText, setQuickOcrText] = useState("");
  const [quickOcrStatus, setQuickOcrStatus] = useState<string>("");
  const [quickOcrCopied, setQuickOcrCopied] = useState(false);

  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const loupeCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const toolbarRef = useRef<HTMLDivElement | null>(null);
  const pixelSamplerRef = useRef<CanvasRenderingContext2D | null>(null);
  const revealedRef = useRef(false);

  useEffect(() => {
    getAppSettings()
      .then((cfg) => {
        setUiMode(cfg.ui_mode === "standard" ? "standard" : "compact");
        setUiLang(cfg.language === "en" ? "en" : "zh");
      })
      .catch(() => {});
  }, []);

  useEffect(() => {
    let cancelled = false;
    // Safety watchdog: never hang forever on a blank navy backdrop if snapshot IPC stalls
    const safetyTimer = window.setTimeout(() => {
      if (!cancelled && !revealedRef.current) {
        finishRegionCapture("cancel");
      }
    }, 5000);

    getLatestCaptureSnapshot()
      .then((snap) => {
        if (cancelled) return;
        if (!snap || !snap.image_base64) {
          finishRegionCapture("cancel");
          return;
        }
        setSnapshot(snap);
        const img = new Image();
        img.decoding = "sync";
        img.onload = () => {
          if (cancelled) return;
          window.clearTimeout(safetyTimer);
          // Prepare offscreen 1:1 pixel sampler for instant HEX/RGB color & loupe magnification
          const sampler = document.createElement("canvas");
          sampler.width = img.naturalWidth;
          sampler.height = img.naturalHeight;
          const sctx = sampler.getContext("2d", { willReadFrequently: true });
          if (sctx) {
            sctx.drawImage(img, 0, 0);
            pixelSamplerRef.current = sctx;
          }
          setImgEl(img);
        };
        img.onerror = () => {
          if (!cancelled) {
            window.clearTimeout(safetyTimer);
            finishRegionCapture("cancel");
          }
        };
        img.src = snap.image_base64;
      })
      .catch(() => {
        if (!cancelled) {
          window.clearTimeout(safetyTimer);
          finishRegionCapture("cancel");
        }
      });

    return () => {
      cancelled = true;
      window.clearTimeout(safetyTimer);
    };
  }, []);

  // Keep canvas locked to exact viewport dimensions when HiDPI physical size settles
  useEffect(() => {
    const onResize = () => setViewportTick((t) => t + 1);
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  // Global pointermove + mousemove fallback so hover auto-snap starts immediately without needing a click! (v0.33.0 Item #10)
  useEffect(() => {
    if (!imgEl || !snapshot || crop || dragAction) return;
    const onMove = (e: MouseEvent | PointerEvent) => {
      const pt = { x: e.clientX, y: e.clientY };
      setCursorPos(pt);
      setHoverSnap(findBestSnapAt(pt.x, pt.y));
      setLoupePoint(pt);
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("mousemove", onMove);

    // Native 60fps OS cursor feed on Windows (`capture://cursor`) so hover auto-snap & 12x loupe
    // start instantaneously with ZERO click required even before WebView2 fires its first DOM pointermove! (v0.34.0)
    let unlistenCursor: (() => void) | null = null;
    subscribeTauriEvent<[number, number]>("capture://cursor", ([rx, ry]) => {
      if (window.innerWidth <= 0 || window.innerHeight <= 0) return;
      const sx = imgEl.naturalWidth / window.innerWidth;
      const sy = imgEl.naturalHeight / window.innerHeight;
      const mx = Math.max(0, Math.min(window.innerWidth - 1, rx / sx));
      const my = Math.max(0, Math.min(window.innerHeight - 1, ry / sy));
      const pt = { x: mx, y: my };
      setCursorPos(pt);
      setHoverSnap(findBestSnapAt(mx, my));
      setLoupePoint(pt);
    }).then((fn) => (unlistenCursor = fn));

    return () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("mousemove", onMove);
      unlistenCursor?.();
    };
  }, [imgEl, snapshot, crop, dragAction]);

  // Reveal overlay window ONLY AFTER screenshot has painted 1:1 onto full-monitor canvas (ZERO flash & ZERO zoom!)
  useEffect(() => {
    if (!imgEl || !snapshot || revealedRef.current) return;
    revealedRef.current = true;
    const applyInitialCursorSnap = () => {
      if (
        typeof snapshot.cursor_x === "number" &&
        typeof snapshot.cursor_y === "number" &&
        window.innerWidth > 0 &&
        window.innerHeight > 0
      ) {
        const sx = imgEl.naturalWidth / window.innerWidth;
        const sy = imgEl.naturalHeight / window.innerHeight;
        const mx = Math.max(0, Math.min(window.innerWidth - 1, snapshot.cursor_x / sx));
        const my = Math.max(0, Math.min(window.innerHeight - 1, snapshot.cursor_y / sy));
        setCursorPos({ x: mx, y: my });
        setHoverSnap(findBestSnapAt(mx, my));
        setLoupePoint({ x: mx, y: my });
      }
    };
    applyInitialCursorSnap();
    const expectedW = Math.round(snapshot.width / (window.devicePixelRatio || snapshot.scale_factor || 1));
    let tries = 0;
    const waitAndReveal = () => {
      tries += 1;
      if (Math.abs(window.innerWidth - expectedW) <= 4 || tries >= 12) {
        setViewportTick((t) => t + 1);
        applyInitialCursorSnap();
        requestAnimationFrame(() => {
          requestAnimationFrame(() => {
            overlayReadyShow()
              .then(() => {
                window.focus();
                canvasRef.current?.focus();
                applyInitialCursorSnap();
              })
              .catch(() => {});
          });
        });
      } else {
        requestAnimationFrame(waitAndReveal);
      }
    };
    requestAnimationFrame(waitAndReveal);
  }, [imgEl, snapshot]);

  useEffect(() => {
    // Suppress Alt key activation so releasing Alt after Alt+S NEVER puts Win11 WebView2 into menu-focus mode! (v0.33.0 Item #10)
    const onKeyUp = (e: KeyboardEvent) => {
      if (e.key === "Alt") {
        e.preventDefault();
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Alt") {
        e.preventDefault();
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        if (quickOcrOpen) {
          setQuickOcrOpen(false);
          setQuickOcrStatus("");
        } else if (crop) {
          setCrop(null);
          setShapes([]);
          setActiveTool(null);
        } else {
          finishRegionCapture("cancel");
        }
      } else if (quickOcrOpen) {
        // While Quick OCR floating result popup is open, let user freely select/copy/edit inside textarea!
        return;
      } else if (
        e.key === "Enter" &&
        crop &&
        crop.w > 4 &&
        crop.h > 4 &&
        !textInputPos
      ) {
        e.preventDefault();
        handleComplete("copy");
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "z") {
        e.preventDefault();
        setShapes((prev) => prev.slice(0, -1));
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s" && crop) {
        e.preventDefault();
        handleSaveFile();
      } else if (crop && !textInputPos) {
        // 1px arrow key nudge for pixel-level positioning
        const step = e.shiftKey ? 10 : 1;
        if (e.key === "ArrowLeft") {
          e.preventDefault();
          setCrop((c) => (c ? { ...c, x: Math.max(0, c.x - step) } : c));
        } else if (e.key === "ArrowRight") {
          e.preventDefault();
          setCrop((c) =>
            c ? { ...c, x: Math.min(window.innerWidth - c.w, c.x + step) } : c
          );
        } else if (e.key === "ArrowUp") {
          e.preventDefault();
          setCrop((c) => (c ? { ...c, y: Math.max(0, c.y - step) } : c));
        } else if (e.key === "ArrowDown") {
          e.preventDefault();
          setCrop((c) =>
            c ? { ...c, y: Math.min(window.innerHeight - c.h, c.y + step) } : c
          );
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
    };
  });

  // Smart-snap hit test against OS window & element rectangles (v0.41.0 Item #6):
  // Respects strict front-to-back Z-order and ALWAYS prioritizes snapping to the WHOLE topmost window!
  // (Never hijacked by background windows behind it or full-client child wrappers!)
  const findBestSnapAt = (
    mx: number,
    my: number
  ): (CropBox & { label: string; kind: string }) | null => {
    if (!snapshot?.snap_rects || !imgEl) return null;
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    if (vw <= 0 || vh <= 0) return null;
    const scaleX = imgEl.naturalWidth / vw;
    const scaleY = imgEl.naturalHeight / vh;

    let topWindowOrTaskbar: (CropBox & { label: string; kind: string }) | null =
      null;
    let screenFallback: (CropBox & { label: string; kind: string }) | null =
      null;

    for (const r of snapshot.snap_rects as SnapRect[]) {
      const rx = r.x / scaleX;
      const ry = r.y / scaleY;
      const rw = r.width / scaleX;
      const rh = r.height / scaleY;
      if (mx >= rx && mx <= rx + rw && my >= ry && my <= ry + rh) {
        if (r.kind === "window" || r.kind === "taskbar") {
          topWindowOrTaskbar = {
            x: rx,
            y: ry,
            w: rw,
            h: rh,
            label: r.label,
            kind: r.kind,
          };
          // Strict Z-order: the very first visible window / taskbar under the cursor wins!
          break;
        }
        if (r.kind === "screen" && !screenFallback) {
          screenFallback = {
            x: rx,
            y: ry,
            w: rw,
            h: rh,
            label: r.label,
            kind: r.kind,
          };
        }
      }
    }

    return topWindowOrTaskbar ?? screenFallback;
  };

  // Compute safe DPR capped to 12M pixels so macOS 5K/multi-display Retina WKWebView Metal IOSurface
  // NEVER overflows & turns blue during annotation box drawing! (Item #10)
  const computeSafeOverlayDpr = (vw: number, vh: number): number => {
    const raw = Math.min(window.devicePixelRatio || 1, 2);
    const maxPixels = 12_000_000;
    const area = Math.max(1, vw * vh);
    const limitDpr = Math.sqrt(maxPixels / area);
    return Math.max(1, Math.min(raw, limitDpr));
  };

  // Resize backing canvas ONLY when viewport size / DPR changes — NEVER reallocate GPU buffer on every pointermove! (Item #10)
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const dpr = computeSafeOverlayDpr(vw, vh);
    const targetW = Math.round(vw * dpr);
    const targetH = Math.round(vh * dpr);
    if (canvas.width !== targetW || canvas.height !== targetH) {
      canvas.width = targetW;
      canvas.height = targetH;
    }
  }, [viewportTick, imgEl]);

  // Render ONLY translucent dim mask + crop handles + annotations on the lightweight transparent overlay canvas
  // (The frozen desktop image sits in a GPU-cached <img> layer underneath -> zero flicker, zero blue-screen freeze!)
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !imgEl) return;

    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const dpr = computeSafeOverlayDpr(vw, vh);
    const targetW = Math.round(vw * dpr);
    const targetH = Math.round(vh * dpr);
    if (canvas.width !== targetW || canvas.height !== targetH) {
      canvas.width = targetW;
      canvas.height = targetH;
    }
    void viewportTick;

    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, vw, vh);

    const activeBox = crop && crop.w >= 2 && crop.h >= 2 ? crop : hoverSnap;

    // 2. Dim mask outside active box
    ctx.fillStyle = "rgba(8, 12, 22, 0.46)";
    if (!activeBox) {
      ctx.fillRect(0, 0, vw, vh);
    } else {
      ctx.fillRect(0, 0, vw, activeBox.y);
      ctx.fillRect(
        0,
        activeBox.y + activeBox.h,
        vw,
        vh - (activeBox.y + activeBox.h)
      );
      ctx.fillRect(0, activeBox.y, activeBox.x, activeBox.h);
      ctx.fillRect(
        activeBox.x + activeBox.w,
        activeBox.y,
        vw - (activeBox.x + activeBox.w),
        activeBox.h
      );

      if (crop && crop.w >= 2 && crop.h >= 2) {
        // Clip annotations inside crop region
        ctx.save();
        ctx.beginPath();
        ctx.rect(crop.x, crop.y, crop.w, crop.h);
        ctx.clip();

        for (const s of shapes) {
          drawSingleShape(ctx, s, false);
        }
        if (draftShape) {
          drawSingleShape(ctx, draftShape, false);
        }
        ctx.restore();

        // Selection border + 8 resize handles (4 corners + 4 edge midpoints)
        ctx.strokeStyle = "#4f8cff";
        ctx.lineWidth = 2;
        ctx.strokeRect(crop.x, crop.y, crop.w, crop.h);

        const hs = 8;
        ctx.fillStyle = "#ffffff";
        ctx.strokeStyle = "#4f8cff";
        ctx.lineWidth = 1.6;
        const handles = [
          [crop.x, crop.y],
          [crop.x + crop.w / 2, crop.y],
          [crop.x + crop.w, crop.y],
          [crop.x + crop.w, crop.y + crop.h / 2],
          [crop.x + crop.w, crop.y + crop.h],
          [crop.x + crop.w / 2, crop.y + crop.h],
          [crop.x, crop.y + crop.h],
          [crop.x, crop.y + crop.h / 2],
        ];
        for (const [hx, hy] of handles) {
          ctx.fillRect(hx - hs / 2, hy - hs / 2, hs, hs);
          ctx.strokeRect(hx - hs / 2, hy - hs / 2, hs, hs);
        }
      } else if (hoverSnap) {
        // Auto-snapped window/element highlight frame
        ctx.strokeStyle = "#22d3ee";
        ctx.lineWidth = 2.5;
        ctx.strokeRect(hoverSnap.x, hoverSnap.y, hoverSnap.w, hoverSnap.h);
      }
    }
  }, [imgEl, crop, hoverSnap, shapes, draftShape, viewportTick]);

  // Render 12× Pixel-Level Magnifier Loupe around active cursor / corner / edge!
  useEffect(() => {
    const lCanvas = loupeCanvasRef.current;
    if (!lCanvas || !imgEl || !loupePoint) return;

    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const scaleX = imgEl.naturalWidth / vw;
    const scaleY = imgEl.naturalHeight / vh;

    const px = Math.max(
      0,
      Math.min(imgEl.naturalWidth - 1, Math.round(loupePoint.x * scaleX))
    );
    const py = Math.max(
      0,
      Math.min(imgEl.naturalHeight - 1, Math.round(loupePoint.y * scaleY))
    );

    const ctx = lCanvas.getContext("2d");
    if (!ctx) return;

    const lw = lCanvas.width; // 156
    const lh = lCanvas.height; // 108
    const zoom = 12;
    const sampleW = lw / zoom; // 13 px
    const sampleH = lh / zoom; // 9 px

    ctx.imageSmoothingEnabled = false;
    ctx.fillStyle = "#0b101b";
    ctx.fillRect(0, 0, lw, lh);

    ctx.drawImage(
      imgEl,
      px - sampleW / 2,
      py - sampleH / 2,
      sampleW,
      sampleH,
      0,
      0,
      lw,
      lh
    );

    // Clean 12x magnified pixels — NO thin grid lines or lines crossing the center pixel! (Item #7)
    const cx = Math.floor(lw / 2 / zoom) * zoom;
    const cy = Math.floor(lh / 2 / zoom) * zoom;
    const midX = cx + zoom / 2;
    const midY = cy + zoom / 2;
    ctx.strokeStyle = "rgba(34, 211, 238, 0.8)";
    ctx.lineWidth = 1.5;
    ctx.beginPath();
    // Stop crosshair cleanly at outer edges of the center red pixel box
    ctx.moveTo(midX, 0);
    ctx.lineTo(midX, cy);
    ctx.moveTo(midX, cy + zoom);
    ctx.lineTo(midX, lh);
    ctx.moveTo(0, midY);
    ctx.lineTo(cx, midY);
    ctx.moveTo(cx + zoom, midY);
    ctx.lineTo(lw, midY);
    ctx.stroke();

    ctx.strokeStyle = "#ff3b30";
    ctx.lineWidth = 1.6;
    ctx.strokeRect(cx, cy, zoom, zoom);

    if (pixelSamplerRef.current) {
      try {
        const d = pixelSamplerRef.current.getImageData(px, py, 1, 1).data;
        const hex =
          "#" +
          [d[0], d[1], d[2]]
            .map((v) => v.toString(16).padStart(2, "0").toUpperCase())
            .join("");
        setPixelInfo({
          px,
          py,
          hex,
          rgb: `${d[0]}, ${d[1]}, ${d[2]}`,
        });
      } catch {
        // ignore
      }
    }
  }, [imgEl, loupePoint]);

  const exportCroppedDataUrl = (): {
    dataUrl: string;
    width: number;
    height: number;
  } | null => {
    if (!imgEl || !crop || crop.w < 2 || crop.h < 2) return null;
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const scaleX = imgEl.naturalWidth / vw;
    const scaleY = imgEl.naturalHeight / vh;

    const outW = Math.max(1, Math.round(crop.w * scaleX));
    const outH = Math.max(1, Math.round(crop.h * scaleY));

    const off = document.createElement("canvas");
    off.width = outW;
    off.height = outH;
    const octx = off.getContext("2d");
    if (!octx) return null;

    octx.drawImage(
      imgEl,
      crop.x * scaleX,
      crop.y * scaleY,
      crop.w * scaleX,
      crop.h * scaleY,
      0,
      0,
      outW,
      outH
    );

    octx.save();
    octx.scale(scaleX, scaleY);
    octx.translate(-crop.x, -crop.y);
    for (const s of shapes) {
      drawSingleShape(octx, s, false);
    }
    octx.restore();

    return {
      dataUrl: off.toDataURL("image/png"),
      width: outW,
      height: outH,
    };
  };

  const handleComplete = async (
    action: "copy" | "whiteboard" | "ocr" | "ocr_quick" | "p2p" | "preview"
  ) => {
    const exported = exportCroppedDataUrl();
    if (!exported) return;
    await finishRegionCapture(
      action,
      exported.dataUrl,
      exported.width,
      exported.height
    );
  };

  const runOverlayOcrExtraction = async (dataUrl: string): Promise<string> => {
    try {
      const res = await ocrRecognizeNative(dataUrl);
      const cleaned = (res?.text || "").trim();
      if (cleaned) return cleaned;
    } catch {
      // fallback to WASM below
    }
    try {
      const { createWorker } = await import("tesseract.js");
      let wasmLang = "chi_sim+eng";
      try {
        const saved = localStorage.getItem("cineecatch_ocr_engine_cfg_v1");
        if (saved) {
          const p = JSON.parse(saved);
          if (p.wasmLang) wasmLang = p.wasmLang;
        }
      } catch {
        // ignore
      }
      const worker = await createWorker(wasmLang);
      const out = await worker.recognize(dataUrl);
      await worker.terminate();
      return (out?.data?.text || "").trim();
    } catch {
      return "";
    }
  };

  // v0.36.0 Item #2: Icon-only Quick OCR in screenshot box toolbar — NEVER jumps to OCR tab!
  // - Compact Mode: silently recognizes & copies directly to clipboard (no popup!)
  // - Standard Mode: pops up compact floating text window right inside overlay with 4 icon-only buttons
  //   (Recognize / Merge Lines / Copy All / Push)
  const handleQuickOcr = async (forceStayInPopup = false) => {
    const exported = exportCroppedDataUrl();
    if (!exported || quickOcrBusy) return;
    setQuickOcrBusy(true);
    setQuickOcrCopied(false);
    const stayInPopup = forceStayInPopup || uiMode === "standard";
    if (stayInPopup) {
      setQuickOcrOpen(true);
      setQuickOcrStatus(uiLang === "zh" ? "识别中..." : "Recognizing...");
    }
    try {
      const cleaned = await runOverlayOcrExtraction(exported.dataUrl);
      if (!stayInPopup) {
        if (cleaned) {
          await copyTextToClipboard(cleaned);
          await finishRegionCapture(
            "ocr_quick",
            exported.dataUrl,
            exported.width,
            exported.height
          );
        } else {
          await finishRegionCapture("cancel");
        }
        return;
      }
      setQuickOcrText(cleaned);
      setQuickOcrStatus(
        cleaned
          ? ""
          : uiLang === "zh"
          ? "未检测到文字"
          : "No text detected"
      );
    } catch (err) {
      if (stayInPopup) {
        setQuickOcrStatus(String(err));
      } else {
        await finishRegionCapture("cancel");
      }
    } finally {
      setQuickOcrBusy(false);
    }
  };

  const handleSaveFile = async () => {
    const exported = exportCroppedDataUrl();
    if (!exported) return;
    const saved = await saveImageWithDialog(
      exported.dataUrl,
      formatCineeCatchFilename("Capture", "png")
    );
    if (saved) {
      await finishRegionCapture("cancel");
    }
  };

  const handlePointerDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    // Prevent macOS WKWebView native blue drag-selection highlight over canvas/img! (Item #10)
    e.preventDefault();
    try {
      e.currentTarget.setPointerCapture(e.pointerId);
    } catch {
      // ignore
    }
    if (e.button === 2) {
      if (crop) {
        setCrop(null);
        setShapes([]);
        setActiveTool(null);
      } else {
        finishRegionCapture("cancel");
      }
      return;
    }

    const pt = { x: e.clientX, y: e.clientY };

    // Annotation drawing inside committed crop
    if (crop && activeTool) {
      if (
        pt.x < crop.x ||
        pt.x > crop.x + crop.w ||
        pt.y < crop.y ||
        pt.y > crop.y + crop.h
      ) {
        return;
      }

      if (activeTool === "badge") {
        setShapes((prev) => [
          ...prev,
          {
            id: makeId(),
            tool: "badge",
            color: strokeColor,
            strokeWidth,
            start: pt,
            badgeNumber: badgeCounter,
          },
        ]);
        setBadgeCounter((n) => n + 1);
        return;
      }

      if (activeTool === "text") {
        setTextInputPos(pt);
        setTextInputVal("");
        return;
      }

      setDraftShape({
        id: makeId(),
        tool: activeTool,
        color: strokeColor,
        strokeWidth: activeTool === "highlighter" ? strokeWidth * 4 : strokeWidth,
        points:
          activeTool === "pen" || activeTool === "highlighter" ? [pt] : undefined,
        start: pt,
        end: pt,
      });
      return;
    }

    // If crop already exists, check if user grabbed a corner/edge handle or inside to move!
    if (crop) {
      const hit = hitTestHandle(pt, crop);
      if (hit === "move") {
        setDragAction({ type: "move", origin: pt, startCrop: { ...crop } });
        setLoupePoint(null);
        return;
      }
      if (hit) {
        setDragAction({
          type: "resize",
          handle: hit,
          origin: pt,
          startCrop: { ...crop },
        });
        setLoupePoint(pt);
        return;
      }
      // Clicked outside existing crop -> start fresh selection
    }

    // Start new region drag (with smart-snap fallback if user just clicks without dragging!)
    const snap = findBestSnapAt(pt.x, pt.y);
    setDragAction({
      type: "create",
      origin: pt,
      snapFallback: snap ? { x: snap.x, y: snap.y, w: snap.w, h: snap.h } : null,
    });
    setCrop({ x: pt.x, y: pt.y, w: 0, h: 0 });
    setShapes([]);
    setActiveTool(null);
    setLoupePoint(pt);
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const pt = { x: e.clientX, y: e.clientY };
    setCursorPos(pt);

    if (draftShape) {
      if (draftShape.tool === "pen" || draftShape.tool === "highlighter") {
        setDraftShape({
          ...draftShape,
          points: [...(draftShape.points ?? []), pt],
        });
      } else {
        setDraftShape({ ...draftShape, end: pt });
      }
      return;
    }

    if (dragAction?.type === "create") {
      const x = Math.min(dragAction.origin.x, pt.x);
      const y = Math.min(dragAction.origin.y, pt.y);
      const w = Math.abs(pt.x - dragAction.origin.x);
      const h = Math.abs(pt.y - dragAction.origin.y);
      setCrop({ x, y, w, h });
      setLoupePoint(pt);
      return;
    }

    if (dragAction?.type === "move") {
      const dx = pt.x - dragAction.origin.x;
      const dy = pt.y - dragAction.origin.y;
      const nx = Math.max(
        0,
        Math.min(window.innerWidth - dragAction.startCrop.w, dragAction.startCrop.x + dx)
      );
      const ny = Math.max(
        0,
        Math.min(window.innerHeight - dragAction.startCrop.h, dragAction.startCrop.y + dy)
      );
      setCrop({
        x: nx,
        y: ny,
        w: dragAction.startCrop.w,
        h: dragAction.startCrop.h,
      });
      return;
    }

    if (dragAction?.type === "resize") {
      const s = dragAction.startCrop;
      let left = s.x;
      let top = s.y;
      let right = s.x + s.w;
      let bottom = s.y + s.h;

      const h = dragAction.handle;
      if (h.includes("w")) left = Math.max(0, Math.min(window.innerWidth, pt.x));
      if (h.includes("e")) right = Math.max(0, Math.min(window.innerWidth, pt.x));
      if (h.includes("n")) top = Math.max(0, Math.min(window.innerHeight, pt.y));
      if (h.includes("s")) bottom = Math.max(0, Math.min(window.innerHeight, pt.y));

      const nx = Math.min(left, right);
      const ny = Math.min(top, bottom);
      const nw = Math.max(4, Math.abs(right - left));
      const nh = Math.max(4, Math.abs(bottom - top));
      setCrop({ x: nx, y: ny, w: nw, h: nh });

      // Focus pixel magnifier on the exact corner/edge being dragged!
      const focusX = h.includes("w")
        ? left
        : h.includes("e")
        ? right
        : pt.x;
      const focusY = h.includes("n")
        ? top
        : h.includes("s")
        ? bottom
        : pt.y;
      setLoupePoint({ x: focusX, y: focusY });
      return;
    }

    // Idle hover:
    if (!crop) {
      setHoverSnap(findBestSnapAt(pt.x, pt.y));
      setLoupePoint(pt);
    } else if (!activeTool) {
      const h = hitTestHandle(pt, crop);
      setHoverHandle(h);
      // Show loupe automatically when hovering near any corner/edge handle too!
      if (h && h !== "move") {
        setLoupePoint(pt);
      } else {
        setLoupePoint(null);
      }
    } else {
      setLoupePoint(null);
    }
  };

  const handlePointerUp = (e: React.PointerEvent<HTMLCanvasElement>) => {
    try {
      if (e.currentTarget.hasPointerCapture(e.pointerId)) {
        e.currentTarget.releasePointerCapture(e.pointerId);
      }
    } catch {
      // ignore
    }
    if (draftShape) {
      setShapes((prev) => [...prev, draftShape]);
      setDraftShape(null);
      return;
    }

    if (dragAction?.type === "create") {
      // If user clicked without dragging (>5px), snap immediately to the auto-detected window/element!
      if (crop && (crop.w < 6 || crop.h < 6)) {
        if (dragAction.snapFallback) {
          setCrop(dragAction.snapFallback);
        } else {
          setCrop(null);
        }
      }
      setDragAction(null);
      setLoupePoint(null);
      return;
    }

    if (dragAction) {
      setDragAction(null);
      setLoupePoint(null);
    }
  };

  const commitTextShape = () => {
    if (textInputPos && textInputVal.trim()) {
      setShapes((prev) => [
        ...prev,
        {
          id: makeId(),
          tool: "text",
          color: strokeColor,
          strokeWidth,
          start: textInputPos,
          text: textInputVal,
        },
      ]);
    }
    setTextInputPos(null);
    setTextInputVal("");
  };

  const selectFullScreen = () => {
    setCrop({ x: 0, y: 0, w: window.innerWidth, h: window.innerHeight });
    setLoupePoint(null);
  };

  // Smart single-row toolbar placement: ALWAYS stays 100% inside viewport! (Item #6)
  const estToolbarW = toolbarRef.current?.offsetWidth || 700;
  const estToolbarH = toolbarRef.current?.offsetHeight || 42;
  const toolbarStyle: React.CSSProperties = crop
    ? (() => {
        const vw = window.innerWidth;
        const vh = window.innerHeight;
        const left = Math.max(
          8,
          Math.min(crop.x + crop.w - estToolbarW, vw - estToolbarW - 8)
        );
        let top = crop.y + crop.h + 10;
        if (top + estToolbarH + 8 > vh) {
          top = crop.y - estToolbarH - 10;
        }
        if (top < 8) {
          top = Math.max(8, Math.min(crop.y + crop.h - estToolbarH - 10, vh - estToolbarH - 8));
        }
        return { left, top };
      })()
    : {};

  // Compute physical pixel dimensions for measurement badge
  const scaleX = imgEl ? imgEl.naturalWidth / window.innerWidth : 1;
  const scaleY = imgEl ? imgEl.naturalHeight / window.innerHeight : 1;
  const displayBox = crop && crop.w >= 2 && crop.h >= 2 ? crop : hoverSnap;
  const physW = displayBox ? Math.round(displayBox.w * scaleX) : 0;
  const physH = displayBox ? Math.round(displayBox.h * scaleY) : 0;

  // Smart loupe position (avoid edges)
  const loupeStyle: React.CSSProperties = loupePoint
    ? {
        left:
          loupePoint.x + 195 < window.innerWidth
            ? loupePoint.x + 20
            : Math.max(12, loupePoint.x - 186),
        top:
          loupePoint.y + 175 < window.innerHeight
            ? loupePoint.y + 20
            : Math.max(12, loupePoint.y - 168),
      }
    : {};

  const showLoupe =
    !!loupePoint &&
    (!crop ||
      dragAction?.type === "create" ||
      dragAction?.type === "resize" ||
      (hoverHandle !== null && hoverHandle !== "move"));

  return (
    <div className="overlay-root" onContextMenu={(e) => e.preventDefault()}>
      {snapshot?.image_base64 && (
        <img
          src={snapshot.image_base64}
          alt=""
          draggable={false}
          className="overlay-bg-img"
        />
      )}
      <canvas
        ref={canvasRef}
        tabIndex={0}
        className="overlay-canvas"
        style={{
          cursor: cursorForHandle(hoverHandle, !!activeTool),
          outline: "none",
        }}
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={handlePointerUp}
        onDoubleClick={() => {
          if (crop && crop.w > 4 && crop.h > 4 && !activeTool) {
            handleComplete("copy");
          }
        }}
      />

      {/* Top Hint Pill before selection */}
      {!crop && (
        <div className="overlay-hint-pill">
          <span>
            点击自动捕捉窗口/元素，或拖拽自定义框选 · Esc 取消 ·{" "}
            <button className="link-inline-btn" onClick={selectFullScreen}>
              <Maximize2 size={13} /> 截取全屏
            </button>
          </span>
          <span className="coord-badge">
            {Math.round(cursorPos.x * scaleX)}, {Math.round(cursorPos.y * scaleY)}
          </span>
        </div>
      )}

      {/* Pixel-Precision Size & Smart-Snap Label Badge */}
      {displayBox && displayBox.w > 8 && displayBox.h > 8 && (
        <div
          className="crop-size-badge"
          style={{
            left: Math.max(8, displayBox.x),
            top: Math.max(8, displayBox.y - 28),
          }}
        >
          {physW} × {physH} px
          {!crop && hoverSnap?.label ? ` · ${hoverSnap.label}` : ""}
        </div>
      )}

      {/* 12× Pixel-Level Magnifier Loupe with Crosshair, Coords & HEX/RGB */}
      {showLoupe && (
        <div className="capture-loupe-card" style={loupeStyle}>
          <canvas
            ref={loupeCanvasRef}
            width={156}
            height={108}
            className="capture-loupe-canvas"
          />
          {pixelInfo && (
            <div className="capture-loupe-meta">
              <div className="loupe-row">
                <span
                  className="loupe-color-swatch"
                  style={{ background: pixelInfo.hex }}
                />
                <code>{pixelInfo.hex}</code>
                <span>
                  ({pixelInfo.px}, {pixelInfo.py})
                </span>
              </div>
              {crop && crop.w > 2 && crop.h > 2 && (
                <div className="loupe-row dim">
                  <span>
                    {physW} × {physH} px
                  </span>
                  <span>RGB({pixelInfo.rgb})</span>
                </div>
              )}
            </div>
          )}
        </div>
      )}

      {/* Floating Inline Text Editor */}
      {textInputPos && (
        <input
          autoFocus
          className="overlay-text-input"
          style={{
            left: textInputPos.x,
            top: textInputPos.y - 14,
            color: strokeColor,
          }}
          placeholder="输入标注文字 (Enter)"
          value={textInputVal}
          onChange={(e) => setTextInputVal(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") commitTextShape();
            if (e.key === "Escape") setTextInputPos(null);
          }}
          onBlur={commitTextShape}
        />
      )}

      {/* Floating Single-Row Annotation & Action Toolbar (Item #6) */}
      {crop && crop.w > 8 && crop.h > 8 && !dragAction && (
        <div
          ref={toolbarRef}
          className="overlay-toolbar overlay-toolbar-single"
          style={toolbarStyle}
        >
          <div className="overlay-tool-group">
            {[
              { id: "rect" as const, Icon: Square, tip: "矩形" },
              { id: "ellipse" as const, Icon: Circle, tip: "椭圆" },
              { id: "arrow" as const, Icon: ArrowUpRight, tip: "箭头" },
              { id: "pen" as const, Icon: Pencil, tip: "画笔" },
              { id: "highlighter" as const, Icon: Highlighter, tip: "荧光笔" },
              { id: "mosaic" as const, Icon: Grid, tip: "马赛克" },
              { id: "badge" as const, Icon: Hash, tip: "序号" },
              { id: "text" as const, Icon: Type, tip: "文字" },
            ].map(({ id, Icon, tip }) => (
              <button
                key={id}
                title={tip}
                className={`ov-btn ${activeTool === id ? "active" : ""}`}
                onClick={() => setActiveTool(activeTool === id ? null : id)}
              >
                <Icon size={15} />
              </button>
            ))}

            <button
              title="撤销 (Ctrl+Z)"
              className="ov-btn"
              onClick={() => setShapes((prev) => prev.slice(0, -1))}
            >
              <Undo2 size={15} />
            </button>
          </div>

          <div className="overlay-divider" />

          <div className="overlay-color-group">
            {COLORS.map((c) => (
              <button
                key={c}
                title={c}
                className={`ov-color-dot ${strokeColor === c ? "active" : ""}`}
                style={{ background: c }}
                onClick={() => setStrokeColor(c)}
              />
            ))}
            <div className="ov-width-dropdown">
              <button
                type="button"
                className="ov-width-trigger"
                title="线条粗细"
                onClick={() => setWidthMenuOpen((o) => !o)}
              >
                <span
                  className="ov-width-line"
                  style={{
                    height: `${strokeWidth}px`,
                    backgroundColor: strokeColor,
                  }}
                />
                <span>{strokeWidth}px</span>
                <ChevronDown size={12} />
              </button>
              {widthMenuOpen && (
                <div className="ov-width-menu">
                  {[2, 3, 5, 8].map((w) => (
                    <button
                      key={w}
                      type="button"
                      className={`ov-width-item ${strokeWidth === w ? "active" : ""}`}
                      onClick={() => {
                        setStrokeWidth(w);
                        setWidthMenuOpen(false);
                      }}
                    >
                      <span className="ov-width-line-wrap">
                        <span
                          className="ov-width-line"
                          style={{
                            height: `${w}px`,
                            backgroundColor: strokeColor,
                          }}
                        />
                      </span>
                      <span>{w}px</span>
                    </button>
                  ))}
                </div>
              )}
            </div>
          </div>

          <div className="overlay-divider" />

          <div className="overlay-action-group">
            <button
              title={uiLang === "zh" ? "保存到本地 (Ctrl+S)" : "Save to Disk (Ctrl+S)"}
              className="ov-btn"
              onClick={handleSaveFile}
            >
              <Download size={15} />
            </button>
            <button
              title={
                uiMode === "standard"
                  ? uiLang === "zh"
                    ? "快捷图转文（弹出识别文字小窗）"
                    : "Quick OCR (Open result popup)"
                  : uiLang === "zh"
                  ? "快捷图转文（识别并直接复制到剪贴板）"
                  : "Quick OCR (Recognize & copy to clipboard)"
              }
              className={`ov-btn ${quickOcrOpen ? "active" : ""}`}
              disabled={quickOcrBusy}
              onClick={() => handleQuickOcr(false)}
            >
              {quickOcrBusy ? (
                <Loader2 size={15} className="spin" />
              ) : (
                <ScanText size={15} />
              )}
            </button>
            <button
              title={uiLang === "zh" ? "隔空投送" : "AirSync Beam"}
              className="ov-btn"
              onClick={() => handleComplete("p2p")}
            >
              <Send size={15} />
            </button>
            <button
              title={uiLang === "zh" ? "取消 (Esc)" : "Cancel (Esc)"}
              className="ov-btn danger"
              onClick={() => finishRegionCapture("cancel")}
            >
              <X size={15} />
            </button>
            <button
              title={
                uiLang === "zh"
                  ? "完成并复制到剪贴板 (Enter)"
                  : "Done & Copy to Clipboard (Enter)"
              }
              className="ov-btn confirm icon-only"
              onClick={() => handleComplete("copy")}
            >
              <Copy size={16} />
            </button>
          </div>
        </div>
      )}

      {/* Standard Mode Floating Quick OCR Result Popup (v0.36.0 Item #2) */}
      {quickOcrOpen && crop && (
        <div
          className="overlay-quick-ocr-popup"
          style={(() => {
            const popW = 340;
            const popH = 228;
            const vw = window.innerWidth;
            const vh = window.innerHeight;
            let left = crop.x + crop.w + 12;
            if (left + popW + 8 > vw) {
              left = crop.x - popW - 12;
            }
            if (left < 8) {
              left = Math.max(8, Math.min(crop.x, vw - popW - 8));
            }
            let top = crop.y;
            if (top + popH + 8 > vh) {
              top = Math.max(8, vh - popH - 12);
            }
            return { left, top, width: popW };
          })()}
          onPointerDown={(e) => e.stopPropagation()}
          onMouseDown={(e) => e.stopPropagation()}
          onClick={(e) => e.stopPropagation()}
        >
          <div className="quick-ocr-popup-head">
            <span className="quick-ocr-popup-title">
              <ScanText size={13} />
              {quickOcrStatus ? (
                <span className="quick-ocr-status-msg">{quickOcrStatus}</span>
              ) : null}
            </span>
            <button
              type="button"
              className="ov-btn quick-ocr-close-btn"
              title={uiLang === "zh" ? "关闭小窗 (Esc)" : "Close (Esc)"}
              onClick={() => {
                setQuickOcrOpen(false);
                setQuickOcrStatus("");
              }}
            >
              <X size={13} />
            </button>
          </div>
          <textarea
            className="quick-ocr-textarea"
            rows={6}
            value={quickOcrText}
            placeholder={
              quickOcrBusy
                ? uiLang === "zh"
                  ? "正在离线识别框选文字..."
                  : "Recognizing text..."
                : uiLang === "zh"
                ? "识别结果将显示在此处，可自由框选复制粘贴"
                : "Recognized text appears here..."
            }
            onChange={(e) => setQuickOcrText(e.target.value)}
          />
          <div className="quick-ocr-popup-actions">
            <button
              type="button"
              className="ov-btn"
              disabled={quickOcrBusy}
              title={uiLang === "zh" ? "重新识别" : "Recognize"}
              onClick={() => handleQuickOcr(true)}
            >
              {quickOcrBusy ? (
                <Loader2 size={14} className="spin" />
              ) : (
                <ScanText size={14} />
              )}
            </button>
            <button
              type="button"
              className="ov-btn"
              disabled={!quickOcrText.trim()}
              title={uiLang === "zh" ? "合并断行" : "Merge Broken Lines"}
              onClick={() => {
                setQuickOcrText((prev) => mergeBrokenLinesSmart(prev));
                setQuickOcrStatus(uiLang === "zh" ? "已合并断行" : "Lines merged");
              }}
            >
              <WrapText size={14} />
            </button>
            <button
              type="button"
              className="ov-btn"
              disabled={!quickOcrText.trim()}
              title={uiLang === "zh" ? "复制全文" : "Copy All"}
              onClick={async () => {
                if (!quickOcrText.trim()) return;
                await copyTextToClipboard(quickOcrText).catch(() => {});
                setQuickOcrCopied(true);
                setQuickOcrStatus(uiLang === "zh" ? "已复制全文" : "Copied");
                window.setTimeout(() => setQuickOcrCopied(false), 1600);
              }}
            >
              {quickOcrCopied ? <Check size={14} /> : <Copy size={14} />}
            </button>
            <button
              type="button"
              className="ov-btn"
              disabled={!quickOcrText.trim()}
              title={uiLang === "zh" ? "推送至已勾选设备" : "Push via AirSync"}
              onClick={async () => {
                if (!quickOcrText.trim()) return;
                setQuickOcrStatus(uiLang === "zh" ? "推送中..." : "Pushing...");
                try {
                  const n = await p2pPushTextAll(quickOcrText);
                  setQuickOcrStatus(
                    uiLang === "zh" ? `已推送至 ${n} 台设备` : `Pushed to ${n} device(s)`
                  );
                } catch (err) {
                  setQuickOcrStatus(String(err));
                }
              }}
            >
              <Send size={14} />
            </button>
          </div>
        </div>
      )}
    </div>
  );
};
