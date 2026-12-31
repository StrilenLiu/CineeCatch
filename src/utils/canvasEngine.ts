import type { AnnotationShape, BoardBackground, Point } from "../types";

export function drawBoardBackground(
  ctx: CanvasRenderingContext2D,
  width: number,
  height: number,
  bg: BoardBackground
) {
  ctx.save();
  if (bg === "dark") {
    ctx.fillStyle = "#131722";
    ctx.fillRect(0, 0, width, height);
    ctx.strokeStyle = "rgba(255, 255, 255, 0.05)";
    ctx.lineWidth = 1;
    const step = 14;
    for (let x = step; x < width; x += step) {
      ctx.beginPath();
      ctx.moveTo(x, 0);
      ctx.lineTo(x, height);
      ctx.stroke();
    }
    for (let y = step; y < height; y += step) {
      ctx.beginPath();
      ctx.moveTo(0, y);
      ctx.lineTo(width, y);
      ctx.stroke();
    }
  } else {
    ctx.fillStyle = "#ffffff";
    ctx.fillRect(0, 0, width, height);
    if (bg === "grid") {
      ctx.strokeStyle = "#eef1f6";
      ctx.lineWidth = 1;
      const step = 14;
      for (let x = step; x < width; x += step) {
        ctx.beginPath();
        ctx.moveTo(x, 0);
        ctx.lineTo(x, height);
        ctx.stroke();
      }
      for (let y = step; y < height; y += step) {
        ctx.beginPath();
        ctx.moveTo(0, y);
        ctx.lineTo(width, y);
        ctx.stroke();
      }
    } else if (bg === "dots") {
      ctx.fillStyle = "rgba(148, 163, 184, 0.35)";
      const step = 12;
      for (let x = step; x < width; x += step) {
        for (let y = step; y < height; y += step) {
          ctx.beginPath();
          ctx.arc(x, y, 0.85, 0, Math.PI * 2);
          ctx.fill();
        }
      }
    }
  }
  ctx.restore();
}

function applyMosaicAlongPoints(
  ctx: CanvasRenderingContext2D,
  points: Point[],
  brushSize: number
) {
  if (points.length === 0) return;
  const blockSize = Math.max(8, Math.round(brushSize * 1.6));
  const radius = Math.max(12, brushSize * 2.2);

  let minX = Infinity,
    minY = Infinity,
    maxX = -Infinity,
    maxY = -Infinity;
  for (const p of points) {
    minX = Math.min(minX, p.x - radius);
    minY = Math.min(minY, p.y - radius);
    maxX = Math.max(maxX, p.x + radius);
    maxY = Math.max(maxY, p.y + radius);
  }

  const cw = ctx.canvas.width;
  const ch = ctx.canvas.height;
  const sx = Math.max(0, Math.floor(minX));
  const sy = Math.max(0, Math.floor(minY));
  const sw = Math.min(cw - sx, Math.ceil(maxX - sx));
  const sh = Math.min(ch - sy, Math.ceil(maxY - sy));
  if (sw <= 2 || sh <= 2) return;

  const imgData = ctx.getImageData(sx, sy, sw, sh);
  const data = imgData.data;

  // Build quick mask canvas for stroke coverage
  const maskCanvas = document.createElement("canvas");
  maskCanvas.width = sw;
  maskCanvas.height = sh;
  const mctx = maskCanvas.getContext("2d");
  if (!mctx) return;

  mctx.lineCap = "round";
  mctx.lineJoin = "round";
  mctx.lineWidth = radius * 1.6;
  mctx.strokeStyle = "#000";
  mctx.beginPath();
  mctx.moveTo(points[0].x - sx, points[0].y - sy);
  for (let i = 1; i < points.length; i++) {
    mctx.lineTo(points[i].x - sx, points[i].y - sy);
  }
  if (points.length === 1) {
    mctx.lineTo(points[0].x - sx + 0.1, points[0].y - sy + 0.1);
  }
  mctx.stroke();
  const maskData = mctx.getImageData(0, 0, sw, sh).data;

  for (let by = 0; by < sh; by += blockSize) {
    for (let bx = 0; bx < sw; bx += blockSize) {
      // Sample center pixel of block
      const cx = Math.min(sw - 1, bx + Math.floor(blockSize / 2));
      const cy = Math.min(sh - 1, by + Math.floor(blockSize / 2));
      const cIdx = (cy * sw + cx) * 4;
      const r = data[cIdx];
      const g = data[cIdx + 1];
      const b = data[cIdx + 2];

      const endY = Math.min(sh, by + blockSize);
      const endX = Math.min(sw, bx + blockSize);
      for (let py = by; py < endY; py++) {
        for (let px = bx; px < endX; px++) {
          const pIdx = (py * sw + px) * 4;
          if (maskData[pIdx + 3] > 20) {
            data[pIdx] = r;
            data[pIdx + 1] = g;
            data[pIdx + 2] = b;
            data[pIdx + 3] = 255;
          }
        }
      }
    }
  }

  ctx.putImageData(imgData, sx, sy);
}

