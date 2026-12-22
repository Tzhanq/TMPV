//! 媒体类型判定。照片与视频共用窗口/播放列表（用户已确认），
//! 界面按类型决定显示哪些控件：静图隐藏进度/倍速/字幕/音轨。

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Video,
    /// 静图：无进度、无倍速。
    StillImage,
    /// 动图：按自身帧率循环，可暂停，无倍速/字幕/音轨。
    AnimatedImage,
    Audio,
    Unknown,
}

impl MediaKind {
    /// 是否显示进度条与倍速等播放控件。
    pub fn shows_playback_controls(self) -> bool {
        matches!(self, MediaKind::Video | MediaKind::Audio)
    }

    pub fn is_image(self) -> bool {
        matches!(self, MediaKind::StillImage | MediaKind::AnimatedImage)
    }
}

/// 按扩展名初判类型；最终以 libmpv 实际解码结果为准，
/// 扩展名只用于列表图标与控件显隐的先行判断。
pub fn kind_from_path(path: &Path) -> MediaKind {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "flv" | "wmv" | "m4v" | "ts" | "m2ts" => {
            MediaKind::Video
        }
        "jpg" | "jpeg" | "png" | "bmp" | "tif" | "tiff" | "heic" | "heif" | "avif" | "jxl" => {
            MediaKind::StillImage
        }
        "gif" | "webp" | "apng" => MediaKind::AnimatedImage,
        "mp3" | "flac" | "wav" | "aac" | "ogg" | "m4a" | "opus" => MediaKind::Audio,
        _ => MediaKind::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_and_controls() {
        assert_eq!(kind_from_path(Path::new("a.MP4")), MediaKind::Video);
        assert_eq!(kind_from_path(Path::new("b.jpg")), MediaKind::StillImage);
        assert_eq!(kind_from_path(Path::new("c.gif")), MediaKind::AnimatedImage);
        assert!(!MediaKind::StillImage.shows_playback_controls());
        assert!(MediaKind::Video.shows_playback_controls());
    }
}
