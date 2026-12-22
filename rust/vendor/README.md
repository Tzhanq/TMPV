# vendor 说明：gpui_renderer_d3d11 一行 patch

## 为什么 patch

TMPV 的 Windows 视频层结构（用户 2026-12-22 确认「视频放下面」）：
同一 HWND 两层 DirectComposition 目标——**下层给原生视频，上层给
GPUI 透明界面**。这样全屏时工具栏/播放列表弹出来能盖在视频上，
视频不缩不动。

GPUI 0.3.0 的 D3D11 渲染器默认用 `CreateTargetForHwnd(hwnd, false)`
占下层。把这一行改成 `true`，GPUI 界面到上层，下层留给视频。

## patch 范围（只此一处）

- 包：`gpui_renderer_d3d11` 0.3.0（GPUI 本体不 patch）
- 文件：`gpui_renderer_d3d11/src/directx_renderer.rs`
- 改动：`CreateTargetForHwnd(hwnd, false)` → `(hwnd, true)`，附注释
- 其余文件与 crates.io 原包一致；许可 Apache-2.0，`LICENSE-APACHE` 保留
- 接线：工作区根 `Cargo.toml` 的 `[patch.crates-io]`

## 升级 GPUI 时的维护方法

1. 从 crates.io 取新版 `gpui_renderer_d3d11`，整包替换本目录
   （删 `.cargo-ok`、`.cargo_vcs_info.json`、包内 `Cargo.lock`）。
2. 在新版 `src/directx_renderer.rs` 找 `CreateTargetForHwnd`，
   确认仍是同一处、参数仍是 topmost 布尔；改 `false`→`true` 并加注释。
   若上游已提供官方开关或结构变化，停下来评估，不要硬套。
3. 同步升级工作区 `gpui` / `gpui_platform` 版本号，本地
   fmt/clippy/test + Windows 交叉 clippy，CI 绿后再交付；
   实机画面与全屏叠层等用户截图确认。
