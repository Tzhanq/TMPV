//! libmpv 安全封装：生命周期、命令、属性、事件、Render API。
//!
//! `unsafe` 只允许出现在本 crate 的 FFI 边界内；界面层拿不到
//! `mpv_handle`，只能经 [`Player`] 的语义方法操作。

mod sys;

pub mod render;

use std::ffi::{CStr, CString};
use std::path::Path;
use std::ptr::NonNull;

use tmpv_core::Effect;

#[derive(Debug)]
pub struct MpvError {
    pub code: i32,
    pub message: String,
}

impl std::fmt::Display for MpvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "libmpv 错误 {}：{}", self.code, self.message)
    }
}

impl std::error::Error for MpvError {}

fn check(code: i32) -> Result<(), MpvError> {
    if code >= 0 {
        return Ok(());
    }
    // SAFETY: mpv_error_string 返回静态字符串，生命周期不受调用方影响。
    let message = unsafe {
        let ptr = sys::mpv_error_string(code);
        if ptr.is_null() {
            "未知错误".to_string()
        } else {
            CStr::from_ptr(ptr).to_string_lossy().into_owned()
        }
    };
    Err(MpvError { code, message })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerEvent {
    FileLoaded,
    PlaybackRestart,
    EndFile,
    Shutdown,
    Other(i32),
}

/// 一个 libmpv 实例。单线程使用约定：所有调用在创建它的线程或
/// 经内部同步后调用；事件泵线程只调用 `wait_event`/`wakeup`。
pub struct Player {
    handle: NonNull<sys::mpv_handle>,
    destroyed: bool,
}

// SAFETY: libmpv client API 允许跨线程调用（事件等待与 wakeup 除外需
// 注意单消费者）；本封装不共享裸指针给外部，移动所有权是安全的。
unsafe impl Send for Player {}

impl Player {
    /// 创建并初始化。`vo=libmpv` 表示画面由 Render API 交付，
    /// 不让 mpv 自己开窗口。
    pub fn new() -> Result<Self, MpvError> {
        // SAFETY: mpv_create 返回新句柄或空指针。
        let raw = unsafe { sys::mpv_create() };
        let handle = NonNull::new(raw).ok_or(MpvError {
            code: -1,
            message: "mpv_create 返回空指针".into(),
        })?;
        let player = Self {
            handle,
            destroyed: false,
        };
        player.set_option("vo", "libmpv")?;
        player.set_option("terminal", "no")?;
        player.set_option("input-default-bindings", "no")?;
        // SAFETY: handle 由 mpv_create 产生且尚未初始化。
        check(unsafe { sys::mpv_initialize(player.handle.as_ptr()) })?;
        Ok(player)
    }

    pub fn client_api_version() -> (u64, u64) {
        // SAFETY: 无参数纯查询。
        let version = unsafe { sys::mpv_client_api_version() };
        (version >> 16, version & 0xffff)
    }

    fn set_option(&self, name: &str, value: &str) -> Result<(), MpvError> {
        let name = CString::new(name).expect("选项名不含 NUL");
        let value = CString::new(value).expect("选项值不含 NUL");
        // SAFETY: handle 有效，字符串在调用期间存活。
        check(unsafe {
            sys::mpv_set_option_string(self.handle.as_ptr(), name.as_ptr(), value.as_ptr())
        })
    }

    pub fn set_property_string(&self, name: &str, value: &str) -> Result<(), MpvError> {
        let name = CString::new(name).expect("属性名不含 NUL");
        let value = CString::new(value).expect("属性值不含 NUL");
        // SAFETY: 同上。
        check(unsafe {
            sys::mpv_set_property_string(self.handle.as_ptr(), name.as_ptr(), value.as_ptr())
        })
    }

    pub fn set_property_double(&self, name: &str, mut value: f64) -> Result<(), MpvError> {
        let name = CString::new(name).expect("属性名不含 NUL");
        // SAFETY: MPV_FORMAT_DOUBLE 期望 double*，value 在调用期间存活。
        check(unsafe {
            sys::mpv_set_property(
                self.handle.as_ptr(),
                name.as_ptr(),
                sys::MPV_FORMAT_DOUBLE,
                (&raw mut value).cast(),
            )
        })
    }

    pub fn set_property_flag(&self, name: &str, value: bool) -> Result<(), MpvError> {
        let name = CString::new(name).expect("属性名不含 NUL");
        let mut flag: i32 = i32::from(value);
        // SAFETY: MPV_FORMAT_FLAG 期望 int*。
        check(unsafe {
            sys::mpv_set_property(
                self.handle.as_ptr(),
                name.as_ptr(),
                sys::MPV_FORMAT_FLAG,
                (&raw mut flag).cast(),
            )
        })
    }

    pub fn get_property_string(&self, name: &str) -> Option<String> {
        let name = CString::new(name).ok()?;
        // SAFETY: 返回的字符串需 mpv_free 释放。
        unsafe {
            let ptr = sys::mpv_get_property_string(self.handle.as_ptr(), name.as_ptr());
            if ptr.is_null() {
                return None;
            }
            let value = CStr::from_ptr(ptr).to_string_lossy().into_owned();
            sys::mpv_free(ptr.cast());
            Some(value)
        }
    }

    pub fn get_property_double(&self, name: &str) -> Option<f64> {
        let name = CString::new(name).ok()?;
        let mut value: f64 = 0.0;
        // SAFETY: MPV_FORMAT_DOUBLE 写入 double。
        let code = unsafe {
            sys::mpv_get_property(
                self.handle.as_ptr(),
                name.as_ptr(),
                sys::MPV_FORMAT_DOUBLE,
                (&raw mut value).cast(),
            )
        };
        (code >= 0).then_some(value)
    }

    pub fn command(&self, args: &[&str]) -> Result<(), MpvError> {
        let c_args: Vec<CString> = args
            .iter()
            .map(|a| CString::new(*a).expect("命令参数不含 NUL"))
            .collect();
        let mut ptrs: Vec<*const std::ffi::c_char> = c_args.iter().map(|a| a.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        // SAFETY: ptrs 以空指针结尾，字符串在调用期间存活。
        check(unsafe { sys::mpv_command(self.handle.as_ptr(), ptrs.as_ptr()) })
    }

    pub fn load_file(&self, path: &Path) -> Result<(), MpvError> {
        let path = path.to_string_lossy();
        self.command(&["loadfile", &path, "replace"])
    }

    /// 等待一个事件（超时秒）。事件泵线程专用。
    pub fn wait_event(&self, timeout_seconds: f64) -> PlayerEvent {
        // SAFETY: 返回的事件指针归 mpv 所有，下次 wait 前有效；只读 id。
        let event = unsafe { sys::mpv_wait_event(self.handle.as_ptr(), timeout_seconds) };
        if event.is_null() {
            return PlayerEvent::Other(0);
        }
        // SAFETY: event 非空且指向 mpv_event。
        let id = unsafe { (*event).event_id };
        match id {
            sys::MPV_EVENT_FILE_LOADED => PlayerEvent::FileLoaded,
            sys::MPV_EVENT_PLAYBACK_RESTART => PlayerEvent::PlaybackRestart,
            sys::MPV_EVENT_END_FILE => PlayerEvent::EndFile,
            sys::MPV_EVENT_SHUTDOWN => PlayerEvent::Shutdown,
            other => PlayerEvent::Other(other),
        }
    }

    pub fn wakeup(&self) {
        // SAFETY: handle 有效。
        unsafe { sys::mpv_wakeup(self.handle.as_ptr()) }
    }

    /// 执行 core 产生的播放类效果；窗口类效果归平台层，这里忽略并返回 false。
    pub fn apply_effect(&self, effect: &Effect) -> Result<bool, MpvError> {
        match effect {
            Effect::LoadFile { path, .. } => self.load_file(path)?,
            Effect::SetPaused(paused) => self.set_property_flag("pause", *paused)?,
            Effect::SeekBy(seconds) => {
                self.command(&["seek", &seconds.to_string(), "relative"])?;
            }
            Effect::SetSpeed(speed) => self.set_property_double("speed", *speed)?,
            Effect::SetVolume(volume) => self.set_property_double("volume", *volume)?,
            Effect::SetMuted(muted) => self.set_property_flag("mute", *muted)?,
            Effect::SetWindowRect(_) | Effect::SetFullscreen(_) | Effect::SetPlaylistVisible(_) => {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(crate) fn raw_handle(&self) -> *mut sys::mpv_handle {
        self.handle.as_ptr()
    }

    /// 正常退出路径：先发 quit 命令，等 SHUTDOWN 事件确认事件循环
    /// 结束；超时未确认则升级为 terminate_destroy 强制终止。
    /// 无论哪条路径都拿到明确结果，不留杀不掉的实例。
    /// 注意：调用前必须先释放 RenderHandle（渲染上下文）。
    pub fn shutdown(mut self, timeout: std::time::Duration) -> ShutdownOutcome {
        let deadline = std::time::Instant::now() + timeout;
        if self.command(&["quit"]).is_ok() {
            loop {
                let remaining = deadline.saturating_duration_since(std::time::Instant::now());
                if remaining.is_zero() {
                    break;
                }
                match self.wait_event(remaining.as_secs_f64()) {
                    PlayerEvent::Shutdown => {
                        self.destroy();
                        return ShutdownOutcome::CleanQuit;
                    }
                    PlayerEvent::Other(0) => break,
                    _ => {}
                }
            }
        }
        self.destroy();
        ShutdownOutcome::ForcedTerminate
    }

    fn destroy(&mut self) {
        // SAFETY: handle 由 mpv_create 产生；destroy 后置空防重复释放，
        // Drop 检查空指针跳过。
        unsafe { sys::mpv_terminate_destroy(self.handle.as_ptr()) }
        self.handle = NonNull::dangling();
        self.destroyed = true;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShutdownOutcome {
    /// quit 命令后收到 SHUTDOWN 事件，干净退出。
    CleanQuit,
    /// 超时未确认，已强制 terminate_destroy。
    ForcedTerminate,
}

impl Drop for Player {
    fn drop(&mut self) {
        if !self.destroyed {
            // 兜底：未走 shutdown() 时强制终止，不留残留实例。
            // SAFETY: handle 由 mpv_create 产生且未被 destroy。
            unsafe { sys::mpv_terminate_destroy(self.handle.as_ptr()) }
        }
    }
}
