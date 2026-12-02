import React, { useEffect, useState } from "react";
import {
  CheckCircle2,
  FolderOpen,
  Globe,
  Keyboard,
  Palette,
  Power,
  RotateCcw,
  Settings,
  X,
} from "lucide-react";
import type {
  AppSettings,
  BoardBackground,
  LangCode,
  LocalDeviceProfile,
  PlatformInfo,
  ThemeMode,
} from "../types";
import {
  p2pGetStatus,
  p2pUpdateSettings,
  pickDirectoryDialog,
  saveAppSettings,
} from "../services/tauriBridge";
import { getText } from "../i18n";

interface SettingsModalProps {
  open: boolean;
  platform: PlatformInfo;
  settings: AppSettings;
  onPreviewAppearance: (lang: LangCode, theme: ThemeMode) => void;
  onClose: () => void;
  onSaved: (next: AppSettings) => void;
  onToast: (msg: string, kind?: "success" | "error" | "info") => void;
}

export const SettingsModal: React.FC<SettingsModalProps> = ({
  open,
  platform,
  settings,
  onPreviewAppearance,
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
  const [autoSync, setAutoSync] = useState(true);
  const [saving, setSaving] = useState(false);

  const t = getText(form.language);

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

  // Cancel / Backdrop / [×] -> revert live language & theme preview back to saved settings!
  const handleCancelAndRevert = () => {
    onPreviewAppearance(settings.language, settings.theme);
    onClose();
  };

  const handleLanguageChange = (nextLang: LangCode) => {
    setForm((prev) => {
      onPreviewAppearance(nextLang, prev.theme);
      return { ...prev, language: nextLang };
    });
  };

  const handleThemeChange = (nextTheme: ThemeMode) => {
    setForm((prev) => {
      onPreviewAppearance(prev.language, nextTheme);
      return { ...prev, theme: nextTheme };
    });
  };

  const handleSaveAll = async () => {
    setSaving(true);
    try {
      let updatedSaveDir = saveDir;
      if (profile) {
        const updatedProf = await p2pUpdateSettings({
          deviceName,
          pinCode,
          autoApplyClipboard: autoApply,
          autoSyncClipboard: autoSync,
          saveDir,
        });
        updatedSaveDir = updatedProf.save_dir;
      }
      const savedSettings = await saveAppSettings({
        ...form,
        device_name: deviceName,
        pin_code: pinCode,
        save_dir: updatedSaveDir,
        auto_apply_clipboard: autoApply,
        auto_sync_clipboard: autoSync,
      });
      onSaved(savedSettings);
      onToast(
        form.language === "zh" ? "设置已保存并生效" : "Settings saved",
        "success"
      );
      onClose();
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="modal-backdrop" onClick={handleCancelAndRevert}>
      <div
        className="glass-card settings-modal-card"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="card-header-bar settings-modal-header">
          <h3>
            <Settings size={18} className="accent-icon" /> {t.settings.title}{" "}
            (v0.4.0)
          </h3>
          <button
            className="btn btn-sm btn-ghost"
            onClick={handleCancelAndRevert}
          >
            <X size={17} />
          </button>
        </div>

        <div className="settings-modal-body">
          {/* Section 1: Live Language & Theme + Window Behavior */}
          <div className="settings-section">
            <h4>
              <Palette size={15} /> {t.settings.generalSection}
            </h4>

            <div className="form-row-2col">
              <label>
                <span>{t.settings.languageLabel}</span>
                <select
                  className="settings-select"
                  value={form.language}
                  onChange={(e) =>
                    handleLanguageChange(e.target.value as LangCode)
                  }
                >
                  <option value="zh">{t.settings.langZhOption}</option>
                  <option value="en">{t.settings.langEnOption}</option>
                </select>
              </label>

              <label>
                <span>{t.settings.themeLabel}</span>
                <select
                  className="settings-select"
                  value={form.theme}
                  onChange={(e) =>
                    handleThemeChange(e.target.value as ThemeMode)
                  }
                >
                  <option value="dark">{t.settings.themeDark}</option>
                  <option value="light">{t.settings.themeLight}</option>
                  <option value="system">{t.settings.themeSystem}</option>
                </select>
              </label>
            </div>

            {!platform.is_mobile && (
              <>
                <div style={{ marginTop: 11, marginBottom: 5, fontSize: 12 }}>
                  <span>{t.settings.closeBehaviorLabel}</span>
                </div>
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
                      <strong>{t.settings.minToTrayTitle}</strong>
                      <span>{t.settings.minToTrayDesc}</span>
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
                        <Power
                          size={13}
                          style={{ display: "inline", marginRight: 4 }}
                        />
                        {t.settings.quitAppTitle}
                      </strong>
                      <span>{t.settings.quitAppDesc}</span>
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
                  <span>{t.settings.startMinimized}</span>
                </label>
              </>
            )}
          </div>

          {/* Section 2: Capture & Whiteboard Defaults */}
          <div className="settings-section">
            <h4>
              <Keyboard size={15} /> {t.settings.captureSection}
            </h4>
            <div className="form-row-2col">
              {platform.supports_global_shortcut && (
                <label>
                  <span>{t.settings.shortcutLabel}</span>
                  <select
                    className="settings-select"
                    value={form.capture_shortcut}
                    onChange={(e) =>
                      setForm({ ...form, capture_shortcut: e.target.value })
                    }
                  >
                    <option value="Alt+S">Alt + S (Default)</option>
                    <option value="Alt+A">Alt + A</option>
                    <option value="Ctrl+Shift+S">Ctrl + Shift + S</option>
                    <option value="Ctrl+Alt+A">Ctrl + Alt + A</option>
                    <option value="F1">F1</option>
                  </select>
                </label>
              )}

              <label>
                <span>{t.settings.formatLabel}</span>
                <select
                  className="settings-select"
                  value={form.default_image_format}
                  onChange={(e) =>
                    setForm({
                      ...form,
                      default_image_format: e.target.value as
                        | "png"
                        | "jpg"
                        | "webp",
                    })
                  }
                >
                  <option value="png">PNG (Default)</option>
                  <option value="jpg">JPEG</option>
                  <option value="webp">WebP</option>
                </select>
              </label>

              <label>
                <span>{t.settings.boardBgLabel}</span>
                <select
                  className="settings-select"
                  value={form.default_board_bg || "dots"}
                  onChange={(e) =>
                    setForm({
                      ...form,
                      default_board_bg: e.target.value as BoardBackground,
                    })
                  }
                >
                  <option value="dots">{t.settings.boardBgDots}</option>
                  <option value="grid">{t.settings.boardBgGrid}</option>
                  <option value="white">{t.settings.boardBgWhite}</option>
                  <option value="dark">{t.settings.boardBgDark}</option>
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
                <span>{t.settings.hideMainOnCap}</span>
              </label>
            )}
          </div>

          {/* Section 3: Cross-Network & Default Save Directory (Both Desktop & Mobile!) */}
          <div className="settings-section">
            <h4>
              <Globe size={15} /> {t.settings.syncSection}
            </h4>

            <div className="form-row-2col">
              <label>
                <span>{t.settings.deviceNameLabel}</span>
                <input
                  type="text"
                  value={deviceName}
                  onChange={(e) => setDeviceName(e.target.value)}
                />
              </label>

              <label>
                <span>{t.settings.relayLabel}</span>
                <select
                  className="settings-select"
                  value={form.relay_endpoint}
                  onChange={(e) =>
                    setForm({ ...form, relay_endpoint: e.target.value })
                  }
                >
                  <option value="mqtts://broker.emqx.io:8883">
                    EMQX TLS (8883 · Default)
                  </option>
                  <option value="wss://broker.emqx.io:8084/mqtt">
                    EMQX WebSocket TLS (8084)
                  </option>
                  <option value="wss://broker.hivemq.com:8884/mqtt">
                    HiveMQ Global WSS (8884)
                  </option>
                </select>
              </label>
            </div>

            <label style={{ marginTop: 9 }}>
              <span>{t.settings.saveDirLabel}</span>
              <div className="input-with-btn">
                <input
                  type="text"
                  placeholder="CineeCatch"
                  value={saveDir}
                  onChange={(e) => setSaveDir(e.target.value)}
                />
                {!platform.is_mobile ? (
                  <button
                    className="btn btn-sm btn-outline"
                    onClick={async () => {
                      const d = await pickDirectoryDialog();
                      if (d) setSaveDir(d);
                    }}
                  >
                    <FolderOpen size={13} /> {t.settings.browseBtn}
                  </button>
                ) : (
                  <button
                    className="btn btn-sm btn-outline"
                    onClick={() => setSaveDir("CineeCatch")}
                  >
                    <RotateCcw size={13} /> {t.settings.resetDefaultBtn}
                  </button>
                )}
              </div>
              {platform.is_mobile && (
                <span className="field-hint-mini">
                  {t.settings.saveDirMobileHint}
                </span>
              )}
            </label>

            <div className="toggle-stack" style={{ marginTop: 10 }}>
              <label className="checkbox-pill">
                <input
                  type="checkbox"
                  checked={autoSync}
                  onChange={(e) => setAutoSync(e.target.checked)}
                />
                <span>{t.settings.autoSyncClip}</span>
              </label>

              <label className="checkbox-pill" style={{ marginTop: 6 }}>
                <input
                  type="checkbox"
                  checked={autoApply}
                  onChange={(e) => setAutoApply(e.target.checked)}
                />
                <span>{t.settings.autoApplyClip}</span>
              </label>
            </div>
          </div>
        </div>

        <div className="settings-modal-footer">
          <button className="btn btn-outline" onClick={handleCancelAndRevert}>
            {t.settings.cancel}
          </button>
          <button
            className="btn btn-primary"
            disabled={saving}
            onClick={handleSaveAll}
          >
            <CheckCircle2 size={15} />{" "}
            {saving ? t.settings.saving : t.settings.save}
          </button>
        </div>
      </div>
    </div>
  );
};
