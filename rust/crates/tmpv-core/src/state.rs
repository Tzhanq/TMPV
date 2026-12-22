//! 单一事实来源：界面发 [`Action`]，[`AppState::reduce`] 更新状态并
//! 产生 [`Effect`]。倍速、音量、主题、无边框等无论从哪个入口改，
//! 都走同一个动作，不允许各入口各写一份逻辑。

use std::path::PathBuf;

use crate::geometry::{BorderlessRecord, Rect};
use crate::media::MediaKind;
use crate::playlist::Playlist;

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
    ToggleTheme,
    /// libmpv 事件回灌（带加载代次，旧代次事件丢弃）。
    PlayerLoaded {
        generation: u64,
        kind: MediaKind,
    },
    PlayerEnded {
        generation: u64,
    },
    PlayerFailed {
        generation: u64,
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
    SetSpeed(f64),
    SetVolume(f64),
    SetMuted(bool),
    /// 窗口矩形调整（无边框进入/退出、播放列表开关）。
    SetWindowRect(Rect),
    SetFullscreen(bool),
    SetPlaylistVisible(bool),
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
    pub borderless: Option<BorderlessRecord>,
    pub dark_theme: bool,
    /// 加载代次：每次打开新媒体递增，旧文件迟到事件按代次丢弃。
    pub load_generation: u64,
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
            borderless: None,
            dark_theme: true,
            load_generation: 0,
        }
    }
}

impl AppState {
    /// 当前实际倍速：长按中用长按倍速，否则常规倍速。
    pub fn effective_speed(&self) -> f64 {
        if self.long_press_active {
            self.long_press_speed
        } else {
            self.regular_speed
        }
    }

    fn load_current(&mut self, effects: &mut Vec<Effect>) {
        if let Some(item) = self.playlist.current() {
            self.load_generation += 1;
            self.current_kind = item.kind;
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
            Action::SetRegularSpeed(speed) => {
                self.regular_speed = speed;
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
                effects.push(Effect::SetVolume(self.volume));
            }
            Action::ToggleMute => {
                self.muted = !self.muted;
                effects.push(Effect::SetMuted(self.muted));
            }
            Action::TogglePlaylist => {
                self.playlist_open = !self.playlist_open;
                effects.push(Effect::SetPlaylistVisible(self.playlist_open));
            }
            Action::ToggleBorderless { window, video } => {
                if self.window_mode == WindowMode::Borderless {
                    if let Some(record) = self.borderless.take() {
                        let (rect, playlist_open) = record.exit();
                        self.playlist_open = playlist_open;
                        self.window_mode = WindowMode::Normal;
                        effects.push(Effect::SetWindowRect(rect));
                        effects.push(Effect::SetPlaylistVisible(playlist_open));
                    }
                } else if self.window_mode == WindowMode::Normal {
                    let (record, target) =
                        BorderlessRecord::enter(window, video, self.playlist_open);
                    self.borderless = Some(record);
                    self.playlist_open = false;
                    self.window_mode = WindowMode::Borderless;
                    effects.push(Effect::SetPlaylistVisible(false));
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
                effects.push(Effect::SetFullscreen(entering));
            }
            Action::ToggleTheme => {
                self.dark_theme = !self.dark_theme;
            }
            Action::PlayerLoaded { generation, kind } => {
                if generation == self.load_generation {
                    self.current_kind = kind;
                    if self.status == PlaybackStatus::Opening {
                        self.status = PlaybackStatus::Playing;
                    }
                }
            }
            Action::PlayerEnded { generation } => {
                if generation == self.load_generation {
                    self.status = PlaybackStatus::Ended;
                }
            }
            Action::PlayerFailed { generation } => {
                if generation == self.load_generation {
                    self.status = PlaybackStatus::Failed;
                }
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
        assert_eq!(
            state.reduce(Action::SetRegularSpeed(1.5)),
            vec![Effect::SetSpeed(1.5)]
        );
        assert_eq!(state.effective_speed(), 1.5);
        assert_eq!(
            state.reduce(Action::SetVolume(110.0)),
            vec![Effect::SetVolume(110.0)]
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
    fn volume_clamped_0_to_500() {
        let mut state = AppState::default();
        state.reduce(Action::SetVolume(999.0));
        assert_eq!(state.volume, 500.0);
    }
}
