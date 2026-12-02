# CineeCatch （妙捕）

![version](https://img.shields.io/badge/version-v0.4.0-3ba58d)
![license](https://img.shields.io/badge/license-GPL--3.0-2b7de9)
![platform](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20iOS%20%7C%20Android-7a7f87)
![export](https://img.shields.io/badge/export-PNG%20%7C%20JPG%20%7C%20WebP%20%7C%20TXT-6cc644)
![lang](https://img.shields.io/badge/lang-%E4%B8%AD%E6%96%87%20%7C%20English-d97724)

**简洁、极速的跨平台屏幕截图、点阵白板涂鸦、离线/AI 图转文字 (OCR) 与多类型实时共享剪贴板 / 隔空快传工具，中文名「妙捕」。当前版本：v0.4.0。**  
*A sleek, lightweight cross-platform Screen Capture, Whiteboard & Markup, Hybrid Offline/AI OCR, and Real-Time Multi-Format Shared Clipboard & Lossless File AirSync utility.*

> **核心标签 / Tags**：`实时共享` · `共享剪贴板` · `跨设备剪贴板` · `隔空投递` · `隔空快传` · `投递` · `快传` · `简洁` · `截图` · `图转文字` · `涂鸦` · `白板` · `跨平台快传` · `跨屏台快传` · `Real-Time Sync` · `Shared Clipboard` · `Cross-Device Clipboard` · `Screen Capture` · `Whiteboard` · `Offline OCR`

---

## 🖼️ 界面预览 / Interface Screenshots

### 桌面端主工作台（Windows / macOS / Linux）
<p align="center">
  <img src="docs/assets/screenshot-desktop.jpg" alt="CineeCatch Desktop Capture Hub" width="860" />
</p>

### 移动端 iOS / Android 跨网口令互联与图转文字
<p align="center">
  <img src="docs/assets/screenshot-ios-airsync.jpg" alt="CineeCatch iOS Cross-Network Encrypted AirSync" width="340" />
  &nbsp;&nbsp;&nbsp;&nbsp;
  <img src="docs/assets/screenshot-ios-ocr.jpg" alt="CineeCatch iOS Offline & AI OCR" width="340" />
</p>

---

## ✨ 核心亮点（中文介绍 · v0.4.0 全面升级）

1. **📋 全类型实时共享剪贴板（复制即粘 · 专属预览区）**
   - **全格式自动识别**：不仅支持纯文本，更全面支持**富文本 (HTML)、截图/内存位图、以及资源管理器中复制的文件**！在一台设备上按 `Ctrl + C`，所有已互联设备自动接收并写入本机系统剪贴板，**无需点发送，直接在另一台设备上按 `Ctrl + V` 即可粘贴！**
   - **专属实时预览与记录分离**：隔空投送台最上方设有「实时共享剪贴板」专属展示区，静默自动同步不刷屏历史列表；需要归档留痕时点击双行宽按钮「推送剪贴板内容」即可强制重推并记入收发记录（记录支持桌面右键或手机长按单条/全部清除）。
2. **🌐 跨网加密口令互联 & SHA-256 零损坏文件快传**
   - **兼容有线 / Wi-Fi / 5G 跨网穿透**：两端输入相同自定义口令即建立 **AES-256-GCM 端到端加密通道**；同网段亦支持局域网满速直连与手机免装扫码页。
   - **100% 字节无损校验**：内置 **SHA-256 端到端完整性校验 + 缺片自动重传 (NACK/ACK) + `.part` 原子落盘**，彻底杜绝跨网弱网下照片灰屏或大文件损坏；支持实时速率、中途取消与一键重试；iOS 支持相册多选照片/视频与相机直拍快传；桌面端支持精准打开文件与选中所在目录。
3. **📸 极速框选截图与智能白板涂鸦**
   - 全局热键 `Alt + S`（默认）冻结屏幕框选截屏，现场标注箭头、矩形、荧光笔、像素马赛克、递增序号标贴 `①②③` 与文字；最近记录支持右键/长按清除。
   - 白板默认采用清爽**点阵画布**（可选方格、纯白、黑板），智能在「选择/马赛克」模式下自动收起调色盘节约空间，14 色居中调色板与笔刷滑杆双排居中排布。
4. **🔍 离线 + AI 混合图转文字 (OCR)**
   - Windows 原生离线毫秒级识别 + 全平台内置 Tesseract WASM 离线双语引擎 + 可选自定义 OpenAI 兼容多模态大模型接口。
5. **🌗 实时预览双语/主题 & 旧款 Intel Mac 原生兼容**
   - 设置中切换**简体中文 / English** 与**深色 / 浅色 / 跟随系统**主题立即实时生效（点取消自动恢复原状）；移动端采用全新蓝紫渐变对焦矢量图标，支持自定义 `CineeCatch` 默认接收子目录；macOS 同时提供 Apple Silicon 通用包与原生兼容 **macOS 10.15+ 旧款 Intel 芯片 (`x64.dmg`)** 的独立签名包。

---

## 🌍 Key Features (English · v0.4.0)

1. **📋 Real-Time Multi-Format Shared Clipboard**
   - Automatically detects and syncs **Plain Text, Rich Text (HTML), Screenshots/Images, and Copied Files** across paired devices. Just copy (`Ctrl + C`) on one device and press `Ctrl + V` directly on another!
   - Features a dedicated **Live Shared Clipboard** zone at the top of the AirSync Workbench (keeping Transfer History clean from silent background syncs) plus a full-width *Push Clipboard Content* force-push button.
2. **🌐 Cross-Network E2EE Room & Lossless SHA-256 File Transfer**
   - Connect across Ethernet, isolated Wi-Fi VLANs, and 5G via a shared passphrase with **AES-256-GCM** encryption.
   - Built-in **SHA-256 checksum verification, missing-chunk NACK retransmission, and atomic `.part` file writes** guarantee 100% corruption-free photo and file delivery, complete with live speed, Cancel/Retry, iOS multi-photo & camera capture, and accurate desktop Open / Open Folder actions.
3. **📸 Instant Screen Capture, Smart Dotted Whiteboard & Hybrid OCR**
   - Press `Alt + S` to snip & annotate; sketch on Dotted (default), Grid, White, or Dark boards with an auto-collapsing centered 14-color palette; extract text via native OS offline OCR, WASM OCR, or AI Vision APIs.
4. **🌗 Live Appearance Preview & Legacy Intel Mac (10.15+) Support**
   - Instant live preview for *中文 / English* and *Dark / Light / System* themes (with automatic rollback on Cancel), right-click / long-press history cleanup, vector SVG mobile focus icon, customizable `CineeCatch` save folder on mobile & desktop, and native macOS 10.15+ Intel `x86_64` support without `ScreenCaptureKit` dependencies.

---

## 📦 下载与安装指南 / Download & Installation

请前往 [**GitHub Releases 页面**](https://github.com/StrilenLiu/CineeCatch/releases) 下载最新 `v0.4.0` 各平台安装包：

| 平台 / Platform | 安装包产物 / Package | 说明 / Notes |
| :--- | :--- | :--- |
| **Windows 10 / 11** | `CineeCatch_0.4.0_x64-setup.exe` / `.msi` | 双击一键安装，默认关闭最小化至系统托盘 |
| **macOS (Apple Silicon & Universal)** | `CineeCatch_0.4.0_universal.dmg` | 适用于 M1/M2/M3/M4 芯片 Mac |
| **macOS (Intel 旧系统兼容专版)** | `CineeCatch_0.4.0_x64.dmg` | 专为 Intel 芯片 Mac 构建（原生兼容 macOS 10.15+，已内置 Ad-hoc 签名；首次打开如遇安全提示请在访达右键图标点「打开」） |
| **Linux (x86_64)** | `.deb` / `.rpm` / `.AppImage` | 支持 Ubuntu / Debian / Fedora 等主流发行版 |
| **iOS (iPhone / iPad)** | `CineeCatch_0.4.0_ios_unsigned.ipa` | 用 [Sideloadly](https://sideloadly.io/) / AltStore 自签名安装；建议在系统「设置 → CineeCatch → 从其他 App 粘贴」设为**允许**，同步剪贴板时保持前台运行；接收文件位于「文件 App → 我的 iPhone → CineeCatch」 |
| **Android** | `CineeCatch_0.4.0_android_arm64.apk` | 手机直接安装运行，同步剪贴板时请切至前台 |

---

## ⌨️ 常用快捷键 / Keyboard Shortcuts

| 快捷键 / Shortcut | 功能说明 / Action |
| :--- | :--- |
| `Alt + S` | 全局呼出框选截图（默认，可在设置中更改 / Customizable global snip hotkey） |
| `Enter` / 双击选区 | 完成框选截图并写入内存剪贴板 / Finish capture & copy to clipboard |
| `Esc` / 鼠标右键 | 重置当前选区或退出截屏遮罩 / Reset selection or exit capture overlay |
| `Ctrl + S` | 将当前截图另存为本地图片文件 / Save captured image to disk |
| `Ctrl + V` | 在软件内直接粘贴内存剪贴板图像 / Paste clipboard image into active tab |
| `Ctrl + Z` / `Ctrl + Y` | 白板与标注多级撤销 / 重做 / Undo & Redo annotations |

---

## ☕ 支持作者 / Buy Me a Coffee (Donate)

如果 **CineeCatch（妙捕）** 为你的日常办公、研发或创作提升了效率，欢迎扫码请作者喝杯咖啡！  
**支持作者 Buy me a Coffee！自愿选取金额！**  
*If CineeCatch saves you time and boosts your workflow, feel free to scan the Alipay QR code below to **Buy me a Coffee! Any voluntary amount is warmly appreciated!*** ❤️

<p align="center">
  <img src="docs/assets/donate-alipay.jpg" alt="Alipay Donation QR - Buy me a Coffee" width="280" />
</p>

---

## 👨‍💻 作者与开源许可 / Author & License

- **软件名称 / App**: CineeCatch（妙捕）
- **作者 / Author**: **Strilen Liu**
- **联系邮箱 / Email**: [vfx@Strilen.com](mailto:vfx@strilen.com)
- **个人主页 / Website**: [www.Strilen.com](http://www.strilen.com/)
- **开源协议 / License**: 本项目基于 [**GNU General Public License v3.0 (GPL-3.0)**](./LICENSE) 免费开源发布。

<p align="center">
  © 2026 Strilen Liu. All rights reserved.
</p>
