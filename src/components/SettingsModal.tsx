import React, { useEffect, useState } from "react";
import {
  CheckCircle2,
  FolderOpen,
  Globe,
  Keyboard,
  Minimize2,
  Power,
  Settings,
  X,
} from "lucide-react";
import type { AppSettings, LocalDeviceProfile, PlatformInfo } from "../types";
import {
  p2pGetStatus,
  p2pUpdateSettings,
  pickDirectoryDialog,
  saveAppSettings,
} from "../services/tauriBridge";

interface SettingsModalProps {
  open: boolean;
  platform: PlatformInfo;
  settings: AppSettings;
  onClose: () => void;
  onSaved: (next: AppSettings) => void;
  onToast: (msg: string, kind?: "success" | "error" | "info") => void;
}

export const SettingsModal: React.FC<SettingsModalProps> = ({
  open,
  platform,
  settings,
  onClose,
  onSaved,
  onToast,
}) => {
  const [form, setForm] = useState<AppSettings>(settings);
  const [profile, setProfile] = useState<LocalDeviceProfile | null>(null);
  const [deviceName, setDeviceName] = useState("");
  const [pinCode, setPinCode] = useState("");
  const [saveDir, setSaveDir] = useState("");
  const [autoApply, setAutoApply] = useState(true);
  const [autoSync, setAutoSync] = useState(false);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (!open) return;
    setForm(settings);
    p2pGetStatus()
      .then(({ profile: prof }) => {
        setProfile(prof);
        setDeviceName(prof.device_name);
        setPinCode(prof.pin_code);
        setSaveDir(prof.save_dir);
        setAutoApply(prof.auto_apply_clipboard);
        setAutoSync(prof.auto_sync_clipboard);
      })
      .catch(() => {});
  }, [open, settings]);

  if (!open) return null;

  const handleSaveAll = async () => {
    setSaving(true);
    try {
      const savedSettings = await saveAppSettings(form);
      if (profile) {
        await p2pUpdateSettings({
          deviceName,
          pinCode,
          autoApplyClipboard: autoApply,
          autoSyncClipboard: autoSync,
          saveDir,
        });
      }
      onSaved(savedSettings);
      onToast("设置已保存并立即生效", "success");
      onClose();
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div
        className="glass-card settings-modal-card"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="card-header-bar settings-modal-header">
          <h3>
            <Settings size={19} className="accent-icon" /> 妙捕软件设置 (v0.2.0)
          </h3>
          <button className="btn btn-sm btn-ghost" onClick={onClose}>
            <X size={17} />
          </button>
        </div>

        <div className="settings-modal-body">
          {/* Section 1: Desktop Window & Tray Behavior */}
          {!platform.is_mobile && (
            <div className="settings-section">
              <h4>
                <Minimize2 size={15} /> 常规与关闭按钮行为
              </h4>

              <div className="close-behavior-grid">
                <label
                  className={`choice-card ${
                    form.close_action === "minimize_to_tray" ? "active" : ""
                  }`}
                  onClick={() =>
                    setForm({ ...form, close_action: "minimize_to_tray" })
                  }
                >
                  <input
                    type="radio"
                    name="close_action"
                    checked={form.close_action === "minimize_to_tray"}
                    onChange={() =>
                      setForm({ ...form, close_action: "minimize_to_tray" })
                    }
                  />
                  <div>
                    <strong>最小化到系统托盘（推荐）</strong>
                    <span>
                      点击右上角 × 时隐藏到右下角托盘，不退出程序，保持快捷键随时截图与后台隔空接收
                    </span>
                  </div>
                </label>

                <label
                  className={`choice-card ${
                    form.close_action === "quit" ? "active" : ""
                  }`}
                  onClick={() => setForm({ ...form, close_action: "quit" })}
                >
                  <input
                    type="radio"
                    name="close_action"
                    checked={form.close_action === "quit"}
                    onChange={() => setForm({ ...form, close_action: "quit" })}
                  />
                  <div>
                    <strong>
                      <Power size={13} style={{ display: "inline", marginRight: 4 }} />
                      直接关闭退出程序
                    </strong>
                    <span>点击右上角 × 时彻底关闭妙捕所有后台进程</span>
                  </div>
                </label>
              </div>

              <label className="checkbox-pill" style={{ marginTop: 8 }}>
                <input
                  type="checkbox"
                  checked={form.start_minimized}
                  onChange={(e) =>
                    setForm({ ...form, start_minimized: e.target.checked })
                  }
                />
                <span>启动软件时静默最小化到系统托盘</span>
              </label>
            </div>
          )}

          {/* Section 2: Capture & Shortcut Preferences */}
          <div className="settings-section">
            <h4>
              <Keyboard size={15} /> 截图与图像偏好
            </h4>
            <div className="form-row-2col">
              {platform.supports_global_shortcut && (
                <label>
                  <span>全局框选截图快捷键</span>
                  <select
                    className="settings-select"
                    value={form.capture_shortcut}
                    onChange={(e) =>
                      setForm({ ...form, capture_shortcut: e.target.value })
                    }
                  >
                    <option value="Alt+S">Alt + S (默认)</option>
                    <option value="Alt+A">Alt + A (微信风格)</option>
                    <option value="Ctrl+Shift+S">Ctrl + Shift + S</option>
                    <option value="Ctrl+Alt+A">Ctrl + Alt + A</option>
                    <option value="F1">F1 一键截屏</option>
                  </select>
                </label>
              )}

              <label>
                <span>默认图像保存格式</span>
                <select
                  className="settings-select"
                  value={form.default_image_format}
                  onChange={(e) =>
                    setForm({
                      ...form,
                      default_image_format: e.target.value as "png" | "jpg" | "webp",
                    })
                  }
                >
                  <option value="png">PNG 高清无损 (推荐)</option>
                  <option value="jpg">JPEG 轻量压缩</option>
                  <option value="webp">WebP 高压缩率</option>
                </select>
              </label>
            </div>

            {platform.supports_screen_capture && (
              <label className="checkbox-pill" style={{ marginTop: 8 }}>
                <input
                  type="checkbox"
                  checked={form.hide_main_on_capture}
                  onChange={(e) =>
                    setForm({ ...form, hide_main_on_capture: e.target.checked })
                  }
                />
                <span>触发截图时自动隐藏妙捕主界面窗口</span>
              </label>
            )}
          </div>

          {/* Section 3: Cross-Network & Local Sync Settings */}
          <div className="settings-section">
            <h4>
              <Globe size={15} /> 隔空互联与文件接收设置
            </h4>

            <div className="form-row-2col">
              <label>
                <span>本机显示名称</span>
                <input
                  type="text"
                  value={deviceName}
                  onChange={(e) => setDeviceName(e.target.value)}
                />
              </label>

              <label>
                <span>跨网加密通信服务器节点</span>
                <select
                  className="settings-select"
                  value={form.relay_endpoint}
                  onChange={(e) =>
                    setForm({ ...form, relay_endpoint: e.target.value })
                  }
                >
                  <option value="mqtts://broker.emqx.io:8883">
                    EMQX 全球高速 TLS 节点 (8883 · 推荐)
                  </option>
                  <option value="wss://broker.emqx.io:8084/mqtt">
                    EMQX WebSocket TLS 穿透节点 (8084)
                  </option>
                  <option value="wss://broker.hivemq.com:8884/mqtt">
                    HiveMQ 国际备用 WSS 节点 (8884)
                  </option>
                </select>
              </label>
            </div>

            {!platform.is_mobile && (
              <label style={{ marginTop: 8 }}>
                <span>接收文件默认保存目录</span>
                <div className="input-with-btn">
                  <input
                    type="text"
                    value={saveDir}
                    onChange={(e) => setSaveDir(e.target.value)}
                  />
                  <button
                    className="btn btn-sm btn-outline"
                    onClick={async () => {
                      const d = await pickDirectoryDialog();
                      if (d) setSaveDir(d);
                    }}
                  >
                    <FolderOpen size={14} /> 浏览
                  </button>
                </div>
              </label>
            )}

            <div className="toggle-stack" style={{ marginTop: 8 }}>
              <label className="checkbox-pill">
                <input
                  type="checkbox"
                  checked={autoApply}
                  onChange={(e) => setAutoApply(e.target.checked)}
                />
                <span>收到隔空文本或截图时自动写入本机系统内存剪贴板</span>
              </label>
            </div>
          </div>
        </div>

        <div className="settings-modal-footer">
          <button className="btn btn-outline" onClick={onClose}>
            取消
          </button>
          <button
            className="btn btn-primary"
            disabled={saving}
            onClick={handleSaveAll}
          >
            <CheckCircle2 size={16} /> {saving ? "保存中..." : "保存并生效"}
          </button>
        </div>
      </div>
    </div>
  );
};
