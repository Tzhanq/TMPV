//! GPUI 界面：顶栏、视频区、右侧播放列表、底部工作区（进度条+工具栏）。
//!
//! 界面只读 [`AppState`]、只发 [`Action`]，不直接碰 libmpv/平台；
//! 布局只用 core `compute_layout` 一份，UI 渲染与视频层矩形共用；
//! 主题颜色只读 core `theme_colors`，与视频层底色同源。
//! 工具栏排不下换行，按钮不缩小、文字不截断、不丢按钮。

pub mod components;

use std::sync::mpsc::Receiver;
use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, ExternalPaths, InteractiveElement, IntoElement, MouseButton, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div, px, rgb,
};
use tmpv_core::{
    ACCENT_PRESETS, Action, AppState, CornerStyle, Effect, Language, Layout, Orientation,
    PROGRESS_GAP, PROGRESS_HEIGHT, PROGRESS_LABEL_WIDTH, PlaybackStatus, Rect, Size, TOOLBAR_GAP,
    TOOLBAR_PADDING_X, TOP_BAR_HEIGHT, ThemeMode, WindowMode, compute_layout, progress_fraction,
    seek_seconds_at, strings, theme_colors, toolbar_item_width,
};

/// 效果回调：组装层注入，执行效果并把失败回灌为 Action（不吞错误）。
pub type EffectSink = Box<dyn FnMut(Vec<Effect>) -> Vec<Action>>;

/// 布局回调：core 完整布局 + 缩放 + 主题底色，组装层转交平台视频层。
pub type LayoutSink = Box<dyn FnMut(Layout, f32, u32)>;

/// 方向回调：媒体横竖变化时通知组装层更新平台最小尺寸套。
pub type OrientationSink = Box<dyn FnMut(Orientation)>;

/// 视频层状态探针：渲染线程最近错误，界面统一提示。
pub type VideoStatusProbe = Box<dyn FnMut() -> Option<String>>;

pub struct TmpvView {
    state: AppState,
    sink: EffectSink,
    on_layout: Option<LayoutSink>,
    last_layout: Option<(Layout, f32, u32)>,
    on_orientation: Option<OrientationSink>,
    last_orientation: Option<Orientation>,
    events: Option<Receiver<Action>>,
    video_status: Option<VideoStatusProbe>,
    /// 视频层状态说明（如实显示，不用假画面冒充已打通）。
    pub video_layer_note: String,
    menu_open: bool,
    appearance_open: bool,
}

impl TmpvView {
    pub fn new(state: AppState, sink: EffectSink, video_layer_note: String) -> Self {
        Self {
            state,
            sink,
            on_layout: None,
            last_layout: None,
            on_orientation: None,
            last_orientation: None,
            events: None,
            video_status: None,
            video_layer_note,
            menu_open: false,
            appearance_open: false,
        }
    }

    pub fn with_layout_sink(mut self, sink: LayoutSink) -> Self {
        self.on_layout = Some(sink);
        self
    }

    pub fn with_orientation_sink(mut self, sink: OrientationSink) -> Self {
        self.on_orientation = Some(sink);
        self
    }

    pub fn with_event_receiver(mut self, events: Receiver<Action>) -> Self {
        self.events = Some(events);
        self
    }

    pub fn with_video_status_probe(mut self, probe: VideoStatusProbe) -> Self {
        self.video_status = Some(probe);
        self
    }

