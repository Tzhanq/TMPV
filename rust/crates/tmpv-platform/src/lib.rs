//! 平台差异隔离：能力自述 + 各平台实现。
//! 做不到的明确标 No 且界面不出现入口；不留占位假接口。

pub mod clipboard;
pub mod dialog;
pub mod files;
pub mod settings_file;
pub mod system;
#[cfg(target_os = "windows")]
pub mod windows;
#[cfg(target_os = "windows")]
pub mod windows_min_size;
#[cfg(target_os = "windows")]
pub mod windows_video;

/// 平台能力自述：原型阶段先把“能做什么、不能做什么”说清，
/// 避免按一个平台的经验承诺另一个平台。
#[derive(Debug, Clone, PartialEq)]
pub struct PlatformCapabilities {
    pub platform: &'static str,
    /// 视频原生图层后端说明。
    pub video_backend: &'static str,
    pub borderless: Support,
    pub fullscreen_edge_popups: Support,
    pub overall_transparency: Support,
    pub always_on_top: Support,
    pub verified: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Support {
    /// 已实现并验证。
    Yes,
    /// 已实现，未在该平台实机验证。
    Unverified,
    /// 未实现或系统限制；界面不出现对应入口。
    No,
}

/// 当前平台的能力自述（如实，不假装）。
pub fn current_capabilities() -> PlatformCapabilities {
    #[cfg(target_os = "windows")]
    {
        PlatformCapabilities {
            platform: "Windows",
            video_backend: "libmpv D3D11 Render API + DirectComposition 下层（主题底色 + 视频）",
            borderless: Support::Unverified,
            fullscreen_edge_popups: Support::Unverified,
            // system::set_window_opacity 已实现分层窗口 alpha，
            // 未实机验证；且分层 alpha 会让文字图标一起变淡，
            // 与规格「文字图标不透明度不变」有差距，见 system.rs 标注。
            overall_transparency: Support::Unverified,
            always_on_top: Support::Unverified,
            verified: "CI 构建验证；实机画面用户已确认，布局事务待实机复验",
        }
    }
    #[cfg(target_os = "macos")]
    {
        PlatformCapabilities {
            platform: "macOS",
            video_backend: "未实现（路线：OpenGL + CAOpenGLLayer 下层）",
            borderless: Support::No,
            fullscreen_edge_popups: Support::No,
            overall_transparency: Support::No,
            always_on_top: Support::No,
            verified: "未验证：无 macOS 实机",
        }
    }
    #[cfg(target_os = "linux")]
    {
        PlatformCapabilities {
            platform: "Linux",
            video_backend: "未打通（GPUI wgpu 不暴露 GL 上下文/原生子表面）",
            borderless: Support::No,
            fullscreen_edge_popups: Support::No,
            overall_transparency: Support::No,
            always_on_top: Support::No,
            verified: "仅编译与无头冒烟；无显示环境，未做窗口实测",
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        PlatformCapabilities {
            platform: "未知平台",
            video_backend: "无",
            borderless: Support::No,
            fullscreen_edge_popups: Support::No,
            overall_transparency: Support::No,
            always_on_top: Support::No,
            verified: "未验证",
        }
    }
}
