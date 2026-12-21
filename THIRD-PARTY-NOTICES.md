# 第三方组件说明

## MPV / libmpv

TMPV 的播放内核为 MPV（libmpv-2.dll），构建时自动下载打包，未做修改。

- 来源：SourceForge mpv-player-windows 官方 dev 构建
  https://sourceforge.net/projects/mpv-player-windows/files/libmpv/
- 固定版本：mpv-dev-x86_64-20261108-git-55d3feb45c.7z
- MPV 项目：https://mpv.io/ ，源码：https://github.com/mpv-player/mpv
- 许可证：MPV 以 GNU GPL v2 或更高版本（部分组件 LGPL）发布，
  完整许可证文本见 https://github.com/mpv-player/mpv/blob/master/LICENSE.GPL
  与 https://github.com/mpv-player/mpv/blob/master/Copyright 。
  使用与再分发 libmpv-2.dll 时请遵守其许可证条款，并保留本说明。

TMPV 外壳代码与 MPV 内核为独立组件，TMPV 通过 libmpv 公开 API 调用内核。