    /// 启动事件轮询：libmpv 事件（进度/播完/失败/尺寸）回灌 core，
    /// 视频层错误同步到状态说明。状态只从事件来，不靠猜。
    pub fn start_event_polling(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(33))
                    .await;
                let alive = view.update(cx, |view, cx| {
                    let mut changed = false;
                    let raw: Vec<Action> = match &view.events {
                        Some(events) => std::iter::from_fn(|| events.try_recv().ok()).collect(),
                        None => Vec::new(),
                    };
                    // 进度事件合并为最新一份：显示跟实际位置走，
                    // 不逐条重放旧位置造成滞后/跳变，其余事件不丢。
                    let mut actions: Vec<Action> = Vec::with_capacity(raw.len());
                    let mut latest_progress: Option<Action> = None;
                    for action in raw {
                        match action {
                            Action::PlayerProgress {
                                generation,
                                position,
                                duration,
                            } => {
                                let (prev_pos, prev_dur) = match &latest_progress {
                                    Some(Action::PlayerProgress {
                                        position: p,
                                        duration: d,
                                        ..
                                    }) => (*p, *d),
                                    _ => (None, None),
                                };
                                latest_progress = Some(Action::PlayerProgress {
                                    generation,
                                    position: position.or(prev_pos),
                                    duration: duration.or(prev_dur),
                                });
                            }
                            other => actions.push(other),
                        }
                    }
                    if let Some(progress) = latest_progress {
                        actions.push(progress);
                    }
                    for action in actions {
                        view.dispatch(action, cx);
                        changed = true;
                    }
                    if let Some(probe) = &mut view.video_status
                        && let Some(error) = probe()
                        && view.video_layer_note != error
                    {
                        view.video_layer_note = error;
                        changed = true;
                    }
                    if changed {
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// 全屏开关统一入口：状态机与 GPUI 窗口同一步切换。
    fn toggle_fullscreen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(Action::ToggleFullscreen, cx);
        window.toggle_fullscreen();
    }

    fn open_files(&mut self, cx: &mut Context<Self>) {
        let receiver = tmpv_platform::dialog::prompt_media_files(cx);
        cx.spawn(async move |view, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await
                && !paths.is_empty()
            {
                let _ = view.update(cx, |view, cx| {
                    view.dispatch(Action::OpenPaths(paths), cx);
                });
            }
        })
        .detach();
    }

    /// 组装层回灌（初始效果失败等）走同一分发入口。
    pub fn dispatch_feedback(&mut self, action: Action, cx: &mut Context<Self>) {
        self.dispatch(action, cx);
    }

    fn dispatch(&mut self, action: Action, cx: &mut Context<Self>) {
        let effects = self.state.reduce(action);
        if !effects.is_empty() {
            // 效果失败回灌状态统一提示，不静默吞掉。
            for feedback in (self.sink)(effects) {
                self.state.reduce(feedback);
            }
        }
        cx.notify();
    }
}

fn format_time(seconds: Option<f64>) -> String {
    let total = seconds.unwrap_or(0.0).max(0.0) as u64;
    format!("{:02}:{:02}", total / 60, total % 60)
}

/// 工具栏按钮定义：标签先定，宽度估算与渲染共用同一份清单，
/// core 据此算换行行数，布局一次算清。
struct ToolbarItem {
    id: &'static str,
    label: String,
    active: bool,
}

impl TmpvView {
    fn toolbar_items(&self) -> Vec<ToolbarItem> {
        let t = strings(self.state.settings.language);
        let playing = self.state.status == PlaybackStatus::Playing;
        let fullscreen = self.state.window_mode == WindowMode::Fullscreen;
        let mut items = vec![
            ToolbarItem {
                id: "prev",
                label: t.previous.into(),
                active: false,
            },
            ToolbarItem {
                id: "play",
                label: if playing { t.pause } else { t.play }.into(),
                active: playing,
            },
            ToolbarItem {
                id: "next",
                label: t.next.into(),
                active: false,
            },
        ];
        if self.state.current_kind.shows_playback_controls() {
            items.push(ToolbarItem {
                id: "seek-back",
                label: "-5s".into(),
                active: false,
            });
            items.push(ToolbarItem {
                id: "seek-fwd",
                label: "+5s".into(),
                active: false,
            });
            items.push(ToolbarItem {
                id: "speed",
                label: format!("{:.2}×", self.state.effective_speed()),
                active: false,
            });
            items.push(ToolbarItem {
                id: "volume-down",
                label: format!("{}-", t.volume),
                active: false,
            });
            items.push(ToolbarItem {
                id: "volume-value",
                label: format!("{:.0}", self.state.volume),
                active: false,
            });
            items.push(ToolbarItem {
                id: "volume-up",
                label: format!("{}+", t.volume),
                active: false,
            });
        }
        items.push(ToolbarItem {
            id: "fullscreen",
            label: if fullscreen {
                t.exit_fullscreen
            } else {
                t.fullscreen
            }
            .into(),
            active: fullscreen,
        });
        items
    }

