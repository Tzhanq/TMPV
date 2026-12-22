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
