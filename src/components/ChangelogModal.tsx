import React from "react";
import { History, X } from "lucide-react";
import type { LangCode } from "../types";

interface ChangelogModalProps {
  open: boolean;
  lang: LangCode;
  onClose: () => void;
}

export const ChangelogModal: React.FC<ChangelogModalProps> = ({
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
            <History size={19} className="accent-icon" />{" "}
            {lang === "zh"
              ? "CineeCatch 妙捕 · 版本更新与发行说明"
              : "CineeCatch · Change Log & Release Notes"}
          </h3>
          <button className="btn btn-sm btn-ghost" onClick={onClose}>
            <X size={17} />
          </button>
        </div>

        <div className="doc-modal-body">
          {lang === "zh" ? (
            <>
              <section className="doc-block">
                <h4>🚀 v0.3.0（当前版本 · 2026-12）</h4>
                <ul>
                  <li>
                    <strong>无感自动剪贴板同步</strong>：复制文字后自动通过跨网加密房间或局域网同步至已互联的多台设备，无需手动点发送，直接 <code>Ctrl + V</code> 粘贴。
                  </li>
                  <li>
                    <strong>中英双语与深浅色主题</strong>：支持「简体中文 / English」实时切换，新增「深色 / 浅色 / 跟随系统」三种主题风格及全局统一极窄美化滚动条。
                  </li>
                  <li>
                    <strong>高速二进制分片传输 + 取消与重试</strong>：重构零 Base64 损耗的 256KB 二进制加密分片传输引擎，大幅提升跨网传文件速度，支持实时速率显示、中途一键取消及失败一键重试。
                  </li>
                  <li>
                    <strong>iOS 专项体验升级</strong>：修复 iOS 设置保存沙箱目录权限报错，打通系统「文件 App」共享目录；支持直接从 iOS 相册多选照片/视频及调用相机直接拍照发送；重构移动端白板紧凑排版与上下顺畅滚动。
                  </li>
                  <li>
                    <strong>桌面端便捷文件管理与 macOS Intel 兼容</strong>：收发记录中新增「打开」与「打开目录」快捷按钮；新增兼容旧版 macOS 10.15+ 及 Intel 芯片专版构建；新增双语使用说明与版本更新面板，开源协议升级为 GPL-3.0。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>🌐 v0.2.0</h4>
                <ul>
                  <li>新增 <strong>AES-256-GCM 跨网加密口令互联</strong>，彻底穿透公司有线网与隔离 Wi-Fi / 5G 网段限制。</li>
                  <li>新增全局「软件设置」面板，支持自定义点击关闭按钮时「最小化到系统托盘」或「直接退出程序」，以及自定义全局截图热键。</li>
                  <li>智能过滤虚拟网卡并强制局域网直连绕过本地系统代理。</li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>📱 v0.1.1 & v0.1.0</h4>
                <ul>
                  <li>首发上线全屏框选截图、现场涂鸦标注（含像素级马赛克与自动序号 ①②③）、独立四色背景白板、混合离线/AI OCR 图转文字及局域网 P2P / 手机扫码快传。</li>
                  <li>打通 Windows、macOS、Linux、iOS（未签名 IPA）与 Android 五大平台自动化构建。</li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>📌 快速参考：安装与核心快捷键</h4>
                <p>
                  下载对应系统的安装包覆盖安装即可平滑升级并保留原有配置。桌面端默认按 <kbd>Alt + S</kbd> 框选截图，<kbd>Enter</kbd> 复制到内存，<kbd>Ctrl + Z / Y</kbd> 撤销重做，<kbd>Ctrl + V</kbd> 粘贴剪贴板图片。
                </p>
              </section>

              <section className="doc-block author-footer-block">
                <h4>关于软件与作者</h4>
                <p>
                  <strong>CineeCatch（妙捕）</strong> · 遵循 GPL-3.0 免费开源许可协议
                </p>
                <p>
                  <strong>作者</strong>：Strilen Liu ·{" "}
                  <a href="mailto:vfx@strilen.com">vfx@Strilen.com</a> ·{" "}
                  <a href="http://www.strilen.com/" target="_blank" rel="noreferrer">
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
                <h4>🚀 v0.3.0 (Latest · Dec 2026)</h4>
                <ul>
                  <li>
                    <strong>Zero-Click Auto Clipboard Sync</strong>: Copied text automatically beams to all connected LAN & Cross-Network Encrypted Room peers—just press <code>Ctrl + V</code> directly on any paired device.
                  </li>
                  <li>
                    <strong>Bilingual UI & Theme Modes</strong>: Added instant <em>中文 / English</em> language switching, <em>Dark / Light / Follow System</em> themes, long-text wrapping, and sleek unified scrollbars.
                  </li>
                  <li>
                    <strong>Faster Binary Encrypted File Streaming + Cancel & Retry</strong>: Upgraded to zero-Base64 256KB binary AES-256-GCM chunks with live transfer speed, mid-transfer Cancel, and 1-click Retry.
                  </li>
                  <li>
                    <strong>iOS Experience Overhaul</strong>: Fixed iOS sandbox directory permission issue on Settings save, integrated with iOS <em>Files</em> app sharing, added multi-photo/video library picker & direct camera capture, and refined mobile Whiteboard scrolling & spacing.
                  </li>
                  <li>
                    <strong>Desktop File Actions & Legacy Intel Mac Support</strong>: Added <em>Open</em> and <em>Folder</em> buttons on received files, macOS 10.15+ Intel <code>x86_64</code> compatibility, built-in User Guide & Change Log modals, and relicensed under GPL-3.0.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>🌐 v0.2.0</h4>
                <ul>
                  <li>Introduced <strong>AES-256-GCM Cross-Network Passphrase Sync</strong> to connect seamlessly across isolated corporate Ethernet, Wi-Fi VLANs, and 5G cellular networks.</li>
                  <li>Added Global Settings modal with configurable window close behavior (Minimize to System Tray vs. Quit Immediately) and customizable capture hotkeys.</li>
                  <li>Added smart virtual-adapter filtering and system proxy bypass for LAN connections.</li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>📱 v0.1.1 & v0.1.0</h4>
                <ul>
                  <li>Initial multi-platform release featuring region screen capture, on-shot annotations (mosaic, step badges, arrows), 4-style Whiteboard studio, hybrid Native/WASM/AI OCR, LAN P2P sync, and Wi-Fi QR mobile web portal.</li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>📌 Quick Reference: Upgrade & Shortcuts</h4>
                <p>
                  Install the latest package directly over any previous version to upgrade while keeping your saved preferences. Default desktop shortcuts: <kbd>Alt + S</kbd> Capture, <kbd>Enter</kbd> Copy bitmap, <kbd>Ctrl + Z / Y</kbd> Undo/Redo, <kbd>Ctrl + V</kbd> Paste clipboard image.
                </p>
              </section>

              <section className="doc-block author-footer-block">
                <h4>About & Author</h4>
                <p>
                  <strong>CineeCatch</strong> · Released under the GNU General Public License v3.0 (GPL-3.0)
                </p>
                <p>
                  <strong>Author</strong>: Strilen Liu ·{" "}
                  <a href="mailto:vfx@strilen.com">vfx@Strilen.com</a> ·{" "}
                  <a href="http://www.strilen.com/" target="_blank" rel="noreferrer">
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
