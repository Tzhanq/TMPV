//! 系统集成：防休眠、默认应用设置页、窗口整体透明度、拖动窗口。
//! OS 差异只隔离在此；做不到的平台诚实 `Err`，不留假接口吞效果。
//! 每个函数只改自己的目标属性，不动位置/大小/比例/焦点（影响面为零）。

/// 播放中防休眠开关：`true` 阻止系统休眠与熄屏，`false` 释放。
/// 幂等：重复开/重复关结果恒定。
///
/// - Windows：`SetThreadExecutionState`。注意它按线程生效，
///   开与关必须在同一线程调用（调用方固定用 UI 线程）。
/// - Linux：持有 `systemd-inhibit` 子进程（`--what=idle:sleep`），
///   关时终止子进程；子进程以 `tail --pid=<本进程>` 为被抑制命令，
///   本进程退出时自动释放，不留孤儿锁。工具缺失或 logind 不可用
///   （子进程立即退出）时诚实 `Err`，不假装已防休眠。
/// - 其他平台：未实现，`Err`。
pub fn set_prevent_sleep(prevent: bool) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::System::Power::{
            ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
        };
        let flags = if prevent {
            ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
        } else {
            ES_CONTINUOUS
        };
        // SAFETY: 无指针参数；返回 0 表示调用失败。
        let previous = unsafe { SetThreadExecutionState(flags) };
        if previous.0 == 0 {
            Err("防休眠设置失败：SetThreadExecutionState 返回 0".to_string())
        } else {
            Ok(())
        }
    }
    #[cfg(target_os = "linux")]
    {
        linux_set_prevent_sleep(prevent)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = prevent;
        Err("当前平台防休眠未实现".to_string())
    }
}

#[cfg(target_os = "linux")]
fn linux_set_prevent_sleep(prevent: bool) -> Result<(), String> {
    use std::process::{Child, Command, Stdio};
    use std::sync::Mutex;

    static INHIBITOR: Mutex<Option<Child>> = Mutex::new(None);

    let mut guard = INHIBITOR
        .lock()
        .map_err(|_| "防休眠状态锁损坏".to_string())?;
    if !prevent {
        if let Some(mut child) = guard.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        return Ok(());
    }
    // 已持有且子进程还活着：幂等直接成功；已退出则清掉重新申请。
    if let Some(child) = guard.as_mut() {
        match child.try_wait() {
            Ok(None) => return Ok(()),
            _ => *guard = None,
        }
    }
    let mut child = Command::new("systemd-inhibit")
        .args([
            "--what=idle:sleep",
            "--who=TMPV",
            "--why=正在播放媒体",
            "--mode=block",
            "tail",
            &format!("--pid={}", std::process::id()),
            "-f",
            "/dev/null",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                "防休眠未实现：未找到 systemd-inhibit".to_string()
            } else {
                format!("systemd-inhibit 启动失败：{err}")
            }
        })?;
    // logind 不可用时子进程会立即退出；短暂轮询确认真持有再报成功。
    for _ in 0..20 {
        match child.try_wait() {
            Ok(Some(status)) => {
                return Err(format!(
                    "防休眠申请失败：systemd-inhibit 退出码 {}（logind 可能不可用）",
                    status.code().unwrap_or(-1)
                ));
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(10)),
            Err(err) => return Err(format!("systemd-inhibit 状态检查失败：{err}")),
        }
    }
    *guard = Some(child);
    Ok(())
}

