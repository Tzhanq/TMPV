# TMPV Rust 重构（开发中）

用户 2026-12-22 定版：直接 GPUI 路线、先 Windows。旧 C# 版已归档
到仓库 `archive/csharp-wpf/`，Release v1.0.0 是当前可下载使用版；
Rust 版验收通过前不替换默认下载。

底层原则（写死）：解耦、模块化、大局观、标准规范；处理问题
先找为什么、修为什么，不打补丁。冲突先说清等用户确认。

## 模块

- `crates/tmpv-core`：纯逻辑单一数据源（状态/动作/几何布局/主题/
  播放列表/媒体类型），带单元测试。布局只算一次，UI 与视频层共用。
- `crates/tmpv-player`：手写 libmpv FFI 安全封装 + Render API +
  事件泵（进度/播完/失败回灌 core）；unsafe 只在此层与平台边界。
- `crates/tmpv-platform`：平台实现与能力自述；做不到标 No 且
  界面无入口，不留占位假接口。Windows 视频层在 `windows_video`：
  下层主题底色 + 视频，布局事务统一管理。
- `crates/tmpv-ui`：GPUI 界面，只读状态、只发动作；工具栏换行不缩小。
- `crates/tmpv-app`：组装入口（`tmpv` 二进制），效果失败回灌状态。

## 运行

```bash
cargo run -p tmpv-app -- [媒体文件...]
cargo run -p tmpv-app -- --smoke   # 无头冒烟：只验证 libmpv
# 开发日志（默认关）：TMPV_DEBUG_LOG=1
```

## 已知边界（如实）

- Windows：视频下层实机画面用户已确认；布局事务/底色层/进度条
  待实机复验。无边框中键切换已接线，未实机验证。置顶/整体透明
  未实现，界面无入口。
- Linux 视频层未打通：GPUI Linux（wgpu）不暴露 GL 上下文/原生子表面。
- macOS 未实现、未验证。
