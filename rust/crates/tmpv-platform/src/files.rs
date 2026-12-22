//! 文件系统平台层：文件夹扫描、桌面目录、导出文件名。
//! 路径全部动态取当前用户环境，不写死任何用户路径；
//! 媒体扩展名判定复用 core 单一数据源（`kind_from_path`），
//! 不在此再维护一份扩展名清单，避免两份清单漂移。

use std::path::{Path, PathBuf};

use tmpv_core::media::{MediaKind, kind_from_path};

/// 路径是否为可加入播放列表的媒体文件（视频/图片/音频）。
/// 只看扩展名，最终能否解码以 libmpv 实际结果为准。
pub fn is_media_path(path: &Path) -> bool {
    kind_from_path(path) != MediaKind::Unknown
}

/// 扫描文件夹中的媒体文件：扩展名过滤、排序、去重。
///
/// - `recursive` 为真时递归子文件夹；为假时只看一层。
/// - 不跟随符号链接目录（防循环）；符号链接指向的媒体文件本身会收录。
/// - 不可读的子目录跳过，不让整次扫描失败；`path` 不是目录时返回空。
/// - 排序按路径小写形式（大小写不敏感）再按原路径，保证结果恒定：
///   同一文件夹连扫多少次，顺序与内容完全一致（幂等）。
pub fn scan_folder(path: &Path, recursive: bool) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    let mut stack: Vec<PathBuf> = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let entry_path = entry.path();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                if recursive {
                    stack.push(entry_path);
                }
            } else if is_media_path(&entry_path) && (file_type.is_file() || entry_path.is_file()) {
                // 符号链接文件：file_type 不是 file，用 is_file 跟随确认目标存在。
                found.push(entry_path);
            }
        }
    }
    found.sort_by(|a, b| {
        a.to_string_lossy()
            .to_lowercase()
            .cmp(&b.to_string_lossy().to_lowercase())
            .then_with(|| a.cmp(b))
    });
    found.dedup();
    found
}

/// 当前用户桌面目录（动态取，不写死）。
///
/// - Windows：`SHGetKnownFolderPath(FOLDERID_Desktop)`，桌面被
///   OneDrive 等重定向时也取真实位置；失败时退回 `%USERPROFILE%\Desktop`。
/// - Linux：`$XDG_DESKTOP_DIR`，或 `~/.config/user-dirs.dirs` 中的
///   `XDG_DESKTOP_DIR`，再退回 `$HOME/Desktop`。
/// - 其他平台：`$HOME/Desktop`。
///
/// 找不到用户主目录时返回 `None`。返回的目录不保证已存在，
/// 调用方导出前应自行创建/确认。
pub fn desktop_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        windows_desktop_dir().or_else(|| {
            std::env::var_os("USERPROFILE").map(|dir| PathBuf::from(dir).join("Desktop"))
        })
    }
    #[cfg(target_os = "linux")]
    {
        linux_desktop_dir()
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        std::env::var_os("HOME").map(|dir| PathBuf::from(dir).join("Desktop"))
    }
}

#[cfg(target_os = "windows")]
fn windows_desktop_dir() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;

    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Desktop, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

    // SAFETY: FOLDERID_Desktop 为系统常量；返回的 PWSTR 由系统分配，
    // 复制成 OsString 后用 CoTaskMemFree 释放，符合 API 约定。
    let pwstr = unsafe { SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None) }.ok()?;
    if pwstr.is_null() {
        return None;
    }
    // SAFETY: pwstr 非空且指向以 \0 结尾的 UTF-16 路径（API 保证）。
    let path = OsString::from_wide(unsafe { pwstr.as_wide() });
    // SAFETY: pwstr 由 SHGetKnownFolderPath 分配，只能释放一次，此处释放。
    unsafe { CoTaskMemFree(Some(pwstr.as_ptr() as *const core::ffi::c_void)) };
    if path.is_empty() {
        None
    } else {
        Some(PathBuf::from(path))
    }
}

#[cfg(target_os = "linux")]
fn linux_desktop_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if let Some(dir) = std::env::var_os("XDG_DESKTOP_DIR") {
        let dir = expand_home(&PathBuf::from(dir), home.as_deref());
        if !dir.as_os_str().is_empty() {
            return Some(dir);
        }
    }
    if let Some(home) = &home {
        let config_home = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"));
        if let Ok(text) = std::fs::read_to_string(config_home.join("user-dirs.dirs")) {
            for line in text.lines() {
                let line = line.trim();
                if line.starts_with('#') {
                    continue;
                }
                if let Some(value) = line.strip_prefix("XDG_DESKTOP_DIR=") {
                    let value = value.trim().trim_matches('"');
                    if !value.is_empty() {
                        return Some(expand_home(Path::new(value), Some(home)));
                    }
                }
            }
        }
        return Some(home.join("Desktop"));
    }
    None
}

#[cfg(target_os = "linux")]
fn expand_home(path: &Path, home: Option<&Path>) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix("$HOME")
        && let Some(home) = home
    {
        let rest = rest.strip_prefix('/').unwrap_or(rest);
        return if rest.is_empty() {
            home.to_path_buf()
        } else {
            home.join(rest)
        };
    }
    path.to_path_buf()
}