/// 打开系统「默认应用」设置页，由用户最后确认文件关联。
/// 程序不能替用户定默认应用，这是系统诚实边界。
///
/// - Windows：打开 `ms-settings:defaultapps`。
/// - 其他平台：未实现，`Err`（Linux 无统一默认应用设置页）。
pub fn open_default_apps_settings() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        use windows::core::PCWSTR;

        let operation: Vec<u16> = "open\0".encode_utf16().collect();
        let target: Vec<u16> = "ms-settings:defaultapps\0".encode_utf16().collect();
        // SAFETY: 两个宽字符串在调用期间存活且以 \0 结尾；
        // ShellExecuteW 返回值 >32 为成功，否则为错误码。
        let result = unsafe {
            ShellExecuteW(
                None,
                PCWSTR(operation.as_ptr()),
                PCWSTR(target.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        let code = result.0 as isize;
        if code > 32 {
            Ok(())
        } else {
            Err(format!("打开默认应用设置页失败：ShellExecuteW 返回 {code}"))
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("当前平台无统一默认应用设置页，未实现".to_string())
    }
}

/// 设置窗口整体透明度（百分比，0–100，超出范围钳制到边界）。
///
/// - Windows：分层窗口 alpha（`WS_EX_LAYERED` +
///   `SetLayeredWindowAttributes`）。100% 走快路径：移除分层样式
///   恢复完全不透明（本来就不透明时直接成功，幂等），避免
///   <100% 时某些显卡视频层黑屏的风险在 100% 时残留。
///   **诚实标注**：分层 alpha 作用于整个窗口，文字图标会随之
///   一起变淡；规格「文字图标不透明度不变」靠此 API 做不到，
///   需逐像素 alpha 渲染路线，未验证前能力自述标 Unverified。
/// - 其他平台：未实现，`Err`。
///
/// 只改透明度，不动位置/大小/比例/焦点。
pub fn set_window_opacity(hwnd: isize, percent: f64) -> Result<(), String> {
    let percent = validate_percent(percent)?;
    #[cfg(target_os = "windows")]
    {
        windows_set_window_opacity(hwnd, percent)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (hwnd, percent);
        Err("当前平台窗口整体透明度未实现".to_string())
    }
}

#[cfg(target_os = "windows")]
fn windows_set_window_opacity(hwnd: isize, percent: f64) -> Result<(), String> {
    use std::ffi::c_void;

    use windows::Win32::Foundation::{COLORREF, GetLastError, HWND, SetLastError, WIN32_ERROR};
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongPtrW, LWA_ALPHA, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
        SWP_NOSIZE, SWP_NOZORDER, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos,
        WS_EX_LAYERED,
    };

    if hwnd == 0 {
        return Err("窗口透明度设置失败：hwnd 为 0".to_string());
    }
    let hwnd = HWND(hwnd as *mut c_void);
    let layered_bit = WS_EX_LAYERED.0 as isize;
    // SAFETY: hwnd 为 GPUI 窗口句柄；Get/SetWindowLongPtrW 只改
    // 扩展样式中的分层位，其余样式原样保留。
    unsafe {
        SetLastError(WIN32_ERROR(0));
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        if style == 0 && GetLastError().0 != 0 {
            return Err(format!(
                "窗口透明度设置失败：GetWindowLongPtrW 错误 {}",
                GetLastError().0
            ));
        }
        let is_layered = style & layered_bit != 0;
        if percent >= 100.0 {
            if !is_layered {
                return Ok(()); // 100% 快路径：本来就不透明，什么都不动。
            }
            SetLastError(WIN32_ERROR(0));
            let previous = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style & !layered_bit);
            if previous == 0 && GetLastError().0 != 0 {
                return Err(format!(
                    "恢复不透明失败：SetWindowLongPtrW 错误 {}",
                    GetLastError().0
                ));
            }
            // 样式变更后刷新边框/重绘；NOMOVE/NOSIZE/NOZORDER/NOACTIVATE
            // 保证位置、大小、层级、焦点都不变。
            SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            )
            .map_err(|e| format!("恢复不透明刷新失败：{e}"))?;
            return Ok(());
        }
        if !is_layered {
            SetLastError(WIN32_ERROR(0));
            let previous = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | layered_bit);
            if previous == 0 && GetLastError().0 != 0 {
                return Err(format!(
                    "启用分层窗口失败：SetWindowLongPtrW 错误 {}",
                    GetLastError().0
                ));
            }
        }
        let alpha = (percent / 100.0 * 255.0).round() as u8;
        SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA)
            .map_err(|e| format!("窗口透明度设置失败：{e}"))
    }
}

