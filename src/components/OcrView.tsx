import React, { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import {
  ClipboardCheck,
  ClipboardPaste,
  Download,
  FileText,
  FolderOpen,
  Loader2,
  Palette,
  RefreshCw,
  ScanText,
  Send,
  Trash2,
  WrapText,
  X,
} from "lucide-react";
import type {
  AiOcrConfig,
  LangCode,
  OcrResultPayload,
} from "../types";
import {
  copyImageToClipboard,
  copyTextToClipboard,
  formatCineeCatchFilename,
  getOcrCapabilities,
  isTauriRuntime,
  ocrRecognizeAi,
  ocrRecognizeNative,
  ocrRecognizeWasm,
  pickLocalImageAsDataUrl,
  readImageFromClipboard,
  readLocalImageAsDataUrl,
  saveImageWithDialog,
  saveTextWithDialog,
} from "../services/tauriBridge";
import { getText } from "../i18n";

const OCR_IMAGE_EXTS = new Set([
  "png",
  "jpg",
  "jpeg",
  "webp",
  "bmp",
  "gif",
  "heic",
  "heif",
  "tif",
  "tiff",
]);

function isImageFilePath(p: string): boolean {
  const clean = (p || "").trim();
  const dot = clean.lastIndexOf(".");
  if (dot < 0) return false;
  return OCR_IMAGE_EXTS.has(clean.slice(dot + 1).toLowerCase());
}

interface OcrViewProps {
  lang: LangCode;
  isVisible?: boolean;
  sourceImage: string | null;
  autoRunTrigger: number;
  onSetSourceImage: (dataUrl: string | null) => void;
  onSendImageToWhiteboard?: (dataUrl: string) => void;
  onSendImageToAirSync?: (dataUrl: string) => void;
  onSendTextToAirSync: (text: string) => void;
  onImportFilesToAirSync?: (paths: string[]) => void;
  onToast: (msg: string, kind?: "success" | "error" | "info") => void;
}

type OcrEngineMode = "native" | "wasm" | "ai";

const AI_STORAGE_KEY = "cineecatch_ai_ocr_cfg_v1";
const ENGINE_STORAGE_KEY = "cineecatch_ocr_engine_cfg_v1";

function loadOcrPrefs(): {
  engineMode: OcrEngineMode | null;
  wasmLang: string;
  aiCfg: AiOcrConfig;
} {
  let engineMode: OcrEngineMode | null = null;
  let wasmLang = "chi_sim+eng";
  let aiCfg: AiOcrConfig = {
    apiBase: "https://api.openai.com/v1",
    apiKey: "",
    model: "gpt-4o-mini",
    prompt:
      "请精准提取图片中的所有文字内容，保持原有的段落和换行排版，不要输出任何额外的解释。",
  };
  try {
    const savedEng = localStorage.getItem(ENGINE_STORAGE_KEY);
    if (savedEng) {
      const parsed = JSON.parse(savedEng);
      if (parsed.engineMode) engineMode = parsed.engineMode;
      if (parsed.wasmLang) wasmLang = parsed.wasmLang;
    }
    const savedAi = localStorage.getItem(AI_STORAGE_KEY);
    if (savedAi) {
      aiCfg = { ...aiCfg, ...JSON.parse(savedAi) };
    }
  } catch {
    // ignore
  }
  return { engineMode, wasmLang, aiCfg };
}

export const OcrView: React.FC<OcrViewProps> = ({
  lang,
  isVisible = true,
  sourceImage,
  autoRunTrigger,
  onSetSourceImage,
  onSendImageToWhiteboard,
  onSendImageToAirSync,
  onSendTextToAirSync,
  onImportFilesToAirSync,
  onToast,
}) => {
  const t = getText(lang);
  const [engineMode, setEngineMode] = useState<OcrEngineMode>(
    () => loadOcrPrefs().engineMode || "native"
  );
  const [wasmLang, setWasmLang] = useState(() => loadOcrPrefs().wasmLang);
  const [aiCfg, setAiCfg] = useState<AiOcrConfig>(() => loadOcrPrefs().aiCfg);

  const [running, setRunning] = useState(false);
  const [progressMsg, setProgressMsg] = useState("");
  const [ocrResult, setOcrResult] = useState<OcrResultPayload | null>(null);
  const [editableText, setEditableText] = useState("");
  const [editingResult, setEditingResult] = useState(false);
  const [ocrDropHover, setOcrDropHover] = useState(false);
  const [nonImageDropConfirm, setNonImageDropConfirm] = useState<string[] | null>(
    null
  );
  const isVisibleRef = useRef(isVisible);
  isVisibleRef.current = isVisible;
  const [imgCtxMenu, setImgCtxMenu] = useState<{ x: number; y: number } | null>(
    null
  );
  const [resultCtxMenu, setResultCtxMenu] = useState<{
    x: number;
    y: number;
  } | null>(null);
  const lastAutoTriggerRef = React.useRef<number>(0);
  const lastRecognizedImgRef = React.useRef<string | null>(null);
  const longPressTimerRef = React.useRef<number | null>(null);
  const clearLongPress = () => {
    if (longPressTimerRef.current) {
      window.clearTimeout(longPressTimerRef.current);
      longPressTimerRef.current = null;
    }
  };

  useEffect(() => {
    if (!imgCtxMenu && !resultCtxMenu) return;
    const close = () => {
      setImgCtxMenu(null);
      setResultCtxMenu(null);
    };
    window.addEventListener("click", close);
    window.addEventListener("scroll", close, true);
    return () => {
      window.removeEventListener("click", close);
      window.removeEventListener("scroll", close, true);
    };
  }, [imgCtxMenu, resultCtxMenu]);

  useEffect(() => {
    const syncPrefs = () => {
      const p = loadOcrPrefs();
      if (p.engineMode) setEngineMode(p.engineMode);
      setWasmLang(p.wasmLang);
      setAiCfg(p.aiCfg);
    };
    getOcrCapabilities().then((c) => {
      const p = loadOcrPrefs();
      if (p.engineMode) {
        setEngineMode(
          p.engineMode === "native" && !c.native_offline_available
            ? "wasm"
            : p.engineMode
        );
      } else {
        setEngineMode(c.native_offline_available ? "native" : "wasm");
      }
    });
    window.addEventListener("cineecatch://ocr-settings-changed", syncPrefs);
    return () =>
      window.removeEventListener("cineecatch://ocr-settings-changed", syncPrefs);
  }, []);

  // v0.42.0 Item #15: Smart Drag-and-Drop onto OCR tab!
  // - Image file -> import directly into OCR image box & recognize (identical to clicking "Select Image")
  // - Non-image file(s) -> prompt user to confirm importing into AirSync; on confirm switch to AirSync & stage!
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let disposed = false;
    let unlisten: (() => void) | null = null;
    getCurrentWebview()
      .onDragDropEvent(async (event) => {
        if (disposed || !isVisibleRef.current) return;
        const payload = event.payload;
        if (payload.type === "leave") {
          setOcrDropHover(false);
          return;
        }
        if (payload.type === "over" || payload.type === "enter") {
          setOcrDropHover(true);
          return;
        }
        if (payload.type === "drop") {
          setOcrDropHover(false);
          const droppedPaths = payload.paths || [];
          if (droppedPaths.length === 0) return;
          const imgPath = droppedPaths.find((p) => isImageFilePath(p));
          if (imgPath && droppedPaths.every((p) => isImageFilePath(p))) {
            try {
              const { dataUrl, name } = await readLocalImageAsDataUrl(imgPath);
              onSetSourceImage(dataUrl);
              onToast(
                lang === "zh"
                  ? `已导入待识别图像：${name}`
                  : `Loaded OCR image: ${name}`,
                "info"
              );
              void runOcr(dataUrl);
            } catch (err) {
              onToast(String(err), "error");
            }
          } else {
            setNonImageDropConfirm(droppedPaths);
          }
        }
      })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      unlisten?.();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [lang, engineMode, wasmLang, aiCfg]);

  useEffect(() => {
    // Only auto-run OCR when autoRunTrigger genuinely increments AND image hasn't already been recognized! (Item #8)
    if (
      autoRunTrigger > 0 &&
      autoRunTrigger !== lastAutoTriggerRef.current &&
      sourceImage &&
      sourceImage !== lastRecognizedImgRef.current
    ) {
      lastAutoTriggerRef.current = autoRunTrigger;
      runOcr(sourceImage);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [autoRunTrigger, sourceImage]);

  const runOcr = async (imgToProcess = sourceImage) => {
    if (!imgToProcess) {
      onToast(
        lang === "zh" ? "请先载入待识别图像" : "Please load an image first",
        "info"
      );
      return;
    }
    setRunning(true);
    setProgressMsg(t.ocr.recognizing);
    try {
      let res: OcrResultPayload;
      if (engineMode === "native") {
        res = await ocrRecognizeNative(imgToProcess);
      } else if (engineMode === "wasm") {
        res = await ocrRecognizeWasm(imgToProcess, wasmLang, (pct, status) => {
          setProgressMsg(`${status} (${pct}%)`);
        });
      } else {
        res = await ocrRecognizeAi({
          imageBase64: imgToProcess,
          apiBase: aiCfg.apiBase,
          apiKey: aiCfg.apiKey,
          model: aiCfg.model,
          prompt: aiCfg.prompt,
        });
      }
      setOcrResult(res);
      setEditableText(res.text);
      lastRecognizedImgRef.current = imgToProcess;
      if (!res.text.trim()) {
        onToast(
          lang === "zh"
            ? "未检测到清晰文字内容"
            : "No clear text detected in image",
          "info"
        );
      } else {
        onToast(
          lang === "zh"
            ? `${res.engine} · ${res.elapsed_ms}ms · 共 ${res.text.length} 字`
            : `${res.engine} · ${res.elapsed_ms}ms · ${res.text.length} chars`,
          "success"
        );
      }
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      setRunning(false);
      setProgressMsg("");
    }
  };

  const handlePasteImg = async () => {
    try {
      const img = await readImageFromClipboard();
      onSetSourceImage(img);
      runOcr(img);
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleImportImg = async () => {
    const picked = await pickLocalImageAsDataUrl();
    if (picked) {
      onSetSourceImage(picked.dataUrl);
      runOcr(picked.dataUrl);
    }
  };

  const handleMergeLines = () => {
    const merged = editableText
      .replace(/([^\n。！？.!?:：；;])\n(?=[^\n])/g, "$1 ")
      .replace(/([\u4e00-\u9fa5]) ([\u4e00-\u9fa5])/g, "$1$2");
    setEditableText(merged);
    onToast(lang === "zh" ? "已合并断行" : "Merged line breaks", "info");
  };

  const handleCopyResult = async () => {
    if (!editableText.trim()) return;
    await copyTextToClipboard(editableText);
    onToast(
      lang === "zh" ? "已复制到系统剪贴板" : "Copied text to clipboard",
      "success"
    );
  };

  const handleExportTxt = async () => {
    if (!editableText.trim()) return;
    const path = await saveTextWithDialog(editableText);
    if (path)
      onToast(
        lang === "zh" ? `已导出至：${path}` : `Exported to: ${path}`,
        "success"
      );
  };

  return (
    <div className="ocr-split-layout">
      <section className="glass-card ocr-pane">
        <div className="card-header-bar ocr-pane-header">
          <h3>
            <ScanText size={18} className="accent-icon" /> {t.ocr.sourceTitle}
          </h3>
          <div className="action-btn-group compact-hide-btn">
            <button
              className="btn btn-sm btn-outline btn-pill"
              onClick={handlePasteImg}
            >
              <ClipboardPaste size={14} /> {t.ocr.pasteImg}
            </button>
            <button
              className="btn btn-sm btn-outline btn-pill"
              onClick={handleImportImg}
            >
              <FolderOpen size={14} /> {t.ocr.pickImg}
            </button>
          </div>
        </div>

        {/* Start OCR Button aligned at exact same height as right-side 4-button row (Item #1) */}
        <button
          className="btn btn-primary btn-block ocr-action-bar-btn"
          disabled={!sourceImage || running}
          onClick={() => runOcr()}
        >
          {running ? (
            <>
              <Loader2 size={17} className="spin" />
              <span>{progressMsg || t.ocr.recognizing}</span>
            </>
          ) : (
            <>
              <ScanText size={17} />
              <span>{t.ocr.startBtn}</span>
            </>
          )}
        </button>

        <div
          className={`ocr-image-box ${ocrDropHover ? "ocr-drop-active" : ""}`}
          onContextMenu={(e) => {
            e.preventDefault();
            e.stopPropagation();
            setResultCtxMenu(null);
            setImgCtxMenu({
              x: Math.max(8, Math.min(e.clientX, window.innerWidth - 186)),
              y: Math.max(8, Math.min(e.clientY, window.innerHeight - 320)),
            });
          }}
          onTouchStart={(e) => {
            const touch = e.touches[0];
            if (!touch) return;
            clearLongPress();
            const cx = touch.clientX;
            const cy = touch.clientY;
            longPressTimerRef.current = window.setTimeout(() => {
              setResultCtxMenu(null);
              setImgCtxMenu({
                x: Math.max(8, Math.min(cx, window.innerWidth - 186)),
                y: Math.max(8, Math.min(cy, window.innerHeight - 320)),
              });
            }, 500);
          }}
          onTouchEnd={clearLongPress}
          onTouchMove={clearLongPress}
          onTouchCancel={clearLongPress}
        >
          {sourceImage ? (
            <img src={sourceImage} alt="OCR source" />
          ) : (
            <div
              className="empty-placeholder"
              title={`${t.ocr.emptyTitle} · ${t.ocr.emptySub}`}
            >
              <ScanText size={40} strokeWidth={1.4} />
              <p>{lang === "zh" ? "暂无待识别图像" : "No Image Loaded"}</p>
            </div>
          )}
        </div>
      </section>

      <section className="glass-card ocr-pane">
        <div className="card-header-bar ocr-pane-header">
          <h3>
            <FileText size={18} className="accent-icon" /> {t.ocr.resultTitle}
          </h3>
          {ocrResult && (
            <span className="meta-tag">
              {ocrResult.engine} · {ocrResult.elapsed_ms}ms ·{" "}
              {editableText.length} {t.ocr.chars}
            </span>
          )}
        </div>

        <div className="ocr-result-btn-row">
          <button
            className="btn btn-sm btn-outline"
            disabled={!editableText}
            onClick={handleMergeLines}
          >
            <WrapText size={14} /> {t.ocr.mergeLines}
          </button>
          <button
            className="btn btn-sm btn-outline compact-hide-btn"
            disabled={!editableText}
            onClick={() => onSendTextToAirSync(editableText)}
          >
            <Send size={14} /> {t.ocr.beamText}
          </button>
          <button
            className="btn btn-sm btn-secondary compact-hide-btn"
            disabled={!editableText}
            onClick={handleExportTxt}
          >
            <Download size={14} /> {t.ocr.exportDoc}
          </button>
          <button
            className="btn btn-sm btn-primary"
            disabled={!editableText}
            onClick={handleCopyResult}
          >
            <ClipboardCheck size={14} /> {t.ocr.copyAll}
          </button>
        </div>

        {editableText || editingResult ? (
          <textarea
            autoFocus={editingResult && !editableText}
            className="ocr-result-textarea"
            title={t.ocr.placeholder}
            value={editableText}
            onChange={(e) => setEditableText(e.target.value)}
            onContextMenu={(e) => {
              e.preventDefault();
              e.stopPropagation();
              setImgCtxMenu(null);
              setResultCtxMenu({
                x: Math.max(8, Math.min(e.clientX, window.innerWidth - 176)),
                y: Math.max(8, Math.min(e.clientY, window.innerHeight - 200)),
              });
            }}
            onTouchStart={(e) => {
              const touch = e.touches[0];
              if (!touch) return;
              clearLongPress();
              const cx = touch.clientX;
              const cy = touch.clientY;
              longPressTimerRef.current = window.setTimeout(() => {
                setImgCtxMenu(null);
                setResultCtxMenu({
                  x: Math.max(8, Math.min(cx, window.innerWidth - 176)),
                  y: Math.max(8, Math.min(cy, window.innerHeight - 200)),
                });
              }, 500);
            }}
            onTouchEnd={clearLongPress}
            onTouchMove={clearLongPress}
            onTouchCancel={clearLongPress}
            onBlur={() => {
              if (!editableText) setEditingResult(false);
            }}
          />
        ) : (
          <div
            className="ocr-result-empty-box"
            title={t.ocr.placeholder}
            onClick={() => setEditingResult(true)}
            onContextMenu={(e) => {
              e.preventDefault();
              e.stopPropagation();
              setImgCtxMenu(null);
              setResultCtxMenu({
                x: Math.max(8, Math.min(e.clientX, window.innerWidth - 176)),
                y: Math.max(8, Math.min(e.clientY, window.innerHeight - 200)),
              });
            }}
            onTouchStart={(e) => {
              const touch = e.touches[0];
              if (!touch) return;
              clearLongPress();
              const cx = touch.clientX;
              const cy = touch.clientY;
              longPressTimerRef.current = window.setTimeout(() => {
                setImgCtxMenu(null);
                setResultCtxMenu({
                  x: Math.max(8, Math.min(cx, window.innerWidth - 176)),
                  y: Math.max(8, Math.min(cy, window.innerHeight - 200)),
                });
              }, 500);
            }}
            onTouchEnd={clearLongPress}
            onTouchMove={clearLongPress}
            onTouchCancel={clearLongPress}
          >
            <div className="empty-placeholder">
              <FileText size={40} strokeWidth={1.4} />
              <p>{lang === "zh" ? "暂无识别结果" : "No OCR Result"}</p>
            </div>
          </div>
        )}
      </section>
      {imgCtxMenu && (
        <div
          className="floating-context-menu"
          style={{
            left: Math.max(8, Math.min(imgCtxMenu.x, window.innerWidth - 186)),
            top: Math.max(8, Math.min(imgCtxMenu.y, window.innerHeight - 330)),
          }}
          onClick={(e) => e.stopPropagation()}
        >
          <button
            className="ctx-menu-item"
            onClick={() => {
              setImgCtxMenu(null);
              handlePasteImg();
            }}
          >
            <ClipboardPaste size={14} /> {t.ocr.pasteImg}
          </button>
          <button
            className="ctx-menu-item"
            onClick={() => {
              setImgCtxMenu(null);
              handleImportImg();
            }}
          >
            <FolderOpen size={14} /> {t.ocr.pickImg}
          </button>
          <button
            className="ctx-menu-item"
            disabled={!sourceImage || running}
            onClick={() => {
              setImgCtxMenu(null);
              runOcr();
            }}
          >
            <ScanText size={14} /> {t.ocr.startBtn}
          </button>

          {sourceImage && (
            <>
              <div className="ctx-menu-divider" />
              <button
                className="ctx-menu-item"
                onClick={async () => {
                  setImgCtxMenu(null);
                  try {
                    await copyImageToClipboard(sourceImage);
                    onToast(
                      lang === "zh" ? "图像已复制到剪贴板" : "Image copied",
                      "success"
                    );
                  } catch (err) {
                    onToast(String(err), "error");
                  }
                }}
              >
                <ClipboardCheck size={14} /> {t.capture.copyMem}
              </button>
              <button
                className="ctx-menu-item"
                onClick={async () => {
                  setImgCtxMenu(null);
                  try {
                    const saved = await saveImageWithDialog(
                      sourceImage,
                      formatCineeCatchFilename("Image", "png")
                    );
                    if (saved) {
                      onToast(
                        lang === "zh" ? `已保存至：${saved}` : `Saved: ${saved}`,
                        "success"
                      );
                    }
                  } catch (err) {
                    onToast(String(err), "error");
                  }
                }}
              >
                <Download size={14} /> {t.capture.saveFile}
              </button>
              {onSendImageToWhiteboard && (
                <button
                  className="ctx-menu-item"
                  onClick={() => {
                    setImgCtxMenu(null);
                    onSendImageToWhiteboard(sourceImage);
                  }}
                >
                  <Palette size={14} /> {t.capture.toBoard}
                </button>
              )}
              {onSendImageToAirSync && (
                <button
                  className="ctx-menu-item"
                  onClick={() => {
                    setImgCtxMenu(null);
                    onSendImageToAirSync(sourceImage);
                  }}
                >
                  <Send size={14} /> {t.capture.toSync}
                </button>
              )}
              <div className="ctx-menu-divider" />
              <button
                className="ctx-menu-item danger"
                onClick={() => {
                  setImgCtxMenu(null);
                  onSetSourceImage(null);
                  setOcrResult(null);
                  setEditableText("");
                  setEditingResult(false);
                  onToast(
                    lang === "zh" ? "已清除待识别图像" : "Cleared OCR image",
                    "info"
                  );
                }}
              >
                <Trash2 size={14} /> {lang === "zh" ? "清除图像" : "Clear Image"}
              </button>
            </>
          )}
          <div className="ctx-menu-divider" />
          <button
            className="ctx-menu-item"
            onClick={() => {
              setImgCtxMenu(null);
              window.location.reload();
            }}
          >
            <RefreshCw size={14} /> {lang === "zh" ? "刷新" : "Reload"}
          </button>
        </div>
      )}

      {resultCtxMenu && (
        <div
          className="floating-context-menu"
          style={{ left: resultCtxMenu.x, top: resultCtxMenu.y }}
          onClick={(e) => e.stopPropagation()}
        >
          <button
            className="ctx-menu-item"
            disabled={!editableText}
            onClick={() => {
              setResultCtxMenu(null);
              handleMergeLines();
            }}
          >
            <WrapText size={14} /> {t.ocr.mergeLines}
          </button>
          <button
            className="ctx-menu-item"
            disabled={!editableText}
            onClick={() => {
              setResultCtxMenu(null);
              onSendTextToAirSync(editableText);
            }}
          >
            <Send size={14} /> {t.ocr.beamText}
          </button>
          <button
            className="ctx-menu-item"
            disabled={!editableText}
            onClick={() => {
              setResultCtxMenu(null);
              handleExportTxt();
            }}
          >
            <Download size={14} /> {t.ocr.exportDoc}
          </button>
          <button
            className="ctx-menu-item"
            disabled={!editableText}
            onClick={() => {
              setResultCtxMenu(null);
              handleCopyResult();
            }}
          >
            <ClipboardCheck size={14} /> {t.ocr.copyAll}
          </button>
        </div>
      )}

      {/* Non-image drop confirmation modal -> optional jump to AirSync (v0.42.0 Item #15) */}
      {nonImageDropConfirm &&
        createPortal(
          <div
            className="modal-backdrop"
            onClick={() => setNonImageDropConfirm(null)}
          >
            <div
              className="glass-card ocr-drop-confirm-modal"
              style={{ maxWidth: 420, padding: "18px 20px" }}
              onClick={(e) => e.stopPropagation()}
            >
              <div className="card-header-bar" style={{ marginBottom: 10 }}>
                <h3 style={{ display: "flex", alignItems: "center", gap: 6, margin: 0, fontSize: 15 }}>
                  <Send size={16} className="accent-icon" />
                  {lang === "zh" ? "导入至隔空快传？" : "Import to AirSync?"}
                </h3>
                <button
                  className="btn btn-sm btn-ghost"
                  onClick={() => setNonImageDropConfirm(null)}
                >
                  <X size={15} />
                </button>
              </div>
              <p style={{ margin: "0 0 14px", fontSize: 13, lineHeight: 1.55, color: "var(--text-secondary)" }}>
                {lang === "zh"
                  ? `拖入的 ${nonImageDropConfirm.length} 个项目不是可识别的图像格式（${nonImageDropConfirm
                      .slice(0, 2)
                      .map((p) => p.split(/[\\/]/).pop() || p)
                      .join("、")}${
                      nonImageDropConfirm.length > 2 ? " 等" : ""
                    }），是否将其导入「隔空快传」并自动切换过去？`
                  : `Dropped ${nonImageDropConfirm.length} non-image item(s) (${nonImageDropConfirm
                      .slice(0, 2)
                      .map((p) => p.split(/[\\/]/).pop() || p)
                      .join(", ")}${
                      nonImageDropConfirm.length > 2 ? "..." : ""
                    }). Switch to AirSync and stage them for transfer?`}
              </p>
              <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
                <button
                  className="btn btn-sm btn-outline"
                  onClick={() => setNonImageDropConfirm(null)}
                >
                  {lang === "zh" ? "取消" : "Cancel"}
                </button>
                <button
                  className="btn btn-sm btn-primary"
                  onClick={() => {
                    const files = nonImageDropConfirm;
                    setNonImageDropConfirm(null);
                    onImportFilesToAirSync?.(files);
                  }}
                >
                  <Send size={13} />{" "}
                  {lang === "zh" ? "导入到隔空快传" : "Send to AirSync"}
                </button>
              </div>
            </div>
          </div>,
          document.body
        )}
    </div>
  );
};
