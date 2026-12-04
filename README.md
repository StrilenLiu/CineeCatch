# CineeCatch 妙捕

![version](https://img.shields.io/badge/version-v0.5.0-3ba58d)
![license](https://img.shields.io/badge/license-GPL--3.0-2b7de9)
![platform](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20iOS%20%7C%20Android-7a7f87)
![export](https://img.shields.io/badge/export-PNG%20%7C%20JPG%20%7C%20WebP%20%7C%20TXT-6cc644)
![lang](https://img.shields.io/badge/lang-%E4%B8%AD%E6%96%87%20%7C%20English-d97724)

**简洁、极速的跨平台屏幕截图、点阵白板涂鸦、离线/AI 图转文字 (OCR) 与多类型实时共享剪贴板 / 隔空快传工具，中文名「妙捕」。当前版本：v0.5.0。**  
*A sleek, lightweight cross-platform Screen Capture, Whiteboard & Markup, Hybrid Offline/AI OCR, and Real-Time Multi-Format Shared Clipboard & Lossless File AirSync utility.*

> **核心标签 / Tags**：`实时共享` · `共享剪贴板` · `跨设备剪贴板` · `隔空投递` · `隔空快传` · `拖拽快传` · `微信文件互传` · `投递` · `快传` · `简洁` · `截图` · `图转文字` · `涂鸦` · `白板` · `跨平台快传` · `跨屏台快传` · `Real-Time Sync` · `Shared Clipboard` · `Cross-Device Clipboard` · `Drag and Drop Transfer` · `Screen Capture` · `Whiteboard` · `Offline OCR`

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

## ✨ 核心亮点（中文介绍 · v0.5.0 全面升级）

1. **⚡ 高速防卡死文件快传 & 完整传输控制（v0.5.0 重构）**
   - **滑动窗口选择重传 (ARQ) + 同局域网自动满速升级**：跨网传输全面升级为 48KB 滑动窗口协议与 SHA-256 端到端校验，彻底消除传一半卡死问题；若目标设备同处局域网则自动切换 HTTP 满速直传。
   - **完整控制 & 批量单条合并记录**：支持传输中随时**暂停、继续、重试、停止**及一键**重传一次**；一次发送多个文件或整个文件夹在历史记录中合并为**单条记录**，点击「打开 / 打开目录」弹出多文件列表及「打开所有文件 / 打开所有目录」菜单。
2. **📋 零锁全类型实时共享剪贴板 & 桌面分区拖拽快传**
   - **零锁 Win32 剪贴板监听**：采用 `GetClipboardSequenceNumber` 无锁检测，彻底杜绝后台监听干扰系统复制粘贴；支持**纯文本、富文本 (HTML)、截图/图像与文件**跨端自动同步。
   - **顶栏彩色/灰白同步开关 & 分区拖拽**：连接配置统一收纳至「软件设置」，主界面顶部展示已连接设备——**勾选彩色（自动同步剪贴板）/ 取消灰白（暂停同步）**；桌面端支持直接拖拽文件/文件夹到指定设备、实时共享剪贴板（等同 `Ctrl+C`）或发送按钮即刻传输。
3. **📱 移动端「用其他应用打开」直传 & 保存目录选择器**
   - iOS / Android 注册系统文档与分享打开入口，在微信等 App 中点击「用其他应用打开」即可选择 **CineeCatch** 直接跳转发送；移动端设置新增「保存目录」选择器；统一导出/保存文件命名规范为 `CineeCatch 类型 YYYY-MM-DD HHMM.ext`。
4. **📸 极速框选截图、智能点阵白板与离线/AI 混合 OCR**
   - 全局热键 `Alt + S` 冻结框选截屏并现场标注；默认点阵画布、智能收起调色盘；Windows 原生离线 OCR + 跨平台 WASM 离线 + 自定义 AI 视觉接口。
5. **🌗 实时预览双语/主题 & 旧款 Intel Mac 原生兼容**
   - 支持简体中文 / English 与深色 / 浅色 / 跟随系统实时预览；原生兼容 **macOS 10.15+ 旧款 Intel 芯片 (`x64.dmg`)** 与 Apple Silicon 通用包。

---

## 🌍 Key Features (English · v0.5.0)

1. **⚡ Non-Stalling Sliding-Window ARQ File Transfer & Full Controls**
   - Upgraded cross-network transfers to 48 KB sliding-window selective-repeat ARQ + SHA-256 verification with automatic same-LAN gigabit HTTP upgrade, plus instant **Pause, Resume, Retry, Stop, and Resend**.
   - Multi-file and folder sends collapse into a **single Transfer History row** with popup menus for individual files or **Open All Files / Open All Folders**.
2. **📋 Zero-Lock Multi-Format Live Shared Clipboard & Desktop Zone Drag-and-Drop**
   - Uses zero-lock Win32 `GetClipboardSequenceNumber()` so background sync never blocks OS copy/paste; syncs **Plain Text, Rich Text, Images, and Files** automatically to **checked (color)** peers while skipping **unchecked (grayscale)** peers.
   - Drag & drop files/folders onto a specific peer card, the Live Shared Clipboard zone (`Ctrl+C`), or the Send Files button.
3. **📱 Mobile "Open With CineeCatch" & Save Folder Picker**
   - Registered iOS `CFBundleDocumentTypes` & Android `ACTION_SEND` / `ACTION_VIEW` intents so you can share files directly from WeChat or other apps into CineeCatch; standardized filenames to `CineeCatch <Type> YYYY-MM-DD HHMM.<ext>`.
4. **📸 Instant Screen Capture, Smart Dotted Whiteboard, Hybrid OCR & Legacy Intel Mac (10.15+)**
   - Press `Alt + S` to snip & annotate; sketch on Dotted/Grid/White/Dark boards; extract text offline or via AI Vision; full native macOS 10.15+ Intel `x86_64` & Apple Silicon support.

---

## 📦 下载与安装指南 / Download & Installation

请前往 [**GitHub Releases 页面**](https://github.com/StrilenLiu/CineeCatch/releases) 下载最新 `v0.5.0` 各平台安装包：

| 平台 / Platform | 安装包产物 / Package | 说明 / Notes |
| :--- | :--- | :--- |
| **Windows 10 / 11** | `CineeCatch_0.5.0_x64-setup.exe` / `.msi` | 双击一键安装，支持拖拽文件/文件夹直传，默认关闭最小化至系统托盘 |
| **macOS (Apple Silicon & Universal)** | `CineeCatch_0.5.0_universal.dmg` | 适用于 M1/M2/M3/M4 芯片 Mac |
| **macOS (Intel 旧系统兼容专版)** | `CineeCatch_0.5.0_x64.dmg` | 专为 Intel 芯片 Mac 构建（原生兼容 macOS 10.15+，已内置 Ad-hoc 签名；首次打开如遇安全提示请在访达右键图标点「打开」） |
| **Linux (x86_64)** | `.deb` / `.rpm` / `.AppImage` | 支持 Ubuntu / Debian / Fedora 等主流发行版 |
| **iOS (iPhone / iPad)** | `CineeCatch_0.5.0_ios_unsigned.ipa` | 用 [Sideloadly](https://sideloadly.io/) / AltStore 自签名安装；支持在微信等 App 点「用其他应用打开 → CineeCatch」直传；建议在系统「设置 → CineeCatch → 从其他 App 粘贴」设为**允许** |
| **Android** | `CineeCatch_0.5.0_android_arm64.apk` | 手机直接安装运行，支持系统分享/其他应用打开直传 |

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

如果 **CineeCatch 妙捕** 为你的日常办公、研发或创作提升了效率，欢迎扫码请作者喝杯咖啡！  
**支持作者 Buy me a Coffee！自愿选取金额！**  
*If CineeCatch saves you time and boosts your workflow, feel free to scan the Alipay QR code below to **Buy me a Coffee! Any voluntary amount is warmly appreciated!*** ❤️

<p align="center">
  <img src="docs/assets/donate-alipay.jpg" alt="Alipay Donation QR - Buy me a Coffee" width="280" />
</p>

---

## 👨‍💻 作者与开源许可 / Author & License

- **软件名称 / App**: CineeCatch 妙捕
- **作者 / Author**: **Strilen Liu**
- **联系邮箱 / Email**: [vfx@Strilen.com](mailto:vfx@strilen.com)
- **个人主页 / Website**: [www.Strilen.com](http://www.strilen.com/)
- **开源协议 / License**: 本项目基于 [**GNU General Public License v3.0 (GPL-3.0)**](./LICENSE) 免费开源发布。

<p align="center">
  © 2026 Strilen Liu. All rights reserved.
</p>
