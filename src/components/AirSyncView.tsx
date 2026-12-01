import React, { useEffect, useRef, useState } from "react";
import {
  AlertTriangle,
  ArrowDownLeft,
  ArrowUpRight,
  Camera,
  CheckCircle2,
  ClipboardCheck,
  ClipboardPaste,
  Download,
  ExternalLink,
  FileUp,
  FolderOpen,
  Globe,
  Image as ImageIcon,
  Images,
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
  RotateCcw,
  ScanText,
  Send,
  ShieldCheck,
  Smartphone,
  Wifi,
  X,
  XCircle,
} from "lucide-react";
import type {
  CloudRoomStatus,
  LangCode,
  LocalDeviceProfile,
  PeerDevice,
  PlatformInfo,
  QrPortalInfo,
  TransferProgressPayload,
  TransferRecord,
} from "../types";
import {
  cancelActiveTransfer,
  cloudGetStatus,
  cloudJoinRoom,
  cloudLeaveRoom,
  cloudSendClipboard,
  cloudSendFile,
  copyImageToClipboard,
  copyTextToClipboard,
  openFileFolder,
  openReceivedFile,
  p2pAddManualPeer,
  p2pGetQrPortal,
  p2pGetStatus,
  p2pSendClipboard,
  p2pSendFile,
  p2pShareToPortal,
  pickFilesForTransfer,
  readImageFromClipboard,
  readTextFromClipboard,
  saveImageWithDialog,
  stageBrowserFilesToTemp,
  subscribeTauriEvent,
} from "../services/tauriBridge";
import { getText } from "../i18n";

interface AirSyncViewProps {
  lang: LangCode;
  platform: PlatformInfo;
  stagedImage: string | null;
  stagedText: string;
  onSetStagedImage: (dataUrl: string | null) => void;
  onSetStagedText: (text: string) => void;
  onOpenImageInWhiteboard: (dataUrl: string) => void;
  onOpenImageInOcr: (dataUrl: string) => void;
  onToast: (msg: string, kind?: "success" | "error" | "info") => void;
}

type RetryJob =
  | { kind: "files"; filePaths: string[]; errorMsg: string }
  | { kind: "image"; imageBase64: string; errorMsg: string }
  | { kind: "text"; text: string; errorMsg: string };

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024)
    return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

function formatSpeed(bps?: number): string {
  if (!bps || bps <= 0) return "";
  if (bps < 1024 * 1024) return `${(bps / 1024).toFixed(0)} KB/s`;
  return `${(bps / (1024 * 1024)).toFixed(2)} MB/s`;
}

