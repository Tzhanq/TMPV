//! 单一事实来源：界面发 [`Action`]，[`AppState::reduce`] 更新状态并
//! 产生 [`Effect`]。倍速、音量、主题、无边框等无论从哪个入口改，
//! 都走同一个动作，不允许各入口各写一份逻辑。

use std::path::PathBuf;

use crate::geometry::{
    BorderlessRecord, FullscreenPanels, Orientation, Rect, Size, fullscreen_panels_next,
};
use crate::media::MediaKind;
use crate::playlist::Playlist;
use crate::settings::{CornerStyle, ExportFormat, Language, PlayMode, Settings, ThemeMode};

/// 字幕/音轨信息（播放器事件回灌，界面只读渲染列表）。
#[derive(Debug, Clone, PartialEq)]
pub struct TrackInfo {
    pub id: i64,
    pub title: String,
    pub language: String,
    pub selected: bool,
}

/// 章节信息（文件含章节才有，不含不假装）。
#[derive(Debug, Clone, PartialEq)]
pub struct ChapterInfo {
    pub index: i64,
    pub title: String,
    pub time: f64,
}

/// 倍速钳制一份规则：常规/长按共用，非有限回 1×。
fn clamp_speed(speed: f64) -> f64 {
    if speed.is_finite() {
        speed.clamp(0.1, 8.0)
    } else {
        1.0
    }
}

/// 延迟钳制一份规则：字幕/音频共用（±60 秒），非有限回 0。
fn clamp_delay(delay: f64) -> f64 {
    if delay.is_finite() {
        delay.clamp(-60.0, 60.0)
    } else {
        0.0
    }
}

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
    // ---- 完整版（批次2-6）----
    /// 只加入播放列表不播放（添加文件/打开文件夹的「添加」语义）。
    AddPaths(Vec<PathBuf>),
    RemoveItem(usize),
    ClearPlaylist,
    CyclePlayMode,
    SetPlayMode(PlayMode),
    /// 逐帧（自动暂停后步进一帧）。
    FrameStep {
        forward: bool,
    },
    /// AB 循环三段式：设 A → 设 B 循环 → 清除。
    CycleAB,
    /// 长按倍速值本身（设置/倍速子页共用入口，与开始/结束分开）。
    SetLongPressSpeed(f64),
    /// 音量步进（↑/↓/滚轮共用，钳制 0–500）。
    VolumeStep(f64),
    /// 总时长/剩余时间显示切换。
    ToggleRemaining,
    /// 选字幕轨，None = 关闭字幕。
    SetSubtitleTrack(Option<i64>),
    SetAudioTrack(i64),
    /// 加载外挂字幕文件。
    AddSubtitle(PathBuf),
    SetSubtitleDelay(f64),
    SetAudioDelay(f64),
    SelectChapter(i64),
    /// 旋转：90 顺时针 / -90 逆时针 / 180 / 0 恢复（累积后归一）。
    RotateVideo(i32),
    /// 画面比例（空字符串 = 自动）。
    SetAspect(String),
    /// 画面裁切（空字符串 = 不裁切）。
    SetCrop(String),
    SetZoom(f64),
    ResetZoom,
    /// 放大后拖动画面（增量，core 累积为绝对偏移发给播放器）。
    PanVideo {
        x: f64,
        y: f64,
    },
    /// Tab 媒体信息叠加开关。
    ToggleInfoOverlay,
    CopyFrame,
    ExportFrame,
    /// 设置页保存：整份设置一次同步（音量/倍速/播放模式等处处一致）。
    UpdateSettings(Box<Settings>),
    /// 轨道/章节回灌（带代次，旧代次丢弃）。
    PlayerTracks {
        generation: u64,
        subtitles: Vec<TrackInfo>,
        audios: Vec<TrackInfo>,
        chapters: Vec<ChapterInfo>,
    },
    /// 媒体详情回灌（键值对，带代次）。
    PlayerDetails {
        generation: u64,
        details: Vec<(String, String)>,
    },
    /// 显示 OSD 提示（空字符串清除）。
    ShowOsd(String),
}

