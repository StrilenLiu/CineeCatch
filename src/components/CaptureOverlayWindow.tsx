import React, { useEffect, useRef, useState } from "react";
import {
  ArrowUpRight,
  Check,
  Circle,
  Download,
  Grid,
  Hash,
  Highlighter,
  Maximize2,
  Pencil,
  ScanText,
  Send,
  Square,
  Type,
  Undo2,
  X,
} from "lucide-react";
import type { AnnotationShape, CapturedScreenPayload, DrawTool, Point } from "../types";
import {
  finishRegionCapture,
  getLatestCaptureSnapshot,
  saveImageWithDialog,
} from "../services/tauriBridge";
import { drawSingleShape } from "../utils/canvasEngine";

interface CropBox {
  x: number;
  y: number;
  w: number;
  h: number;
}

const COLORS = ["#ff3b30", "#ff9500", "#ffcc00", "#34c759", "#007aff", "#af52de", "#ffffff"];

export const CaptureOverlayWindow: React.FC = () => {
  const [snapshot, setSnapshot] = useState<CapturedScreenPayload | null>(null);
  const [imgEl, setImgEl] = useState<HTMLImageElement | null>(null);
  const [crop, setCrop] = useState<CropBox | null>(null);
  const [isSelecting, setIsSelecting] = useState(false);
  const [dragOrigin, setDragOrigin] = useState<Point | null>(null);
  const [cursorPos, setCursorPos] = useState<Point>({ x: 0, y: 0 });

  const [activeTool, setActiveTool] = useState<Exclude<DrawTool, "select"> | null>(null);
  const [strokeColor, setStrokeColor] = useState("#ff3b30");
  const [strokeWidth, setStrokeWidth] = useState(3);
  const [shapes, setShapes] = useState<AnnotationShape[]>([]);
  const [draftShape, setDraftShape] = useState<AnnotationShape | null>(null);
  const [badgeCounter, setBadgeCounter] = useState(1);
  const [textInputPos, setTextInputPos] = useState<Point | null>(null);
  const [textInputVal, setTextInputVal] = useState("");

  const canvasRef = useRef<HTMLCanvasElement | null>(null);

  useEffect(() => {
    getLatestCaptureSnapshot().then((snap) => {
      if (!snap) {
        finishRegionCapture("cancel");
        return;
      }
      setSnapshot(snap);
      const img = new Image();
      img.onload = () => setImgEl(img);
      img.src = snap.image_base64;
    });
  }, []);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        finishRegionCapture("cancel");
      } else if (e.key === "Enter" && crop && crop.w > 4 && crop.h > 4 && !textInputPos) {
        e.preventDefault();
        handleComplete("copy");
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "z") {
        e.preventDefault();
        setShapes((prev) => prev.slice(0, -1));
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s" && crop) {
        e.preventDefault();
        handleSaveFile();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  });

  // Render full-screen canvas with dark mask + cropped bright area + shapes
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !imgEl) return;

    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const dpr = window.devicePixelRatio || 1;
    canvas.width = Math.round(vw * dpr);
    canvas.height = Math.round(vh * dpr);

    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.scale(dpr, dpr);

    // Draw base frozen desktop screenshot
    ctx.drawImage(imgEl, 0, 0, vw, vh);

    // Dim mask outside crop
    ctx.fillStyle = "rgba(8, 12, 22, 0.52)";
    if (!crop || crop.w < 2 || crop.h < 2) {
      ctx.fillRect(0, 0, vw, vh);
    } else {
      ctx.fillRect(0, 0, vw, crop.y);
      ctx.fillRect(0, crop.y + crop.h, vw, vh - (crop.y + crop.h));
      ctx.fillRect(0, crop.y, crop.x, crop.h);
      ctx.fillRect(crop.x + crop.w, crop.y, vw - (crop.x + crop.w), crop.h);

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

      // Crisp selection border + corner handles
      ctx.strokeStyle = "#4f8cff";
      ctx.lineWidth = 1.8;
      ctx.strokeRect(crop.x, crop.y, crop.w, crop.h);

      const handleSize = 7;
      ctx.fillStyle = "#ffffff";
      const corners = [
        [crop.x, crop.y],
        [crop.x + crop.w, crop.y],
        [crop.x, crop.y + crop.h],
        [crop.x + crop.w, crop.y + crop.h],
      ];
      for (const [cx, cy] of corners) {
        ctx.fillRect(cx - handleSize / 2, cy - handleSize / 2, handleSize, handleSize);
        ctx.strokeRect(cx - handleSize / 2, cy - handleSize / 2, handleSize, handleSize);
      }
    }
  }, [imgEl, crop, shapes, draftShape]);

  const exportCroppedDataUrl = (): { dataUrl: string; width: number; height: number } | null => {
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
    action: "copy" | "whiteboard" | "ocr" | "p2p" | "preview"
  ) => {
    const exported = exportCroppedDataUrl();
    if (!exported) return;
    await finishRegionCapture(action, exported.dataUrl, exported.width, exported.height);
  };

  const handleSaveFile = async () => {
    const exported = exportCroppedDataUrl();
    if (!exported) return;
    const saved = await saveImageWithDialog(exported.dataUrl);
    if (saved) {
      await finishRegionCapture("preview", exported.dataUrl, exported.width, exported.height);
    }
  };

  const handleSelectFullscreen = () => {
    setCrop({ x: 0, y: 0, w: window.innerWidth, h: window.innerHeight });
  };

  const onPointerDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (e.button === 2) {
      // Right-click resets selection or exits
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

    if (textInputPos) {
      commitTextInput();
      return;
    }

    // If an annotation tool is active and pointer is inside crop box, draw shape
    if (
      activeTool &&
      crop &&
      pt.x >= crop.x &&
      pt.x <= crop.x + crop.w &&
      pt.y >= crop.y &&
      pt.y <= crop.y + crop.h
    ) {
      if (activeTool === "badge") {
        setShapes((prev) => [
          ...prev,
          {
            id: crypto.randomUUID(),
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

      const id = crypto.randomUUID();
      if (activeTool === "pen" || activeTool === "highlighter" || activeTool === "mosaic") {
        setDraftShape({
          id,
          tool: activeTool,
          color: strokeColor,
          strokeWidth,
          points: [pt],
        });
      } else {
        setDraftShape({
          id,
          tool: activeTool,
          color: strokeColor,
          strokeWidth,
          start: pt,
          end: pt,
        });
      }
      return;
    }

    // Otherwise start selecting region (if no crop yet or re-selecting outside)
    if (!crop || (!activeTool && (pt.x < crop.x || pt.x > crop.x + crop.w || pt.y < crop.y || pt.y > crop.y + crop.h))) {
      setShapes([]);
      setDragOrigin(pt);
      setIsSelecting(true);
      setCrop({ x: pt.x, y: pt.y, w: 0, h: 0 });
    }
  };

  const onPointerMove = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const pt = { x: e.clientX, y: e.clientY };
    setCursorPos(pt);

    if (draftShape) {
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
      return;
    }

    if (isSelecting && dragOrigin) {
      const x = Math.min(dragOrigin.x, pt.x);
      const y = Math.min(dragOrigin.y, pt.y);
      const w = Math.abs(pt.x - dragOrigin.x);
      const h = Math.abs(pt.y - dragOrigin.y);
      setCrop({ x, y, w, h });
    }
  };

  const onPointerUp = () => {
    if (draftShape) {
      setShapes((prev) => [...prev, draftShape]);
      setDraftShape(null);
      return;
    }
    if (isSelecting) {
      setIsSelecting(false);
      setDragOrigin(null);
    }
  };

  const commitTextInput = () => {
    if (textInputPos && textInputVal.trim()) {
      setShapes((prev) => [
        ...prev,
        {
          id: crypto.randomUUID(),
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

  // Compute toolbar position so it never clips off-screen
  const toolbarStyle = (): React.CSSProperties => {
    if (!crop) return { display: "none" };
    const toolbarWidth = 640;
    const left = Math.max(
      12,
      Math.min(window.innerWidth - toolbarWidth - 12, crop.x + crop.w - toolbarWidth)
    );
    const spaceBelow = window.innerHeight - (crop.y + crop.h);
    const top = spaceBelow > 95 ? crop.y + crop.h + 10 : Math.max(12, crop.y - 86);
    return { left, top };
  };

  return (
    <div
      className="overlay-root"
      onContextMenu={(e) => e.preventDefault()}
      onDoubleClick={() => {
        if (crop && crop.w > 6 && crop.h > 6 && !activeTool) {
          handleComplete("copy");
        }
      }}
    >
      <canvas
        ref={canvasRef}
        className="overlay-canvas"
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
      />

      {/* Top instruction pill when no selection yet */}
      {(!crop || crop.w < 5) && (
        <div className="overlay-hint-pill">
          <span>拖拽框选截图区域 · 右键或 Esc 取消 · </span>
          <button className="link-inline-btn" onClick={handleSelectFullscreen}>
            <Maximize2 size={13} /> 全屏选取
          </button>
          <span className="coord-badge">
            ({Math.round(cursorPos.x)}, {Math.round(cursorPos.y)})
          </span>
        </div>
      )}

      {/* Pixel size tag */}
      {crop && crop.w >= 5 && crop.h >= 5 && (
        <div
          className="crop-size-badge"
          style={{
            left: crop.x,
            top: Math.max(6, crop.y - 28),
          }}
        >
          {Math.round(crop.w * (snapshot?.scale_factor || 1))} ×{" "}
          {Math.round(crop.h * (snapshot?.scale_factor || 1))} px
        </div>
      )}

      {/* Inline text editor */}
      {textInputPos && (
        <textarea
          autoFocus
          className="canvas-inline-textarea"
          style={{
            left: textInputPos.x,
            top: textInputPos.y,
            color: strokeColor,
          }}
          placeholder="输入批注文字 (Ctrl+Enter 确认)"
          value={textInputVal}
          onChange={(e) => setTextInputVal(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && (e.ctrlKey || !e.shiftKey)) {
              e.preventDefault();
              commitTextInput();
            }
          }}
          onBlur={commitTextInput}
        />
      )}

      {/* Floating Annotation & Action Toolbar */}
      {crop && crop.w >= 10 && crop.h >= 10 && !isSelecting && (
        <div
          className="overlay-toolbar"
          style={toolbarStyle()}
          onPointerDown={(e) => e.stopPropagation()}
        >
          <div className="overlay-tool-row">
            {(
              [
                ["rect", Square, "矩形框"],
                ["ellipse", Circle, "椭圆圈"],
                ["arrow", ArrowUpRight, "箭头"],
                ["pen", Pencil, "自由画笔"],
                ["highlighter", Highlighter, "荧光笔"],
                ["mosaic", Grid, "马赛克脱敏"],
                ["badge", Hash, "序号标贴"],
                ["text", Type, "文字批注"],
              ] as const
            ).map(([id, Icon, label]) => (
              <button
                key={id}
                title={label}
                className={`ov-btn ${activeTool === id ? "active" : ""}`}
                onClick={() => setActiveTool(activeTool === id ? null : id)}
              >
                <Icon size={16} />
              </button>
            ))}

            <div className="ov-divider" />

            <button
              title="撤销标注 (Ctrl+Z)"
              className="ov-btn"
              disabled={shapes.length === 0}
              onClick={() => setShapes((prev) => prev.slice(0, -1))}
            >
              <Undo2 size={16} />
            </button>

            <div className="ov-divider" />

            <button
              title="转入白板精修"
              className="ov-btn text-btn"
              onClick={() => handleComplete("whiteboard")}
            >
              白板
            </button>
            <button
              title="OCR 提取图中文字"
              className="ov-btn text-btn"
              onClick={() => handleComplete("ocr")}
            >
              <ScanText size={15} /> 图转文
            </button>
            <button
              title="隔空发送到局域网设备"
              className="ov-btn text-btn"
              onClick={() => handleComplete("p2p")}
            >
              <Send size={14} /> 隔空传
            </button>
            <button
              title="保存为图像文件 (Ctrl+S)"
              className="ov-btn"
              onClick={handleSaveFile}
            >
              <Download size={16} />
            </button>
            <button
              title="取消截图 (Esc)"
              className="ov-btn danger"
              onClick={() => finishRegionCapture("cancel")}
            >
              <X size={16} />
            </button>
            <button
              title="写入内存剪贴板并完成 (Enter / 双击)"
              className="ov-btn primary"
              onClick={() => handleComplete("copy")}
            >
              <Check size={16} /> 复制
            </button>
          </div>

          {activeTool && (
            <div className="overlay-sub-row">
              <div className="color-dots">
                {COLORS.map((c) => (
                  <button
                    key={c}
                    className={`color-dot ${strokeColor === c ? "selected" : ""}`}
                    style={{ backgroundColor: c }}
                    onClick={() => setStrokeColor(c)}
                  />
                ))}
              </div>
              <div className="stroke-widths">
                {[2, 4, 7].map((w) => (
                  <button
                    key={w}
                    className={`width-pill ${strokeWidth === w ? "selected" : ""}`}
                    onClick={() => setStrokeWidth(w)}
                  >
                    <span style={{ width: w * 2, height: w * 2 }} />
                  </button>
                ))}
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
};
