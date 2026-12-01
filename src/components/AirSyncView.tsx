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
  Globe,
  Image as ImageIcon,
  KeyRound,
  Laptop,
  Link2Off,
  Loader2,
  Lock,
  Palette,
  Plus,
  QrCode as QrCodeIcon,
  Radio,
  RefreshCw,
  ScanText,
  Send,
  Settings,
  ShieldCheck,
  Smartphone,
  Wifi,
  X,
} from "lucide-react";
import type {
  CloudRoomStatus,
  LocalDeviceProfile,
  PeerDevice,
  QrPortalInfo,
  TransferProgressPayload,
  TransferRecord,
} from "../types";
import {
  cloudGetStatus,
  cloudJoinRoom,
  cloudLeaveRoom,
  cloudSendClipboard,
  cloudSendFile,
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
  const [selectedLanIds, setSelectedLanIds] = useState<string[]>([]);
  const [selectedCloudIds, setSelectedCloudIds] = useState<string[]>([]);

  // Cross-network encrypted room state
  const [cloudStatus, setCloudStatus] = useState<CloudRoomStatus>({
    connected: false,
    connecting: false,
    room_masked: "",
    relay_endpoint: "mqtts://broker.emqx.io:8883",
    error: null,
    peers: [],
  });
  const [roomInput, setRoomInput] = useState("");
  const [joiningRoom, setJoiningRoom] = useState(false);

  const [peerPinInput, setPeerPinInput] = useState("");
  const [manualAddr, setManualAddr] = useState("");
  const [showSettings, setShowSettings] = useState(false);

  // QR Portal modal state
  const [showQrModal, setShowQrModal] = useState(false);
  const [qrPortal, setQrPortal] = useState<QrPortalInfo | null>(null);

  // Editable node settings form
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
      const [{ profile: prof, peers: pList, history: hist }, cStat] =
        await Promise.all([p2pGetStatus(), cloudGetStatus()]);
      setProfile(prof);
      setPeers(pList);
      setHistory(hist);
      setCloudStatus(cStat);
      if (cStat.room_masked && !roomInput) {
        setRoomInput(cStat.room_masked);
      }

      setSelectedLanIds((prev) => {
        const valid = prev.filter((id) => pList.some((p) => p.device_id === id));
        if (valid.length === 0 && pList.length > 0 && cStat.peers.length === 0) {
          return [pList[0].device_id];
        }
        return valid;
      });

      setSelectedCloudIds((prev) => {
        const valid = prev.filter((id) =>
          cStat.peers.some((cp) => cp.device_id === id)
        );
        if (valid.length === 0 && cStat.peers.length > 0) {
          return cStat.peers.map((cp) => cp.device_id);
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
    let unlistenCloud: (() => void) | null = null;
    let unlistenTransfer: (() => void) | null = null;
    let unlistenProgress: (() => void) | null = null;

    subscribeTauriEvent<PeerDevice[]>("p2p://peers-updated", (list) => {
      setPeers(list);
    }).then((fn) => (unlistenPeers = fn));

    subscribeTauriEvent<CloudRoomStatus>("cloud://status", (st) => {
      setCloudStatus(st);
      setSelectedCloudIds((prev) => {
        const valid = prev.filter((id) => st.peers.some((p) => p.device_id === id));
        if (valid.length === 0 && st.peers.length > 0) {
          return st.peers.map((p) => p.device_id);
        }
        return valid;
      });
    }).then((fn) => (unlistenCloud = fn));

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
      unlistenCloud?.();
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

  const handleJoinCloudRoom = async () => {
    if (roomInput.trim().length < 4) {
      onToast("请输入至少 4 位自定义加密配对口令（如 desk-8866）", "info");
      return;
    }
    setJoiningRoom(true);
    try {
      const st = await cloudJoinRoom(roomInput.trim());
      setCloudStatus(st);
      onToast(
        "正在接入 AES-256 跨网加密口令房间，另一台设备输入相同口令即可自动配对！",
        "success"
      );
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      setJoiningRoom(false);
    }
  };

  const handleLeaveCloudRoom = async () => {
    try {
      const st = await cloudLeaveRoom();
      setCloudStatus(st);
      setSelectedCloudIds([]);
      onToast("已退出跨网加密口令房间", "info");
    } catch (err) {
      onToast(String(err), "error");
    }
  };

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

  const toggleLanPeer = (id: string) => {
    setSelectedLanIds((prev) =>
      prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id]
    );
  };

  const toggleCloudPeer = (id: string) => {
    setSelectedCloudIds((prev) =>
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
      onToast("已保存本机节点设置", "success");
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
      setSelectedLanIds((prev) =>
        prev.includes(added.device_id) ? prev : [...prev, added.device_id]
      );
      onToast(`成功连接局域网设备：${added.device_name}`, "success");
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleSendText = async (useSystemClipboard = false) => {
    setSending(true);
    try {
      const text = useSystemClipboard ? await readTextFromClipboard() : stagedText;
      if (!text.trim()) {
        onToast("待发送的文本内容为空", "info");
        return;
      }

      const lanTargets = peers.filter((p) => selectedLanIds.includes(p.device_id));
      const cloudTargets = cloudStatus.peers.filter((cp) =>
        selectedCloudIds.includes(cp.device_id)
      );

      let sentCount = 0;

      for (const peer of lanTargets) {
        await p2pSendClipboard({
          ip: peer.ip,
          port: peer.http_port,
          peerName: peer.device_name,
          kind: "text",
          text,
          pinCode: peerPinInput || undefined,
        });
        sentCount++;
      }

      if (cloudStatus.connected) {
        if (cloudTargets.length > 0) {
          for (const cp of cloudTargets) {
            await cloudSendClipboard({
              kind: "text",
              text,
              targetId: cp.device_id,
              targetLabel: cp.device_name,
            });
            sentCount++;
          }
        } else if (lanTargets.length === 0) {
          // Broadcast to room if connected even if peer list hasn't refreshed yet
          await cloudSendClipboard({
            kind: "text",
            text,
            targetId: null,
            targetLabel: "口令房间全部设备",
          });
          sentCount++;
        }
      }

      if (sentCount === 0) {
        await p2pShareToPortal({ kind: "text", text });
        onToast("请先加入「跨网加密口令房间」或连接局域网设备（已暂存至扫码页）", "info");
      } else {
        onToast(`已将文本加密同步至目标设备`, "success");
      }
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      setSending(false);
    }
  };

  const handleSendImage = async (fromClipboard = false) => {
    setSending(true);
    try {
      const img = fromClipboard ? await readImageFromClipboard() : stagedImage;
      if (!img) {
        onToast("没有可发送的内存图像，请先截图或粘贴图片", "info");
        return;
      }

      const lanTargets = peers.filter((p) => selectedLanIds.includes(p.device_id));
      const cloudTargets = cloudStatus.peers.filter((cp) =>
        selectedCloudIds.includes(cp.device_id)
      );

      let sentCount = 0;

      for (const peer of lanTargets) {
        await p2pSendClipboard({
          ip: peer.ip,
          port: peer.http_port,
          peerName: peer.device_name,
          kind: "image",
          imageBase64: img,
          pinCode: peerPinInput || undefined,
        });
        sentCount++;
      }

      if (cloudStatus.connected) {
        if (cloudTargets.length > 0) {
          for (const cp of cloudTargets) {
            await cloudSendClipboard({
              kind: "image",
              imageBase64: img,
              targetId: cp.device_id,
              targetLabel: cp.device_name,
            });
            sentCount++;
          }
        } else if (lanTargets.length === 0) {
          await cloudSendClipboard({
            kind: "image",
            imageBase64: img,
            targetId: null,
            targetLabel: "口令房间全部设备",
          });
          sentCount++;
        }
      }

      if (sentCount === 0) {
        await p2pShareToPortal({ kind: "image", imageBase64: img });
        onToast("请先加入「跨网加密口令房间」或连接局域网设备（已暂存至扫码页）", "info");
      } else {
        onToast("已将图像加密推送至目标设备的剪贴板", "success");
      }
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      setSending(false);
      setTimeout(() => setActiveProgress(null), 1200);
    }
  };

  const handleSendFiles = async () => {
    const files = await pickFilesForTransfer();
    if (files.length === 0) return;

    const lanTargets = peers.filter((p) => selectedLanIds.includes(p.device_id));
    const cloudTargets = cloudStatus.peers.filter((cp) =>
      selectedCloudIds.includes(cp.device_id)
    );

    setSending(true);
    try {
      let sentAny = false;

      for (const filePath of files) {
        for (const peer of lanTargets) {
          await p2pSendFile({
            ip: peer.ip,
            port: peer.http_port,
            peerName: peer.device_name,
            filePath,
            pinCode: peerPinInput || undefined,
          });
          sentAny = true;
        }

        if (cloudStatus.connected) {
          if (cloudTargets.length > 0) {
            for (const cp of cloudTargets) {
              await cloudSendFile({
                filePath,
                targetId: cp.device_id,
                targetLabel: cp.device_name,
              });
              sentAny = true;
            }
          } else if (lanTargets.length === 0) {
            await cloudSendFile({
              filePath,
              targetId: null,
              targetLabel: "口令房间全部设备",
            });
            sentAny = true;
          }
        }
      }

      if (!sentAny) {
        for (const fp of files) {
          await p2pShareToPortal({ kind: "file", filePath: fp });
        }
        onToast("尚未连接设备，文件已挂载到「手机扫码互联页」", "info");
      } else {
        onToast(`已完成 ${files.length} 个文件的加密传输`, "success");
      }
    } catch (err) {
      onToast(String(err), "error");
    } finally {
      setSending(false);
      setTimeout(() => setActiveProgress(null), 1500);
    }
  };

  const totalOnlineCount = cloudStatus.peers.length + peers.length;

  return (
    <div className="airsync-layout">
      {/* NEW v0.2.0 Hero Card: Cross-Network Encrypted Passphrase Room */}
      <section className="glass-card cloud-room-banner">
        <div className="cloud-room-left">
          <div
            className={`cloud-icon-badge ${
              cloudStatus.connected ? "online" : cloudStatus.connecting ? "wait" : ""
            }`}
          >
            {cloudStatus.connecting ? (
              <Loader2 size={21} className="spin" />
            ) : (
              <ShieldCheck size={22} />
            )}
          </div>
          <div>
            <div className="cloud-title-row">
              <h2>跨网加密口令互联</h2>
              {cloudStatus.connected ? (
                <span className="status-pill online">
                  🟢 已加密连通 · 在线伙伴 {cloudStatus.peers.length} 台
                </span>
              ) : cloudStatus.connecting ? (
                <span className="status-pill wait">正在连接加密节点...</span>
              ) : (
                <span className="status-pill">未开启</span>
              )}
            </div>
            <p className="muted-text">
              电脑插公司网线、iPhone 连隔离 Wi-Fi 或 5G 流量均可秒通！两端输入相同的自定义口令即自动建立{" "}
              <strong>AES-256-GCM 端到端加密</strong>专属频道。
            </p>
          </div>
        </div>

        <div className="cloud-room-controls">
          <div className="passphrase-input-wrap">
            <KeyRound size={15} className="key-icon" />
            <input
              type="text"
              placeholder="输入配对口令 (如 strilen-8866)"
              value={roomInput}
              onChange={(e) => setRoomInput(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && handleJoinCloudRoom()}
            />
          </div>

          {cloudStatus.connected || cloudStatus.connecting ? (
            <>
              <button
                className="btn btn-sm btn-secondary"
                disabled={joiningRoom}
                onClick={handleJoinCloudRoom}
              >
                切换口令
              </button>
              <button className="btn btn-sm btn-outline" onClick={handleLeaveCloudRoom}>
                <Link2Off size={14} /> 断开
              </button>
            </>
          ) : (
            <button
              className="btn btn-primary"
              disabled={joiningRoom}
              onClick={handleJoinCloudRoom}
            >
              <Globe size={15} /> 连接口令房间
            </button>
          )}
        </div>
      </section>

      {/* Local LAN Status & Extra Tools Bar */}
      <section className="glass-card device-banner-card compact-bar">
        <div className="device-identity">
          <Radio size={17} className="accent-icon" />
          <span className="compact-node-info">
            本机：<strong>{profile?.device_name || "--"}</strong> · 物理局域网地址：
            <code>{profile ? `${profile.local_ip}:${profile.http_port}` : "--"}</code>
            {profile?.pin_code && (
              <span className="pin-badge">
                <Lock size={11} /> PIN 保护
              </span>
            )}
          </span>
        </div>

        <div className="action-btn-group">
          <button className="btn btn-sm btn-outline" onClick={openQrPortalModal}>
            <QrCodeIcon size={14} /> 同Wi-Fi扫码免装页
          </button>
          <button className="btn btn-sm btn-outline" onClick={refreshStatus}>
            <RefreshCw size={14} /> 刷新
          </button>
          <button
            className={`btn btn-sm ${showSettings ? "btn-primary" : "btn-ghost"}`}
            onClick={() => setShowSettings((s) => !s)}
          >
            <Settings size={14} /> 节点高级参数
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
                <span>局域网 PIN 验证 (仅对同网段直连生效，跨网由口令加密保护)</span>
                <input
                  type="text"
                  placeholder="留空免密"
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
                <span>收到隔空文本/图像时自动写入本机内存剪贴板</span>
              </label>

              <label className="checkbox-pill">
                <input
                  type="checkbox"
                  checked={editAutoSync}
                  onChange={(e) => setEditAutoSync(e.target.checked)}
                />
                <span>后台自动同步复制文本至局域网设备</span>
              </label>

              <button className="btn btn-sm btn-primary" onClick={handleSaveSettings}>
                <CheckCircle2 size={14} /> 保存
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
                <Smartphone size={18} className="accent-icon" /> 同 Wi-Fi 手机扫码免装互联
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
                  注：扫码网页端需手机与电脑处于<strong>互通的同一局域网</strong>；若你在公司使用隔离网线+隔离Wi-Fi，请直接使用上方<strong>「跨网加密口令互联」</strong>。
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
                    <ClipboardPaste size={14} /> 推剪贴板文字
                  </button>
                  <button
                    className="btn btn-sm btn-secondary"
                    onClick={() => handleShareToPhonePortal("image")}
                  >
                    <ImageIcon size={14} /> 推截图到手机页
                  </button>
                  <button
                    className="btn btn-sm btn-primary"
                    onClick={() => handleShareToPhonePortal("file")}
                  >
                    <FileUp size={14} /> 选电脑文件供下载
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
        {/* Left: Unified Cloud Room Peers + LAN Peers */}
        <section className="glass-card peers-card">
          <div className="card-header-bar">
            <h3>
              <Wifi size={17} className="accent-icon" /> 已发现目标设备 ({totalOnlineCount})
            </h3>
          </div>

          <div className="peer-list">
            {totalOnlineCount === 0 ? (
              <div className="empty-peers">
                <p>暂无已配对在线设备</p>
                <span>
                  👉 <strong>跨网隔离环境</strong>：请在顶部与你的 iPhone 输入相同配对口令并点击「连接口令房间」，1 秒即自动出现！
                </span>
              </div>
            ) : (
              <>
                {/* 1. Cross-network Encrypted Peers */}
                {cloudStatus.peers.map((cp) => {
                  const isSelected = selectedCloudIds.includes(cp.device_id);
                  const isMobile = cp.os === "android" || cp.os === "ios";
                  return (
                    <div
                      key={`cloud-${cp.device_id}`}
                      className={`peer-item cloud-peer ${isSelected ? "selected" : ""}`}
                      onClick={() => toggleCloudPeer(cp.device_id)}
                    >
                      <div className="peer-icon cloud">
                        {isMobile ? <Smartphone size={20} /> : <Laptop size={20} />}
                      </div>
                      <div className="peer-meta">
                        <div className="peer-title">
                          <strong>{cp.device_name}</strong>
                          <span className="net-tag cloud">🌐 跨网加密</span>
                        </div>
                        <span>AES-256 口令直通 · {cp.os.toUpperCase()}</span>
                      </div>
                      <input type="checkbox" checked={isSelected} readOnly />
                    </div>
                  );
                })}

                {/* 2. Local LAN Peers */}
                {peers.map((peer) => {
                  const isSelected = selectedLanIds.includes(peer.device_id);
                  const isMobile = peer.os === "android" || peer.os === "ios";
                  return (
                    <div
                      key={`lan-${peer.device_id}`}
                      className={`peer-item ${isSelected ? "selected" : ""}`}
                      onClick={() => toggleLanPeer(peer.device_id)}
                    >
                      <div className="peer-icon">
                        {isMobile ? <Smartphone size={20} /> : <Laptop size={20} />}
                      </div>
                      <div className="peer-meta">
                        <div className="peer-title">
                          <strong>{peer.device_name}</strong>
                          <span className="net-tag lan">📶 局域网</span>
                          {peer.pin_required && <Lock size={13} className="warn-icon" />}
                        </div>
                        <span>
                          {peer.ip}:{peer.http_port} · {peer.os.toUpperCase()}
                        </span>
                      </div>
                      <input type="checkbox" checked={isSelected} readOnly />
                    </div>
                  );
                })}
              </>
            )}
          </div>

          <div className="manual-connect-box">
            <input
              type="text"
              placeholder="同网段手动直连 IP(:端口)"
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
                placeholder="输入局域网设备验证 PIN 码"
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
              <span>一键加密同步当前复制的文字</span>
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
              <strong>发送照片 / 文档 / 文件</strong>
              <span>支持跨网口令加密传文件与同网满速直传</span>
            </button>
          </div>

          {/* Staged Image Preview if sent from Capture / Whiteboard */}
          {stagedImage && (
            <div className="staged-image-bar">
              <img src={stagedImage} alt="Staged screenshot" />
              <div className="staged-image-info">
                <strong>已就绪的截图 / 白板画面</strong>
                <span>点击右侧按钮立即加密推送至目标设备内存剪贴板</span>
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
              placeholder="在此输入或粘贴要跨网/隔空发送的文字、链接、代码片段..."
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
