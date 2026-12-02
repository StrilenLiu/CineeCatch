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
            <History size={18} className="accent-icon" />{" "}
            {lang === "zh" ? "版本更新" : "Change Log"}
          </h3>
          <button className="btn btn-sm btn-ghost" onClick={onClose}>
            <X size={17} />
          </button>
        </div>

        <div className="doc-modal-body">
          {lang === "zh" ? (
            <>
              <section className="doc-block">
                <h4>🚀 v0.4.0（当前版本 · 2026-12）</h4>
                <ul>
                  <li>
                    <strong>全类型实时共享剪贴板 & 专属预览区</strong>：自动同步拓展支持
                    <strong>纯文本、富文本 (HTML)、截图/图像及复制的文件</strong>
                    ；在隔空投送台顶部新增「实时共享剪贴板」专属展示区（静默同步不刷屏收发记录），并将手动强推合并为双行大按钮「推送剪贴板内容」。
                  </li>
                  <li>
                    <strong>SHA-256 端到端完整性校验与缺片自动重传</strong>：彻底修复跨网/移动网络下偶发丢片导致的图片灰屏错位或文件损坏问题，采用临时文件原子落盘确保
                    100% 字节无损。
                  </li>
                  <li>
                    <strong>旧款 Intel Mac (macOS 10.15+) 启动兼容修复</strong>：移除 macOS
                    端对高版本 <code>ScreenCaptureKit</code> 的依赖，改用原生无损截屏管线并内置
                    Ad-hoc 签名与 <code>10.15</code> 部署目标，解决旧系统安装后无法运行的问题。
                  </li>
                  <li>
                    <strong>智能紧凑界面与交互细节打磨</strong>：白板默认点阵背景，选择「选择/马赛克」时自动隐藏调色盘，14
                    色居中色板 + 笔刷滑杆与撤销/重做居中双排布局；文本发送框支持拖拽调高；设置语言与主题实时预览且点取消自动回滚；桌面「打开目录」精准定位含空格路径；最近截图与收发记录均支持右键/长按清除；移动端换装蓝紫渐变对焦矢量图标并支持自定义
                    <code>CineeCatch</code> 保存目录。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>⚡ v0.3.0</h4>
                <ul>
                  <li>新增中英双语切换、深色/浅色/跟随系统主题、统一自定义细滚动条及双语使用说明与版本更新弹窗。</li>
                  <li>重构二进制加密分片流式传输，支持实时速率显示、中途取消与一键重试；iOS 新增相册多选与相机直拍快传；协议升级为 GPL-3.0。</li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>🌐 v0.2.0 & v0.1.x</h4>
                <ul>
                  <li>上线 AES-256-GCM 跨网口令互联、全局软件设置（最小化到托盘/直接退出）、框选截图现场标注、四背景白板、混合离线/AI OCR 及全平台自动打包。</li>
                </ul>
              </section>

              <section className="doc-block author-footer-block">
                <h4>关于软件与作者</h4>
                <p>
                  <strong>CineeCatch（妙捕）</strong> · 遵循 GPL-3.0 免费开源许可协议
                </p>
                <p>
                  <strong>作者</strong>：Strilen Liu ·{" "}
                  <a href="mailto:vfx@strilen.com">vfx@Strilen.com</a> ·{" "}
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
                <h4>🚀 v0.4.0 (Latest · Dec 2026)</h4>
                <ul>
                  <li>
                    <strong>Multi-Format Live Shared Clipboard</strong>:
                    Real-time auto-sync now supports{" "}
                    <strong>Plain Text, Rich Text (HTML), Images, and Files</strong>{" "}
                    with a dedicated <em>Live Shared Clipboard</em> preview zone
                    at the top of AirSync Workbench and a unified two-line{" "}
                    <em>Push Clipboard Content</em> button.
                  </li>
                  <li>
                    <strong>Zero-Corruption SHA-256 + NACK Retransmission</strong>
                    : Added end-to-end SHA-256 verification, missing-chunk
                    automatic retransmission, and atomic <code>.part</code> file
                    writes to eliminate partial/corrupted image & file transfers.
                  </li>
                  <li>
                    <strong>Legacy Intel Mac (macOS 10.15+) Launch Fix</strong>:
                    Replaced macOS 12.3+ <code>ScreenCaptureKit</code> linkage
                    with native macOS screen capture, enforced{" "}
                    <code>minos 10.15</code> across C/Rust toolchains, and added
                    ad-hoc code signing.
                  </li>
                  <li>
                    <strong>UI & UX Refinements</strong>: Dotted default
                    whiteboard, auto-hiding centered 14-color palette + centered
                    brush/undo bar, resizable text box, live language/theme
                    preview with Cancel rollback, fixed Windows Explorer{" "}
                    <code>/select</code> path quoting, right-click/long-press
                    record deletion, vector SVG mobile focus icon, and
                    customizable mobile <code>CineeCatch</code> save directory.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>⚡ v0.3.0</h4>
                <ul>
                  <li>Added bilingual UI, Dark/Light/System themes, binary chunk streaming with Cancel/Retry, iOS multi-photo & camera pickers, and GPL-3.0 license.</li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>🌐 v0.2.0 & v0.1.x</h4>
                <ul>
                  <li>Introduced AES-256-GCM cross-network passphrase sync, tray settings, region screen capture, whiteboard studio, and hybrid offline/AI OCR.</li>
                </ul>
              </section>

              <section className="doc-block author-footer-block">
                <h4>About & Author</h4>
                <p>
                  <strong>CineeCatch</strong> · Released under the GNU General
                  Public License v3.0 (GPL-3.0)
                </p>
                <p>
                  <strong>Author</strong>: Strilen Liu ·{" "}
                  <a href="mailto:vfx@strilen.com">vfx@Strilen.com</a> ·{" "}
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
