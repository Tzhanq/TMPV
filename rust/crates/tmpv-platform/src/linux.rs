//! Linux 平台层。
//!
//! 视频路线：libmpv OpenGL/EGL Render API。卡点（原型实测结论）：
//! GPUI Linux 渲染器是 wgpu，不暴露 GL 上下文、原生子表面或
//! 纹理导入接口；Iris 的“原生图层在下、透明界面在上”在
//! Windows/macOS 靠 DirectComposition/CAOpenGLLayer，Linux 没有
//! 对应物直接套用。可行方向（待原型下一轮验证）：
//! 1. 独立 EGL 上下文渲染到共享纹理，再经 wgpu 导入（需 GPUI 开口）；
//! 2. X11 下用子窗口承载视频层（Wayland 不适用）；
//! 3. 软件渲染帧转 GPUI 图片（CPU 拷贝，只作兜底）。
//!
//! 在验证前，Linux 视频层状态如实标为未打通。

use tmpv_core::Rect;

use crate::{PlatformCapabilities, Support, WindowBackend};

pub struct LinuxBackend;

impl WindowBackend for LinuxBackend {
    fn capabilities(&self) -> PlatformCapabilities {
        PlatformCapabilities {
            platform: "Linux",
            video_backend: "libmpv OpenGL/EGL Render API（与 GPUI wgpu 的集成未打通）",
            borderless: Support::Unverified,
            fullscreen_edge_popups: Support::Unverified,
            overall_transparency: Support::Unverified,
            // Wayland 下置顶与全局定位受合成器限制，不能按 Windows 承诺。
            always_on_top: Support::No,
            verified: "仅编译与无头冒烟；无显示环境，未做窗口实测",
        }
    }

    fn set_window_rect(&self, _rect: Rect) -> Result<(), String> {
        Err("Linux 窗口矩形控制未实现（Wayland 下由合成器决定）".into())
    }

    fn set_fullscreen(&self, _fullscreen: bool) -> Result<(), String> {
        Err("Linux 全屏切换未接 GPUI 窗口接口".into())
    }

    fn set_always_on_top(&self, _on_top: bool) -> Result<(), String> {
        Err("Wayland 不支持应用自设窗口置顶".into())
    }
}
