//! Windows 最小窗口尺寸守卫：横屏 480×300、竖屏 370×584 两套
//! （颠倒关系，已确认规格），按当前媒体方向自动切换。
//!
//! GPUI 只在建窗时给一套 `window_min_size`，运行时无 API 可改；
//! 这里子类化 HWND 拦截 `WM_GETMINMAXINFO`，按 core 单一数据源
//! `min_window_size(orientation)` 写最小跟踪尺寸，其余消息原样
//! 转交 GPUI 原窗口过程。方向由组装层经 [`MinSizeGuard::set_orientation`]
//! 更新，与 core 状态同源。

#![cfg(target_os = "windows")]

use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use tmpv_core::{Orientation, min_window_size};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, GWLP_WNDPROC, MINMAXINFO, SetWindowLongPtrW, WM_EXITSIZEMOVE,
    WM_GETMINMAXINFO, WNDPROC,
};

static ORIGINAL_PROC: AtomicIsize = AtomicIsize::new(0);
static PORTRAIT: AtomicBool = AtomicBool::new(false);
/// 缩放/移动结束回调（WM_EXITSIZEMOVE）：组装层接视频层刷新当前帧。
static RESIZE_END: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

pub struct MinSizeGuard;

impl MinSizeGuard {
    /// 安装守卫。单窗口原型：重复安装直接返回 Ok 不叠加子类化。
    pub fn install(hwnd: isize) -> Result<Self, String> {
        if ORIGINAL_PROC.load(Ordering::SeqCst) != 0 {
            return Ok(Self);
        }
        let hwnd = HWND(hwnd as *mut c_void);
        // SAFETY: hwnd 为 GPUI 已创建窗口；保存原过程后替换。
        let original =
            unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, min_size_proc as *const () as isize) };
        if original == 0 {
            return Err("最小尺寸守卫安装失败：SetWindowLongPtrW 返回 0".into());
        }
        ORIGINAL_PROC.store(original, Ordering::SeqCst);
        Ok(Self)
    }

    pub fn set_resize_end_callback(&self, callback: Box<dyn Fn() + Send + Sync>) {
        let _ = RESIZE_END.set(callback);
    }

    pub fn set_orientation(&self, orientation: Orientation) {
        PORTRAIT.store(orientation == Orientation::Portrait, Ordering::SeqCst);
    }
}

unsafe extern "system" fn min_size_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_EXITSIZEMOVE
        && let Some(callback) = RESIZE_END.get()
    {
        callback();
    }
    if msg == WM_GETMINMAXINFO {
        let orientation = if PORTRAIT.load(Ordering::SeqCst) {
            Orientation::Portrait
        } else {
            Orientation::Landscape
        };
        let min = min_window_size(orientation);
        // SAFETY: hwnd 有效；DPI 失败时按 96 处理。
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
        // SAFETY: WM_GETMINMAXINFO 的 lparam 指向 MINMAXINFO。
        let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
        info.ptMinTrackSize.x = (min.width * scale).round() as i32;
        info.ptMinTrackSize.y = (min.height * scale).round() as i32;
        // 不限制最大尺寸/最大化位置：交给原过程补齐其余字段前
        // 先保存最小值，原过程可能覆写，调用后再写回。
        let original: WNDPROC =
            unsafe { std::mem::transmute(ORIGINAL_PROC.load(Ordering::SeqCst)) };
        // SAFETY: original 为 GPUI 原窗口过程。
        let result = unsafe { CallWindowProcW(original, hwnd, msg, wparam, lparam) };
        info.ptMinTrackSize.x = (min.width * scale).round() as i32;
        info.ptMinTrackSize.y = (min.height * scale).round() as i32;
        return result;
    }
    let original: WNDPROC = unsafe { std::mem::transmute(ORIGINAL_PROC.load(Ordering::SeqCst)) };
    // SAFETY: original 为 GPUI 原窗口过程，其余消息原样转交。
    unsafe { CallWindowProcW(original, hwnd, msg, wparam, lparam) }
}
