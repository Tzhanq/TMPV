//! TMPV 纯逻辑核心：不依赖界面框架、操作系统或 libmpv。
//!
//! 所有用户操作统一成 [`Action`]，由 [`AppState::reduce`] 更新唯一状态并
//! 产生 [`Effect`]；界面只读状态、只发动作，播放器与平台层只执行效果。

pub mod geometry;
pub mod media;
pub mod playlist;
pub mod state;

pub use geometry::{
    BorderlessRecord, FullscreenPanels, Orientation, PLAYLIST_WIDTH, Rect, Size, TOOLBAR_HEIGHT,
    TOP_BAR_HEIGHT, fullscreen_panels_next, min_window_size, playlist_width_for_window,
    toolbar_scale_for_window, video_rect_with_playlist,
};
pub use media::MediaKind;
pub use playlist::{Playlist, PlaylistItem};
pub use state::{Action, AppState, Effect, PlaybackStatus, WindowMode};
