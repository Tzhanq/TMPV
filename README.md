<p align="center"><img src="src/TMPV/Assets/icon.svg" width="96" height="96" alt="TMPV 图标"></p>

# TMPV

<p align="center"><a href="#中文简介"><b>中文</b></a> &nbsp;|&nbsp; <a href="#english-introduction"><b>English</b></a></p>

<p align="center">
  <img src="https://lf1-cdn-tos.bytegoofy.com/goofy/ies/douyin_web/public/favicon.ico" width="32" height="32" alt="抖音 TikTok 图标"> <b>抖音 TikTok</b> 长按倍速 · 松开恢复
  &nbsp;&nbsp;&nbsp;
  <img src="https://www.bilibili.com/favicon.ico" width="32" height="32" alt="B站 Bilibili 图标"> <b>B站 Bilibili</b> 长按倍速 · 松开恢复
</p>

## 中文简介

基于 MPV 的定制播放器，实现抖音、B站长按倍速播放控制效果，视频画面快捷键截图保存到粘贴板，可以直接粘贴，快、流畅、迅速。

TMPV 基于 MPV 播放内核，不大改内核，只添加真正需要的功能。实现抖音、B站长按倍速播放控制效果：长按倍速、松开恢复、双击全屏、进度拖动、倍速切换等熟悉的操作方式，搬到本地播放器上。视频画面快捷键截图保存到粘贴板，可以直接粘贴（Ctrl+C 按原始画质复制当前帧），也可导出当前帧保存为图片。还有常规倍速与长按倍速双倍速、A/D 与方向键一致操作、音量扩增到 500、画面缩放拖动旋转、Tab 媒体信息叠加、右侧播放列表和完整设置。界面轻量，流畅第一。

界面语言可在设置 > 外观中切换中文 / English（全程 UTF-8，字幕编码自动识别）。

## English Introduction

A custom player based on MPV that recreates TikTok and Bilibili's long-press speed playback controls. Screenshot the video frame with a shortcut, save it to the clipboard, and paste it directly. Fast, smooth, and responsive.

TMPV is built on the MPV playback engine without major changes to the core, adding only the features that are truly needed. It recreates TikTok and Bilibili's long-press speed playback controls: long-press for speed playback, release to restore, double-click for fullscreen, drag to seek, switch playback speed, and other familiar controls, brought to a local player. Screenshot the video frame with a shortcut, save it to the clipboard, and paste it directly (Ctrl+C copies the current frame at its original quality), or export the current frame as an image. It also includes dual regular and long-press playback speeds, A/D keys that work exactly like the arrow keys, volume boost up to 500, picture zoom, drag and rotation, a Tab media-info overlay, a playlist on the right, and complete settings. Lightweight interface, smoothness first.

Interface language can be switched between 中文 and English in Settings > Appearance (UTF-8 throughout; subtitle encoding auto-detected).

## 技术路线

- Windows 桌面，C# WPF 轻量外壳 + libmpv 原生内核（`wid` 嵌入渲染）。
- 能用 MPV 的直接用，不重写：解码/硬解、倍速、快进回退、逐帧、AB 循环、字幕/音轨、字幕音频延迟、章节、画面比例裁切、旋转、缩放平移、音量放大到 500、截图、媒体信息与实时码率/帧率/丢帧数据、同名字幕加载。
- MPV 没有、由外层补的：定制界面（顶栏/工具栏/播放列表/设置六页/菜单/悬停提示）、双倍速长按逻辑、右键时序进无边框、主题与背景皮肤、窗口绝对居中、多窗口、快捷键编辑器（多小框/冲突飘红）、鼠标侧键与滚轮组合设置、Tab 纯文字叠加排版、媒体详情两列、最近播放、Ctrl+C 截图到粘贴板、导出命名。
- 流畅优先：界面不做拖慢播放的动画；UI 刷新 4Hz；背景图片过大时设置页有官方性能提示。

## 第一版已实现（代码层面）