/// 拖动整个窗口（无边框内左拖等场景）：把拖动交给系统标题栏拖动逻辑，
/// 系统负责吸附/多屏/缩放光标，应用不自己算位置。
///
/// - Windows：`ReleaseCapture` + `WM_NCLBUTTONDOWN(HTCAPTION)`。
///   本函数阻塞到用户松开鼠标（系统模态移动循环），调用方应在
///   拖动阈值判定后调用一次；拖后松开不触发点击由调用方状态机保证。
/// - 其他平台：未实现，`Err`。
pub fn drag_window(hwnd: isize) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::ffi::c_void;

        use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
        use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
        use windows::Win32::UI::WindowsAndMessaging::{
            GetCursorPos, HTCAPTION, SendMessageW, WM_NCLBUTTONDOWN,
        };

        if hwnd == 0 {
            return Err("拖动窗口失败：hwnd 为 0".to_string());
        }
        let hwnd = HWND(hwnd as *mut c_void);
        // SAFETY: hwnd 为 GPUI 窗口句柄。ReleaseCapture 无捕获时失败
        // 属正常，不作为错误；SendMessageW 触发系统标题栏拖动，
        // 阻塞到松开鼠标为止，期间窗口位置由系统维护。
        // lParam 传真实光标坐标，避免系统按 (0,0) 起拖造成跳位。
        unsafe {
            let mut cursor = POINT::default();
            let lparam = if GetCursorPos(&mut cursor).is_ok() {
                LPARAM(((cursor.y as isize) << 16) | (cursor.x as isize & 0xffff))
            } else {
                LPARAM(0)
            };
            let _ = ReleaseCapture();
            let _ = SendMessageW(
                hwnd,
                WM_NCLBUTTONDOWN,
                Some(WPARAM(HTCAPTION as usize)),
                Some(lparam),
            );
        }
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = hwnd;
        Err("当前平台拖动窗口未实现".to_string())
    }
}

/// 百分比校验与钳制：NaN/无穷是调用方 bug，诚实报错；
/// 有限值超出 0–100 钳制（滑杆浮点舍入不应导致失败）。
fn validate_percent(percent: f64) -> Result<f64, String> {
    if !percent.is_finite() {
        return Err(format!("透明度百分比无效：{percent}"));
    }
    Ok(percent.clamp(0.0, 100.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent校验钳制() {
        assert_eq!(validate_percent(50.0).unwrap(), 50.0);
        assert_eq!(validate_percent(100.0).unwrap(), 100.0);
        assert_eq!(validate_percent(100.0001).unwrap(), 100.0);
        assert_eq!(validate_percent(-5.0).unwrap(), 0.0);
        assert!(validate_percent(f64::NAN).is_err());
        assert!(validate_percent(f64::INFINITY).is_err());
        // 连测 20 次恒定。
        for _ in 0..20 {
            assert_eq!(validate_percent(80.0).unwrap(), 80.0);
        }
    }

    #[test]
    fn 非windows诚实报错() {
        #[cfg(not(target_os = "windows"))]
        {
            assert!(open_default_apps_settings().is_err());
            assert!(set_window_opacity(1, 80.0).is_err());
            assert!(drag_window(1).is_err());
            // 无效百分比在任何平台都先报错。
            assert!(set_window_opacity(1, f64::NAN).is_err());
        }
        #[cfg(target_os = "windows")]
        {
            assert!(set_window_opacity(0, 80.0).is_err());
            assert!(drag_window(0).is_err());
        }
    }

    #[test]
    fn 防休眠开关幂等() {
        // 关：无持有时也成功（幂等），连关 20 次恒定。
        #[cfg(any(target_os = "windows", target_os = "linux"))]
        {
            for _ in 0..20 {
                assert!(set_prevent_sleep(false).is_ok());
            }
            // 开：Windows 应成功；Linux 取决于 logind 是否可用，
            // 成功或诚实 Err 都接受，但成功后必须能关掉。
            match set_prevent_sleep(true) {
                Ok(()) => {
                    // 连开 20 次幂等恒定。
                    for _ in 0..20 {
                        assert!(set_prevent_sleep(true).is_ok());
                    }
                    assert!(set_prevent_sleep(false).is_ok());
                }
                Err(err) => assert!(!err.is_empty(), "Err 必须说明原因"),
            }
        }
        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        {
            assert!(set_prevent_sleep(true).is_err());
        }
    }
}
