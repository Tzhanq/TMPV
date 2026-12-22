//! 平台差异隔离：统一能力接口 + 各平台实现。
//! 某平台做不到时返回明确的“不支持”，界面如实提示，不假装成功。

pub mod dialog;
pub mod linux;
pub mod macos;
pub mod windows;
#[cfg(target_os = "windows")]
pub mod windows_min_size;
#[cfg(target_os = "windows")]
pub mod windows_video;

use tmpv_core::Rect;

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
    /// 代码结构已备，未在该平台验证。
    Unverified,
    /// 系统限制或尚未实现。
    No,
}

pub trait WindowBackend {
    fn capabilities(&self) -> PlatformCapabilities;
    fn set_window_rect(&self, rect: Rect) -> Result<(), String>;
    fn set_fullscreen(&self, fullscreen: bool) -> Result<(), String>;
    fn set_always_on_top(&self, on_top: bool) -> Result<(), String>;
}

/// 当前平台的能力自述。
pub fn current_capabilities() -> PlatformCapabilities {
    #[cfg(target_os = "windows")]
    {
        windows::WindowsBackend.capabilities()
    }
    #[cfg(target_os = "macos")]
    {
        macos::MacosBackend.capabilities()
    }
    #[cfg(target_os = "linux")]
    {
        linux::LinuxBackend.capabilities()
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
