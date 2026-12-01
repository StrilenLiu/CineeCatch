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
            <BookOpen size={19} className="accent-icon" />{" "}
            {lang === "zh"
              ? "CineeCatch 妙捕 · 使用说明文档"
              : "CineeCatch · User Guide"}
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
                  <strong>CineeCatch（妙捕）</strong> 是一款极简、高性能的跨平台效率工具，集成了
                  <strong>屏幕框选截图、双模白板涂鸦标注、离线/AI 混合图转文字 (OCR)、跨网加密自动剪贴板与文件快传</strong>
                  四大核心能力，支持 Windows、macOS（兼容 Apple Silicon 与旧款 Intel 芯片）、Linux、iOS 与 Android。
                </p>
              </section>

              <section className="doc-block">
                <h4>2. 各平台安装与权限指南</h4>
                <ul>
                  <li>
                    <strong>Windows 10 / 11</strong>：下载运行 <code>.exe</code> 或 <code>.msi</code> 安装包即可一键完成安装，常驻右下角系统托盘。
                  </li>
                  <li>
                    <strong>macOS (Apple Silicon & Intel)</strong>：同时提供 Universal 通用版与兼容旧系统的 Intel <code>x64.dmg</code> 专版；首次截屏请在「系统设置 → 隐私与安全性 → 录屏」中勾选允许 CineeCatch。
                  </li>
                  <li>
                    <strong>Linux</strong>：提供 <code>.deb</code>、<code>.rpm</code> 与免安装 <code>.AppImage</code>（赋予执行权限即可运行）。
                  </li>
                  <li>
                    <strong>iOS (iPhone / iPad)</strong>：可使用 Sideloadly / AltStore 自签名安装 <code>.ipa</code>，开启系统「开发者模式」并信任证书；收到的文件保存在系统自带「文件 App → 我的 iPhone → CineeCatch → Received」中。
                  </li>
                  <li>
                    <strong>Android</strong>：直接下载安装 <code>.apk</code> 安装包即可使用。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>3. 四大核心功能使用教程</h4>
                <ul>
                  <li>
                    <strong>📸 屏幕截图与现场标注</strong>：按全局热键（默认 <code>Alt + S</code>）冻结屏幕并框选区域；可在悬浮栏直接使用矩形、箭头、荧光笔、像素马赛克、自动序号标贴 (①②③) 及文字批注；按 <code>Enter</code> 或双击即可写入系统内存剪贴板，任意软件直接 <code>Ctrl + V</code> 粘贴。
                  </li>
                  <li>
                    <strong>🎨 双模白板涂鸦</strong>：支持将截图一键送入画布二次拖拽编辑，或新建纯白、方格、点阵、黑板四种独立画布自由手绘，完美适配鼠标、触控笔与手机触屏。
                  </li>
                  <li>
                    <strong>🔍 混合图转文字 (OCR)</strong>：Windows 默认启用系统原生极速离线 OCR（毫秒级零联网），其他平台内置 Tesseract WASM 离线双语引擎；亦可在「接口配置」中填入任意 OpenAI 兼容多模态视觉 API。
                  </li>
                  <li>
                    <strong>🌐 跨网口令互联 & 无感剪贴板同步</strong>：即使电脑插公司隔离网线、手机连 Wi-Fi 或 5G 流量，只需在两端输入相同口令（如 <code>MyDesk88</code>）点「连接口令」即可建立 AES-256-GCM 端到端加密通道。<strong>复制任何文字后会自动同步给已连设备，无需点发送，对方直接 Ctrl + V 即可粘贴！</strong>大文件传输支持实时速率显示、中途取消与一键重试；iOS 端更支持相册多选照片/视频与直接拍照快传。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>4. 常用快捷键一览（桌面端）</h4>
                <div className="shortcut-table">
                  <div>
                    <kbd>Alt + S</kbd> <span>呼出全屏框选截图（可在设置中修改为 Alt+A / F1 等）</span>
                  </div>
                  <div>
                    <kbd>Enter / 双击</kbd> <span>完成截图并写入内存剪贴板</span>
                  </div>
                  <div>
                    <kbd>Esc / 右键</kbd> <span>取消当前选区或退出截屏遮罩</span>
                  </div>
                  <div>
                    <kbd>Ctrl + S</kbd> <span>将框选图像另存为本地文件 (PNG/JPG/WebP)</span>
                  </div>
                  <div>
                    <kbd>Ctrl + V</kbd> <span>在主界面直接从剪贴板导入图像</span>
                  </div>
                  <div>
                    <kbd>Ctrl + Z / Y</kbd> <span>白板与标注多级撤销 / 重做</span>
                  </div>
                </div>
              </section>

              <section className="doc-block author-footer-block">
                <h4>5. 软件与作者信息</h4>
                <p>
                  <strong>软件名称</strong>：CineeCatch（妙捕） v0.3.0 · 开源协议：GPL-3.0 License
                </p>
                <p>
                  <strong>作者信息</strong>：Strilen Liu · 邮箱：{" "}
                  <a href="mailto:vfx@strilen.com">vfx@Strilen.com</a> · 官网：{" "}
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
                <h4>1. Overview</h4>
                <p>
                  <strong>CineeCatch</strong> is a lightweight, high-performance cross-platform utility combining{" "}
                  <strong>Screen Capture, Dual-Mode Whiteboard & Annotation, Hybrid Offline/AI OCR, and End-to-End Encrypted Cross-Network Clipboard & File Sync</strong>{" "}
                  across Windows, macOS (Apple Silicon & legacy Intel Macs), Linux, iOS, and Android.
                </p>
              </section>

              <section className="doc-block">
                <h4>2. Installation & Platform Permissions</h4>
                <ul>
                  <li>
                    <strong>Windows 10 / 11</strong>: Install via the <code>.exe</code> or <code>.msi</code> installer. Runs quietly in the system tray.
                  </li>
                  <li>
                    <strong>macOS (Apple Silicon & Intel)</strong>: Both Universal and dedicated Intel <code>x64.dmg</code> builds (macOS 10.15+) are provided. Grant Screen Recording permission under System Settings → Privacy & Security on first capture.
                  </li>
                  <li>
                    <strong>Linux</strong>: Available as <code>.deb</code>, <code>.rpm</code>, and portable <code>.AppImage</code> packages.
                  </li>
                  <li>
                    <strong>iOS (iPhone / iPad)</strong>: Sideload the unsigned <code>.ipa</code> via Sideloadly or AltStore with Developer Mode enabled. Received files are stored in the iOS <em>Files</em> app under <code>On My iPhone → CineeCatch → Received</code>.
                  </li>
                  <li>
                    <strong>Android</strong>: Install the <code>.apk</code> package directly.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>3. Core Features</h4>
                <ul>
                  <li>
                    <strong>📸 Screen Capture & Instant Markup</strong>: Press <code>Alt + S</code> to freeze and snip any screen region. Annotate with rectangles, arrows, markers, pixel mosaic, auto-increment step badges (①②③), and text. Press <code>Enter</code> or double-click to copy directly to your memory clipboard for instant <code>Ctrl + V</code> pasting.
                  </li>
                  <li>
                    <strong>🎨 Dual-Mode Whiteboard</strong>: Edit captured screenshots with movable vector shapes, or sketch freely on White, Grid, Dotted, or Dark boards with mouse, stylus, or touch.
                  </li>
                  <li>
                    <strong>🔍 Hybrid Image-to-Text (OCR)</strong>: Uses ultra-fast Windows Media Offline OCR on Windows, built-in Tesseract WASM offline OCR across all platforms, plus optional custom OpenAI-compatible Vision API support.
                  </li>
                  <li>
                    <strong>🌐 Cross-Network Passphrase Sync & Zero-Click Clipboard</strong>: Connect devices across isolated office VLANs, Wi-Fi, or 5G by entering the same secret passphrase for AES-256-GCM end-to-end encryption.{" "}
                    <strong>Any copied text automatically syncs to connected peers—just press Ctrl + V directly without clicking Send!</strong> File transfers include live speed metrics, mid-transfer cancel, retry, and iOS multi-photo/camera pickers.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>4. Keyboard Shortcuts (Desktop)</h4>
                <div className="shortcut-table">
                  <div>
                    <kbd>Alt + S</kbd> <span>Start region screen capture (customizable in Settings)</span>
                  </div>
                  <div>
                    <kbd>Enter / Double-Click</kbd> <span>Finish capture & copy bitmap to clipboard</span>
                  </div>
                  <div>
                    <kbd>Esc / Right-Click</kbd> <span>Reset selection or exit capture overlay</span>
                  </div>
                  <div>
                    <kbd>Ctrl + S</kbd> <span>Save captured region as PNG / JPG / WebP</span>
                  </div>
                  <div>
                    <kbd>Ctrl + V</kbd> <span>Paste image from clipboard into active tab</span>
                  </div>
                  <div>
                    <kbd>Ctrl + Z / Y</kbd> <span>Undo / Redo annotations on whiteboard</span>
                  </div>
                </div>
              </section>

              <section className="doc-block author-footer-block">
                <h4>5. Credits & Author</h4>
                <p>
                  <strong>Application</strong>: CineeCatch v0.3.0 · License: GPL-3.0
                </p>
                <p>
                  <strong>Author</strong>: Strilen Liu · Email:{" "}
                  <a href="mailto:vfx@strilen.com">vfx@Strilen.com</a> · Website:{" "}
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