    fn on_toolbar_item(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        match id {
            "prev" => self.dispatch(Action::PreviousItem, cx),
            "play" => self.dispatch(Action::TogglePlayPause, cx),
            "next" => self.dispatch(Action::NextItem, cx),
            "seek-back" => self.dispatch(Action::SeekBy(-5.0), cx),
            "seek-fwd" => self.dispatch(Action::SeekBy(5.0), cx),
            "speed" => {
                // 常规倍速档位循环：0.50/1.00/1.50/2.00/3.00（已确认规格）。
                let options = [0.5, 1.0, 1.5, 2.0, 3.0];
                let current = self.state.regular_speed;
                let next = options
                    .iter()
                    .copied()
                    .find(|o| *o > current + f64::EPSILON)
                    .unwrap_or(options[0]);
                self.dispatch(Action::SetRegularSpeed(next), cx);
            }
            "volume-down" => {
                let volume = self.state.volume - 10.0;
                self.dispatch(Action::SetVolume(volume), cx);
            }
            "volume-up" => {
                let volume = self.state.volume + 10.0;
                self.dispatch(Action::SetVolume(volume), cx);
            }
            "fullscreen" => self.toggle_fullscreen(window, cx),
            _ => {}
        }
    }
}

impl Render for TmpvView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 系统侧全屏状态与状态机对齐（Esc 由系统退出等情况）。
        if window.is_fullscreen() != (self.state.window_mode == WindowMode::Fullscreen) {
            let fullscreen = window.is_fullscreen();
            self.state.reduce(Action::FullscreenChanged(fullscreen));
        }
        let fullscreen = self.state.window_mode == WindowMode::Fullscreen;
        let orientation = self.state.orientation();
        if self.last_orientation != Some(orientation) {
            self.last_orientation = Some(orientation);
            if let Some(sink) = &mut self.on_orientation {
                sink(orientation);
            }
        }

        let palette = theme_colors(self.state.dark_theme(), self.state.settings.accent);
        let radius = self.state.settings.corner.radius();
        let t = strings(self.state.settings.language);
        let items = self.toolbar_items();
        let item_widths: Vec<f32> = items
            .iter()
            .map(|item| toolbar_item_width(&item.label))
            .collect();
        let show_progress = self.state.current_kind.shows_playback_controls();
        let size = window.bounds().size;
        let window_size = Size::new(f32::from(size.width), f32::from(size.height));
        // 一份完整布局：UI 渲染与视频层共用，不各算各的。
        let layout = compute_layout(
            window_size,
            fullscreen,
            self.state.playlist_open,
            &item_widths,
            show_progress,
        );
        let scale = window.scale_factor();
        let layout_key = (layout, scale, palette.bg);
        if self.last_layout != Some(layout_key) {
            self.last_layout = Some(layout_key);
            if let Some(sink) = &mut self.on_layout {
                sink(layout, scale, palette.bg);
            }
        }

        let current_name = self
            .state
            .playlist
            .current()
            .map(|item| item.display_name())
            .unwrap_or_else(|| t.no_media_click_open.to_string());
        let has_media = self.state.playlist.current().is_some();

