//! TMPV 纯逻辑核心：不依赖界面框架、操作系统或 libmpv。
//!
//! 所有用户操作统一成 [`Action`]，由 [`AppState::reduce`] 更新唯一状态并
//! 产生 [`Effect`]；界面只读状态、只发动作，播放器与平台层只执行效果。

pub mod geometry;
pub mod i18n;
pub mod media;
pub mod playlist;
pub mod settings;
pub mod shortcuts;
pub mod state;

pub use geometry::{
    BorderlessRecord, FullscreenPanels, Layout, Orientation, PLAYLIST_WIDTH, PROGRESS_GAP,
    PROGRESS_HEIGHT, PROGRESS_LABEL_WIDTH, Rect, Size, TOOLBAR_GAP, TOOLBAR_HEIGHT,
    TOOLBAR_PADDING_X, TOOLBAR_ROW_HEIGHT, TOP_BAR_HEIGHT, ThemeColors, bottom_workspace_height,
    compute_layout, fullscreen_panels_next, min_window_size, playlist_width_for_window,
    progress_fraction, seek_seconds_at, theme_colors, toolbar_item_width, toolbar_rows,
};
pub use i18n::{Strings, strings};
pub use media::MediaKind;
pub use playlist::{Playlist, PlaylistItem};
pub use settings::{
    ACCENT_PRESETS, CornerStyle, ExportFormat, Language, PlayMode, RECENT_LIMIT, SETTINGS_VERSION,
    Settings, ThemeMode,
};
pub use shortcuts::{DEFAULT_BINDINGS, Shortcuts, default_shortcuts_string, normalize_key};
pub use state::{Action, AppState, ChapterInfo, Effect, PlaybackStatus, TrackInfo, WindowMode};
