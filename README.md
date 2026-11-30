# CineeCatch · 妙捕

<p align="center">
  <strong>轻量跨平台屏幕截图 · 白板涂鸦标注 · 离线/AI 混合图转文 · 局域网 P2P 隔空剪贴板与文件快传</strong>
</p>

<p align="center">
  支持平台：Windows · macOS · Linux · Android · iOS
</p>

---

## ✨ 核心特性 (Key Features)

1. **📸 极速屏幕截图与内存复制粘贴 (Screen Capture & Memory Clipboard)**
   - **全局快捷键呼出**：桌面端常驻系统托盘，随时按下 `Alt + S` 冻结屏幕框选截图，支持多显示器选择与自动隐藏主窗口。
   - **截图即标**：框选后可直接在选区内绘制矩形、椭圆、箭头、画笔、荧光笔、**像素级马赛克脱敏**、**自动递增序号标贴 (①②③)** 及文字批注。
   - **内存剪贴板无缝读写**：双击或按 `Enter` 直接将截图以无损位图写入系统内存剪贴板（在微信、飞书、Word、浏览器直接 `Ctrl + V` 粘贴），亦支持 `Ctrl + V` 从剪贴板反向导入图像，或保存为 `PNG / JPEG / WebP` 文件。

2. **🎨 双模白板与涂鸦工作台 (Whiteboard & Annotation Studio)**
   - **截图精修模式**：从截图或剪贴板一键转入完整画布，支持对象选中拖拽移动、多级撤销/重做 (`Ctrl+Z` / `Ctrl+Y`)。
   - **独立白板模式**：内置**纯白、工程方格、手账点阵、深邃黑板**四种画布背景，兼容鼠标、触控板、手写笔与移动端触屏手绘。

3. **🔍 离线优先 + AI 增强双模图转文字 (Hybrid Image-to-Text OCR)**
   - **系统原生极速离线引擎**：Windows 端直接调用 `Windows.Media.Ocr`，零联网毫秒级提取中英文排版并智能清理中文字符间距。
   - **跨平台内置离线引擎**：内置 `Tesseract.js` WASM 中英双语引擎，在 macOS / Linux / Android / iOS 断网环境下均可离线识别。
   - **可选 AI 视觉大模型接口**：支持自定义配置任意 OpenAI 兼容视觉接口（如 GPT-4o、Gemini、Qwen-VL 或本地 Ollama 多模态模型），应对复杂表格与手写体。

4. **📡 局域网 P2P 隔空剪贴板与大文件快传 (LAN P2P Shared Clipboard & File Drop)**
   - **纯本地去中心化架构**：类似 LocalSend，基于 UDP 多播/广播零配置自动发现同一局域网下的电脑与手机客户端，同时支持手动 `IP:端口` 直连（穿透路由器 AP 隔离或配合 Tailscale/WireGuard 组网）。
   - **隔空复制粘贴**：一键将本机文本或**内存截图位图**直接打入其他设备的系统剪贴板，支持可选 PIN 码安全验证与后台剪贴板自动同步。
   - **流式大文件直传**：基于 Rust `axum` + `tokio` 异步零拷贝分块流式传输，跑满局域网带宽传输大体积视频与压缩包，内存占用极低。

---

## 🛠️ 技术栈架构 (Tech Stack)

| 层级 | 技术选型 | 说明 |
| :--- | :--- | :--- |
| **跨端底座** | **Tauri v2** | 一套工程覆盖 Windows / macOS / Linux / Android / iOS，安装包仅 ~10MB |
| **系统后端** | **Rust** (`xcap`, `arboard`, `axum`, `tokio`, `windows`) | 原生多屏捕获、RGBA 内存剪贴板、系统离线 OCR、UDP 多播发现与异步文件流传输 |
| **交互前端** | **React 19 + TypeScript + Vite 6** | 响应式桌面侧栏 / 移动底部导航自适应布局 |
| **图形与离线 OCR** | **HTML5 Canvas 2D Engine + Tesseract WASM** | 60fps 矢量+像素混合涂鸦引擎（含实时马赛克）与跨平台离线识别 |
| **持续集成** | **GitHub Actions** | 云端自动构建五端产物（`.msi`/`.exe`, Universal `.dmg`, `.deb`/`.AppImage`, `.apk`, iOS 编译校验） |

---

## 🚀 本地开发与构建指南 (Development & Build)

### 环境要求
- **Node.js** >= 20
- **Rust** >= 1.80 (`rustup`)
- 对应平台系统依赖（Windows 需 WebView2 与 VS C++ Build Tools；macOS 需 Xcode Command Line Tools；Linux 需 `libwebkit2gtk-4.1-dev` 等）

### 快速启动（桌面端）

```bash
# 1. 安装前端依赖
npm install

# 2. 启动开发模式（热重载）
npm run tauri dev

# 3. 打包当前桌面平台生产安装包
npm run tauri build
```

### 移动端构建（Android / iOS）

```bash
# Android (需配置 ANDROID_HOME 与 NDK_HOME)
npx tauri android init
npx tauri android dev
npx tauri android build --apk true

# iOS (需在 macOS + Xcode 环境下运行)
npx tauri ios init
npx tauri ios dev
```

---

## 📄 开源协议 (License)

本项目基于 [MIT License](./LICENSE) 开源发布。
