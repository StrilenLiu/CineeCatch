# CineeCatch （妙捕）

![version](https://img.shields.io/badge/version-v0.3.0-3ba58d)
![license](https://img.shields.io/badge/license-GPL--3.0-2b7de9)
![platform](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20iOS%20%7C%20Android-7a7f87)
![export](https://img.shields.io/badge/export-PNG%20%7C%20JPG%20%7C%20WebP%20%7C%20TXT-6cc644)
![lang](https://img.shields.io/badge/lang-%E4%B8%AD%E6%96%87%20%7C%20English-d97724)

**简洁、极速的跨平台屏幕截图、白板涂鸦、离线/AI 图转文字 (OCR) 与跨网隔空快传工具，中文名「妙捕」。当前版本：v0.3.0。**  
*A sleek, lightweight cross-platform Screen Capture, Whiteboard & Markup, Hybrid Offline/AI OCR, and Zero-Click Cross-Network Clipboard & File AirSync utility.*

> **核心标签 / Tags**：`隔空投递` · `隔空快传` · `投递` · `快传` · `简洁` · `截图` · `图转文字` · `涂鸦` · `白板` · `跨平台快传` · `跨屏台快传` · `共享剪贴板` · `Screen Capture` · `Whiteboard` · `Offline OCR` · `Cross-Platform AirDrop`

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

## ✨ 核心亮点（中文介绍）

1. **📸 极速框选截图与内存直粘**
   - 全局快捷键 `Alt + S`（可在设置中自定义）毫秒级冻结屏幕框选截屏，现场添加箭头、矩形、荧光笔、像素级马赛克、自动递增序号标贴 `①②③` 与文字批注。
   - 按 `Enter` 或双击选区直接写入系统内存剪贴板，在微信、飞书、文档或设计软件中直接 `Ctrl + V` 粘贴，支持导出 `PNG / JPG / WebP`。
2. **🎨 双模白板涂鸦画布**
   - 既可将任意截图送入画布进行可拖拽矢量化二次编辑，也可切换**纯白、方格、点阵、黑板**四种独立画布自由手绘创作，全面适配桌面键鼠与 iOS / Android 触屏顺畅滑动。
3. **🔍 离线 + AI 混合图转文字 (OCR)**
   - Windows 端调用系统原生离线引擎毫秒级提取中英文（零体积膨胀、无需联网）；全平台内置 Tesseract WASM 离线识别，并支持接入任意 OpenAI 兼容多模态大模型接口。
4. **🌐 跨网加密口令互联 & 复制即粘（隔空快传 / 隔空投递）**
   - **无视网段隔离**：即便台式机插公司有线网、iPhone 连隔离 Wi-Fi 或 5G 流量，两端输入相同自定义口令即可建立 **AES-256-GCM 端到端加密通道**；同网段亦支持局域网满速直连与手机免安装扫码页。
   - **复制文字无感自动同步**：在一台设备上按 `Ctrl + C` 复制文字，已配对的两台或多台设备自动同步写入内存剪贴板，**无需点发送，直接在另一台设备上按 `Ctrl + V` 即可粘贴！**
   - **高速二进制传文件 + 取消/重试**：零 Base64 损耗的 256KB 并发加密分片流式传输，实时显示传输速率，支持中途取消与断线一键重试；iOS 端支持**直接多选相册照片/视频**及**调用相机拍照即传**；桌面端接收记录支持一键**打开文件**与**打开所在目录**。
5. **🌗 中英双语、深浅主题与全平台覆盖**
   - 内置**简体中文 / English** 实时切换、**深色 / 浅色 / 跟随系统**三套主题与极窄统一滚动条，支持自定义点击关闭按钮时「最小化到系统托盘」或「直接退出程序」，并专门提供兼容旧款 **macOS 10.15+ Intel 芯片 (`x86_64`)** 的独立安装包。

---

## 🌍 Key Features (English)

1. **📸 Instant Screen Snip & Memory Clipboard**
   - Press `Alt + S` (customizable) to freeze & snip any screen region, annotate on the fly with rectangles, arrows, markers, pixel mosaic, auto-numbering step badges (`①②③`), and text, then press `Enter` to copy straight into system memory clipboard for instant `Ctrl + V` pasting.
2. **🎨 Dual-Mode Whiteboard Studio**
   - Edit captured screenshots with movable vector shapes or sketch freely on **White, Grid, Dotted, or Dark** boards across desktop and mobile touchscreens.
3. **🔍 Hybrid Offline & AI Vision OCR**
   - Combines zero-bloat native Windows Media Offline OCR, cross-platform Tesseract WASM offline OCR, and optional OpenAI-compatible Vision API integration.
4. **🌐 Cross-Network E2EE AirSync & Zero-Click Clipboard**
   - **Bypass VLAN & 5G Isolation**: Enter the same secret passphrase on your PC and phone to establish an **AES-256-GCM end-to-end encrypted** channel across isolated corporate Ethernet, Wi-Fi, or cellular networks—alongside full-speed LAN P2P and a zero-install Wi-Fi QR web portal.
   - **Zero-Click Text Clipboard Sync**: Simply copy text (`Ctrl + C`) on one device and press `Ctrl + V` directly on any paired device—no need to click Send!
   - **High-Speed Binary File Streaming**: 256KB raw binary encrypted chunks with live transfer speed, mid-transfer **Cancel** & **1-click Retry**, iOS **multi-photo/video library picker & direct Camera capture**, plus desktop **Open** & **Open Folder** shortcuts.
5. **🌗 Bilingual UI, Themes & Legacy Intel Mac Support**
   - Live **中文 / English** switching, **Dark / Light / Follow System** themes, configurable tray close behavior, and dedicated builds for both Apple Silicon / Universal and legacy **Intel (`x86_64`, macOS 10.15+)** Macs.

---

## 📦 下载与安装指南 / Download & Installation

请前往 [**GitHub Releases 页面**](https://github.com/StrilenLiu/CineeCatch/releases) 下载最新 `v0.3.0` 各平台安装包：

| 平台 / Platform | 安装包产物 / Package | 说明 / Notes |
| :--- | :--- | :--- |
| **Windows 10 / 11** | `CineeCatch_0.3.0_x64-setup.exe` / `.msi` | 双击一键安装，常驻系统托盘 |
| **macOS (Apple Silicon & Universal)** | `CineeCatch_0.3.0_universal.dmg` | 适用于 M1/M2/M3/M4 及新系统 Mac |
| **macOS (Intel 旧系统兼容版)** | `CineeCatch_0.3.0_x64.dmg` | 专为 Intel 芯片 Mac 编译，兼容 macOS 10.15 Catalina 及以上版本 |
| **Linux (x86_64)** | `.deb` / `.rpm` / `.AppImage` | 支持 Ubuntu / Debian / Fedora 等主流发行版 |
| **iOS (iPhone / iPad)** | `CineeCatch_0.3.0_ios_unsigned.ipa` | 使用 [Sideloadly](https://sideloadly.io/) 或 AltStore 输入 Apple ID 免费自签名安装（需开启开发者模式）；接收文件位于系统「文件 App → 我的 iPhone → CineeCatch → Received」 |
| **Android** | `CineeCatch_0.3.0_android_arm64.apk` | 手机直接下载安装即可运行 |

---

## ⌨️ 常用快捷键 / Keyboard Shortcuts

| 快捷键 / Shortcut | 功能说明 / Action |
| :--- | :--- |
| `Alt + S` | 全局呼出框选截图（可在软件设置中更改 / Customizable global snip hotkey） |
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
