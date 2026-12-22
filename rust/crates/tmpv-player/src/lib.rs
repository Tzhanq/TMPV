//! libmpv 安全封装：生命周期、命令、属性、事件、Render API。
//!
//! `unsafe` 只允许出现在本 crate 的 FFI 边界内；界面层拿不到
//! `mpv_handle`，只能经 [`Player`] 的语义方法操作。

mod features;
mod png;
mod sys;

pub mod render;

use std::ffi::{CStr, CString};
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::Mutex;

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

#[derive(Debug, Clone, PartialEq)]
pub enum PlayerEvent {
    FileLoaded,
    PlaybackRestart,
    /// 播放结束：error 为 Some 时是失败，消息来自 libmpv。
    EndFile {
        error: Option<String>,
    },
    /// 属性变化（已观察属性）：数值统一 f64，pause 为 0/1。
    PropertyChanged {
        name: String,
        value: Option<f64>,
    },
    Shutdown,
    Other(i32),
}

/// 一个 libmpv 实例。单线程使用约定：所有调用在创建它的线程或
/// 经内部同步后调用；事件泵线程只调用 `wait_event`/`wakeup`。
pub struct Player {
    handle: NonNull<sys::mpv_handle>,
    destroyed: bool,
    /// 最近一次复制/导出当前帧写出的文件（apply_effect 只回 bool，
    /// 路径经 `last_screenshot_path` 回传组装层放剪贴板/提示）。
    last_screenshot: Mutex<Option<PathBuf>>,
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
            last_screenshot: Mutex::new(None),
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

    pub fn set_property_int64(&self, name: &str, mut value: i64) -> Result<(), MpvError> {
        let name = CString::new(name).expect("属性名不含 NUL");
        // SAFETY: MPV_FORMAT_INT64 期望 int64_t*，value 在调用期间存活。
        check(unsafe {
            sys::mpv_set_property(
                self.handle.as_ptr(),
                name.as_ptr(),
                sys::MPV_FORMAT_INT64,
                (&raw mut value).cast(),
            )
        })
    }

    pub fn get_property_int64(&self, name: &str) -> Option<i64> {
        let name = CString::new(name).ok()?;
        let mut value: i64 = 0;
        // SAFETY: MPV_FORMAT_INT64 写入 int64_t。
        let code = unsafe {
            sys::mpv_get_property(
                self.handle.as_ptr(),
                name.as_ptr(),
                sys::MPV_FORMAT_INT64,
                (&raw mut value).cast(),
            )
        };
        (code >= 0).then_some(value)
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
        wait_event_on(self.handle.as_ptr(), timeout_seconds)
    }

    /// 创建事件泵客户端：独立事件队列，观察进度/时长/暂停/媒体尺寸，
    /// 以及章节/字幕轨/音轨/轨道列表变化（完整版轨道与章节入口靠它
    /// 刷新，不轮询）。状态只从事件回灌 core，不乐观猜测。
    /// `sid`/`aid` 为 `no` 时数值为空（value=None）但事件照常到达；
    /// `track-list` 是节点类型，以 NONE 格式观察只收变化通知，
    /// 收到后组装层调 `query_tracks` 取全量。
    pub fn event_pump(&self) -> Result<EventPump, MpvError> {
        let name = CString::new("tmpv-events").expect("常量字符串");
        // SAFETY: handle 有效；返回新 client 句柄或空。
        let raw = unsafe { sys::mpv_create_client(self.handle.as_ptr(), name.as_ptr()) };
        let handle = NonNull::new(raw).ok_or(MpvError {
            code: -1,
            message: "mpv_create_client 返回空指针".into(),
        })?;
        let pump = EventPump { handle };
        for property in [
            "time-pos", "duration", "pause", "dwidth", "dheight", "chapter", "sid", "aid",
        ] {
            pump.observe(property)?;
        }
        pump.observe_format("track-list", sys::MPV_FORMAT_NONE)?;
        Ok(pump)
    }

    pub fn wakeup(&self) {
        // SAFETY: handle 有效。
        unsafe { sys::mpv_wakeup(self.handle.as_ptr()) }
    }