export const AirSyncView: React.FC<AirSyncViewProps> = ({
  lang,
  platform,
  stagedImage,
  stagedText,
  onSetStagedImage,
  onSetStagedText,
  onOpenImageInWhiteboard,
  onOpenImageInOcr,
  onToast,
}) => {
  const t = getText(lang);

  const [profile, setProfile] = useState<LocalDeviceProfile | null>(null);
  const [peers, setPeers] = useState<PeerDevice[]>([]);
  const [history, setHistory] = useState<TransferRecord[]>([]);
  const [selectedLanIds, setSelectedLanIds] = useState<string[]>([]);
  const [selectedCloudIds, setSelectedCloudIds] = useState<string[]>([]);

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

  const [showQrModal, setShowQrModal] = useState(false);
  const [qrPortal, setQrPortal] = useState<QrPortalInfo | null>(null);

  const [activeProgress, setActiveProgress] =
    useState<TransferProgressPayload | null>(null);
  const [retryJob, setRetryJob] = useState<RetryJob | null>(null);
  const [sending, setSending] = useState(false);

  // Mobile hidden file/photo/camera inputs
  const photoInputRef = useRef<HTMLInputElement | null>(null);
  const cameraInputRef = useRef<HTMLInputElement | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);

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
        const valid = prev.filter((id) =>
          pList.some((p) => p.device_id === id)
        );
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
        const valid = prev.filter((id) =>
          st.peers.some((p) => p.device_id === id)
        );
        if (valid.length === 0 && st.peers.length > 0) {
          return st.peers.map((p) => p.device_id);
        }
        return valid;
      });
    }).then((fn) => (unlistenCloud = fn));

    subscribeTauriEvent<TransferRecord>("p2p://transfer", (rec) => {
      setHistory((prev) =>
        [rec, ...prev.filter((r) => r.id !== rec.id)].slice(0, 50)
      );
      if (rec.direction === "incoming") {
        onToast(
          lang === "zh"
            ? `收到「${rec.peer_name}」：${rec.summary}`
            : `Received from ${rec.peer_name}: ${rec.summary}`,
          "success"
        );
      }
      setTimeout(() => setActiveProgress(null), 900);
    }).then((fn) => (unlistenTransfer = fn));

    subscribeTauriEvent<TransferProgressPayload>("p2p://progress", (prog) => {
      if (prog.status === "cancelled" || prog.status === "error") {
        setTimeout(() => setActiveProgress(null), 1000);
      } else if (prog.status === "completed" || prog.percent >= 100) {
        setActiveProgress(prog);
        setTimeout(() => setActiveProgress(null), 900);
      } else {
        setActiveProgress(prog);
      }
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

  const handleJoinCloudRoom = async () => {
    if (roomInput.trim().length < 4) {
      onToast(
        lang === "zh"
          ? "请输入至少 4 位配对口令（如 StrilenStyle）"
          : "Passphrase must be at least 4 characters",
        "info"
      );
      return;
    }
    setJoiningRoom(true);
    try {
      const st = await cloudJoinRoom(roomInput.trim());
      setCloudStatus(st);
      onToast(
        lang === "zh"
          ? "已接入跨网加密口令频道，另一端输入相同口令即可自动配对！"
          : "Joining AES-256 encrypted room...",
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
      onToast(
        lang === "zh" ? "已断开跨网口令连接" : "Disconnected from room",
        "info"
      );
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const handleCancelCurrentTransfer = async () => {
    if (!activeProgress) return;
    try {
      await cancelActiveTransfer(activeProgress.transfer_id);
      setActiveProgress(null);
      onToast(
        lang === "zh" ? "已取消当前文件传输" : "Transfer cancelled",
        "info"
      );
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
        onToast(
          lang === "zh" ? "文本已共享至扫码页" : "Shared text to QR web page",
          "success"
        );
      } else if (kind === "image") {
        const img = stagedImage || (await readImageFromClipboard());
        await p2pShareToPortal({ kind: "image", imageBase64: img });
        onToast(
          lang === "zh" ? "图像已共享至扫码页" : "Shared image to QR web page",
          "success"
        );
      } else {
        const files = await pickFilesForTransfer();
        if (files.length === 0) return;
        for (const fp of files) {
          await p2pShareToPortal({ kind: "file", filePath: fp });
        }
        onToast(
          lang === "zh"
            ? `已共享 ${files.length} 个文件至扫码页`
            : `Shared ${files.length} files to QR page`,
          "success"
        );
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

  const handleAddManualPeer = async () => {
    if (!manualAddr.trim()) return;
    try {
      const added = await p2pAddManualPeer(manualAddr.trim());
      setManualAddr("");
      await refreshStatus();
      setSelectedLanIds((prev) =>
        prev.includes(added.device_id) ? prev : [...prev, added.device_id]
      );
      onToast(
        lang === "zh"
          ? `已连接设备：${added.device_name}`
          : `Connected to ${added.device_name}`,
        "success"
      );
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const executeSendText = async (text: string) => {
    setSending(true);
    setRetryJob(null);
    try {
      if (!text.trim()) {
        onToast(
          lang === "zh" ? "发送内容为空" : "Text is empty",
          "info"
        );
        return;
      }

      const lanTargets = peers.filter((p) =>
        selectedLanIds.includes(p.device_id)
      );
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
          await cloudSendClipboard({
            kind: "text",
            text,
            targetId: null,
            targetLabel: lang === "zh" ? "口令房间设备" : "Room Peers",
          });
          sentCount++;
        }
      }

      if (sentCount === 0) {
        await p2pShareToPortal({ kind: "text", text });
        onToast(
          lang === "zh"
            ? "请先连接口令或局域网设备（已暂存至扫码页）"
            : "Connect a peer first (staged to QR page)",
          "info"
        );
      } else {
        onToast(
          lang === "zh"
            ? "文本已加密同步至目标设备"
            : "Text synced to target devices",
          "success"
        );
      }
    } catch (err) {
      const msg = String(err);
      setRetryJob({ kind: "text", text, errorMsg: msg });
      onToast(msg, "error");
    } finally {
      setSending(false);
    }
  };

  const handleSendText = async (useSystemClipboard = false) => {
    try {
      const text = useSystemClipboard
        ? await readTextFromClipboard()
        : stagedText;
      await executeSendText(text);
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const executeSendImage = async (img: string) => {
    setSending(true);
    setRetryJob(null);
    try {
      const lanTargets = peers.filter((p) =>
        selectedLanIds.includes(p.device_id)
      );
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
            targetLabel: lang === "zh" ? "口令房间设备" : "Room Peers",
          });
          sentCount++;
        }
      }

      if (sentCount === 0) {
        await p2pShareToPortal({ kind: "image", imageBase64: img });
        onToast(
          lang === "zh"
            ? "请先连接口令或局域网设备（已暂存至扫码页）"
            : "Connect a peer first (staged to QR page)",
          "info"
        );
      } else {
        onToast(
          lang === "zh"
            ? "图像已推送至对方系统剪贴板"
            : "Image sent to peer clipboard",
          "success"
        );
      }
    } catch (err) {
      const msg = String(err);
      setRetryJob({ kind: "image", imageBase64: img, errorMsg: msg });
      onToast(msg, "error");
    } finally {
      setSending(false);
    }
  };

  const handleSendImage = async (fromClipboard = false) => {
    try {
      const img = fromClipboard
        ? await readImageFromClipboard()
        : stagedImage;
      if (!img) {
        onToast(
          lang === "zh"
            ? "没有可发送的图像，请先截图或粘贴图片"
            : "No image in clipboard",
          "info"
        );
        return;
      }
      await executeSendImage(img);
    } catch (err) {
      onToast(String(err), "error");
    }
  };

  const executeSendFilePaths = async (files: string[]) => {
    if (files.length === 0) return;

    const lanTargets = peers.filter((p) =>
      selectedLanIds.includes(p.device_id)
    );
    const cloudTargets = cloudStatus.peers.filter((cp) =>
      selectedCloudIds.includes(cp.device_id)
    );

    setSending(true);
    setRetryJob(null);
    let currentIdx = 0;

    try {
      let sentAny = false;

      for (let i = 0; i < files.length; i++) {
        currentIdx = i;
        const filePath = files[i];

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
              targetLabel: lang === "zh" ? "口令房间设备" : "Room Peers",
            });
            sentAny = true;
          }
        }
      }

      if (!sentAny) {
        for (const fp of files) {
          await p2pShareToPortal({ kind: "file", filePath: fp });
        }
        onToast(
          lang === "zh"
            ? "尚未连接设备，文件已挂载至扫码页"
            : "No peers connected; staged to QR page",
          "info"
        );
      } else {
        onToast(
          lang === "zh"
            ? `已完成 ${files.length} 个文件的传输`
            : `Sent ${files.length} file(s) successfully`,
          "success"
        );
      }
    } catch (err) {
      const msg = String(err);
      const remaining = files.slice(currentIdx);
      setRetryJob({
        kind: "files",
        filePaths: remaining.length > 0 ? remaining : files,
        errorMsg: msg,
      });
      onToast(msg, "error");
    } finally {
      setSending(false);
      setTimeout(() => setActiveProgress(null), 900);
    }
  };

  const handleDesktopPickAndSendFiles = async () => {
    const files = await pickFilesForTransfer();
    if (files.length === 0) return;
    await executeSendFilePaths(files);
  };

  const handleMobileFilesChosen = async (
    e: React.ChangeEvent<HTMLInputElement>
  ) => {
    const fileList = e.target.files;
    if (!fileList || fileList.length === 0) return;
    try {
      setSending(true);
      const stagedPaths = await stageBrowserFilesToTemp(fileList);
      e.target.value = "";
      await executeSendFilePaths(stagedPaths);
    } catch (err) {
      e.target.value = "";
      setSending(false);
      onToast(String(err), "error");
    }
  };

  const handleRetryFailedJob = async () => {
    if (!retryJob) return;
    if (retryJob.kind === "files") {
      await executeSendFilePaths(retryJob.filePaths);
    } else if (retryJob.kind === "image") {
      await executeSendImage(retryJob.imageBase64);
    } else {
      await executeSendText(retryJob.text);
    }
  };

  const totalOnlineCount = cloudStatus.peers.length + peers.length;

  return (
    <div className="airsync-layout">
      {/* Hidden inputs for iOS / Android Photo Album (multi), Camera & Files */}
      <input
        ref={photoInputRef}
        type="file"
        accept="image/*,video/*"
        multiple
        style={{ display: "none" }}
        onChange={handleMobileFilesChosen}
      />
      <input
        ref={cameraInputRef}
        type="file"
        accept="image/*"
        capture="environment"
        style={{ display: "none" }}
        onChange={handleMobileFilesChosen}
      />
      <input
        ref={fileInputRef}
        type="file"
        multiple
        style={{ display: "none" }}
        onChange={handleMobileFilesChosen}
      />

      {/* Cross-Network Encrypted Passphrase Room Banner */}
      <section className="glass-card cloud-room-banner">
        <div className="cloud-room-left">
          <div
            className={`cloud-icon-badge ${
              cloudStatus.connected
                ? "online"
                : cloudStatus.connecting
                ? "wait"
                : ""
            }`}
          >
            {cloudStatus.connecting ? (
              <Loader2 size={20} className="spin" />
            ) : (
              <ShieldCheck size={21} />
            )}
          </div>
          <div className="cloud-room-text">
            <div className="cloud-title-row">
              <h2>{t.sync.roomTitle}</h2>
              {cloudStatus.connected ? (
                <span className="status-pill online">
                  ● {t.sync.connectedBadge} {cloudStatus.peers.length}
                </span>
              ) : cloudStatus.connecting ? (
                <span className="status-pill wait">
                  {t.sync.connectingBadge}
                </span>
              ) : (
                <span className="status-pill">{t.sync.disconnectedBadge}</span>
              )}
            </div>
            <p className="muted-text">{t.sync.roomDesc}</p>
          </div>
        </div>

        <div className="cloud-room-controls">
          <div className="passphrase-input-wrap">
            <KeyRound size={15} className="key-icon" />
            <input
              type="text"
              placeholder={t.sync.roomPlaceholder}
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
                {t.sync.switchBtn}
              </button>
              <button
                className="btn btn-sm btn-outline"
                onClick={handleLeaveCloudRoom}
              >
                <Link2Off size={14} /> {t.sync.leaveBtn}
              </button>
            </>
          ) : (
            <button
              className="btn btn-primary"
              disabled={joiningRoom}
              onClick={handleJoinCloudRoom}
            >
              <Globe size={15} /> {t.sync.joinBtn}
            </button>
          )}
        </div>
      </section>

      {/* Compact Local Device & QR Bar */}
      <section className="glass-card device-banner-card compact-bar">
        <div className="device-identity">
          <Radio size={16} className="accent-icon" />
          <span className="compact-node-info">
            {t.sync.localLabel}: <strong>{profile?.device_name || "--"}</strong>{" "}
            · {t.sync.lanIpLabel}:{" "}
            <code>
              {profile ? `${profile.local_ip}:${profile.http_port}` : "--"}
            </code>
            {profile?.auto_sync_clipboard && (
              <span className="autosync-pill">
                <CheckCircle2 size={12} /> {t.sync.autoSyncBadge}
              </span>
            )}
          </span>
        </div>

        <div className="action-btn-group">
          {!platform.is_mobile && (
            <button
              className="btn btn-sm btn-outline"
              onClick={openQrPortalModal}
            >
              <QrCodeIcon size={14} /> {t.sync.qrBtn}
            </button>
          )}
          <button className="btn btn-sm btn-outline" onClick={refreshStatus}>
            <RefreshCw size={14} /> {t.sync.refreshBtn}
          </button>
        </div>
      </section>

      {/* QR Code Modal (Desktop) */}
      {showQrModal && qrPortal && (
        <div className="modal-backdrop" onClick={() => setShowQrModal(false)}>
          <div
            className="glass-card qr-modal-card"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="card-header-bar">
              <h3>
                <Smartphone size={18} className="accent-icon" /> {t.sync.qrBtn}
              </h3>
              <button
                className="btn btn-sm btn-ghost"
                onClick={() => setShowQrModal(false)}
              >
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
                  {lang === "zh"
                    ? "同一互通 Wi-Fi 下手机相机扫码即可免安装收发；跨网段请直接使用上方「跨网加密口令互联」。"
                    : "Scan with your phone on the same Wi-Fi to transfer without an app, or use the Cross-Network Passphrase Room above across different networks."}
                </p>
                <div className="qr-url-pill">
                  <code>{qrPortal.url}</code>
                  <button
                    className="btn btn-sm btn-outline"
                    onClick={async () => {
                      await copyTextToClipboard(qrPortal.url);
                      onToast("URL copied", "info");
                    }}
                  >
                    {t.sync.copy}
                  </button>
                </div>

                <div className="action-btn-group" style={{ marginTop: 10 }}>
                  <button
                    className="btn btn-sm btn-secondary"
                    onClick={() => handleShareToPhonePortal("text")}
                  >
                    <ClipboardPaste size={14} /> Text
                  </button>
                  <button
                    className="btn btn-sm btn-secondary"
                    onClick={() => handleShareToPhonePortal("image")}
                  >
                    <ImageIcon size={14} /> Image
                  </button>
                  <button
                    className="btn btn-sm btn-primary"
                    onClick={() => handleShareToPhonePortal("file")}
                  >
                    <FileUp size={14} /> File
                  </button>
                </div>
              </div>
            </div>
          </div>
        </div>
      )}

      {/* Live File Streaming Progress Bar with Speed + Cancel */}
      {activeProgress && (
        <div className="glass-card transfer-progress-banner">
          <div className="prog-info">
            <span className="prog-filename">
              {activeProgress.direction === "outgoing"
                ? t.sync.sendingProg
                : t.sync.receivingProg}
              : <strong>{activeProgress.file_name}</strong>
            </span>
            <div className="prog-metrics">
              {formatSpeed(activeProgress.speed_bps) && (
                <span className="speed-pill">
                  {formatSpeed(activeProgress.speed_bps)}
                </span>
              )}
              <span>
                {formatBytes(activeProgress.transferred_bytes)} /{" "}
                {formatBytes(activeProgress.total_bytes)} (
                {activeProgress.percent.toFixed(1)}%)
              </span>
              {activeProgress.direction === "outgoing" && (
                <button
                  className="btn btn-sm btn-danger-outline"
                  onClick={handleCancelCurrentTransfer}
                >
                  <XCircle size={13} /> {t.sync.cancelBtn}
                </button>
              )}
            </div>
          </div>
          <div className="prog-track">
            <div
              className="prog-fill"
              style={{ width: `${Math.min(100, activeProgress.percent)}%` }}
            />
          </div>
        </div>
      )}

      {/* Retry Banner when transfer was interrupted or cancelled */}
      {retryJob && !activeProgress && (
        <div className="glass-card retry-banner">
          <div className="retry-info">
            <AlertTriangle size={16} className="warn-icon" />
            <span>
              <strong>{t.sync.failed}:</strong> {retryJob.errorMsg}
            </span>
          </div>
          <div className="action-btn-group">
            <button
              className="btn btn-sm btn-primary"
              disabled={sending}
              onClick={handleRetryFailedJob}
            >
              <RotateCcw size={14} /> {t.sync.retryBtn}
            </button>
            <button
              className="btn btn-sm btn-ghost"
              onClick={() => setRetryJob(null)}
            >
              <X size={14} />
            </button>
          </div>
        </div>
      )}

      <div className="airsync-columns">
        {/* Left: Connected Cloud + LAN Peers */}
        <section className="glass-card peers-card">
          <div className="card-header-bar">
            <h3>
              <Wifi size={17} className="accent-icon" /> {t.sync.peersTitle} (
              {totalOnlineCount})
            </h3>
          </div>

          <div className="peer-list">
            {totalOnlineCount === 0 ? (
              <div className="empty-peers">
                <p>{t.sync.noPeersTitle}</p>
                <span>{t.sync.noPeersHint}</span>
              </div>
            ) : (
              <>
                {cloudStatus.peers.map((cp) => {
                  const isSelected = selectedCloudIds.includes(cp.device_id);
                  const isMobile = cp.os === "android" || cp.os === "ios";
                  return (
                    <div
                      key={`cloud-${cp.device_id}`}
                      className={`peer-item cloud-peer ${
                        isSelected ? "selected" : ""
                      }`}
                      onClick={() => toggleCloudPeer(cp.device_id)}
                    >
                      <div className="peer-icon cloud">
                        {isMobile ? (
                          <Smartphone size={19} />
                        ) : (
                          <Laptop size={19} />
                        )}
                      </div>
                      <div className="peer-meta">
                        <div className="peer-title">
                          <strong>{cp.device_name}</strong>
                          <span className="net-tag cloud">
                            {t.sync.cloudTag}
                          </span>
                        </div>
                        <span>AES-256 · {cp.os.toUpperCase()}</span>
                      </div>
                      <input type="checkbox" checked={isSelected} readOnly />
                    </div>
                  );
                })}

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
                        {isMobile ? (
                          <Smartphone size={19} />
                        ) : (
                          <Laptop size={19} />
                        )}
                      </div>
                      <div className="peer-meta">
                        <div className="peer-title">
                          <strong>{peer.device_name}</strong>
                          <span className="net-tag lan">{t.sync.lanTag}</span>
                          {peer.pin_required && (
                            <Lock size={12} className="warn-icon" />
                          )}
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
              placeholder={t.sync.manualPlaceholder}
              value={manualAddr}
              onChange={(e) => setManualAddr(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && handleAddManualPeer()}
            />
            <button
              className="btn btn-sm btn-secondary"
              onClick={handleAddManualPeer}
            >
              <Plus size={14} /> {t.sync.connectBtn}
            </button>
          </div>

          {peers.some((p) => p.pin_required) && (
            <div className="pin-override-row">
              <Lock size={14} />
              <input
                type="password"
                placeholder="LAN PIN"
                value={peerPinInput}
                onChange={(e) => setPeerPinInput(e.target.value)}
              />
            </div>
          )}
        </section>

        {/* Right: Workbench & Transfer History */}
        <section className="glass-card beam-composer-card">
          <div className="card-header-bar" style={{ marginBottom: 4 }}>
            <h3>{t.sync.workbenchTitle}</h3>
          </div>

          {/* Quick Actions Row */}
          <div className="quick-beam-grid">
            <button
              className="beam-tile"
              disabled={sending}
              onClick={() => handleSendText(true)}
            >
              <ClipboardPaste size={20} />
              <strong>{t.sync.pushTextTitle}</strong>
              <span>{t.sync.pushTextSub}</span>
            </button>

            <button
              className="beam-tile"
              disabled={sending}
              onClick={() => handleSendImage(true)}
            >
              <ImageIcon size={20} />
              <strong>{t.sync.pushImgTitle}</strong>
              <span>{t.sync.pushImgSub}</span>
            </button>

            {!platform.is_mobile ? (
              <button
                className="beam-tile accent"
                disabled={sending}
                onClick={handleDesktopPickAndSendFiles}
              >
                <FileUp size={20} />
                <strong>{t.sync.sendFileTitle}</strong>
                <span>{t.sync.sendFileSub}</span>
              </button>
            ) : (
              <div className="beam-tile accent mobile-media-tile">
                <div className="mobile-media-head">
                  <Images size={19} />
                  <strong>{t.sync.sendFileTitle}</strong>
                </div>
                <div className="mobile-media-btns">
                  <button
                    className="btn btn-sm btn-primary"
                    disabled={sending}
                    onClick={() => photoInputRef.current?.click()}
                  >
                    <Images size={14} /> {t.sync.albumMulti}
                  </button>
                  <button
                    className="btn btn-sm btn-secondary"
                    disabled={sending}
                    onClick={() => cameraInputRef.current?.click()}
                  >
                    <Camera size={14} /> {t.sync.cameraShot}
                  </button>
                  <button
                    className="btn btn-sm btn-outline"
                    disabled={sending}
                    onClick={() => fileInputRef.current?.click()}
                  >
                    <FileUp size={14} /> {t.sync.browseFile}
                  </button>
                </div>
              </div>
            )}
          </div>

          {/* Staged Image Bar */}
          {stagedImage && (
            <div className="staged-image-bar">
              <img src={stagedImage} alt="Staged screenshot" />
              <div className="staged-image-info">
                <strong>{t.sync.stagedTitle}</strong>
                <span>{t.sync.stagedSub}</span>
              </div>
              <div className="staged-image-actions">
                <button
                  className="btn btn-sm btn-primary"
                  disabled={sending}
                  onClick={() => handleSendImage(false)}
                >
                  <Send size={14} /> {t.sync.sendNow}
                </button>
                <button
                  className="btn btn-sm btn-ghost"
                  onClick={() => onSetStagedImage(null)}
                >
                  {t.sync.remove}
                </button>
              </div>
            </div>
          )}

          {/* Multi-line Text Composer */}
          <div className="text-beam-box">
            <textarea
              rows={2}
              placeholder={t.sync.textPlaceholder}
              value={stagedText}
              onChange={(e) => onSetStagedText(e.target.value)}
            />
            <button
              className="btn btn-primary"
              disabled={sending || !stagedText.trim()}
              onClick={() => handleSendText(false)}
            >
              <Send size={15} /> {t.sync.sendTextBtn}
            </button>
          </div>

          {/* Transfer History */}
          <div className="transfer-history-section">
            <h4>
              {t.sync.historyTitle} ({history.length})
            </h4>
            <div className="transfer-list">
              {history.length === 0 ? (
                <p className="muted-text empty-hist">{t.sync.emptyHistory}</p>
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
                            ? `${t.sync.from} ${item.peer_name}`
                            : item.direction === "pc_shared"
                            ? t.sync.sharedQr
                            : `${t.sync.to} ${item.peer_name}`}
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
                            onToast(
                              lang === "zh"
                                ? "已复制到剪贴板"
                                : "Copied to clipboard",
                              "success"
                            );
                          }}
                        >
                          <ClipboardCheck size={14} /> {t.sync.copy}
                        </button>
                      )}

                      {item.kind === "image" && item.image_base64 && (
                        <>
                          <button
                            className="btn btn-sm btn-ghost"
                            title={t.sync.copy}
                            onClick={async () => {
                              await copyImageToClipboard(item.image_base64!);
                              onToast(
                                lang === "zh"
                                  ? "图像已写入剪贴板"
                                  : "Image copied",
                                "success"
                              );
                            }}
                          >
                            <ClipboardCheck size={14} />
                          </button>
                          <button
                            className="btn btn-sm btn-ghost"
                            title={t.capture.toBoard}
                            onClick={() =>
                              onOpenImageInWhiteboard(item.image_base64!)
                            }
                          >
                            <Palette size={14} />
                          </button>
                          <button
                            className="btn btn-sm btn-ghost"
                            title={t.capture.toOcr}
                            onClick={() => onOpenImageInOcr(item.image_base64!)}
                          >
                            <ScanText size={14} />
                          </button>
                          <button
                            className="btn btn-sm btn-ghost"
                            title={t.capture.saveFile}
                            onClick={() =>
                              saveImageWithDialog(item.image_base64!)
                            }
                          >
                            <Download size={14} />
                          </button>
                        </>
                      )}

                      {item.kind === "file" &&
                        item.file_path &&
                        !platform.is_mobile && (
                          <>
                            <button
                              className="btn btn-sm btn-outline"
                              onClick={() =>
                                openReceivedFile(item.file_path!).catch((e) =>
                                  onToast(String(e), "error")
                                )
                              }
                            >
                              <ExternalLink size={13} /> {t.sync.openFile}
                            </button>
                            <button
                              className="btn btn-sm btn-ghost"
                              onClick={() =>
                                openFileFolder(item.file_path!).catch((e) =>
                                  onToast(String(e), "error")
                                )
                              }
                            >
                              <FolderOpen size={14} /> {t.sync.openFolder}
                            </button>
                          </>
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
