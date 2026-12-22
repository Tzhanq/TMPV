//! 文件对话框：平台差异隔离在此，界面只触发、拿到路径后统一分发
//! `Action::OpenPaths`，不在 UI 里散写对话框参数。

use std::path::PathBuf;

use gpui::{App, PathPromptOptions};

/// 打开系统文件选择对话框（可多选媒体文件）。
/// 返回的 oneshot 通道异步给出结果：选了给路径列表，取消给 `None`。
pub fn prompt_media_files(
    cx: &App,
) -> futures::channel::oneshot::Receiver<gpui::Result<Option<Vec<PathBuf>>>> {
    cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: true,
        prompt: Some("打开媒体文件".into()),
    })
}

/// 打开系统文件夹选择对话框（单选）。
/// 拿到文件夹后由调用方用 `files::scan_folder` 扫描媒体文件，
/// 递归与否由调用方按已确认规格传参，对话框本身不扫文件。
pub fn prompt_folder(
    cx: &App,
) -> futures::channel::oneshot::Receiver<gpui::Result<Option<Vec<PathBuf>>>> {
    cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("打开文件夹".into()),
    })
}

/// 打开外挂字幕文件选择对话框（单选）。
/// 诚实标注：GPUI `PathPromptOptions` 无扩展名过滤字段，
/// 对话框里能选任意文件；是否为字幕由调用方/libmpv 加载结果判定，
/// 加载失败应明确提示，不假装已过滤。
pub fn prompt_subtitle_file(
    cx: &App,
) -> futures::channel::oneshot::Receiver<gpui::Result<Option<Vec<PathBuf>>>> {
    cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("加载外挂字幕".into()),
    })
}
