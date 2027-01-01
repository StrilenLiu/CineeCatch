import React, { useEffect } from "react";
import { createPortal } from "react-dom";
import { BookOpen, X } from "lucide-react";
import type { LangCode } from "../types";
import { IS_CINEEDROP } from "../services/tauriBridge";

interface UserGuideModalProps {
  open: boolean;
  lang: LangCode;
  onClose: () => void;
}

export const UserGuideModal: React.FC<UserGuideModalProps> = ({
  open,
  lang,
  onClose,
}) => {
  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" || e.key === "Enter") {
        e.preventDefault();
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [open, onClose]);

  if (!open) return null;

  return createPortal(
    <div className="modal-backdrop" onClick={onClose}>
      <div
        className="glass-card doc-modal-card"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="card-header-bar settings-modal-header">
          <h3>
            <BookOpen size={18} className="accent-icon" />{" "}
            {lang === "zh" ? "使用说明" : "User Guide"}
          </h3>
          <button className="btn btn-sm btn-ghost" onClick={onClose}>
            <X size={17} />
          </button>
        </div>

        <div className="doc-modal-body">
          {lang === "zh" ? (
            <>
              <section className="doc-block">
                <h4>1. 软件简介</h4>
                <p>
                  <strong>{IS_CINEEDROP ? "CineeDrop 妙传" : "CineeCatch 妙捕"}</strong>{" "}
                  是一款极简、高性能的跨平台效率工具，集成了
                  <strong>
                    屏幕框选截图、点阵/多背景白板涂鸦、离线/AI 混合图转文字
                    (OCR)、跨设备实时共享剪贴板与无损文件快传
                  </strong>
                  四大核心能力，全面覆盖 Windows、macOS（原生支持 Apple Silicon
                  与旧款 macOS 10.15+ Intel 芯片）、Linux、iOS 与 Android。
                </p>
              </section>

              <section className="doc-block">
                <h4>2. 跨网口令互联与多类型实时共享剪贴板</h4>
                <ul>
                  <li>
                    <strong>无视网段与跨网穿透</strong>：无论台式机插公司隔离网线、笔记本或手机连隔离
                    Wi-Fi 还是户外 5G 移动网络，只需在多台设备上输入相同的自定义口令（至少 4
                    位，如 <code>StrilenStyle</code>）并点击「连接口令」，即自动建立{" "}
                    <strong>AES-256-GCM 端到端加密专属通道</strong>；同网段亦支持局域网自动发现与扫码免装页。
                  </li>
                  <li>
                    <strong>全类型实时自动共享（复制即粘）</strong>：建立连接后，在任意一台设备上按{" "}
                    <code>Ctrl + C</code> 复制<strong>纯文本、带格式的富文本
                    (HTML)、截图/内存图像、或资源管理器中的文件</strong>，均会自动识别并在「隔空投送台
                    → 实时共享剪贴板」专属区展示，同时静默同步写入其他已连设备的系统剪贴板——
                    <strong>无需手动点发送，在另一台设备上直接按 Ctrl + V 即可粘贴！</strong>
                  </li>
                  <li>
                    <strong>静默共享 vs. 按钮强推</strong>：自动共享的剪贴板仅更新顶部「实时共享剪贴板」面板，不打扰下方收发记录；点击「推送剪贴板内容」按钮则会再次强制推送并正式写入「收发记录」（支持右键或长按单条/全部清除）。
                  </li>
                  <li>
                    <strong>桌面端「文件选择浏览器」双模式自由切换（软件设置可选）</strong>：在「软件设置 → 隔空互联与实时共享剪贴板 → 文件选择浏览器」中可自由选择<strong>「内置统一浏览器」</strong>或<strong>「系统原生浏览器」</strong>：
                    <br />① <strong>内置统一浏览器（Windows / Linux 默认）</strong>：自研跨平台浏览器，突破系统弹窗限制，可在同一个窗口内同时单选或多选文件与文件夹；
                    <br />② <strong>系统原生浏览器（macOS 默认）</strong>：调用系统自带文件管理器；macOS 原生即支持在同一窗口内混选文件与文件夹；受 Windows / Linux 系统文件对话框底层机制限制无法同窗混选，切为此模式后点击「选择文件 文件夹」按钮会弹出<strong>「选择文件 / 选择文件夹」两项快捷菜单</strong>，分别直接呼出系统原生弹窗（拖拽文件或文件夹到按钮依然随时可用）。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>2.5 跨网四级智能传输引擎（「毫秒探针 + 实时热切换 + 精准归因提示」架构）</h4>
                <ul>
                  <li>
                    <strong>第 1 级 · 同局域网满速直连（不设大小限制）</strong>：两台设备在同一局域网内时，优先采用全链路低内存磁盘流式直传（正向推送 / 反向局域网拉取，30–100 MB/s），<strong>文件内容不经过任何公网服务器，且不限制单文件大小</strong>（支持多 GB 大文件，iPhone 也不会爆内存）；仅当接收端保存目录位于 <strong>FAT32（及 FAT16 / FAT12）</strong> 等老旧分区时，自动检测并拦截大于 <strong>4GB</strong> 的文件并提示更换至 NTFS / exFAT / APFS / ext4 分区。
                  </li>
                  <li>
                    <strong>第 2 级 · 10 节点国内外 STUN 池 + UDP 打洞点对点直连（0 字节经第三方）</strong>：跨 Wi-Fi/有线子网或跨公网时，先通过内置 <strong>10 个国内外低延迟 RFC 5389 STUN 节点</strong>（国内：芒果TV、小米、Bilibili、斗鱼；国际：Cloudflare、FreeSWITCH、Twilio、Google ×2、Internetcalls；若 10 个全不通则自动在线拉取全球实时存活 STUN 平替清单）照出双方公网映射地址，再由加密信令交换名片并发起<strong>双向 ACK 同步 UDP 打洞</strong>。<strong>注意：STUN 仅像“一面镜子”收发几十字节，打洞成功后整个文件的 AES-256-GCM 密文点对点直传，0 字节经过任何第三方平台！</strong>
                  </li>
                  <li>
                    <strong>第 3 级 · 自有云兜底（R2 / 阿里云 OSS / AWS S3 / B2）或全球 7 平台加密中转池（「毫秒探针 + 实时热切换」）</strong>：当路由器/公司防火墙/手机 5G/VPN 形成<strong>对称型 NAT</strong> 或屏蔽 UDP 导致物理上无法打洞时，文件会自动无缝切入加密中转：
                    <br />① <strong>自有云对象存储（推荐大文件用户）</strong>：在「软件设置 → 跨网兜底存储账号」填入自己的 <strong>Cloudflare R2（免费 10GB + 0 出口费）/ 阿里云 OSS / AWS S3 / Backblaze B2 / 自定义 S3</strong>（仅发送方填写，接收方免配置，密文分片送达即自动删除，突破 2GB 限制）。
                    <br />② <strong>全球 7 平台免费加密中转池（免配置即用）</strong>：覆盖欧、美、亚太与国内友好 CDN（<code>envs.sh</code>、<code>tmpfile.link</code>、<code>paste.c-net.org</code>、<code>transfer.whalebone.io</code>、<code>ntfy.sh</code>、<code>tmpfiles.org</code>、<code>litterbox.catbox.moe</code>）。传输前<strong>发送方与接收方同步执行毫秒级并发探针</strong>，自动求交集 <code>发送方可达 ∩ 接收方可达</code> 并按双端总延迟排序，避开地域封锁与不对称 VPN 死路；传输中若某平台出现限流（429）、超时或波动，<strong>单分片立即无感热切换至下一个健康节点</strong>，无需从头重传！
                  </li>
                  <li>
                    <strong>第 4 级 · 内置 AES-256 加密信令应急通道（50MB 以内保底）</strong>：极端隔离网络下若上述公共中转均无双方交集，50MB 以内自动切入升级后的顺序背压 + 乱序分片缓冲加密信令通道（支持 EMQX TLS / WSS、Mosquitto TLS、HiveMQ WSS），确保必达。
                  </li>
                  <li>
                    <strong>「精准归因提示」与实时进度播报</strong>：传输进度条实时显示当前生效通道徽章（局域网直连 / UDP 打洞 / 加密中转节点 / 自有云 / 应急通道）与阶段播报（正在探测、正在打洞、热切换原因等），绝不让人误以为死机；遇异常时明确区分<strong>「本机网络/VPN 异常」「对方设备网络异常」「地域/VPN 节点错位」</strong>或<strong>「平台波动」</strong>，并在发生瞬时中断时自动重试重连；多文件批次结束时自动执行<strong>数量、名称与大小全量清单校验</strong>，漏传自动补发；亦可在「软件设置 → 网络穿透与全球中转节点实测探针」随时一键查看 NAT 类型、VPN 网卡提示及全部 10 个 STUN + 7 个中转节点实时毫秒延迟。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>2.6 端到端加密与安全防护机制</h4>
                <ul>
                  <li>
                    <strong>首次陌生设备默认「未勾选」（白名单信任制）</strong>：即使在公共网络中遇到同口令陌生新设备，首次上线默认处于<strong>未信任（未勾选）</strong>状态，<strong>接收端内核直接拒收其任何文件与剪贴板推送</strong>；必须由您在设备列表中手动点击勾选一次表示同意后，双方才会开启互传（已信任过的常用设备将永久记住，无需重复操作）。建议设置 8 位以上字母+数字强口令或保留系统默认随机口令。
                  </li>
                  <li>
                    <strong>局域网直连口令鉴权（防公共 Wi-Fi 未授权推送）</strong>：同局域网 HTTP 高速直传（端口 <code>53319</code>）自动附带基于配对口令派生的 <code>X-Cinee-Auth</code> 校验令牌；公共 Wi-Fi 下未持有相同口令的陌生设备无法直接向您推送文件或篡改剪贴板。
                  </li>
                  <li>
                    <strong>全链路 AES-256-GCM 端到端加密 &amp;「仅限局域网直连」开关</strong>：跨网密钥经 10 万次 PBKDF2-HMAC-SHA256 派生，且每次传输使用独立 256 位随机临时文件密钥，任何中转节点均无法解密明文或文件名；涉密场景开启「仅限局域网直连（禁用公网中转）」后将彻底阻断所有公网出站。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>3. 手机端（iOS / Android）复制粘贴权限与前台运行须知（重要）</h4>
                <ul>
                  <li>
                    <strong>开启 iOS 粘贴许可（避免每次弹窗询问）</strong>：iOS 16+
                    默认在读取剪贴板时会弹出「是否允许从其他 App 粘贴」提示。请打开手机系统
                    <strong>「设置 → 找到 CineeCatch → 从其他 App 粘贴 → 设为“允许 (Allow)”」</strong>
                    ，即可实现丝滑无弹窗自动同步！Android 若使用定制系统，也可在应用权限管理中允许「读取剪贴板」。
                  </li>
                  <li>
                    <strong>必须切换至前台或保持界面打开</strong>：受 iOS 与 Android
                    系统级隐私沙箱限制，<strong>任何 App 在退到后台或锁屏期间均无法后台静默读写系统剪贴板</strong>。因此：
                    <br />① 在手机上复制文字/图片想自动传给电脑时，复制后<strong>切回 CineeCatch 界面</strong>即可瞬间自动发出；
                    <br />② 电脑端复制内容想在手机上粘贴时，请<strong>保持手机 CineeCatch 处于前台打开状态</strong>（或切回一下 CineeCatch 前台），即可自动写入手机剪贴板供任意 App 粘贴。
                  </li>
                  <li>
                    <strong>iOS 快捷指令一键截图联动（推荐）</strong>：由于 iOS 系统沙箱禁止 App 直接截取其他应用画面，您可在系统自带「快捷指令 (Shortcuts)」App 中新建一个 3 步指令：
                    <br />① 添加操作「<strong>截屏 (Take Screenshot)</strong>」
                    <br />② 添加操作「<strong>拷贝到剪贴板 (Copy to Clipboard)</strong>」
                    <br />③ 添加操作「<strong>打开 URL (Open URLs)</strong>」并填入 <code>cineecatch://capture-clip</code>（框选裁剪）或 <code>cineecatch://capture-full</code>（直接载入全屏）
                    <br />随后在系统「设置 → 辅助功能 → 触控 → 轻点背面 → 轻点两下」绑定该快捷指令，即可在任意 App 界面轻拍手机背面，一键截屏并自动跳入 CineeCatch 裁剪、标注、OCR 或快传！
                  </li>
                  <li>
                    <strong>移动端接收文件保存位置</strong>：默认保存在应用沙箱的{" "}
                    <code>CineeCatch</code> 子目录（可在软件设置中自定义子目录名）；iOS 用户可直接打开系统自带
                    <strong>「文件 (Files) App → 我的 iPhone → CineeCatch」</strong>查看、预览或分享所有接收到的文件。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>4. 各平台安装与系统权限指南</h4>
                <ul>
                  <li>
                    <strong>Windows 10 / 11</strong>：运行 <code>.exe</code> 或{" "}
                    <code>.msi</code> 安装包即可一键安装，默认点击关闭按钮时最小化驻留右下角托盘（可在设置中改为直接退出）。
                  </li>
                  <li>
                    <strong>macOS (Apple Silicon & 旧款 Intel)</strong>：M 系列芯片推荐{" "}
                    <code>universal.dmg</code>，旧款 Intel Mac 推荐{" "}
                    <code>x64.dmg</code>（支持 macOS 10.15+）；首次截屏请在「系统设置 →
                    隐私与安全性 → 录屏」中勾选允许 CineeCatch。若系统提示“无法验证开发者”，请在访达中右键点击应用图标选择「打开」即可。
                  </li>
                  <li>
                    <strong>iOS / Android</strong>：iOS 使用 Sideloadly / AltStore 自签名安装{" "}
                    <code>.ipa</code> 并开启开发者模式；Android 直接安装 <code>.apk</code>。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>5. 常用快捷键一览（桌面端）</h4>
                <div className="shortcut-table">
                  <div>
                    <kbd>Alt + S</kbd> <span>全局框选截图（默认，可在设置修改）</span>
                  </div>
                  <div>
                    <kbd>Tab</kbd> <span>框选截屏悬停时在整窗 / 子区域 / 整屏吸附间一键切换</span>
                  </div>
                  <div>
                    <kbd>Enter / 双击</kbd> <span>完成截图并写入内存剪贴板</span>
                  </div>
                  <div>
                    <kbd>Esc / 右键</kbd> <span>重置选区或退出截屏遮罩</span>
                  </div>
                  <div>
                    <kbd>Ctrl + S</kbd> <span>将截图保存为本地文件 (PNG/JPG/WebP)</span>
                  </div>
                  <div>
                    <kbd>Ctrl + V</kbd> <span>在软件内直接粘贴剪贴板图像</span>
                  </div>
                  <div>
                    <kbd>Ctrl + Z / Y</kbd> <span>白板与标注撤销 / 重做</span>
                  </div>
                </div>
              </section>

              <section className="doc-block author-footer-block">
                <h4>6. 软件与作者信息</h4>
                <p>
                  <strong>软件名称</strong>：{IS_CINEEDROP ? "CineeDrop 妙传" : "CineeCatch 妙捕"} v0.48.0 · 开源协议：GPL-3.0
                  License
                </p>
                <p>
                  <strong>作者信息</strong>：Strilen Liu · 邮箱：{" "}
                  <a href="mailto:vfx@strilen.com">vfx@Strilen.com</a> · 官网：{" "}
                  <a
                    href="http://www.strilen.com/"
                    target="_blank"
                    rel="noreferrer"
                  >
                    www.Strilen.com
                  </a>
                </p>
                <p className="copyright-line">
                  © 2026 Strilen Liu. All rights reserved.
                </p>
              </section>
            </>
          ) : (
            <>
              <section className="doc-block">
                <h4>1. Overview</h4>
                <p>
                  <strong>{IS_CINEEDROP ? "CineeDrop" : "CineeCatch"}</strong> is a sleek, high-performance
                  cross-platform utility integrating{" "}
                  <strong>
                    Screen Capture, Dotted/Multi-Style Whiteboard, Hybrid
                    Offline/AI OCR, and Real-Time Multi-Format Shared Clipboard
                    & Lossless File AirSync
                  </strong>{" "}
                  across Windows, macOS (Apple Silicon & legacy macOS 10.15+
                  Intel Macs), Linux, iOS, and Android.
                </p>
              </section>

              <section className="doc-block">
                <h4>2. Cross-Network E2EE Room & Multi-Format Live Clipboard</h4>
                <ul>
                  <li>
                    <strong>Universal Cross-Network Pairing</strong>: Works
                    across isolated corporate Ethernet, Wi-Fi VLANs, and 5G
                    mobile data. Enter the same secret passphrase (4+ chars) on
                    your devices to establish an{" "}
                    <strong>AES-256-GCM end-to-end encrypted</strong> channel.
                  </li>
                  <li>
                    <strong>Multi-Format Zero-Click Sync</strong>: Copying{" "}
                    <strong>
                      Plain Text, Rich Text (HTML), Screenshots/Images, or Files
                    </strong>{" "}
                    automatically updates the top <em>Live Shared Clipboard</em>{" "}
                    zone and writes directly into paired devices&apos; OS
                    clipboards—just press <code>Ctrl + V</code> on the other
                    device without clicking Send!
                  </li>
                  <li>
                    <strong>Silent Sync vs. Force Push</strong>: Automatic
                    clipboard sync stays clean inside the top Live Zone without
                    cluttering Transfer History, whereas clicking{" "}
                    <em>Push Clipboard Content</em> force-pushes and logs an
                    entry into Transfer History (right-click or long-press any
                    record to delete).
                  </li>
                  <li>
                    <strong>Desktop File Picker Browser Mode (Configurable in Settings)</strong>:
                    Under <em>Settings → AirSync → File Picker Browser</em>, desktop users can freely switch between{" "}
                    <strong>Built-in Unified Browser</strong> and{" "}
                    <strong>System Native Browser</strong>:
                    <br />1) <strong>Built-in Unified Browser (Windows / Linux default)</strong>: Custom cross-platform file browser that lets you mix-and-match single or multiple files and folders inside one single window.
                    <br />2) <strong>System Native Browser (macOS default)</strong>: Opens your OS file dialog. macOS natively supports mixing files and folders in one dialog; due to Windows &amp; Linux OS dialog limitations, switching to System Native displays a quick 2-item menu (<em>Select Files / Select Folders</em>) when clicking the button so each native dialog opens directly (drag-and-drop always works in both modes).
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>2.5 4-Tier Smart Cross-Network Engine (Millisecond Probe · Live Failover · 3-Way Attribution)</h4>
                <ul>
                  <li>
                    <strong>Tier 1 · Unlimited Same-LAN Direct Streaming (FAT32 4 GB Guard)</strong>:
                    When peers share the same LAN, files stream directly from disk (forward push or reverse LAN pull at 30–100 MB/s) with{" "}
                    <strong>zero internet relay traffic and no arbitrary file-size cap</strong>{" "}
                    (only checks the 4 GB filesystem ceiling on FAT32/FAT16/FAT12 volumes).
                  </li>
                  <li>
                    <strong>Tier 2 · 10-Server China + Global STUN Pool &amp; Simultaneous UDP Hole Punching P2P (0 Bytes via Third-Party)</strong>:
                    Queries 10 verified China + Global RFC 5389 STUN servers in parallel (HiTV, Xiaomi, Bilibili, Douyu, Cloudflare, FreeSWITCH, Twilio, Google ×2, Internetcalls; plus automatic live online fallback list discovery if all 10 fail) to discover public NAT mappings, then punches a direct <strong>AES-256-GCM</strong> UDP tunnel. STUN acts strictly as a tiny address mirror—zero file bytes ever pass through STUN!
                  </li>
                  <li>
                    <strong>Tier 3 · BYO Cloud Storage (R2 / Aliyun OSS / AWS S3 / B2) or 7-Platform Global Encrypted Relay Pool</strong>:
                    When symmetric NAT, corporate firewalls, 5G CGNAT, or VPN adapters physically prevent UDP hole punching:
                    <br />1) <strong>Optional BYO Cloud</strong>: Configure your own <strong>Cloudflare R2</strong>, <strong>Aliyun OSS</strong>, <strong>AWS S3</strong>, <strong>Backblaze B2</strong>, or Custom S3 in Settings (sender-only keys; encrypted pieces auto-delete upon delivery).
                    <br />2) <strong>7-Platform Global Encrypted Relay Pool</strong> (<code>envs.sh</code>, <code>tmpfile.link</code>, <code>paste.c-net.org</code>, <code>transfer.whalebone.io</code>, <code>ntfy.sh</code>, <code>tmpfiles.org</code>, <code>litterbox.catbox.moe</code>): Both Sender and Receiver run concurrent <strong>millisecond probes</strong> and intersect <code>Sender_OK ∩ Receiver_OK</code> ranked by combined RTT—automatically handling regional firewalls &amp; asymmetric VPNs! If any node throttles or drops mid-transfer, individual pieces hot-failover immediately to the next healthy node without restarting.
                  </li>
                  <li>
                    <strong>Tier 4 · Built-In E2EE Signaling Emergency Lane (&lt;=50 MB) &amp; Live Progress Narration</strong>:
                    If no public relay overlaps, files up to 50 MB seamlessly use the repaired sequential-backpressure E2EE MQTT/WSS lane (supporting EMQX TLS/WSS, Mosquitto TLS, HiveMQ WSS). Active progress banners display a live channel badge and real-time phase narration so you always know what CineeCatch is doing and why, plus 3-way network attribution (Local/VPN vs. Peer vs. Relay/Regional mismatch) and a one-click live probe panel in Settings.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>2.6 Zero-Trust First-Contact Security &amp; LAN Passphrase Guard</h4>
                <ul>
                  <li>
                    <strong>First-Contact Opt-In Consent (New Devices Default Untrusted)</strong>:
                    Brand-new unseen devices appear <strong>unchecked by default</strong> and are blocked at the receiver kernel until you click once to trust them (trusted devices stay remembered permanently). Weak/short passphrases trigger a security reminder in Settings.
                  </li>
                  <li>
                    <strong>LAN Passphrase Auth (<code>X-Cinee-Auth</code>) &amp; E2EE</strong>:
                    Same-LAN HTTP transfers on port <code>53319</code> attach a passphrase-derived authentication token so strangers on shared public Wi-Fi cannot push files or overwrite your clipboard. Cross-network transfers use PBKDF2-HMAC-SHA256 (100k rounds) + per-file random 256-bit AES-256-GCM keys, and <em>LAN-Only Direct Mode</em> strictly blocks all internet relays.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>
                  3. Mobile (iOS / Android) Clipboard Permissions & Foreground
                  Sync Notes
                </h4>
                <ul>
                  <li>
                    <strong>Enable &quot;Paste from Other Apps&quot; on iOS</strong>:
                    To prevent repeated iOS paste confirmation prompts, open{" "}
                    <strong>
                      iOS Settings → CineeCatch → Paste from Other Apps → Select
                      &quot;Allow&quot;
                    </strong>
                    . On Android, grant clipboard access if prompted by your OS.
                  </li>
                  <li>
                    <strong>Keep App in Foreground When Syncing on Mobile</strong>
                    : Due to strict iOS & Android OS privacy sandboxes,{" "}
                    <strong>
                      background apps are blocked by the OS from reading or
                      writing the system clipboard while backgrounded or locked
                    </strong>
                    . Switch to CineeCatch (or keep it open in the foreground)
                    on your phone right after copying on mobile or when
                    receiving clipboard items from your PC.
                  </li>
                  <li>
                    <strong>iOS Shortcuts 1-Tap Screenshot Linkage (Recommended)</strong>: Because iOS sandboxing blocks third-party apps from capturing other apps&apos; screens directly, create a 3-step Apple Shortcut:
                    <br />1) <strong>Take Screenshot</strong>
                    <br />2) <strong>Copy to Clipboard</strong>
                    <br />3) <strong>Open URLs</strong> → <code>cineecatch://capture-clip</code> (crop box) or <code>cineecatch://capture-full</code> (fullscreen preview)
                    <br />Bind this Shortcut to <em>Settings → Accessibility → Touch → Back Tap</em> to capture any screen and jump straight into CineeCatch!
                  </li>
                  <li>
                    <strong>Mobile Received Files Folder</strong>: Defaults to
                    the <code>CineeCatch</code> subfolder (customizable in
                    Settings) inside the app&apos;s Documents container—viewable
                    in the iOS <strong>Files App → On My iPhone → CineeCatch</strong>.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>4. Installation & macOS Intel Notes</h4>
                <ul>
                  <li>
                    <strong>Windows / Linux</strong>: Install via{" "}
                    <code>.exe</code> / <code>.msi</code> or{" "}
                    <code>.deb</code> / <code>.rpm</code> /{" "}
                    <code>.AppImage</code>.
                  </li>
                  <li>
                    <strong>macOS (Apple Silicon & Legacy Intel)</strong>: Use{" "}
                    <code>universal.dmg</code> on Apple Silicon or{" "}
                    <code>x64.dmg</code> on Intel Macs (macOS 10.15+). Grant
                    Screen Recording permission in System Settings → Privacy &
                    Security. If Gatekeeper prompts on first launch, right-click
                    CineeCatch in Finder and choose <em>Open</em>.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>5. Keyboard Shortcuts (Desktop)</h4>
                <div className="shortcut-table">
                  <div>
                    <kbd>Alt + S</kbd> <span>Region screen snip (Default)</span>
                  </div>
                  <div>
                    <kbd>Tab</kbd> <span>Cycle Whole Window / Sub-Region / Full Screen snap while hovering</span>
                  </div>
                  <div>
                    <kbd>Enter / Double-Click</kbd>{" "}
                    <span>Copy snipped image to clipboard</span>
                  </div>
                  <div>
                    <kbd>Esc / Right-Click</kbd>{" "}
                    <span>Cancel selection or exit overlay</span>
                  </div>
                  <div>
                    <kbd>Ctrl + S</kbd>{" "}
                    <span>Save snipped image (PNG/JPG/WebP)</span>
                  </div>
                  <div>
                    <kbd>Ctrl + V</kbd>{" "}
                    <span>Paste clipboard image into active tab</span>
                  </div>
                  <div>
                    <kbd>Ctrl + Z / Y</kbd>{" "}
                    <span>Undo / Redo whiteboard shapes</span>
                  </div>
                </div>
              </section>

              <section className="doc-block author-footer-block">
                <h4>6. Credits & Author</h4>
                <p>
                  <strong>Application</strong>: {IS_CINEEDROP ? "CineeDrop" : "CineeCatch"} v0.48.0 · License:
                  GPL-3.0
                </p>
                <p>
                  <strong>Author</strong>: Strilen Liu · Email:{" "}
                  <a href="mailto:vfx@strilen.com">vfx@Strilen.com</a> ·
                  Website:{" "}
                  <a
                    href="http://www.strilen.com/"
                    target="_blank"
                    rel="noreferrer"
                  >
                    www.Strilen.com
                  </a>
                </p>
                <p className="copyright-line">
                  © 2026 Strilen Liu. All rights reserved.
                </p>
              </section>
            </>
          )}
        </div>
      </div>
    </div>,
    document.body
  );
};
