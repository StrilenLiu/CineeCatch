import React, { useEffect, useRef, useState } from "react";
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
  makeId,
  pickLocalImageAsDataUrl,
  readImageFromClipboard,
  saveImageWithDialog,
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
  defaultBoardBg: BoardBackground;
  exportPureBg?: boolean;
  baseImage: string | null;
  onClearBaseImage: () => void;
  onSetBaseImage: (dataUrl: string) => void;
  onSendToOcr: (dataUrl: string) => void;
  onSendToAirSync: (dataUrl: string) => void;
  onToast: (msg: string, kind?: "success" | "error" | "info") => void;
}

// Expanded rich 14-color palette so Row 1 fills & centers cleanly across screen widths
const PALETTE = [
  "#ef4444",
  "#f97316",
  "#f59e0b",
  "#eab308",
  "#84cc16",
  "#22c55e",
  "#10b981",
  "#06b6d4",
  "#3b82f6",
  "#6366f1",
  "#8b5cf6",
  "#ec4899",
  "#111827",
  "#ffffff",
];

export const WhiteboardStudioView: React.FC<WhiteboardStudioViewProps> = ({
  lang,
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
  const [tool, setTool] = useState<DrawTool>("pen");
  const [color, setColor] = useState("#ef4444");
  const [strokeWidth, setStrokeWidth] = useState(4);
  const [boardBg, setBoardBg] = useState<BoardBackground>(
    defaultBoardBg || "dots"
  );

  const [canvasSize, setCanvasSize] = useState({ width: 1280, height: 780 });
  const [bgImgEl, setBgImgEl] = useState<HTMLImageElement | null>(null);

  const [shapes, setShapes] = useState<AnnotationShape[]>([]);
  const [redoStack, setRedoStack] = useState<AnnotationShape[][]>([]);
  const [undoStack, setUndoStack] = useState<AnnotationShape[][]>([]);

  const [draftShape, setDraftShape] = useState<AnnotationShape | null>(null);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [dragMoveLast, setDragMoveLast] = useState<Point | null>(null);
  const [badgeSeq, setBadgeSeq] = useState(1);

  const [textEditor, setTextEditor] = useState<{
    canvasPt: Point;
    cssPt: Point;
    value: string;
  } | null>(null);

  const canvasRef = useRef<HTMLCanvasElement | null>(null);

  // Sync default board background when changed in Settings if no custom image loaded
  useEffect(() => {
    if (!baseImage && defaultBoardBg) {
      setBoardBg(defaultBoardBg);
    }
  }, [defaultBoardBg, baseImage]);

  useEffect(() => {
    if (!baseImage) {
      setBgImgEl(null);
      setCanvasSize({ width: 1280, height: 780 });
      return;
    }
    const img = new Image();
    img.onload = () => {
      setBgImgEl(img);
      setCanvasSize({
        width: Math.max(320, img.naturalWidth),
        height: Math.max(240, img.naturalHeight),
      });
      setShapes([]);
      setUndoStack([]);
      setRedoStack([]);
      setBadgeSeq(1);
    };
    img.src = baseImage;
  }, [baseImage]);

  useEffect(() => {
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
  });

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    canvas.width = canvasSize.width;
    canvas.height = canvasSize.height;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    if (bgImgEl) {
      ctx.clearRect(0, 0, canvasSize.width, canvasSize.height);
      ctx.drawImage(bgImgEl, 0, 0, canvasSize.width, canvasSize.height);
    } else {
      drawBoardBackground(ctx, canvasSize.width, canvasSize.height, boardBg);
    }

    for (const s of shapes) {
      drawSingleShape(ctx, s, s.id === selectedId);
    }
    if (draftShape) {
      drawSingleShape(ctx, draftShape, false);
    }
  }, [canvasSize, bgImgEl, boardBg, shapes, draftShape, selectedId]);

  const pushHistory = (nextShapes: AnnotationShape[]) => {
    setUndoStack((prev) => [...prev.slice(-39), shapes]);
    setRedoStack([]);
    setShapes(nextShapes);
  };

  const handleUndo = () => {
    if (undoStack.length === 0) return;
    const prev = undoStack[undoStack.length - 1];
    setRedoStack((r) => [...r, shapes]);
    setUndoStack((u) => u.slice(0, -1));
    setShapes(prev);
  };

  const handleRedo = () => {
    if (redoStack.length === 0) return;
    const next = redoStack[redoStack.length - 1];
    setUndoStack((u) => [...u, shapes]);
    setRedoStack((r) => r.slice(0, -1));
    setShapes(next);
  };

  const toCanvasPoint = (e: React.PointerEvent<HTMLCanvasElement>): Point => {
    const canvas = canvasRef.current!;
    const rect = canvas.getBoundingClientRect();
    const scaleX = canvas.width / rect.width;
    const scaleY = canvas.height / rect.height;
    return {
      x: (e.clientX - rect.left) * scaleX,
      y: (e.clientY - rect.top) * scaleY,
    };
  };

  const onPointerDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (textEditor) {
      commitText();
      return;
    }

    const pt = toCanvasPoint(e);

    if (tool === "select") {
      for (let i = shapes.length - 1; i >= 0; i--) {
        if (hitTestShape(shapes[i], pt)) {
          try {
            e.currentTarget.setPointerCapture(e.pointerId);
          } catch {
            // Safari/older WKWebView fallback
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
      // Safari/older WKWebView fallback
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
      const rect = canvasRef.current!.getBoundingClientRect();
      setTextEditor({
        canvasPt: pt,
        cssPt: { x: e.clientX - rect.left, y: e.clientY - rect.top },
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
    const pt = toCanvasPoint(e);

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

  const onPointerUp = () => {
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
    const off = document.createElement("canvas");
    off.width = canvasSize.width;
    off.height = canvasSize.height;
    const ctx = off.getContext("2d");
    if (!ctx) return null;

    if (bgImgEl) {
      ctx.drawImage(bgImgEl, 0, 0, canvasSize.width, canvasSize.height);
    } else {
      const exportBg: BoardBackground = exportPureBg
        ? boardBg === "dark"
          ? "dark"
          : "white"
        : boardBg;
      drawBoardBackground(ctx, canvasSize.width, canvasSize.height, exportBg);
    }
    for (const s of shapes) {
      drawSingleShape(ctx, s, false);
    }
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
    onClearBaseImage();
    setBoardBg(defaultBoardBg || "dots");
    setShapes([]);
    setUndoStack([]);
    setRedoStack([]);
    setBadgeSeq(1);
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
  // Show brush size slider only when drawing strokes/shapes/mosaic (not Select)
  const showStrokeSlider = tool !== "select";

  return (
    <div className="whiteboard-layout">
      {/* Smart Compact Studio Toolbar */}
      <div className="glass-card studio-toolbar">
        {/* Tools Row (Centered) */}
        <div className="tool-cluster">
          {toolButtons.map(([id, Icon, label]) => (
            <button
              key={id}
              title={label}
              className={`tool-icon-btn ${tool === id ? "active" : ""}`}
              onClick={() => setTool(id)}
            >
              <Icon size={15} />
              <span className="tool-label-mini">{label}</span>
            </button>
          ))}
        </div>

        {/* Conditional Row 1: Centered Color Swatches (hidden for Select & Mosaic!) */}
        {showColorPalette && (
          <div className="palette-centered-row">
            {PALETTE.map((c) => (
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

        {/* Row 2: Centered Brush Slider + Undo / Redo / Clear */}
        <div className="brush-and-history-centered-row">
          {showStrokeSlider && (
            <div className="brush-slider-pill">
              <span
                className="brush-dot-preview"
                style={{
                  width: Math.max(4, Math.min(13, strokeWidth)),
                  height: Math.max(4, Math.min(13, strokeWidth)),
                  background: showColorPalette ? color : "currentColor",
                }}
              />
              <input
                type="range"
                min={2}
                max={14}
                value={strokeWidth}
                onChange={(e) => setStrokeWidth(Number(e.target.value))}
                title={`${strokeWidth}px`}
                className="stroke-slider"
              />
            </div>
          )}

          <div className="history-btns-compact">
            <button
              className="btn btn-sm btn-ghost"
              disabled={undoStack.length === 0}
              onClick={handleUndo}
              title="Ctrl+Z"
            >
              <Undo2 size={15} />
            </button>
            <button
              className="btn btn-sm btn-ghost"
              disabled={redoStack.length === 0}
              onClick={handleRedo}
              title="Ctrl+Y"
            >
              <Redo2 size={15} />
            </button>
            <button
              className="btn btn-sm btn-outline"
              disabled={shapes.length === 0}
              onClick={() => {
                pushHistory([]);
                setBadgeSeq(1);
              }}
            >
              <Eraser size={14} /> {t.board.clear}
            </button>
          </div>
        </div>
      </div>

      {/* Compact Sub-bar: Equal-Width Button Groups (Item #2) */}
      <div className="glass-card studio-subbar">
        <div className="wb-equal-row-3">
          <button
            className="btn btn-sm btn-outline"
            onClick={handleNewBlankBoard}
          >
            <FilePlus2 size={14} /> {t.board.newBoard}
          </button>
          <button
            className="btn btn-sm btn-outline"
            onClick={handlePasteBackground}
          >
            <ClipboardPaste size={14} /> {t.board.pasteBg}
          </button>
          <button
            className="btn btn-sm btn-outline"
            onClick={handleImportBackground}
          >
            <FolderOpen size={14} /> {t.board.importBg}
          </button>
        </div>

        {!bgImgEl && (
          <div className="bg-style-pills centered-pills">
            {(
              [
                ["dots", t.board.bgDots],
                ["grid", t.board.bgGrid],
                ["white", t.board.bgWhite],
                ["dark", t.board.bgDark],
              ] as const
            ).map(([bgKey, label]) => (
              <button
                key={bgKey}
                className={`pill-btn ${boardBg === bgKey ? "active" : ""}`}
                onClick={() => {
                  setBoardBg(bgKey);
                  if (bgKey === "dark" && color === "#111827") {
                    setColor("#ffffff");
                  }
                }}
              >
                {label}
              </button>
            ))}
          </div>
        )}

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

      {/* Interactive Canvas Stage (Right-click full actions menu per Item #1) */}
      <div
        className="canvas-scroll-stage"
        onContextMenu={(e) => {
          e.preventDefault();
          e.stopPropagation();
          setBoardCtxMenu({
            x: Math.max(8, Math.min(e.clientX, window.innerWidth - 170)),
            y: Math.max(8, Math.min(e.clientY, window.innerHeight - 250)),
          });
        }}
      >
        <div className="canvas-frame">
          <canvas
            ref={canvasRef}
            className={`whiteboard-canvas ${
              tool === "select" && !selectedId ? "scroll-friendly" : ""
            }`}
            onPointerDown={onPointerDown}
            onPointerMove={onPointerMove}
            onPointerUp={onPointerUp}
          />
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
      </div>

      {boardCtxMenu && (
        <div
          className="floating-context-menu"
          style={{ left: boardCtxMenu.x, top: boardCtxMenu.y }}
          onClick={(e) => e.stopPropagation()}
        >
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
