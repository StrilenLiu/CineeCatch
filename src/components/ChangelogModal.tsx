import React, { useEffect } from "react";
import { createPortal } from "react-dom";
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
            <History size={18} className="accent-icon" />{" "}
            {lang === "zh" ? "更新日志" : "Change Log"}
          </h3>
          <button className="btn btn-sm btn-ghost" onClick={onClose}>
            <X size={17} />
          </button>
        </div>

        <div className="doc-modal-body">
          {lang === "zh" ? (
            <>
              <section className="doc-block">
                <h4>🚀 v0.50.0（当前版本 · 2027-01）</h4>
                <ul>
                  <li>
                    <strong>全新安装及升级新版首次启动强制显示主界面</strong>：新增 <code>last_launched_version</code> 首次启动检测机制——无论是全新安装还是覆盖升级新版，第一次启动都会跳过「开启自动隐藏」并将主窗口立即前置显示与聚焦；后续常规启动仍正常遵循您的隐藏偏好，同时修复 CineeCatch 与 CineeDrop 共用开机自启注册项冲突的问题。
                  </li>
                  <li>
                    <strong>GitHub Actions macOS / iOS 四阶段多池自动排队与容错切换流水线</strong>：封装独立幂等构建动作（<code>.github/actions/build-apple</code>），遇 ARM64 算力池拥堵排队超时自动按 <code>macos-15 → macos-15-intel（独立 x64 池）→ macos-26 → 120 秒冷却重排</code> 无缝切换重试，并自带已上传产物检测与 <code>apple_only</code> 单独补跑开关，彻底解决 macOS / iOS 经常排队失败的问题。
                  </li>
                  <li>
                    <strong>修复 CineeDrop iOS 版顶部状态栏/信号栏遮挡</strong>：修正 <code>.app-flavor-drop .mobile-top-header</code> 覆盖 <code>env(safe-area-inset-top)</code> 的样式优先级问题，顶部标题栏与信号/时间/电量安全区完整避让，与 CineeCatch iOS 版保持一致。
                  </li>
                  <li>
                    <strong>大幅放宽桌面版窗口最小宽度限制</strong>：将 CineeCatch 与 CineeDrop 桌面端窗口最小尺寸统一放宽至 <code>380 × 480</code>（原 <code>820 × 580</code> / <code>720 × 560</code>），支持自由拉窄为侧边便携竖条形态，且窄窗下顶栏按钮自动优雅适配不裁切。
                  </li>
                  <li>
                    <strong>统一双产品设置窗跨网口令输入框同源满宽排版</strong>：移除历史残留的 <code>215px</code> 固定宽度限制，CineeCatch 与 CineeDrop 共用 100% 同源弹性宽度样式，空间充裕时口令框自动尽可能铺满至按钮左侧，小屏自动切回整行排布。
                  </li>
                  <li>
                    <strong>CineeDrop 桌面版右上角工具栏统一为等宽胶囊按钮</strong>：将桌面端右上角「使用说明」「更新日志」「软件设置」三个入口统一为等宽等高的三列胶囊按钮风格，视觉更齐整利落。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.49.0</h4>
                <ul>
                  <li>
                    <strong>发送方与接收方严格同步（根治多文件/多设备单边进度条与小文件卡顿）</strong>：① 彻底扩展 <code>TransferStatusSync</code> 双向实时协议，携带文件名、字节数、百分比、批次序号（<code>batch_index/batch_total</code>）与取消/报错状态，即使在通道协商初期或 <code>≤ 128 KB</code> 小文件应急通道下，接收方也会在 0 毫秒同步渲染与发送方完全一致的文件进度与底部总进度条；② 修复小文件（1~4 分片）在多设备并发时因 QoS 0 丢包及 <code>is_final_win</code> 超时未补发 <code>ChunkStart</code> 与数据分片导致 60 秒卡 0% 的根因——小文件与重传全部升级为 <strong>QoS 1</strong> 可靠投递，超时立即自愈补发，接收端缺失 <code>ChunkStart</code> 也会即时回执触发毫秒级补发；③ 局域网直传收发双方同步立即发出 0% 起始进度并强化中断联动清理，批次跨文件衔接容错延至 45 秒，彻底消除“一方还在传、另一方无进度”的割裂感。
                  </li>
                  <li>
                    <strong>彻底修复 Windows 11 发送/接收文件完成后无系统通知横幅</strong>：针对非打包 Win32 应用在 Win11 下直接调用 WinRT <code>ToastNotificationManager</code> 易被静默吞掉的问题，改用原生可复用 <code>HWND_MESSAGE + Shell_NotifyIconW</code> 气泡通知引擎（带真实应用图标，通知结束后自动销毁无残留托盘图标，并自动按 <code>CineeCatch 妙捕</code> / <code>CineeDrop 妙传</code> 区分品牌与 AUMID），同时修复多文件批次按 <code>batch_total</code> 汇总，整批完成后精准弹出一次系统通知。
                  </li>
                  <li>
                    <strong>精调 CineeDrop 妙传配色体系</strong>：移除上版偏花的亮黄绿/高饱和翠绿，改用更精致、微偏翠绿的青绿（<code>#14d4b0</code>）至青蓝、深蓝过渡用于彩色流动边框、进度条与虚线框；主功能蓝色按钮精简为纯粹扁平的青绿→青蓝两段微渐变（<code>#17c8be → #0ea5e9</code>），质感更清爽利落。
                  </li>
                  <li>
                    <strong>统一同组方形按钮等宽对齐</strong>：将内置统一文件浏览器底部的「取消」与「确认添加」按钮改为严格等宽等高双列网格，同步补齐局域网扫码弹窗底部三按钮等宽布局。
                  </li>
                  <li>
                    <strong>彻底修复 iOS 应用桌面图标白边问题</strong>：将 CineeCatch 与 CineeDrop 全套 18 种尺寸的 iOS AppIcon 重新从无透明满幅母图渲染为纯不透明 RGB 满铺 PNG（清除原先 52px 桌面圆角留白），让 iOS 系统直接裁切出边缘无缝的原生圆角图标。
                  </li>
                  <li>
                    <strong>精简 iOS「对方接收保存目录」重复授权入口并新增「iCloud云盘文档目录授权」</strong>：删除主界面「对方接收保存目录」右侧与设置窗重复的 iCloud 授权按钮；在「软件设置」的「iCloud云盘下载目录授权」下方新增「iCloud云盘文档目录授权」，一次授权即可让 iOS「默认目录」与文稿传输静默直存至 <code>iCloud 云盘 → 文稿</code>。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.48.0</h4>
                <ul>
                  <li>
                    <strong>新增桌面端「文件选择浏览器」切换选项（内置统一浏览器 / 系统原生浏览器 · 方案 B）</strong>：在「软件设置」中新增可切换参数并附详细悬停说明及使用文档——选择「内置统一浏览器」（Win/Linux 默认）可同窗混选文件与文件夹；选择「系统原生浏览器」（macOS 默认）时，macOS 直接呼出原生 Finder 混选窗，Windows / Linux 因系统弹窗限制点击按钮将弹出「选择文件 / 选择文件夹」两项快捷菜单分别直达系统原生浏览器。
                  </li>
                  <li>
                    <strong>彻底修复激活设备框彩色边框停止流动的 CSS 级联根因</strong>：定位并移除旧样式中 <code>.peer-item.mutual-flowing</code> 残留的 <code>background: rgba(...) !important</code> 简写声明（该声明隐式展开为 <code>background-position: 0% 0% !important</code> 并在 CSS 级联优先级上冻结了 <code>@keyframes</code> 动画），激活设备框重新恢复四边均匀、平滑连续的流动渐变效果。
                  </li>
                  <li>
                    <strong>扩展 CineeDrop 妙传渐变色域</strong>：在原青绿—青蓝—蓝—深蓝配色两端各延伸一组渐变——青绿端增加清新翠绿与黄绿（<code>#65e27a → #22d39b</code>），深蓝端增加稳重深邃的偏蓝紫色（<code>#4353e8</code>，保持清新克制不泛粉紫），同步覆盖主按钮、彩色流动边框、进度条与待推送虚线框。
                  </li>
                  <li>
                    <strong>精修顶部「本机信息区」细节与隐私保护</strong>：标准模式口令芯片新增小眼睛图标且默认隐藏显示；「本机：」字样、设备名与系统胶囊（如 <code>Windows 11</code>）的字体、字号和颜色与「已连接目标设备」标题完全统一；简洁模式在设备名后追加系统名（如 <code>CineeLaptopDrop - Windows 11</code>）与对方设备一致；悬停气球提示中不再暴露口令。
                  </li>
                  <li>
                    <strong>全面修复浅色模式下弹窗与设置文字过浅看不清问题</strong>：查明并移除 <code>index.html</code> 中 <code>&lt;body&gt;</code> 行内样式 <code>color:#e2e8f0</code>（此前导致所有 Portal 弹窗内未显式指定颜色的标题与标签在浅色模式下呈现接近白色的浅灰），同时补全浅色模式 <code>--text-muted</code> 并加深辅助文字对比度，设置窗、使用说明、更新日志与历史记录在浅色模式下均清晰锐利。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.47.0</h4>
                <ul>
                  <li>
                    <strong>主界面顶部新增「本机信息区」（标准 / 简洁双模式自适应）</strong>：在「已连接目标设备」卡片上方新增独立本机信息栏——标准模式下清晰展示本机设备名、操作系统、局域网 IP 与端口（点击一键复制 <code>IP:端口</code>）、跨网加密连接状态、口令通道、PIN 保护与默认接收目录；简洁模式下精简为只展示本机名称（悬停查看完整详情），CineeCatch 妙捕与 CineeDrop 妙传全端同步生效。
                  </li>
                  <li>
                    <strong>CineeDrop 妙传专属青蓝海洋渐变主题配色</strong>：彻底移除 CineeDrop 妙传界面中的蓝紫渐变，全面切换为与官方水滴 Logo 一致的青绿 / 青蓝 / 蓝 / 深蓝配色体系（主按钮改为青蓝至蓝渐变，所有彩色流动边框线、进度条流动波纹与待推送虚线框均切换为无缝循环的「青绿 → 青蓝 → 蓝 → 深蓝」渐变）。
                  </li>
                  <li>
                    <strong>重构目录 / 多文件传输进度条为「单卡片多行列表 + 底部单一总进度条」</strong>：修复传送包含大量子文件的目录时已完结小文件滞留并堆叠出多组进度卡片的问题；同方向传输统一收纳进单张流动外框卡片内，上方依次罗列正在同时传输的文件进度行，最下方仅保留一条总进度条与一组统一控制按钮（暂停 / 重试 / 停止），收发双方及多设备并发传输均保持一致。
                  </li>
                  <li>
                    <strong>右键菜单文案精修</strong>：将收发记录与实时共享剪贴板右键菜单中的「保存到指定位置...」统一改为「保存到指定位置」，去除多余省略号。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.46.0</h4>
                <ul>
                  <li>
                    <strong>紧急修复 Windows / macOS 启动白屏报错 <code>Unexpected token &apos;&lt;&apos;</code>（并新增构建期语法强校验）</strong>：查明 <code>v0.45.0</code> 内联脚本时 JS <code>String.replace</code> 误展开压缩代码内的 <code>$&apos;</code> / <code>$&amp;</code> 特殊符号导致 <code>&lt;/body&gt;</code> 误插入脚本正文；现已改为纯索引安全拼接、转义 <code>&lt;!--</code>，并在 Vite 构建期调用 <code>vm.Script</code> 实时验证最终内联脚本语法，彻底杜绝此类启动白屏。
                  </li>
                  <li>
                    <strong>恢复传输进度条卡片流动彩色外框</strong>：清除旧版 CSS 中残留的 <code>border: none !important; background: transparent !important;</code> 伪元素覆盖规则，使进度条重新完整呈现四边均匀的原生流动渐变外框与卡片底色。
                  </li>
                  <li>
                    <strong>全球加密中转池实测提速升级（新增高带宽节点 + 端到端真瓶颈带宽调度 + 5 路并行聚合 + 1MB 大分片）</strong>：① 实测发现旧节点 <code>whalebone.io</code> 已 404 且部分海外节点「上传快但国内直连下载仅 18 KB/s」；现替换为 Cloudflare 全球 Anycast 节点 <code>pastes.dev</code>（国内直连 1MB 实测 <strong>391 KB/s 上传 / 368 KB/s 下载</strong>，下载快 20 倍！）并扩容至 8 节点池（含 <code>filebin.net</code>）；② 调度算法从「仅看上传」升级为<strong>实测端到端真瓶颈带宽 <code>min(上传, 接收端下载)</code></strong>，开局首批真实分片零等待并行探测全部可达节点，自动剔除慢速节点并以 <strong>5 路上传 / 8 路下载并发聚合</strong>（窗口 18 片），每 10 片无感复测备选节点实时热切换；③ 将 8 MB 以上文件提前升至 <strong>1 MB 分片</strong>（128 MB 以上 2 MB），有效突破高延迟跨境 TCP 慢启动瓶颈。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.45.0</h4>
                <ul>
                  <li>
                    <strong>双产品同源矩阵正式发布（CineeCatch 妙捕 &amp; CineeDrop 妙传）＋全新定稿品牌图标＋移动端去截图精简架构</strong>：① 全新推出衍生专注快传版 <strong>CineeDrop 妙传</strong>（独立图标、独立包名、单页纯净隔空快传与实时共享剪贴板界面，与 CineeCatch 妙捕 100% 互通且支持同机共存）；② 全面换装全新精修图标（CineeCatch 妙捕放大纤细去绿点瞄准镜 / CineeDrop 妙传冰川青蓝极简水滴同心波）；③ iOS / Android 手机与平板版移除不支持的「截图快捕」板块及相关设置项，底部导航精简为「白板涂鸦 ｜ 图转文字 ｜ 隔空快传」三栏并默认启动直达「隔空快传」，桌面端完整四板块保持不变。
                  </li>
                  <li>
                    <strong>全球中转实测带宽择优引擎 &amp; 全链路（局域网 / UDP / 跨网中转）真断点续传</strong>：① 彻底升级全球加密中转池调度算法：不再仅看 0 字节握手延迟，改为利用首批 3 个真实加密分片零等待并测实测上传带宽（KB/s ~ MB/s），自动锁定真带宽最高的中转节点，且当当前节点低于 600 KB/s 时静默试探备选节点并实时无感热切换；② 修复优先置顶暂停任务恢复后仍从 0% 重头开始的根因——局域网直传新增 <code>/api/v1/resume-offset</code> 字节级断点续传与 <code>preempt_pause</code> 缓存保留，UDP 打洞直连暂停自动将已收完整 MB 切片落盘，跨网中转初始握手强制下发完整已收分片列表并跳过从 0% 重启通道，实现全链路真断点续传。
                  </li>
                  <li>
                    <strong>彻底修复 iOS 导出日志报错、默认/下载目录混同与空目录、以及老旧 Android 蓝屏与 Android 13 相册/分享导入</strong>：① iOS 导出运行日志与历史收发记录全面改用原生 <code>UIDocumentPickerViewController</code> 导出模式，在 iCloud、OneDrive、下载目录与自定义目录均可一次保存成功，根除 <code>os error 2</code>；② 严禁 iCloud 下载目录书签误绑本应用沙盒导致默认目录与下载目录混淆，打开目录时自动重锚旧容器 UUID、实查文件真实落盘位置并在根目录场景直达目标文件；③ Android 生产构建将完整 Classic ES2015 IIFE 脚本与样式<strong>直接内联进单文件 <code>index.html</code></strong>、彻底清除全部 CSS <code>inset:</code> 并开启 <code>usesCleartextTraffic</code>，根治华为 FLA-AL20 等老旧 EMUI WebView 蓝屏；④ Android <code>MainActivity.kt</code> 新增完整 <code>ACTION_SEND / SEND_MULTIPLE / VIEW</code> 外部共享接收流拷贝，Android 端相册多选与选择文件改走系统原生文件流，彻底修复 ZTE W202DS 等 Android 13 平板选中 0 B 提示无可传文件问题。
                  </li>
                  <li>
                    <strong>共享剪贴板「清空所有」全端同步、收发记录右键分流 &amp; 细节排版精修</strong>：① 共享剪贴板「清空」旁新增带图标的「清空所有」胶囊按钮（附详细悬停提示），一键同步清空本机及所有在线互联设备（局域网 + 跨网）的剪贴板；② 收发记录右键菜单拆分：「传送到其它设备」改为先送入待推送文件缓存区供选设备后再发，新增「传送到当前设备」立即直发；③ 设置窗「查看日志 / 导出日志」改为居中宽长按钮，Windows 设置窗局域网 IP 统一为正文一致字体，手机/平板端（含大屏平板）口令输入框独立占满一整行，日志窗与历史记录弹窗顶部同组等宽按钮与关闭 <code>×</code> 严守同一行不折行。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.44.0</h4>
                <ul>
                  <li>
                    <strong>彻底根治老旧 Android 机型（如华为 FLA-AL20）纯蓝屏无界面 &amp; iOS 分享扩展跳转与反复「粘贴自 CineeCatch」横幅</strong>：① 将生产包重构为<strong>零 <code>type="module"</code>、零 <code>crossorigin</code>、零动态 <code>import()</code> 的纯 ES2015 Classic IIFE 单文件包</strong>（兼容 Android 7/8/9 WebView 58+），补齐 <code>Promise.allSettled</code> / <code>Array.flat</code> / <code>AbortController</code> 兼容补丁及 6 秒白屏自检面板，彻底消灭老旧安卓机型蓝屏无界面问题；② 查明 iOS 16–27 反复弹出「粘贴自 CineeCatch」系每次轮询直接调用 <code>dataForPasteboardType:</code> 所致，现改为先比对零横幅 <code>changeCount</code> 与 <code>containsPasteboardTypes:</code> 且消费后立即同步刷新计数，彻底消除重复弹窗；③ 将 iOS 分享扩展 <code>ShareViewController</code> 升级为 ARM64e PAC 安全的原生 Swift <code>application.open(url, options: [:])</code> 并配快捷「打开 CineeCatch 妙捕 / 完成」操作按钮。
                  </li>
                  <li>
                    <strong>新增「照片图库」跨平台目标目录标签 &amp; 严守离线设备勾选隔离与本地托管提示</strong>：① 「对方接收保存目录」内置标签新增<strong>「照片图库」</strong>（桌面端自动存入用户图片目录，Android 存入相册目录 <code>Pictures/CineeCatch</code>，iOS 存入可见目录并同步调用原生 UIKit 写入手机系统相册）；② 严格限制仅当发送方主动勾选设备且未开启「隐藏离线设备」时才允许离线/待确认排队，<strong>绝不会误发给已隐藏的离线设备</strong>；勾选的离线设备保留灰暗视觉同时清晰显示勾选对号，并在排队卡片与气球通知中明确提示保持本机运行（关闭程序将取消本地等待队列）。
                  </li>
                  <li>
                    <strong>彻底修复彩色流动边框粗细不均 &amp; 全面延展至设备外框、目标目录外框、目录胶囊与截图工具条</strong>：① 彻底弃用易在 125%/150% DPI 下产生亚像素偏移的 <code>::before / ::after</code> 遮罩方案，重构为<strong>浏览器原生 <code>border: 1.5px solid transparent</code> + <code>background-clip: padding-box, border-box</code> 流动边框引擎</strong>，数学级保证四边像素厚度 100% 均匀；② 当存在已激活设备时「已连接目标设备」最外框同步点亮流动彩边；当待推送缓存区存在文件时「对方接收保存目录」外框及已选目录胶囊同步点亮流动彩边；截图框悬浮工具条新增同款流动彩边更醒目。
                  </li>
                  <li>
                    <strong>设置窗全板块可折叠、按钮等宽等高规范统一、移动端排版与默认参数优化</strong>：① 设置窗全部板块及「网络穿透与全球中转节点实测探针」结果区全面支持一键折叠/展开，探针 <code>IP:xxx</code> 统一为正文一致字体；② 全面执行按钮规范：方形同组按钮（切换口令/断开、同Wi-Fi扫码页/刷新、刷新/导出日志/清空日志、OCR 三引擎、缓存管理、日志入口）严格等宽等高，清空日志改为实体边框按钮；胶囊按钮（日志筛选/排序、目录标签、进度控制）等高同风格且选中绝不变大；③ 手机端加密口令输入框独立占满一整行；iOS 设置区精简为无空格无引号的「iCloud云盘下载目录授权」并修正「重新选择」按钮不换行不遮挡；iOS 截图快捕区「一键运行截屏」改为普通中性按钮风格；默认开启「截图快捷图转文弹出文字小窗」与「隐藏离线设备」，日志默认过滤「全部」且「倒序」排列。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.43.0</h4>
                <ul>
                  <li>
                    <strong>传输前目录权限预检、局域网口令严格隔离（修复陌生设备误发现隐私漏洞）&amp; 离线设备排队自动发送</strong>：① 发起局域网或跨网文件传输前，先行探测接收方目标目录写入权限与 FAT32 分区限制，无权限时 0 字节秒拒并提示，杜绝传输数分钟后才报错浪费时间；② 局域网 UDP 发现广播包与握手端点全面加入 <strong>SHA-256 口令摘要（<code>auth_hash</code>）</strong>强制校验，不同口令设备不再互见（首次安装的默认随机口令彻底杜绝搜索到同 Wi-Fi 下其他口令机器），切换口令瞬间清空旧局域网缓存；③ 支持直接拖拽或勾选<strong>离线设备</strong>发送文件并排入等待队列，设备一旦上线立即自动唤醒开始传输，且绝不阻塞发往其他在线设备的队列任务。
                  </li>
                  <li>
                    <strong>插队降优先级保留断点续传进度 &amp; 彻底解决 iOS 默认目录收件不可见 + 相册分享跳转</strong>：① 拖动排队任务置顶插队时，向接收方发送专用 <code>preempt_pause</code> 控制帧——干净暂停双方进度条的同时<strong>完整保留磁盘分片缓存</strong>，排队卡片实时记录当前暂停百分比进度条，轮到恢复时直接从断点秒续不再从头重传；② 定位并根治 iOS 端收件后打开文件夹却看不到文件的致命根因：iOS APFS 将 <code>Library/Caches</code> 临时文件直接 <code>rename</code> 进 <code>Documents</code> 会沿用缓存隐藏属性导致「文件」App 屏蔽显示，现 iOS 落盘统一改用全新副本写入并回传真实落盘路径；③ 升级 iOS 相册多选分享扩展（<code>ShareViewController</code>），采用标准 ARM64 ObjC Block 调用 <code>UIApplication.openURL:options:completionHandler:</code> 并新增 <code>LSApplicationQueriesSchemes</code> 与容错「打开 CineeCatch 妙捕」按钮，彻底解决提示导入后未自动拉起主程序的问题。
                  </li>
                  <li>
                    <strong>全面修复 Android 蓝屏兼容 &amp; 顶部状态栏 / 底部三大金刚导航栏遮挡</strong>：① 前端构建目标下探兼容至 <strong>ES2015 / Chrome 64+ / Safari 13+</strong> 并在 <code>index.html</code> 内置轻量 WebView 兼容补丁（<code>ResizeObserver</code> / <code>queueMicrotask</code> / <code>globalThis</code> / <code>replaceAll</code> / <code>Object.hasOwn</code>）及启动异常可视化诊断面板，彻底消灭部分安卓机型安装后停留在纯蓝背景读不出界面的问题；② Android 构建注入原生 <code>MainActivity.kt</code> <code>ViewCompat.setOnApplyWindowInsetsListener</code> 精准避让顶部状态栏、刘海挖孔、底部三大金刚导航栏及软键盘，并自适应浅色/深色系统栏图标反色。
                  </li>
                  <li>
                    <strong>Mac Intel 截图区域/窗口深度智能吸附升级 &amp; 全界面视觉统一精修</strong>：① Mac 截图采集引擎在 <code>CGWindowList</code> 基础上新增<strong>零权限像素级 UI 分割/面板检测引擎</strong>（毫秒级自动识别窗口内的顶部栏、侧边栏、分栏面板、主工作区等精细子区域）及可选原生 <strong>macOS Accessibility（<code>AXUIElement</code>）</strong>子控件采集，并把独立浮动窗口/弹窗纳入顶层吸附，使 Mac Intel 拥有媲美 Windows 的全造型窗口与细腻子区域自动吸附体验；② 进度条下方操作按钮恢复统一简洁胶囊样式（去除红色描边与浅灰特殊背景、同组等宽），去除双进度条中间虚线；统一新增提示标签配色为清爽的<strong>绿 / 蓝 / 灰 / 白</strong>（移除多种杂乱紫色）；日志查看窗新增<strong>正序 / 倒序</strong>切换胶囊；精简设置窗中文探针文案多余空格；所有确认弹窗（如 OCR 非图像拖入提示）实现取消按钮加图标且同组按钮严格等宽。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.42.0</h4>
                <ul>
                  <li>
                    <strong>彻底根治 Mac Intel（macOS 11 Big Sur）截图涂鸦画框即蓝屏 &amp; 恢复整窗/区域双向智能吸附</strong>：① 查明旧款 Safari 14 / macOS 11.7 不支持 <code>ctx.roundRect()</code> 导致画框触发 React 异常卸载露底蓝屏，并进一步将全屏截图交互层重构为<strong>纯轻量 SVG 矢量叠加层</strong>（零全屏 2D Canvas，导出时仅对裁剪区离线栅格化），同时用跨平台兼容 <code>arcTo</code> 路径替换 <code>roundRect</code>，从物理层根绝蓝屏；② 为 macOS 补齐 60fps 原生鼠标坐标实时追踪（<code>CGEventGetLocation</code>）、精确 CoreGraphics 缩放换算与窗口激活逻辑，同时恢复<strong>整窗自动吸附</strong>与<strong>标题栏/子区域吸附</strong>（悬停边缘吸整窗、悬停标题栏/子控件吸区域，并支持 <code>Tab</code> 键一键切换整窗 / 区域 / 整屏）；③ 设置窗中的「屏幕」选择现同时对<strong>全屏截图与区域画框截图（含多屏合并跨屏框选与全局快捷键）</strong>生效；④ 设置窗新增独立开关控制「截图快捷图转文是否弹出文字小窗」（不再绑定简洁/标准模式）。
                  </li>
                  <li>
                    <strong>修复 iOS 默认目录无权限报错、修复 iCloud 下载授权直存失效、彻底解决多图传输丢文件 &amp; 新增 iOS 相册多选分享扩展</strong>：① 定位并根治 iOS 升级/重装后容器 UUID 变更导致旧路径 <code>/Containers/Data/Application/旧UUID/Documents</code> 无权限写入的致命 Bug（启动与接收时自动重锚至最新容器目录并清理失效书签）；② 全面升级 iOS iCloud 目录书签写入引擎（使用实时解析的 <code>NSURL.path</code>、失效自动校验与刷新、规避 CloudDocs 隐藏点文件限制直写），彻底修复「iCloud已授权」打勾但未生效的问题，并将 iOS 按钮上移至「对方接收保存目录」标题栏「新建目录标签」左侧；③ 修复 iOS 相册多选同名照片（如 <code>image.jpg</code>）在待推送缓存区被误去重丢图的根因，并新增<strong>端到端批次清单完整性校验协议</strong>（任务收尾快速核对整批文件/文件夹的数量、名称与字节大小，发现缺失自动补发无误后才宣告完成）；④ 新增原生 <strong>iOS 系统分享扩展（Share Extension）</strong>，在 iPhone 相册多选照片/视频后点击「共享」即可直接找到「CineeCatch 妙捕」一键导入快传。
                  </li>
                  <li>
                    <strong>传输中断自动重试、多设备并行独立进度条 + 共享总进度条 &amp; 进度条视觉精修</strong>：① 传输遭遇网络波动或接收方未确认落盘时不再傻等停住，自动执行 <strong>3 轮渐进退避重连重试</strong>（1.5s / 3.5s / 6.0s 并同步触发通道刷新），仅在手动停止或 FAT32/权限等硬错误时立即中止；② 同一组文件同时发给多台已勾选设备时升级为<strong>多设备并行发送</strong>，为每台设备独立展示当前文件进度条与操作按钮，底部汇总<strong>一条共享「多设备总进度」条</strong>，全部设备完成核验后才达到 100%；③ 进度条下方按钮统一为标准系统按钮样式（移除胶囊圆角），并修复 Intel Mac 总进度条左侧丢失圆角的 WebKit 裁剪瑕疵；「目标保存目录」更名为「对方接收保存目录」。
                  </li>
                  <li>
                    <strong>统一双语运行日志（2000 条 + 全部气球通知收录 + 筛选胶囊）、OCR 智能拖拽 &amp; 界面精简</strong>：① 中文模式下日志全中文、英文模式下日志全英文，全面收录右下角气球弹窗提示（<code>[toast]</code>）、系统通知（<code>[notify]</code>）及正常传输/网络里程碑事件，单文件自动滚动保留 2000 条，日志查看窗新增<strong>「全部 / 弹窗提示 / 传输网络 / 仅警告与报错」</strong>筛选胶囊；② 拖拽文件到「图转文字 · 待识别图像」窗时，图像文件自动直接导入并识别，非图像文件弹窗询问是否一键导入并跳转「隔空快传」；③ 设置窗探针标题改为「网络穿透与全球中转节点实测探针」，简洁模式下大幅精简探针结果版面并将完整汇总移至右下角气球提示；iOS 截图快捕提示精简为「全屏截图可使用iOS系统截屏快捷键」。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.41.0</h4>
                <ul>
                  <li>
                    <strong>彻底修复传输进度条卡片被压缩扁平看不清的布局 Bug</strong>：定位到 <code>.flowing-active-border</code> 新增 <code>overflow: hidden</code> 后在 Flexbox 纵排容器中把 <code>min-height</code> 变为 <code>0</code> 导致卡片被压成一条细线；现已为进度条卡片、实时共享剪贴板与排队列表等统一锁定 <code>flex-shrink: 0</code>，任何记录高度下始终完整饱满展示。
                  </li>
                  <li>
                    <strong>修复设备框左右边框线粗细不均（左细右粗）并精修缓慢无接缝流动边框</strong>：将内层遮罩从小数 <code>inset: 1.2px</code> 升级为严格整数 <code>top/right/bottom/left: 1px</code> + 整数圆角（消除 Retina 与高分屏亚像素四舍五入导致的左 1px 右 2px 偏差），保持柔和天青 → 蔚蓝 → 靛青 → 淡紫 2 周期对称平滑慢速流动，无跳动、无循环接缝。
                  </li>
                  <li>
                    <strong>彻底恢复框选截图「自动吸附整个窗口」核心体验（Windows &amp; macOS 双端）</strong>：重构捕获区智能吸附命中算法为严格按<strong>前台到后台 Z-Order 优先命中整窗</strong>，并移除此前 macOS 上覆盖整窗 100% 面积导致无法吸附整窗的 <code>Titlebar / Content</code> 拆分子矩形、过滤 Windows/macOS 全屏透明系统底层窗口与大面积子容器包裹层，同时补齐 macOS 原生鼠标坐标读取，按下快捷键即可秒吸整个程序窗口。
                  </li>
                  <li>
                    <strong>修复旧款 Intel Mac（macOS 11 Big Sur 等）弹窗撑爆屏幕无法点击确定 &amp; 全弹窗新增 ESC/ENTER 快捷键</strong>：移除 Safari 14 / Big Sur 不支持的 <code>100dvh</code> 单位并补全 <code>min-height: 0</code> 弹性滚动区与 <code>createPortal</code> 顶层挂载，使「使用说明」「更新日志」「软件设置」「历史收发记录」「统一文件浏览器」在任意屏幕尺寸下头部与底部按钮 100% 完整可见；所有弹窗全面支持 <strong><code>Esc</code> 取消退出</strong>、<strong><code>Enter</code> 确认保存</strong>；大文件进度条 ETA 进一步优化了中转起步阶段的耗时平均速率兜底估算。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.40.0</h4>
                <ul>
                  <li>
                    <strong>大文件与长耗时传输智能剩余时间预测（ETA）</strong>：发送方与接收方进度条同步引入平滑加权速率估算（EWMA 防抖算法），当大文件传输或跨网慢速传输预计剩余时间较长时，自动在速率旁展示清晰的剩余时间胶囊（如 <code>剩余约 2 分 18 秒</code> / <code>剩余约 45 秒</code>），小文件瞬传时保持简洁不打扰。
                  </li>
                  <li>
                    <strong>运行诊断日志永久磁盘持久化 &amp; 跨版本升级自动继承</strong>：重构底层日志引擎，将诊断日志实时异步追加写入应用数据目录的 <code>cineecatch.log</code>（独立于软件安装目录，与历史收发记录同级），应用重启及每次升级新版本后自动加载继承过往最多 1200 条历史日志并自动滚动压缩防膨胀，仅当用户手动点击「清空日志」时才清空。
                  </li>
                  <li>
                    <strong>精修激活设备框与实时共享剪贴板的缓慢无接缝流动彩色边框</strong>：全面回归 <code>v0.38.0</code> 柔和优雅的天青 → 蔚蓝 → 靛青 → 淡紫渐变色系（去除刺眼粉红与过快跳动），采用严格对齐容器宽度的 <strong>2 周期对称回文平滑波浪</strong>（<code>width: 200%</code> 无 <code>min-width</code> 畸变 + <code>8.5s–9.5s</code> 缓慢匀速漂移），数学级消除循环接缝与跳变，并修复「实时共享剪贴板」在激活状态下的 1.2px 细边与内边距对齐观感。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.39.0</h4>
                <ul>
                  <li>
                    <strong>彻底根治跨网中转文件 99.5% 必报「接收端写入磁盘失败」的致命根因（如 Win10 ↔ iOS 互传 2.5MB ZIP）</strong>：定位到 <code>finalize_incoming_stream_file</code> 在合并校验通过后、尚未落盘提交前提前删除 <code>piece_dir</code>（连带误删了其中的 <code>merged_*.part</code> 合并临时文件）的严重 Bug；现将合并与回退临时文件完全独立移出 <code>piece_dir</code>，并严格在安全提交目标目录（含 iOS iCloud 书签直存）后再清理分片缓存目录，同时补全详细 OS 写入错误日志，跨网加密中转（<code>envs.sh</code> / <code>tmpfile.link</code> / <code>paste.c-net.org</code> 等）7~9 秒极速落地 100% 成功。
                  </li>
                  <li>
                    <strong>强化跨网中转自动重试重连 &amp; 双端状态/校验/报错 1:1 严格镜像同步</strong>：① 新增双向 <code>TransferStatusSync</code> 实时镜像协议：发送方的通道切换、节点热切换、自动重连提示与报错，以及接收方的「全部分片送达，正在合并并校验 SHA-256 完整性」阶段与校验/写入报错，均在<strong>发送方与接收方两端完全同步展示</strong>；② 公共中转上传并发优化为 3 路错峰防限流、单片重试提升至 5 轮（第 3 轮自动触发全球 7 节点毫秒重探救活），分片投递/补发与失败回执全部升级为 <strong>QoS 1 实时会话投递</strong>；握手与等待窗口全面支持 MQTT 断线自动等待恢复与 Presence 唤醒（心跳调优至 15s 适配 5G NAT）。
                  </li>
                  <li>
                    <strong>进度条提示精修、1 级待推送文件夹汇总（含总大小）&amp; 设备框平滑换位动画</strong>：① <strong>标准模式</strong>保留进度条内联提示并移除左侧蓝色「括号」竖边改用均匀细边框；<strong>简洁模式</strong>自动隐藏内联提示条，将通道切换与重连播报移至底部气球通知弹出；② <strong>待推送文件缓存区</strong>与统一文件浏览器新增总大小统计，选取或拖入含多层子目录的文件夹时仅精简展示<strong>最外层主动勾选的项目</strong>（如 <code>📁 文件夹名 (355 文件 · 2.50 GB)</code>），推送时自动展开递归传输；③ 勾选或取消勾选设备框触发置顶重排时，新增细腻的 <strong>FLIP 平滑位移动画</strong>，视觉过渡自然不眼花。
                  </li>
                  <li>
                    <strong>全面恢复 60fps 彩色流动边框、修复 iOS 弹窗顶部裁切 &amp; 修复 Win10 系统通知弹窗</strong>：① 将双方激活设备框、实时共享剪贴板、传输进度条与文本输入框的彩色边框重构为 GPU 合成 <code>transform: translate3d</code> 丝滑流动渐变（全平台肉眼清晰流畅，最小化托盘 0% GPU 占用）；② 使用 <code>createPortal</code> 将「历史收发记录」及文件浏览器等弹窗挂载至顶层并适配 iOS 刘海/安全区，彻底解决 iPhone 上图标与首条记录被顶栏/底栏切割的问题；③ Windows 10/11 任务完成系统通知升级为原生 <strong>WinRT Action Center 通知</strong>（自动注册用户级 <code>AppUserModelId</code>），无需额外托盘图标即可稳稳弹出进入系统通知队列；默认发版正式包含 Android 签名 APK（5 份精简产物）。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.38.0</h4>
                <ul>
                  <li>
                    <strong>跨网四级智能传输引擎大重构（「毫秒探针 + 实时热切换 + 精准归因提示」架构）</strong>：① <strong>彻底打通 STUN + UDP 打洞直连</strong>：修复 <code>v0.37.0</code> 发送端 <code>1100ms</code> 过早超时跳过 UDP 打洞的致命竞态（升级至 3800ms 智能等待，局域网仍 15ms 秒退、跨网等齐对端候选即刻双向开打），扩展内置 <strong>10 个国内外实测存活 STUN 服务器池</strong>（国内：芒果TV / 小米 / Bilibili / 斗鱼；国际：Cloudflare / FreeSWITCH / Twilio / Google ×2 / Internetcalls）并内置<strong>在线动态平替拉取机制</strong>（全不通时自动从全球 <code>always-online-stun</code> CDN 拉取最新节点，不让用户干等）；② <strong>全球 7 平台多区域加密中转池 + 双端毫秒并发探针 + 传输中断点热切换</strong>：实测验证并内置 7 个跨洲临时密文中转平台（<code>envs.sh</code>、<code>tmpfile.link</code>、<code>paste.c-net.org</code>、<code>transfer.whalebone.io</code>、<code>ntfy.sh</code>、<code>tmpfiles.org</code>、<code>litterbox.catbox.moe</code>），发送与接收双方并发毫秒探针后自动求交集 <code>发送方可达 ∩ 接收方可达</code> 并按双端总延迟择优（完美应对国内/海外地域差异与不对称 VPN），单分片一旦遭遇 429/超时/下载失败立即热切换至下一个健康节点续传；同时针对 <code>&lt;= 4MB</code> 文件改用 256KB 分片让进度条秒启；③ <strong>根治内置 MQTT 应急通道 <code>0.piece</code> 丢片与拥塞死锁</strong>：接收端新增早到分片 <code>orphan_chunks</code> 缓冲区杜绝 <code>0.piece</code> 早于 <code>ChunkStart</code> 到达被静默丢弃，发送端改为严格顺序背压发送 + 24KB EMQX 友好分片 + 6s 自适应回执，并新增 <strong>Mosquitto TLS (8883)</strong> 备用节点与 <strong>AWS S3 / Backblaze B2</strong> 自有云预设。
                  </li>
                  <li>
                    <strong>实时传输通道徽章、防假死进度播报 &amp; 设置窗「网络穿透与全球中转节点实测」</strong>：传输进度条新增实时生效通道徽章（局域网直连 / UDP 打洞直连 / 加密中转节点 / 自有云 / 内置应急通道）及阶段播报（清晰告知当前在探测、打洞、热切换或等对端应答及原因，绝不误以为死机）；异常时给出<strong>三方精准归因</strong>（明确区分本机网络/VPN 异常、对方设备网络异常、地域/VPN 节点错位或平台波动）；设置窗新增一键「立即实测」面板，可视化展示本机 NAT 类型、VPN 虚拟网卡检测及 10 个 STUN + 7 个中转平台实时毫秒延迟；全套架构原理解析同步写入《使用说明》。
                  </li>
                  <li>
                    <strong>核心安全加固升级（首次陌生设备白名单信任 + 局域网口令鉴权）</strong>：① 陌生新设备首次上线默认<strong>未勾选（未信任）</strong>，并在接收端内核严格拒收未信任设备的任何文件与剪贴板推送，需用户手动勾选一次确认后才开启互传（此前已勾选的自己设备永久保持勾选不受打扰），设置窗新增弱口令安全提示；② 同局域网直传端口（<code>53319</code>）新增基于配对口令派生的 <code>X-Cinee-Auth</code> 鉴权令牌校验，防止公共 Wi-Fi 下陌生人未持口令乱推文件或篡改剪贴板。
                  </li>
                  <li>
                    <strong>界面细节精修（进度条无缝流动、恢复激活框彩色流动边、修复深色主题数字框白块）</strong>：① 修复进度条渐变在 <code>37.5% → 50%</code> 处紫跳青硬接缝，重构为 100% 对称回文波浪实现丝滑无接缝缓慢流动；② 恢复双方已激活设备框、实时共享剪贴板及输入框的彩色流动渐变边框（保持双层 <code>padding-box / border-box</code> 零裁切底边，最小化至托盘时自动暂停保持 0% 待机 GPU 占用）；③ 修复「软件设置 → 收发记录最多显示条数」在深色模式下原生数字微调箭头呈现刺眼白色方块的问题，升级为与主题完全融合的自定义 <code>− / +</code> 步进控件。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.37.0</h4>
                <ul>
                  <li>
                    <strong>跨网传输 &amp; UDP 打洞核心算法深度攻坚修复</strong>：① 彻底定位并修复 Windows 上 STUN 因已停服节点返回 ICMP Port Unreachable 触发 <code>WSAECONNRESET (10054)</code> 导致打洞 100% 中断的致命根因——在 Windows 底层通过 <code>WSAIoctl(SIO_UDP_CONNRESET = FALSE)</code> 禁用 UDP 连接重置异常、替换全部存活低延迟 STUN 节点（含 <code>stun.chat.bilibili.com:3478</code> / <code>stun.nextcloud.com:443</code> / <code>stun.cloudflare.com:3478</code> / <code>stun.l.google.com:19302</code>），升级 4MB UDP 套接字收发缓冲、双向 <code>PUNCH_ACK</code> 确认（消除单向死锁）、批量非阻塞收包与 512KB 顺序流式写盘（消除 Windows 15.6ms 休眠限速）；② 接收端并发执行 650ms 局域网反向拉取竞速与 STUN 探测并自动识别同公网 IP NAT 回环场景；③ 彻底淘汰已失效的 <code>temp.sh</code> / <code>tmpfiles</code> / <code>litterbox</code> 20 秒无效重试，未配置自有 R2/OSS 时 50MB 以内自动零等待切入全新升级的 <strong>96KB 分片 / 12–32 滑动窗口 / 2ms 节拍端到端加密高速通道</strong>。
                  </li>
                  <li>
                    <strong>多文件传输无缝进度条、接收方双进度条 &amp; 双向完全同步控制</strong>：多文件批量传输中单个文件完成时进度条不再消失闪烁，自动平滑衔接至下一个文件；接收方与发送方保持完全一致，同步展示<strong>单文件进度条 + 批量总进度条（总进度 k / N）</strong>，且任意一方点击暂停、继续或停止，另一方均通过局域网直连控制接口与 QoS 1 加密信令实时同步暂停、恢复或彻底终止整个批次并清理进度条。
                  </li>
                  <li>
                    <strong>「选择文件 文件夹」直达统一浏览器（零下拉菜单）</strong>：点击「选择文件 文件夹」不再弹出二级菜单——macOS 直接唤起原生 Finder 统一面板（同时支持单选/多选文件与文件夹），Windows 与 Linux 直接打开内置极速「文件与文件夹统一浏览器」（左侧常用目录与盘符快捷入口 + 目录与文件统一复选框，支持单次任意单选/多选文件与文件夹混选）。
                  </li>
                  <li>
                    <strong>历史收发记录弹窗重构、默认条数调整 &amp; 离线设备隐藏/互勾置顶</strong>：点击底部「更多记录请查看历史收发记录文件」打开的新弹窗采用与主界面一致的收发记录卡片排版（保留打开、打开目录、复制、桌面悬停气球提示与原生拖出，不显示重传按钮）；设置窗默认收发记录条数调整为<strong>桌面 20 条 / 手机 10 条</strong>并修复数字输入框白色背景为主题灰蓝色；设置窗「本机」与「局域网」拆为两行且刷新按钮居右；新增默认开启的「隐藏离线设备」开关；设备列表中<strong>互相勾选激活的设备永远排在最前面</strong>。
                  </li>
                  <li>
                    <strong>彻底清理 <code>.cineecatch_resume</code> 碎片垃圾 &amp; 全平台缓存统计清理</strong>：将分片续传临时缓存迁移至系统应用缓存目录，不再在用户目标目录生成 <code>.cineecatch_resume</code> 残留文件夹（启动时亦自动清理历史遗留目录，传输完成/停止即刻清除）；桌面端与移动端「软件设置」均新增「缓存统计与清理」模块，实时计算缓存大小并支持一键安全清理（保留收发记录、白板画作与配置）。
                  </li>
                  <li>
                    <strong>iOS 专项修复（打开目录精确定位、微信冷启动强制进快传、消除 <code>_1/_2</code> 重复文件）&amp; 移动端日志双行排版</strong>：① 彻底修复 iOS「打开目录」按钮与长按菜单总打开「我的 iPhone」根目录的问题（移除剥离 <code>/private</code> 前缀的 <code>URLByStandardizingPath</code> 与尾部斜杠，精确构造 <code>shareddocuments:///private/var/...</code> 路径）；② iOS 从微信/其他应用跳转 CineeCatch 妙捕时，不论程序是否已在运行或停留在任意页面，冷启动自动多阶段排空并强制切至「隔空快传」写入待推送缓存区；③ 微信/共享导入遇到同名缓存文件先删除旧缓存再原名覆盖，并在推送或移除后自动清理暂存文件，彻底杜绝 <code>xxx_1.txt</code> / <code>_2.log</code> 重复重命名；④ 手机版日志查看窗优化为「第一行时间+级别+模块、下方全宽换行内容」清晰排版。
                  </li>
                  <li>
                    <strong>修复 Android APK 安装提示「未包含任何证书」</strong>：在 CI 构建流水线中为 Android 安装包增加标准 <code>zipalign</code> 字节对齐与 <code>apksigner</code> v1+v2+v3 正式证书签名并自动校验，彻底解决手机安装失败问题。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.36.0</h4>
                <ul>
                  <li>
                    <strong>彻底重构跨网传输底层：原生 Rust STUN + UDP 打洞 P2P 直连 &amp; 自有 Cloudflare R2 / 阿里云 OSS 兜底账号</strong>：针对公共免费文件站（<code>temp.sh</code> / <code>litterbox</code> / <code>tmpfiles.org</code>）频发 500/403/断连导致跨网段大文件必败的根因，全新实现零第三方依赖的 3 级传输引擎：① <strong>同局域网正向/反向直连</strong>；② <strong>原生 RFC 5389 STUN + 双向同步 UDP 打洞 P2P 加密直连</strong>（AES-256-GCM + MTU 安全分片 + 滑动窗口 SACK/NACK 磁盘流式直传，免费穿透跨 Wi-Fi/有线网段、防火墙与路由 NAT，不限大小）；③ <strong>设置窗新增可选「跨网兜底存储账号」</strong>，支持填入自有 <strong>Cloudflare R2（国外免费 10GB + 0 出口流量费）</strong>、<strong>阿里云 OSS（国内 OSS V4 满速）</strong>或自定义 S3（含「测试连接」验证，仅发送方填写、接收方免配置、密文分片送达即自动删除）；同时将握手信令升级为 QoS 1 防丢并修复诊断日志头部版本号。
                  </li>
                  <li>
                    <strong>截图框选工具条「快捷图转文」纯图标化 &amp; 模式自适应小窗</strong>：工具条仅保留纯图标（移除「图转文」文字与冗余按钮），点击绝不跳离当前截图页；<strong>标准模式</strong>下直接在截屏界面弹出结果小窗，内置已识别文字可自由框选复制粘贴，下方依次提供 4 个纯图标快捷按钮（重新识别、合并断行、复制全文、直接隔空推送）；<strong>简洁模式</strong>下不弹小窗，点击直接离线识别并写入系统剪贴板。
                  </li>
                  <li>
                    <strong>设备框拖拽悬停辉光与互勾提示精准修正</strong>：拖动文件到<strong>双方已互相勾选的激活设备框</strong>时呈现清晰的蓝色外发光辉光与高亮边框；拖动到<strong>未互相勾选的设备框</strong>时不再发光，仅平滑紫变蓝并提示「需要双方互相勾选后才能互传」。
                  </li>
                  <li>
                    <strong>全套本地持久化（收发记录 + 截图快捕记录 + 白板透明通道 PNG）&amp; 历史收发记录查看/导出</strong>：收发记录自动加上完整日期（<code>YYYY-MM-DD HH:mm:ss</code>）与详尽悬停气球提示，并连同截图快捕记录、白板涂鸦 RGBA 透明通道 PNG 与可编辑画布状态一并保存在本地程序目录——重启程序或 iOS 切后台切回后全部完好保留；桌面默认显示最近 50 条、手机默认 10 条（均可在「软件设置」自由调整上限），收发记录最底部新增「更多记录请查看历史收发记录文件」长按钮，支持打开查看完整文档与一键导出另存。
                  </li>
                  <li>
                    <strong>永久修复 iOS 从微信选择文件/图像跳转 CineeCatch 妙捕失效</strong>：在 <code>RunEvent::Opened</code> 针对 iOS 17+/27 <code>LSSupportsOpeningDocumentsInPlace</code> 场景先调用 Objective-C <code>startAccessingSecurityScopedResource</code> 授权后再拷贝至持久化应用目录，补齐 <code>Info.plist</code> 图像与办公文档 UTI 声明，并跨标签保持隔空快传组件挂载不丢失暂存文件。
                  </li>
                  <li>
                    <strong>深度排查并彻底解决待机风扇狂转（CPU / GPU / 内存降耗优化）&amp; 设置窗精简</strong>：移除待机态设备框、共享剪贴板与输入框上 24×7 触发 60FPS CPU/GPU 重绘的无限渐变位移动画（仅保留活动传输进度条流畅动画，且窗口最小化到托盘后自动暂停全部 CSS 动画）；移除桌面端多余的 1.8s iOS 收件箱轮询、将隔空快传状态兜底轮询降至 15s 且仅在窗口可见时触发；Rust 剪贴板监听优先零锁比对序列号（未变时 0 锁 0 分配直接休眠）并调优 UDP/MQTT 心跳频率，待机资源占用趋近 0%；同时删除设置窗中与主界面重复的「触发截图时自动隐藏主窗口」勾选项。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.35.0</h4>
                <ul>
                  <li>
                    <strong>截图框选工具条新增「快捷图转文」按钮与图标</strong>：在框选截图浮动工具条上新增醒目青蓝「图转文」快捷按钮（<code>ScanText</code> 图标 + 文字标签），点击即调用系统原生离线 OCR 极速识别框选区域并直接复制文字到系统剪贴板（若无原生引擎或无识别结果则自动转入图转文字面板，按住 <code>Shift</code> 点击或点旁侧文档图标也可直接进入图转文字面板查看编辑）。
                  </li>
                  <li>
                    <strong>彻底修复 Mac 版（MacMini 等）截屏授权后必现闪退报错的问题</strong>：定位到 <code>v0.34.0</code> 将截图窗口创建迁至后台线程时，macOS 的 AppKit <code>NSWindow</code> 窗口层级/动画设置（<code>setCollectionBehavior:</code> / <code>setAnimationBehavior:</code> / <code>setLevel:</code>）仍在后台线程调用，触发 macOS 严格主线程校验异常（<code>SIGABRT</code>）导致授权后立退；现已将全部 <code>NSWindow</code> 调用严格派发回 macOS 主线程执行。
                  </li>
                  <li>
                    <strong>根治 <code>99.5%</code> +「传输卡顿」的最后两处隐蔽根因</strong>：① 将 MQTT 房间订阅升级为 <strong>QoS 1（<code>AtLeastOnce</code>）</strong>，彻底解决此前仅发布 QoS 1 但订阅为 QoS 0 被 Broker 强制降级丢弃最终完成信号的问题；② 彻底修复 <code>&lt;= 5MB</code> 回退通道与 <code>&lt;= 128KB</code> 通道中 <code>try_finalize_assembly_if_complete</code> 未写入 <code>completed_streams</code> 缓存、单次 QoS 0 发送完成回执以及超时重发 <code>ChunkStart</code> 将已落盘任务重置为 0 分片空任务从而死锁在 <code>99.5%</code> 卡顿的问题。
                  </li>
                  <li>
                    <strong>手机版（iOS / Android）简洁模式深度精简 &amp; 设备框 4 边完整渲染</strong>：手机版简洁模式同步隐藏全部括号注释与冗余说明段，并将「仅限局域网直连」下方说明压缩为<strong>单行×2 条（最多 2 行）</strong>极简短句；同时将在线设备框的渐变流动边框由易在 macOS WKWebView 子像素裁切底边的 <code>mask-composite: xor + overflow: hidden</code> 重构为双层 <code>padding-box / border-box</code> 渐变边框，彻底消除设备框下边缘缺失。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.34.0</h4>
                <ul>
                  <li>
                    <strong>彻底根治「文件传输总卡在 99.5%」的严重同步缺陷（6 项底层修复）</strong>：① 修复发送端 2.2s 反向局域网等待循环先判断 <code>lan_pull_active</code> 直接 <code>break</code> 导致快速传完的 <code>done: true</code> 被丢弃的致命竞态；② 新增局域网直连完成回执接口 <code>POST /api/v1/lan-pull-done/:id</code>（1ms TCP 直达发送端，彻底摆脱公网 MQTT 丢包影响），且反向拉取临时文件直写目标目录实现 0ms 原子改名；③ 跨网 <code>done: true</code> 完成信号移除冗余 <code>have_pieces</code> 全量数组（压缩至 ~280B），改用实时存活 MQTT 会话 + <strong>QoS 1（<code>AtLeastOnce</code>）</strong> 3 次冗余投递并将防丢缓存延长至 300s；④ 修复接收端收到已拥有分片的重发 Offer 时静默忽略、流下载超时误判 EOF 以及合并/落盘异常未上报错误的问题；⑤ 未通过 AES-GCM 与 SHA-256 校验前将进度限制在单分片末字节之前，避免假满值锁死 99.5%。
                  </li>
                  <li>
                    <strong>彻底根治 Win11「截图时隐藏窗口关闭」按 <code>Alt + S</code> 死机或需先点鼠标才吸附画框的问题</strong>：将 <code>capture-overlay</code> 窗口构建从主线程 <code>run_on_main_thread</code> 移出至后台线程（彻底消除 Tauri v2 + WebView2 <code>CreateWindow</code> / <code>WM_KILLFOCUS</code> 重入死锁），移除全部同步 <code>SendMessageW</code> / <code>AttachThreadInput</code> / <code>SwitchToThisWindow</code> 及阻塞 <code>GetWindowTextW</code>（改用 25ms 非阻塞 <code>SendMessageTimeoutW</code> 与异步 <code>PostMessageW(WM_CANCELMODE)</code> 清除 <code>Alt</code> 菜单态）；同步调用 <code>overlay.set_focus()</code> 与底层 <code>webview.set_focus()</code>（<code>ICoreWebView2Controller::MoveFocus</code>），并新增 Windows 原生 60 FPS <code>GetCursorPos</code> 实时坐标推送——按 <code>Alt + S</code> 绝不死机、零额外点击、立即吸附与画框！
                  </li>
                  <li>
                    <strong>手机版简洁模式精简「仅限局域网直连」说明文字</strong>：移动端在简洁模式下将「仅限局域网直连」下方的大段文字精简为 2 条极简短句（标准模式仍保留完整详尽说明，桌面简洁模式继续收纳至悬停气球提示）。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.33.0</h4>
                <ul>
                  <li>
                    <strong>树莓派 / Debian / Raspbian Wayland 托盘图标深度适配</strong>：在 Linux Wayland + XWayland（如 Raspberry Pi OS <code>labwc</code> / <code>wayfire</code> + <code>wf-panel-pi</code>）下自动优先使用兼容 <code>libayatana-appindicator3</code> 的后端，补齐 <code>.deb</code> 安装包的 <code>libdbusmenu-gtk3-4</code> 依赖，安装 32×32 / 128×128 标准应用图标至用户 <code>hicolor</code> 主题目录，并严格校验 DBus <code>IsStatusNotifierHostRegistered</code> 与注册条目，确保关闭窗口最小化到托盘后稳定显示清晰图标（极简无托盘桌面自动最小化到任务栏，绝不丢失）。
                  </li>
                  <li>
                    <strong>彻底修复 Win11「截图时隐藏窗口关闭」下按 <code>Alt + S</code> 需先点鼠标才开始吸附画框的问题</strong>：移除快捷键经前端转跳的冗余路径，改为统一从 Rust 主线程直达创建激活；修复 <code>capture-overlay</code> 初始 <code>focused(false)</code> 触发 <code>SW_SHOWNOACTIVATE</code> 导致主窗滞留激活以及 Win32 <code>SetFocus(outer_hwnd)</code> 抢走 WebView2 内部渲染焦点的问题，并增加 <code>WM_CANCELMODE</code> 清除残留 <code>Alt</code> 菜单态、显式 <code>SW_SHOWNORMAL + SetForegroundWindow + SwitchToThisWindow</code> 置顶激活与 <code>pointermove</code> 监听——现在关闭隐藏窗口按 <code>Alt + S</code> 立刻开始智能吸附与画框截图，零额外点击！
                  </li>
                  <li>
                    <strong>桌面端「软件设置」简洁模式极致减负 &amp; 移动端保留可读文字提示</strong>：桌面简洁模式下，将跨网口令说明、运行日志说明、最小化托盘/直接退出说明以及全部括号注释（如<code>（默认）</code>、<code>（主屏）</code>、<code>（极速）</code>、<code>（开启后…）</code>、<code>（保留点阵/方格）</code>、<code>（默认开启）</code>、<code>（默认子目录：CineeCatch）</code> 等）统一收纳至鼠标悬停气球提示；其中<code>（禁用公网中转）</code>与<code>（语言与主题实时预览）</code>精准置于对应悬停提示第一行；同时<strong>移动端（iOS / Android）自动保留完整内联提示文字</strong>，兼顾无悬停场景的可读性。
                  </li>
                  <li>
                    <strong>设置窗交互与中文化细节全面打磨</strong>：关闭「点击设置窗外部任意区域直接退出」行为，改为仅可通过底部「保存并生效」或「取消」按钮关闭，防止误触丢失修改；为「切换口令」按钮新增双向切换图标；将「点击右上角关闭按钮 [×] 时」精简为「关闭程序时」；中文模式下「图转文字识别引擎」移除显眼 <code>(OCR)</code> 后缀并移入悬停提示，EMQX 节点默认标注由 <code>Default</code> 统一汉化为「默认」。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.32.0</h4>
                <ul>
                  <li>
                    <strong>多任务排队列表自由拖动排序、拖到最顶部抢占优先传输 &amp; 完整右键调度菜单</strong>：排队任务支持鼠标/触控直接拖动至队列任意位置实时重排，将任意排队任务<strong>直接拖到最顶部正在传输的进度条上</strong>，立即优先开始新任务，原最顶部任务自动暂停并移至队列第 1 位（标注「已暂停」，新任务完成后自动续传）；同时为每个排队卡片新增完整右键/长按菜单（立即优先传输、提到最前、提前一位、推后一位、推到最后、取消此任务、清空全部队列）。
                  </li>
                  <li>
                    <strong>彻底根治「重试产生多条重复进度条」与「一方停止、另一方进度不清理」的同步缺陷</strong>：修复跨网 <code>ChunkCancel</code> 未写入 <code>cancelled_ids</code> 导致 6 个下载线程复活僵尸进度条的深层漏洞，新增局域网 <code>POST /api/v1/cancel/:id</code> 双向即时取消通道与冗余 MQTT 取消通知，且接收端收到同文件重试握手时自动废止旧任务、前端对已取消 ID 永久屏蔽复活——<strong>发送方或接收方任意一方点击停止，另一方均在毫秒内同步中止并彻底清理全部进度条</strong>。
                  </li>
                  <li>
                    <strong>深度重构底层传输算法，解决大文件降速与断流隐患（5 项核心加速与稳定性优化）</strong>：① 将正向/反向局域网 IP 探测由等待所有死虚拟网卡超时的 <code>join_all</code> 彻底改为<strong>首胜竞速（5–15ms 秒锁真实局域网 IP，不再因 Hyper-V/WSL/VPN 虚拟网卡拖慢而误退公网中转！）</strong>；② 正向局域网推送同步升级为全磁盘零内存流式读写（支持多 GB 大文件）；③ 跨网流水线引入 <strong>12 片滑动窗口背压控制 + 4 路稳态上传 / 6 路并发下载 + 2MB 超大文件分片</strong>，并修复上传线程捕获过期 MQTT 客户端与误封禁 <code>temp.sh</code> 的核心缺陷，大文件传输不再触发限流雪崩；④ 接收端进度回执改为<strong>增量 Delta <code>have_pieces</code></strong>（降低 90%+ MQTT 信令流量，根治大文件传输中 EMQX 限流断连）；⑤ 放宽单片总超时至 45s、缩短单次抖动冷却至 20s，弱网稳定性大幅跃升。
                  </li>
                  <li>
                    <strong>简洁模式设置窗减负</strong>：「仅限局域网直连（禁用公网中转）」开关下方的大段公网中转说明仅在<strong>标准模式</strong>中展开展示；在<strong>简洁模式</strong>中自动隐藏并收纳至悬停气球提示信息中，界面更清爽。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.31.0</h4>
                <ul>
                  <li>
                    <strong>彻底打破 100 MB 传输限制，全链路升级低内存 GB 级磁盘流式传输（同局域网不限大小 + FAT32 4GB 分区检测）</strong>：移除旧版 100 MB 硬编码拦截，将发送端反向局域网拉取（<code>/api/v1/lan-pull/:id</code>）、跨网 6 并发分片读取、SHA-256 校验以及接收端拼盘/落盘全部重构为磁盘流式读写（内存恒定 &lt;10 MB，iPhone 传大文件不再爆内存）；<strong>同局域网直连彻底不设文件大小上限</strong>，仅自动检测目标目录所在磁盘是否为 <strong>FAT32（及 FAT16/FAT12）</strong> 并对 &gt;4GB 文件弹出明确更换分区提示；跨公网免费中转上限放开至 <strong>2GB</strong>（&gt;500MB 弹出温馨耗时提示）。
                  </li>
                  <li>
                    <strong>密码学端到端加密全面加固（PBKDF2-HMAC-SHA256 + 每文件独立随机密钥）&amp; 「仅限局域网直连」安全开关</strong>：跨网口令派生升级为 10 万次迭代 RFC 2898 <code>PBKDF2-HMAC-SHA256</code>（连接时仅算 1 次并缓存，传输速度 0 损耗），且每次文件传输独立生成一次性随机 256 位文件密钥加密各分片；在「软件设置」与「使用说明」新增「<strong>仅限局域网直连（禁用公网中转）</strong>」开关及透明的公网中转安全说明，涉密场景可一键彻底禁止公网中转。<em>（提示：因口令派生升级至 v3 强哈希通道，请将互联设备同步更新至 v0.31.0）</em>
                  </li>
                  <li>
                    <strong>修复树莓派 / Linux / Debian 关闭窗口后任务栏无托盘图标的问题</strong>：在 <code>.deb</code> 安装包显式声明 <code>libayatana-appindicator3-1 | libappindicator3-1</code> 运行期依赖，为 Linux 托盘图标指定稳定的用户缓存目录 <code>temp_dir_path</code> 并置顶「显示主界面」菜单项（彻底适配 Raspberry Pi OS Wayfire / labwc / PIXEL 面板）；同时增加 DBus <code>StatusNotifierWatcher</code> 存活探测，若极简桌面未启用系统托盘则关闭时自动最小化到任务栏，确保始终有图标可一键唤回。
                  </li>
                  <li>
                    <strong>精细化拖拽悬停边框高亮 &amp; 优先稳定产出 macOS Universal 安装包</strong>：「选择文件 文件夹」按钮拖拽悬停改为与设备框完全一致的<strong>纯青蓝高亮边框与发光外晕</strong>（保留原按钮蓝底更协调）；CI 将 macOS 桌面构建恢复至高可用 <code>macos-15</code> 并让 iOS 构建串行排队其后，确保 macOS <code>universal.dmg</code> 第一时间稳定出包。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.30.0</h4>
                <ul>
                  <li>
                    <strong>文件传输排队机制与多任务进度队列卡片</strong>：传输文件进行中时不再禁用文件/文件夹选择、拖拽投递、推送文件与历史重传按钮，可随时继续追加同设备或跨设备传输任务；任务自动按提交顺序进入 <strong>FIFO 传输队列</strong>（各自快照目标设备与目标目录标签），当前进度条右上实时提示「后续 N 个任务排队中」，下方同步展开独立的排队进度条卡片（展示顺位编号、文件名、目标设备、等待进度条及单项取消/一键清空队列），当前任务完成或停止后自动无缝衔接下一任务；同时支持收发双向独立进度条并行展示不闪烁。
                  </li>
                  <li>
                    <strong>拖拽悬停高亮「选择文件 文件夹」按钮</strong>：从系统资源管理器或 Finder 拖拽文件/文件夹悬停至快传区「选择文件 文件夹」按钮上、松手之前，按钮立即切换为醒目青蓝荧光高亮与发光外框，并提示「松开即可载入待推送区」，操作反馈一目了然。
                  </li>
                  <li>
                    <strong>优化 macOS 云端出包并发调度</strong>：将 macOS Universal 桌面构建与 iOS 构建分离至独立 Apple Silicon Runner 池，避免同池排队超时，四端发版更稳更快。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.29.0</h4>
                <ul>
                  <li>
                    <strong>大幅提速局域网满速传输（50–100 MB/s）与多 TCP 并发跨网流水线</strong>：局域网直传升级全局复用 <code>TCP_NODELAY</code> 连接池 + 零拷贝 1MB 分片流 + 接收端 1MB <code>BufWriter</code> 写缓冲（移除多余同步刷盘阻塞，几十 MB 文件同网段秒传）；跨网流水线强制 <code>HTTP/1.1</code> 独立多 TCP 套接字并提升至 <strong>6 并发上传 + 6 并发下载</strong>（避免 HTTP/2 单连接队头阻塞，跨网吞吐成倍提升）；反向局域网拉取新增 1.35s 休眠 Wi-Fi 唤醒探测与失败即时回报信号。
                  </li>
                  <li>
                    <strong>彻底隔离 iOS「默认目录」与「iCloud 下载目录」</strong>：修复 iOS 端当目标目录为「默认目录」时，保存与收发记录点击「打开目录」误跳至 iCloud 下载目录的问题；严格按路径前缀与用途匹配 Security-Scoped Bookmark，并通过系统规范 <code>NSURL</code> 路径直达设置中指定的默认目录，二者绝不混淆。
                  </li>
                  <li>
                    <strong>恢复进度条丝滑缓慢的彩色流动渐变动效</strong>：保留当前舒缓宽幅蓝紫渐变样式，改用 GPU 硬件合成的 <code>::after</code> <code>translate3d</code> 无缝平移动画（4.8s 缓慢流动），彻底修复 macOS/iOS WKWebView 与 Windows WebView2 上渐变静止不流动的问题。
                  </li>
                  <li>
                    <strong>修复设备框排布/边框渲染瑕疵 &amp; 彻底优化手机版收发记录布局</strong>：设备框统一等宽并居中排布（第二行单个设备框不再左偏），优化 1px 流动边框层级与复选框对齐消除边角瑕疵；手机版收发记录改为上下两行网格（上方全宽完整显示设备名、时间与文件名，下方独立通栏显示「打开 / 打开目录 / 重传一次」按钮），彻底告别按钮挤压遮挡文字！
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.28.0</h4>
                <ul>
                  <li>
                    <strong>彻底根治「发送方瞬时 100% 落记录、接收方卡 1%」的同步缺陷</strong>：每次发送生成全新随机 <code>transfer_id</code>（彻底消除重发/重试同一文件误命中旧完成缓存的问题），移除 MQTT 回退中跳过 ACK 的分支；发送方强制校验接收方返回匹配的 <code>transfer_id + responder_id + confirmed_bytes == total_bytes + final_sha256</code> 落盘完成信号，未收到接收方真实落盘确认前绝不跳 100%、绝不写入收发记录！
                  </li>
                  <li>
                    <strong>新增「双向局域网满速直连（正向推送 + 反向局域网拉取）」</strong>：除发送端主动直连外，新增 <code>/api/v1/lan-pull/:id</code> 一次性令牌反向拉取通道——当 Windows 防火墙拦截入站连接导致 Mac/iOS 无法直推 Win10 时，接收端自动出站反向直连发送端满速拉取（30–100 MB/s），并实时回传落盘进度 0%→100% 严格同步！
                  </li>
                  <li>
                    <strong>实测修复国内跨网中转瓶颈，大幅提升跨网真实传输速度</strong>：实测定位并修复 <code>temp.sh</code> 使用 GET 下载误返回 HTML 导致解密全败的致命问题（升级为协议 v2 <code>POST</code> 原生二进制拉取，单路实测 600+ KB/s），移除已永久停服的 <code>0x0.st</code>；升级 <strong>4 并发上传 + 4 并发下载</strong>（≤8MB 自动 512KB 起步、&gt;8MB 标准 1MB 分片，≤128KB 小文件直走 0.3s 极速严格确认通道）。
                  </li>
                  <li>
                    <strong>优化 macOS 云端构建稳定性</strong>：CI 切换至高可用 <code>macos-15</code> Runner 双架构构建 <code>universal.dmg</code>，确保四端同步快速出包。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.27.0</h4>
                <ul>
                  <li>
                    <strong>彻底重写跨网连接底层，根治连接不稳定与掉线死锁</strong>：将 <code>rumqttc</code> 事件循环改造为 100% 非阻塞异步调度（所有订阅、发布与磁盘落盘全部脱离事件循环线程，彻底消除信道自死锁）；保活心跳精准调整为 20s 保持路由器/移动 NAT 映射常活，并支持同集群 <code>MQTTS (8883) ↔ WSS (8084)</code> 连续 3 次失败自动故障切换，连接稳如磐石。
                  </li>
                  <li>
                    <strong>彻底移除旧版 0→50% / 50→100% 两段式中转，升级极速自适应 1MB 分片流水线</strong>：修复原流水线主循环 <code>up_err_rx</code> 关闭后 100% CPU 空转死循环的致命缺陷；新增 4 节点 <strong>EWMA 实时测速 + 故障/限流 60 秒自动惩罚</strong>调度引擎（5s 极速建连、22s 单片超时、12 连接持久复用池），自动锁定本网络最快健康节点并彻底绕开慢/卡顿节点；支持 3 并发上传 + 4 并发下载边发边收，丢包/单片出错自动零重传补发或换节点自愈，传送速度大幅跃升。
                  </li>
                  <li>
                    <strong>发送端与接收端进度条 100% 严格同步一致（0%→100%）</strong>：完全取消任何先传后收的两段式估算，双端进度条（字节数、百分比与实时速率）严格由接收端已落盘确认的单一真值毫秒级同步驱动（≤2MB 文件自动按 512KB 起步流水线、&gt;2MB 按 1MB 流水线），完成回执支持双发冗余与断点状态缓存，确保双端严丝合缝走完 0%→100%。
                  </li>
                  <li>
                    <strong>全新实时在线监控好友式设备列表（在线彩色自动点亮 / 离线灰色显示）</strong>：持久化记住同密码通道内的已知设备（<code>known_room_peers.json</code>），6s 周期实时心跳 + 3s 状态看门狗（24s 未响应自动变灰、退出软件立即发送离线通知）；同口令通道内任意设备上线瞬间自动彩色点亮并排至前列，离线自动转为灰色「离线」卡片（保留勾选记忆、右键可移除旧设备），刷新按钮回归手动强行重连刷新。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.26.0</h4>
                <ul>
                  <li>
                    <strong>彻底修复设备频繁掉线 & 强化「刷新」一键重连节点</strong>：MQTT 保活时间由 15s 提升至 45s、跨网设备离线宽限由 35s 延长至 95s、局域网设备宽限由 25s 延长至 70s，彻底告别高负载传输或短暂波动时的误掉线；快传区「刷新」按钮升级为完整重连节点（<code>cloud_reconnect_room</code>），带「刷新中...」动效与在线节点数回执。
                  </li>
                  <li>
                    <strong>强化 1MB 分片流水线稳定性 & 双端进度条 100% 严格同步一致</strong>：1MB 流水线握手等待放宽至 6 秒、双并发上传错峰 350ms 防限流且单片支持 3 次多节点重试，取消发送端 2% 预跳；局域网直连每 80ms 轮询接收方实际落盘字节，双端进度条严格由接收方已落盘字节驱动 0%→100% 严丝合缝；进度条流动渐变改为更舒缓柔和的宽幅蓝紫渐变，并新增进度条右键菜单（暂停/继续、重试、重传、停止、刷新重连）。
                  </li>
                  <li>
                    <strong>批量/文件夹任务系统通知合并为单条 & 顶层目录精准打开</strong>：同批次多文件或整文件夹传送仅在静默合并后推送 1 条系统通知，不再刷屏；收发记录「打开目录」自动收敛至本次选中的顶层文件/文件夹（不再罗列全部子文件），单文件或单文件夹直接打开所在目录，多项目时展示「打开所有目录」与对应顶层项。
                  </li>
                  <li>
                    <strong>修复浮动菜单滚动即消失 & iOS 长按菜单 / iCloud 下载目录直达</strong>：修复全局 <code>scroll</code> 捕获监听误关闭滚动菜单的问题；iOS 长按菜单中的「打开 / 打开目录」与按钮功能完全一致；修正 iOS <code>shareddocuments://</code> 剥离 <code>/private</code> 前缀直达具体子目录，并在快传区目标目录栏新增一键「授权 iCloud 下载目录」快捷标签；「选择文件 文件夹」按钮支持直接拖入文件/文件夹暂存。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.25.0</h4>
                <ul>
                  <li>
                    <strong>全新 1MB 分片流水线边发边收算法 & 发送/接收进度条 100% 严格同步一致</strong>：跨网传输彻底告别「0→50% 上传 / 50→100% 下载」两段式割裂，升级为 1MB 加密分片 2 并发流水线边发边收（<code>RelayStreamStart</code> + <code>RelayPieceOffer</code> + <code>RelayStreamProgress</code>）；双端进度条严格以接收方已落盘确认字节数为唯一真值（0%→100% 毫秒级贴合），任意阶段点击「停止」双端即时中止；同时恢复鲜明流畅的彩色流动渐变进度条动效。
                  </li>
                  <li>
                    <strong>iOS 原生「文件 App」目录浏览器 + iCloud 云盘下载目录永久安全书签</strong>：iOS 版设置窗点击「保存目录」直接呼出系统原生 <code>UIDocumentPickerViewController</code> 文件夹浏览器（如同桌面 Finder）；新增「iCloud 云盘『下载』目录授权」一次授权持久 Security-Scoped Bookmark，授权后凡收到「下载目录 / Downloads」文件均全自动静默直存 iCloud 云盘下载目录。
                  </li>
                  <li>
                    <strong>iOS 收发记录与实时剪贴板新增「打开目录」按钮</strong>：手机端文件条目与「打开」并排提供「打开目录」按钮，点击直接调用系统默认「文件」App 进入文件所在目录。
                  </li>
                  <li>
                    <strong>设备框自然分组智能换行 & 英文模式系统通知全英文</strong>：超长设备名（如 <code>CineeMacMini - macOS 27.3.1 Golden Gate</code>）换行时优先在「设备名」与「- 系统版本」自然分界处换行，避免末尾孤词；英文模式下所有系统通知标题与正文全面本地化为纯英文。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.24.0</h4>
                <ul>
                  <li>
                    <strong>彻底根治 Windows 托盘双图标（「CineeCatch v0.23.0」+「CineeCatch 妙捕」）</strong>：通知气泡改用 <code>NIS_HIDDEN</code> 隐藏状态并在发送至操作中心后立即 <code>NIM_DELETE</code>，桌面托盘始终保持唯一图标。
                  </li>
                  <li>
                    <strong>桌面端拆分「开机自动启动」与「开启自动隐藏」双开关 & 全新出厂默认参数</strong>：新增 Windows 注册表 / macOS LaunchAgents / Linux autostart 原生开机自启；首次安装默认生成 <code>CC-YYYY-MM-DD-HHMMSS</code> 加密口令、简体中文、跟随系统主题、简洁模式(默认)、关闭开机自启与系统通知、多屏默认合并截图、主机名兜底 <code>CineeCatch C01</code>、默认保存目录读取系统「文档」目录（兜底 <code>C:\Scenarios\CineeCatch</code>）、默认原生离线 OCR，目标目录默认提供「默认目录」与「下载目录 / Downloads」。
                  </li>
                  <li>
                    <strong>「选择文件 / 文件夹」支持整文件夹递归快传 & 跨系统文件名/路径过长自动兼容</strong>：支持多选文件或递归传送整个文件夹并保留目录层级；遇到跨系统非法字符、Windows 保留名或超长路径时自动重命名/扁平化并向双端弹出原因与最终保存路径提示。
                  </li>
                  <li>
                    <strong>macOS 托盘菜单全中英文分离与扩展 & 精准全区域拖拽命中</strong>：托盘菜单中文仅显示完整中文功能名、英文仅显示英文并补齐「图转文字」「隔空快传」「使用说明」「更新日志」；基于 <code>wry</code> 源码确认 macOS 逻辑坐标并结合 WebKit 原生 <code>dragover</code> 像素级坐标，彻底修复设备框仅右上角可拖拽的问题。
                  </li>
                  <li>
                    <strong>设备框等宽等高统一网格、Win 不隐藏主窗零点击即刻吸附、iOS 默认应用打开与 iCloud 下载增强</strong>：所有设备卡片按最长名称统一等宽等高并自动 3→2→1 排布；Windows 截图窗口通过 <code>AttachThreadInput</code> + 主线程聚焦实现关闭隐藏主窗后无需点击即可吸附画框；iOS 打开文件改用持久化 <code>UIDocumentInteractionController</code> 唤起系统默认应用；iOS 收到 <code>Downloads</code> 目标文件时优先写入 iCloud 云盘并在沙箱受限时自动拉起系统导出至 iCloud 云盘下载目录。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.23.0</h4>
                <ul>
                  <li>
                    <strong>彻底根治跨设备传送丢文件假成功（目标身份绑定 + 防 ACK 串台）</strong>：确定性传输 ID 纳入目标设备 <code>target_id</code>，局域网探活与 HTTP 上传新增 <code>x-target-id</code> / <code>receiver_id</code> 双重核验，跨网中继与分片回执新增 <code>responder_id</code> 严格匹配，杜绝多设备同时在线或重连时被其他设备回执误判成功、导致目标端无记录的问题。
                  </li>
                  <li>
                    <strong>发送方与接收方进度条严格 1:1 实时同步</strong>：局域网直连新增 <code>/api/v1/transfer-progress/:id</code> 实时落盘字节轮询，发送方进度条直接驱动于接收方实际写入进度；跨网中继新增 0%→50% 上传进度广播（<code>RelayUploadProgress</code>）与 50%→100% 统一字节百分比算法，双端进度严丝合缝。
                  </li>
                  <li>
                    <strong>系统层单实例唯一运行 & Win10 任务栏图标修复</strong>：Windows 通过内核级命名互斥锁（<code>CreateMutexW</code>）+ 本地唤醒 IPC、macOS/Linux 通过本地唯一端口锁彻底禁止多开分身，再次启动自动唤醒已有主窗；Windows 启动显式注入 128×128 与 exe 内嵌 <code>WM_SETICON</code> 图标，修复 Win10 任务栏白图标问题。
                  </li>
                  <li>
                    <strong>新增「Downloads」系统下载目录标签 & iOS iCloud 云盘下载与默认应用打开</strong>：目标保存目录新增内置 <code>Downloads</code> 标签，自动映射各系统默认下载目录（iOS 优先直达 iCloud 云盘下载目录并开启文件 App 可见）；移动端实时剪贴板与收发记录放开「打开」按钮并升级 iOS <code>UIWindowScene</code> 顶层视图调用系统默认应用打开。
                  </li>
                  <li>
                    <strong>iOS 快捷指令一键联动截屏 & 手机选文件防黑屏流式暂存</strong>：iOS 截图工作台新增一键拉起 <code>shortcuts://run-shortcut</code> 快捷指令联动与内置配置指南及剪贴板多次重试读取；移动端选文件改用 Rust 零内存拷贝与 1.5MB 分块流式写入 + 防重入锁，根治 iOS 选大文件黑屏无响应。
                  </li>
                  <li>
                    <strong>macOS 全链路专项修复（录屏权限循环 / 截屏涂鸦蓝屏 / 滑杆残影 / 拖拽命中）</strong>：截屏前先通过 <code>CGPreflightScreenCaptureAccess</code> 单次检测并提供一键「重置录屏权限」（<code>tccutil reset</code>）解除升级签名缓存；截屏画布限制安全显存上限并禁用 WKWebView 原生蓝框拖拽选区；白板笔画粗细改用纯自定义 Pointer 滑杆彻底消除 macOS 残影；修正 Retina 物理坐标优先除 DPR 命中，设备框全区域拖拽精准响应；桌面端不隐藏窗口截屏时亦自动吸附自身窗口且首帧即高亮光标下目标。
                  </li>
                  <li>
                    <strong>界面精修（设备框自适应单行 / 蓝色按钮边缘 / 中文侧栏居中 / 简洁模式去噪）</strong>：设备卡片优先加宽单行展示（3→2→1 自适应换行）；修复主按钮 1px 透明边框渐变错色边缘；Win10 中文模式左侧栏图标与文字整体居中；简洁模式隐藏多余空状态文字并全部收纳入悬浮气球提示。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.22.0</h4>
                <ul>
                  <li>
                    <strong>铁律级双向互勾隐私安全保护（发送端 + 接收端双重强制拦截）</strong>：彻底移除未勾选设备时的全房间广播兜底；发送端严格仅向双向互勾设备发送（含拖拽至设备框）；接收端在局域网 HTTP 与跨网加密通道均新增 <code>is_sender_allowed</code> 服务端拦截，未勾选设备绝不接收任何文件或剪贴板数据。
                  </li>
                  <li>
                    <strong>找回区域截图选框 & 数学级零接缝彩色流动虚线</strong>：修复 <code>.overlay-canvas</code> 定位层级被底图遮挡导致区域截图画框不可见的问题；待推送文件缓存框通过 <code>ResizeObserver</code> 按精确周长等分虚线周期，彻底消除左上角虚线循环接缝。
                  </li>
                  <li>
                    <strong>正宗原生系统通知（Windows 持久化自身图标 + macOS 原生通知中心）</strong>：Windows 改用持久化 Win32 <code>Shell_NotifyIconW</code>（<code>NIIF_USER</code> + 自身 exe 图标），彻底告别 PowerShell 风格；macOS 改用原生 <code>NSUserNotificationCenter</code> 显示应用自身图标。
                  </li>
                  <li>
                    <strong>iOS 原生文件打开、文件 App 目录直达、后台保活与快捷指令增强</strong>：手机端点击「打开」拉起原生 <code>UIActivityViewController</code> 应用选择器/预览，「打开目录」通过 <code>shareddocuments://</code> 直接拉起系统「文件 App」进入对应目录；切后台自动申请 iOS <code>beginBackgroundTask</code> 延长传输保活，回前台秒级重连与提取 <code>cineecatch://</code> 快捷指令动作并接入原生 <code>UIPasteboard.generalPasteboard.image</code> 读取。
                  </li>
                  <li>
                    <strong>手机端全区域长按等效右键</strong>：补齐目标保存目录标签的长按菜单支持，确保全应用所有桌面可右键区域在手机端均支持长按弹出完整菜单。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.21.0</h4>
                <ul>
                  <li>
                    <strong>杜绝批量丢文件假成功、大文件真断点续传与进度条精准同步</strong>：接收端严格在文件写入磁盘并 SHA-256 校验通过后才发送 <code>complete: true</code> 确认；跨网中继新增发送端 30 分钟 URL 缓存与接收端磁盘 <code>.relay_part</code> 持久化 + 14 秒防卡顿看门狗，点击重试直接从断点续传不再回 0%；接收端「停止」与「刷新重连」按钮即刻生效，且局域网直连后台预探测升级为 1.2s 并发探测。
                  </li>
                  <li>
                    <strong>目标目录无效时发送端与接收端双端同步气球提醒</strong>：无论是局域网 HTTP 还是跨网中继/MQTT，当接收端目标路径无法创建并回退至默认目录时，回退原因自动随确认回传，发送端与接收端同时弹出气球提示。
                  </li>
                  <li>
                    <strong>告别 PowerShell 标题，升级原生 Windows 系统通知</strong>：Windows 平台改用原生 Win32 <code>Shell_NotifyIconW</code> (<code>NIF_INFO</code>) 携带 CineeCatch 自身图标与标题推送至系统通知中心；Linux 补充 <code>-a CineeCatch</code>。
                  </li>
                  <li>
                    <strong>彻底根治截屏蓝屏/深色空白卡顿 & iOS 快捷指令 <code>cineecatch://</code> 一键截屏联动</strong>：截屏遮罩层将 4K/Retina 冻屏底图独立为 GPU 缓存静态 <code>&lt;img&gt;</code>，避免每次鼠标移动重分配 60MB 画布显存导致蓝屏无响应；iOS 注册 <code>cineecatch://capture-clip</code> 与 <code>cineecatch://capture-full</code> URL Scheme，配合系统「快捷指令 + 轻点背面」一键截屏并跳入裁剪/预览。
                  </li>
                  <li>
                    <strong>macOS 拖拽设备精准命中、滑杆零残影与界面细节全面精修</strong>：修复 macOS Retina 拖拽文件命中偏移至左侧设备的坐标缩放 bug；自定义绘制 <code>stroke-slider</code> 彻底消除 macOS WKWebView 拖动白色残影；左侧栏中英文图标与标题严格左对齐、左下角更名为「更新日志」；目标目录改为「新建目录标签」且浏览/加号钮等宽；进度条卡片新增彩色流动外框，待推送缓存框改为细腻 <code>5 4</code> 短虚线零跳动循环。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.20.0</h4>
                <ul>
                  <li>
                    <strong>终结不隐藏主窗按 <code>Alt+S</code> 死机</strong>：全局快捷键改为按键释放（<code>Released</code>）触发，主窗可见且不隐藏时复用与点击「区域截图」按钮完全一致的前端调用链路，彻底避开 Windows <code>Alt</code> 模态菜单循环死锁。
                  </li>
                  <li>
                    <strong>传输暂停/停止 64KB 流式即时生效</strong>：将 <code>TransferControl</code> 接入 HTTPS 64KB 分块上传流，点击暂停立刻挂起传输、点击停止立即中断网络流。
                  </li>
                  <li>
                    <strong>设置窗新增「系统通知推送」开关 & 实时剪贴板新增「复制」胶囊钮</strong>：用户可在设置中自由关闭/开启 OS 系统通知队列；实时共享剪贴板非空时顶部并排提供「复制」「清空」小胶囊按钮。
                  </li>
                  <li>
                    <strong>白板轻淡微点、定宽长滑杆 & 右键菜单真实尺寸智能贴边</strong>：白板点阵改为 0.85px 柔和淡点不干扰涂鸦；桌面画笔滑杆加长至 118px 且圆点定宽 16px 槽位绝不撑宽外框；白板与收发记录右键/长按菜单通过 <code>useLayoutEffect</code> 实测宽高防裁切。
                  </li>
                  <li>
                    <strong>无缝彩色流动虚线、单循环流动进度条 & 手机菜单去重</strong>：待推送文件缓存框采用 <code>pathLength=200</code> + 镜像渐变消除跳动与左上角接缝；进度条升级清爽单循环蓝紫流动渐变；修复手机长按记录重复「打开目录」并完善移动端提示。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.19.0</h4>
                <ul>
                  <li>
                    <strong>主线程创建截图叠加窗，根治不隐藏主窗按 <code>Alt+S</code> 死机</strong>：将 <code>WebviewWindowBuilder::build()</code> 调度至 Win32 STA 主线程执行，彻底消除 Tauri v2 WebView2 跨线程创建死锁。
                  </li>
                  <li>
                    <strong>官方 <code>SHCreateShellItemArrayFromIDLists</code> 彻底修复 Windows 单/多文件拖出</strong>：替换不兼容绝对路径的 <code>CIDLData_CreateFromIDArray</code>，使用官方 <code>IShellItemArray::BindToHandler(BHID_DataObject)</code> 构建原生 Explorer 拖拽对象，单文件与多文件均可直接拖出桌面。
                  </li>
                  <li>
                    <strong>修复传输暂停自动继续、跨平台路径校验与发送方回退提醒</strong>：HTTPS 中继循环真正挂起响应暂停/继续；Linux/macOS 自动拦截 Windows 盘符路径并回退默认目录（不再建出 <code>C:\...</code> 文件夹），发送方与接收方同步气球提醒；Windows 系统通知中心采用已注册 AUMID 稳定弹出系统通知。
                  </li>
                  <li>
                    <strong>屏蔽 iOS 长按系统菜单 & 手机收发记录完整操作菜单</strong>：全局禁用 <code>-webkit-touch-callout</code> 消除系统 Share/Copy 弹窗，手机端长按文件记录直接提供打开、打开目录、重传一次等完整选项。
                  </li>
                  <li>
                    <strong>树莓派双设备名去重、英文翻译补全、白板密集网格与视觉细节</strong>：按设备名与 ID 合并局域网/跨网设备彻底消除树莓派重复项；补齐英文模式下 <code>(Cloud)</code> 与 AI 测试提示；收发记录统一界面字体并将「打开目录/重传一次」改为有外框胶囊小按钮；白板 100% 网格密度加倍、右键菜单智能防裁切；待推送缓存框改用更慢更细的 1px 彩色渐变流动虚线，所有进度条升级像素级恒速流动彩色渐变。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.18.0</h4>
                <ul>
                  <li>
                    <strong>彻底根治「不隐藏主窗口」时按 <code>Alt+S</code> 死机</strong>：Windows 截屏枚举自动跳过本进程 PID，彻底消除后台线程向 WebView2 主窗发送同步消息引起的 Win32 死锁。
                  </li>
                  <li>
                    <strong>彻底修复 Windows 收发记录单/多文件拖出桌面</strong>：弃用与 WebView2 OLE 冲突的 HTML5 <code>draggable</code>，改用指针拖动直接唤起 Windows Shell 原生 <code>SHDoDragDrop</code>（彻底告别白块与禁止符号）。
                  </li>
                  <li>
                    <strong>新增跨平台 OS 系统通知队列</strong>：快传文件收发完成及目标目录无效回退至默认目录时，自动推送非阻塞系统通知；图转文字等即时任务不打扰系统通知栏。
                  </li>
                  <li>
                    <strong>OCR 切页保活防重跑 & 手机端长按等同右键</strong>：保持图转文字页签常驻内存，切走再切回保留结果绝不重复耗费算力与 Token；手机端截图预览、OCR、实时剪贴板全面支持长按呼出菜单；修复手机端截图弹 3 项选择菜单与全屏截图卡死问题。
                  </li>
                  <li>
                    <strong>白板全屏填满自适应、开机自动隐藏开关与视觉精修</strong>：白板自动填满主窗全部空白并随窗缩放；设置窗新增「开机自动隐藏」开关（默认关闭）；待推送文件缓存框升级真彩色 SVG 流动虚线边框；所有进度条彩色渐变流畅滚动；简洁模式手机截图双钮并排一排；收发记录标题新增图标。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.17.0</h4>
                <ul>
                  <li>
                    <strong>底层高速抗断传输引擎重构</strong>：引入全局持久化 HTTP/2 连接池（消除多图重复 TLS 握手）、64KB 实时流式上传进度（顺滑推进永不卡死）、4 节点轮询防限流、接收端 HTTP <code>Range</code> 真断点续传下载与 4× 提速 32KB AIMD 保底通道；断点续传直接从断点百分比起跑，接收方中断新增重试横幅。
                  </li>
                  <li>
                    <strong>根治 <code>Alt+S</code> 快捷键截图偶发死机</strong>：新增原子防重入锁、6 秒底层截屏超时保护并禁用隐藏窗口抢焦点，彻底杜绝快捷键连按或 WebView2 焦点死锁。
                  </li>
                  <li>
                    <strong>极简模式全功能右键化 & 侧栏精修</strong>：极简模式下截图/白板/OCR 隐藏辅助按钮并全部收入空/非空完整右键菜单；左侧栏收窄、品牌字号微调、四组导航与三枚功能按钮统一对齐居中；设置窗取消与保存按钮等宽配图标。
                  </li>
                  <li>
                    <strong>白板智能有效区域裁剪导出 & 宽屏 17 色自适应</strong>：无边界白板宽高双向随窗口自由缩放，导出自动按绘制有效边界裁剪并对超大尺寸安全拦截提示；桌面宽窗与手机横屏自动展开完整 17 色。
                  </li>
                  <li>
                    <strong>隔空快传布局与动态流动美学升级</strong>：目标保存目录独立上移至设备与剪贴板之间；剪贴板/文本非空呈现 1px 流动彩色边框与蓝色主按钮（空态灰置禁按），待推送文件缓存框升级流动虚线边框；实时剪贴板新增「清空」胶囊按钮与右键清空；全部进度条升级流动彩色渐变，传输控制与记录小按钮全面胶囊化。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.16.0</h4>
                <ul>
                  <li>
                    <strong>无边界无限缩放/平移专业白板（含切换保活）</strong>：白板升级为全区域自适应无边界无限画布，左键专注绘画，中键拖动平移，滚轮或左+中键同时拖拽平滑缩放，右键（手机端长按）呼出含 150% / 200% / 50% / 100% 还原的完整菜单；手机端支持双指捏合缩放与平移；切换页签绝不清空画作；桌面 10 工具紧凑居中、宽窗自动恢复完整 12 色、手机端滑杆与回退/重做/清涂鸦合并同排。
                  </li>
                  <li>
                    <strong>多文件双进度条、严格单调进度防回跳 & 零丢文件保障</strong>：多文件传输实时显示「单文件进度 + 总进度」双进度条；后端与前端双重锁定单调进度彻底根治跳回 0% 问题；内置单文件自动退避重试与防限流节拍，解决 iOS 相册多图传 Windows 漏图问题。
                  </li>
                  <li>
                    <strong>Windows & macOS 原生系统级单/多文件拖出</strong>：底层直接接入 Windows Shell <code>SHDoDragDrop</code> 与 macOS AppKit <code>NSDraggingSession</code>，收发记录中单文件或多文件均可直接拖出至桌面、资源管理器或访达。
                  </li>
                  <li>
                    <strong>iOS 微信「用其他应用打开」彻底生效 & 双屏跨屏区域截图</strong>：将 iOS <code>LSSupportsOpeningDocumentsInPlace</code> 修正为 <code>false</code> 并加入前台轮询，微信分享文件直接拷贝入沙盒 Inbox 并自动跳转快传区缓存框待推送；双屏模式下区域截图支持在双屏任意空间及跨屏画框；修复「截图时隐藏窗口」开关不持久化与 Windows 选目录「桌面没有供标记使用的对象」报错。
                  </li>
                  <li>
                    <strong>全新「标准模式 / 简洁模式」开关、胶囊小按钮与秒级命名</strong>：设置窗新增简洁模式隐藏冗余提示与按钮（移至悬停气球与弹窗提示）；导出文件命名统一精确到秒（如 <code>CineeCatch Capture 2026-12-22 134123.png</code>）；修复安装包/标题栏版本号与 1px 流动细边框细节；小按钮全面升级胶囊风格。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.15.0</h4>
                <ul>
                  <li>
                    <strong>根治 iOS 传文件 <code>os error 2</code> 报错</strong>：后端统一规范解码 <code>file://</code> URI 路径，移动端选取文件后立即通过安全域暂存至应用自有缓存目录，彻底消除找不到路径报错。
                  </li>
                  <li>
                    <strong>隔空快传全新「待推送文件缓存框」</strong>：桌面端「选择文件」、手机端三按钮及微信「用其他应用打开」跳转进来后，统一先进入临时文件缓存框清晰展示待发内容，点击「推送文件」才真正发出（成功后自动清空）或点「移除文件」取消。
                  </li>
                  <li>
                    <strong>白板切换保活 & 极致单排工具色板滑杆</strong>：切换页签不再清空已绘制白板内容；10 个工具手机/桌面全部压缩至单排；色块、真实每格有效滑杆（1–12px）、回退/重做/清涂鸦合并同排并按宽度智能精简过渡色；主界面移除点阵/方格栏释放画布空间。
                  </li>
                  <li>
                    <strong>全界面统一 34px 标准按钮高度 & 亮彩 1.25px 蓝紫流动细边框</strong>：截图、预览 5 钮、白板、OCR、快传所有按钮统一 34px 标准高度且手机端单排紧凑；激活设备外框升级为高亮度 1.25px 蓝紫青粉渐变流动细线；手机端区域/全屏截图直接画框与直截并支持隐藏窗口开关。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.14.0</h4>
                <ul>
                  <li>
                    <strong>白板导出纯净背景开关 & 白板/实时剪贴板全功能右键菜单</strong>：设置窗新增「白板导出图像背景」选项，可选择跟随当前点阵/方格或强制导出纯净纯白/纯黑背景；白板画布与实时共享剪贴板区域均支持右键全功能菜单。
                  </li>
                  <li>
                    <strong>全页面刷新保持当前位置</strong>：通过 <code>sessionStorage</code> 记忆当前所在页签，在白板、图转文字或隔空快传区点击「刷新」后稳稳停留在原页面，不再跳回截图区。
                  </li>
                  <li>
                    <strong>收发记录拖出真实图像/文件 & 「保存到指定位置」</strong>：修复拖动记录生成路径文本文件的问题，图像记录直接拖出真实 PNG 文件，右键提供「保存到指定位置...」（收发双方均适用）。
                  </li>
                  <li>
                    <strong>蓝紫流动细边框全平台兼容、拖拽强高亮 & macOS 统一下拉样式</strong>：重构激活设备蓝紫色渐变流动细线条动画（100% 兼容 Windows WebView2 与 macOS WKWebView）；拖放至扩大热区时设备框强高亮；统一 macOS 下拉框样式；OCR 识别结果四钮可压缩至极窄再换行。
                  </li>
                  <li>
                    <strong>修复 CI 偶发漏传 iOS IPA</strong>：移动端构建上传前自动确保 Release 已创建并延长重试窗口，确保 Windows / macOS / Linux / Android / iOS 全部产物零遗漏。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.13.0</h4>
                <ul>
                  <li>
                    <strong>双向勾选始终可见 & 蓝紫流动渐变边框</strong>：对方未勾选您时仍保持可见（灰暗提示「等待对方勾选」），对方已勾选您而您未同意时显示紫蓝提示「对方已勾选 · 点此同意」；双方互检激活的设备外框升级为与 Logo 同色系的蓝紫渐变细线条缓慢流动效果。
                  </li>
                  <li>
                    <strong>多屏幕「分屏截图」与「合并截图（PNG 支持透明）」</strong>：多显示器环境下，设置窗屏幕下拉列表自动新增「分屏截图」和「合并截图」两项，合并模式按屏幕真实排列拼合大图，空白区域在 PNG 下自动透明。
                  </li>
                  <li>
                    <strong>iOS 微信分享 `Documents/Inbox` 自动接管 & 原生直达相册</strong>：主动扫描 iOS <code>Documents/Inbox</code> 目录并在 App 切回前台时立即接管自动发送至目标电脑；手机版「相册多选」直调原生相册选择器跳过多余菜单；修复 iOS 截图错乱，改为载入高清真实系统截图并支持全屏触摸画框裁剪。
                  </li>
                  <li>
                    <strong>收发记录拖拽复制 & 全界面图像右键全功能菜单</strong>：扩大桌面拖放命中热区；收发记录支持拖拽单/多文件与右键「复制剪贴板 / 传送到其它设备 / 复制到指定位置…」；截图预览、白板按钮统一命名为「复制图像 / 图转文字 / 隔空快传」，预览图与 OCR 图像右键同步开放全部对应功能。
                  </li>
                  <li>
                    <strong>CI 防错加固</strong>：动态读取版本号、增加并发锁与上传重试机制，杜绝 GitHub Actions 偶发误报。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.12.0</h4>
                <ul>
                  <li>
                    <strong>彻底修复 macOS 截屏窗口与元素自动吸附</strong>：移除失效的 <code>osascript</code> JXA 桥接，改用原生 CoreGraphics + CoreFoundation FFI (<code>CGWindowListCopyWindowInfo</code>) 毫秒级精准采集所有可见窗口、标题栏、内容区、菜单栏与 Dock（兼容 macOS 10.15+ Intel 与 Apple Silicon 及多显示器坐标）。
                  </li>
                  <li>
                    <strong>全局中文右键菜单 & OCR 清除图像</strong>：接管全局 WebView 右键菜单，中文界面下统一显示「刷新」（英文显示 Reload）；图转文字待识别图像有图时右键新增「清除图像」选项。
                  </li>
                  <li>
                    <strong>OCR 四钮严格等宽 2×2 换行 & 全区按钮紧致间距</strong>：识别结果 4 按钮改用 CSS Container Query + Grid，宽屏 4 列等宽、窄屏自动 2×2 等宽换行（杜绝 3+1 变形）；全界面同组按钮间距统一收紧至 3px。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.11.0</h4>
                <ul>
                  <li>
                    <strong>图转文字左右严丝合缝对齐 & 空态大图标</strong>：左右标题同高对齐，右侧 4 按钮组与左侧「开始图转文字识别」等高且窄屏自动换行不溢出；空态改为大图标 +「暂无识别结果」，长提示移入气球。
                  </li>
                  <li>
                    <strong>AI 大模型测试连接、API Key 隐藏 & DeepSeek 诊断</strong>：设置窗 API Key 新增小眼睛隐藏保护与「测试连接」按钮；修复完整 <code>/chat/completions</code> 路径调用并针对纯文本模型返回清晰的多模态指引。
                  </li>
                  <li>
                    <strong>纯净机器名 + 精准系统版本名</strong>：本机仅保存纯净机器名，设备列表自动以标准英文标题格式显示 <code>MachineName - Windows 11</code> / <code>macOS 15.3 Sequoia</code> / <code>iOS 18.3</code>。
                  </li>
                  <li>
                    <strong>快传区统一超宽按钮 & 目录标签 Ctrl+C / 右键菜单</strong>：发送文本、推送剪贴板、发送照片/文件统一超宽居中标准按钮；实时剪贴板来源信息移至气球提示；目录标签支持点选后 <code>Ctrl+C</code> 复制路径与右键「复制 / 删除」菜单。
                  </li>
                  <li>
                    <strong>预览五钮居中 & 手机版真画框截图 / 系统文件直达</strong>：当前预览五个操作钮居中排列；手机版「区域截图」支持全屏触摸画框裁剪、「全屏截图」直接捕获当前画面预览；手机版「选择文件」直达系统文件浏览器。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.10.0</h4>
                <ul>
                  <li>
                    <strong>彻底根治系统拷贝粘贴失灵</strong>：无已勾选在线设备或关闭自动同步时完全不碰系统剪贴板；Windows 增加 <code>GetOpenClipboardWindow()</code> 零锁占用检测与 420ms 稳定防抖并放至后台线程；macOS 接入零锁原生 <code>NSPasteboard.changeCount</code>，彻底杜绝抢锁与延迟渲染卡顿。
                  </li>
                  <li>
                    <strong>设备双向互检互看 & 柔和未勾选样式</strong>：一方取消勾选另一方后，对端立即隐身不可见且暂停同步，需双方彼此勾选才可互看互传；未勾选设备改为柔和暗色卡片，仅图标变灰。
                  </li>
                  <li>
                    <strong>零缩放无感截屏过渡 & 笔刷粗细真实预览</strong>：Windows 禁用 DWM 弹出缩放动画并物理像素 1:1 对齐；macOS 锁定全空间浮动无动画窗口彻底消除虚拟屏切换；截屏工具条笔刷下拉支持实时粗细与当前颜色横线直观预览。
                  </li>
                  <li>
                    <strong>全面精简布局与移动端直达优化</strong>：设置窗密码口令默认 <code>*</code> 隐藏并配小眼睛切换（重开自动隐藏）；OCR 识别引擎与 AI 接口移入设置窗，结果区新增图标及居中四等宽按钮组；截图/白板按钮组居中留白；按钮简名为「区域截图」「全屏截图」「导入图片」并同步至移动端；iOS 快传改为「相册多选 / 拍照即传 / 选择文件」三钮直达，移除多余弹窗；刷新按钮加宽对齐。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.9.0</h4>
                <ul>
                  <li>
                    <strong>彻底根除跨网文件传输失败与卡慢（底层三大根因修复）</strong>：修复 E2EE HTTPS 中继解密魔数 <code>0xCE</code> 未识别导致 100% 退化至限流 MQTT 的致命 Bug；修复重试时 <code>cancelled_ids</code> 误拦截导致重传无效的问题；升级三节点高速 HTTPS 加密中继（<code>tmpfiles.org</code> / <code>litterbox</code> / <code>temp.sh</code> 自动重试）与多网卡并行局域网直连探测 + 60 秒路由缓存。
                  </li>
                  <li>
                    <strong>三层彻底消除同名重复设备</strong>：<code>device_id</code> 持久化写入本地配置重启不变；后端局域网与跨网房间按设备名+系统自动淘汰旧 ID；前端合并同一物理设备的局域网与跨网通道为单张卡片（同一设备绝不再重复显示，也不再重复发送两份文件拖慢速度）。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.8.0</h4>
                <ul>
                  <li>
                    <strong>互传指定目标保存目录（目录标签管理）</strong>：隔空快传新增「目标保存目录」标签区，支持随时新建、选取、删除目标设备路径或子目录标签；接收端目录存在则直接写入，不存在则自动创建，若无权限或路径无效则友好提示并安全回退至默认目录。
                  </li>
                  <li>
                    <strong>修复 iOS 从微信「用其他应用打开」无响应</strong>：接管 iOS 共享文件时立即复制暂存至应用自有目录防权限失效，并自动等待目标电脑重连就绪后即刻自动发出（离线时提供一键发送暂存条）。
                  </li>
                  <li>
                    <strong>修正左上角窗口版本号显示</strong>：Rust 原生窗口标题与托盘提示改为自动绑定 <code>CARGO_PKG_VERSION</code>，彻底杜绝标题栏版本号不一致问题。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.7.0</h4>
                <ul>
                  <li>
                    <strong>E2EE 加密 HTTPS 高速中继 + 双端同步进度条</strong>：跨网大文件（如 iPhone 相册多选照片传 Win11）采用 AES-256-GCM 端到端加密后通过 HTTPS TCP 高速通道传输（2-15 MB/s，失败自动回退 16KB 断点续传），发件方与收件方实时同步进度条、同步 100% 完成。
                  </li>
                  <li>
                    <strong>全面修复 macOS 问题 & 无感截屏体验</strong>：macOS 截屏改用无边框悬浮层彻底消除虚拟桌面切换、黑屏闪烁与主窗空白；新增 macOS CoreGraphics 窗口/标题栏自动捕捉；修复旧版 macOS WebKit 白板画笔无法绘制与日志导出 ACL 权限报错。
                  </li>
                  <li>
                    <strong>极简界面大改造 & iOS 体验打磨</strong>：大量精简文字说明并移至悬浮提示；同组功能按钮严格等宽成组；截图屏幕选择移至设置、隐藏窗口改为拨动开关、移除左下角快速截图钮；截屏工具条升级为单排智能定位 + 线宽下拉选项 + 经典双框复制图标，放大镜去除贯穿像素中心的细线；iOS 取消后台定时器轮询彻底消除反复「粘贴自」弹窗，移动端「发送照片或文件」改为简洁单卡点击弹窗选择；设置口令连接状态实时刷新。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.6.0</h4>
                <ul>
                  <li>
                    <strong>BitTorrent/迅雷级真断点续传与自适应拥塞控制</strong>：采用确定性文件指纹 + 磁盘分片缓存 (`.cineecatch_resume`) + 16KB 安全分片 AIMD 拥塞控制，断网/重试直接从已有分片续传不归零；同时支持跨网信令发现局域网 IP 自动升级满速 HTTP 直传。
                  </li>
                  <li>
                    <strong>专业级无闪黑框选截图</strong>：先渲染完冻屏再显窗，彻底消除黑屏闪烁；新增<strong>自动捕捉窗口/标题栏/子元素/任务栏/整屏</strong>、选区随时移动与<strong>四角四边 8 锚点缩放</strong>、拖拽角边自动弹出 <strong>12× 像素级放大镜 + 坐标/HEX/RGB 精准测量</strong>。
                  </li>
                  <li>
                    <strong>交互与日志完善 & 树莓派 ARM64 Linux 支持</strong>：设备勾选/取消状态永久记忆；拖入图像文件至实时共享剪贴板自动解码图像内容写入剪贴板；设置新增「运行日志」查看与导出；桌面端推送剪贴板与发送文件改为双排全宽长按钮；CI 新增 <strong>Linux ARM64 (`.deb` / `.AppImage`)</strong> 原生兼容树莓派 Raspbian 64 位系统。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.5.0</h4>
                <ul>
                  <li>
                    <strong>高速防卡死滑动窗口传输 & 完整传输控制</strong>：跨网大文件升级为 48KB 滑动窗口选择重传 (ARQ) 协议 + 同局域网自动满速 HTTP 升级，彻底消除传一半卡死问题；传输栏支持实时<strong>暂停、继续、重试、停止</strong>，历史记录支持一键<strong>重传一次</strong>。
                  </li>
                  <li>
                    <strong>修复 Windows 系统复制粘贴卡顿</strong>：剪贴板监听改用零锁 Win32 <code>GetClipboardSequenceNumber</code> 序号检测，杜绝后台轮询抢占系统剪贴板导致其他软件无法复制粘贴的问题。
                  </li>
                  <li>
                    <strong>隔空快传界面重塑 & 桌面分区拖拽传输</strong>：跨网口令、本机局域网与手动直连移至「软件设置」释放主界面空间；顶部已连接设备列表<strong>勾选彩色（自动共享剪贴板）/ 取消灰白（不自动同步）</strong>；桌面端支持将文件或文件夹直接拖到指定设备、实时共享剪贴板（等同 Ctrl+C）或发送按钮即刻传输。
                  </li>
                  <li>
                    <strong>多文件批量单条合并记录 & 系统「用其他应用打开」</strong>：一次发送多个文件或文件夹合并为单条记录，点击「打开 / 打开目录」弹出多文件与「打开所有文件 / 打开所有目录」菜单；iOS / Android 注册系统分享打开列表，微信等 App 中可直接选择 CineeCatch 发送；移动端设置新增「保存目录」选择器；统一文件命名规范为 <code>CineeCatch 类型 YYYY-MM-DD HHMM.ext</code>。
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.4.0</h4>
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
                  <strong>CineeCatch 妙捕</strong> · 遵循 GPL-3.0 免费开源许可协议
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
                <h4>🚀 v0.50.0 (Latest · Jan 2027)</h4>
                <ul>
                  <li>
                    <strong>Guaranteed Visible Main Window on First Launch &amp; Upgrades</strong>: Added <code>last_launched_version</code> tracking so brand-new installs and the first launch after upgrading ALWAYS unminimize, show, and focus the main window (even when &quot;Start Minimized&quot; is enabled); subsequent launches continue honoring user preference, and CineeCatch / CineeDrop OS auto-start entries are now cleanly isolated.
                  </li>
                  <li>
                    <strong>4-Stage Multi-Pool Apple CI Auto-Queue &amp; Failover Pipeline</strong>: Extracted macOS Universal (<code>.dmg</code>) + iOS (<code>.ipa</code>) builds into an idempotent composite action (<code>.github/actions/build-apple</code>) that automatically fails over across separate GitHub runner pools (<code>macos-15 → macos-15-intel → macos-26 → 120s cooldown retry</code>) whenever ARM64 runner queues time out, skipping already-uploaded artifacts automatically.
                  </li>
                  <li>
                    <strong>Fixed CineeDrop iOS Top Status Bar Overlap</strong>: Preserved <code>env(safe-area-inset-top)</code> padding inside <code>.app-flavor-drop .mobile-top-header</code> so the iOS signal/clock/battery bar never overlaps the CineeDrop brand title or action buttons.
                  </li>
                  <li>
                    <strong>Relaxed Desktop Minimum Window Width</strong>: Lowered desktop minimum dimensions for both CineeCatch and CineeDrop from <code>820×580</code> / <code>720×560</code> to a sleek <code>380×480</code>, allowing narrow side-docked desktop layouts without clipping.
                  </li>
                  <li>
                    <strong>Unified Full-Width Passphrase Input Across CineeCatch &amp; CineeDrop</strong>: Removed the legacy <code>215px</code> fixed width on <code>.passphrase-input-wrap input</code> so both products share identical full-stretch flex layout whenever horizontal space is available.
                  </li>
                  <li>
                    <strong>Equal-Width Capsule Buttons on CineeDrop Desktop Header</strong>: Upgraded top-right User Guide, Change Log, and Settings buttons in CineeDrop Desktop into a clean 3-column equal-width capsule pill group.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.49.0</h4>
                <ul>
                  <li>
                    <strong>Strict Bidirectional Sender ↔ Receiver Synchronization &amp; Small-File Stall Fix</strong>: ① Expanded <code>TransferStatusSync</code> to carry filename, byte progress, percent, batch counters (<code>batch_index/batch_total</code>), pause/stall, cancel, and error states so the Receiver immediately renders matching file rows and the bottom Overall Progress bar even during initial route negotiation or <code>≤ 128 KB</code> MQTT small-file transfers; ② Fixed the multi-device small-file 60s stall bug where QoS 0 dropped 1-chunk folder files and final-window timeouts only resent <code>WindowSync</code>—small files (≤ 4 chunks) and all retries now use guaranteed <strong>QoS 1</strong> delivery with instant missing-start healing on both sides; ③ Synchronized LAN initial progress &amp; error/cancel propagation and raised inter-file bridge grace to 45s so neither side ever drops progress prematurely.
                  </li>
                  <li>
                    <strong>Fixed Missing Windows 11 System Notifications</strong>: Replaced silent-dropped unpackaged WinRT toast calls with a native reusable <code>HWND_MESSAGE + Shell_NotifyIconW</code> notification engine (displaying the real CineeCatch / CineeDrop executable icon and auto-cleaning after 6.2s with zero leftover tray icon), dynamic brand/AUMID identity, and <code>batch_total</code>-aware batch coalescing so multi-file transfers fire one clean notification right upon batch completion.
                  </li>
                  <li>
                    <strong>Refined CineeDrop Ocean-Teal Palette</strong>: Removed overly bright yellow-green / neon emerald stops; flowing borders, progress bars, and dashed frames now use a refined emerald-leaning teal (<code>#14d4b0</code>) through cyan-blue to deep blue, while primary action buttons use a crisp, flat 2-stop teal → cyan-blue gradient (<code>#17c8be → #0ea5e9</code>).
                  </li>
                  <li>
                    <strong>Strict Equal-Width Square Button Groups</strong>: Made &quot;Cancel&quot; and &quot;Confirm Add&quot; in the Unified File Browser footer strictly equal-width &amp; equal-height via 2-column CSS grid, and unified the QR Portal action buttons into equal-width 3-column layout.
                  </li>
                  <li>
                    <strong>Fixed iOS App Icon White Border</strong>: Regenerated all 18 iOS AppIcon sizes for both CineeCatch and CineeDrop as full-bleed opaque RGB PNGs directly from full-bleed mobile master artwork (eliminating the 52px white margin around the desktop squircle).
                  </li>
                  <li>
                    <strong>Removed Duplicate iCloud Button &amp; Added iCloud Drive Documents Authorization on iOS</strong>: Removed the redundant iCloud button next to Peer Save Directory in AirSync, and added a dedicated <strong>iCloud Documents Access</strong> authorization card right below iCloud Downloads Access in Settings so Default Folder transfers on iOS can save directly into <code>iCloud Drive → Documents</code>.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.48.0</h4>
                <ul>
                  <li>
                    <strong>Configurable Desktop File Picker Browser Mode (Built-in Unified vs. System Native Option B)</strong>: Added a File Picker Browser setting (with detailed hover tooltip and User Guide notes) letting desktop users choose between the Built-in Unified Browser (default on Windows/Linux, mixing files &amp; folders in one window) and the System Native Browser (default on macOS; pops a clean 2-item &quot;Select Files / Select Folders&quot; quick menu on Windows &amp; Linux due to OS dialog limitations).
                  </li>
                  <li>
                    <strong>Restored Smooth Flowing Border Animation on Active Peer Cards</strong>: Fixed a CSS cascade root cause where a legacy <code>background: rgba(...) !important</code> shorthand on <code>.peer-item.mutual-flowing</code> implicitly expanded to <code>background-position: 0% 0% !important</code> and froze <code>@keyframes ccNativeBorderFlow</code>. Active peer borders now flow smoothly and uniformly on all 4 sides.
                  </li>
                  <li>
                    <strong>Expanded CineeDrop Wide-Spectrum Ocean-Aurora Gradient</strong>: Extended both ends of the CineeDrop gradient palette—adding luminous yellow-green / emerald (<code>#65e27a → #22d39b</code>) on the teal end and refined deep blue-indigo (<code>#4353e8</code>) on the deep-blue end across buttons, flowing borders, progress bars, and staged dashed borders.
                  </li>
                  <li>
                    <strong>Refined Top Local Device Info Bar</strong>: Added an eye icon toggle to the Standard Mode passphrase chip (hidden by default), unified typography/size/color of the local label and OS badge to match Connected Devices, formatted Compact Mode as <code>DeviceName - OS</code> matching remote peer cards, and removed passphrase info from hover tooltips.
                  </li>
                  <li>
                    <strong>Fixed Pale / Unreadable Light Mode Text Across Settings &amp; Modals</strong>: Removed the inline <code>color:#e2e8f0</code> attribute on <code>&lt;body&gt;</code> in <code>index.html</code> that leaked into Portaled modals in Light Mode, defined Light Mode <code>--text-muted</code>, and deepened secondary text contrast across Settings, User Guide, Changelog, Logs, and History modals.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.47.0</h4>
                <ul>
                  <li>
                    <strong>New Top Local Device Info Card (Standard &amp; Compact Modes)</strong>: Added a dedicated Local Device Info section directly above Connected Devices in both CineeCatch and CineeDrop. Standard mode displays device name, OS, click-to-copy LAN IP &amp; port, encrypted room status, PIN status, and default save directory; Compact mode displays only the local device name with full details in the hover tooltip.
                  </li>
                  <li>
                    <strong>CineeDrop Dedicated Cyan-Blue / Ocean Theme Palette</strong>: Replaced all blue-purple gradients in CineeDrop with a cohesive cyan-green / cyan-blue / blue / deep-blue theme matching the official CineeDrop logo across primary buttons, toggles, progress bars, dashed staged borders, and all animated flowing border frames (teal → cyan-blue → blue → deep blue seamless loop).
                  </li>
                  <li>
                    <strong>Unified Single-Card Multi-File &amp; Directory Progress View</strong>: Eliminated stacked duplicate cards when transferring folders with many small subfiles. Active files now list sequentially inside one unified progress card per direction with a single Overall Total Progress bar and one shared control row at the bottom (consistent across single-device folders, multi-device parallel sends, and Receiver side).
                  </li>
                  <li>
                    <strong>Context Menu Polish</strong>: Updated &quot;Save To Folder...&quot; / 「保存到指定位置...」 in transfer history and live clipboard menus to clean &quot;Save to Folder&quot; / 「保存到指定位置」 without ellipsis.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.46.0</h4>
                <ul>
                  <li>
                    <strong>Hotfix: Eliminated Windows / macOS Launch SyntaxError <code>Unexpected token &apos;&lt;&apos;</code> + Build-Time VM Verification</strong>: Fixed an inline HTML bundler bug where JS <code>String.prototype.replace</code> expanded <code>$&apos;</code> / <code>$&amp;</code> inside minified JS and spliced <code>&lt;/body&gt;</code> mid-script; switched to exact index slicing and added mandatory Node <code>vm.Script</code> syntax verification at build time.
                  </li>
                  <li>
                    <strong>Restored Transfer Progress Card Flowing Outer Border</strong>: Removed stale legacy pseudo-element overrides (<code>border: none !important; background: transparent !important;</code>) on <code>.transfer-progress-banner.flowing-active-border</code> so the active progress card cleanly renders its pixel-uniform flowing outer border and card surface again.
                  </li>
                  <li>
                    <strong>Major Global Relay Speed Upgrade (8-Host Pool, True End-to-End Bottleneck Ranking, 5x/8x Striping &amp; 1 MB Pieces)</strong>: Replaced dead 404 <code>whalebone.io</code> with Cloudflare Anycast <code>pastes.dev</code> (live-verified <strong>391 KB/s upload &amp; 368 KB/s download</strong> direct from China — 20x faster download than <code>envs.sh</code>!) and added <code>filebin.net</code> for an 8-relay pool. Upgraded scheduling to measure <strong>true end-to-end bottleneck speed <code>min(upload_bps, receiver_download_bps)</code></strong> from piece confirmation times, fanning opening pieces across all reachable relays with zero wasted bytes, striping <strong>5 upload / 8 download sockets</strong> across the fast tier, silently re-probing runner-ups every 10 pieces, and scaling files &gt; 8 MB to <strong>1 MB pieces</strong> to overcome high-RTT TCP slow-start.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.45.0</h4>
                <ul>
                  <li>
                    <strong>Dual-Product Family Launch (CineeCatch &amp; CineeDrop), Finalized Brand Icons &amp; Streamlined Mobile Navigation</strong>: Launched sibling product <strong>CineeDrop</strong> (dedicated pure AirSync &amp; Real-Time Shared Clipboard app with independent icon, bundle ID, and 100% interoperability with CineeCatch). Rolled out finalized vector icons for both apps. Removed unsupported Screen Capture tab and capture settings on iOS/Android mobile builds of CineeCatch (now a crisp 3-tab Whiteboard | OCR | AirSync bar defaulting to AirSync), while keeping the full 4-tab suite untouched on Desktop.
                  </li>
                  <li>
                    <strong>Real-Bandwidth Relay Racing &amp; True End-to-End Breakpoint Resume (LAN, UDP &amp; Relay)</strong>: Upgraded the 7-platform global encrypted relay pool to measure actual upload throughput (KB/s–MB/s) across the top 3 dual-end reachable relays on the first 3 real pieces (zero wasted bytes), locking onto the fastest real-bandwidth host and silently hot-swapping whenever speed drops below 600 KB/s. Fixed preempt-paused queued tasks restarting from 0% across ALL tiers: added byte-offset LAN HTTP resume (<code>/api/v1/resume-offset</code>), automatic piece-slicing preservation on UDP P2P preemption, and forced full <code>have_pieces</code> handshake sync on cross-network relay resume.
                  </li>
                  <li>
                    <strong>iOS Native Log Export &amp; Accurate Folder Opening, Legacy Android Inline WebView Boot &amp; Android 13 Share/Picker Fixes</strong>: Replaced iOS log/history saving with native <code>UIDocumentPickerViewController</code> export mode (fixing <code>os error 2</code> across iCloud, OneDrive, Downloads, and custom folders). Blocked own-container paths from hijacking the iCloud Downloads bookmark, re-anchored stale iOS container UUIDs, and revealed exact files in Apple Files so Default Dir and Downloads Dir stay strictly separated. Inlined the entire classic ES2015 IIFE JS &amp; CSS directly inside <code>index.html</code>, replaced all CSS <code>inset:</code> properties, and enabled <code>usesCleartextTraffic</code> for legacy Android 8/9 EMUI WebViews (Huawei FLA-AL20). Implemented full Android <code>ACTION_SEND / SEND_MULTIPLE / VIEW</code> stream staging in <code>MainActivity.kt</code> and fixed Android 13 Scoped Storage 0 B file selection on tablets (ZTE W202DS).
                  </li>
                  <li>
                    <strong>Shared Clipboard "Clear All" Across Connected Devices, History Menu Split &amp; Layout Polish</strong>: Added a <strong>Clear All</strong> pill button beside Clear to wipe clipboard content simultaneously across local and all online connected peers (LAN &amp; cross-network). Split Transfer History context menu into <em>Send to Other Devices</em> (stages into pending queue) and <em>Send to Current Devices</em> (sends immediately). Centered wide log buttons in Settings, matched LAN IP font to body text, stacked passphrase inputs full-width on all phones &amp; tablets, and kept modal header equal-width button groups + close <code>×</code> cleanly on one single row.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.44.0</h4>
                <ul>
                  <li>
                    <strong>Fixed Legacy Android Blank Blue Screen (Huawei FLA-AL20) &amp; iOS Share Extension Launch / Repeated Paste Banner</strong>: Switched production web bundling to a classic ES2015 single-file IIFE (no <code>type="module"</code>, no <code>crossorigin</code>, no dynamic <code>import()</code>) with expanded WebView 58+ shims and a 6s DOM-mount watchdog so older Android 7–9 WebViews boot reliably. Eliminated repeated iOS "Pasted from CineeCatch" banners by guarding Share Extension pasteboard reads with zero-banner <code>changeCount</code> and <code>containsPasteboardTypes:</code> checks, and upgraded <code>ShareViewController</code> to ARM64e PAC-safe native Swift <code>application.open(_:options:completionHandler:)</code> with quick open/done controls.
                  </li>
                  <li>
                    <strong>Added "Photos" Target Folder Preset &amp; Strict Offline-Peer Isolation / Keep-Open Reminder</strong>: Added a cross-platform <strong>Photos</strong> tag in Peer Receive Folder (Desktop Pictures folder, Android <code>Pictures/CineeCatch</code>, and iOS native Photo Library via UIKit). Enforced strict isolation so hidden offline devices can never be targeted or queued, allowed checked offline devices to show a checkmark while staying dimmed grayscale, supported queueing for checked peers awaiting reciprocal consent, and added explicit local-wait keep-app-open notices on offline queue items.
                  </li>
                  <li>
                    <strong>100% Pixel-Uniform Native Flowing Borders Extended to Devices Box, Folder Box, Folder Pill &amp; Capture Toolbar</strong>: Replaced the subpixel-prone <code>::before/::after</code> mask with native CSS <code>border: 1.5px solid transparent</code> + <code>background-clip: padding-box, border-box</code> so all 4 edges have identical physical pixel thickness at every DPI; extended flowing colored frames to the Connected Devices outer container (when ≥1 peer is active), Peer Receive Folder outer box + active folder pill (when files are staged), and the screenshot capture floating toolbar.
                  </li>
                  <li>
                    <strong>Collapsible Settings Sections, Strict Button Uniformity, Mobile Layout &amp; Defaults</strong>: Made every Settings section and the Network Probe output collapsible, matched probe IP font to body text, unified equal-width/equal-height square button groups (including turning Clear Logs into a proper bordered button) and fixed-height non-growing capsule pills, gave mobile passphrase inputs a dedicated full-width row, tightened iOS iCloud authorization text/layout, neutralized iOS "Run Shortcut" button styling, and defaulted Quick OCR Popup ON, Hide Offline Devices ON, and Logs to All + Newest-first.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.43.0</h4>
                <ul>
                  <li>
                    <strong>Pre-Transfer Destination Permission Check, Strict LAN Passphrase Isolation &amp; Offline-Device Auto-Queue</strong>: Transfers now preflight the Receiver's destination directory write permission and FAT32 limit BEFORE sending a single byte, aborting immediately instead of failing after long uploads. Added SHA-256 <code>auth_hash</code> verification to LAN UDP discovery packets and manual peer connections (and purged stale LAN peers on passphrase change) so devices with different passphrases on the same Wi-Fi never discover each other. Files dropped onto or sent to offline devices now queue cleanly and auto-start the instant the peer comes online without blocking online tasks.
                  </li>
                  <li>
                    <strong>Breakpoint-Preserving Queue Preemption, iOS Files App Visibility Fix &amp; iOS Share Extension Launch Fix</strong>: Dragging a queued task to the top now sends a dedicated <code>preempt_pause</code> signal that halts active bars while preserving Receiver piece caches on disk and displaying the saved breakpoint percentage on the paused queue item for seamless resume. Fixed iOS received files appearing invisible in the Files app by always creating fresh copies into <code>Documents</code> (never APFS-renaming from <code>Library/Caches</code>) and returning exact committed paths. Rebuilt the iOS Share Extension launcher with an ARM64 ObjC completion block, <code>LSApplicationQueriesSchemes</code>, and an instant tap fallback button so selecting multiple Photos reliably opens CineeCatch.
                  </li>
                  <li>
                    <strong>Android WebView Blank-Screen Fix &amp; Native System-Bar Insets</strong>: Broadened Vite compilation to ES2015 / Chrome 64+ / Safari 13+ with lightweight WebView shims and a visible boot diagnostic fallback to eliminate blank blue screens on older Android WebViews; patched Android <code>MainActivity.kt</code> with native <code>ViewCompat.setOnApplyWindowInsetsListener</code> padding for status bar, display cutout, bottom 3-button nav bar, and IME with adaptive light/dark system bar icons.
                  </li>
                  <li>
                    <strong>Mac Intel Visual + Accessibility Sub-Region Snapping &amp; UI Polish</strong>: Upgraded macOS capture snapping with a fast zero-permission visual UI divider/panel detector (detecting toolbars, sidebars, split panes, and content zones directly on captured pixels) plus optional native <code>AXUIElement</code> sub-control traversal. Unified progress-bar buttons to clean equal-width neutral pills (no red/grey special styles), removed the dashed divider between dual progress bars, simplified badge colors strictly to Green/Blue/Gray/White, added ascending/descending sort toggle in the Log Viewer, tightened Chinese network probe spacing, and gave dialog buttons equal widths with an icon on Cancel.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.42.0</h4>
                <ul>
                  <li>
                    <strong>Permanent Fix for Intel macOS (Big Sur) Annotation Blue-Screen, Dual Whole-Window / Sub-Region Auto-Snap &amp; Multi-Display Region Capture</strong>: Root-caused the Intel macOS 11.7 blue-screen to Safari 14 lacking <code>ctx.roundRect()</code> (crashing React) plus full-screen Metal 2D canvas pressure; replaced <code>roundRect</code> with universal <code>arcTo</code> and rebuilt the live capture overlay on a pure GPU-safe SVG layer (zero full-screen 2D canvas!). Added 60fps native macOS cursor tracking (<code>CGEventGetLocation</code>) and exact CoreGraphics display bounds scaling to restore instant whole-window and sub-region auto-snapping (with <code>Tab</code> cycling). Display selection in Settings now applies to both Fullscreen and Region Capture (including merged multi-display snipping), and a dedicated Settings toggle now controls whether Capture Quick OCR shows a floating popup or copies silently to clipboard.
                  </li>
                  <li>
                    <strong>Fixed iOS Sandbox Container UUID Permission Error, iCloud Downloads Bookmark Writing, Multi-Photo Drops &amp; Added iOS Share Extension</strong>: Automatically detects and re-anchors stale iOS <code>/Containers/Data/Application/&lt;OLD_UUID&gt;</code> paths after upgrades/reinstalls; upgraded iOS security-scoped bookmark resolution to use live <code>NSURL.path</code>, validate stale/revoked bookmarks honestly, and write cleanly to iCloud Drive Downloads (moving the compact iCloud button up into the Peer Receive Folder header row). Fixed multi-photo duplicate-name dropping in staging and added an end-of-batch <strong>Manifest Verification Protocol</strong> (verifying file count, names/paths, and sizes on Receiver with automatic resend of any missing file). Embedded a native <strong>iOS Share Extension</strong> so CineeCatch appears directly in the iOS Photos multi-select Share Sheet.
                  </li>
                  <li>
                    <strong>Automatic Transfer Retry, Parallel Multi-Device Progress Bars + Shared Overall Bar &amp; Visual Polish</strong>: Transient transfer interruptions now automatically retry up to 3 times with progressive backoff (1.5s / 3.5s / 6.0s) instead of stalling; sending files to multiple checked devices now runs concurrently with dedicated per-device current-file progress bars plus a shared bottom overall bar reaching 100% only after every device finishes. Unified progress control buttons to standard system styling, fixed missing left rounded corner on Intel Mac overall batch bars, and renamed Target Save Folder to Peer Receive Folder.
                  </li>
                  <li>
                    <strong>Unified Bilingual Logs (2,000 Entries + Toast/Notice Capture + Filter Pills), Smart OCR Drag-and-Drop &amp; Compact Probe UI</strong>: Logs strictly match active UI language (full Chinese in ZH / full English in EN), capture all bottom-right toasts (<code>[toast]</code>) and OS notifications (<code>[notify]</code>) in a rolling 2,000-entry file, and provide filter pills in the Log Viewer. Dragging images onto the OCR pane imports &amp; recognizes them directly, while non-image drops offer a 1-click confirmation to import into AirSync. Simplified Compact Mode network probe layout and iOS Capture Hub hint text.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.41.0</h4>
                <ul>
                  <li>
                    <strong>Fixed Squished Transfer Progress Card</strong>: Adding <code>overflow: hidden</code> on flowing borders previously allowed Flexbox to shrink <code>.transfer-progress-banner</code> vertically when transfer history was long; locked <code>flex-shrink: 0</code> across all top cards and banners so progress cards always render at full height.
                  </li>
                  <li>
                    <strong>Fixed Asymmetric Left/Right Peer Card Border Thickness</strong>: Replaced fractional <code>inset: 1.2px</code> with exact integer <code>top/right/bottom/left: 1px</code> and integer corner radii, eliminating Retina/HiDPI subpixel 1px-vs-2px left/right border unevenness while keeping the calm, slow, zero-seam cyan-to-violet wave.
                  </li>
                  <li>
                    <strong>Restored Whole-Window Auto-Snap During Region Capture (Windows &amp; macOS)</strong>: Switched snap hit-testing to strict front-to-back Z-order whole-window priority, removed macOS sub-region splits that shadowed 100% of every window, filtered full-screen desktop/system backdrop windows and full-client wrappers, and added native macOS initial cursor readout for instant whole-window snapping.
                  </li>
                  <li>
                    <strong>Fixed Oversized Modals on Legacy Intel macOS (Big Sur) &amp; Added ESC / ENTER Modal Shortcuts</strong>: Replaced unsupported <code>100dvh</code> with universal <code>max-height: min(86vh, 100%)</code> + <code>min-height: 0</code> scroll bodies and portaled document modals to <code>document.body</code> so headers and Save/Cancel buttons are always reachable on macOS 10.15–11.7; added <code>Esc</code> (cancel/close) and <code>Enter</code> (confirm/save) shortcuts across Settings, User Guide, Change Log, Full History, and File Browser modals, plus improved warm-up ETA fallback accuracy.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.40.0</h4>
                <ul>
                  <li>
                    <strong>Smart Remaining Time Prediction (ETA) for Large &amp; Long Transfers</strong>: Added EWMA-smoothed speed tracking on both Sender and Receiver progress banners so large or slower cross-network transfers automatically display a calm, jitter-free remaining time pill (e.g., <code>~2m 18s left</code> / <code>~45s left</code>) while instant small transfers remain clutter-free.
                  </li>
                  <li>
                    <strong>Persistent Rolling Diagnostic Logs Inherited Across Restarts &amp; Version Upgrades</strong>: Rebuilt the logger to persist rolling entries asynchronously into <code>cineecatch.log</code> inside the app data directory (outside the install folder); launching or upgrading to a new version automatically reloads and inherits up to 1,200 prior log entries with automatic file compaction, clearing only when explicitly cleared by the user.
                  </li>
                  <li>
                    <strong>Calm, Slow, Zero-Seam Flowing Gradient Borders &amp; Restored Live Shared Clipboard Styling</strong>: Restored the refined v0.38.0 sky-cyan → azure → indigo → orchid-violet gradient palette (removing harsh pink and fast jumps), using a mathematically exact 2-period symmetric palindrome across <code>width: 200%</code> with a slow <code>8.5s–9.5s</code> linear drift for zero loop seam and zero jitter, plus restored exact 1.2px border &amp; padding alignment on Live Shared Clipboard.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.39.0</h4>
                <ul>
                  <li>
                    <strong>Root-Cause Fix for Cross-Network Relay 99.5% &quot;Receiver Disk Write Failed&quot; (Win10 ↔ iOS ZIP)</strong>: Identified and fixed a critical ordering bug in <code>finalize_incoming_stream_file</code> where <code>piece_dir</code> (which contained <code>merged_*.part</code>) was deleted right after SHA-256 verification and before committing to disk; merged &amp; fallback temp files now live outside <code>piece_dir</code>, cleanup runs strictly after disk/iCloud commit succeeds, and OS commit errors are logged verbatim.
                  </li>
                  <li>
                    <strong>Hardened Auto-Retry/Reconnect &amp; 1:1 Bidirectional Status / Verification / Error Sync</strong>: (1) Added symmetric <code>TransferStatusSync</code> mirroring so channel switches, hot-failovers, auto-retries, Receiver&apos;s SHA-256 merge/verification stage, and errors appear identically on BOTH Sender and Receiver; (2) Staggered public-relay upload concurrency to 3 workers with 5 retry rounds and automatic live 7-host re-probing on retry #3, upgraded piece offers &amp; failure reports to QoS 1 over the live MQTT session, tuned 15s 5G-friendly keepalive, and made handshakes &amp; waits automatically ride out transient MQTT reconnects.
                  </li>
                  <li>
                    <strong>Progress Narration Polish, 1-Level Staged Folder Summary (with Total Size) &amp; Smooth FLIP Peer Reordering</strong>: (1) Standard Mode removes the curved blue left-bracket on <code>.prog-detail-line</code> for a clean uniform border; Compact Mode hides inline narration and displays transitions via deduplicated bottom balloon toasts; (2) Staged cache &amp; Unified File Browser now show total size and display ONLY 1st-level explicitly picked folders/files (e.g., <code>Folder (355 files · 2.50 GB)</code>) while expanding recursively on send; (3) Checking/unchecking devices now animates smoothly via FLIP layout transitions.
                  </li>
                  <li>
                    <strong>Restored 60fps GPU Flowing Borders, Fixed iOS Modal Safe-Area Clipping &amp; Native Windows 10 Action Center Toasts</strong>: (1) Rebuilt active peer card, Live Clipboard, progress banner, and text composer flowing colored borders using GPU-composited <code>transform: translate3d</code> (butter-smooth across Win10, macOS, Linux &amp; iOS, 0% GPU when hidden); (2) Portaled AirSync modals to <code>document.body</code> with iOS safe-area insets so headers, icons, and top cards are never clipped on iPhone; (3) Upgraded Windows 10/11 completion notifications to native WinRT Action Center toasts via HKCU <code>AppUserModelId</code> (pops reliably into Windows Notification Queue with ZERO duplicate tray icons); default releases now automatically build 5 artifacts including signed Android APK.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.38.0</h4>
                <ul>
                  <li>
                    <strong>4-Tier Smart Cross-Network Engine Overhaul (Millisecond Probe · Live Failover · 3-Way Attribution)</strong>: (1) <strong>Unlocked True STUN + UDP Hole Punching</strong>: Fixed the <code>1100 ms</code> sender timeout race that prematurely skipped UDP punching in v0.37.0 (raised to 3800 ms with instant 15 ms LAN early-exit), expanded to a verified <strong>10-server China + Global STUN pool</strong> (HiTV, Xiaomi, Bilibili, Douyu, Cloudflare, FreeSWITCH, Twilio, Google ×2, Internetcalls) with <strong>dynamic online STUN fallback discovery</strong> from global CDN if all 10 fail; (2) <strong>7-Platform Multi-Region Global Encrypted Relay Pool with Dual-End Millisecond Probe &amp; Live Per-Piece Failover</strong>: Live-verified 7 cross-region encrypted blob hosts (<code>envs.sh</code>, <code>tmpfile.link</code>, <code>paste.c-net.org</code>, <code>transfer.whalebone.io</code>, <code>ntfy.sh</code>, <code>tmpfiles.org</code>, <code>litterbox.catbox.moe</code>), intersecting <code>Sender_OK ∩ Receiver_OK</code> ranked by combined RTT (handling China/overseas &amp; asymmetric VPNs cleanly) with instant per-piece hot-failover on 429/timeouts and faster 256 KB pieces for &lt;=4 MB files; (3) <strong>Fixed Built-In E2EE MQTT Emergency Lane</strong>: Added an <code>orphan_chunks</code> early-arrival buffer (eliminating <code>0.piece</code> race drops), strictly sequential awaited publishing with 24 KB broker-friendly chunks &amp; 6 s adaptive ACK, plus <strong>Mosquitto TLS (8883)</strong> and <strong>AWS S3 / Backblaze B2</strong> BYO presets.
                  </li>
                  <li>
                    <strong>Live Channel Badges, Phase Narration &amp; Settings Live Network Diagnostic Panel</strong>: Active progress banners show the live transport badge (LAN Direct / UDP Hole Punch / Encrypted Relay / BYO Cloud / Emergency Lane) and clear real-time narration explaining every wait or node switch so the app never looks frozen; failures surface 3-way attribution (Local/VPN vs. Peer vs. Regional/VPN Mismatch); Settings adds a one-click <em>Run Probe</em> panel showing NAT type, VPN adapter hints, and real-time ms latency chips for all 10 STUN + 7 relay nodes, fully documented in the User Guide.
                  </li>
                  <li>
                    <strong>Core Security Hardening (First-Contact Opt-In Consent &amp; LAN Passphrase Auth)</strong>: Brand-new unseen devices now default to <strong>unchecked (untrusted)</strong> and are rejected at the receiver kernel until explicitly trusted with one click (existing trusted devices stay remembered); added weak passphrase warnings in Settings; added passphrase-derived <code>X-Cinee-Auth</code> header verification to LAN HTTP transfers on port <code>53319</code> to block unauthorized public Wi-Fi pushes.
                  </li>
                  <li>
                    <strong>UI Polish (Seamless Progress Wave, Restored Flowing Borders &amp; Dark Stepper Control)</strong>: Replaced the abrupt purple-to-cyan seam on progress bars with a 100% symmetric palindrome flowing wave; restored smooth flowing colorful borders on mutually active peer cards, Live Shared Clipboard, and composer boxes (zero bottom-edge clipping, 0% GPU when hidden to tray); replaced the harsh white native number spin-button in Settings with a theme-matched <code>− / +</code> stepper.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.37.0</h4>
                <ul>
                  <li>
                    <strong>Cross-Network Transfer &amp; UDP Hole Punching Core Fix</strong>: (1) Fixed Windows STUN failing 100% due to dead STUN ICMP Port Unreachable triggering <code>WSAECONNRESET (10054)</code> by disabling <code>SIO_UDP_CONNRESET</code> via <code>WSAIoctl</code>, switching to verified low-latency STUN servers (<code>bilibili</code> / <code>nextcloud</code> / <code>cloudflare</code> / <code>google</code>), tuning 4 MB UDP socket buffers, adding deadlock-free bidirectional <code>PUNCH_ACK</code> proof, non-blocking batch draining, and 512 KB sequential disk writes; (2) Concurrent 650 ms Reverse LAN Pull race + STUN discovery with same-public-IP NAT hairpinning detection; (3) Retired dead <code>temp.sh</code> / <code>tmpfiles</code> / <code>litterbox</code> 20s retry loops in favor of an instant upgraded <strong>96 KB / 12–32 window / 2 ms-pacing strict-ACK E2EE fast lane</strong> (up to 50 MB) when UDP cannot traverse hairpin/symmetric NAT and no BYO R2/OSS is configured.
                  </li>
                  <li>
                    <strong>Flicker-Free Multi-File Progress, Receiver Dual Progress Bars &amp; Strict Bidirectional Control Sync</strong>: Progress bars transition seamlessly between consecutive files in a batch without vanishing and reappearing; Receiver displays both single-file and overall batch progress bars (<code>Overall: k / N</code>) matching Sender 1:1; Pause, Resume, and Stop from either side immediately synchronize over direct LAN HTTP control and QoS 1 MQTT and cancel the entire multi-file batch cleanly.
                  </li>
                  <li>
                    <strong>Direct Unified File &amp; Folder Browser (Zero Dropdown Menu)</strong>: Clicking <em>Select Files / Folders</em> opens a single browser directly—native Finder <code>NSOpenPanel</code> on macOS (choosing files &amp; folders simultaneously) and a sleek built-in Explorer-style Unified File &amp; Folder Browser on Windows/Linux with checkboxes on both files and folders.
                  </li>
                  <li>
                    <strong>Redesigned Full History Modal, Settings Polish, Hide Offline Peers &amp; Mutual-First Sorting</strong>: Full Transfer History modal now matches the main AirSync card layout with Open, Open Folder, Copy, desktop hover tooltips, and native drag-out (without Resend); Settings number input styled to match theme with defaults updated to 20 Desktop / 10 Mobile; Local Host and LAN IP split onto two lines with Refresh on the right; added <em>Hide Offline Devices</em> toggle (ON by default); mutually checked active peers always sort first.
                  </li>
                  <li>
                    <strong>Zero <code>.cineecatch_resume</code> Clutter &amp; Built-In Cache Management</strong>: Moved transient piece caches out of user save folders into OS app cache storage with automatic cleanup on completion/cancel and legacy folder purge on startup; added Cache Size Calculation &amp; One-Click Clear Cache in Settings for Desktop &amp; Mobile (preserving history, whiteboard autosave, and settings).
                  </li>
                  <li>
                    <strong>iOS Fixes (Exact Files App Folder, Cold-Start WeChat Intake, Zero <code>_1/_2</code> Duplicates), Mobile Log Layout &amp; Signed Android APK</strong>: Fixed iOS <em>Open Folder</em> bouncing to root by preserving <code>/private/var/...</code> with no trailing slash; guaranteed iOS WeChat shares force-open AirSync even from cold launch and overwrite/clean staged cache files without appending <code>_1</code>/<code>_2</code>; stacked mobile log headers on line 1 above full-width message bodies; added <code>zipalign</code> + v1/v2/v3 <code>apksigner</code> certificate signing to Android APK CI builds.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.36.0</h4>
                <ul>
                  <li>
                    <strong>Cross-Network Transfer Overhaul — Pure Rust STUN + UDP Hole Punching P2P Direct &amp; Optional BYO Cloudflare R2 / Aliyun OSS</strong>: Built a zero-new-dependency 3-tier transport engine replacing unreliable free relays: (1) Same-LAN Forward Push &amp; Reverse Pull; (2) <strong>Native RFC 5389 STUN + Simultaneous UDP Hole Punching P2P Direct</strong> (AES-256-GCM encrypted MTU-safe sliding-window SACK/NACK disk-to-disk streaming—free, unlimited size, penetrates Wi-Fi ↔ Wired subnets, firewalls &amp; NAT routers); (3) <strong>Optional BYO Cloud Fallback in Settings</strong> supporting <strong>Cloudflare R2</strong> (AWS SigV4) and <strong>Aliyun OSS</strong> (OSS V4) + Custom S3 with live Test Connection (sender-only credentials, 10-min Presigned GET for receiver, auto-DELETE after delivery).
                  </li>
                  <li>
                    <strong>Capture Overlay Quick OCR Icon-Only &amp; Mode-Aware Floating Popup</strong>: Toolbar button is now a clean single icon with zero text and never jumps away to the OCR tab; <strong>Standard Mode</strong> opens a compact floating result popup right inside the overlay with selectable text and 4 icon-only buttons underneath (Recognize, Merge Lines, Copy All, Push via AirSync); <strong>Compact Mode</strong> silently extracts and copies straight to the clipboard.
                  </li>
                  <li>
                    <strong>Peer Card Drag-Hover Glow &amp; Mutual-Check Prompt Fix</strong>: Dragging files onto mutually checked active peer cards displays a crisp blue glow &amp; highlight; non-mutual cards show zero glow—only a purple-to-blue tint shift and a clear prompt reminding that both devices must check each other.
                  </li>
                  <li>
                    <strong>Full Local Persistence (Transfer History, Capture History &amp; Whiteboard RGBA PNG) + Full History Viewer/Exporter</strong>: Prepended full dates (<code>YYYY-MM-DD HH:mm:ss</code>) and rich hover tooltips to transfer history; persisted transfer history, capture history, and Whiteboard transparent-alpha RGBA PNG + editable strokes locally so restarts and iOS app switches never lose data; configurable max display count in Settings (default 50 Desktop / 10 Mobile) plus a full-width bottom button to view &amp; export the full history file.
                  </li>
                  <li>
                    <strong>Permanent iOS WeChat &quot;Open With CineeCatch&quot; Fix</strong>: Calls iOS Objective-C <code>startAccessingSecurityScopedResource</code> before staging external file/image URLs into persistent app storage, expands <code>Info.plist</code> UTIs for WeChat images/documents, and keeps AirSync mounted across tabs.
                  </li>
                  <li>
                    <strong>Idle Fan-Spin / CPU-GPU Optimization &amp; Settings Cleanup</strong>: Eliminated 24/7 60 FPS background-position repaints on idle peer/clipboard cards (reserving animations for active transfers and pausing all CSS animations when hidden to tray), restricted iOS inbox polling to iOS only, throttled AirSync fallback polling to 15 s visible-only, short-circuited clipboard watcher on unchanged OS sequence numbers with zero lock churn, and removed the duplicate &quot;Auto-hide main window on capture&quot; checkbox from Settings.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.35.0</h4>
                <ul>
                  <li>
                    <strong>Quick OCR Button &amp; Icon on Screenshot Selection Toolbar</strong>: Added a prominent cyan-tinted <strong>Quick OCR</strong> (<code>ScanText</code>) button right on the region capture floating toolbar—clicking runs fast native offline OCR on the cropped region and copies text straight to the clipboard (automatically falling back to the full OCR panel if needed, plus a dedicated panel icon right next to it).
                  </li>
                  <li>
                    <strong>Fixed macOS Crash After Granting Screen Recording Permission (MacMini / macOS)</strong>: Moved macOS AppKit <code>NSWindow</code> selector calls (<code>setCollectionBehavior:</code>, <code>setAnimationBehavior:</code>, <code>setLevel:</code>) strictly back onto the macOS Main Thread (<code>run_on_main_thread</code>), eliminating the background-thread AppKit <code>SIGABRT</code> crash triggered immediately once Screen Recording permission succeeded.
                  </li>
                  <li>
                    <strong>Eliminated the Final Root Causes of 99.5% &quot;Transfer Stalled&quot;</strong>: (1) Upgraded MQTT topic subscription to <strong>QoS 1 (<code>AtLeastOnce</code>)</strong> so brokers no longer downgrade QoS 1 completion ACKs back to QoS 0; (2) Cached completed <code>ChunkStart</code> / <code>WindowSync</code> transfers in <code>completed_streams</code> (300s), sent final <code>ChunkStatus</code> via live MQTT QoS 1 with 3 retries, and stopped final-window retries from re-sending <code>ChunkStart</code> to overwrite completed assemblies with 0 chunks.
                  </li>
                  <li>
                    <strong>Ultra-Concise Mobile Compact Settings &amp; Crisp 4-Edge Peer Card Borders</strong>: Enabled clean compact stripping across mobile Settings and shortened the LAN-Only note to <strong>2 single-line bullets (2 lines max on iPhone)</strong>; replaced WebKit <code>mask-composite: xor + overflow: hidden</code> on active peer cards with a dual-layer <code>padding-box / border-box</code> gradient border so the bottom edge never clips on any row or DPI.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.34.0</h4>
                <ul>
                  <li>
                    <strong>Eliminated the Critical 99.5% Transfer Stall Bug (6 Root-Cause Fixes)</strong>: (1) Fixed sender&apos;s 2.2s Reverse LAN Pull wait loop breaking on <code>lan_pull_active</code> before checking <code>done: true</code> on fast LAN files; (2) Added direct LAN TCP completion callback <code>POST /api/v1/lan-pull-done/:id</code> (~1 ms, zero MQTT dependency) and wrote Reverse LAN Pull temp files directly in destination dir for instant 0 ms atomic rename; (3) Shrunk MQTT <code>done: true</code> payloads to ~280 bytes (empty <code>have_pieces</code>), switched to live MQTT session + <strong>QoS 1 (<code>AtLeastOnce</code>)</strong> with 3 retries and 300s heal cache; (4) Fixed receiver silently dropping re-offers for already-owned pieces, treating stream timeouts as EOF, and silently returning on merge/disk errors; (5) Held in-flight piece progress 1 byte below full until AES-GCM + SHA-256 verification succeeds.
                  </li>
                  <li>
                    <strong>Eliminated Win11 Freeze &amp; Extra-Click Bug on <code>Alt + S</code> When "Hide Window on Capture" is OFF</strong>: Moved <code>WebviewWindowBuilder::build()</code> out of <code>run_on_main_thread</code> into <code>spawn_blocking</code> (eliminating Tauri v2 WebView2 re-entrant <code>CreateWindow</code> / <code>WM_KILLFOCUS</code> deadlocks), replaced all blocking Win32 calls with async <code>PostMessageW(WM_CANCELMODE)</code> and 25 ms <code>SendMessageTimeoutW</code>, invoked both <code>overlay.set_focus()</code> and <code>webview.set_focus()</code> (<code>ICoreWebView2Controller::MoveFocus</code>), and added a native 60 FPS Win32 <code>GetCursorPos</code> cursor feed—zero freeze, zero wasted click, instant hover auto-snap &amp; box drawing.
                  </li>
                  <li>
                    <strong>Concise Mobile Compact Mode LAN-Only Note</strong>: Reduced the lengthy explanation under &quot;LAN-Only Direct Mode&quot; in Mobile Compact Mode to 2 concise one-line bullets (Mobile Standard Mode keeps full details; Desktop Compact Mode keeps it in the hover tooltip).
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.33.0</h4>
                <ul>
                  <li>
                    <strong>Debian / Raspberry Pi OS Wayland System Tray Fix</strong>: Automatically selects an XWayland-compatible GTK backend when both Wayland and XWayland are available (Raspberry Pi OS <code>labwc</code> / <code>wayfire</code> + <code>wf-panel-pi</code>), adds <code>libdbusmenu-gtk3-4</code> to <code>.deb</code> dependencies, installs 32×32 / 128×128 hicolor icons, and verifies live DBus <code>IsStatusNotifierHostRegistered</code> status so minimizing to tray always keeps a crisp, visible tray icon (or cleanly minimizes to taskbar when no tray host exists).
                  </li>
                  <li>
                    <strong>Fixed Win11 <code>Alt + S</code> Requiring an Extra Click When "Hide Window on Capture" is OFF</strong>: Unified shortcut handling directly in Rust, switched overlay creation to <code>focused(true)</code> (preventing <code>SW_SHOWNOACTIVATE</code> behind the visible main window), replaced outer-HWND <code>SetFocus</code> with <code>WM_CANCELMODE</code> + <code>SW_SHOWNORMAL</code> + <code>SetForegroundWindow</code> + <code>SwitchToThisWindow</code> + WebView2 <code>overlay.set_focus()</code>, and added global <code>pointermove</code> + Alt-key suppression—pressing <code>Alt + S</code> now immediately starts hover auto-snap and crop drawing with zero click required.
                  </li>
                  <li>
                    <strong>Desktop Compact Mode Settings Streamlining (Mobile Keeps Full Inline Hints)</strong>: In Desktop Compact Mode, hides explanatory paragraphs (Cross-Network Room, Logs, Tray/Quit descriptions) and all parenthetical notes (<code>(Default)</code>, <code>(Primary)</code>, <code>(Fast)</code>, etc.) into rich hover tooltips, placing <em>Disable Public Relay</em> and <em>Live Preview</em> on the first line of their respective tooltips; <strong>mobile (iOS / Android) automatically retains full inline descriptive text</strong> since touchscreens have no hover tooltips.
                  </li>
                  <li>
                    <strong>Settings UX &amp; Localization Polish</strong>: Disabled accidental dismissal by clicking outside the Settings modal (close exclusively via Save or Cancel); added a leading switch icon on the Switch Passphrase button; simplified close-action label to &quot;When closing the app&quot; / &quot;关闭程序时&quot;; moved <code>OCR</code> into the heading hover tooltip in Chinese mode; localized EMQX <code>Default</code> to <code>默认</code> in Chinese mode.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.32.0</h4>
                <ul>
                  <li>
                    <strong>Drag-to-Reorder Transfer Queue, Drag-to-Top Preemption &amp; Queue Context Menu</strong>: Drag any queued transfer to any slot freely, or drop it onto the top active transfer banner to start it immediately while the previous top task pauses and moves to Queue #1 (resuming automatically afterward); right-click or long-press any queued card for Start Now (Preempt), Move to Front, Move Up, Move Down, Move to Back, Cancel Task, or Clear Queue.
                  </li>
                  <li>
                    <strong>Fixed Duplicate Receiver Progress Bars on Retry &amp; Strict Bidirectional Stop Sync</strong>: Fixed zombie download workers resurrecting cancelled bars by recording remote <code>ChunkCancel</code> in <code>cancelled_ids</code>, added direct LAN <code>POST /api/v1/cancel/:id</code> + redundant MQTT cancel notifications, superseded stale incoming streams on retry, and added immediate frontend cancel cleanup—stopping on either side now stops and clears both sides in lockstep.
                  </li>
                  <li>
                    <strong>Major Transfer Engine Speed &amp; Stability Overhaul (5 Core Algorithmic Fixes)</strong>: (1) Replaced blocking <code>join_all</code> LAN probes with an instant <strong>First-Win IP Race</strong> (locks onto real LAN IP in 5–15 ms instead of timing out on dead Hyper-V/WSL/VPN virtual adapters and falling back to public relay!); (2) Upgraded Forward LAN Push to zero-RAM disk streaming for multi-GB files; (3) Added <strong>12-piece sliding-window backpressure</strong>, 4-upload / 6-download HTTP/1.1 tuning, 2 MB pieces for &gt;200 MB files, live dynamic MQTT client lookup in workers, and removed false host blacklisting; (4) Switched receiver <code>have_pieces</code> ACKs to compact delta ticks (&gt;90% less EMQX signaling load); (5) Raised piece timeout to 45s with gentle 20s transient cooldown.
                  </li>
                  <li>
                    <strong>Cleaner Compact Mode Settings</strong>: The lengthy public-relay disclosure under &quot;LAN-Only Direct Mode&quot; now displays inline in <strong>Standard Mode</strong> only and moves into a clean hover tooltip in <strong>Compact Mode</strong>.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.31.0</h4>
                <ul>
                  <li>
                    <strong>Removed 100 MB Cap — True Low-RAM GB-Scale Disk Streaming, Unlimited Same-LAN &amp; FAT32 4 GB Guard</strong>: Eliminated the legacy 100 MB limit and rewrote sender Reverse LAN Pull, 6-worker piece reads, SHA-256 hashing, and receiver stream assembly/commit to pure disk streaming (&lt;10 MB RAM even for multi-GB files on iOS); <strong>same-LAN transfers now have zero size limit</strong>, only checking for <strong>FAT32 / FAT16 / FAT12</strong> destination volumes and alerting at the 4 GB filesystem ceiling; public cross-network relay ceiling raised to <strong>2 GB</strong>.
                  </li>
                  <li>
                    <strong>Hardened E2EE Cryptography (PBKDF2-HMAC-SHA256 + Per-File Random Keys) &amp; LAN-Only Privacy Switch</strong>: Upgraded passphrase derivation to 100,000-iteration RFC 2898 <code>PBKDF2-HMAC-SHA256</code> (cached once on connect, 0% transfer speed overhead) plus a fresh ephemeral random 256-bit key per file transfer; added a <strong>LAN-Only Direct Mode (Disable Public Relay)</strong> toggle in Settings alongside transparent public-relay privacy disclosures in both Settings and User Guide. <em>(Update paired devices together to v0.31.0 for the v3 PBKDF2 room.)</em>
                  </li>
                  <li>
                    <strong>Fixed Missing System Tray Icon on Raspberry Pi / Linux / Debian</strong>: Declared <code>libayatana-appindicator3-1 | libappindicator3-1</code> in <code>.deb</code> dependencies, pinned Linux tray <code>temp_dir_path</code> to a stable cache folder with &quot;Show CineeCatch&quot; at the top of the menu (fixing invisible icons on Raspberry Pi OS Wayfire/labwc/PIXEL), and added a DBus <code>StatusNotifierWatcher</code> check so desktops without a tray host minimize cleanly to the taskbar instead of vanishing.
                  </li>
                  <li>
                    <strong>Border-Only Drag-Hover Highlight &amp; Priority macOS Universal CI Builds</strong>: Refined the &quot;Select Files / Folders&quot; drop-hover highlight to a crisp cyan glowing border matching peer cards while preserving the primary blue fill; switched macOS Desktop CI back to <code>macos-15</code> ahead of <code>build-ios</code> so <code>universal.dmg</code> builds first without runner contention.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.30.0</h4>
                <ul>
                  <li>
                    <strong>FIFO File Transfer Queue &amp; Queued Progress Cards</strong>: File/folder pickers, drag-and-drop targets, Push Files (dynamically labeled "Add to Queue" while busy), and History Resend stay active during ongoing transfers; additional transfers to the same or different devices snapshot their target peers and folder tag and enter a serialized FIFO queue with an inline queued counter on the active bar plus dedicated queued progress cards below (showing queue rank, filename, target device, waiting bar, per-item cancel, and Clear Queue) that auto-start in order. Simultaneous incoming and outgoing progress bars also render independently without flickering.
                  </li>
                  <li>
                    <strong>Vivid Drag-Hover Highlight on Select Files / Folders Button</strong>: Dragging files or folders over the AirSync "Select Files / Folders" button now illuminates it with a luminous cyan-emerald highlight and glowing outline before mouse release for unmistakable drop feedback.
                  </li>
                  <li>
                    <strong>Improved macOS CI Runner Reliability</strong>: Separated macOS Universal Desktop and iOS builds across distinct Apple Silicon runner pools to prevent runner contention timeouts during releases.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.29.0</h4>
                <ul>
                  <li>
                    <strong>Major Transfer Speed Boost (50–100 MB/s LAN + Multi-TCP Cross-Network Pipeline)</strong>: Upgraded LAN transfers to a persistent pooled <code>TCP_NODELAY</code> client, zero-copy 1MB slice streaming, and 1MB <code>BufWriter</code> disk buffering (tens-of-MB files finish in ~1s on LAN); forced independent <code>HTTP/1.1</code> TCP sockets with <strong>6-worker upload + 6-worker download</strong> cross-network pipelining (eliminating HTTP/2 single-TCP head-of-line throttling) plus fast <code>lan_pull_failed</code> signaling.
                  </li>
                  <li>
                    <strong>Fixed iOS Default Save Folder vs. iCloud Downloads Isolation</strong>: Strictly matched iOS Security-Scoped Bookmarks by purpose and path prefix and resolved canonical <code>NSURL</code> paths for Apple Files App so tapping Open Folder on Default-directory transfers always opens the exact Settings folder instead of iCloud Downloads.
                  </li>
                  <li>
                    <strong>Restored Smooth Slow Flowing Progress Bar Gradient</strong>: Preserved the calm wide blue-violet palette while switching to GPU-accelerated <code>::after</code> <code>translate3d</code> animation (4.8s gentle flow), fixing frozen gradients on macOS/iOS WKWebView and Windows WebView2.
                  </li>
                  <li>
                    <strong>Fixed Peer Card Layout/Border Polish &amp; Mobile Transfer History Readability</strong>: Centered uniform equal-width peer cards (centering last-row orphans cleanly) with layered 1px flowing borders and crisp checkboxes; redesigned mobile transfer rows into a 2-row grid so filenames span full width cleanly above the Open / Folder / Resend button bar with zero squished text.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.28.0</h4>
                <ul>
                  <li>
                    <strong>Eliminated False Instant 100% &amp; Unconfirmed Sender History Records</strong>: Generated a fresh random <code>transfer_id</code> per send (preventing stale completion cache hits on resends/retries) and removed all ACK-bypass paths; sender now strictly verifies receiver-signed <code>done: true</code> with matching <code>responder_id</code>, <code>confirmed_bytes == total_bytes</code>, and <code>final_sha256</code> before ever reaching 100% or writing a history record.
                  </li>
                  <li>
                    <strong>Bidirectional Gigabit LAN Direct Transfer (Forward Push + Reverse LAN Pull)</strong>: Added token-authenticated <code>/api/v1/lan-pull/:id</code> reverse pull so receivers behind inbound firewalls (e.g., Windows Defender Firewall on Win10) pull outbound directly from sender at 30–100 MB/s while syncing 0%→100% progress in real time.
                  </li>
                  <li>
                    <strong>Fixed Cross-Network Relay Speed Bottlenecks</strong>: Fixed <code>temp.sh</code> downloads to use <code>POST</code> (GET returned an HTML page causing 100% decrypt failures), removed permanently disabled <code>0x0.st</code>, upgraded to 4-upload / 4-download concurrent 512KB/1MB pipelining, and raised fast direct-MQTT threshold to 128KB with strict disk-save ACK.
                  </li>
                  <li>
                    <strong>Reliable macOS Universal CI Builds</strong>: Switched macOS Universal CI runner from congested <code>macos-15-intel</code> to <code>macos-15</code> for fast, reliable 4-platform releases.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.27.0</h4>
                <ul>
                  <li>
                    <strong>Rebuilt Rock-Solid Non-Blocking MQTT Engine with Same-Cluster Failover</strong>: Eliminated all <code>rumqttc</code> eventloop publish/subscribe self-deadlocks by moving every outbound publish, subscribe, and disk I/O off the poll loop; tuned keepalive to 20s to keep NAT mappings warm and added automatic 3-strike same-cluster <code>MQTTS:8883 ↔ WSS:8084</code> failover.
                  </li>
                  <li>
                    <strong>Removed Legacy 0→50% / 50→100% Relay &amp; Upgraded Adaptive High-Speed 1MB Pipeline</strong>: Fixed the 100% CPU spin-loop in the pipeline coordinator; added EWMA real-time latency scoring + 60s failure/429 host penalty (5s connect / 22s piece timeout, 12-conn keep-alive pool) so slow or blocked hosts never stall transfers; runs 3-worker upload + 4-worker download send-while-receive streaming with zero-reupload QoS-0 re-offer and single-piece self-healing.
                  </li>
                  <li>
                    <strong>Strict 1:1 Sender &amp; Receiver Progress Synchronization (0%→100%)</strong>: Both sender and receiver progress bars (bytes, percentage, and speed) are driven solely by receiver-confirmed bytes in real time (512KB pieces for ≤2MB files, 1MB pieces for larger files), with redundant completion ACK caching so both sides glide smoothly in lockstep from 0% to 100%.
                  </li>
                  <li>
                    <strong>Real-Time Online (Color) / Offline (Gray) Friend-List Peer Roster</strong>: Persistently tracks known devices per passphrase room (<code>known_room_peers.json</code>) with 6s live heartbeats, 3s offline watchdog (24s threshold), and instant <code>Leave</code> broadcast on exit; online peers auto-appear and light up in vibrant color at the top while offline peers dim to gray &quot;Offline&quot; cards (preserving check preferences; right-click to remove).
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.26.0</h4>
                <ul>
                  <li>
                    <strong>Fixed Frequent Peer Disconnects & Full Reconnect Refresh Button</strong>: Increased MQTT keepalive (15s→45s), Cloud peer liveness (35s→95s), and LAN peer liveness (25s→70s) to stop spurious disconnects; upgraded AirSync Refresh button to full room reconnect with spinning Refreshing state and online peer count feedback.
                  </li>
                  <li>
                    <strong>Hardened 1MB Pipeline Streaming & Strict 1:1 Progress Sync</strong>: Extended pipeline handshake to 6s, staggered 2-worker uploads by 350ms with 3x per-piece multi-host retry, removed premature 2% jump, and tightened LAN progress polling to 80ms strictly driven by receiver written bytes; softened flowing progress bar to a calm wide blue-violet gradient and added right-click control menu (Pause/Resume, Retry, Resend, Stop, Refresh).
                  </li>
                  <li>
                    <strong>Single Coalesced Notification per Batch & Top-Level Open Folder Menu</strong>: Multi-file/folder transfers now emit only ONE system notification per batch; Open Folder menu deduplicates to top-level selected items instead of listing every nested subfile.
                  </li>
                  <li>
                    <strong>Fixed Scrollable Menus, iOS Long-Press Parity, iCloud Folder URL & Drag-to-Stage</strong>: Prevented scroll events inside floating menus from closing them; unified iOS long-press Open/Open Folder with action buttons; stripped <code>/private</code> prefix in iOS <code>shareddocuments://</code> URLs + added 1-tap iCloud Downloads bind chip; dragging onto Select Files / Folders stages items into the cache box.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.25.0</h4>
                <ul>
                  <li>
                    <strong>New 1MB Pipeline Chunked Streaming Engine & Strictly Synchronized Progress Bars</strong>: Replaced two-phase 0→50% / 50→100% cloud relay with concurrent 1MB encrypted piece pipelining (<code>RelayStreamStart</code> / <code>RelayPieceOffer</code> / <code>RelayStreamProgress</code>); both sender and receiver progress bars are driven 1:1 by receiver-confirmed written bytes (0%→100% lockstep), with instant cross-side Stop and vivid flowing rainbow progress gradient.
                  </li>
                  <li>
                    <strong>iOS Native Files Folder Browser & Persistent iCloud Drive Downloads Bookmark</strong>: Tapping Save Folder on iOS now opens native <code>UIDocumentPickerViewController</code> folder browser just like Desktop Finder; added one-time persistent Security-Scoped Bookmark for iCloud Drive → Downloads so incoming <code>Downloads</code> files save silently with zero popups.
                  </li>
                  <li>
                    <strong>iOS &quot;Folder&quot; Button in Live Clipboard & Transfer History</strong>: Added Open Folder button alongside Open on mobile to launch Apple&apos;s native Files app directly at the saved folder.
                  </li>
                  <li>
                    <strong>Natural-Boundary Peer Card Wrapping & Full English System Notifications</strong>: Long peer names wrap cleanly between device name and <code>- OS Version</code> instead of stranding orphan words; all OS notifications are now fully localized in English when English mode is active.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.24.0</h4>
                <ul>
                  <li>
                    <strong>Eliminated Duplicate Windows Tray Icon</strong>: Switched Win32 notification host to <code>NIS_HIDDEN</code> + immediate <code>NIM_DELETE</code> after dispatching to Action Center so only a single CineeCatch tray icon ever appears.
                  </li>
                  <li>
                    <strong>Separate Auto-Start & Auto-Hide Toggles + Refined First-Run Defaults</strong>: Added native OS boot auto-start (Windows Run key, macOS LaunchAgents, Linux autostart); first-run defaults now auto-generate <code>CC-YYYY-MM-DD-HHMMSS</code> passphrase, Simplified Chinese, Follow System theme, Compact Mode (Default), Auto-Start & System Notifications OFF, Merged multi-display capture, <code>CineeCatch C01</code> hostname fallback, system Documents save folder, Native offline OCR, and localized Downloads tag.
                  </li>
                  <li>
                    <strong>Recursive Folder Transfer & Cross-OS Path Auto-Remediation</strong>: Upgraded Select Files button to support recursive folder transfer with preserved directory hierarchy, automatically sanitizing illegal cross-OS characters / Windows reserved names / overlong paths and notifying both sides of the remediation result.
                  </li>
                  <li>
                    <strong>Localized Tray Menu & Pixel-Exact macOS Drag-and-Drop Hit-Testing</strong>: Separated Chinese/English tray menu labels and added Image OCR, AirSync, User Guide & Change Log; aligned macOS drag-and-drop with <code>wry</code> logical coordinates + WebKit DOM <code>dragover</code> coordinates so the entire peer card responds accurately.
                  </li>
                  <li>
                    <strong>Uniform Equal-Size Peer Cards, Instant Win Auto-Snap & iOS Open/iCloud Upgrades</strong>: Uniform CSS Grid equal-width/equal-height peer cards (3→2→1); Win32 <code>AttachThreadInput</code> focus enables immediate hover auto-snap without clicking when Hide Window is OFF; retained iOS <code>UIDocumentInteractionController</code> for Open With default app and iCloud Drive export sheet for Downloads.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.23.0</h4>
                <ul>
                  <li>
                    <strong>Eliminated Dropped-File False Positives (Target-Bound Transfer IDs & Responder ACK Verification)</strong>: Scoped deterministic transfer UUIDs by <code>target_id</code>, enforced <code>x-target-id</code> / <code>receiver_id</code> verification on LAN HTTP probes and uploads, and validated <code>responder_id</code> on Cloud Relay/Chunk ACKs so another peer&apos;s ACK can never falsely complete a transfer.
                  </li>
                  <li>
                    <strong>Strict 1:1 Sender & Receiver Progress Bar Synchronization</strong>: Added LAN <code>/api/v1/transfer-progress/:id</code> polling so sender progress mirrors receiver disk writes byte-for-byte; added Cloud Phase-1 <code>RelayUploadProgress</code> (0%→50%) mirroring and unified Phase-2 (50%→100%) byte/percentage formulas.
                  </li>
                  <li>
                    <strong>OS-Level Single-Instance Lock & Win10 Taskbar Icon Fix</strong>: Enforced single instance via Win32 Named Mutex + loopback wake IPC (Windows) and local lock/wake IPC (macOS/Linux), focusing the existing window on relaunch; explicitly applied 128×128 & embedded exe <code>WM_SETICON</code> to fix missing Win10 taskbar icon.
                  </li>
                  <li>
                    <strong>Built-in &quot;Downloads&quot; Target Tag, iOS iCloud Drive Downloads & Mobile Default App Open</strong>: Added cross-platform <code>Downloads</code> chip mapping to each OS&apos;s Downloads folder (iCloud Drive Downloads on iOS with Files app visibility); enabled Open button on mobile with iOS <code>UIWindowScene</code> topmost presenter.
                  </li>
                  <li>
                    <strong>iOS Shortcuts Capture Linkage & Crash-Free Mobile File Picker</strong>: Added 1-tap <code>shortcuts://run-shortcut</code> linkage, built-in setup guide, and multi-retry pasteboard pickup; replaced whole-file JS base64 staging with Rust streaming copy + 1.5MB chunked staging and picker re-entrancy guard to prevent iOS black-screen hangs.
                  </li>
                  <li>
                    <strong>macOS Deep Fixes (Screen Permission Loop, Annotation Blue Screen, Slider Ghosting, Drop Hit-Test & Auto-Snap)</strong>: Added <code>CGPreflightScreenCaptureAccess</code> single-prompt guard + 1-click TCC reset button; capped overlay canvas backing pixels & blocked WKWebView native drag-selection; replaced native range slider with custom pointer slider; fixed Retina physical-to-logical drag hit-test; restored desktop auto-snap on frame 1 even when Hide Window is OFF.
                  </li>
                  <li>
                    <strong>UI Polish</strong>: Single-line auto-widening peer cards (3→2→1 per row); removed 1px edge gradient artifact on blue primary buttons; centered Chinese desktop sidebar items; moved remaining compact-mode empty texts into hover tooltips.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.22.0</h4>
                <ul>
                  <li>
                    <strong>Ironclad Mutual-Check Privacy Guard (Sender + Receiver Double Enforcement)</strong>: Removed all unguarded room-wide broadcast fallbacks; enforced mutual check on both sender UI (including drag-to-peer) and receiver backend (LAN HTTP 403 + Cloud E2EE rejection) so unchecked devices never receive files or clipboard data.
                  </li>
                  <li>
                    <strong>Restored Region Capture Box & Mathematically Seamless Dashed Border</strong>: Fixed <code>.overlay-canvas</code> fixed positioning above the GPU-cached screenshot layer; quantized staged-files SVG dash period via <code>ResizeObserver</code> to exact perimeter multiples, eliminating the top-left seam completely.
                  </li>
                  <li>
                    <strong>Authentic Native OS Notifications</strong>: Upgraded Windows to persistent <code>Shell_NotifyIconW</code> with <code>NIIF_USER</code> + CineeCatch&apos;s own exe icon (zero PowerShell) and macOS to native <code>NSUserNotificationCenter</code>.
                  </li>
                  <li>
                    <strong>iOS Native Open-With, Apple Files App Folder Launch, Background Keep-Alive & Shortcuts</strong>: Implemented native <code>UIActivityViewController</code> for Open File and <code>shareddocuments://</code> for Open Folder in Apple Files App; added iOS <code>beginBackgroundTask</code> on backgrounding + instant foreground presence ping + native <code>UIPasteboard</code> UIKit image reading for <code>cineecatch://</code> Shortcuts.
                  </li>
                  <li>
                    <strong>Complete Mobile Long-Press Parity</strong>: Added mobile long-press menu to Target Directory Tags so every right-clickable area across the app works seamlessly on touch devices.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.21.0</h4>
                <ul>
                  <li>
                    <strong>Zero Dropped-File False Positives, True Disk Resume & Locked-Step Progress</strong>: Receiver now emits <code>complete: true</code> ONLY after atomic disk rename & SHA-256 verification; added 30-min sender relay URL cache + receiver disk <code>.relay_part</code> Range resume + 14s stall watchdog so retries continue from exact breakpoint; wired receiver-side Stop & Reconnect buttons and proactive 1.2s LAN probing.
                  </li>
                  <li>
                    <strong>Sender + Receiver Target Directory Fallback Toasts</strong>: Propagated receiver fallback notices back over LAN HTTP JSON, RelayProgress, and ChunkStatus so both devices receive clear balloon warnings whenever a target folder cannot be created.
                  </li>
                  <li>
                    <strong>Authentic Native Windows Notifications (No PowerShell Branding)</strong>: Replaced PowerShell toast scripting with native Win32 <code>Shell_NotifyIconW</code> (<code>NIF_INFO</code>) carrying CineeCatch&apos;s own executable icon and title.
                  </li>
                  <li>
                    <strong>Fixed Capture Overlay Blue-Screen Stall & Added iOS Shortcuts URL Scheme</strong>: Decoupled the frozen 4K/Retina desktop screenshot into a GPU-cached static <code>&lt;img&gt;</code> layer beneath the lightweight annotation canvas; registered <code>cineecatch://capture-clip</code> & <code>cineecatch://capture-full</code> for 1-tap iOS Shortcuts Back-Tap capture.
                  </li>
                  <li>
                    <strong>macOS Drop Hit-Test Fix, Ghost-Free Slider & UI Polish</strong>: Fixed Retina logical coordinate hit-testing when dragging files onto peer cards; custom-styled range slider eliminates macOS WKWebView drag ghosting; left-aligned sidebar icons/labels across languages; equal-width target directory buttons; flowing border on progress banner; crisp seamless small-dash border on staged files box.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.20.0</h4>
                <ul>
                  <li>
                    <strong>Final Fix for <code>Alt+S</code> Freeze When Main Window Stays Visible</strong>: Triggered global shortcut on key release and routed visible non-hide captures through the exact same frontend invoke path as the Capture button, bypassing Windows's modal <code>Alt</code> menu loop.
                  </li>
                  <li>
                    <strong>Instant Stream Pause & Stop</strong>: Wired <code>TransferControl</code> directly into the 64KB HTTPS streaming uploader so Pause and Stop respond immediately mid-upload.
                  </li>
                  <li>
                    <strong>System Notification Toggle & Live Clipboard Copy Pill</strong>: Added a Settings toggle to enable/disable OS notifications and added a capsule "Copy" button alongside "Clear" on the Live Shared Clipboard.
                  </li>
                  <li>
                    <strong>Subtle Whiteboard Micro-Dots, Fixed-Width Brush Slider & Measured Menu Clamping</strong>: Lighter 0.85px whiteboard dots, longer 118px desktop slider with fixed 16px preview slot, and <code>useLayoutEffect</code> bounding-box clamping on Whiteboard & History menus.
                  </li>
                  <li>
                    <strong>Seamless Dashed Border, Single-Loop Flowing Progress & Mobile Menu Dedup</strong>: Eliminated top-left seam & dash jump on Staged Files box, simplified progress bars to a clean single blue-purple loop, and removed duplicate Open Folder entry in mobile history menu.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.19.0</h4>
                <ul>
                  <li>
                    <strong>Main-Thread Overlay Creation Fixes <code>Alt+S</code> Freeze</strong>: Dispatched <code>WebviewWindowBuilder::build()</code> onto the main GUI thread to eliminate Tauri v2 Windows WebView2 deadlocks when keeping the main window visible.
                  </li>
                  <li>
                    <strong>Official Win32 <code>SHCreateShellItemArrayFromIDLists</code> Drag-Out</strong>: Fixed single & multi-file drag-out on Windows using <code>IShellItemArray::BindToHandler(BHID_DataObject)</code>.
                  </li>
                  <li>
                    <strong>True Transfer Pause, Cross-Platform Path Guard & Windows Notification Center</strong>: Fixed pause auto-resuming during HTTPS relay; prevented Linux/macOS from creating literal <code>C:\...</code> folders with sender+receiver notices; fixed Windows Notification Center Toast AUMID.
                  </li>
                  <li>
                    <strong>Suppressed iOS Native Long-Press Callout & Full Mobile History Menu</strong>: Disabled <code>-webkit-touch-callout</code> so only CineeCatch custom menus appear; added Open / Open Folder / Resend to mobile history long-press menu.
                  </li>
                  <li>
                    <strong>Raspberry Pi Deduplication, Complete English i18n, Dense Grid & Polish</strong>: Merged duplicate LAN/Cloud peers by device name/ID; localized Cloud peer labels and AI test output; unified Transfer History font and outlined pill buttons; doubled 100% whiteboard grid density, clamped context menus, refined 1px slow-flowing colorful dashed border and pixel-speed flowing progress bars.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.18.0</h4>
                <ul>
                  <li>
                    <strong>Fixed <code>Alt+S</code> Freeze When Main Window Stays Visible</strong>: Skipped our own process PID in Windows <code>EnumWindows</code> snap detection to eliminate cross-thread Win32 <code>WM_GETTEXT</code> deadlocks.
                  </li>
                  <li>
                    <strong>Fixed Windows Single & Multi-File Drag-Out from History</strong>: Switched file rows from HTML5 <code>draggable</code> to native pointer-initiated Windows Shell <code>SHDoDragDrop</code> (no more WebView2 OLE drag collision).
                  </li>
                  <li>
                    <strong>OS System Notification Queue</strong>: Non-blocking native notifications for completed AirSync file transfers and invalid target directory fallbacks, while keeping instant local tasks like OCR quiet.
                  </li>
                  <li>
                    <strong>Persistent OCR Across Tabs & Mobile Long-Press Context Menus</strong>: Kept OCR view mounted so switching tabs never re-runs OCR or wastes tokens; added mobile long-press context menus across Capture, OCR, and AirSync; fixed mobile capture popup/hang.
                  </li>
                  <li>
                    <strong>Full-Area Whiteboard, Auto-Hide Startup Toggle & Flowing Visuals</strong>: Whiteboard fills 100% of available window space; added "Auto-Hide on Startup" toggle (off by default); true multi-color marching SVG dashed border for staged files, vivid flowing progress bars, side-by-side mobile compact capture buttons, and history header icon.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.17.0</h4>
                <ul>
                  <li>
                    <strong>High-Speed Anti-Drop Transfer Engine Overhaul</strong>: Added global persistent HTTP/2 connection pooling, 64KB live streaming upload progress, 4-host round-robin anti-429 rotation, receiver HTTP <code>Range</code> resumable downloads, and 4x faster 32KB AIMD fallback; breakpoint resume continues from exact saved % with receiver-side retry banner.
                  </li>
                  <li>
                    <strong>Fixed <code>Alt+S</code> Global Capture Freeze</strong>: Added atomic re-entrancy guard, 6s capture timeout, and non-focused hidden overlay creation to eliminate Windows WebView2 deadlocks.
                  </li>
                  <li>
                    <strong>Full Right-Click Compact Mode & Refined Sidebar</strong>: Compact mode moves secondary buttons into empty/non-empty context menus across Capture, Whiteboard, and OCR; slimmer centered sidebar with unified button alignment; equal-width Settings Cancel/Save buttons with icons.
                  </li>
                  <li>
                    <strong>Whiteboard Smart Bounding-Box Export & 17-Color Wide Palette</strong>: Responsive width & height scaling, automatic content bounding-box cropping with oversize protection, and expanded 17-color palette on wide/landscape viewports.
                  </li>
                  <li>
                    <strong>AirSync Layout, Flowing Borders & Clear Clipboard</strong>: Promoted Target Save Directory into its own standalone card; animated flowing borders on active clipboard, text composer, and staged files box; added "Clear" pill button for clipboard, flowing progress bars, and uniform 1px active peer borders.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.16.0</h4>
                <ul>
                  <li>
                    <strong>Borderless Infinite Pan/Zoom Whiteboard & Guaranteed Tab Persistence</strong>: Full-area responsive infinite canvas with left-click draw, middle-drag pan, wheel or left+middle smooth zoom, right-click / mobile long-press zoom presets (150% / 200% / 50% / Reset 100%), and mobile 2-finger pinch-zoom & pan; drawings never clear across tab switches.
                  </li>
                  <li>
                    <strong>Dual Progress Bars, Monotonic Progress & Zero-Drop Multi-Photo Transfers</strong>: Added Current File + Overall Batch dual progress bars, strict monotonic progress guards (never jumps back to 0%), and automatic per-file retry + pacing for rock-solid iOS-to-Windows multi-photo batches.
                  </li>
                  <li>
                    <strong>Native OS Single/Multi-File Drag-Out (Windows & macOS)</strong>: Powered directly by Windows Shell <code>SHDoDragDrop</code> and macOS AppKit <code>NSDraggingSession</code> so single or multi-file history records drag directly out to Desktop, Explorer, or Finder.
                  </li>
                  <li>
                    <strong>Fixed iOS WeChat "Open With CineeCatch", Dual-Screen Region Capture & Settings Polish</strong>: Set <code>LSSupportsOpeningDocumentsInPlace=false</code> + foreground inbox polling so WeChat files reliably land in the AirSync staged cache box; enabled cross-monitor region capture; persisted "Hide window on capture"; fixed Windows virtual Desktop folder picker error; added Compact UI Mode, capsule pill buttons, and second-precision filenames.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.15.0</h4>
                <ul>
                  <li>
                    <strong>Fixed iOS File Transfer <code>os error 2</code></strong>: Normalized <code>file://</code> URIs in Rust and immediately staged mobile picked files into app-owned cache storage.
                  </li>
                  <li>
                    <strong>Unified Staged Files Cache Box (Desktop, Mobile & WeChat Share)</strong>: Picking files or opening from WeChat now stages items in a clean preview cache box with "Push Files" and "Remove Files" controls before sending.
                  </li>
                  <li>
                    <strong>Persistent Whiteboard + Ultra-Compact Single-Row Toolbar</strong>: Switching tabs preserves all whiteboard strokes & undo history; 10 tools fit in 1 row; colors, true 1–12px brush slider & undo/redo/clear share one adaptive row; removed background pills from main toolbar.
                  </li>
                  <li>
                    <strong>Unified 34px Standard Button Height & Bright 1.25px Flowing Gradient Border</strong>: Standardized 34px buttons across every page with single-row mobile compression; upgraded active peer outline to a bright 1.25px animated blue-purple gradient line; direct mobile crop & fullscreen capture.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.14.0</h4>
                <ul>
                  <li>
                    <strong>Pure Solid Whiteboard Export & Full Context Menus</strong>: Added a Settings option to export Whiteboards/Blackboards with pure solid white/black backgrounds or keep dots/grid; added full right-click menus to Whiteboard and Live Shared Clipboard.
                  </li>
                  <li>
                    <strong>Reload Stays on Active Tab</strong>: Persisted active tab in <code>sessionStorage</code> so clicking Reload stays on your current view.
                  </li>
                  <li>
                    <strong>Real Image/File Drag-Out & Save To Folder</strong>: Fixed history drag creating text path files; image records drag out as real PNGs, and right-click offers "Save To Folder..." on both sender and receiver.
                  </li>
                  <li>
                    <strong>Cross-Engine Flowing Gradient Border, Drop Highlight & Custom macOS Selects</strong>: Smooth linear-gradient flowing thin border on active peers, strong drop-target glow, sleek custom-styled dropdowns on macOS, and ultra-compact OCR button wrapping.
                  </li>
                  <li>
                    <strong>Guaranteed iOS IPA Release Attachment</strong>: Mobile CI jobs now auto-ensure Release existence and retry uploads so no platform asset is ever missed.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.13.0</h4>
                <ul>
                  <li>
                    <strong>Visible Mutual Consent States & Flowing Gradient Border</strong>: Peers remain visible even when unchecked, displaying clear "Peer checked you · Accept" or "Waiting for peer" badges; mutually checked devices feature a smooth animated blue-purple gradient border.
                  </li>
                  <li>
                    <strong>Multi-Monitor Split & Merged Capture (PNG Alpha)</strong>: Added "Split Capture" and "Merged Canvas" options in Settings for multi-display setups, preserving transparent empty areas in PNG exports.
                  </li>
                  <li>
                    <strong>iOS WeChat Inbox Auto-Pickup & Direct Native Photo Picker</strong>: Actively scans iOS <code>Documents/Inbox</code> on resume to auto-send shared files; switched mobile Album Multi-Select to native photo picker; fixed iOS capture preview distortion.
                  </li>
                  <li>
                    <strong>History Drag/Copy-To & Full Image Context Menus</strong>: Expanded drop target halos; added drag & rich right-click actions ("Copy to Clipboard", "Send to Other Devices", "Copy Files To...") on History plus full image context menus in Capture Preview and OCR.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.12.0</h4>
                <ul>
                  <li>
                    <strong>Fixed macOS Smart Window & Element Capture Snapping</strong>: Replaced broken JXA <code>osascript</code> bridging with native CoreGraphics + CoreFoundation FFI (<code>CGWindowListCopyWindowInfo</code>) for instant window, titlebar, content, Menu Bar & Dock snapping on macOS 10.15+ (Intel & Apple Silicon).
                  </li>
                  <li>
                    <strong>Localized Right-Click Menu & OCR Clear Image</strong>: Replaced native WebView English "Reload" with localized Chinese "刷新" / English "Reload" across the entire app, plus "Clear Image" on right-clicking loaded OCR images.
                  </li>
                  <li>
                    <strong>Strict Equal-Width 2×2 OCR Buttons & Tight 3px Group Gaps</strong>: Switched OCR result buttons to Container-Query Grid (4 equal columns or clean 2×2 wrap — never 3+1); tightened all same-group button gaps to a crisp 3px.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.11.0</h4>
                <ul>
                  <li>
                    <strong>Aligned OCR Split Layout & Clean Empty State</strong>: Horizontally aligned OCR headers and equal-height responsive action bars; replaced empty result placeholder text with a clean large icon + "No OCR Result" and hover tooltip.
                  </li>
                  <li>
                    <strong>AI Vision Test Button, API Key Eye Toggle & Smart Diagnostics</strong>: Added Eye mask toggle and Test Connection button in Settings; handled full <code>/chat/completions</code> URLs and clear diagnostics for text-only models like <code>deepseek-chat</code>.
                  </li>
                  <li>
                    <strong>Pure Machine Name + Standard Title-Case OS Version</strong>: Devices now automatically display as <code>MachineName - Windows 11</code>, <code>macOS 15.3 Sequoia</code>, or <code>iOS 18.3</code>.
                  </li>
                  <li>
                    <strong>Unified Full-Width AirSync Buttons & Folder Tag Context Menu</strong>: Standardized full-width buttons, moved live clipboard source metadata into hover tooltip, and added <code>Ctrl+C</code> + right-click Copy/Delete on Target Folder tags.
                  </li>
                  <li>
                    <strong>Centered Preview Actions & Mobile Touch Crop Capture</strong>: Centered the 5 preview action buttons; implemented mobile touch drag-box region capture, full viewport capture, and direct native file picker.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.10.0</h4>
                <ul>
                  <li>
                    <strong>Zero-Interference OS Copy/Paste Reliability</strong>: Never opens the OS clipboard when auto-sync is off or no peers are checked; added Windows <code>GetOpenClipboardWindow()</code> busy guard + 420ms settle debounce on a background thread and zero-lock native macOS <code>NSPasteboard.changeCount</code>.
                  </li>
                  <li>
                    <strong>Mutual Bidirectional Peer Checking & Subtle Unchecked Style</strong>: Unchecking a peer hides you from that peer immediately until both sides check each other; unchecked cards now use a subtle dimmed card style with only the device icon desaturated.
                  </li>
                  <li>
                    <strong>Zero-Zoom Seamless Capture & Live Brush Width Preview</strong>: Disabled Windows DWM window-open zoom animation with exact physical 1:1 monitor alignment; locked macOS overlay to <code>CanJoinAllSpaces | FullScreenAuxiliary</code> with animation disabled (zero Space switching); upgraded capture stroke-width dropdown with real-thickness colored line previews.
                  </li>
                  <li>
                    <strong>Cleaner Centered Layout & Direct iOS Actions</strong>: Masked Settings room passphrase with an Eye toggle (resets hidden on reopen); moved OCR engines & AI config into Settings; centered equal-width button groups across Capture, Whiteboard & OCR; shortened capture button labels & added mobile capture buttons; replaced mobile send sheet with 3 direct buttons (Album, Camera, Files); widened AirSync Refresh button.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.9.0</h4>
                <ul>
                  <li>
                    <strong>Root-Cause Fix for Fast, Reliable File Transfers</strong>: Fixed the <code>MAGIC_RELAY_BLOB (0xCE)</code> decrypt bug that forced all HTTPS relay transfers to fail back to throttled MQTT; separated in-flight tracking from <code>cancelled_ids</code> so retries always work; added parallel multi-IP LAN probing with 60s route caching and 3-host HTTPS relay retries.
                  </li>
                  <li>
                    <strong>3-Layer Zero-Duplicate Device Identity</strong>: Persisted stable <code>device_id</code> in settings, evicted stale same-name peers in Rust, and merged LAN + Cloud channels into one unified card per physical device (eliminating duplicate cards and accidental double-sends).
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.8.0</h4>
                <ul>
                  <li>
                    <strong>Per-Transfer Target Destination Folder Tags</strong>: Added a persistent Target Save Folder tag box in AirSync; auto-creates missing folders on the receiver and gracefully falls back to the default folder with a notice toast on any permission/path error.
                  </li>
                  <li>
                    <strong>Fixed iOS "Open With CineeCatch" from WeChat</strong>: Immediately stages incoming iOS shared files into app-owned storage and waits for peer reconnection before auto-sending.
                  </li>
                  <li>
                    <strong>Fixed Native Window Title Version</strong>: Bound native OS window title & tray tooltip dynamically to <code>CARGO_PKG_VERSION</code>.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.7.0</h4>
                <ul>
                  <li>
                    <strong>E2EE HTTPS Fast Relay & Synchronized Dual-End Progress</strong>: Cross-network file transfers (such as multi-photo sends from iPhone to Windows 11) now encrypt locally with AES-256-GCM and stream over reliable HTTPS TCP with lockstep sender/receiver progress bars and automatic 16 KB resumable fallback.
                  </li>
                  <li>
                    <strong>macOS Fixes & Flicker-Free Capture</strong>: Replaced native fullscreen Space switching on macOS with a borderless floating overlay (zero Space jumps, zero blank window); added macOS CoreGraphics window/titlebar smart-snap; fixed macOS Whiteboard pen drawing and native Rust log export ACL error.
                  </li>
                  <li>
                    <strong>Minimalist UI Overhaul & iOS Polish</strong>: Moved verbose descriptions into hover tooltips; equal-width button groups; toggle switch for hide-on-capture; single-row smart-clamped capture toolbar with preset width dropdown & classic Copy icon; clean pixel loupe; eliminated repeated iOS "Pasted from" banners via one-shot foreground sync; unified mobile "Send Photos or Files" action sheet; live-updating room status in Settings.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.6.0</h4>
                <ul>
                  <li>
                    <strong>BitTorrent/Thunder-Style Breakpoint Resume & AIMD Pacing</strong>: Deterministic file IDs + disk piece caching + 16 KB AIMD congestion control let retries resume right from received pieces, plus Cloud Presence LAN IP probing for instant gigabit HTTP upgrades.
                  </li>
                  <li>
                    <strong>Pro Zero-Flash Smart-Snap Capture Overlay</strong>: Zero black flash before capture; automatic snapping to windows, titlebars, UI controls, taskbar & fullscreen; movable 8-handle resizable selection; 12× pixel-level magnifier loupe with HEX/RGB & pixel measurements.
                  </li>
                  <li>
                    <strong>UX, Diagnostics & Raspberry Pi ARM64 Linux</strong>: Permanently remembered peer check/uncheck states; dropping an image file onto Live Clipboard decodes actual image pixels into OS clipboard; Diagnostic Logs viewer & exporter in Settings; stacked full-width AirSync buttons; native <strong>Linux ARM64 (`.deb` / `.AppImage`)</strong> builds for Raspberry Pi OS.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.5.0</h4>
                <ul>
                  <li>
                    <strong>Fast Non-Stalling Sliding-Window ARQ & Full Transfer Controls</strong>:
                    Upgraded cross-network file transfers to 48 KB sliding-window selective-repeat ARQ with automatic same-LAN gigabit HTTP upgrade, plus instant <strong>Pause, Resume, Retry, Stop, and Resend</strong> controls.
                  </li>
                  <li>
                    <strong>Zero-Lock Windows Clipboard Fix</strong>: Switched clipboard watcher to Win32 <code>GetClipboardSequenceNumber()</code> so background monitoring never locks or interferes with OS copy/paste.
                  </li>
                  <li>
                    <strong>Cleaner AirSync Layout & Zone-Aware Desktop Drag-and-Drop</strong>: Moved pairing/network config into Settings; placed Connected Devices at the top with <strong>Checked (color, auto-sync) vs. Unchecked (grayscale, paused)</strong> toggles; drop files/folders onto a peer, Live Clipboard (Ctrl+C), or Send button.
                  </li>
                  <li>
                    <strong>Single-Row Batch History, Mobile Open-With & Standardized Naming</strong>: Multi-file/folder sends collapse into one history row with Open/Folder popup menus (+ Open All); registered iOS/Android "Open With CineeCatch" (WeChat etc.); added Mobile "Save Folder" picker; unified filenames to <code>CineeCatch Type YYYY-MM-DD HHMM.ext</code>.
                  </li>
                </ul>
              </section>

              <section className="doc-block">
                <h4>✨ v0.4.0</h4>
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
    </div>,
    document.body
  );
};