        // 顶栏单行：≡主菜单、TMPV、路径/文件名（省略号）、
        // 分辨率、主题切换、齿轮（外观）、播放列表、置顶。
        // 点播放列表隐藏时路径/文件名/分辨率立即隐藏（已确认规格）；
        // 最小化/最大化/关闭为系统标题栏（自绘标题栏会破坏缩放
        // 边框与最小尺寸守卫，待窗口形态批次统一处理，不放假按钮）。
        let resolution = self
            .state
            .media_size
            .map(|size| format!("{:.0}×{:.0}", size.width, size.height))
            .unwrap_or_default();
        let show_file_info = self.state.playlist_open;
        let mut top_bar = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.0))
            .h(px(TOP_BAR_HEIGHT))
            .flex_shrink_0()
            .px(px(12.0))
            .bg(rgb(palette.surface))
            .child(
                components::button("menu", "≡".to_string(), &palette, radius, self.menu_open)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.menu_open = !view.menu_open;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .text_color(rgb(palette.text))
                    .child("TMPV".to_string()),
            );
        if show_file_info {
            top_bar = top_bar
                .child(
                    div()
                        .id("open-files")
                        .flex_1()
                        .min_w(px(0.0))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_color(rgb(palette.muted))
                        .child(current_name)
                        .on_click(cx.listener(|view, _, _, cx| view.open_files(cx))),
                )
                .child(
                    div()
                        .whitespace_nowrap()
                        .text_color(rgb(palette.muted))
                        .child(resolution),
                );
        } else {
            top_bar = top_bar.child(div().flex_1());
        }
        top_bar = top_bar
            .child(
                components::button(
                    "theme",
                    if self.state.dark_theme() {
                        t.night
                    } else {
                        t.day
                    }
                    .to_string(),
                    &palette,
                    radius,
                    false,
                )
                .on_click(cx.listener(|view, _, _, cx| view.dispatch(Action::ToggleTheme, cx))),
            )
            .child(
                components::button(
                    "appearance",
                    "⚙".to_string(),
                    &palette,
                    radius,
                    self.appearance_open,
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.appearance_open = !view.appearance_open;
                    cx.notify();
                })),
            )
            .child(
                components::button(
                    "playlist",
                    t.playlist.to_string(),
                    &palette,
                    radius,
                    self.state.playlist_open,
                )
                .on_click(cx.listener(|view, _, _, cx| view.dispatch(Action::TogglePlaylist, cx))),
            )
            .child(
                components::button(
                    "pin",
                    if self.state.settings.pinned {
                        t.unpin
                    } else {
                        t.pin
                    }
                    .to_string(),
                    &palette,
                    radius,
                    self.state.settings.pinned,
                )
                .on_click(cx.listener(|view, _, _, cx| view.dispatch(Action::TogglePin, cx))),
            );

        // 主菜单下拉（组件库 menu）：只放真功能，不放假入口。
        let main_menu = components::menu(&palette, radius)
            .child(
                components::button("menu-add", t.add_file.to_string(), &palette, radius, false)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.menu_open = false;
                        view.open_files(cx);
                    })),
            )
            .child(
                components::button(
                    "menu-appearance",
                    t.settings.to_string(),
                    &palette,
                    radius,
                    false,
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.menu_open = false;
                    view.appearance_open = true;
                    cx.notify();
                })),
            );

        // 外观弹窗（组件库 dialog/switch/setting_row）：主题/语言/
        // 强调色/圆角，改动走 Action 一份设置、持久化、全局生效。
        let dark = self.state.dark_theme();
        let zh = self.state.settings.language == Language::Zh;
        let rounded = self.state.settings.corner == CornerStyle::Rounded;
        let mut accent_row = div().flex().flex_row().gap(px(8.0));
        for (index, accent) in ACCENT_PRESETS.iter().enumerate() {
            let accent = *accent;
            accent_row = accent_row.child(
                div()
                    .id(("accent", index))
                    .w(px(28.0))
                    .h(px(28.0))
                    .rounded(px(radius))
                    .bg(rgb(accent))
                    .border_2()
                    .border_color(rgb(if self.state.settings.accent == accent {
                        palette.text
                    } else {
                        palette.surface
                    }))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.dispatch(Action::SetAccent(accent), cx)
                    })),
            );
        }
        let appearance_dialog = components::dialog(&palette, radius, t.settings.to_string())
            .child(components::setting_row(&palette, t.theme).child(
                components::switch("sw-theme", &palette, radius, dark).on_click(cx.listener(
                    |view, _, _, cx| {
                        let mode = if view.state.dark_theme() {
                            ThemeMode::Light
                        } else {
                            ThemeMode::Dark
                        };
                        view.dispatch(Action::SetThemeMode(mode), cx);
                    },
                )),
            ))
            .child(
                components::setting_row(&palette, t.language).child(
                    components::button(
                        "lang-toggle",
                        if zh { "中文" } else { "English" }.to_string(),
                        &palette,
                        radius,
                        false,
                    )
                    .on_click(cx.listener(|view, _, _, cx| {
                        let language = if view.state.settings.language == Language::Zh {
                            Language::En
                        } else {
                            Language::Zh
                        };
                        view.dispatch(Action::SetLanguage(language), cx);
                    })),
                ),
            )
            .child(components::setting_row(&palette, t.accent).child(accent_row))
            .child(
                components::setting_row(&palette, t.corner).child(
                    components::button(
                        "corner-toggle",
                        if rounded { t.rounded } else { t.square }.to_string(),
                        &palette,
                        radius,
                        false,
                    )
                    .on_click(cx.listener(|view, _, _, cx| {
                        let corner = if view.state.settings.corner == CornerStyle::Rounded {
                            CornerStyle::Square
                        } else {
                            CornerStyle::Rounded
                        };
                        view.dispatch(Action::SetCornerStyle(corner), cx);
                    })),
                ),
            )
            .child(
                components::button(
                    "appearance-close",
                    t.close.to_string(),
                    &palette,
                    radius,
                    false,
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.appearance_open = false;
                    cx.notify();
                })),
            );

        // 视频区首帧门控：遮挡层（不透明主题底色）保留到当前代次
        // 首帧确认呈现才撤；加载期间不露空、不闪。空状态同底色。
        let cover = self.state.cover_visible();
        let video_rect = layout.video;
        let mut video_area = div()
            .id("video-area")
            .w(px(layout.video.size.width))
            .h(px(layout.video.size.height))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.0))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, event: &gpui::MouseDownEvent, window, cx| {
                    if event.click_count >= 2 {
                        view.toggle_fullscreen(window, cx);
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |view, _: &gpui::MouseDownEvent, window, cx| {
                    // 中键无边框：记录窗口与视频区矩形（屏幕坐标），
                    // core 决定进入/退出，平台真移动窗口。
                    let bounds = window.bounds();
                    let origin = bounds.origin;
                    let win = Rect::new(
                        f32::from(origin.x),
                        f32::from(origin.y),
                        f32::from(bounds.size.width),
                        f32::from(bounds.size.height),
                    );
                    let video = Rect::new(
                        win.x + video_rect.x,
                        win.y + video_rect.y,
                        video_rect.size.width,
                        video_rect.size.height,
                    );
                    view.dispatch(Action::ToggleBorderless { window: win, video }, cx);
                }),
            );
        if !has_media {
            video_area = video_area
                .bg(rgb(palette.bg))
                .child(
                    div()
                        .text_size(px(20.0))
                        .text_color(rgb(palette.text))
                        .child(t.empty_title.to_string()),
                )
                .child(
                    div()
                        .text_color(rgb(palette.muted))
                        .child(t.empty_hint.to_string()),
                )
                .child(
                    components::button("add-file", t.add_file.to_string(), &palette, radius, false)
                        .on_click(cx.listener(|view, _, _, cx| view.open_files(cx))),
                );
        } else if cover {
            video_area = video_area.bg(rgb(palette.bg)).child(
                div()
                    .text_color(rgb(palette.muted))
                    .child(t.loading.to_string()),
            );
            if let Some(error) = &self.state.error_message {
                video_area = video_area.child(
                    div()
                        .px(px(12.0))
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .bg(rgb(palette.surface))
                        .text_color(rgb(palette.text))
                        .child(error.clone()),
                );
            }
        } else if let Some(error) = &self.state.error_message {
            video_area = video_area.child(
                div()
                    .px(px(12.0))
                    .py(px(6.0))
                    .rounded(px(6.0))
                    .bg(rgb(palette.surface))
                    .text_color(rgb(palette.text))
                    .child(error.clone()),
            );
        } else if !self.video_layer_note.is_empty() {
            video_area = video_area.child(
                div()
                    .px(px(12.0))
                    .py(px(6.0))
                    .rounded(px(6.0))
                    .bg(rgb(palette.surface))
                    .text_color(rgb(palette.muted))
                    .child(self.video_layer_note.clone()),
            );
        }

        // 右侧播放列表。
        let playlist_height = layout
            .playlist
            .map(|rect| rect.size.height)
            .unwrap_or(window_size.height);
        let mut playlist = div()
            .flex()
            .flex_col()
            .w(px(layout.playlist_width))
            .h(px(playlist_height))
            .flex_shrink_0()
            .bg(rgb(palette.surface))
            .p(px(8.0))
            .gap(px(4.0));
        for (index, item) in self.state.playlist.items().iter().enumerate() {
            let active = self.state.playlist.current_index() == Some(index);
            let label = format!("{}{}", if active { "▶ " } else { "" }, item.display_name());
            playlist = playlist.child(
                div()
                    .id(("item", index))
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded(px(6.0))
                    .bg(rgb(if active { palette.accent } else { palette.bg }))
                    .text_color(rgb(palette.text))
                    .child(label)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.dispatch(Action::SelectItem(index), cx)
                    })),
            );
        }
        if self.state.playlist.items().is_empty() {
            playlist = playlist.child(
                div()
                    .text_color(rgb(palette.muted))
                    .child(t.playlist_empty.to_string()),
            );
        }

        // 底部工作区：进度条行 + 工具栏（换行不缩小）。
        let position = self.state.position;
        let duration = self.state.duration;
        let fraction = progress_fraction(position, duration);
        let track = layout.progress_track;
        let progress = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(PROGRESS_GAP))
            .h(px(PROGRESS_HEIGHT))
            .flex_shrink_0()
            .px(px(TOOLBAR_PADDING_X))
            .bg(rgb(palette.surface))
            .child(
                div()
                    .w(px(PROGRESS_LABEL_WIDTH))
                    .flex_shrink_0()
                    .text_size(px(12.0))
                    .text_color(rgb(palette.muted))
                    .child(format_time(position)),
            )
            .child(
                div()
                    .id("progress-track")
                    .w(px(track.size.width))
                    .flex_shrink_0()
                    .h(px(6.0))
                    .rounded(px(3.0))
                    .bg(rgb(palette.bg))
                    .child(
                        div()
                            .h_full()
                            .w(px(track.size.width * fraction))
                            .rounded(px(3.0))
                            .bg(rgb(palette.accent)),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |view, event: &gpui::MouseDownEvent, window, cx| {
                            // 点击位置换算到进度比例（轨道在窗口中的位置
                            // 由布局推导：底部工作区左 + 时间标签宽）。
                            if let Some(dur) = view.state.duration.filter(|d| *d > 0.0) {
                                // 落点换算用 core 轨道矩形同一份，不估算。
                                let _ = window;
                                let x = f32::from(event.position.x);
                                view.dispatch(Action::SeekTo(seek_seconds_at(track, x, dur)), cx);
                            }
                        }),
                    ),
            )
            .child(
                div()
                    .w(px(PROGRESS_LABEL_WIDTH))
                    .flex_shrink_0()
                    .text_size(px(12.0))
                    .text_color(rgb(palette.muted))
                    .child(format_time(duration)),
            );

        // 工具栏高度精确等于布局底部高减进度行：内容自适应高度
        // 与布局不一致是底部黑条的根，禁止再用 min_h 另算一份。
        let toolbar_height =
            layout.bottom.size.height - if show_progress { PROGRESS_HEIGHT } else { 0.0 };
        let mut toolbar = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .content_center()
            .gap(px(TOOLBAR_GAP))
            .h(px(toolbar_height.max(0.0)))
            .flex_shrink_0()
            .px(px(TOOLBAR_PADDING_X))
            .bg(rgb(palette.surface));
        for item in items {
            let id = item.id;
            if id == "volume-value" {
                toolbar = toolbar.child(
                    div()
                        .text_color(rgb(palette.muted))
                        .text_size(px(14.0))
                        .child(item.label),
                );
            } else {
                toolbar = toolbar.child(
                    components::button(id, item.label, &palette, radius, item.active).on_click(
                        cx.listener(move |view, _, window, cx| {
                            view.on_toolbar_item(id, window, cx)
                        }),
                    ),
                );
            }
        }

        let bottom = div()
            .flex()
            .flex_col()
            .w(px(layout.bottom.size.width))
            .h(px(layout.bottom.size.height))
            .flex_shrink_0()
            .bg(rgb(palette.surface))
            .when(show_progress, |el| el.child(progress))
            .child(toolbar);

        // 根节点无底色：下层底色层负责永不露空，根底色会盖住视频。
        let root = div()
            .id("root")
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .on_drop(cx.listener(|view, paths: &ExternalPaths, _, cx| {
                let paths = paths.paths().to_vec();
                if !paths.is_empty() {
                    view.dispatch(Action::OpenPaths(paths), cx);
                }
            }))
            .on_mouse_move(
                cx.listener(move |view, event: &gpui::MouseMoveEvent, window, cx| {
                    if view.state.window_mode == WindowMode::Fullscreen {
                        let size = window.bounds().size;
                        view.dispatch(
                            Action::FullscreenPointerMoved {
                                x: f32::from(event.position.x),
                                y: f32::from(event.position.y),
                                width: f32::from(size.width),
                                height: f32::from(size.height),
                                bottom_panel_height: layout.bottom.size.height,
                            },
                            cx,
                        );
                    }
                }),
            )
            .on_key_down(cx.listener(|view, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape"
                    && view.state.window_mode == WindowMode::Fullscreen
                {
                    view.toggle_fullscreen(window, cx);
                }
            }));

        if fullscreen {
            let panels = self.state.fullscreen_panels;
            root.child(video_area)
                .when(panels.bottom, |el| {
                    el.child(div().absolute().bottom(px(0.0)).left(px(0.0)).child(bottom))
                })
                .when(panels.right, |el| {
                    el.child(
                        div()
                            .absolute()
                            .top(px(0.0))
                            .bottom(px(0.0))
                            .right(px(0.0))
                            .child(playlist),
                    )
                })
        } else {
            // 左列：视频 + 底部工作区（只在视频下方）；右列播放列表满高。
            let left = div()
                .flex()
                .flex_col()
                .w(px(layout.video.size.width))
                .h_full()
                .flex_shrink_0()
                .child(video_area)
                .child(bottom);
            let middle = if self.state.playlist_open {
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h(px(0.0))
                    .child(left)
                    .child(playlist)
            } else {
                div().flex().flex_row().flex_1().min_h(px(0.0)).child(left)
            };
            root.child(top_bar)
                .child(middle)
                .when(self.menu_open, |el| {
                    el.child(
                        div()
                            .absolute()
                            .top(px(TOP_BAR_HEIGHT))
                            .left(px(8.0))
                            .child(main_menu),
                    )
                })
                .when(self.appearance_open, |el| {
                    el.child(
                        div()
                            .absolute()
                            .top(px(TOP_BAR_HEIGHT + 8.0))
                            .right(px(8.0))
                            .child(appearance_dialog),
                    )
                })
        }
    }
}
