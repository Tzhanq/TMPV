<p align="center"><img src="archive/csharp-wpf/src/TMPV/Assets/icon.svg" width="96" height="96" alt="TMPV 图标"></p>

# TMPV

<p align="center"><b>中文</b> &nbsp;|&nbsp; <a href="README.en.md">English</a></p>

<p align="center">📧 联系邮箱 / Contact: <a href="mailto:tzhanq@126.com">tzhanq@126.com</a></p>

<p align="center">
  <img src="https://lf1-cdn-tos.bytegoofy.com/goofy/ies/douyin_web/public/favicon.ico" width="32" height="32" alt="抖音 TikTok 图标"> <b>抖音 TikTok</b> 长按倍速 · 松开恢复
  &nbsp;&nbsp;&nbsp;
  <img src="https://www.bilibili.com/favicon.ico" width="32" height="32" alt="B站 Bilibili 图标"> <b>B站 Bilibili</b> 长按倍速 · 松开恢复
</p>

> [!WARNING]
> **⚠ 注意事项：** TMPV 正在用 Rust 重构中，新版还没做完。目前能正常下载使用的是旧版（C# 版）v1.0.0，已经不影响正常普通使用了，但还有许多小 bug。鼠标中键点按实现无边框播放已经实现了，但点太快、操作太频繁时，可能会出现一点问题。目前只做了 Windows 平台 64 位测试，其他平台和位数还没测过。

> [!WARNING]
> **⚠ 注意：** 旧版播放器出现的所有 bug，都可以鼠标右键关闭播放器来解决。

> [!IMPORTANT]
> **ⓘ 招募维护者：** 作者维护不定时，可能很久才会维护一次。欢迎有大佬接手继续维护、优化：可以直接 Fork 改完提 Pull Request，也可以邮件联系 tzhanq@126.com，我把你加为协作者。

## 下载（旧版，确认好的发布版）

确认好的发布版请优先下载这个：[TMPV v1.0.0 Releases](https://github.com/Tzhanq/TMPV/releases/tag/v1.0.0)（Windows x64 已实测；另有 32 位与 ARM64 的安装包和便携式压缩包，未实测）。

旧版运行需要 Microsoft .NET 8 桌面运行时：没装的话双击会没反应/提示安装，请到微软官方页面下载安装：https://dotnet.microsoft.com/en-us/download/dotnet/8.0 （选 .NET Desktop Runtime → Windows → 对应架构安装程序）。

旧版源码已归档在 [`archive/csharp-wpf/`](archive/csharp-wpf/)，不再维护。

## Rust 重构（开发中）

TMPV 正在用 **Rust + GPUI + libmpv** 重构，目标是绝对流畅、绝对迅速，并尽量全平台（Windows / Linux / macOS）。源码在 [`rust/`](rust/) 目录。

当前进度（2026-12-22）：

- 模块化架构骨架完成：核心逻辑、libmpv 封装、平台层、GPUI 界面分开，重复功能只写一份；
- Linux 本地验证通过：编译、冒烟测试、15 个单元测试、静态检查全绿；
- Windows 自动构建验证通过：能编译、libmpv 能加载、正常退出；
- 视频画面显示、无边框/全屏等窗口效果还在开发，**新版暂时不能当播放器用**，请先下载上面的旧版。

## 中文简介

基于 MPV 的定制播放器，实现抖音、B站长按倍速，视频无边框播放，快捷键截图到粘贴板直接粘贴，快、流畅、迅速。

TMPV 基于 MPV 播放内核，不大改内核，只添加真正需要的功能。以下功能为旧版已实现、Rust 新版按同一规格重做的目标：

- **打开视频自动等比例缩放、没有黑边**：根据视频大小和宽高比自动缩放，横屏、竖屏和不常见比例都一样。
- **抖音、B站长按倍速**：长按倍速、松开恢复，常规倍速与长按倍速分开设置。
- **鼠标中键视频无边框播放**：点一下只剩视频画面，再点一下恢复边框和播放列表。
- **截图到粘贴板**：快捷键按原始画质复制当前帧到粘贴板，可以直接粘贴；也能导出为图片文件。
- **进度条缩略图预览**：鼠标在进度条上移动时，实时显示对应位置的缩略图和时间。
- **一个功能可以设置多个快捷键**：例如回退同时绑 A 和 ←、前进同时绑 D 和 →。
- **上一帧 / 下一帧**：一帧一帧调整画面，方便找准画面截图。
- 还有右侧播放列表、全屏、画面缩放拖动旋转、音量扩增到 500、Tab 媒体信息、字幕与音轨、白天/黑夜主题、背景图片皮肤、整体透明度、完整设置等功能。

旧版功能图在 [`archive/csharp-wpf/docs/images/`](archive/csharp-wpf/docs/images/)。

## 技术路线

- 播放内核：libmpv（MPV），能用 MPV 的直接用，不重写解码。
- 新版：Rust + GPUI 界面，原生视频图层在下、透明界面在上，流畅第一，不做拖慢播放的动画。
- 旧版：C# WPF 外壳 + libmpv，已归档停维护。
- 许可证：MIT（见 [LICENSE](LICENSE)）；libmpv 按其自身许可分发，见 THIRD-PARTY-NOTICES.md。
