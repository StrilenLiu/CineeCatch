import React, { useEffect, useState } from "react";
import {
  ArrowDownLeft,
  ArrowUpRight,
  CheckCircle2,
  ClipboardCheck,
  ClipboardPaste,
  Download,
  FileUp,
  FolderOpen,
  Image as ImageIcon,
  Laptop,
  Lock,
  Palette,
  Plus,
  QrCode as QrCodeIcon,
  Radio,
  RefreshCw,
  ScanText,
  Send,
  Settings,
  Smartphone,
  Wifi,
  X,
} from "lucide-react";
import type {
  LocalDeviceProfile,
  PeerDevice,
  QrPortalInfo,
  TransferProgressPayload,
  TransferRecord,
} from "../types";
import {
  copyImageToClipboard,
  copyTextToClipboard,
  p2pAddManualPeer,
  p2pGetQrPortal,
  p2pGetStatus,
  p2pSendClipboard,
  p2pSendFile,
  p2pShareToPortal,
  p2pUpdateSettings,
  pickDirectoryDialog,
  pickFilesForTransfer,
  readImageFromClipboard,
  readTextFromClipboard,
  saveImageWithDialog,
  subscribeTauriEvent,
} from "../services/tauriBridge";

interface AirSyncViewProps {
  stagedImage: string | null;
  stagedText: string;
  onSetStagedImage: (dataUrl: string | null) => void;
  onSetStagedText: (text: string) => void;
  onOpenImageInWhiteboard: (dataUrl: string) => void;
  onOpenImageInOcr: (dataUrl: string) => void;
  onToast: (msg: string, kind?: "success" | "error" | "info") => void;
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

export const AirSyncView: React.FC<AirSyncViewProps> = ({
  stagedImage,
  stagedText,
  onSetStagedImage,
  onSetStagedText,
  onOpenImageInWhiteboard,
  onOpenImageInOcr,
  onToast,
}) => {
  const [profile, setProfile] = useState<LocalDeviceProfile | null>(null);
  const [peers, setPeers] = useState<PeerDevice[]>([]);
  const [history, setHistory] = useState<TransferRecord[]>([]);
  const [selectedPeerIds, setSelectedPeerIds] = useState<string[]>([]);
  const [peerPinInput, setPeerPinInput] = useState("");
  const [manualAddr, setManualAddr] = useState("");
  const [showSettings, setShowSettings] = useState(false);

  // QR Portal modal state
  const [showQrModal, setShowQrModal] = useState(false);
  const [qrPortal, setQrPortal] = useState<QrPortalInfo | null>(null);

  // Editable settings form
  const [editName, setEditName] = useState("");
  const [editPin, setEditPin] = useState("");
  const [editSaveDir, setEditSaveDir] = useState("");
  const [editAutoApply, setEditAutoApply] = useState(true);
  const [editAutoSync, setEditAutoSync] = useState(false);

  const [activeProgress, setActiveProgress] = useState<TransferProgressPayload | null>(
    null
  );
  const [sending, setSending] = useState(false);

  const refreshStatus = async () => {
    try {
      const { profile: prof, peers: pList, history: hist } = await p2pGetStatus();
      setProfile(prof);
      setPeers(pList);
      setHistory(hist);
      setSelectedPeerIds((prev) => {
        const valid = prev.filter((id) => pList.some((p) => p.device_id === id));
        if (valid.length === 0 && pList.length > 0) {
          return [pList[0].device_id];
        }
        return valid;
      });
    } catch {
      // ignore
    }
  };

  useEffect(() => {
    refreshStatus().then(() => {});
    const timer = window.setInterval(refreshStatus, 3500);

    let unlistenPeers: (() => void) | null = null;
    let unlistenTransfer: (() => void) | null = null;
    let unlistenProgress: (() => void) | null = null;

    subscribeTauriEvent<PeerDevice[]>("p2p://peers-updated", (list) => {
      setPeers(list);
    }).then((fn) => (unlistenPeers = fn));

    subscribeTauriEvent<TransferRecord>("p2p://transfer", (rec) => {
      setHistory((prev) => [rec, ...prev.filter((r) => r.id !== rec.id)].slice(0, 50));
      if (rec.direction === "incoming") {
        onToast(
          `收到来自「${rec.peer_name}」的${
            rec.kind === "file"
              ? "文件"
              : rec.kind === "image"
              ? "隔空图像"
              : "剪贴板文本"
          }：${rec.summary}`,
          "success"
        );
      }
      setTimeout(() => setActiveProgress(null), 1200);
    }).then((fn) => (unlistenTransfer = fn));

    subscribeTauriEvent<TransferProgressPayload>("p2p://progress", (prog) => {
      setActiveProgress(prog);
    }).then((fn) => (unlistenProgress = fn));

    return () => {
      window.clearInterval(timer);
      unlistenPeers?.();
      unlistenTransfer?.();
      unlistenProgress?.();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    if (profile && !showSettings) {
      setEditName(profile.device_name);
      setEditPin(profile.pin_code);
      setEditSaveDir(profile.save_dir);
      setEditAutoApply(profile.auto_apply_clipboard);
      setEditAutoSync(profile.auto_sync_clipboard);
    }
  }, [profile, showSettings]);

  const openQrPortalModal = async () => {
    try {
      const info = await p2pGetQrPortal();
      setQrPortal(info);
      setShowQrModal(true);
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleShareToPhonePortal = async (kind: "text" | "image" | "file") => {
    try {
      if (kind === "text") {
        const text = stagedText.trim() || (await readTextFromClipboard());
        await p2pShareToPortal({ kind: "text", text });
        onToast("文本已发布到手机扫码页，手机点击即可复制", "success");
      } else if (kind === "image") {
        const img = stagedImage || (await readImageFromClipboard());
        await p2pShareToPortal({ kind: "image", imageBase64: img });
        onToast("高清图像已发布到手机扫码页，手机可长按存相册或下载", "success");
      } else {
        const files = await pickFilesForTransfer();
        if (files.length === 0) return;
        for (const fp of files) {
          await p2pShareToPortal({ kind: "file", filePath: fp });
        }
        onToast(`已共享 ${files.length} 个文件至手机扫码页，手机点下载即传`, "success");
      }
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const getTargetPeers = (): PeerDevice[] => {
    const targets = peers.filter((p) => selectedPeerIds.includes(p.device_id));
    return targets.length > 0 ? targets : peers;
  };

  const toggleSelectPeer = (id: string) => {
    setSelectedPeerIds((prev) =>
      prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id]
    );
  };

  const handleSaveSettings = async () => {
    try {
      const updated = await p2pUpdateSettings({
        deviceName: editName,
        pinCode: editPin,
        autoApplyClipboard: editAutoApply,
        autoSyncClipboard: editAutoSync,
        saveDir: editSaveDir,
      });
      setProfile(updated);
      setShowSettings(false);
      onToast("已保存本机隔空快传设置", "success");
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleAddManualPeer = async () => {
    if (!manualAddr.trim()) return;
    try {
      const added = await p2pAddManualPeer(manualAddr.trim());
      setManualAddr("");
      await refreshStatus();
      setSelectedPeerIds((prev) =>
        prev.includes(added.device_id) ? prev : [...prev, added.device_id]
      );
      onToast(`成功连接设备：${added.device_name}`, "success");
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleSendText = async (useSystemClipboard = false) => {
    const targets = getTargetPeers();
    const text = useSystemClipboard ? await readTextFromClipboard() : stagedText;
    if (!text.trim()) {
      onToast("待发送的文本内容为空", "info");
      return;
    }
    if (targets.length === 0) {
      await p2pShareToPortal({ kind: "text", text });
      onToast("暂无在线客户端，已自动发布至「手机扫码互联页」供手机复制", "info");
      return;
    }
    setSending(true);
    try {
      for (const peer of targets) {
        await p2pSendClipboard({
          ip: peer.ip,
          port: peer.http_port,
          peerName: peer.device_name,
          kind: "text",
          text,
          pinCode: peerPinInput || undefined,
        });
      }
      onToast(`已将文本隔空同步至 ${targets.length} 台设备`, "success");
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      setSending(false);
    }
  };

  const handleSendImage = async (fromClipboard = false) => {
    const targets = getTargetPeers();
    setSending(true);
    try {
      const img = fromClipboard ? await readImageFromClipboard() : stagedImage;
      if (!img) {
        onToast("没有可发送的内存图像，请先截图或粘贴图片", "info");
        return;
      }
      if (targets.length === 0) {
        await p2pShareToPortal({ kind: "image", imageBase64: img });
        onToast("暂无在线客户端，已自动共享至「手机扫码互联页」供手机保存", "info");
        return;
      }
      for (const peer of targets) {
        await p2pSendClipboard({
          ip: peer.ip,
          port: peer.http_port,
          peerName: peer.device_name,
          kind: "image",
          imageBase64: img,
          pinCode: peerPinInput || undefined,
        });
      }
      onToast(`已将图像隔空推送至 ${targets.length} 台设备的剪贴板`, "success");
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      setSending(false);
    }
  };

  const handleSendFiles = async () => {
    const targets = getTargetPeers();
    const files = await pickFilesForTransfer();
    if (files.length === 0) return;

    if (targets.length === 0) {
      for (const fp of files) {
        await p2pShareToPortal({ kind: "file", filePath: fp });
      }
      onToast("暂无在线客户端，文件已挂载到「手机扫码互联页」供手机直接下载", "info");
      return;
    }

    setSending(true);
    try {
      for (const filePath of files) {
        for (const peer of targets) {
          await p2pSendFile({
            ip: peer.ip,
            port: peer.http_port,
            peerName: peer.device_name,
            filePath,
            pinCode: peerPinInput || undefined,
          });
        }
      }
      onToast(`已完成 ${files.length} 个文件的局域网高速传输`, "success");
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      setSending(false);
      setTimeout(() => setActiveProgress(null), 1500);
    }
  };

  return (
    <div className="airsync-layout">
      {/* Top Device Status & Settings Card */}
      <section className="glass-card device-banner-card">
        <div className="device-identity">
          <div className="radar-pulse">
            <Radio size={22} />
          </div>
          <div>
            <h2>
              {profile?.device_name || "正在初始化局域网节点..."}
              {profile?.pin_code && (
                <span className="pin-badge">
                  <Lock size={12} /> PIN 保护中
                </span>
              )}
            </h2>
            <p className="muted-text">
              本机地址：<code>{profile ? `${profile.local_ip}:${profile.http_port}` : "--"}</code> ·
              同时支持「原生客户端 P2P 互传」与「iPhone/安卓相机扫码免装直连」
            </p>
          </div>
        </div>

        <div className="action-btn-group">
          <button className="btn btn-sm btn-primary" onClick={openQrPortalModal}>
            <QrCodeIcon size={15} /> 手机扫码互联 (免装App)
          </button>
          <button className="btn btn-sm btn-outline" onClick={refreshStatus}>
            <RefreshCw size={14} /> 刷新雷达
          </button>
          <button
            className={`btn btn-sm ${showSettings ? "btn-primary" : "btn-secondary"}`}
            onClick={() => setShowSettings((s) => !s)}
          >
            <Settings size={14} /> 节点设置
          </button>
        </div>

        {showSettings && (
          <div className="p2p-settings-drawer">
            <div className="form-row-2col">
              <label>
                <span>本机显示名称</span>
                <input
                  type="text"
                  value={editName}
                  onChange={(e) => setEditName(e.target.value)}
                />
              </label>
              <label>
                <span>接收验证 PIN 码 (留空则允许局域网免密互传)</span>
                <input
                  type="text"
                  placeholder="例如 8866"
                  value={editPin}
                  onChange={(e) => setEditPin(e.target.value)}
                />
              </label>
            </div>

            <label>
              <span>文件默认接收目录</span>
              <div className="input-with-btn">
                <input
                  type="text"
                  value={editSaveDir}
                  onChange={(e) => setEditSaveDir(e.target.value)}
                />
                <button
                  className="btn btn-sm btn-outline"
                  onClick={async () => {
                    const dir = await pickDirectoryDialog();
                    if (dir) setEditSaveDir(dir);
                  }}
                >
                  <FolderOpen size={14} /> 浏览
                </button>
              </div>
            </label>

            <div className="toggle-group-row">
              <label className="checkbox-pill">
                <input
                  type="checkbox"
                  checked={editAutoApply}
                  onChange={(e) => setEditAutoApply(e.target.checked)}
                />
                <span>收到隔空文本/图像时自动写入本机内存剪贴板 (可直接 Ctrl+V)</span>
              </label>

              <label className="checkbox-pill">
                <input
                  type="checkbox"
                  checked={editAutoSync}
                  onChange={(e) => setEditAutoSync(e.target.checked)}
                />
                <span>后台自动将本机新复制的文本广播至在线设备</span>
              </label>

              <button className="btn btn-sm btn-primary" onClick={handleSaveSettings}>
                <CheckCircle2 size={14} /> 保存设置
              </button>
            </div>
          </div>
        )}
      </section>

      {/* QR Code Phone Connect Modal */}
      {showQrModal && qrPortal && (
        <div className="modal-backdrop" onClick={() => setShowQrModal(false)}>
          <div className="glass-card qr-modal-card" onClick={(e) => e.stopPropagation()}>
            <div className="card-header-bar">
              <h3>
                <Smartphone size={18} className="accent-icon" /> iPhone / Android 扫码免安装互联
              </h3>
              <button className="btn btn-sm btn-ghost" onClick={() => setShowQrModal(false)}>
                <X size={16} />
              </button>
            </div>

            <div className="qr-modal-body">
              <div
                className="qr-svg-box"
                dangerouslySetInnerHTML={{ __html: qrPortal.svg_qr }}
              />
              <div className="qr-instructions">
                <p>
                  1. 确保手机与当前电脑连接<strong>同一个 Wi-Fi</strong>。
                </p>
                <p>
                  2. 打开 <strong>iPhone 系统相机</strong>或微信扫一扫对准左侧二维码打开网页（可在 Safari 点击「分享 → 添加到主屏幕」永久留存图标）。
                </p>
                <p>
                  3. 手机网页发送文字/图片会<strong>直接进入电脑剪贴板</strong>；你也可以点下方按钮把电脑内容推送到手机网页：
                </p>
                <div className="qr-url-pill">
                  <code>{qrPortal.url}</code>
                  <button
                    className="btn btn-sm btn-outline"
                    onClick={async () => {
                      await copyTextToClipboard(qrPortal.url);
                      onToast("已复制手机访问链接", "info");
                    }}
                  >
                    复制地址
                  </button>
                </div>

                <div className="action-btn-group" style={{ marginTop: 10 }}>
                  <button
                    className="btn btn-sm btn-secondary"
                    onClick={() => handleShareToPhonePortal("text")}
                  >
                    <ClipboardPaste size={14} /> 推剪贴板文字到手机
                  </button>
                  <button
                    className="btn btn-sm btn-secondary"
                    onClick={() => handleShareToPhonePortal("image")}
                  >
                    <ImageIcon size={14} /> 推截图/剪贴板图到手机
                  </button>
                  <button
                    className="btn btn-sm btn-primary"
                    onClick={() => handleShareToPhonePortal("file")}
                  >
                    <FileUp size={14} /> 选电脑文件供手机下载
                  </button>
                </div>
              </div>
            </div>
          </div>
        </div>
      )}

      {/* Live File Streaming Progress Bar */}
      {activeProgress && (
        <div className="glass-card transfer-progress-banner">
          <div className="prog-info">
            <span>
              {activeProgress.direction === "outgoing" ? "正在发送" : "正在接收"}：
              <strong>{activeProgress.file_name}</strong>
            </span>
            <span>
              {formatBytes(activeProgress.transferred_bytes)} /{" "}
              {formatBytes(activeProgress.total_bytes)} (
              {activeProgress.percent.toFixed(1)}%)
            </span>
          </div>
          <div className="prog-track">
            <div
              className="prog-fill"
              style={{ width: `${Math.min(100, activeProgress.percent)}%` }}
            />
          </div>
        </div>
      )}

      <div className="airsync-columns">
        {/* Left: Online Peers & Manual Connect */}
        <section className="glass-card peers-card">
          <div className="card-header-bar">
            <h3>
              <Wifi size={17} className="accent-icon" /> 附近在线客户端 ({peers.length})
            </h3>
          </div>

          <div className="peer-list">
            {peers.length === 0 ? (
              <div className="empty-peers">
                <p>正在扫描同一局域网下的妙捕客户端...</p>
                <span>
                  已安装客户端的电脑/iPhone/安卓将自动显示在此；未装 App 的手机可直接点右上角「手机扫码互联」。
                </span>
              </div>
            ) : (
              peers.map((peer) => {
                const isSelected = selectedPeerIds.includes(peer.device_id);
                const isMobile = peer.os === "android" || peer.os === "ios";
                return (
                  <div
                    key={peer.device_id}
                    className={`peer-item ${isSelected ? "selected" : ""}`}
                    onClick={() => toggleSelectPeer(peer.device_id)}
                  >
                    <div className="peer-icon">
                      {isMobile ? <Smartphone size={20} /> : <Laptop size={20} />}
                    </div>
                    <div className="peer-meta">
                      <div className="peer-title">
                        <strong>{peer.device_name}</strong>
                        {peer.pin_required && <Lock size={13} className="warn-icon" />}
                      </div>
                      <span>
                        {peer.ip}:{peer.http_port} · {peer.os.toUpperCase()}
                      </span>
                    </div>
                    <input type="checkbox" checked={isSelected} readOnly />
                  </div>
                );
              })
            )}
          </div>

          <div className="manual-connect-box">
            <input
              type="text"
              placeholder="手动连接 IP(:端口)，如 192.168.1.18:53319"
              value={manualAddr}
              onChange={(e) => setManualAddr(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && handleAddManualPeer()}
            />
            <button className="btn btn-sm btn-secondary" onClick={handleAddManualPeer}>
              <Plus size={15} /> 直连
            </button>
          </div>

          {peers.some((p) => p.pin_required) && (
            <div className="pin-override-row">
              <Lock size={14} />
              <input
                type="password"
                placeholder="输入对方设备的验证 PIN 码"
                value={peerPinInput}
                onChange={(e) => setPeerPinInput(e.target.value)}
              />
            </div>
          )}
        </section>

        {/* Right: Quick Clipboard & File Beam Actions + History */}
        <section className="glass-card beam-composer-card">
          <h3>隔空投送工作台</h3>

          {/* Quick Actions Row */}
          <div className="quick-beam-grid">
            <button
              className="beam-tile"
              disabled={sending}
              onClick={() => handleSendText(true)}
            >
              <ClipboardPaste size={22} />
              <strong>推送本机剪贴板文本</strong>
              <span>一键同步当前复制的文字</span>
            </button>

            <button
              className="beam-tile"
              disabled={sending}
              onClick={() => handleSendImage(true)}
            >
              <ImageIcon size={22} />
              <strong>推送剪贴板内存图</strong>
              <span>隔空复制粘贴截图位图</span>
            </button>

            <button
              className="beam-tile accent"
              disabled={sending}
              onClick={handleSendFiles}
            >
              <FileUp size={22} />
              <strong>极速发送任意文件</strong>
              <span>支持多选与 GB 级大文件流式直传</span>
            </button>
          </div>

          {/* Staged Image Preview if sent from Capture / Whiteboard */}
          {stagedImage && (
            <div className="staged-image-bar">
              <img src={stagedImage} alt="Staged screenshot" />
              <div className="staged-image-info">
                <strong>已就绪的截图 / 白板画面</strong>
                <span>点击右侧按钮打入目标设备剪贴板或共享至手机扫码页</span>
              </div>
              <button
                className="btn btn-sm btn-primary"
                disabled={sending}
                onClick={() => handleSendImage(false)}
              >
                <Send size={14} /> 立即投送此图
              </button>
              <button
                className="btn btn-sm btn-ghost"
                onClick={() => onSetStagedImage(null)}
              >
                移除
              </button>
            </div>
          )}

          {/* Custom Text Snippet Box */}
          <div className="text-beam-box">
            <textarea
              rows={2}
              placeholder="在此输入或粘贴要隔空发送的文字、链接、代码片段..."
              value={stagedText}
              onChange={(e) => onSetStagedText(e.target.value)}
            />
            <button
              className="btn btn-primary"
              disabled={sending || !stagedText.trim()}
              onClick={() => handleSendText(false)}
            >
              <Send size={15} /> 发送文本
            </button>
          </div>

          {/* Bidirectional Transfer Timeline */}
          <div className="transfer-history-section">
            <h4>收发与共享记录 ({history.length})</h4>
            <div className="transfer-list">
              {history.length === 0 ? (
                <p className="muted-text empty-hist">暂无收发记录</p>
              ) : (
                history.map((item) => (
                  <div key={item.id} className="transfer-row">
                    <div
                      className={`dir-badge ${
                        item.direction === "incoming" ? "incoming" : "outgoing"
                      }`}
                    >
                      {item.direction === "incoming" ? (
                        <ArrowDownLeft size={15} />
                      ) : (
                        <ArrowUpRight size={15} />
                      )}
                    </div>
                    <div className="transfer-body">
                      <div className="transfer-head">
                        <strong>
                          {item.direction === "incoming"
                            ? `来自 ${item.peer_name}`
                            : item.direction === "pc_shared"
                            ? "已共享至手机扫码页"
                            : `发往 ${item.peer_name}`}
                        </strong>
                        <span className="meta-tag">
                          {item.timestamp} · {formatBytes(item.size_bytes)}
                        </span>
                      </div>

                      {item.kind === "text" && (
                        <p className="transfer-snippet">{item.text_content}</p>
                      )}

                      {item.kind === "image" && item.image_base64 && (
                        <img
                          src={item.image_base64}
                          alt="Transferred"
                          className="transfer-img-thumb"
                        />
                      )}

                      {item.kind === "file" && (
                        <p className="transfer-filepath">
                          📄 {item.summary}
                          {item.file_path && <code>{item.file_path}</code>}
                        </p>
                      )}
                    </div>

                    <div className="transfer-actions">
                      {item.kind === "text" && item.text_content && (
                        <button
                          className="btn btn-sm btn-ghost"
                          onClick={async () => {
                            await copyTextToClipboard(item.text_content!);
                            onToast("已复制到剪贴板", "success");
                          }}
                        >
                          <ClipboardCheck size={14} /> 复制
                        </button>
                      )}
                      {item.kind === "image" && item.image_base64 && (
                        <>
                          <button
                            className="btn btn-sm btn-ghost"
                            title="写入内存剪贴板"
                            onClick={async () => {
                              await copyImageToClipboard(item.image_base64!);
                              onToast("图像已写入内存剪贴板", "success");
                            }}
                          >
                            <ClipboardCheck size={14} />
                          </button>
                          <button
                            className="btn btn-sm btn-ghost"
                            title="送入白板涂鸦"
                            onClick={() => onOpenImageInWhiteboard(item.image_base64!)}
                          >
                            <Palette size={14} />
                          </button>
                          <button
                            className="btn btn-sm btn-ghost"
                            title="OCR 提取文字"
                            onClick={() => onOpenImageInOcr(item.image_base64!)}
                          >
                            <ScanText size={14} />
                          </button>
                          <button
                            className="btn btn-sm btn-ghost"
                            title="另存为文件"
                            onClick={() => saveImageWithDialog(item.image_base64!)}
                          >
                            <Download size={14} />
                          </button>
                        </>
                      )}
                      {item.kind === "file" && item.file_path && (
                        <button
                          className="btn btn-sm btn-ghost"
                          onClick={async () => {
                            await copyTextToClipboard(item.file_path!);
                            onToast("已复制文件保存路径", "info");
                          }}
                        >
                          复制路径
                        </button>
                      )}
                    </div>
                  </div>
                ))
              )}
            </div>
          </div>
        </section>
      </div>
    </div>
  );
};