    /// 执行 core 产生的播放类效果，返回 true 表示已由播放器层处理。
    ///
    /// 返回 false（交组装层/平台层，不假装已处理）：
    /// - 窗口类：`SetWindowRect`/`SetFullscreen`/`SetAlwaysOnTop`/
    ///   `SetOpacity`（整体透明度含视频区是窗口合成，libmpv 无此能力）；
    /// - `PersistSettings`（组装层原子写）；
    /// - `SetPreventSleep`：这里尽力设 mpv 的 `stop-screensaver`，
    ///   但 libmpv 渲染模式下它不保证阻止系统休眠，真防休眠归平台层；
    /// - `QueryTracks`/`QueryDetails`：查询结果无法经 bool 回传，
    ///   组装层拦截后调 `query_tracks()`/`query_details()` 回灌 core。
    ///
    /// `CopyFrame`/`ExportFrame` 写出的文件路径经
    /// `last_screenshot_path()` 回传。
    pub fn apply_effect(&self, effect: &Effect) -> Result<bool, MpvError> {
        match effect {
            Effect::LoadFile { path, .. } => self.load_file(path)?,
            Effect::SetPaused(paused) => self.set_property_flag("pause", *paused)?,
            Effect::SeekBy(seconds) => {
                self.command(&["seek", &seconds.to_string(), "relative"])?;
            }
            Effect::SeekTo(seconds) => {
                self.command(&["seek", &seconds.to_string(), "absolute+exact"])?; // 精确落点，不跳关键帧
            }
            Effect::SetSpeed(speed) => self.set_property_double("speed", *speed)?,
            Effect::SetVolume(volume) => self.set_property_double("volume", *volume)?,
            Effect::SetMuted(muted) => self.set_property_flag("mute", *muted)?,
            Effect::FrameStep { forward } => {
                // mpv 逐帧命令自带暂停；上一帧为 frame-back-step。
                self.command(&[if *forward {
                    "frame-step"
                } else {
                    "frame-back-step"
                }])?;
            }
            Effect::SetLoopPoints { a, b } => {
                // 先校验再动属性，避免半套 AB 点；清除用 "no"。
                if let (Some(a), Some(b)) = (a, b)
                    && !(a.is_finite() && b.is_finite() && a < b)
                {
                    return Err(MpvError {
                        code: -1,
                        message: format!("AB 循环点无效：A={a} B={b}（须 A<B）"),
                    });
                }
                // 先清后设，避免新 A 大于旧 B 时被 mpv 拒绝。
                self.set_property_string("ab-loop-a", "no")?;
                self.set_property_string("ab-loop-b", "no")?;
                if let Some(a) = a {
                    self.set_property_double("ab-loop-a", features::finite(*a, "AB 循环 A 点")?)?;
                }
                if let Some(b) = b {
                    self.set_property_double("ab-loop-b", features::finite(*b, "AB 循环 B 点")?)?;
                }
            }
            Effect::SetSubtitleTrack(id) => {
                // None 或非正 id = 关闭字幕（sid=no）。
                match id {
                    Some(id) if *id > 0 => self.set_property_string("sid", &id.to_string())?,
                    _ => self.set_property_string("sid", "no")?,
                }
            }
            Effect::SetAudioTrack(id) => {
                if *id > 0 {
                    self.set_property_string("aid", &id.to_string())?;
                } else {
                    self.set_property_string("aid", "no")?;
                }
            }
            Effect::AddSubtitle(path) => {
                // sub-add + select：加载外挂字幕并立即选中。
                self.command(&["sub-add", &path.to_string_lossy(), "select"])?;
            }
            Effect::SetSubtitleDelay(seconds) => {
                let seconds = features::finite(*seconds, "字幕延迟")?;
                self.set_property_double("sub-delay", seconds)?;
            }
            Effect::SetAudioDelay(seconds) => {
                let seconds = features::finite(*seconds, "音频延迟")?;
                self.set_property_double("audio-delay", seconds)?;
            }
            Effect::SelectChapter(index) => {
                // 无章节/越界时 mpv 如实报错，不假装跳转成功。
                self.set_property_int64("chapter", *index)?;
            }
            Effect::SetVideoRotate(degrees) => {
                self.set_property_int64("video-rotate", features::normalize_rotate(*degrees))?;
            }
            Effect::SetAspect(aspect) => self.set_aspect(aspect)?,
            Effect::SetCrop(crop) => self.set_crop(crop)?,
            Effect::SetZoom(factor) => {
                let factor = features::finite(*factor, "画面缩放")?;
                if factor <= 0.0 {
                    return Err(MpvError {
                        code: -1,
                        message: format!("画面缩放倍率必须为正数：{factor}"),
                    });
                }
                self.set_property_double("video-zoom", features::zoom_log2(factor))?;
            }
            Effect::PanVideo { x, y } => {
                let x = features::finite(*x, "画面平移 X")?;
                let y = features::finite(*y, "画面平移 Y")?;
                self.set_property_double("video-pan-x", x)?;
                self.set_property_double("video-pan-y", y)?;
            }
            Effect::CopyFrame => {
                self.copy_frame_to_temp()?;
            }
            Effect::ExportFrame { dir, format } => {
                self.export_frame(dir, *format)?;
            }
            Effect::SetPreventSleep(prevent) => {
                // mpv 侧尽力（播放中抑制屏保），真防休眠归平台层。
                let _ = self.set_property_flag("stop-screensaver", *prevent);
                return Ok(false);
            }
            Effect::SetWindowRect(_)
            | Effect::SetFullscreen(_)
            | Effect::SetAlwaysOnTop(_)
            | Effect::SetOpacity(_)
            | Effect::PersistSettings(_)
            | Effect::QueryTracks
            | Effect::QueryDetails => {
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

/// 事件泵客户端句柄：只在事件泵线程 wait_event，Drop 时 mpv_destroy。
pub struct EventPump {
    handle: NonNull<sys::mpv_handle>,
}

// SAFETY: 同 Player，移动所有权安全；不共享裸指针。
unsafe impl Send for EventPump {}

impl EventPump {
    fn observe(&self, name: &str) -> Result<(), MpvError> {
        self.observe_format(name, sys::MPV_FORMAT_DOUBLE)
    }

    fn observe_format(&self, name: &str, format: i32) -> Result<(), MpvError> {
        let name = CString::new(name).expect("属性名不含 NUL");
        // SAFETY: handle 有效；DOUBLE 时 pause/dwidth/chapter 等均可转
        // double（sid/aid 为 no 时 data 为空）；NONE 只收变化通知。
        check(unsafe { sys::mpv_observe_property(self.handle.as_ptr(), 0, name.as_ptr(), format) })
    }

    pub fn wait_event(&self, timeout_seconds: f64) -> PlayerEvent {
        wait_event_on(self.handle.as_ptr(), timeout_seconds)
    }
}

impl Drop for EventPump {
    fn drop(&mut self) {
        // SAFETY: client 句柄由 mpv_create_client 产生，destroy 只释放本 client。
        unsafe { sys::mpv_destroy(self.handle.as_ptr()) }
    }
}

fn wait_event_on(handle: *mut sys::mpv_handle, timeout_seconds: f64) -> PlayerEvent {
    // SAFETY: 返回的事件指针归 mpv 所有，下次 wait 前有效；只读不保存。
    let event = unsafe { sys::mpv_wait_event(handle, timeout_seconds) };
    if event.is_null() {
        return PlayerEvent::Other(0);
    }
    // SAFETY: event 非空且指向 mpv_event。
    let (id, data) = unsafe { ((*event).event_id, (*event).data) };
    match id {
        sys::MPV_EVENT_FILE_LOADED => PlayerEvent::FileLoaded,
        sys::MPV_EVENT_PLAYBACK_RESTART => PlayerEvent::PlaybackRestart,
        sys::MPV_EVENT_END_FILE => {
            let error = if data.is_null() {
                None
            } else {
                // SAFETY: END_FILE 事件 data 指向 mpv_event_end_file。
                let end = unsafe { &*(data as *const sys::mpv_event_end_file) };
                if end.reason == sys::MPV_END_FILE_REASON_ERROR {
                    Some(
                        check(end.error)
                            .err()
                            .map_or_else(|| "播放失败".to_string(), |e| e.message),
                    )
                } else {
                    None
                }
            };
            PlayerEvent::EndFile { error }
        }
        sys::MPV_EVENT_PROPERTY_CHANGE => {
            if data.is_null() {
                return PlayerEvent::Other(id);
            }
            // SAFETY: PROPERTY_CHANGE 事件 data 指向 mpv_event_property；
            // format 为观察时请求的 DOUBLE，data 指向 double 或为空。
            let property = unsafe { &*(data as *const sys::mpv_event_property) };
            let name = if property.name.is_null() {
                String::new()
            } else {
                // SAFETY: name 为 mpv 静态字符串。
                unsafe { CStr::from_ptr(property.name) }
                    .to_string_lossy()
                    .into_owned()
            };
            let value = if property.data.is_null() {
                None
            } else {
                // SAFETY: format DOUBLE 时 data 指向 double。
                Some(unsafe { *(property.data as *const f64) })
            };
            PlayerEvent::PropertyChanged { name, value }
        }
        sys::MPV_EVENT_SHUTDOWN => PlayerEvent::Shutdown,
        other => PlayerEvent::Other(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_pump_delivers_loaded_and_properties() {
        let player = Player::new().expect("libmpv 创建");
        let _render = render::RenderHandle::new_software(&player).expect("软件渲染上下文");
        let pump = player.event_pump().expect("事件泵创建");
        // 生成 1 秒静音 WAV 作为测试媒体（不依赖 lavfi/ffmpeg）。
        let wav = std::env::temp_dir().join("tmpv-event-pump-test.wav");
        let mut bytes = Vec::new();
        let data_len = 8000u32 * 2;
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&8000u32.to_le_bytes());
        bytes.extend_from_slice(&16000u32.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        bytes.resize(bytes.len() + data_len as usize, 0);
        std::fs::write(&wav, bytes).expect("写测试 WAV");
        player.load_file(&wav).expect("loadfile");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut loaded = false;
        let mut saw_property = false;
        while std::time::Instant::now() < deadline && !(loaded && saw_property) {
            match pump.wait_event(1.0) {
                PlayerEvent::FileLoaded => loaded = true,
                PlayerEvent::PropertyChanged { .. } => saw_property = true,
                _ => {}
            }
        }
        assert!(loaded, "应收到 FileLoaded 事件");
        assert!(saw_property, "应收到属性变化事件");
        drop(pump);
        drop(_render);
        player.shutdown(std::time::Duration::from_secs(5));
    }
}
