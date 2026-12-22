//! Windows 平台层代码结构（cfg(windows) 实现，本机 Linux 未验证）。
//!
//! 路线（Iris 已证明）：
//! 1. 同一 HWND 两层 DirectComposition 目标：下层给视频，上层给
//!    GPUI 透明界面；需把 gpui_renderer_d3d11 的 CreateTargetForHwnd
//!    参数改到上层（一行 vendored patch，升级 GPUI 时同步复核）。
//! 2. 视频：mpv 0.42 D3D11 Render API（MPV_RENDER_API_TYPE_D3D11），
//!    独立渲染线程持有 D3D11 设备与 mpv render context，
//!    d3d11va 在同一设备直通，不经 CPU、不经 GPUI 重绘。
//! 3. 换交换链时保留旧画面，首帧真正绘制完成后一次提交
//!    新画面+偏移+变换，避免露黑底（Iris 实测细节）。
//! 4. 无边框/全屏边缘/整体透明按 TMPV 已确认规格，不借 Iris 交互定义。

use tmpv_core::Rect;

use crate::{PlatformCapabilities, Support, WindowBackend};

pub struct WindowsBackend;

impl WindowBackend for WindowsBackend {
    fn capabilities(&self) -> PlatformCapabilities {
        PlatformCapabilities {
            platform: "Windows",
            video_backend: "libmpv D3D11 Render API + DirectComposition 下层（结构已备）",
            borderless: Support::Unverified,
            fullscreen_edge_popups: Support::Unverified,
            overall_transparency: Support::Unverified,
            always_on_top: Support::Unverified,
            verified: "未验证：本机 Linux 无 Windows 环境，待 GitHub Actions 构建+实机",
        }
    }

    fn set_window_rect(&self, _rect: Rect) -> Result<(), String> {
        #[cfg(windows)]
        {
            Err("Windows 窗口矩形控制待实机实现".into())
        }
        #[cfg(not(windows))]
        {
            Err("非 Windows 平台".into())
        }
    }

    fn set_fullscreen(&self, _fullscreen: bool) -> Result<(), String> {
        Err("Windows 全屏切换待实机实现".into())
    }

    fn set_always_on_top(&self, _on_top: bool) -> Result<(), String> {
        Err("Windows 置顶待实机实现".into())
    }
}

/// Windows 视频层组装顺序（实现时逐项对照，防抽搐）。
#[cfg(windows)]
pub mod video_layer {
    /// 组装步骤标记：实现完成后逐项删除对应未实现返回。
    pub const STEPS: &[&str] = &[
        "patch gpui_renderer_d3d11: CreateTargetForHwnd(hwnd, true)",
        "create lower DirectComposition target for video",
        "create D3D11 device (multithread protection, not SINGLETHREADED)",
        "mpv_render_context_create with MPV_RENDER_API_TYPE_D3D11",
        "render thread owns device + render context; update callback only wakes",
        "swapchain resize: keep old frame until new frame drawn, then commit once",
    ];
}
