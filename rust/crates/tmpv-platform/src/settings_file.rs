//! 设置文件：路径动态取用户配置目录（不写死），原子写
//! （写临时文件再替换，断电不损坏原设置）。

use std::path::PathBuf;

/// 设置文件路径：Windows %APPDATA%\TMPV\settings.txt；
/// 其他平台 $XDG_CONFIG_HOME/tmpv 或 ~/.config/tmpv。
pub fn settings_path() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA").map(|dir| PathBuf::from(dir).join("TMPV").join("settings.txt"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Some(dir) = std::env::var_os("XDG_CONFIG_HOME") {
            return Some(PathBuf::from(dir).join("tmpv").join("settings.txt"));
        }
        std::env::var_os("HOME").map(|dir| {
            PathBuf::from(dir)
                .join(".config")
                .join("tmpv")
                .join("settings.txt")
        })
    }
}

/// 读取设置文本；文件不存在返回 Ok(None)（首次启动用默认）。
pub fn load() -> Result<Option<String>, String> {
    let Some(path) = settings_path() else {
        return Ok(None);
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("设置读取失败：{err}")),
    }
}

/// 原子写：临时文件写完再替换目标。
pub fn save(text: &str) -> Result<(), String> {
    let path = settings_path().ok_or_else(|| "找不到用户配置目录".to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| format!("设置目录创建失败：{err}"))?;
    }
    let tmp = path.with_extension("txt.tmp");
    std::fs::write(&tmp, text).map_err(|err| format!("设置写入失败：{err}"))?;
    std::fs::rename(&tmp, &path).map_err(|err| format!("设置替换失败：{err}"))
}
