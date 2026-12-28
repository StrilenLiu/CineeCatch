import React, { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  ArrowUpRight,
  Circle,
  ClipboardCheck,
  ClipboardPaste,
  Download,
  Eraser,
  FilePlus2,
  FolderOpen,
  Grid,
  Hash,
  Highlighter,
  Maximize2,
  Minus,
  MousePointer,
  Pencil,
  Redo2,
  RefreshCw,
  ScanText,
  Send,
  Square,
  Type,
  Undo2,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import type {
  AnnotationShape,
  BoardBackground,
  DrawTool,
  LangCode,
  Point,
} from "../types";
import {
  copyImageToClipboard,
  formatCineeCatchFilename,
  loadWhiteboardAutosaveDisk,
  makeId,
  pickLocalImageAsDataUrl,
  readImageFromClipboard,
  saveImageWithDialog,
  saveWhiteboardAutosaveDisk,
} from "../services/tauriBridge";
import {
  drawBoardBackground,
  drawSingleShape,
  hitTestShape,
  translateShape,
} from "../utils/canvasEngine";
import { getText } from "../i18n";

interface WhiteboardStudioViewProps {
  lang: LangCode;
  isVisible?: boolean;
  defaultBoardBg: BoardBackground;
  exportPureBg?: boolean;
  baseImage: string | null;
  onClearBaseImage: () => void;
  onSetBaseImage: (dataUrl: string) => void;
  onSendToOcr: (dataUrl: string) => void;
  onSendToAirSync: (dataUrl: string) => void;
  onToast: (msg: string, kind?: "success" | "error" | "info") => void;
}

// Rich 16-color palette: expands automatically on wide desktop & mobile landscape,
// progressively trims bridge/extra colors ONLY when narrow (Item #17)
const FULL_PALETTE = [
  "#ef4444", // red
  "#f43f5e", // rose (extra)
  "#f97316", // orange
  "#f59e0b", // amber (trim #1)
  "#eab308", // yellow
  "#84cc16", // lime (extra)
  "#22c55e", // green
  "#10b981", // emerald (trim #2)
  "#14b8a6", // teal (extra)
  "#06b6d4", // cyan
  "#3b82f6", // blue
  "#6366f1", // indigo (trim #3)
  "#8b5cf6", // purple
  "#ec4899", // pink (extra)
  "#64748b", // slate (extra)
  "#111827", // black
  "#ffffff", // white
];

// Core 9-color mobile portrait palette
const MOBILE_PALETTE = [
  "#ef4444",
  "#f97316",
  "#eab308",
  "#22c55e",
  "#06b6d4",
  "#3b82f6",
  "#8b5cf6",
  "#111827",
  "#ffffff",
];

const MIN_ZOOM = 0.25;
const MAX_ZOOM = 5.0;

function drawInfiniteBackground(
  ctx: CanvasRenderingContext2D,
  width: number,
  height: number,
  bg: BoardBackground,
  panX: number,
  panY: number,
  zoom: number
) {
  ctx.save();
  if (bg === "dark") {
    ctx.fillStyle = "#131722";
    ctx.fillRect(0, 0, width, height);
    const step = 14 * zoom;
    if (step >= 6) {
      ctx.strokeStyle = "rgba(255, 255, 255, 0.06)";
      ctx.lineWidth = 1;
      const startX = ((panX % step) + step) % step;
      const startY = ((panY % step) + step) % step;
      ctx.beginPath();
      for (let x = startX; x < width; x += step) {
        ctx.moveTo(x, 0);
        ctx.lineTo(x, height);
      }
      for (let y = startY; y < height; y += step) {
        ctx.moveTo(0, y);
        ctx.lineTo(width, y);
      }
      ctx.stroke();
    }
  } else {
    ctx.fillStyle = "#ffffff";
    ctx.fillRect(0, 0, width, height);
    if (bg === "grid") {
      const step = 14 * zoom;
      if (step >= 6) {
        ctx.strokeStyle = "#eef1f6";
        ctx.lineWidth = 1;
        const startX = ((panX % step) + step) % step;
        const startY = ((panY % step) + step) % step;
        ctx.beginPath();
        for (let x = startX; x < width; x += step) {
          ctx.moveTo(x, 0);
          ctx.lineTo(x, height);
        }
        for (let y = startY; y < height; y += step) {
          ctx.moveTo(0, y);
          ctx.lineTo(width, y);
        }
        ctx.stroke();
      }
    } else if (bg === "dots") {
      const step = 12 * zoom;
      if (step >= 6) {
        ctx.fillStyle = "rgba(148, 163, 184, 0.35)";
        const r = Math.max(0.65, Math.min(1.4, 0.85 * Math.sqrt(zoom)));
        const startX = ((panX % step) + step) % step;
        const startY = ((panY % step) + step) % step;
        for (let x = startX; x < width; x += step) {
          for (let y = startY; y < height; y += step) {
            ctx.beginPath();
            ctx.arc(x, y, r, 0, Math.PI * 2);
            ctx.fill();
          }
        }
      }
    }
  }
  ctx.restore();
}

export const WhiteboardStudioView: React.FC<WhiteboardStudioViewProps> = ({
  lang,
  isVisible = true,
  defaultBoardBg,
  exportPureBg = false,
  baseImage,
  onClearBaseImage,
  onSetBaseImage,
  onSendToOcr,
  onSendToAirSync,
  onToast,
}) => {
  const t = getText(lang);
  const [boardCtxMenu, setBoardCtxMenu] = useState<{ x: number; y: number } | null>(
    null
  );
  const boardMenuRef = useRef<HTMLDivElement | null>(null);
  useLayoutEffect(() => {
    const el = boardMenuRef.current;
    if (!boardCtxMenu || !el) return;
    const rect = el.getBoundingClientRect();
    const nx = Math.max(8, Math.min(boardCtxMenu.x, window.innerWidth - rect.width - 8));
    const ny = Math.max(8, Math.min(boardCtxMenu.y, window.innerHeight - rect.height - 8));
    if (Math.abs(nx - boardCtxMenu.x) > 1 || Math.abs(ny - boardCtxMenu.y) > 1) {
      setBoardCtxMenu({ x: nx, y: ny });
    }
  }, [boardCtxMenu]);
  const toolbarBoxRef = useRef<HTMLDivElement | null>(null);
  const stageRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);

  const [toolbarWidth, setToolbarWidth] = useState(960);
  const [viewportSize, setViewportSize] = useState({ width: 1000, height: 640 });
  const [zoom, setZoom] = useState(1);
  const [pan, setPan] = useState<Point>({ x: 0, y: 0 });
  const [isPanning, setIsPanning] = useState(false);

  const [tool, setTool] = useState<DrawTool>("pen");
  const [color, setColor] = useState("#ef4444");
  const [strokeWidth, setStrokeWidth] = useState(4);
  const [boardBg, setBoardBg] = useState<BoardBackground>(
    defaultBoardBg || "dots"
  );

  const [bgImgEl, setBgImgEl] = useState<HTMLImageElement | null>(null);
  const lastLoadedBaseImageRef = useRef<string | null>(null);
  const autosaveHydratedRef = useRef(false);

  const [shapes, setShapes] = useState<AnnotationShape[]>([]);
  const [redoStack, setRedoStack] = useState<AnnotationShape[][]>([]);
  const [undoStack, setUndoStack] = useState<AnnotationShape[][]>([]);

  const [draftShape, setDraftShape] = useState<AnnotationShape | null>(null);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [dragMoveLast, setDragMoveLast] = useState<Point | null>(null);
  const [badgeSeq, setBadgeSeq] = useState(1);
  const [redrawTick, setRedrawTick] = useState(0);

  const [textEditor, setTextEditor] = useState<{
    canvasPt: Point;
    cssPt: Point;
    value: string;
  } | null>(null);

  // Refs for smooth pan/zoom & multi-touch gestures
  const zoomRef = useRef(zoom);
  const panRef = useRef(pan);
  zoomRef.current = zoom;
  panRef.current = pan;

  const panModeRef = useRef<"none" | "pan" | "chord-zoom">("none");
  const lastMouseClientRef = useRef<Point>({ x: 0, y: 0 });
  const chordAnchorWorldRef = useRef<Point>({ x: 0, y: 0 });
  const chordAnchorLocalRef = useRef<Point>({ x: 0, y: 0 });

  // Touch multi-pointer tracking (pinch zoom + 2-finger pan + 1-finger long-press)
  const activeTouchesRef = useRef<Map<number, Point>>(new Map());
  const pinchPrevRef = useRef<{ dist: number; midX: number; midY: number } | null>(null);
  const longPressTimerRef = useRef<number | null>(null);
  const longPressStartRef = useRef<Point | null>(null);

  const clearLongPress = useCallback(() => {
    if (longPressTimerRef.current !== null) {
      window.clearTimeout(longPressTimerRef.current);
      longPressTimerRef.current = null;
    }
    longPressStartRef.current = null;
  }, []);

  // Measure toolbar & borderless full-area stage (ignore 0x0 when hidden so tab switch NEVER resets!)
  useEffect(() => {
    const tb = toolbarBoxRef.current;
    const st = stageRef.current;
    const updateSizes = () => {
      if (tb && tb.clientWidth > 0) {
        setToolbarWidth(tb.clientWidth);
      }
      if (st && st.clientWidth > 20 && st.clientHeight > 20) {
        setViewportSize((prev) =>
          prev.width === st.clientWidth && prev.height === st.clientHeight
            ? prev
            : { width: st.clientWidth, height: st.clientHeight }
        );
      }
    };
    updateSizes();
    const ro = new ResizeObserver(updateSizes);
    if (tb) ro.observe(tb);
    if (st) ro.observe(st);
    return () => ro.disconnect();
  }, []);

  // Force crisp redraw & re-measure whenever returning to Whiteboard tab (prevents WebKit/GPU canvas eviction!)
  useEffect(() => {
    if (!isVisible) return;
    const raf = window.requestAnimationFrame(() => {
      const tb = toolbarBoxRef.current;
      const st = stageRef.current;
      if (tb && tb.clientWidth > 0) setToolbarWidth(tb.clientWidth);
      if (st && st.clientWidth > 20 && st.clientHeight > 20) {
        setViewportSize({ width: st.clientWidth, height: st.clientHeight });
      }
      setRedrawTick((n) => n + 1);
    });
    return () => window.cancelAnimationFrame(raf);
  }, [isVisible]);

  useEffect(() => {
    if (!boardCtxMenu) return;
    const close = () => setBoardCtxMenu(null);
    window.addEventListener("click", close);
    window.addEventListener("scroll", close, true);
    return () => {
      window.removeEventListener("click", close);
      window.removeEventListener("scroll", close, true);
    };
  }, [boardCtxMenu]);

  // v0.36.0 Item #6: Auto-restore persisted Whiteboard RGBA PNG + editable strokes on app launch!
  useEffect(() => {
    let cancelled = false;
    loadWhiteboardAutosaveDisk()
      .then((saved) => {
        if (cancelled) return;
        if (saved && saved.state_json) {
          try {
            const parsed = JSON.parse(saved.state_json);
            if (Array.isArray(parsed.shapes) && parsed.shapes.length > 0) {
              setShapes(parsed.shapes);
            }
            if (parsed.boardBg) {
              setBoardBg(parsed.boardBg);
            }
            if (typeof parsed.badgeSeq === "number" && parsed.badgeSeq >= 1) {
              setBadgeSeq(parsed.badgeSeq);
            }
            if (typeof parsed.zoom === "number" && parsed.zoom >= MIN_ZOOM && parsed.zoom <= MAX_ZOOM) {
              setZoom(parsed.zoom);
            }
            if (parsed.pan && typeof parsed.pan.x === "number" && typeof parsed.pan.y === "number") {
              setPan({ x: parsed.pan.x, y: parsed.pan.y });
            }
            const imgToRestore = saved.base_image_base64 || (!parsed.shapes?.length ? saved.png_base64 : null);
            if (imgToRestore && !baseImage) {
              // Mark ref BEFORE setting image so restored shapes are NOT cleared!
              lastLoadedBaseImageRef.current = imgToRestore;
              onSetBaseImage(imgToRestore);
              const img = new Image();
              img.onload = () => {
                if (!cancelled) {
                  setBgImgEl(img);
                  setRedrawTick((n) => n + 1);
                }
              };
              img.src = imgToRestore;
            }
          } catch {
            // ignore corrupted autosave
          }
        }
        autosaveHydratedRef.current = true;
      })
      .catch(() => {
        autosaveHydratedRef.current = true;
      });
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // v0.36.0 Item #6: Debounced local persistence of Whiteboard RGBA PNG (with alpha transparency channel!) + state JSON
  useEffect(() => {
    if (!autosaveHydratedRef.current) return;
    const timer = window.setTimeout(() => {
      try {
        let pngBase64: string | null = null;
        if (bgImgEl || shapes.length > 0) {
          const off = document.createElement("canvas");
          if (bgImgEl) {
            off.width = Math.min(4096, Math.max(160, bgImgEl.naturalWidth));
            off.height = Math.min(4096, Math.max(120, bgImgEl.naturalHeight));
            const octx = off.getContext("2d");
            if (octx) {
              // Preserve transparent RGBA alpha channel — do NOT paint opaque solid backdrop!
              octx.clearRect(0, 0, off.width, off.height);
              octx.drawImage(bgImgEl, 0, 0, off.width, off.height);
              for (const s of shapes) {
                drawSingleShape(octx, s, false);
              }
              pngBase64 = off.toDataURL("image/png");
            }
          } else if (shapes.length > 0) {
            let minX = Infinity,
              minY = Infinity,
              maxX = -Infinity,
              maxY = -Infinity;
            for (const s of shapes) {
              const pad = Math.max(24, s.strokeWidth * 3);
              if (s.points) {
                for (const pt of s.points) {
                  if (pt.x - pad < minX) minX = pt.x - pad;
                  if (pt.y - pad < minY) minY = pt.y - pad;
                  if (pt.x + pad > maxX) maxX = pt.x + pad;
                  if (pt.y + pad > maxY) maxY = pt.y + pad;
                }
              }
              if (s.start) {
                const tw = s.tool === "text" && s.text ? Math.max(120, s.text.length * 18) : pad;
                const th = s.tool === "text" ? 42 : pad;
                if (s.start.x - pad < minX) minX = s.start.x - pad;
                if (s.start.y - pad < minY) minY = s.start.y - pad;
                if (s.start.x + tw > maxX) maxX = s.start.x + tw;
                if (s.start.y + th > maxY) maxY = s.start.y + th;
              }
              if (s.end) {
                if (s.end.x - pad < minX) minX = s.end.x - pad;
                if (s.end.y - pad < minY) minY = s.end.y - pad;
                if (s.end.x + pad > maxX) maxX = s.end.x + pad;
                if (s.end.y + pad > maxY) maxY = s.end.y + pad;
              }
            }
            const cropX = Math.floor(minX - 24);
            const cropY = Math.floor(minY - 24);
            const cropW = Math.min(4096, Math.max(120, Math.ceil(maxX - minX + 48)));
            const cropH = Math.min(4096, Math.max(120, Math.ceil(maxY - minY + 48)));
            off.width = cropW;
            off.height = cropH;
            const octx = off.getContext("2d");
            if (octx) {
              // Transparent RGBA PNG with full alpha channel!
              octx.clearRect(0, 0, cropW, cropH);
              octx.translate(-cropX, -cropY);
              for (const s of shapes) {
                drawSingleShape(octx, s, false);
              }
              pngBase64 = off.toDataURL("image/png");
            }
          }
        }
        saveWhiteboardAutosaveDisk({
          pngBase64,
          baseImageBase64: baseImage,
          stateJson: JSON.stringify({ shapes, boardBg, badgeSeq, pan, zoom }),
        }).catch(() => {});
      } catch {
        // ignore autosave errors
      }
    }, 900);
    return () => window.clearTimeout(timer);
  }, [shapes, boardBg, badgeSeq, baseImage, bgImgEl, pan, zoom]);

  // Sync default board background when changed in Settings if no custom image loaded
  useEffect(() => {
    if (!baseImage && defaultBoardBg) {
      setBoardBg(defaultBoardBg);
    }
  }, [defaultBoardBg, baseImage]);

  // Only reset drawings when baseImage genuinely changes to a NEW image (NEVER on tab switch!)
  useEffect(() => {
    if (baseImage === lastLoadedBaseImageRef.current) return;
    lastLoadedBaseImageRef.current = baseImage;

    if (!baseImage) {
      setBgImgEl(null);
      return;
    }
    const img = new Image();
    img.onload = () => {
      setBgImgEl(img);
      setShapes([]);
      setUndoStack([]);
      setRedoStack([]);
      setBadgeSeq(1);
      // Fit image nicely centered in viewport
      const st = stageRef.current;
      const vw = st?.clientWidth || viewportSize.width || 1000;
      const vh = st?.clientHeight || viewportSize.height || 640;
      const fitScale = Math.min(
        1,
        (vw - 24) / Math.max(1, img.naturalWidth),
        (vh - 24) / Math.max(1, img.naturalHeight)
      );
      const nextZoom = Math.max(MIN_ZOOM, Math.min(1, fitScale));
      setZoom(nextZoom);
      setPan({
        x: Math.round((vw - img.naturalWidth * nextZoom) / 2),
        y: Math.round((vh - img.naturalHeight * nextZoom) / 2),
      });
    };
    img.src = baseImage;
  }, [baseImage, viewportSize.height, viewportSize.width]);

  const pushHistory = useCallback(
    (nextShapes: AnnotationShape[]) => {
      setUndoStack((prev) => [...prev.slice(-39), shapes]);
      setRedoStack([]);
      setShapes(nextShapes);
    },
    [shapes]
  );

  const handleUndo = useCallback(() => {
    if (undoStack.length === 0) return;
    const prev = undoStack[undoStack.length - 1];
    setRedoStack((r) => [...r, shapes]);
    setUndoStack((u) => u.slice(0, -1));
    setShapes(prev);
  }, [shapes, undoStack]);

  const handleRedo = useCallback(() => {
    if (redoStack.length === 0) return;
    const next = redoStack[redoStack.length - 1];
    setUndoStack((u) => [...u, shapes]);
    setRedoStack((r) => r.slice(0, -1));
    setShapes(next);
  }, [redoStack, shapes]);

  useEffect(() => {
    if (!isVisible) return;
    const handler = (e: KeyboardEvent) => {
      if (textEditor) return;
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "z") {
        e.preventDefault();
        handleUndo();
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "y") {
        e.preventDefault();
        handleRedo();
      } else if ((e.key === "Delete" || e.key === "Backspace") && selectedId) {
        e.preventDefault();
        pushHistory(shapes.filter((s) => s.id !== selectedId));
        setSelectedId(null);
      }
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, [handleRedo, handleUndo, isVisible, pushHistory, selectedId, shapes, textEditor]);

  // Main infinite-canvas render loop
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const w = Math.max(100, viewportSize.width);
    const h = Math.max(100, viewportSize.height);
    if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
      canvas.width = Math.round(w * dpr);
      canvas.height = Math.round(h * dpr);
    }
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    ctx.save();
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);

    // 1. Infinite tiled background
    drawInfiniteBackground(ctx, w, h, boardBg, pan.x, pan.y, zoom);

    // 2. World-space transform
    ctx.save();
    ctx.translate(pan.x, pan.y);
    ctx.scale(zoom, zoom);

    if (bgImgEl) {
      ctx.drawImage(bgImgEl, 0, 0, bgImgEl.naturalWidth, bgImgEl.naturalHeight);
    }

    for (const s of shapes) {
      drawSingleShape(ctx, s, s.id === selectedId);
    }
    if (draftShape) {
      drawSingleShape(ctx, draftShape, false);
    }
    ctx.restore();
    ctx.restore();
  }, [viewportSize, pan, zoom, bgImgEl, boardBg, shapes, draftShape, selectedId, redrawTick]);

  const clientToLocal = (clientX: number, clientY: number): Point => {
    const rect = canvasRef.current!.getBoundingClientRect();
    return { x: clientX - rect.left, y: clientY - rect.top };
  };

  const clientToWorld = (clientX: number, clientY: number): Point => {
    const local = clientToLocal(clientX, clientY);
    return {
      x: (local.x - panRef.current.x) / zoomRef.current,
      y: (local.y - panRef.current.y) / zoomRef.current,
    };
  };

  const applyZoomPreset = (targetZoom: number, resetPan = false) => {
    const clamped = Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, targetZoom));
    const vw = viewportSize.width;
    const vh = viewportSize.height;
    if (resetPan) {
      if (bgImgEl) {
        setZoom(clamped);
        setPan({
          x: Math.round((vw - bgImgEl.naturalWidth * clamped) / 2),
          y: Math.round((vh - bgImgEl.naturalHeight * clamped) / 2),
        });
      } else {
        setZoom(clamped);
        setPan({ x: 0, y: 0 });
      }
      return;
    }
    const cx = vw / 2;
    const cy = vh / 2;
    const worldX = (cx - panRef.current.x) / zoomRef.current;
    const worldY = (cy - panRef.current.y) / zoomRef.current;
    setZoom(clamped);
    setPan({
      x: cx - worldX * clamped,
      y: cy - worldY * clamped,
    });
  };

  const handleWheel = (e: React.WheelEvent<HTMLCanvasElement>) => {
    e.preventDefault();
    const local = clientToLocal(e.clientX, e.clientY);
    const oldZoom = zoomRef.current;
    const factor = e.deltaY < 0 ? 1.12 : 1 / 1.12;
    const nextZoom = Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, oldZoom * factor));
    const worldX = (local.x - panRef.current.x) / oldZoom;
    const worldY = (local.y - panRef.current.y) / oldZoom;
    setZoom(nextZoom);
    setPan({
      x: local.x - worldX * nextZoom,
      y: local.y - worldY * nextZoom,
    });
  };

  const onPointerDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    setBoardCtxMenu(null);

    // Touch multi-pointer handling (pinch zoom + 2-finger pan + 1-finger long-press menu)
    if (e.pointerType === "touch") {
      activeTouchesRef.current.set(e.pointerId, { x: e.clientX, y: e.clientY });
      try {
        e.currentTarget.setPointerCapture(e.pointerId);
      } catch {
        // ignore
      }
      if (activeTouchesRef.current.size >= 2) {
        // Cancel any 1-finger draft stroke & long press; enter 2-finger pinch/pan!
        clearLongPress();
        setDraftShape(null);
        setDragMoveLast(null);
        const pts = Array.from(activeTouchesRef.current.values());
        const dist = Math.hypot(pts[1].x - pts[0].x, pts[1].y - pts[0].y);
        const midX = (pts[0].x + pts[1].x) / 2;
        const midY = (pts[0].y + pts[1].y) / 2;
        pinchPrevRef.current = { dist: Math.max(1, dist), midX, midY };
        return;
      }

      // Single finger down: arm 550ms long-press context menu
      clearLongPress();
      longPressStartRef.current = { x: e.clientX, y: e.clientY };
      const sx = e.clientX;
      const sy = e.clientY;
      longPressTimerRef.current = window.setTimeout(() => {
        setDraftShape(null);
        setDragMoveLast(null);
        setBoardCtxMenu({
          x: Math.max(8, Math.min(sx, window.innerWidth - 200)),
          y: Math.max(8, Math.min(sy, window.innerHeight - 430)),
        });
      }, 550);
    }

    // Desktop mouse strict button rules (Item #21):
    // - Right click (button 2): NEVER draw, reserved for context menu
    // - Middle click (button 1) or Left+Middle chord: Pan or Zoom, NEVER draw
    if (e.pointerType === "mouse") {
      if (e.button === 2) {
        return;
      }
      const leftHeld = (e.buttons & 1) !== 0 || e.button === 0;
      const midHeld = (e.buttons & 4) !== 0 || e.button === 1;

      if (leftHeld && midHeld) {
        // Left + Middle simultaneous drag -> smooth zoom!
        e.preventDefault();
        setDraftShape(null);
        setDragMoveLast(null);
        panModeRef.current = "chord-zoom";
        lastMouseClientRef.current = { x: e.clientX, y: e.clientY };
        chordAnchorLocalRef.current = clientToLocal(e.clientX, e.clientY);
        chordAnchorWorldRef.current = clientToWorld(e.clientX, e.clientY);
        setIsPanning(true);
        try {
          e.currentTarget.setPointerCapture(e.pointerId);
        } catch {
          // ignore
        }
        return;
      }
      if (midHeld) {
        // Middle mouse drag -> Pan canvas!
        e.preventDefault();
        panModeRef.current = "pan";
        lastMouseClientRef.current = { x: e.clientX, y: e.clientY };
        setIsPanning(true);
        try {
          e.currentTarget.setPointerCapture(e.pointerId);
        } catch {
          // ignore
        }
        return;
      }
      if (e.button !== 0) {
        return;
      }
    }

    if (textEditor) {
      commitText();
      return;
    }

    const pt = clientToWorld(e.clientX, e.clientY);

    if (tool === "select") {
      for (let i = shapes.length - 1; i >= 0; i--) {
        if (hitTestShape(shapes[i], pt)) {
          try {
            e.currentTarget.setPointerCapture(e.pointerId);
          } catch {
            // ignore
          }
          setSelectedId(shapes[i].id);
          setDragMoveLast(pt);
          setUndoStack((prev) => [...prev.slice(-39), shapes]);
          setRedoStack([]);
          return;
        }
      }
      setSelectedId(null);
      return;
    }

    try {
      e.currentTarget.setPointerCapture(e.pointerId);
    } catch {
      // ignore
    }
    setSelectedId(null);

    if (tool === "badge") {
      pushHistory([
        ...shapes,
        {
          id: makeId(),
          tool: "badge",
          color,
          strokeWidth,
          start: pt,
          badgeNumber: badgeSeq,
        },
      ]);
      setBadgeSeq((n) => n + 1);
      return;
    }

    if (tool === "text") {
      const local = clientToLocal(e.clientX, e.clientY);
      setTextEditor({
        canvasPt: pt,
        cssPt: local,
        value: "",
      });
      return;
    }

    const id = makeId();
    if (tool === "pen" || tool === "highlighter" || tool === "mosaic") {
      setDraftShape({
        id,
        tool,
        color,
        strokeWidth,
        points: [pt],
      });
    } else {
      setDraftShape({
        id,
        tool,
        color,
        strokeWidth,
        start: pt,
        end: pt,
      });
    }
  };

  const onPointerMove = (e: React.PointerEvent<HTMLCanvasElement>) => {
    // Handle mobile 2-finger pinch zoom & pan
    if (e.pointerType === "touch") {
      if (activeTouchesRef.current.has(e.pointerId)) {
        activeTouchesRef.current.set(e.pointerId, { x: e.clientX, y: e.clientY });
      }
      if (longPressStartRef.current) {
        const moved = Math.hypot(
          e.clientX - longPressStartRef.current.x,
          e.clientY - longPressStartRef.current.y
        );
        if (moved > 8) clearLongPress();
      }
      if (activeTouchesRef.current.size >= 2) {
        const pts = Array.from(activeTouchesRef.current.values());
        const dist = Math.max(1, Math.hypot(pts[1].x - pts[0].x, pts[1].y - pts[0].y));
        const midX = (pts[0].x + pts[1].x) / 2;
        const midY = (pts[0].y + pts[1].y) / 2;
        const prev = pinchPrevRef.current;
        if (prev) {
          const rect = canvasRef.current!.getBoundingClientRect();
          const localMidX = midX - rect.left;
          const localMidY = midY - rect.top;
          const oldZoom = zoomRef.current;
          const scaleRatio = dist / prev.dist;
          const nextZoom = Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, oldZoom * scaleRatio));
          const prevLocalMidX = prev.midX - rect.left;
          const prevLocalMidY = prev.midY - rect.top;
          const worldX = (prevLocalMidX - panRef.current.x) / oldZoom;
          const worldY = (prevLocalMidY - panRef.current.y) / oldZoom;
          setZoom(nextZoom);
          setPan({
            x: localMidX - worldX * nextZoom,
            y: localMidY - worldY * nextZoom,
          });
        }
        pinchPrevRef.current = { dist, midX, midY };
        return;
      }
    }

    // Handle desktop Middle-Pan and Left+Middle Zoom
    if (e.pointerType === "mouse") {
      const leftHeld = (e.buttons & 1) !== 0;
      const midHeld = (e.buttons & 4) !== 0;

      if (leftHeld && midHeld && panModeRef.current !== "chord-zoom") {
        setDraftShape(null);
        panModeRef.current = "chord-zoom";
        lastMouseClientRef.current = { x: e.clientX, y: e.clientY };
        chordAnchorLocalRef.current = clientToLocal(e.clientX, e.clientY);
        chordAnchorWorldRef.current = clientToWorld(e.clientX, e.clientY);
        setIsPanning(true);
      }

      if (panModeRef.current === "chord-zoom") {
        if (!leftHeld && !midHeld) {
          panModeRef.current = "none";
          setIsPanning(false);
          return;
        }
        const dx = e.clientX - lastMouseClientRef.current.x;
        const dy = e.clientY - lastMouseClientRef.current.y;
        lastMouseClientRef.current = { x: e.clientX, y: e.clientY };
        const delta = dx - dy;
        const factor = Math.pow(1.006, delta);
        const nextZoom = Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, zoomRef.current * factor));
        const anchorLocal = chordAnchorLocalRef.current;
        const anchorWorld = chordAnchorWorldRef.current;
        setZoom(nextZoom);
        setPan({
          x: anchorLocal.x - anchorWorld.x * nextZoom,
          y: anchorLocal.y - anchorWorld.y * nextZoom,
        });
        return;
      }

      if (panModeRef.current === "pan") {
        if (!midHeld) {
          panModeRef.current = "none";
          setIsPanning(false);
          return;
        }
        const dx = e.clientX - lastMouseClientRef.current.x;
        const dy = e.clientY - lastMouseClientRef.current.y;
        lastMouseClientRef.current = { x: e.clientX, y: e.clientY };
        setPan((prev) => ({ x: prev.x + dx, y: prev.y + dy }));
        return;
      }
    }

    const pt = clientToWorld(e.clientX, e.clientY);

    if (tool === "select" && selectedId && dragMoveLast) {
      const dx = pt.x - dragMoveLast.x;
      const dy = pt.y - dragMoveLast.y;
      setShapes((prev) =>
        prev.map((s) => (s.id === selectedId ? translateShape(s, dx, dy) : s))
      );
      setDragMoveLast(pt);
      return;
    }

    if (!draftShape) return;
    if (draftShape.points) {
      setDraftShape({
        ...draftShape,
        points: [...draftShape.points, pt],
      });
    } else {
      setDraftShape({
        ...draftShape,
        end: pt,
      });
    }
  };

  const onPointerUp = (e: React.PointerEvent<HTMLCanvasElement>) => {
    clearLongPress();
    if (e.pointerType === "touch") {
      activeTouchesRef.current.delete(e.pointerId);
      if (activeTouchesRef.current.size < 2) {
        pinchPrevRef.current = null;
      }
    }
    if (panModeRef.current !== "none") {
      if ((e.buttons & 4) === 0 && (e.buttons & 1) === 0) {
        panModeRef.current = "none";
        setIsPanning(false);
      } else if (panModeRef.current === "chord-zoom" && (e.buttons & 4) !== 0) {
        panModeRef.current = "pan";
        lastMouseClientRef.current = { x: e.clientX, y: e.clientY };
      } else {
        panModeRef.current = "none";
        setIsPanning(false);
      }
      return;
    }
    if (dragMoveLast) {
      setDragMoveLast(null);
      return;
    }
    if (draftShape) {
      pushHistory([...shapes, draftShape]);
      setDraftShape(null);
    }
  };

  const commitText = () => {
    if (textEditor && textEditor.value.trim()) {
      pushHistory([
        ...shapes,
        {
          id: makeId(),
          tool: "text",
          color,
          strokeWidth,
          start: textEditor.canvasPt,
          text: textEditor.value,
        },
      ]);
    }
    setTextEditor(null);
  };

  const exportCleanComposite = (): string | null => {
    const MAX_DIM = 8192;
    const MAX_PIXELS = 36_000_000;
    const off = document.createElement("canvas");
    if (bgImgEl) {
      const w = Math.max(320, bgImgEl.naturalWidth);
      const h = Math.max(240, bgImgEl.naturalHeight);
      if (w > MAX_DIM || h > MAX_DIM || w * h > MAX_PIXELS) {
        onToast(
          lang === "zh"
            ? `导出图像尺寸过大 (${w}×${h})，超过 8192px 上限，已取消导出`
            : `Export size too large (${w}×${h}), exceeds 8192px limit`,
          "error"
        );
        return null;
      }
      off.width = w;
      off.height = h;
      const ctx = off.getContext("2d");
      if (!ctx) return null;
      ctx.drawImage(bgImgEl, 0, 0, off.width, off.height);
      for (const s of shapes) {
        drawSingleShape(ctx, s, false);
      }
      return off.toDataURL("image/png");
    }

    // Smart bounding-box crop export for infinite whiteboard (Item #5)
    if (shapes.length > 0) {
      let minX = Infinity;
      let minY = Infinity;
      let maxX = -Infinity;
      let maxY = -Infinity;
      for (const s of shapes) {
        const pad = Math.max(24, s.strokeWidth * 3);
        if (s.points && s.points.length > 0) {
          for (const pt of s.points) {
            if (pt.x - pad < minX) minX = pt.x - pad;
            if (pt.y - pad < minY) minY = pt.y - pad;
            if (pt.x + pad > maxX) maxX = pt.x + pad;
            if (pt.y + pad > maxY) maxY = pt.y + pad;
          }
        }
        if (s.start) {
          const textW = s.tool === "text" && s.text ? Math.max(120, s.text.length * 18) : pad;
          const textH = s.tool === "text" ? 42 : pad;
          if (s.start.x - pad < minX) minX = s.start.x - pad;
          if (s.start.y - pad < minY) minY = s.start.y - pad;
          if (s.start.x + textW > maxX) maxX = s.start.x + textW;
          if (s.start.y + textH > maxY) maxY = s.start.y + textH;
        }
        if (s.end) {
          if (s.end.x - pad < minX) minX = s.end.x - pad;
          if (s.end.y - pad < minY) minY = s.end.y - pad;
          if (s.end.x + pad > maxX) maxX = s.end.x + pad;
          if (s.end.y + pad > maxY) maxY = s.end.y + pad;
        }
      }
      const margin = 36;
      const cropX = Math.floor(minX - margin);
      const cropY = Math.floor(minY - margin);
      const cropW = Math.max(160, Math.ceil(maxX - minX + margin * 2));
      const cropH = Math.max(120, Math.ceil(maxY - minY + margin * 2));
      if (cropW > MAX_DIM || cropH > MAX_DIM || cropW * cropH > MAX_PIXELS) {
        onToast(
          lang === "zh"
            ? `白板有效内容范围过大 (${cropW}×${cropH})，超过导出上限，请缩小绘制跨度后重试`
            : `Drawing bounds too large (${cropW}×${cropH}), exceeds export limit`,
          "error"
        );
        return null;
      }
      off.width = cropW;
      off.height = cropH;
      const ctx = off.getContext("2d");
      if (!ctx) return null;
      const exportBg: BoardBackground = exportPureBg
        ? boardBg === "dark"
          ? "dark"
          : "white"
        : boardBg;
      drawBoardBackground(ctx, off.width, off.height, exportBg);
      ctx.save();
      ctx.translate(-cropX, -cropY);
      for (const s of shapes) {
        drawSingleShape(ctx, s, false);
      }
      ctx.restore();
      return off.toDataURL("image/png");
    }

    off.width = Math.max(640, viewportSize.width);
    off.height = Math.max(420, viewportSize.height);
    const ctx = off.getContext("2d");
    if (!ctx) return null;
    const exportBg: BoardBackground = exportPureBg
      ? boardBg === "dark"
        ? "dark"
        : "white"
      : boardBg;
    drawBoardBackground(ctx, off.width, off.height, exportBg);
    return off.toDataURL("image/png");
  };

  const handleCopyBoard = async () => {
    const dataUrl = exportCleanComposite();
    if (!dataUrl) return;
    try {
      await copyImageToClipboard(dataUrl);
      onToast(
        lang === "zh"
          ? "白板画面已写入剪贴板 (Ctrl+V 粘贴)"
          : "Whiteboard copied to clipboard",
        "success"
      );
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleSaveBoard = async () => {
    const dataUrl = exportCleanComposite();
    if (!dataUrl) return;
    try {
      const saved = await saveImageWithDialog(
        dataUrl,
        formatCineeCatchFilename("Whiteboard", "png")
      );
      if (saved)
        onToast(
          lang === "zh" ? `已导出图像：${saved}` : `Saved: ${saved}`,
          "success"
        );
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleNewBlankBoard = () => {
    lastLoadedBaseImageRef.current = null;
    onClearBaseImage();
    setBgImgEl(null);
    setBoardBg(defaultBoardBg || "dots");
    setShapes([]);
    setUndoStack([]);
    setRedoStack([]);
    setBadgeSeq(1);
    setZoom(1);
    setPan({ x: 0, y: 0 });
    onToast(
      lang === "zh" ? "已切换至新建白板" : "Switched to new blank board",
      "info"
    );
  };

  const handleImportBackground = async () => {
    const picked = await pickLocalImageAsDataUrl();
    if (picked) {
      onSetBaseImage(picked.dataUrl);
      onToast(
        lang === "zh"
          ? `已载入底图：${picked.name}`
          : `Loaded image: ${picked.name}`,
        "success"
      );
    }
  };

  const handlePasteBackground = async () => {
    try {
      const dataUrl = await readImageFromClipboard();
      onSetBaseImage(dataUrl);
      onToast(
        lang === "zh" ? "已从剪贴板载入底图" : "Pasted image onto board",
        "success"
      );
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const toolButtons: readonly [DrawTool, React.FC<{ size?: number }>, string][] =
    [
      ["select", MousePointer, t.board.select],
      ["pen", Pencil, t.board.pen],
      ["highlighter", Highlighter, t.board.highlighter],
      ["line", Minus, t.board.line],
      ["arrow", ArrowUpRight, t.board.arrow],
      ["rect", Square, t.board.rect],
      ["ellipse", Circle, t.board.ellipse],
      ["mosaic", Grid, t.board.mosaic],
      ["badge", Hash, t.board.badge],
      ["text", Type, t.board.text],
    ];

  // Hide color palette when Select or Mosaic is active to save space!
  const showColorPalette = tool !== "select" && tool !== "mosaic";
  const showStrokeSlider = tool !== "select";

  // Smart adaptive palette based on actual toolbar width (Item #17):
  // Expands up to 17 rich colors on wide desktop or mobile landscape; trims progressively when narrow
  const isCompactPortrait = toolbarWidth < 500;
  const extraColors = new Set(["#f43f5e", "#84cc16", "#14b8a6", "#ec4899", "#64748b"]);
  const visiblePalette = isCompactPortrait
    ? MOBILE_PALETTE
    : FULL_PALETTE.filter((c) => {
        if (toolbarWidth < 900 && extraColors.has(c)) return false; // drop extra 5 colors first
        if (toolbarWidth < 740 && c === "#f59e0b") return false; // drop orange-yellow
        if (toolbarWidth < 680 && c === "#10b981") return false; // drop green-cyan
        if (toolbarWidth < 620 && c === "#6366f1") return false; // drop blue-purple
        return true;
      });

  return (
    <div className="whiteboard-layout">
      {/* Smart Compact Studio Toolbar (Items #9, #11, #18) */}
      <div ref={toolbarBoxRef} className="glass-card studio-toolbar">
        {/* Tools Row: 10 tools tightly packed & centered (Item #11) */}
        <div className="tool-cluster wb-tools-10col">
          {toolButtons.map(([id, Icon, label]) => (
            <button
              key={id}
              title={label}
              className={`tool-icon-btn ${tool === id ? "active" : ""}`}
              onClick={() => setTool(id)}
            >
              <Icon size={14} />
              <span className="tool-label-mini">{label}</span>
            </button>
          ))}
        </div>

        {/* Unified Row: Colors + (Slider + Undo/Redo/Clear kept on same row on Mobile! Item #9) */}
        <div className="wb-unified-controls-row">
          {showColorPalette && (
            <div className="wb-swatches-inline">
              {visiblePalette.map((c) => (
                <button
                  key={c}
                  className={`swatch-btn ${color === c ? "active" : ""}`}
                  style={{ backgroundColor: c }}
                  onClick={() => setColor(c)}
                />
              ))}
              <input
                type="color"
                value={color}
                onChange={(e) => setColor(e.target.value)}
                className="custom-color-input"
                title="Custom Color"
              />
            </div>
          )}

          <div className="wb-slider-history-row">
            {showStrokeSlider && (
              <div className="brush-slider-pill">
                <span className="brush-dot-slot">
                  <span
                    className="brush-dot-preview"
                    style={{
                      width: strokeWidth + 2,
                      height: strokeWidth + 2,
                      background: showColorPalette ? color : "currentColor",
                    }}
                  />
                </span>
                <div
                  className="custom-stroke-slider"
                  role="slider"
                  aria-label="Stroke Width"
                  aria-valuemin={1}
                  aria-valuemax={12}
                  aria-valuenow={Math.max(1, Math.min(12, strokeWidth))}
                  title={`${strokeWidth}px`}
                  onPointerDown={(e) => {
                    e.preventDefault();
                    const el = e.currentTarget;
                    try { el.setPointerCapture(e.pointerId); } catch { /* ignore */ }
                    const rect = el.getBoundingClientRect();
                    const frac = Math.max(0, Math.min(1, (e.clientX - rect.left) / Math.max(1, rect.width)));
                    setStrokeWidth(Math.round(1 + frac * 11));
                  }}
                  onPointerMove={(e) => {
                    if ((e.buttons & 1) === 0) return;
                    const rect = e.currentTarget.getBoundingClientRect();
                    const frac = Math.max(0, Math.min(1, (e.clientX - rect.left) / Math.max(1, rect.width)));
                    setStrokeWidth(Math.round(1 + frac * 11));
                  }}
                >
                  <div className="custom-stroke-track">
                    <div
                      className="custom-stroke-fill"
                      style={{
                        width: `${((Math.max(1, Math.min(12, strokeWidth)) - 1) / 11) * 100}%`,
                      }}
                    />
                  </div>
                  <div
                    className="custom-stroke-thumb"
                    style={{
                      left: `${((Math.max(1, Math.min(12, strokeWidth)) - 1) / 11) * 100}%`,
                    }}
                  />
                </div>
              </div>
            )}

            <div className="history-btns-compact">
              <button
                className="btn btn-sm btn-ghost"
                disabled={undoStack.length === 0}
                onClick={handleUndo}
                title="Ctrl+Z"
              >
                <Undo2 size={14} />
              </button>
              <button
                className="btn btn-sm btn-ghost"
                disabled={redoStack.length === 0}
                onClick={handleRedo}
                title="Ctrl+Y"
              >
                <Redo2 size={14} />
              </button>
              <button
                className="btn btn-sm btn-outline btn-pill"
                disabled={shapes.length === 0}
                onClick={() => {
                  pushHistory([]);
                  setBadgeSeq(1);
                }}
              >
                <Eraser size={13} /> {t.board.clear}
              </button>
            </div>
          </div>
        </div>
      </div>

      {/* Compact Sub-bar: Pill small buttons + Standard action buttons (Item #18) */}
      <div className="glass-card studio-subbar">
        <div className="wb-equal-row-3">
          <button
            className="btn btn-sm btn-outline btn-pill"
            onClick={handleNewBlankBoard}
          >
            <FilePlus2 size={14} /> {t.board.newBoard}
          </button>
          <button
            className="btn btn-sm btn-outline btn-pill"
            onClick={handlePasteBackground}
          >
            <ClipboardPaste size={14} /> {t.board.pasteBg}
          </button>
          <button
            className="btn btn-sm btn-outline btn-pill"
            onClick={handleImportBackground}
          >
            <FolderOpen size={14} /> {t.board.importBg}
          </button>
        </div>

        <div className="wb-equal-row-4">
          <button
            className="btn btn-sm btn-outline"
            onClick={() => {
              const out = exportCleanComposite();
              if (out) onSendToOcr(out);
            }}
          >
            <ScanText size={14} /> {t.board.toOcr}
          </button>
          <button
            className="btn btn-sm btn-outline"
            onClick={() => {
              const out = exportCleanComposite();
              if (out) onSendToAirSync(out);
            }}
          >
            <Send size={14} /> {t.board.toSync}
          </button>
          <button
            className="btn btn-sm btn-secondary"
            onClick={handleSaveBoard}
          >
            <Download size={14} /> {t.board.exportImg}
          </button>
          <button className="btn btn-sm btn-primary" onClick={handleCopyBoard}>
            <ClipboardCheck size={14} /> {t.board.copyImg}
          </button>
        </div>
      </div>

      {/* Borderless Infinite Pan/Zoom Canvas Stage (Item #21) */}
      <div
        ref={stageRef}
        className="canvas-scroll-stage canvas-infinite-stage"
        onContextMenu={(e) => {
          e.preventDefault();
          e.stopPropagation();
          setBoardCtxMenu({
            x: Math.max(8, Math.min(e.clientX, window.innerWidth - 200)),
            y: Math.max(8, Math.min(e.clientY, window.innerHeight - 430)),
          });
        }}
      >
        <canvas
          ref={canvasRef}
          className={`whiteboard-canvas whiteboard-infinite-canvas ${
            isPanning ? "panning" : ""
          }`}
          onWheel={handleWheel}
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={onPointerUp}
          onPointerCancel={onPointerUp}
        />

        {/* Subtle non-intrusive zoom badge when zoomed */}
        {Math.abs(zoom - 1) > 0.02 && (
          <button
            className="wb-zoom-badge btn-pill"
            title={lang === "zh" ? "点击还原 100%" : "Click to reset 100%"}
            onClick={() => applyZoomPreset(1, true)}
          >
            {Math.round(zoom * 100)}%
          </button>
        )}

        {textEditor && (
          <textarea
            autoFocus
            className="canvas-inline-textarea"
            style={{
              left: textEditor.cssPt.x,
              top: textEditor.cssPt.y,
              color,
            }}
            placeholder={t.board.inputPlaceholder}
            value={textEditor.value}
            onChange={(e) =>
              setTextEditor({ ...textEditor, value: e.target.value })
            }
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.shiftKey) {
                e.preventDefault();
                commitText();
              }
            }}
            onBlur={commitText}
          />
        )}
      </div>

      {boardCtxMenu && (
        <div
          ref={boardMenuRef}
          className="floating-context-menu"
          style={{ left: boardCtxMenu.x, top: boardCtxMenu.y }}
          onClick={(e) => e.stopPropagation()}
        >
          <button
            className="ctx-menu-item"
            onClick={() => {
              setBoardCtxMenu(null);
              applyZoomPreset(1.5);
            }}
          >
            <ZoomIn size={14} /> {lang === "zh" ? "放大 150%" : "Zoom 150%"}
          </button>
          <button
            className="ctx-menu-item"
            onClick={() => {
              setBoardCtxMenu(null);
              applyZoomPreset(2.0);
            }}
          >
            <ZoomIn size={14} /> {lang === "zh" ? "放大 200%" : "Zoom 200%"}
          </button>
          <button
            className="ctx-menu-item"
            onClick={() => {
              setBoardCtxMenu(null);
              applyZoomPreset(0.5);
            }}
          >
            <ZoomOut size={14} /> {lang === "zh" ? "缩小 50%" : "Zoom 50%"}
          </button>
          <button
            className="ctx-menu-item"
            onClick={() => {
              setBoardCtxMenu(null);
              applyZoomPreset(1.0, true);
            }}
          >
            <Maximize2 size={14} /> {lang === "zh" ? "还原 100%" : "Reset 100%"}
          </button>
          <div className="ctx-menu-divider" />
          <button
            className="ctx-menu-item"
            onClick={() => {
              setBoardCtxMenu(null);
              handleNewBlankBoard();
            }}
          >
            <FilePlus2 size={14} /> {t.board.newBoard}
          </button>
          <button
            className="ctx-menu-item"
            onClick={() => {
              setBoardCtxMenu(null);
              handlePasteBackground();
            }}
          >
            <ClipboardPaste size={14} /> {t.board.pasteBg}
          </button>
          <button
            className="ctx-menu-item"
            onClick={() => {
              setBoardCtxMenu(null);
              handleImportBackground();
            }}
          >
            <FolderOpen size={14} /> {t.board.importBg}
          </button>
          <div className="ctx-menu-divider" />
          <button
            className="ctx-menu-item"
            onClick={() => {
              setBoardCtxMenu(null);
              handleCopyBoard();
            }}
          >
            <ClipboardCheck size={14} /> {t.board.copyImg}
          </button>
          <button
            className="ctx-menu-item"
            onClick={() => {
              setBoardCtxMenu(null);
              handleSaveBoard();
            }}
          >
            <Download size={14} /> {t.board.exportImg}
          </button>
          <button
            className="ctx-menu-item"
            onClick={() => {
              setBoardCtxMenu(null);
              const out = exportCleanComposite();
              if (out) onSendToOcr(out);
            }}
          >
            <ScanText size={14} /> {t.board.toOcr}
          </button>
          <button
            className="ctx-menu-item"
            onClick={() => {
              setBoardCtxMenu(null);
              const out = exportCleanComposite();
              if (out) onSendToAirSync(out);
            }}
          >
            <Send size={14} /> {t.board.toSync}
          </button>
          {shapes.length > 0 && (
            <button
              className="ctx-menu-item"
              onClick={() => {
                setBoardCtxMenu(null);
                pushHistory([]);
                setBadgeSeq(1);
              }}
            >
              <Eraser size={14} /> {t.board.clear}
            </button>
          )}
          <div className="ctx-menu-divider" />
          <button
            className="ctx-menu-item"
            onClick={() => {
              setBoardCtxMenu(null);
              window.location.reload();
            }}
          >
            <RefreshCw size={14} /> {lang === "zh" ? "刷新" : "Reload"}
          </button>
        </div>
      )}
    </div>
  );
};
