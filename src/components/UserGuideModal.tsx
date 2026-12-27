import React from "react";
import { BookOpen, X } from "lucide-react";
import type { LangCode } from "../types";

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
  if (!open) return null;

  return (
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
                  <strong>CineeCatch 妙捕</strong>{" "}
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
                </ul>
              </section>

              <section className="doc-block">
                <h4>2.5 大文件传输、加密隐私与公网中转透明说明</h4>
                <ul>
                  <li>
                    <strong>同局域网满速直连（不设大小限制）</strong>：两台设备在同一局域网内时，采用全链路低内存磁盘流式直传（正向推送 / 反向局域网拉取，50–100 MB/s），<strong>文件内容不经过任何公网文件站，且不限制单文件大小</strong>（支持多 GB 大文件，iPhone 也不会爆内存）；仅当接收端保存目录位于 <strong>FAT32（及 FAT16 / FAT12）</strong> 等老旧分区时，才会自动检测并拦截大于 <strong>4GB</strong> 的文件并提示更换至 NTFS / exFAT / APFS / ext4 分区。
                  </li>
                  <li>
                    <strong>跨公网端到端加密与免费中转站说明</strong>：当两台设备处于不同网络（如 5G 与公司/家庭宽带）且传输大于 128KB 文件时，会先在本地使用{" "}
                    <strong>PBKDF2-HMAC-SHA256（10 万次迭代）+ 每次传输独立随机 256 位文件密钥 + AES-256-GCM</strong>{" "}
                    将每个 512KB / 1MB 分片加密为乱码（统一匿名 <code>piece.ccenc</code>），再通过公共免费临时节点（<code>temp.sh</code> /{" "}
                    <code>tmpfiles.org</code> / <code>litterbox.catbox.moe</code>，自动过期，跨公网单文件上限 2GB）并行流水线中转；信令经 TLS 加密连接至公共 MQTT 集群（默认 <code>broker.emqx.io</code>，可在设置中替换为自建私有 MQTT）。中转节点<strong>看不到文件名与任何明文内容</strong>，但客观上可见公网 IP、时间与传输总大小；建议设置 12 位以上复杂口令，且所有互联设备升级至同一新版以启用 PBKDF2 强口令通道。
                  </li>
                  <li>
                    <strong>「仅限局域网直连（禁用公网中转）」安全开关</strong>：如需传输公司涉密或严禁离开内网的文件，可在「软件设置 → 设备配对与跨网互联」中开启该开关；开启后将彻底禁止向任何公网中转站上传文件数据，仅允许同局域网直连传输。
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
                  <strong>软件名称</strong>：CineeCatch 妙捕 v0.35.0 · 开源协议：GPL-3.0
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
                  <strong>CineeCatch</strong> is a sleek, high-performance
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
                </ul>
              </section>

              <section className="doc-block">
                <h4>2.5 Large Files, E2EE Security &amp; Public Relay Transparency</h4>
                <ul>
                  <li>
                    <strong>Unlimited Same-LAN Direct Streaming (FAT32 4 GB Guard)</strong>:
                    When peers share the same LAN, files stream directly from disk (forward push or reverse LAN pull at 50–100 MB/s) with{" "}
                    <strong>zero public file relay traffic and no arbitrary file-size cap</strong>{" "}
                    (low-RAM streaming even on iOS). Only destinations on{" "}
                    <strong>FAT32 / FAT16 / FAT12</strong> volumes are checked against the 4 GB filesystem ceiling with an actionable notice to pick an NTFS / exFAT / APFS / ext4 folder.
                  </li>
                  <li>
                    <strong>Cross-Network Public Relay &amp; Hardened E2EE</strong>:
                    Across different networks (e.g., 5G ↔ office/home), payloads &gt;128 KB are encrypted locally using{" "}
                    <strong>PBKDF2-HMAC-SHA256 (100,000 iterations) + a fresh random 256-bit per-file key + AES-256-GCM</strong>{" "}
                    per 512 KB / 1 MB piece (uploaded anonymously as <code>piece.ccenc</code>) via auto-expiring free temporary relays (<code>temp.sh</code> /{" "}
                    <code>tmpfiles.org</code> / <code>litterbox.catbox.moe</code>, up to 2 GB per file), with signaling over TLS MQTT (default <code>broker.emqx.io</code>, replaceable with your own broker in Settings). Third-party relays never see filenames or plaintext—only ciphertext and transport metadata (IP/size/time). Use a strong 12+ character passphrase and update paired devices together to use the hardened v3 PBKDF2 room.
                  </li>
                  <li>
                    <strong>LAN-Only Direct Mode (Disable Public Relay)</strong>:
                    Toggle this privacy switch in <em>Settings → Device Pairing &amp; Cross-Network</em> to strictly block all uploads to public relays when handling confidential or intranet-only files.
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
                  <strong>Application</strong>: CineeCatch v0.35.0 · License:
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
    </div>
  );
};
