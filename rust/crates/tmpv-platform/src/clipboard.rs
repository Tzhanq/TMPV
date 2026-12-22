//! 剪贴板图片：把图片文件复制到系统剪贴板，可直接粘贴。
//! 做不到时诚实返回 `Err` 说明原因，绝不假装成功。

use std::path::Path;

/// 把图片文件复制到系统剪贴板。
///
/// - Linux：探测 `wl-copy`（Wayland）/ `xclip`（X11），按会话类型
///   优先对应工具，缺失时退到另一个；两个都没有则 `Err`。
///   工具进程会留在后台持有剪贴板选区（系统机制），本函数只确认
///   它没有立即报错退出，不阻塞等待选区被替换。
/// - Windows：**未实现，诚实 `Err`**。原生做法是解码 PNG/JPG 后以
///   CF_DIB/CF_DIBV5 写入剪贴板，当前无图片解码依赖；不用
///   PowerShell 脚本冒充原生实现（慢且不可靠）。补法二选一待确认：
///   引入解码依赖，或用系统 WIC（Windows Imaging Component）解码。
/// - 其他平台：未实现，`Err`。
pub fn copy_image_file_to_clipboard(path: &Path) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!("剪贴板图片文件不存在：{}", path.display()));
    }
    let mime = image_mime(path)
        .ok_or_else(|| format!("不支持的图片格式，无法复制到剪贴板：{}", path.display()))?;

    #[cfg(target_os = "linux")]
    {
        linux_copy(path, mime)
    }
    #[cfg(target_os = "windows")]
    {
        let _ = mime;
        Err(
            "Windows 剪贴板图片未实现：原生 CF_DIB 需先解码图片，当前无解码依赖，\
             不用 PowerShell 冒充；待确认引入解码依赖或改用系统 WIC 解码"
                .to_string(),
        )
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = mime;
        Err("当前平台剪贴板图片未实现".to_string())
    }
}

/// 图片扩展名 → MIME；非图片返回 `None`。
fn image_mime(path: &Path) -> Option<&'static str> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "bmp" => Some("image/bmp"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn linux_copy(path: &Path, mime: &str) -> Result<(), String> {
    // 按会话类型决定探测顺序：Wayland 优先 wl-copy，X11 优先 xclip。
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let tools: [&str; 2] = if wayland {
        ["wl-copy", "xclip"]
    } else {
        ["xclip", "wl-copy"]
    };
    let mut errors: Vec<String> = Vec::new();
    for tool in tools {
        match run_clipboard_tool(tool, path, mime) {
            Ok(()) => return Ok(()),
            Err(err) => errors.push(err),
        }
    }
    Err(format!(
        "剪贴板图片复制失败（{}）；请安装 wl-clipboard 或 xclip",
        errors.join("；")
    ))
}

#[cfg(target_os = "linux")]
fn run_clipboard_tool(tool: &str, path: &Path, mime: &str) -> Result<(), String> {
    use std::process::{Command, Stdio};

    let mut command = Command::new(tool);
    command.stdout(Stdio::null()).stderr(Stdio::null());
    match tool {
        "wl-copy" => {
            let file =
                std::fs::File::open(path).map_err(|err| format!("wl-copy 打开图片失败：{err}"))?;
            command.args(["--type", mime]).stdin(Stdio::from(file));
        }
        _ => {
            // xclip
            command
                .args(["-selection", "clipboard", "-t", mime, "-i"])
                .arg(path)
                .stdin(Stdio::null());
        }
    }
    let mut child = command.spawn().map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            format!("未找到 {tool}")
        } else {
            format!("{tool} 启动失败：{err}")
        }
    })?;
    // 工具正常时会留在后台持有选区；立即退出且非零码才是真失败。
    // 短暂轮询确认没有立即报错，避免把失败报成成功。
    for _ in 0..30 {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => {
                return Err(format!("{tool} 退出码 {}", status.code().unwrap_or(-1)));
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(10)),
            Err(err) => return Err(format!("{tool} 状态检查失败：{err}")),
        }
    }
    // 仍在运行 = 已持有选区；交给后台线程回收，避免僵尸进程。
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mime判定() {
        assert_eq!(image_mime(Path::new("a.PNG")), Some("image/png"));
        assert_eq!(image_mime(Path::new("b.jpg")), Some("image/jpeg"));
        assert_eq!(image_mime(Path::new("c.txt")), None);
        assert_eq!(image_mime(Path::new("d")), None);
    }

    #[test]
    fn 不存在与非图片诚实报错() {
        let missing = copy_image_file_to_clipboard(Path::new("/不存在的目录/x.png"));
        assert!(missing.is_err());

        let dir =
            std::env::temp_dir().join(format!("tmpv-platform-clipboard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let txt = dir.join("a.txt");
        std::fs::write(&txt, b"x").unwrap();
        assert!(copy_image_file_to_clipboard(&txt).is_err());

        // 真图片：有工具且有会话时应成功；无工具/无会话时必须诚实 Err，
        // 两种结果都接受，但 Err 必须带说明，不许假成功也不许空错误。
        let png = dir.join("a.png");
        std::fs::write(&png, b"\x89PNG").unwrap();
        if let Err(err) = copy_image_file_to_clipboard(&png) {
            assert!(!err.is_empty(), "Err 必须说明原因");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