/** Cross-browser rounded rect path (works on legacy Safari 14 / macOS 11.7 Big Sur where ctx.roundRect does not exist!) */
function drawRoundedRectPath(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  radius: number
) {
  const r = Math.max(0, Math.min(radius, w / 2, h / 2));
  ctx.beginPath();
  ctx.moveTo(x + r, y);
  ctx.lineTo(x + w - r, y);
  ctx.arcTo(x + w, y, x + w, y + r, r);
  ctx.lineTo(x + w, y + h - r);
  ctx.arcTo(x + w, y + h, x + w - r, y + h, r);
  ctx.lineTo(x + r, y + h);
  ctx.arcTo(x, y + h, x, y + h - r, r);
  ctx.lineTo(x, y + r);
  ctx.arcTo(x, y, x + r, y, r);
  ctx.closePath();
}

export function drawSingleShape(
  ctx: CanvasRenderingContext2D,
  shape: AnnotationShape,
  isSelected = false
) {
  ctx.save();
  ctx.strokeStyle = shape.color;
  ctx.fillStyle = shape.color;
  ctx.lineWidth = shape.strokeWidth;
  ctx.lineCap = "round";
  ctx.lineJoin = "round";

  switch (shape.tool) {
    case "mosaic": {
      if (shape.points && shape.points.length > 0) {
        applyMosaicAlongPoints(ctx, shape.points, shape.strokeWidth);
      }
      break;
    }

    case "pen":
    case "highlighter": {
      const pts = shape.points ?? [];
      if (pts.length > 0) {
        if (shape.tool === "highlighter") {
          ctx.globalAlpha = 0.36;
          ctx.lineWidth = shape.strokeWidth * 3.2;
        }
        ctx.beginPath();
        ctx.moveTo(pts[0].x, pts[0].y);
        for (let i = 1; i < pts.length; i++) {
          const midX = (pts[i - 1].x + pts[i].x) / 2;
          const midY = (pts[i - 1].y + pts[i].y) / 2;
          ctx.quadraticCurveTo(pts[i - 1].x, pts[i - 1].y, midX, midY);
        }
        if (pts.length === 1) {
          ctx.lineTo(pts[0].x + 0.1, pts[0].y + 0.1);
        } else {
          ctx.lineTo(pts[pts.length - 1].x, pts[pts.length - 1].y);
        }
        ctx.stroke();
      }
      break;
    }

    case "line": {
      if (shape.start && shape.end) {
        ctx.beginPath();
        ctx.moveTo(shape.start.x, shape.start.y);
        ctx.lineTo(shape.end.x, shape.end.y);
        ctx.stroke();
      }
      break;
    }

    case "arrow": {
      if (shape.start && shape.end) {
        const { start, end } = shape;
        const dx = end.x - start.x;
        const dy = end.y - start.y;
        const len = Math.hypot(dx, dy);
        const headLen = Math.min(Math.max(14, shape.strokeWidth * 4.2), len * 0.55 + 8);
        const angle = Math.atan2(dy, dx);

        ctx.beginPath();
        ctx.moveTo(start.x, start.y);
        ctx.lineTo(
          end.x - headLen * 0.65 * Math.cos(angle),
          end.y - headLen * 0.65 * Math.sin(angle)
        );
        ctx.stroke();

        ctx.beginPath();
        ctx.moveTo(end.x, end.y);
        ctx.lineTo(
          end.x - headLen * Math.cos(angle - Math.PI / 6.5),
          end.y - headLen * Math.sin(angle - Math.PI / 6.5)
        );
        ctx.lineTo(
          end.x - headLen * 0.72 * Math.cos(angle),
          end.y - headLen * 0.72 * Math.sin(angle)
        );
        ctx.lineTo(
          end.x - headLen * Math.cos(angle + Math.PI / 6.5),
          end.y - headLen * Math.sin(angle + Math.PI / 6.5)
        );
        ctx.closePath();
        ctx.fill();
      }
      break;
    }

    case "rect": {
      if (shape.start && shape.end) {
        const x = Math.min(shape.start.x, shape.end.x);
        const y = Math.min(shape.start.y, shape.end.y);
        const w = Math.abs(shape.end.x - shape.start.x);
        const h = Math.abs(shape.end.y - shape.start.y);
        drawRoundedRectPath(ctx, x, y, w, h, 3);
        ctx.stroke();
      }
      break;
    }

    case "ellipse": {
      if (shape.start && shape.end) {
        const cx = (shape.start.x + shape.end.x) / 2;
        const cy = (shape.start.y + shape.end.y) / 2;
        const rx = Math.abs(shape.end.x - shape.start.x) / 2;
        const ry = Math.abs(shape.end.y - shape.start.y) / 2;
        ctx.beginPath();
        ctx.ellipse(cx, cy, rx, ry, 0, 0, Math.PI * 2);
        ctx.stroke();
      }
      break;
    }

    case "badge": {
      if (shape.start) {
        const r = Math.max(13, shape.strokeWidth * 3.2);
        ctx.shadowColor = "rgba(0,0,0,0.28)";
        ctx.shadowBlur = 6;
        ctx.shadowOffsetY = 2;
        ctx.beginPath();
        ctx.arc(shape.start.x, shape.start.y, r, 0, Math.PI * 2);
        ctx.fill();

        ctx.shadowColor = "transparent";
        ctx.lineWidth = 2;
        ctx.strokeStyle = "#ffffff";
        ctx.stroke();

        ctx.fillStyle = "#ffffff";
        ctx.font = `700 ${Math.round(r * 1.15)}px system-ui, -apple-system, sans-serif`;
        ctx.textAlign = "center";
        ctx.textBaseline = "middle";
        ctx.fillText(String(shape.badgeNumber ?? 1), shape.start.x, shape.start.y + 1);
      }
      break;
    }

    case "text": {
      if (shape.start && shape.text) {
        const fontSize = Math.max(16, shape.strokeWidth * 5.2);
        ctx.font = `600 ${fontSize}px "Microsoft YaHei", "PingFang SC", system-ui, sans-serif`;
        ctx.textBaseline = "top";
        const lines = shape.text.split("\n");
        const lineHeight = fontSize * 1.28;

        lines.forEach((line, idx) => {
          const ly = shape.start!.y + idx * lineHeight;
          ctx.lineWidth = 3;
          ctx.strokeStyle = "rgba(0, 0, 0, 0.35)";
          ctx.strokeText(line, shape.start!.x, ly);
          ctx.fillStyle = shape.color;
          ctx.fillText(line, shape.start!.x, ly);
        });
      }
      break;
    }
  }

  if (isSelected) {
    const bounds = getShapeBounds(shape);
    if (bounds) {
      ctx.save();
      ctx.setLineDash([5, 4]);
      ctx.lineWidth = 1.5;
      ctx.strokeStyle = "#4f8cff";
      ctx.strokeRect(
        bounds.x - 6,
        bounds.y - 6,
        bounds.w + 12,
        bounds.h + 12
      );
      ctx.restore();
    }
  }

  ctx.restore();
}