/// 在 `dir` 中生成不覆盖已有文件的导出路径：
/// `stem.ext` 已存在则依次 `stem_1.ext`、`stem_2.ext`……
///
/// - `ext` 可带或不带前导点；为空时不加扩展名。
/// - `stem` 中的路径分隔符与 Windows 非法字符替换为 `_`，
///   保证结果始终落在 `dir` 内，不会逃逸到其他目录。
/// - 只查存在性、不创建文件：调用方随后创建时若被他人抢先，
///   仍可能撞名，调用方应以独占创建（create_new）兜底。
pub fn unique_export_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let stem = sanitize_stem(stem);
    let ext: String = ext
        .trim()
        .trim_start_matches('.')
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    let candidate = |name: String| {
        if ext.is_empty() {
            dir.join(name)
        } else {
            dir.join(format!("{name}.{ext}"))
        }
    };
    let first = candidate(stem.clone());
    if first.symlink_metadata().is_err() {
        return first;
    }
    for n in 1.. {
        let path = candidate(format!("{stem}_{n}"));
        if path.symlink_metadata().is_err() {
            return path;
        }
    }
    unreachable!("计数器无上限，必然找到空位")
}

fn sanitize_stem(stem: &str) -> String {
    let cleaned: String = stem
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    // Windows 文件名不能以点或空格结尾。
    let cleaned = cleaned.trim_end_matches(['.', ' ']).to_string();
    if cleaned.is_empty() {
        "export".to_string()
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "tmpv-platform-files-{}-{tag}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn touch(path: &Path) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, b"x").unwrap();
    }

    #[test]
    fn media_path判定() {
        assert!(is_media_path(Path::new("a.MP4")));
        assert!(is_media_path(Path::new("b.mkv")));
        assert!(is_media_path(Path::new("c.jpg")));
        assert!(is_media_path(Path::new("d.flac")));
        assert!(!is_media_path(Path::new("e.txt")));
        assert!(!is_media_path(Path::new("noext")));
        assert!(!is_media_path(Path::new("f.mp4.bak")));
    }

    #[test]
    fn scan过滤排序递归与连扫20次幂等() {
        let dir = temp_dir("scan");
        touch(&dir.join("b.mp4"));
        touch(&dir.join("A.mkv"));
        touch(&dir.join("c.txt"));
        touch(&dir.join("d.png"));
        touch(&dir.join("sub/e.mp4"));
        touch(&dir.join("sub/f.srt"));
        touch(&dir.join("sub/deep/g.webm"));

        let flat = scan_folder(&dir, false);
        assert_eq!(
            flat,
            vec![dir.join("A.mkv"), dir.join("b.mp4"), dir.join("d.png")]
        );
        let deep = scan_folder(&dir, true);
        assert_eq!(
            deep,
            vec![
                dir.join("A.mkv"),
                dir.join("b.mp4"),
                dir.join("d.png"),
                dir.join("sub/deep/g.webm"),
                dir.join("sub/e.mp4"),
            ]
        );
        // 连扫 20 次：结果恒定，不重复、不乱序（影响面为零）。
        for _ in 0..20 {
            assert_eq!(scan_folder(&dir, true), deep);
            assert_eq!(scan_folder(&dir, false), flat);
        }
        // 不是目录 / 不存在：空，不 panic。
        assert!(scan_folder(&dir.join("b.mp4"), true).is_empty());
        assert!(scan_folder(&dir.join("不存在"), true).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unique不覆盖且连取20次() {
        let dir = temp_dir("unique");
        // 连取 20 次并实际创建：每次都拿到新路径，旧文件内容不被覆盖。
        let mut taken = Vec::new();
        for i in 0..20 {
            let path = unique_export_path(&dir, "视频_00-01", "png");
            assert!(!path.exists(), "第 {i} 次拿到已存在路径 {path:?}");
            std::fs::write(&path, format!("{i}")).unwrap();
            taken.push(path);
        }
        assert_eq!(taken[0], dir.join("视频_00-01.png"));
        assert_eq!(taken[1], dir.join("视频_00-01_1.png"));
        assert_eq!(taken[19], dir.join("视频_00-01_19.png"));
        for (i, path) in taken.iter().enumerate() {
            assert_eq!(std::fs::read_to_string(path).unwrap(), format!("{i}"));
        }
        // ext 带点、无 ext、stem 含分隔符不逃逸目录。
        assert_eq!(unique_export_path(&dir, "x", ".jpg"), dir.join("x.jpg"));
        assert_eq!(unique_export_path(&dir, "x", ""), dir.join("x"));
        let escaped = unique_export_path(&dir, "../evil", "png");
        assert_eq!(escaped.parent(), Some(dir.as_path()));
        assert_eq!(unique_export_path(&dir, "", "png"), dir.join("export.png"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn desktop_dir动态取不写死() {
        // 有 HOME/USERPROFILE 的环境应能取到以 Desktop 结尾或
        // user-dirs 配置的路径；取不到时为 None，不 panic、不编造。
        if let Some(dir) = desktop_dir() {
            assert!(dir.is_absolute(), "桌面目录应为绝对路径：{dir:?}");
        }
    }
}
