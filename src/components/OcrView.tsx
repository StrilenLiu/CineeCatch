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
import type { AiOcrConfig, OcrCapabilities, OcrResultPayload } from "../types";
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

interface OcrViewProps {
  sourceImage: string | null;
  autoRunTrigger: number;
  onSetSourceImage: (dataUrl: string) => void;
  onSendTextToAirSync: (text: string) => void;
  onToast: (msg: string, kind?: "success" | "error" | "info") => void;
}

type OcrEngineMode = "native" | "wasm" | "ai";

const AI_STORAGE_KEY = "cineecatch_ai_ocr_cfg_v1";

export const OcrView: React.FC<OcrViewProps> = ({
  sourceImage,
  autoRunTrigger,
  onSetSourceImage,
  onSendTextToAirSync,
  onToast,
}) => {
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
      onToast("请先载入或粘贴需要提取文字的图像", "info");
      return;
    }
    setRunning(true);
    setProgressMsg("正在初始化识别引擎...");
    try {
      let res: OcrResultPayload;
      if (engineMode === "native") {
        res = await ocrRecognizeNative(imgToProcess);
      } else if (engineMode === "wasm") {
        res = await ocrRecognizeWasm(imgToProcess, wasmLang, (pct, status) => {
          setProgressMsg(`${status} (${pct}%)`);
        });
      } else {
        setProgressMsg("正在请求 AI 视觉大模型...");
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
        onToast("未在图像中检测到清晰的文字内容", "info");
      } else {
        onToast(
          `识别完成 (${res.elapsed_ms}ms)，共提取 ${res.text.length} 个字符`,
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
    onToast("已智能合并段落断行", "info");
  };

  const handleCopyResult = async () => {
    if (!editableText.trim()) return;
    await copyTextToClipboard(editableText);
    onToast("识别文本已复制到系统剪贴板", "success");
  };

  const handleExportTxt = async () => {
    if (!editableText.trim()) return;
    const path = await saveTextWithDialog(editableText);
    if (path) onToast(`文本已导出至：${path}`, "success");
  };

  return (
    <div className="ocr-split-layout">
      {/* Left Column: Image Source & Engine Controls */}
      <section className="glass-card ocr-pane">
        <div className="card-header-bar">
          <h3>
            <ScanText size={18} className="accent-icon" /> 待识别图像源
          </h3>
          <div className="action-btn-group">
            <button className="btn btn-sm btn-outline" onClick={handlePasteImg}>
              <ClipboardPaste size={14} /> 粘贴剪贴板图
            </button>
            <button className="btn btn-sm btn-outline" onClick={handleImportImg}>
              <FolderOpen size={14} /> 选择图片
            </button>
          </div>
        </div>

        {/* Engine Switcher */}
        <div className="engine-selector-bar">
          {caps?.native_offline_available && (
            <button
              className={`engine-chip ${engineMode === "native" ? "active" : ""}`}
              onClick={() => setEngineMode("native")}
            >
              <Cpu size={14} /> 系统原生离线 (极速)
            </button>
          )}
          <button
            className={`engine-chip ${engineMode === "wasm" ? "active" : ""}`}
            onClick={() => setEngineMode("wasm")}
          >
            <Globe size={14} /> 跨平台 WASM 离线
          </button>
          <button
            className={`engine-chip ${engineMode === "ai" ? "active" : ""}`}
            onClick={() => setEngineMode("ai")}
          >
            <Bot size={14} /> AI 视觉大模型
          </button>

          {engineMode === "wasm" && (
            <select
              className="mini-select"
              value={wasmLang}
              onChange={(e) => setWasmLang(e.target.value)}
            >
              <option value="chi_sim+eng">中英混合 (chi_sim+eng)</option>
              <option value="eng">纯英文 (eng)</option>
              <option value="chi_tra+eng">繁中+英文 (chi_tra+eng)</option>
            </select>
          )}

          {engineMode === "ai" && (
            <button
              className="btn btn-sm btn-ghost"
              onClick={() => setShowAiConfig((v) => !v)}
            >
              <Settings2 size={15} /> 接口设置
            </button>
          )}
        </div>

        {/* Optional AI Config Drawer */}
        {engineMode === "ai" && showAiConfig && (
          <div className="ai-config-box">
            <div className="form-row-2col">
              <label>
                <span>OpenAI 兼容 API Base URL</span>
                <input
                  type="text"
                  placeholder="https://api.openai.com/v1 或本地 Ollama"
                  value={aiCfg.apiBase}
                  onChange={(e) => saveAiCfg({ ...aiCfg, apiBase: e.target.value })}
                />
              </label>
              <label>
                <span>视觉模型名称 (Model)</span>
                <input
                  type="text"
                  placeholder="gpt-4o-mini / gemini-2.5-flash / qwen-vl-max"
                  value={aiCfg.model}
                  onChange={(e) => saveAiCfg({ ...aiCfg, model: e.target.value })}
                />
              </label>
            </div>
            <label>
              <span>API Key (仅保存在本机本地存储)</span>
              <input
                type="password"
                placeholder="sk-..."
                value={aiCfg.apiKey}
                onChange={(e) => saveAiCfg({ ...aiCfg, apiKey: e.target.value })}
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
              <p>从截图、白板或剪贴板载入图片</p>
              <span>支持离线中英文混排提取与可选 AI 视觉高精度识别</span>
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
              <span>{progressMsg || "正在识别文字..."}</span>
            </>
          ) : (
            <>
              <ScanText size={17} />
              <span>立即开始图转文字识别</span>
            </>
          )}
        </button>
      </section>

      {/* Right Column: Editable Text Output */}
      <section className="glass-card ocr-pane">
        <div className="card-header-bar">
          <div>
            <h3>识别结果编辑区</h3>
            {ocrResult && (
              <span className="meta-tag">
                {ocrResult.engine} · {ocrResult.elapsed_ms}ms · {editableText.length} 字
              </span>
            )}
          </div>
          <div className="action-btn-group">
            <button
              className="btn btn-sm btn-ghost"
              disabled={!editableText}
              onClick={handleMergeLines}
              title="智能合并多余换行"
            >
              <WrapText size={15} /> 合并断行
            </button>
            <button
              className="btn btn-sm btn-outline"
              disabled={!editableText}
              onClick={() => onSendTextToAirSync(editableText)}
            >
              <Send size={14} /> 隔空发送
            </button>
            <button
              className="btn btn-sm btn-secondary"
              disabled={!editableText}
              onClick={handleExportTxt}
            >
              <Download size={14} /> 导出文档
            </button>
            <button
              className="btn btn-sm btn-primary"
              disabled={!editableText}
              onClick={handleCopyResult}
            >
              <ClipboardCheck size={15} /> 复制全文
            </button>
          </div>
        </div>

        <textarea
          className="ocr-result-textarea"
          placeholder="识别出的文字将显示在这里，你可以直接编辑校对、一键复制或隔空投送到其他设备..."
          value={editableText}
          onChange={(e) => setEditableText(e.target.value)}
        />
      </section>
    </div>
  );
};
