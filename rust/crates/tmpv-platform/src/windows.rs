//! Windows 窗口控制：无边框进入/退出按 core 记录的矩形真移动窗口。
//! 全屏由 GPUI 窗口接口切换（UI 统一入口），不在此重复实现。
//! 置顶真接线（HWND_TOPMOST）；整体透明在 system::set_window_opacity
//! （分层窗口 alpha，未实机验证，能力自述标 Unverified）。

#![cfg(target_os = "windows")]

use std::ffi::c_void;

use tmpv_core::Rect;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SetWindowPos,
};

/// 把窗口移到目标矩形（逻辑像素 × scale = 物理像素）。
/// 无边框进入：目标 = 视频区矩形；退出：恢复记录矩形，视频不移动。
pub fn set_window_rect(hwnd: isize, rect: Rect, scale: f32) -> Result<(), String> {
    let hwnd = HWND(hwnd as *mut c_void);
    // SAFETY: hwnd 为 GPUI 窗口句柄；NOZORDER/NOACTIVATE 不改层级与焦点。
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            (rect.x * scale).round() as i32,
            (rect.y * scale).round() as i32,
            (rect.size.width * scale).round() as i32,
            (rect.size.height * scale).round() as i32,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
    }
    .map_err(|e| format!("窗口矩形设置失败：{e}"))
}

/// 置顶开关真生效：只改 Z 序，不动位置大小焦点（影响面为零）。
pub fn set_always_on_top(hwnd: isize, pinned: bool) -> Result<(), String> {
    let hwnd = HWND(hwnd as *mut c_void);
    let insert_after = if pinned { HWND_TOPMOST } else { HWND_NOTOPMOST };
    // SAFETY: hwnd 为 GPUI 窗口句柄；NOMOVE/NOSIZE/NOACTIVATE
    // 保证只改层级，不影响位置、大小、比例、焦点。
    unsafe {
        SetWindowPos(
            hwnd,
            Some(insert_after),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )
    }
    .map_err(|e| format!("置顶设置失败：{e}"))
}
