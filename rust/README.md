# TMPV Rust 原型（阶段 1：GPUI 最小原型）

用户 2026-12-22 定版：直接按 GPUI 路线做。方案见
`../files/TMPV-Rust重构方案-2026-12-22.md`。

现有 C# 版在 `../TMPV/`，是已确认发布版；本原型并行开发，
验收通过前不覆盖、不替换默认下载。

## 模块

- `crates/tmpv-core`：纯逻辑（状态/动作/几何/播放列表/媒体类型），带单元测试。
- `crates/tmpv-player`：手写 libmpv FFI 安全封装 + Render API；unsafe 只在此层。
- `crates/tmpv-platform`：平台能力接口 + Linux/Windows/macOS 实现与自述。
- `crates/tmpv-ui`：GPUI 界面骨架，只读状态、只发动作。
- `crates/tmpv-app`：组装入口（`tmpv` 二进制）。

## 运行

```bash
cargo run -p tmpv-app -- [媒体文件...]
cargo run -p tmpv-app -- --smoke   # 无头冒烟：只验证 libmpv
```

## 已知边界（如实）

- Linux 视频层未打通：GPUI Linux（wgpu）不暴露 GL 上下文/原生子表面，
  libmpv OpenGL/EGL 帧进窗口的路径待验证；界面视频区如实显示状态，
  不放假画面。软件渲染仅作验证/兜底。
- Windows 视频在下层、GPUI 透明界面在上层（vendored patch
  `gpui_renderer_d3d11` 一行，见 `vendor/README.md`）；未实机验证；
  `.github/workflows/windows-build.yml` 只做构建检查。
- macOS 未实现、未验证。