export function getShapeBounds(
  shape: AnnotationShape
): { x: number; y: number; w: number; h: number } | null {
  if (shape.points && shape.points.length > 0) {
    let minX = Infinity,
      minY = Infinity,
      maxX = -Infinity,
      maxY = -Infinity;
    for (const p of shape.points) {
      minX = Math.min(minX, p.x);
      minY = Math.min(minY, p.y);
      maxX = Math.max(maxX, p.x);
      maxY = Math.max(maxY, p.y);
    }
    return { x: minX, y: minY, w: Math.max(8, maxX - minX), h: Math.max(8, maxY - minY) };
  }
  if (shape.tool === "badge" && shape.start) {
    const r = Math.max(13, shape.strokeWidth * 3.2);
    return { x: shape.start.x - r, y: shape.start.y - r, w: r * 2, h: r * 2 };
  }
  if (shape.tool === "text" && shape.start && shape.text) {
    const fontSize = Math.max(16, shape.strokeWidth * 5.2);
    const lines = shape.text.split("\n");
    const maxChars = Math.max(...lines.map((l) => l.length), 1);
    return {
      x: shape.start.x,
      y: shape.start.y,
      w: maxChars * fontSize * 0.9,
      h: lines.length * fontSize * 1.3,
    };
  }
  if (shape.start && shape.end) {
    const x = Math.min(shape.start.x, shape.end.x);
    const y = Math.min(shape.start.y, shape.end.y);
    return {
      x,
      y,
      w: Math.max(8, Math.abs(shape.end.x - shape.start.x)),
      h: Math.max(8, Math.abs(shape.end.y - shape.start.y)),
    };
  }
  return null;
}

export function hitTestShape(shape: AnnotationShape, pt: Point): boolean {
  const b = getShapeBounds(shape);
  if (!b) return false;
  const pad = 10;
  return (
    pt.x >= b.x - pad &&
    pt.x <= b.x + b.w + pad &&
    pt.y >= b.y - pad &&
    pt.y <= b.y + b.h + pad
  );
}

export function translateShape(
  shape: AnnotationShape,
  dx: number,
  dy: number
): AnnotationShape {
  return {
    ...shape,
    points: shape.points?.map((p) => ({ x: p.x + dx, y: p.y + dy })),
    start: shape.start ? { x: shape.start.x + dx, y: shape.start.y + dy } : undefined,
    end: shape.end ? { x: shape.end.x + dx, y: shape.end.y + dy } : undefined,
  };
}