// PersistSettings 携带整份 Settings（低频），保持既有接口不装箱。
#[allow(clippy::large_enum_variant)]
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
    // ---- 完整版（批次2-6）----
    FrameStep {
        forward: bool,
    },
    SetLoopPoints {
        a: Option<f64>,
        b: Option<f64>,
    },
    SetSubtitleTrack(Option<i64>),
    SetAudioTrack(i64),
    AddSubtitle(PathBuf),
    SetSubtitleDelay(f64),
    SetAudioDelay(f64),
    SelectChapter(i64),
    /// 绝对旋转角（0/90/180/270），播放器直接设定，重复发幂等。
    SetVideoRotate(i32),
    SetAspect(String),
    SetCrop(String),
    SetZoom(f64),
    /// 绝对画面偏移（core 已累积），重复发幂等不漂移。
    PanVideo {
        x: f64,
        y: f64,
    },
    CopyFrame,
    ExportFrame {
        dir: String,
        format: ExportFormat,
    },
    SetOpacity(f64),
    SetPreventSleep(bool),
    /// 请求播放器回灌轨道/章节（PlayerTracks）。
    QueryTracks,
    /// 请求播放器回灌媒体详情（PlayerDetails）。
    QueryDetails,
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
    // ---- 完整版（批次2-6）----
    /// 播放模式（与 settings.play_mode 同步，一份数据源两处读）。
    pub play_mode: PlayMode,
    /// AB 循环点（秒）。
    pub ab_a: Option<f64>,
    pub ab_b: Option<f64>,
    /// 进度右侧显示剩余时间（false = 总时长）。
    pub remaining: bool,
    pub subtitle_tracks: Vec<TrackInfo>,
    pub audio_tracks: Vec<TrackInfo>,
    pub chapters: Vec<ChapterInfo>,
    /// 媒体详情键值对（文件/视频输入/输出/音频字幕，播放器回灌）。
    pub details: Vec<(String, String)>,
    /// Tab 媒体信息叠加是否显示。
    pub info_overlay: bool,
    /// 当前 OSD 提示文本（界面定时清除或发 ShowOsd("")）。
    pub osd: Option<String>,
    /// 画面缩放倍率（1 = 100% 居中，新媒体重置）。
    pub zoom: f64,
    /// 画面旋转角（0/90/180/270，新媒体重置）。
    pub rotation: i32,
    pub subtitle_delay: f64,
    pub audio_delay: f64,
    /// 放大后画面偏移（绝对值，ResetZoom/新媒体归零）。
    pub pan_x: f64,
    pub pan_y: f64,
    /// 当前画面比例/裁切（空 = 自动/不裁切，新媒体重置）。
    pub aspect: String,
    pub crop: String,
    pub selected_subtitle: Option<i64>,
    pub selected_audio: Option<i64>,
    pub current_chapter: Option<i64>,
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
            play_mode: PlayMode::Sequential,
            ab_a: None,
            ab_b: None,
            remaining: false,
            subtitle_tracks: Vec::new(),
            audio_tracks: Vec::new(),
            chapters: Vec::new(),
            details: Vec::new(),
            info_overlay: false,
            osd: None,
            zoom: 1.0,
            rotation: 0,
            subtitle_delay: 0.0,
            audio_delay: 0.0,
            pan_x: 0.0,
            pan_y: 0.0,
            aspect: String::new(),
            crop: String::new(),
            selected_subtitle: None,
            selected_audio: None,
            current_chapter: None,
        }
    }
}

impl AppState {
    pub fn dark_theme(&self) -> bool {
        self.settings.theme.is_dark()
    }

