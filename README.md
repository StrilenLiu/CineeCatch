# CineeCatch 妙捕

![version](https://img.shields.io/badge/version-v0.46.0-3ba58d)
![license](https://img.shields.io/badge/license-GPL--3.0-2b7de9)
![platform](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20iOS%20%7C%20Android-7a7f87)
![export](https://img.shields.io/badge/export-PNG%20%7C%20JPG%20%7C%20WebP%20%7C%20TXT-6cc644)
![lang](https://img.shields.io/badge/lang-%E4%B8%AD%E6%96%87%20%7C%20English-d97724)

**简洁、极速的跨平台屏幕截图、点阵白板涂鸦、离线/AI 图转文字 (OCR) 与多类型实时共享剪贴板 / 隔空快传工具，中文名「CineeCatch 妙捕」，并正式推出专注隔空快传的衍生轻量化姐妹产品「CineeDrop 妙传」。当前版本：v0.46.0。**  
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

## ✨ 核心亮点（中文介绍 · v0.46.0 全面升级）

1. **⚡ BitTorrent / 迅雷级断点续传 & 自适应防卡死文件快传（v0.6.0 核心引擎）**
   - **磁盘分片真断点续传 + AIMD 拥塞控制**：采用确定性文件指纹 + 16KB 安全分片 + 磁盘 `.cineecatch_resume` 位图缓存，弱网断线或点击重试直接从断点继续，不再从 0% 重头传；同时通过跨网信令自动探测对方局域网 IP，支持同网段自动升级 HTTP 满速直传。
   - **完整控制 & 批量单条合并记录**：支持传输中随时**暂停、继续、重试、停止**与**重传一次**；多文件/文件夹批量传输合并为单条记录，点击「打开 / 打开目录」弹出多文件与「打开所有文件 / 打开所有目录」菜单。
2. **📸 专业级无闪黑智能捕捉截屏（v0.6.0 重写）**
   - **零黑屏闪烁 + 自动捕捉**：先绘制冻屏再显示窗口；鼠标移动自动精准捕捉**程序整窗、标题栏、子控件/元素、任务栏、整屏**；支持随时**拖拽移动选区**与**四角四边 8 锚点自由缩放**；拖拽任意角边实时弹出 **12× 像素级放大镜**，精确测量像素尺寸、坐标与 HEX/RGB 色值。
3. **📋 零锁全类型实时共享剪贴板 & 桌面分区拖拽快传**
   - 零锁 Win32 `GetClipboardSequenceNumber` 监听不干扰系统复制粘贴；设备勾选/取消状态永久记忆（勾选彩色同步 / 取消灰白暂停）；拖动图片文件至实时共享剪贴板自动解码图像内容写入剪贴板；支持「软件设置」内查看与导出运行诊断日志。
4. **📱 移动端「用其他应用打开」& 树莓派 ARM64 Linux 原生支持**
   - iOS / Android 注册系统分享打开入口（微信等 App 可直接选择 CineeCatch 发送）；新增 **Linux ARM64 (`.deb` / `.AppImage`)** 原生构建，直接适配树莓派 Raspberry Pi OS / Raspbian 64 位系统！

---

## 🌍 Key Features (English · v0.9.0)

1. **⚡ BitTorrent / Thunder-Style Breakpoint Resume & AIMD Transfer Engine**
   - Deterministic file IDs + disk piece caching + 16 KB AIMD congestion control eliminate mid-transfer stalls and resume right from received pieces on retry, plus automatic LAN HTTP fast-path upgrade via Cloud Presence IP probing.
2. **📸 Pro Zero-Flash Smart-Snap Screen Capture**
   - Instant flicker-free screen freeze with automatic snapping to windows, titlebars, UI controls, taskbar & fullscreen, movable 8-handle resizable selection, and a 12× pixel-level magnifier loupe with coordinates & HEX/RGB color picker.
3. **📋 Zero-Lock Multi-Format Live Shared Clipboard, Persistent Sync Toggles & Logs**
   - Persistently remembers checked (color) vs. unchecked (grayscale) peers; dropping an image file onto Live Clipboard decodes image pixels directly into OS clipboard; built-in Diagnostic Logs viewer & exporter in Settings.
4. **📱 Mobile "Open With CineeCatch" & Raspberry Pi ARM64 Linux Support**
   - Share files directly from WeChat/other apps on iOS/Android; native **Linux ARM64 (`aarch64`)** `.deb` and `.AppImage` builds for Raspberry Pi 3/4/5 (Raspbian 64-bit).

---

## 📦 下载与安装指南 / Download & Installation

请前往 [**GitHub Releases 页面**](https://github.com/StrilenLiu/CineeCatch/releases) 下载最新 `v0.9.0` 各平台安装包：

| 平台 / Platform | 安装包产物 / Package | 说明 / Notes |
| :--- | :--- | :--- |
| **Windows 10 / 11** | `CineeCatch_0.9.0_x64-setup.exe` / `.msi` | 双击一键安装，支持拖拽文件/文件夹直传、指定目标目录标签与无闪黑智能捕捉截屏 |
| **macOS (Apple Silicon & Universal)** | `CineeCatch_0.9.0_universal.dmg` | 适用于 M1/M2/M3/M4 芯片 Mac（无虚拟屏切换、支持窗口吸附） |
| **macOS (Intel 旧系统兼容专版)** | `CineeCatch_0.9.0_x64.dmg` | 专为 Intel 芯片 Mac 构建（原生兼容 macOS 10.15+，已内置 Ad-hoc 签名） |
| **Linux (PC x86_64)** | `CineeCatch_0.9.0_amd64.deb` / `.AppImage` | 适用于 x86_64 架构 Ubuntu / Debian / Fedora 等 PC 发行版 |
| **Linux (树莓派 ARM64 / Raspbian)** | `CineeCatch_0.9.0_arm64.deb` / `aarch64.AppImage` | 专为树莓派 Raspberry Pi 3/4/5 (64位 Raspbian / Raspberry Pi OS) 与 ARM64 开发板原生编译 |
| **iOS (iPhone / iPad)** | `CineeCatch_0.9.0_ios_unsigned.ipa` | 用 [Sideloadly](https://sideloadly.io/) / AltStore 自签名安装，支持微信「用其他应用打开 → CineeCatch」自动快传 |
| **Android** | `CineeCatch_0.9.0_android_arm64.apk` | 手机直接安装运行，支持系统分享/其他应用打开直传 |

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
