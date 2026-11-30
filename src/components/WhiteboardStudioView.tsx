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
  ScanText,
  Send,
  Square,
  Type,
  Undo2,
} from "lucide-react";
import type { AnnotationShape, BoardBackground, DrawTool, Point } from "../types";
import {
  copyImageToClipboard,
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

interface WhiteboardStudioViewProps {
  baseImage: string | null;
  onClearBaseImage: () => void;
  onSetBaseImage: (dataUrl: string) => void;
  onSendToOcr: (dataUrl: string) => void;
  onSendToAirSync: (dataUrl: string) => void;
  onToast: (msg: string, kind?: "success" | "error" | "info") => void;
}

const PALETTE = [
  "#ef4444",
  "#f97316",
  "#eab308",
  "#22c55e",
  "#06b6d4",
  "#3b82f6",
  "#8b5cf6",
  "#ec4899",
  "#111827",
  "#ffffff",
];

export const WhiteboardStudioView: React.FC<WhiteboardStudioViewProps> = ({
  baseImage,
  onClearBaseImage,
  onSetBaseImage,
  onSendToOcr,
  onSendToAirSync,
  onToast,
}) => {
  const [tool, setTool] = useState<DrawTool>("pen");
  const [color, setColor] = useState("#ef4444");
  const [strokeWidth, setStrokeWidth] = useState(4);
  const [boardBg, setBoardBg] = useState<BoardBackground>("grid");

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

  // Load base image when switched from screenshot or imported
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

  // Keyboard shortcuts for Undo / Redo / Delete selected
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

  // Render Canvas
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
    e.currentTarget.setPointerCapture(e.pointerId);
    if (textEditor) {
      commitText();
      return;
    }

    const pt = toCanvasPoint(e);

    if (tool === "select") {
      for (let i = shapes.length - 1; i >= 0; i--) {
        if (hitTestShape(shapes[i], pt)) {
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

    setSelectedId(null);

    if (tool === "badge") {
      pushHistory([
        ...shapes,
        {
          id: crypto.randomUUID(),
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

    const id = crypto.randomUUID();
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
          id: crypto.randomUUID(),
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
      drawBoardBackground(ctx, canvasSize.width, canvasSize.height, boardBg);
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
      onToast("白板画面已写入内存剪贴板，可直接 Ctrl+V 粘贴", "success");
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
        `CineeCatch_Board_${Date.now()}.png`
      );
      if (saved) onToast(`已导出图像至：${saved}`, "success");
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleNewBlankBoard = () => {
    onClearBaseImage();
    setShapes([]);
    setUndoStack([]);
    setRedoStack([]);
    setBadgeSeq(1);
    onToast("已切换至全新空白白板", "info");
  };

  const handleImportBackground = async () => {
    const picked = await pickLocalImageAsDataUrl();
    if (picked) {
      onSetBaseImage(picked.dataUrl);
      onToast(`已载入标注底图：${picked.name}`, "success");
    }
  };

  const handlePasteBackground = async () => {
    try {
      const dataUrl = await readImageFromClipboard();
      onSetBaseImage(dataUrl);
      onToast("已从剪贴板载入底图", "success");
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  return (
    <div className="whiteboard-layout">
      {/* Top Studio Toolbar */}
      <div className="glass-card studio-toolbar">
        <div className="tool-cluster">
          {(
            [
              ["select", MousePointer, "选择移动"],
              ["pen", Pencil, "自由画笔"],
              ["highlighter", Highlighter, "荧光笔"],
              ["line", Minus, "直线"],
              ["arrow", ArrowUpRight, "箭头"],
              ["rect", Square, "矩形"],
              ["ellipse", Circle, "椭圆"],
              ["mosaic", Grid, "马赛克"],
              ["badge", Hash, "序号标贴"],
              ["text", Type, "文字批注"],
            ] as const
          ).map(([id, Icon, label]) => (
            <button
              key={id}
              title={label}
              className={`tool-icon-btn ${tool === id ? "active" : ""}`}
              onClick={() => setTool(id)}
            >
              <Icon size={17} />
              <span className="tool-label-mini">{label.slice(0, 2)}</span>
            </button>
          ))}
        </div>

        <div className="toolbar-sep" />

        <div className="palette-cluster">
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
            title="自定义颜色"
            value={color}
            onChange={(e) => setColor(e.target.value)}
            className="custom-color-input"
          />
          <input
            type="range"
            min={2}
            max={14}
            value={strokeWidth}
            onChange={(e) => setStrokeWidth(Number(e.target.value))}
            title={`笔触粗细: ${strokeWidth}px`}
            className="stroke-slider"
          />
        </div>

        <div className="toolbar-sep" />

        <div className="action-btn-group">
          <button
            className="btn btn-sm btn-ghost"
            disabled={undoStack.length === 0}
            onClick={handleUndo}
            title="撤销 (Ctrl+Z)"
          >
            <Undo2 size={16} />
          </button>
          <button
            className="btn btn-sm btn-ghost"
            disabled={redoStack.length === 0}
            onClick={handleRedo}
            title="重做 (Ctrl+Y)"
          >
            <Redo2 size={16} />
          </button>
          <button
            className="btn btn-sm btn-ghost"
            disabled={shapes.length === 0}
            onClick={() => {
              pushHistory([]);
              setBadgeSeq(1);
            }}
            title="清空涂鸦层（保留底图）"
          >
            <Eraser size={16} /> 清涂鸦
          </button>
        </div>
      </div>

      {/* Sub-bar: Background Mode & Export */}
      <div className="glass-card studio-subbar">
        <div className="action-btn-group">
          <button className="btn btn-sm btn-outline" onClick={handleNewBlankBoard}>
            <FilePlus2 size={15} /> 新建纯白板
          </button>
          <button className="btn btn-sm btn-outline" onClick={handlePasteBackground}>
            <ClipboardPaste size={15} /> 粘贴底图
          </button>
          <button className="btn btn-sm btn-outline" onClick={handleImportBackground}>
            <FolderOpen size={15} /> 导入底图
          </button>

          {!bgImgEl && (
            <div className="bg-style-pills">
              {(
                [
                  ["white", "纯白"],
                  ["grid", "方格"],
                  ["dots", "点阵"],
                  ["dark", "黑板"],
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
        </div>

        <div className="action-btn-group">
          <button
            className="btn btn-sm btn-outline"
            onClick={() => {
              const out = exportCleanComposite();
              if (out) onSendToOcr(out);
            }}
          >
            <ScanText size={15} /> 图转文
          </button>
          <button
            className="btn btn-sm btn-outline"
            onClick={() => {
              const out = exportCleanComposite();
              if (out) onSendToAirSync(out);
            }}
          >
            <Send size={15} /> 隔空投送
          </button>
          <button className="btn btn-sm btn-secondary" onClick={handleSaveBoard}>
            <Download size={15} /> 导出图像
          </button>
          <button className="btn btn-sm btn-primary" onClick={handleCopyBoard}>
            <ClipboardCheck size={15} /> 复制到剪贴板
          </button>
        </div>
      </div>

      {/* Interactive Canvas Stage */}
      <div className="canvas-scroll-stage">
        <div className="canvas-frame">
          <canvas
            ref={canvasRef}
            className="whiteboard-canvas"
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
              placeholder="输入文字 (Enter 确认, Shift+Enter 换行)"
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
    </div>
  );
};