- 主窗口：顶栏（≡/TMPV/文件名省略号/分辨率·解码如实显示/太阳月亮/平齿描边齿轮中间圆居中/列表开关/置顶/窗口按钮）、左视频右播放列表整高、底部进度一行 + 按钮一行只在视频下方且功能全显示（上一首/播放/下一首/-1f/+1f/A-B/播放模式/字幕/音轨/倍速/音量/媒体详情/全屏）。
- 播放：播放/暂停、上下首、逐帧、AB 循环、播放模式（顺序/列表循环/单曲循环/播完暂停）、字幕（含关闭/外挂）、音轨、双倍速合并等宽面板（常规/长按 + 自定义）、音量 0–500 窄面板、媒体详情两列（输入/输出同种类、输出多解码器与丢帧、输出码率一个数字实时变）、全屏、无边框。
- 操作：A/D 与 ←/→ 完全一致；短按 →/D 松开前进 5 秒，长按满设定时间（默认 0.3 秒）长按倍速、松开恢复常规倍速；←/A 按下立即回退、长按持续回退；↑/↓ 音量点按/长按；左键单击暂停、双击全屏；右键按下无反应→松开菜单→再单击菜单消失→松开无边框；Ctrl+滚轮缩放（可改）、放大后左键拖动、换视频 100% 居中重置；鼠标侧键上下个；右键菜单级数不限（章节/延迟/比例裁切/旋转/续播/最近/复制导出/设置/关于）。
- Tab 媒体信息纯文字叠加（MPV 原生 OSD/ASS，无窗口无框，视频继续播放不暂停）。
- 设置六页固定大小、右边滚动条、开关两列：外观（主题/颜色/背景皮肤/UI 样式/窗口位置）、播放（双倍速/长按触发/模式/单多窗口/音频设备/续播/最近/记住/同名字幕/防休眠/媒体键/键盘提示单开关/文件关联打开系统页）、快捷键两列多小框冲突飘红、鼠标点击/侧键/滚轮全可改、导出原画质、关于。
- 默认功能：拖拽文件/文件夹、空状态、加载/错误提示、记住音量倍速与设置、同名字幕自动加载、播放防休眠、媒体键、播放列表删除单项、章节、字幕/音频延迟、画面比例裁切、音频输出设备、文件关联（打开 Windows 默认应用页，用户确认）、总时长/剩余时间切换、续播、最近播放。
- 不做：打开网络链接、默认工作区、浏览页签、··· 更多、苹果大圆角、左键三击。

## 第一版未完成 / 待 Windows 实测（诚实清单）

- **进度条悬停预览缩略图**：已实现（第二个 libmpv 实例后台生成、按时长 100 档缓存、防抖 120ms，不碰主播放实例）；生成失败时只显示时间。需 Windows 实测生成速度与 vo=null 截图可用性。
- **libmpv-2.dll 自动打包**：构建/publish 时由 csproj 自动从 shinchiro/mpv-winbuild-cmake GitHub Release 下载固定版本 dev 构建并复制到输出目录（附 THIRD-PARTY-NOTICES.md 许可证说明）；下载失败构建直接报错，不产出不能播放的包。
- **Windows 实机未验证**：本机为 Linux，无法构建/运行 Windows WPF 程序；代码经语法与文件完整性检查，实际编译由 GitHub Actions（windows-latest）完成，运行效果（视频区鼠标消息、右键时序、长按手感、硬解显示）需在 Windows 上实测后修正。
- 整体等比缩放、窄窗口按钮两行、播放列表时长预读、背景皮肤半透明细节为第一版近似实现，待实测打磨。
- 图标为定版白底蓝灰极简线条 + 蓝色播放三角 + 底部进度条（Assets/icon.svg），构建时生成多尺寸 .ico 设为 exe/窗口/任务栏图标，关于页显示图标与定版介绍。
- 默认声音 100、默认倍速 1.00×；全屏隐藏底部工具栏/进度条，鼠标移到最底部临时显示；白色主题为暖灰白不纯白，视频区比外框暗一点。
- 文件关联只能打开 Windows「默认应用」页面，最后一步必须用户自己确认（系统规则，无法绕过）。
- 章节取决于文件本身是否含章节信息；硬解取决于显卡与编码，不支持时自动软解并如实显示；缺失的媒体信息显示「—」。

## 构建

需要 .NET 8 SDK（Windows）：

```powershell
dotnet build src/TMPV/TMPV.csproj -c Release
dotnet publish src/TMPV/TMPV.csproj -c Release -r win-x64 --self-contained false -o publish
```

构建时自动下载 `libmpv-2.dll`（SourceForge mpv-player-windows dev 构建，固定版本见 csproj）并复制到输出/publish 目录，无需手动放置；需 7-Zip 解压（GitHub windows-latest 已预装）。
GitHub Actions 已配置：push 到 `main` 自动在 windows-latest 构建并上传 `TMPV-win-x64` 产物。

## 图标

白底蓝灰极简线条带进度条，见 `src/TMPV/Assets/icon.svg`。
