import React, { useEffect, useState } from "react";
import {
  Bot,
  ClipboardCheck,
  ClipboardPaste,
  Cpu,
  Download,
  FolderOpen,
  Globe,
  Loader2,
  ScanText,
  Send,
  Settings2,
  WrapText,
} from "lucide-react";
import type {
  AiOcrConfig,
  LangCode,
  OcrCapabilities,
  OcrResultPayload,
} from "../types";
import {
  copyTextToClipboard,
  getOcrCapabilities,
  ocrRecognizeAi,
  ocrRecognizeNative,
  ocrRecognizeWasm,
  pickLocalImageAsDataUrl,
  readImageFromClipboard,
  saveTextWithDialog,
} from "../services/tauriBridge";
import { getText } from "../i18n";

interface OcrViewProps {
  lang: LangCode;
  sourceImage: string | null;
  autoRunTrigger: number;
  onSetSourceImage: (dataUrl: string) => void;
  onSendTextToAirSync: (text: string) => void;
  onToast: (msg: string, kind?: "success" | "error" | "info") => void;
}

type OcrEngineMode = "native" | "wasm" | "ai";

const AI_STORAGE_KEY = "cineecatch_ai_ocr_cfg_v1";

export const OcrView: React.FC<OcrViewProps> = ({
  lang,
  sourceImage,
  autoRunTrigger,
  onSetSourceImage,
  onSendTextToAirSync,
  onToast,
}) => {
  const t = getText(lang);
  const [caps, setCaps] = useState<OcrCapabilities | null>(null);
  const [engineMode, setEngineMode] = useState<OcrEngineMode>("wasm");
  const [wasmLang, setWasmLang] = useState("chi_sim+eng");
  const [showAiConfig, setShowAiConfig] = useState(false);
  const [aiCfg, setAiCfg] = useState<AiOcrConfig>(() => {
    try {
      const saved = localStorage.getItem(AI_STORAGE_KEY);
      if (saved) return JSON.parse(saved);
    } catch {
      // ignore
    }
    return {
      apiBase: "https://api.openai.com/v1",
      apiKey: "",
      model: "gpt-4o-mini",
      prompt:
        "请精准提取图片中的所有文字内容，保持原有的段落和换行排版，不要输出任何额外的解释。",
    };
  });

  const [running, setRunning] = useState(false);
  const [progressMsg, setProgressMsg] = useState("");
  const [ocrResult, setOcrResult] = useState<OcrResultPayload | null>(null);
  const [editableText, setEditableText] = useState("");

  useEffect(() => {
    getOcrCapabilities().then((c) => {
      setCaps(c);
      if (c.native_offline_available) {
        setEngineMode("native");
      } else {
        setEngineMode("wasm");
      }
    });
  }, []);

  useEffect(() => {
    if (autoRunTrigger > 0 && sourceImage) {
      runOcr(sourceImage);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [autoRunTrigger]);

  const saveAiCfg = (next: AiOcrConfig) => {
    setAiCfg(next);
    try {
      localStorage.setItem(AI_STORAGE_KEY, JSON.stringify(next));
    } catch {
      // ignore
    }
  };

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
            ? `识别完成 (${res.elapsed_ms}ms)，共 ${res.text.length} 字`
            : `OCR completed (${res.elapsed_ms}ms), ${res.text.length} chars`,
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
        <div className="card-header-bar">
          <h3>
            <ScanText size={18} className="accent-icon" /> {t.ocr.sourceTitle}
          </h3>
          <div className="action-btn-group">
            <button className="btn btn-sm btn-outline" onClick={handlePasteImg}>
              <ClipboardPaste size={14} /> {t.ocr.pasteImg}
            </button>
            <button
              className="btn btn-sm btn-outline"
              onClick={handleImportImg}
            >
              <FolderOpen size={14} /> {t.ocr.pickImg}
            </button>
          </div>
        </div>

        <div className="engine-selector-bar">
          {caps?.native_offline_available && (
            <button
              className={`engine-chip ${engineMode === "native" ? "active" : ""}`}
              onClick={() => setEngineMode("native")}
            >
              <Cpu size={14} /> {t.ocr.nativeEngine}
            </button>
          )}
          <button
            className={`engine-chip ${engineMode === "wasm" ? "active" : ""}`}
            onClick={() => setEngineMode("wasm")}
          >
            <Globe size={14} /> {t.ocr.wasmEngine}
          </button>
          <button
            className={`engine-chip ${engineMode === "ai" ? "active" : ""}`}
            onClick={() => setEngineMode("ai")}
          >
            <Bot size={14} /> {t.ocr.aiEngine}
          </button>

          {engineMode === "wasm" && (
            <select
              className="mini-select"
              value={wasmLang}
              onChange={(e) => setWasmLang(e.target.value)}
            >
              <option value="chi_sim+eng">中文+EN (chi_sim+eng)</option>
              <option value="eng">English (eng)</option>
              <option value="chi_tra+eng">繁中+EN (chi_tra+eng)</option>
            </select>
          )}

          {engineMode === "ai" && (
            <button
              className="btn btn-sm btn-ghost"
              onClick={() => setShowAiConfig((v) => !v)}
            >
              <Settings2 size={15} /> {t.ocr.apiConfig}
            </button>
          )}
        </div>

        {engineMode === "ai" && showAiConfig && (
          <div className="ai-config-box">
            <div className="form-row-2col">
              <label>
                <span>OpenAI API Base URL</span>
                <input
                  type="text"
                  placeholder="https://api.openai.com/v1"
                  value={aiCfg.apiBase}
                  onChange={(e) =>
                    saveAiCfg({ ...aiCfg, apiBase: e.target.value })
                  }
                />
              </label>
              <label>
                <span>Vision Model</span>
                <input
                  type="text"
                  placeholder="gpt-4o-mini / gemini-2.5-flash"
                  value={aiCfg.model}
                  onChange={(e) =>
                    saveAiCfg({ ...aiCfg, model: e.target.value })
                  }
                />
              </label>
            </div>
            <label>
              <span>API Key</span>
              <input
                type="password"
                placeholder="sk-..."
                value={aiCfg.apiKey}
                onChange={(e) =>
                  saveAiCfg({ ...aiCfg, apiKey: e.target.value })
                }
              />
            </label>
          </div>
        )}

        <div className="ocr-image-box">
          {sourceImage ? (
            <img src={sourceImage} alt="OCR source" />
          ) : (
            <div className="empty-placeholder">
              <ScanText size={40} strokeWidth={1.4} />
              <p>{t.ocr.emptyTitle}</p>
              <span>{t.ocr.emptySub}</span>
            </div>
          )}
        </div>

        <button
          className="btn btn-primary btn-block"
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
      </section>

      <section className="glass-card ocr-pane">
        <div className="card-header-bar">
          <div>
            <h3>{t.ocr.resultTitle}</h3>
            {ocrResult && (
              <span className="meta-tag">
                {ocrResult.engine} · {ocrResult.elapsed_ms}ms ·{" "}
                {editableText.length} {t.ocr.chars}
              </span>
            )}
          </div>
          <div className="action-btn-group">
            <button
              className="btn btn-sm btn-ghost"
              disabled={!editableText}
              onClick={handleMergeLines}
            >
              <WrapText size={15} /> {t.ocr.mergeLines}
            </button>
            <button
              className="btn btn-sm btn-outline"
              disabled={!editableText}
              onClick={() => onSendTextToAirSync(editableText)}
            >
              <Send size={14} /> {t.ocr.beamText}
            </button>
            <button
              className="btn btn-sm btn-secondary"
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
              <ClipboardCheck size={15} /> {t.ocr.copyAll}
            </button>
          </div>
        </div>

        <textarea
          className="ocr-result-textarea"
          placeholder={t.ocr.placeholder}
          value={editableText}
          onChange={(e) => setEditableText(e.target.value)}
        />
      </section>
    </div>
  );
};