    /// 启动时载入设置：一切字段同步到运行状态一份。
    pub fn apply_settings(&mut self, settings: Settings) {
        let settings = settings.sanitized();
        self.volume = settings.volume;
        self.regular_speed = settings.regular_speed;
        self.long_press_speed = settings.long_press_speed;
        self.playlist_open = settings.playlist_open;
        self.play_mode = settings.play_mode;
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

    /// 新媒体重置：缩放/旋转/AB/轨道/详情/延迟/比例裁切全部回初始，
    /// 不把上一个文件的画面状态带到下一个（横竖/视频图片同一路径）。
    /// 播放模式/剩余显示/信息叠加是用户偏好，不随媒体重置。
    fn reset_for_new_media(&mut self) {
        self.zoom = 1.0;
        self.rotation = 0;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.ab_a = None;
        self.ab_b = None;
        self.subtitle_tracks.clear();
        self.audio_tracks.clear();
        self.chapters.clear();
        self.details.clear();
        self.subtitle_delay = 0.0;
        self.audio_delay = 0.0;
        self.aspect.clear();
        self.crop.clear();
        self.selected_subtitle = None;
        self.selected_audio = None;
        self.current_chapter = None;
        self.osd = None;
    }

    fn load_current(&mut self, effects: &mut Vec<Effect>) {
        let current = self
            .playlist
            .current()
            .map(|item| (item.path.clone(), item.kind));
        if let Some((path, kind)) = current {
            self.load_generation += 1;
            self.current_kind = kind;
            self.media_size = None;
            self.position = None;
            self.duration = None;
            self.error_message = None;
            self.status = PlaybackStatus::Opening;
            self.reset_for_new_media();
            effects.push(Effect::LoadFile {
                path,
                generation: self.load_generation,
            });
            // 加载即请求轨道/详情回灌，菜单打开时已有数据不现查卡顿。
            effects.push(Effect::QueryTracks);
            effects.push(Effect::QueryDetails);
        }
    }

    /// 无当前媒体时回空状态：代次递增使旧事件失效（首帧门控不退化），
    /// 遮挡随 playlist.current() 为空自动消失。
    fn clear_current_media(&mut self) {
        self.load_generation += 1;
        self.status = PlaybackStatus::Idle;
        self.current_kind = MediaKind::Unknown;
        self.media_size = None;
        self.position = None;
        self.duration = None;
        self.error_message = None;
        self.reset_for_new_media();
    }

    fn mark_ended(&mut self) {
        self.status = PlaybackStatus::Ended;
        if let Some(duration) = self.duration {
            self.position = Some(duration);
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
                let speed = clamp_speed(speed);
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
                    // 播完推进只由播放模式决定（四种真区分），
                    // 推进走同一 load_current（首帧门控/重置不退化）。
                    match self.play_mode {
                        PlayMode::SingleLoop => {
                            if self.playlist.current().is_some() {
                                self.load_current(&mut effects);
                            } else {
                                self.mark_ended();
                            }
                        }
                        PlayMode::ListLoop => {
                            if self.playlist.next_item().is_some()
                                || self.playlist.select(0).is_some()
                            {
                                self.load_current(&mut effects);
                            } else {
                                self.mark_ended();
                            }
                        }
                        PlayMode::Sequential => {
                            if self.playlist.next_item().is_some() {
                                self.load_current(&mut effects);
                            } else {
                                self.mark_ended();
                            }
                        }
                        PlayMode::StopAfter => self.mark_ended(),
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
                    if let Some(duration) = duration {
                        self.duration = Some(duration);
                        // 列表时长与当前时长同一数据源回填。
                        if let Some(path) = self.playlist.current().map(|item| item.path.clone()) {
                            self.playlist.set_duration(&path, duration);
                        }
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
            // ---- 完整版（批次2-6）----
            Action::AddPaths(paths) => {
                // 只加不播：去重入列，不改当前项、不发加载效果。
                self.playlist.add_many(paths);
            }
            Action::RemoveItem(index) => {
                let was_current = self.playlist.current_index() == Some(index);
                let existed = index < self.playlist.items().len();
                self.playlist.remove(index);
                if existed && was_current {
                    if self.playlist.current().is_some() {
                        // 删掉正在播的：加载顶上来的下一项（同一路径）。
                        self.load_current(&mut effects);
                    } else {
                        self.clear_current_media();
                    }
                }
            }
            Action::ClearPlaylist => {
                let had_current = self.playlist.current().is_some();
                self.playlist.clear();
                if had_current {
                    self.clear_current_media();
                }
            }
            Action::CyclePlayMode => {
                self.play_mode = self.play_mode.next();
                self.settings.play_mode = self.play_mode;
                self.persist(&mut effects);
            }
            Action::SetPlayMode(mode) => {
                self.play_mode = mode;
                self.settings.play_mode = mode;
                self.persist(&mut effects);
            }
            Action::FrameStep { forward } => {
                // 逐帧只对视频/动图有意义；自动暂停后步进，
                // 图片/空状态无操作（横竖同一路径，类型只是参数）。
                if matches!(
                    self.current_kind,
                    MediaKind::Video | MediaKind::AnimatedImage
                ) && self.playlist.current().is_some()
                {
                    if matches!(
                        self.status,
                        PlaybackStatus::Playing | PlaybackStatus::Opening
                    ) {
                        self.status = PlaybackStatus::Paused;
                        effects.push(Effect::SetPaused(true));
                    }
                    effects.push(Effect::FrameStep { forward });
                }
            }
            Action::CycleAB => {
                if self.current_kind.shows_playback_controls() && self.playlist.current().is_some()
                {
                    let position = self.position.unwrap_or(0.0).max(0.0);
                    match (self.ab_a, self.ab_b) {
                        (None, _) => self.ab_a = Some(position),
                        (Some(a), None) => {
                            if position > a {
                                self.ab_b = Some(position);
                            } else {
                                // B 不在 A 之后则改设 A，不产生倒置区间。
                                self.ab_a = Some(position);
                            }
                        }
                        (Some(_), Some(_)) => {
                            self.ab_a = None;
                            self.ab_b = None;
                        }
                    }
                    effects.push(Effect::SetLoopPoints {
                        a: self.ab_a,
                        b: self.ab_b,
                    });
                }
            }
            Action::SetLongPressSpeed(speed) => {
                let speed = clamp_speed(speed);
                self.long_press_speed = speed;
                self.settings.long_press_speed = speed;
                self.persist(&mut effects);
                if self.long_press_active {
                    effects.push(Effect::SetSpeed(speed));
                }
            }
            Action::VolumeStep(delta) => {
                let delta = if delta.is_finite() { delta } else { 0.0 };
                self.volume = (self.volume + delta).clamp(0.0, 500.0);
                self.settings.volume = self.volume;
                self.persist(&mut effects);
                effects.push(Effect::SetVolume(self.volume));
            }
            Action::ToggleRemaining => {
                self.remaining = !self.remaining;
            }
            Action::SetSubtitleTrack(id) => {
                self.selected_subtitle = id;
                for track in &mut self.subtitle_tracks {
                    track.selected = Some(track.id) == id;
                }
                effects.push(Effect::SetSubtitleTrack(id));
            }
            Action::SetAudioTrack(id) => {
                self.selected_audio = Some(id);
                for track in &mut self.audio_tracks {
                    track.selected = track.id == id;
                }
                effects.push(Effect::SetAudioTrack(id));
            }
            Action::AddSubtitle(path) => {
                effects.push(Effect::AddSubtitle(path));
            }
            Action::SetSubtitleDelay(delay) => {
                self.subtitle_delay = clamp_delay(delay);
                effects.push(Effect::SetSubtitleDelay(self.subtitle_delay));
            }
            Action::SetAudioDelay(delay) => {
                self.audio_delay = clamp_delay(delay);
                effects.push(Effect::SetAudioDelay(self.audio_delay));
            }
            Action::SelectChapter(index) => {
                self.current_chapter = Some(index);
                effects.push(Effect::SelectChapter(index));
            }
            Action::RotateVideo(degrees) => {
                // 0 = 恢复；其余累积归一到 0/90/180/270，
                // 发绝对角，重复发同一效果幂等不漂移。
                self.rotation = if degrees == 0 {
                    0
                } else {
                    (self.rotation + degrees).rem_euclid(360)
                };
                effects.push(Effect::SetVideoRotate(self.rotation));
            }
            Action::SetAspect(aspect) => {
                self.aspect = aspect.clone();
                effects.push(Effect::SetAspect(aspect));
            }
            Action::SetCrop(crop) => {
                self.crop = crop.clone();
                effects.push(Effect::SetCrop(crop));
            }
            Action::SetZoom(zoom) => {
                self.zoom = if zoom.is_finite() {
                    zoom.clamp(0.1, 10.0)
                } else {
                    1.0
                };
                effects.push(Effect::SetZoom(self.zoom));
            }
            Action::ResetZoom => {
                self.zoom = 1.0;
                self.pan_x = 0.0;
                self.pan_y = 0.0;
                effects.push(Effect::SetZoom(1.0));
                effects.push(Effect::PanVideo { x: 0.0, y: 0.0 });
            }
            Action::PanVideo { x, y } => {
                // 增量累积为绝对偏移再发，播放器重复执行不漂移。
                if x.is_finite() {
                    self.pan_x += x;
                }
                if y.is_finite() {
                    self.pan_y += y;
                }
                effects.push(Effect::PanVideo {
                    x: self.pan_x,
                    y: self.pan_y,
                });
            }
            Action::ToggleInfoOverlay => {
                self.info_overlay = !self.info_overlay;
                if self.info_overlay {
                    // 打开时刷新一份详情（实时数值），关闭不查。
                    effects.push(Effect::QueryDetails);
                }
            }
            Action::CopyFrame => {
                if self.playlist.current().is_some() {
                    effects.push(Effect::CopyFrame);
                }
            }
            Action::ExportFrame => {
                if self.playlist.current().is_some() {
                    effects.push(Effect::ExportFrame {
                        dir: self.settings.export_dir.clone(),
                        format: self.settings.export_format,
                    });
                }
            }
            Action::UpdateSettings(settings) => {
                // 整份设置一次同步：运行状态与设置同源，
                // 透明度/防休眠/音量/倍速/置顶立即生效并持久化。
                let settings = (*settings).sanitized();
                self.volume = settings.volume;
                self.regular_speed = settings.regular_speed;
                self.long_press_speed = settings.long_press_speed;
                self.playlist_open = settings.playlist_open;
                self.play_mode = settings.play_mode;
                let opacity = settings.opacity;
                let prevent_sleep = settings.prevent_sleep;
                let pinned = settings.pinned;
                self.settings = settings;
                self.persist(&mut effects);
                effects.push(Effect::SetOpacity(opacity));
                effects.push(Effect::SetPreventSleep(prevent_sleep));
                effects.push(Effect::SetVolume(self.volume));
                effects.push(Effect::SetSpeed(self.effective_speed()));
                effects.push(Effect::SetAlwaysOnTop(pinned));
            }
            Action::PlayerTracks {
                generation,
                subtitles,
                audios,
                chapters,
            } => {
                if generation == self.load_generation {
                    self.selected_subtitle = subtitles.iter().find(|t| t.selected).map(|t| t.id);
                    self.selected_audio = audios.iter().find(|t| t.selected).map(|t| t.id);
                    self.subtitle_tracks = subtitles;
                    self.audio_tracks = audios;
                    self.chapters = chapters;
                }
            }
            Action::PlayerDetails {
                generation,
                details,
            } => {
                if generation == self.load_generation {
                    self.details = details;
                }
            }
            Action::ShowOsd(text) => {
                self.osd = if text.is_empty() { None } else { Some(text) };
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

    // ---- 完整版：每功能连测20次 + 影响面断言 ----
    // 影响面基线：布局一份计算结果、列表/当前项、窗口模式、
    // 播放列表开关在无关功能连测后必须恒定（大小/比例/位置不变）。

    fn layout_snapshot(state: &AppState) -> crate::geometry::Layout {
        crate::geometry::compute_layout(
            Size::new(1240.0, 720.0),
            state.window_mode == WindowMode::Fullscreen,
            state.playlist_open,
            &[80.0; 12],
            state.current_kind.shows_playback_controls(),
        )
    }

    fn opened_state() -> AppState {
        let mut state = AppState::default();
        let effects = state.reduce(Action::OpenPaths(vec![
            PathBuf::from("/m/a.mp4"),
            PathBuf::from("/m/b.mp4"),
        ]));
        // 加载附带轨道/详情查询，LoadFile 仍在首位。
        assert!(matches!(effects[0], Effect::LoadFile { .. }));
        assert!(effects.contains(&Effect::QueryTracks));
        assert!(effects.contains(&Effect::QueryDetails));
        let generation = state.load_generation;
        state.reduce(Action::PlayerLoaded {
            generation,
            kind: MediaKind::Video,
        });
        state.reduce(Action::PlayerProgress {
            generation,
            position: Some(10.0),
            duration: Some(60.0),
        });
        state
    }

    #[test]
    fn add_remove_clear_playlist_20_times() {
        let mut state = opened_state();
        let layout = layout_snapshot(&state);
        for _ in 0..20 {
            // AddPaths 只加不播：去重、不换当前、不发效果。
            let effects = state.reduce(Action::AddPaths(vec![
                PathBuf::from("/m/a.mp4"),
                PathBuf::from("/m/c.jpg"),
            ]));
            assert!(effects.is_empty());
            assert_eq!(state.playlist.items().len(), 3);
            assert_eq!(state.playlist.current_index(), Some(0));
            assert_eq!(state.status, PlaybackStatus::Playing);
            // 删非当前项再加回，当前项与布局恒定。
            let effects = state.reduce(Action::RemoveItem(2));
            assert!(effects.is_empty());
            assert_eq!(state.playlist.items().len(), 2);
            assert_eq!(layout_snapshot(&state), layout);
        }
        // 删当前项：顶上来的下一项被加载（首帧门控回来）。
        let effects = state.reduce(Action::RemoveItem(0));
        assert!(matches!(&effects[0], Effect::LoadFile { path, .. } if path.ends_with("b.mp4")));
        assert!(state.cover_visible());
        // 清空 20 次幂等回空状态，旧代次事件失效。
        let generation = state.load_generation;
        for _ in 0..20 {
            state.reduce(Action::ClearPlaylist);
            assert!(state.playlist.items().is_empty());
            assert_eq!(state.status, PlaybackStatus::Idle);
            assert!(!state.cover_visible());
        }
        state.reduce(Action::PlayerLoaded {
            generation,
            kind: MediaKind::Video,
        });
        assert_eq!(state.status, PlaybackStatus::Idle);
    }

    #[test]
    fn play_modes_ended_20_times_each() {
        // Sequential：播完进下一项，最后一项播完停住；连发 Ended 恒定。
        let mut state = opened_state();
        state.reduce(Action::PlayerEnded {
            generation: state.load_generation,
        });
        assert_eq!(state.playlist.current_index(), Some(1));
        assert_eq!(state.status, PlaybackStatus::Opening);
        let generation = state.load_generation;
        for _ in 0..20 {
            state.reduce(Action::PlayerEnded { generation });
            // 第一次后已 Ended 且代次不变，后续同代次 Ended 仍停在末项。
            assert_eq!(state.status, PlaybackStatus::Ended);
            assert_eq!(state.playlist.current_index(), Some(1));
        }
        // ListLoop：末项播完绕回首项，连绕 20 次位置可预测。
        let mut state = opened_state();
        state.reduce(Action::SetPlayMode(PlayMode::ListLoop));
        assert_eq!(state.settings.play_mode, PlayMode::ListLoop);
        for round in 0..20 {
            state.reduce(Action::PlayerEnded {
                generation: state.load_generation,
            });
            assert_eq!(state.playlist.current_index(), Some((round + 1) % 2));
            assert_eq!(state.status, PlaybackStatus::Opening);
            assert!(state.cover_visible()); // 每次推进首帧门控回来
        }
        // SingleLoop：恒重播当前，列表位置不变。
        let mut state = opened_state();
        state.reduce(Action::SetPlayMode(PlayMode::SingleLoop));
        for _ in 0..20 {
            let effects = state.reduce(Action::PlayerEnded {
                generation: state.load_generation,
            });
            assert!(
                matches!(&effects[0], Effect::LoadFile { path, .. } if path.ends_with("a.mp4"))
            );
            assert_eq!(state.playlist.current_index(), Some(0));
        }
        // StopAfter：播完停，不推进。
        let mut state = opened_state();
        state.reduce(Action::SetPlayMode(PlayMode::StopAfter));
        for _ in 0..20 {
            let effects = state.reduce(Action::PlayerEnded {
                generation: state.load_generation,
            });
            assert!(effects.is_empty());
            assert_eq!(state.status, PlaybackStatus::Ended);
            assert_eq!(state.playlist.current_index(), Some(0));
            assert_eq!(state.position, Some(60.0));
        }
        // CyclePlayMode 20 次回到起点且与 settings 同步。
        let mut state = AppState::default();
        for _ in 0..20 {
            state.reduce(Action::CyclePlayMode);
            assert_eq!(state.play_mode, state.settings.play_mode);
        }
        assert_eq!(state.play_mode, PlayMode::Sequential);
    }

    #[test]
    fn frame_step_and_ab_20_times() {
        let mut state = opened_state();
        let layout = layout_snapshot(&state);
        for _ in 0..20 {
            // 逐帧自动暂停：第一次发暂停+步进，之后只步进。
            let effects = state.reduce(Action::FrameStep { forward: true });
            assert!(effects.contains(&Effect::FrameStep { forward: true }));
            assert_eq!(state.status, PlaybackStatus::Paused);
            let effects = state.reduce(Action::FrameStep { forward: false });
            assert_eq!(effects, vec![Effect::FrameStep { forward: false }]);
            assert_eq!(layout_snapshot(&state), layout);
            assert_eq!(state.volume, 100.0);
        }
        // AB 三段式连测：设A(10)→设B(20)→清除，循环往复恒定。
        for _ in 0..20 {
            state.position = Some(10.0);
            assert_eq!(
                state.reduce(Action::CycleAB),
                vec![Effect::SetLoopPoints {
                    a: Some(10.0),
                    b: None
                }]
            );
            state.position = Some(20.0);
            assert_eq!(
                state.reduce(Action::CycleAB),
                vec![Effect::SetLoopPoints {
                    a: Some(10.0),
                    b: Some(20.0)
                }]
            );
            assert_eq!(
                state.reduce(Action::CycleAB),
                vec![Effect::SetLoopPoints { a: None, b: None }]
            );
            assert_eq!(state.ab_a, None);
            assert_eq!(layout_snapshot(&state), layout);
        }
        // 图片逐帧/AB 无操作（类型只是参数，逻辑同一路径）。
        let mut image = AppState::default();
        image.reduce(Action::OpenPaths(vec![PathBuf::from("/m/a.jpg")]));
        for _ in 0..20 {
            assert!(image.reduce(Action::FrameStep { forward: true }).is_empty());
            assert!(image.reduce(Action::CycleAB).is_empty());
        }
    }

    #[test]
    fn speed_volume_remaining_20_times() {
        let mut state = opened_state();
        let layout = layout_snapshot(&state);
        for _ in 0..20 {
            // 长按倍速值连设恒定，不影响常规倍速。
            state.reduce(Action::SetLongPressSpeed(2.0));
            assert_eq!(state.long_press_speed, 2.0);
            assert_eq!(state.settings.long_press_speed, 2.0);
            assert_eq!(state.regular_speed, 1.0);
            // 音量步进往返恒定，钳制边界不溢出。
            state.reduce(Action::VolumeStep(5.0));
            assert_eq!(state.volume, 105.0);
            state.reduce(Action::VolumeStep(-5.0));
            assert_eq!(state.volume, 100.0);
            assert_eq!(state.settings.volume, 100.0);
            state.reduce(Action::ToggleRemaining);
            state.reduce(Action::ToggleRemaining);
            assert!(!state.remaining);
            assert_eq!(layout_snapshot(&state), layout);
            assert_eq!(state.status, PlaybackStatus::Playing);
        }
        for _ in 0..20 {
            state.reduce(Action::VolumeStep(100.0));
        }
        assert_eq!(state.volume, 500.0);
        for _ in 0..20 {
            state.reduce(Action::VolumeStep(-100.0));
        }
        assert_eq!(state.volume, 0.0);
    }

    #[test]
    fn tracks_chapters_details_20_times() {
        let mut state = opened_state();
        let generation = state.load_generation;
        let layout = layout_snapshot(&state);
        let subtitles = vec![
            TrackInfo {
                id: 1,
                title: "中文".into(),
                language: "zh".into(),
                selected: true,
            },
            TrackInfo {
                id: 2,
                title: "English".into(),
                language: "en".into(),
                selected: false,
            },
        ];
        let audios = vec![TrackInfo {
            id: 1,
            title: "主音轨".into(),
            language: "zh".into(),
            selected: true,
        }];
        let chapters = vec![ChapterInfo {
            index: 0,
            title: "开头".into(),
            time: 0.0,
        }];
        for _ in 0..20 {
            state.reduce(Action::PlayerTracks {
                generation,
                subtitles: subtitles.clone(),
                audios: audios.clone(),
                chapters: chapters.clone(),
            });
            assert_eq!(state.selected_subtitle, Some(1));
            assert_eq!(state.selected_audio, Some(1));
            // 选轨/关字幕/延迟/章节连发恒定，布局与播放状态不变。
            assert_eq!(
                state.reduce(Action::SetSubtitleTrack(Some(2))),
                vec![Effect::SetSubtitleTrack(Some(2))]
            );
            assert!(state.subtitle_tracks[1].selected);
            assert_eq!(
                state.reduce(Action::SetSubtitleTrack(None)),
                vec![Effect::SetSubtitleTrack(None)]
            );
            assert!(state.subtitle_tracks.iter().all(|t| !t.selected));
            assert_eq!(
                state.reduce(Action::SetAudioTrack(1)),
                vec![Effect::SetAudioTrack(1)]
            );
            assert_eq!(
                state.reduce(Action::AddSubtitle(PathBuf::from("/m/a.srt"))),
                vec![Effect::AddSubtitle(PathBuf::from("/m/a.srt"))]
            );
            state.reduce(Action::SetSubtitleDelay(0.5));
            state.reduce(Action::SetAudioDelay(-0.5));
            assert_eq!(state.subtitle_delay, 0.5);
            assert_eq!(state.audio_delay, -0.5);
            assert_eq!(
                state.reduce(Action::SelectChapter(0)),
                vec![Effect::SelectChapter(0)]
            );
            state.reduce(Action::PlayerDetails {
                generation,
                details: vec![("分辨率".into(), "1920×1080".into())],
            });
            assert_eq!(state.details.len(), 1);
            assert_eq!(layout_snapshot(&state), layout);
            assert_eq!(state.status, PlaybackStatus::Playing);
        }
        // 旧代次轨道/详情丢弃。
        state.reduce(Action::PlayerTracks {
            generation: generation - 1,
            subtitles: vec![],
            audios: vec![],
            chapters: vec![],
        });
        assert_eq!(state.subtitle_tracks.len(), 2);
    }

    #[test]
    fn picture_rotate_zoom_pan_20_times() {
        let mut state = opened_state();
        let layout = layout_snapshot(&state);
        for _ in 0..20 {
            // 顺时针 90 连转 4 次一圈；这里每轮转满一圈回 0。
            for expected in [90, 180, 270, 0] {
                assert_eq!(
                    state.reduce(Action::RotateVideo(90)),
                    vec![Effect::SetVideoRotate(expected)]
                );
            }
            assert_eq!(
                state.reduce(Action::RotateVideo(-90)),
                vec![Effect::SetVideoRotate(270)]
            );
            assert_eq!(
                state.reduce(Action::RotateVideo(0)),
                vec![Effect::SetVideoRotate(0)]
            );
            state.reduce(Action::SetAspect("16:9".into()));
            state.reduce(Action::SetCrop("4:3".into()));
            assert_eq!(state.aspect, "16:9");
            assert_eq!(state.crop, "4:3");
            state.reduce(Action::SetZoom(2.0));
            assert_eq!(state.zoom, 2.0);
            state.reduce(Action::PanVideo { x: 10.0, y: -5.0 });
            state.reduce(Action::PanVideo { x: -10.0, y: 5.0 });
            assert_eq!((state.pan_x, state.pan_y), (0.0, 0.0));
            let effects = state.reduce(Action::ResetZoom);
            assert!(effects.contains(&Effect::SetZoom(1.0)));
            assert_eq!(state.zoom, 1.0);
            // 影响面：布局/列表/音量/状态恒定。
            assert_eq!(layout_snapshot(&state), layout);
            assert_eq!(state.playlist.current_index(), Some(0));
            assert_eq!(state.volume, 100.0);
            assert_eq!(state.status, PlaybackStatus::Playing);
        }
    }

    #[test]
    fn overlay_osd_copy_export_20_times() {
        let mut state = opened_state();
        state.settings.export_dir = "/tmp/导出".into();
        state.settings.export_format = ExportFormat::Jpg;
        let layout = layout_snapshot(&state);
        for _ in 0..20 {
            let effects = state.reduce(Action::ToggleInfoOverlay);
            assert!(state.info_overlay);
            assert_eq!(effects, vec![Effect::QueryDetails]);
            let effects = state.reduce(Action::ToggleInfoOverlay);
            assert!(!state.info_overlay);
            assert!(effects.is_empty());
            state.reduce(Action::ShowOsd("音量 100".into()));
            assert_eq!(state.osd.as_deref(), Some("音量 100"));
            state.reduce(Action::ShowOsd(String::new()));
            assert_eq!(state.osd, None);
            assert_eq!(state.reduce(Action::CopyFrame), vec![Effect::CopyFrame]);
            assert_eq!(
                state.reduce(Action::ExportFrame),
                vec![Effect::ExportFrame {
                    dir: "/tmp/导出".into(),
                    format: ExportFormat::Jpg
                }]
            );
            assert_eq!(layout_snapshot(&state), layout);
            assert_eq!(state.status, PlaybackStatus::Playing);
        }
        // 空状态复制/导出无操作，不发假效果。
        let mut empty = AppState::default();
        for _ in 0..20 {
            assert!(empty.reduce(Action::CopyFrame).is_empty());
            assert!(empty.reduce(Action::ExportFrame).is_empty());
        }
    }

    #[test]
    fn update_settings_sync_20_times() {
        let mut state = opened_state();
        let layout = layout_snapshot(&state);
        let settings = Settings {
            volume: 150.0,
            regular_speed: 1.5,
            long_press_speed: 2.5,
            play_mode: PlayMode::ListLoop,
            opacity: 90.0,
            prevent_sleep: false,
            ..Settings::default()
        };
        for _ in 0..20 {
            let effects = state.reduce(Action::UpdateSettings(Box::new(settings.clone())));
            assert!(matches!(effects[0], Effect::PersistSettings(_)));
            assert!(effects.contains(&Effect::SetOpacity(90.0)));
            assert!(effects.contains(&Effect::SetPreventSleep(false)));
            assert!(effects.contains(&Effect::SetVolume(150.0)));
            assert!(effects.contains(&Effect::SetSpeed(1.5)));
            // 同步恒定不漂移，播放/布局不受影响。
            assert_eq!(state.volume, 150.0);
            assert_eq!(state.regular_speed, 1.5);
            assert_eq!(state.play_mode, PlayMode::ListLoop);
            assert_eq!(state.settings.play_mode, PlayMode::ListLoop);
            assert_eq!(state.status, PlaybackStatus::Playing);
            assert_eq!(layout_snapshot(&state), layout);
        }
    }

    #[test]
    fn new_media_resets_picture_and_tracks_20_times() {
        let mut state = opened_state();
        for _ in 0..20 {
            state.reduce(Action::SetZoom(3.0));
            state.reduce(Action::RotateVideo(90));
            state.position = Some(10.0);
            state.reduce(Action::CycleAB);
            state.reduce(Action::PlayerTracks {
                generation: state.load_generation,
                subtitles: vec![TrackInfo {
                    id: 1,
                    title: "中文".into(),
                    language: "zh".into(),
                    selected: true,
                }],
                audios: vec![],
                chapters: vec![],
            });
            state.reduce(Action::SetSubtitleDelay(1.0));
            // 切到下一项再切回：每次新媒体全部重置，首帧门控回来。
            state.reduce(Action::NextItem);
            assert_eq!(state.zoom, 1.0);
            assert_eq!(state.rotation, 0);
            assert_eq!(state.ab_a, None);
            assert!(state.subtitle_tracks.is_empty());
            assert!(state.details.is_empty());
            assert_eq!(state.subtitle_delay, 0.0);
            assert!(state.cover_visible());
            state.reduce(Action::PreviousItem);
            assert_eq!(state.zoom, 1.0);
            assert!(state.cover_visible());
        }
    }
}
