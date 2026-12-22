//! 单一事实来源：界面发 [`Action`]，[`AppState::reduce`] 更新状态并
//! 产生 [`Effect`]。倍速、音量、主题、无边框等无论从哪个入口改，
//! 都走同一个动作，不允许各入口各写一份逻辑。

use std::path::PathBuf;

use crate::geometry::{
    BorderlessRecord, FullscreenPanels, Orientation, Rect, Size, fullscreen_panels_next,
};
use crate::media::MediaKind;
use crate::playlist::Playlist;
use crate::settings::{CornerStyle, Language, Settings, ThemeMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackStatus {
    Idle,
    Opening,
    Playing,
    Paused,
    Ended,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowMode {
    Normal,
    Borderless,
    Fullscreen,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    OpenPaths(Vec<PathBuf>),
    SelectItem(usize),
    NextItem,
    PreviousItem,
    TogglePlayPause,
    SeekBy(f64),
    /// 进度条点击跳转到绝对位置（秒）。
    SeekTo(f64),
    /// 常规倍速（工具栏/面板/设置共用同一入口）。
    SetRegularSpeed(f64),
    /// 长按倍速开始/结束；结束恢复常规倍速，不必然是 1×。
    LongPressSpeedStart,
    LongPressSpeedEnd,
    SetVolume(f64),
    ToggleMute,
    TogglePlaylist,
    /// 中键无边框切换，携带当前窗口与视频区矩形用于记录/恢复。
    ToggleBorderless {
        window: Rect,
        video: Rect,
    },
    ToggleFullscreen,
    /// 系统侧全屏状态变化回灌（Esc 由系统退出等），与状态机对齐。
    FullscreenChanged(bool),
    /// 全屏时鼠标位置（逻辑像素 + 窗口尺寸），边缘显隐由 core 判定。
    FullscreenPointerMoved {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        bottom_panel_height: f32,
    },
    /// 当前媒体尺寸已知（组装层探针回灌），决定横竖屏最小尺寸套。
    MediaSizeKnown(Size),
    ToggleTheme,
    SetThemeMode(ThemeMode),
    SetLanguage(Language),
    SetAccent(u32),
    SetCornerStyle(CornerStyle),
    TogglePin,
    /// libmpv 事件回灌（带加载代次，旧代次事件丢弃）。
    /// 状态只从事件来，不乐观猜测（进度/播完靠猜是旧病根）。
    PlayerLoaded {
        generation: u64,
        kind: MediaKind,
    },
    PlayerEnded {
        generation: u64,
    },
    PlayerFailed {
        generation: u64,
        message: String,
    },
    /// 进度/时长属性变化回灌（秒）。
    PlayerProgress {
        generation: u64,
        position: Option<f64>,
        duration: Option<f64>,
    },
    /// 暂停属性变化回灌，与实际播放状态对齐。
    PlayerPausedChanged {
        generation: u64,
        paused: bool,
    },
    /// 首帧已呈现确认（平台渲染线程 Present 成功后回灌，带代次）。
    /// 遮挡层只由它 + PlayerLoaded 共同撤掉，不由点播放/布局变化决定。
    FirstFramePresented {
        generation: u64,
    },
    /// 效果执行失败回灌（组装层把错误送回状态统一提示，不吞掉）。
    EffectFailed {
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    LoadFile {
        path: PathBuf,
        generation: u64,
    },
    SetPaused(bool),
    SeekBy(f64),
    SeekTo(f64),
    SetSpeed(f64),
    SetVolume(f64),
    SetMuted(bool),
    /// 窗口矩形调整（无边框进入/退出、播放列表开关）。
    SetWindowRect(Rect),
    SetFullscreen(bool),
    SetAlwaysOnTop(bool),
    /// 设置变更后持久化（组装层原子写，失败回灌提示）。
    PersistSettings(Settings),
}

#[derive(Debug, Clone)]
pub struct AppState {
    pub playlist: Playlist,
    pub status: PlaybackStatus,
    pub current_kind: MediaKind,
    pub regular_speed: f64,
    pub long_press_speed: f64,
    pub long_press_active: bool,
    pub volume: f64,
    pub muted: bool,
    pub playlist_open: bool,
    pub window_mode: WindowMode,
    pub fullscreen_panels: FullscreenPanels,
    pub media_size: Option<Size>,
    pub borderless: Option<BorderlessRecord>,
    pub settings: Settings,
    /// 当前播放位置/总时长（秒），事件回灌；未知为 None。
    pub position: Option<f64>,
    pub duration: Option<f64>,
    /// 统一错误提示（播放失败/效果失败），界面显示，不静默。
    pub error_message: Option<String>,
    /// 加载代次：每次打开新媒体递增，旧文件迟到事件按代次丢弃。
    pub load_generation: u64,
    /// 已收到 PlayerLoaded 的代次（0=无）。
    pub loaded_generation: u64,
    /// 已确认首帧呈现的代次（0=无）。
    pub first_frame_generation: u64,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            playlist: Playlist::new(),
            status: PlaybackStatus::Idle,
            current_kind: MediaKind::Unknown,
            regular_speed: 1.0,
            long_press_speed: 3.0,
            long_press_active: false,
            volume: 100.0,
            muted: false,
            playlist_open: true,
            window_mode: WindowMode::Normal,
            fullscreen_panels: FullscreenPanels::default(),
            media_size: None,
            borderless: None,
            settings: Settings::default(),
            position: None,
            duration: None,
            error_message: None,
            load_generation: 0,
            loaded_generation: 0,
            first_frame_generation: 0,
        }
    }
}

impl AppState {
    pub fn dark_theme(&self) -> bool {
        self.settings.theme.is_dark()
    }

    /// 启动时载入设置：一切字段同步到运行状态一份。
    pub fn apply_settings(&mut self, settings: Settings) {
        self.volume = settings.volume;
        self.regular_speed = settings.regular_speed;
        self.long_press_speed = settings.long_press_speed;
        self.playlist_open = settings.playlist_open;
        self.settings = settings;
    }

    fn persist(&self, effects: &mut Vec<Effect>) {
        effects.push(Effect::PersistSettings(self.settings.clone()));
    }

    /// 当前实际倍速：长按中用长按倍速，否则常规倍速。
    pub fn effective_speed(&self) -> f64 {
        if self.long_press_active {
            self.long_press_speed
        } else {
            self.regular_speed
        }
    }

    /// 当前媒体方向；尺寸未知时按横屏（默认最小尺寸套）。
    pub fn orientation(&self) -> Orientation {
        self.media_size
            .map(|size| size.orientation())
            .unwrap_or(Orientation::Landscape)
    }

    /// 遮挡层是否保留：有媒体但当前代次首帧未确认呈现时保留，
    /// 加载几秒期间盖住，首帧输出才撤。视频/图片同一逻辑。
    pub fn cover_visible(&self) -> bool {
        self.playlist.current().is_some()
            && !(self.loaded_generation == self.load_generation
                && self.first_frame_generation == self.load_generation)
    }

    fn load_current(&mut self, effects: &mut Vec<Effect>) {
        if let Some(item) = self.playlist.current() {
            self.load_generation += 1;
            self.current_kind = item.kind;
            self.media_size = None;
            self.position = None;
            self.duration = None;
            self.error_message = None;
            self.status = PlaybackStatus::Opening;
            effects.push(Effect::LoadFile {
                path: item.path.clone(),
                generation: self.load_generation,
            });
        }
    }

    pub fn reduce(&mut self, action: Action) -> Vec<Effect> {
        let mut effects = Vec::new();
        match action {
            Action::OpenPaths(paths) => {
                let mut first = None;
                for path in paths {
                    let index = self.playlist.add(path);
                    first.get_or_insert(index);
                }
                if let Some(index) = first {
                    self.playlist.select(index);
                    self.load_current(&mut effects);
                }
            }
            Action::SelectItem(index) => {
                if self.playlist.select(index).is_some() {
                    self.load_current(&mut effects);
                }
            }
            Action::NextItem => {
                if self.playlist.next_item().is_some() {
                    self.load_current(&mut effects);
                }
            }
            Action::PreviousItem => {
                if self.playlist.previous().is_some() {
                    self.load_current(&mut effects);
                }
            }
            Action::TogglePlayPause => match self.status {
                PlaybackStatus::Playing | PlaybackStatus::Opening => {
                    self.status = PlaybackStatus::Paused;
                    effects.push(Effect::SetPaused(true));
                }
                PlaybackStatus::Paused | PlaybackStatus::Ended => {
                    self.status = PlaybackStatus::Playing;
                    effects.push(Effect::SetPaused(false));
                }
                _ => {}
            },
            Action::SeekBy(seconds) => {
                if self.current_kind.shows_playback_controls() {
                    effects.push(Effect::SeekBy(seconds));
                }
            }
            Action::SeekTo(seconds) => {
                if self.current_kind.shows_playback_controls() {
                    effects.push(Effect::SeekTo(seconds.max(0.0)));
                }
            }
            Action::SetRegularSpeed(speed) => {
                self.regular_speed = speed;
                self.settings.regular_speed = speed;
                self.persist(&mut effects);
                if !self.long_press_active {
                    effects.push(Effect::SetSpeed(speed));
                }
            }
            Action::LongPressSpeedStart => {
                if !self.long_press_active {
                    self.long_press_active = true;
                    effects.push(Effect::SetSpeed(self.long_press_speed));
                }
            }
            Action::LongPressSpeedEnd => {
                if self.long_press_active {
                    self.long_press_active = false;
                    effects.push(Effect::SetSpeed(self.regular_speed));
                }
            }
            Action::SetVolume(volume) => {
                self.volume = volume.clamp(0.0, 500.0);
                self.settings.volume = self.volume;
                self.persist(&mut effects);
                effects.push(Effect::SetVolume(self.volume));
            }
            Action::ToggleMute => {
                self.muted = !self.muted;
                effects.push(Effect::SetMuted(self.muted));
            }
            Action::TogglePlaylist => {
                // 播放列表显隐只由 UI 状态驱动，不发无实际作用的平台效果。
                self.playlist_open = !self.playlist_open;
                self.settings.playlist_open = self.playlist_open;
                self.persist(&mut effects);
            }
            Action::ToggleBorderless { window, video } => {
                if self.window_mode == WindowMode::Borderless {
                    if let Some(record) = self.borderless.take() {
                        let (rect, playlist_open) = record.exit();
                        self.playlist_open = playlist_open;
                        self.window_mode = WindowMode::Normal;
                        effects.push(Effect::SetWindowRect(rect));
                    }
                } else if self.window_mode == WindowMode::Normal {
                    let (record, target) =
                        BorderlessRecord::enter(window, video, self.playlist_open);
                    self.borderless = Some(record);
                    self.playlist_open = false;
                    self.window_mode = WindowMode::Borderless;
                    effects.push(Effect::SetWindowRect(target));
                }
            }
            Action::ToggleFullscreen => {
                let entering = self.window_mode != WindowMode::Fullscreen;
                self.window_mode = if entering {
                    WindowMode::Fullscreen
                } else {
                    WindowMode::Normal
                };
                self.fullscreen_panels = FullscreenPanels::default();
                effects.push(Effect::SetFullscreen(entering));
            }
            Action::FullscreenChanged(fullscreen) => {
                self.window_mode = if fullscreen {
                    WindowMode::Fullscreen
                } else if self.window_mode == WindowMode::Fullscreen {
                    WindowMode::Normal
                } else {
                    self.window_mode
                };
                if !fullscreen {
                    self.fullscreen_panels = FullscreenPanels::default();
                }
            }
            Action::FullscreenPointerMoved {
                x,
                y,
                width,
                height,
                bottom_panel_height,
            } => {
                if self.window_mode == WindowMode::Fullscreen {
                    self.fullscreen_panels = fullscreen_panels_next(
                        self.fullscreen_panels,
                        (x, y),
                        Size::new(width, height),
                        bottom_panel_height,
                    );
                }
            }
            Action::MediaSizeKnown(size) => {
                if size.width > 0.0 && size.height > 0.0 {
                    self.media_size = Some(size);
                }
            }
            Action::ToggleTheme => {
                self.settings.theme = if self.settings.theme.is_dark() {
                    ThemeMode::Light
                } else {
                    ThemeMode::Dark
                };
                self.persist(&mut effects);
            }
            Action::SetThemeMode(mode) => {
                self.settings.theme = mode;
                self.persist(&mut effects);
            }
            Action::SetLanguage(language) => {
                self.settings.language = language;
                self.persist(&mut effects);
            }
            Action::SetAccent(accent) => {
                self.settings.accent = accent;
                self.settings = self.settings.clone().sanitized();
                self.persist(&mut effects);
            }
            Action::SetCornerStyle(corner) => {
                self.settings.corner = corner;
                self.persist(&mut effects);
            }
            Action::TogglePin => {
                self.settings.pinned = !self.settings.pinned;
                effects.push(Effect::SetAlwaysOnTop(self.settings.pinned));
                self.persist(&mut effects);
            }
            Action::PlayerLoaded { generation, kind } => {
                if generation == self.load_generation {
                    self.loaded_generation = generation;
                    // 事件泵不知类型时传 Unknown，不覆盖打开时判定的类型。
                    if kind != MediaKind::Unknown {
                        self.current_kind = kind;
                    }
                    if self.status == PlaybackStatus::Opening {
                        self.status = PlaybackStatus::Playing;
                    }
                }
            }
            Action::PlayerEnded { generation } => {
                if generation == self.load_generation {
                    self.status = PlaybackStatus::Ended;
                    if let Some(duration) = self.duration {
                        self.position = Some(duration);
                    }
                }
            }
            Action::PlayerFailed {
                generation,
                message,
            } => {
                if generation == self.load_generation {
                    self.status = PlaybackStatus::Failed;
                    self.error_message = Some(message);
                }
            }
            Action::PlayerProgress {
                generation,
                position,
                duration,
            } => {
                if generation == self.load_generation {
                    if position.is_some() {
                        self.position = position;
                    }
                    if duration.is_some() {
                        self.duration = duration;
                    }
                }
            }
            Action::PlayerPausedChanged { generation, paused } => {
                if generation == self.load_generation {
                    match (paused, self.status) {
                        (true, PlaybackStatus::Playing | PlaybackStatus::Opening) => {
                            self.status = PlaybackStatus::Paused;
                        }
                        (false, PlaybackStatus::Paused) => {
                            self.status = PlaybackStatus::Playing;
                        }
                        _ => {}
                    }
                }
            }
            Action::FirstFramePresented { generation } => {
                if generation == self.load_generation {
                    self.first_frame_generation = generation;
                }
            }
            Action::EffectFailed { message } => {
                self.error_message = Some(message);
            }
        }
        effects
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_press_restores_regular_not_one() {
        let mut state = AppState::default();
        state.reduce(Action::SetRegularSpeed(1.5));
        assert_eq!(
            state.reduce(Action::LongPressSpeedStart),
            vec![Effect::SetSpeed(3.0)]
        );
        assert_eq!(
            state.reduce(Action::LongPressSpeedEnd),
            vec![Effect::SetSpeed(1.5)]
        );
    }

    #[test]
    fn stale_generation_events_dropped() {
        let mut state = AppState::default();
        state.reduce(Action::OpenPaths(vec![PathBuf::from("/m/a.mp4")]));
        let generation = state.load_generation;
        state.reduce(Action::PlayerFailed {
            generation: generation - 1,
            message: "旧代次".into(),
        });
        assert_eq!(state.status, PlaybackStatus::Opening);
        state.reduce(Action::PlayerLoaded {
            generation,
            kind: MediaKind::Video,
        });
        assert_eq!(state.status, PlaybackStatus::Playing);
    }

    #[test]
    fn still_image_seek_is_noop() {
        let mut state = AppState::default();
        state.reduce(Action::OpenPaths(vec![PathBuf::from("/m/a.jpg")]));
        assert!(state.reduce(Action::SeekBy(5.0)).is_empty());
    }

    #[test]
    fn borderless_round_trip() {
        let mut state = AppState::default();
        let window = Rect::new(0.0, 0.0, 1240.0, 720.0);
        let video = Rect::new(0.0, 40.0, 960.0, 600.0);
        let effects = state.reduce(Action::ToggleBorderless { window, video });
        assert!(effects.contains(&Effect::SetWindowRect(video)));
        assert!(!state.playlist_open);
        let effects = state.reduce(Action::ToggleBorderless {
            window: video,
            video,
        });
        assert!(effects.contains(&Effect::SetWindowRect(window)));
        assert!(state.playlist_open);
        assert_eq!(state.window_mode, WindowMode::Normal);
    }

    #[test]
    fn toolbar_actions_emit_real_effects() {
        let mut state = AppState::default();
        let effects = state.reduce(Action::OpenPaths(vec![
            PathBuf::from("/m/a.mp4"),
            PathBuf::from("/m/b.mp4"),
        ]));
        assert!(matches!(effects[0], Effect::LoadFile { .. }));
        // 加载中点暂停必须真发 SetPaused，不能等事件回灌才有反应。
        assert_eq!(
            state.reduce(Action::TogglePlayPause),
            vec![Effect::SetPaused(true)]
        );
        assert_eq!(
            state.reduce(Action::TogglePlayPause),
            vec![Effect::SetPaused(false)]
        );
        assert_eq!(state.reduce(Action::SeekBy(5.0)), vec![Effect::SeekBy(5.0)]);
        assert_eq!(
            state.reduce(Action::SeekBy(-5.0)),
            vec![Effect::SeekBy(-5.0)]
        );
        let effects = state.reduce(Action::NextItem);
        assert!(matches!(&effects[0], Effect::LoadFile { path, .. } if path.ends_with("b.mp4")));
        let effects = state.reduce(Action::PreviousItem);
        assert!(matches!(&effects[0], Effect::LoadFile { path, .. } if path.ends_with("a.mp4")));
        assert!(
            state
                .reduce(Action::SetRegularSpeed(1.5))
                .contains(&Effect::SetSpeed(1.5))
        );
        assert_eq!(state.effective_speed(), 1.5);
        assert!(
            state
                .reduce(Action::SetVolume(110.0))
                .contains(&Effect::SetVolume(110.0))
        );
        assert_eq!(
            state.reduce(Action::ToggleFullscreen),
            vec![Effect::SetFullscreen(true)]
        );
        assert_eq!(
            state.reduce(Action::ToggleFullscreen),
            vec![Effect::SetFullscreen(false)]
        );
    }

    #[test]
    fn fullscreen_panels_only_in_fullscreen() {
        let mut state = AppState::default();
        state.reduce(Action::FullscreenPointerMoved {
            x: 960.0,
            y: 1079.0,
            width: 1920.0,
            height: 1080.0,
            bottom_panel_height: 76.0,
        });
        assert!(!state.fullscreen_panels.bottom);
        state.reduce(Action::ToggleFullscreen);
        state.reduce(Action::FullscreenPointerMoved {
            x: 960.0,
            y: 1079.0,
            width: 1920.0,
            height: 1080.0,
            bottom_panel_height: 76.0,
        });
        assert!(state.fullscreen_panels.bottom);
        state.reduce(Action::FullscreenChanged(false));
        assert_eq!(state.window_mode, WindowMode::Normal);
        assert!(!state.fullscreen_panels.bottom);
    }

    #[test]
    fn media_size_drives_orientation() {
        let mut state = AppState::default();
        assert_eq!(state.orientation(), Orientation::Landscape);
        state.reduce(Action::MediaSizeKnown(Size::new(720.0, 1280.0)));
        assert_eq!(state.orientation(), Orientation::Portrait);
        state.reduce(Action::OpenPaths(vec![PathBuf::from("/m/a.mp4")]));
        assert_eq!(state.orientation(), Orientation::Landscape);
    }

    #[test]
    fn progress_and_failure_come_from_events() {
        let mut state = AppState::default();
        state.reduce(Action::OpenPaths(vec![PathBuf::from("/m/a.mp4")]));
        let generation = state.load_generation;
        state.reduce(Action::PlayerProgress {
            generation,
            position: Some(12.0),
            duration: Some(60.0),
        });
        assert_eq!(state.position, Some(12.0));
        assert_eq!(state.duration, Some(60.0));
        // 旧代次进度丢弃。
        state.reduce(Action::PlayerProgress {
            generation: generation - 1,
            position: Some(99.0),
            duration: None,
        });
        assert_eq!(state.position, Some(12.0));
        assert_eq!(
            state.reduce(Action::SeekTo(30.0)),
            vec![Effect::SeekTo(30.0)]
        );
        state.reduce(Action::PlayerFailed {
            generation,
            message: "解码失败".into(),
        });
        assert_eq!(state.status, PlaybackStatus::Failed);
        assert_eq!(state.error_message.as_deref(), Some("解码失败"));
    }

    #[test]
    fn cover_until_first_frame_presented() {
        let mut state = AppState::default();
        assert!(!state.cover_visible());
        state.reduce(Action::OpenPaths(vec![PathBuf::from("/m/a.mp4")]));
        let generation = state.load_generation;
        // 点了播放/加载中：遮挡保留。
        assert!(state.cover_visible());
        // 只有 Loaded、首帧未呈现：仍保留。
        state.reduce(Action::PlayerLoaded {
            generation,
            kind: MediaKind::Video,
        });
        assert!(state.cover_visible());
        // 首帧呈现确认：撤遮挡。
        state.reduce(Action::FirstFramePresented { generation });
        assert!(!state.cover_visible());
        // 切换媒体：新代次遮挡回来，旧代次首帧事件不撤。
        state.reduce(Action::OpenPaths(vec![PathBuf::from("/m/b.jpg")]));
        assert!(state.cover_visible());
        state.reduce(Action::FirstFramePresented { generation });
        assert!(state.cover_visible());
    }

    #[test]
    fn toggles_20_times_stay_consistent() {
        // 用户测试标准：每个功能连续 20 次。播放列表/主题/全屏/
        // 播放暂停/倍速/音量连切 20 次，状态每次正确翻转不漂移。
        let mut state = AppState::default();
        state.reduce(Action::OpenPaths(vec![PathBuf::from("/m/a.mp4")]));
        let playlist0 = state.playlist_open;
        let theme0 = state.dark_theme();
        for round in 0..20 {
            state.reduce(Action::TogglePlaylist);
            assert_eq!(state.playlist_open, playlist0 != (round % 2 == 0));
            state.reduce(Action::ToggleTheme);
            assert_eq!(state.dark_theme(), theme0 != (round % 2 == 0));
            state.reduce(Action::ToggleFullscreen);
            state.reduce(Action::TogglePlayPause);
            state.reduce(Action::SeekTo(round as f64));
            state.reduce(Action::SetRegularSpeed(1.5));
            state.reduce(Action::SetVolume(100.0 + round as f64));
        }
        assert_eq!(state.playlist_open, playlist0);
        assert_eq!(state.dark_theme(), theme0);
        assert_eq!(state.window_mode, WindowMode::Normal);
    }

    #[test]
    fn repeated_same_setting_20_times_idempotent() {
        // 全类规则：一切重复操作结果恒定。同一设定连发 20 次，
        // 音量/倍速/跳转目标恒定不累积漂移。
        let mut state = AppState::default();
        state.reduce(Action::OpenPaths(vec![PathBuf::from("/m/a.mp4")]));
        for _ in 0..20 {
            assert!(
                state
                    .reduce(Action::SetVolume(100.0))
                    .contains(&Effect::SetVolume(100.0))
            );
            assert_eq!(state.volume, 100.0);
            state.reduce(Action::SetRegularSpeed(1.5));
            assert_eq!(state.regular_speed, 1.5);
            assert_eq!(
                state.reduce(Action::SeekTo(10.0)),
                vec![Effect::SeekTo(10.0)]
            );
        }
    }

    #[test]
    fn settings_actions_20_times_idempotent_and_persist() {
        // 连测20次+影响面：主题/语言/圆角/置顶连切，播放状态与
        // 列表/音量/倍速不受影响；每次变更都发持久化效果。
        let mut state = AppState::default();
        state.reduce(Action::OpenPaths(vec![PathBuf::from("/m/a.mp4")]));
        for round in 0..20 {
            let effects = state.reduce(Action::ToggleTheme);
            assert!(matches!(effects[0], Effect::PersistSettings(_)));
            assert_eq!(state.dark_theme(), round % 2 == 1);
            state.reduce(Action::SetLanguage(if round % 2 == 0 {
                Language::En
            } else {
                Language::Zh
            }));
            state.reduce(Action::TogglePin);
            assert_eq!(state.settings.pinned, round % 2 == 0);
            // 影响面：播放/列表/音量/倍速恒定。
            assert_eq!(state.status, PlaybackStatus::Opening);
            assert!(state.playlist_open);
            assert_eq!(state.volume, 100.0);
            assert_eq!(state.regular_speed, 1.0);
        }
        assert!(state.dark_theme());
        assert!(!state.settings.pinned);
    }

    #[test]
    fn volume_clamped_0_to_500() {
        let mut state = AppState::default();
        state.reduce(Action::SetVolume(999.0));
        assert_eq!(state.volume, 500.0);
    }
}
