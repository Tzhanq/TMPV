# TMPV 旧版归档（C# WPF）

这是 TMPV 的旧版代码归档：C# WPF 外壳 + libmpv，仅支持 Windows。

**此版本已过时，停止维护，不再更新。** 代码保留在此仅供参考和查阅历史，不建议在此基础上继续开发。

## 最后发布版

- 版本：v1.0.0
- 下载：https://github.com/Tzhanq/TMPV/releases/tag/v1.0.0
- 运行需要 .NET 8 桌面运行时（.NET Desktop Runtime），没装双击可能没反应或提示安装。官方下载：https://dotnet.microsoft.com/en-us/download/dotnet/8.0
- 只做过 Windows 64 位实机测试；x86（32 位）和 ARM64 包未实测。Linux 无此版本（WPF 是 Windows 专属界面技术）。

## 新版

TMPV 正在用 Rust 重构，目标是流畅优先、尽量全平台。代码在仓库的 `rust/` 目录，开发中，尚未发布。

## 本目录内容

- `src/`：C# WPF 源码
- `installer/`：Windows 安装包脚本
- `tools/`：图标生成脚本
- `docs/images/`：旧版功能介绍图
