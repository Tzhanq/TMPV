//! macOS 平台层占位：CAOpenGLLayer 下层 + GPUI Metal 透明界面
//! （Iris 已证明），无实机未验证。

use tmpv_core::Rect;

use crate::{PlatformCapabilities, Support, WindowBackend};

pub struct MacosBackend;

impl WindowBackend for MacosBackend {
    fn capabilities(&self) -> PlatformCapabilities {
        PlatformCapabilities {
            platform: "macOS",
            video_backend: "libmpv OpenGL Render API + CAOpenGLLayer 下层（未实现）",
            borderless: Support::Unverified,
            fullscreen_edge_popups: Support::Unverified,
            overall_transparency: Support::Unverified,
            always_on_top: Support::Unverified,
            verified: "未验证：无 macOS 实机",
        }
    }

    fn set_window_rect(&self, _rect: Rect) -> Result<(), String> {
        Err("macOS 窗口控制未实现".into())
    }

    fn set_fullscreen(&self, _fullscreen: bool) -> Result<(), String> {
        Err("macOS 全屏切换未实现".into())
    }

    fn set_always_on_top(&self, _on_top: bool) -> Result<(), String> {
        Err("macOS 置顶未实现".into())
    }
}
