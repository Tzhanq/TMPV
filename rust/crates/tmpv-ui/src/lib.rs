//! GPUI 界面骨架：顶栏、视频区、右侧播放列表、底部工具栏。
//!
//! 界面只读 [`AppState`]、只发 [`Action`]，不直接碰 libmpv；
//! 效果经回调交给组装层分发给播放器/平台层。
//! 主题：夜晚黑底 + 蓝色强调（已确认默认外观），白天为白灰。

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, ExternalPaths, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div, px, rgb,
};
use tmpv_core::{
    Action, AppState, Effect, MediaKind, PLAYLIST_WIDTH, PlaybackStatus, Rect, TOOLBAR_HEIGHT,
    TOP_BAR_HEIGHT, video_rect_with_playlist,
};

/// 效果回调：组装层注入，负责把播放类效果给 player、窗口类给 platform。
pub type EffectSink = Box<dyn FnMut(Vec<Effect>)>;

/// 视频区矩形回调：逻辑像素矩形 + 缩放因子，组装层转交平台视频层。
pub type VideoRectSink = Box<dyn FnMut(Rect, f32)>;

pub struct TmpvView {
    state: AppState,
    sink: EffectSink,
    on_video_rect: Option<VideoRectSink>,
    last_video_rect: Option<(Rect, f32)>,
    /// 视频层状态说明（如实显示，不用假画面冒充已打通）。
    pub video_layer_note: String,
}

impl TmpvView {
    pub fn new(state: AppState, sink: EffectSink, video_layer_note: String) -> Self {
        Self {
            state,
            sink,
            on_video_rect: None,
            last_video_rect: None,
            video_layer_note,
        }
    }

    pub fn with_video_rect_sink(mut self, sink: VideoRectSink) -> Self {
        self.on_video_rect = Some(sink);
        self
    }

    /// 打开系统文件对话框（platform 模块），选中后统一分发 OpenPaths：
    /// 多选进播放列表并播放第一个（core 既有逻辑）。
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

    fn dispatch(&mut self, action: Action, cx: &mut Context<Self>) {
        let effects = self.state.reduce(action);
        if !effects.is_empty() {
            (self.sink)(effects);
        }
        cx.notify();
    }
}

struct Palette {
    bg: u32,
    surface: u32,
    text: u32,
    muted: u32,
    accent: u32,
}

fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            bg: 0x000000,
            surface: 0x111418,
            text: 0xffffff,
            muted: 0x9aa4b2,
            accent: 0x3b82f6,
        }
    } else {
        Palette {
            bg: 0xf5f5f7,
            surface: 0xffffff,
            text: 0x111418,
            muted: 0x5b6472,
            accent: 0x3b82f6,
        }
    }
}

fn button(
    id: &'static str,
    label: String,
    palette: &Palette,
    active: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(6.0))
        .bg(rgb(if active {
            palette.accent
        } else {
            palette.surface
        }))
        .text_color(rgb(palette.text))
        .child(label)
}

impl Render for TmpvView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 视频区矩形走 core 统一几何与布局常量，不在 UI 写死数字。
        let size = window.bounds().size;
        let rect = video_rect_with_playlist(
            Rect::new(0.0, 0.0, f32::from(size.width), f32::from(size.height)),
            TOP_BAR_HEIGHT,
            TOOLBAR_HEIGHT,
            PLAYLIST_WIDTH,
            self.state.playlist_open,
        );
        let scale = window.scale_factor();
        if self.last_video_rect != Some((rect, scale)) {
            self.last_video_rect = Some((rect, scale));
            if let Some(sink) = &mut self.on_video_rect {
                sink(rect, scale);
            }
        }
        let palette = palette(self.state.dark_theme);
        let current_name = self
            .state
            .playlist
            .current()
            .map(|item| item.display_name())
            .unwrap_or_else(|| "未打开媒体（点击打开）".to_string());
        let kind = self.state.current_kind;
        let playing = self.state.status == PlaybackStatus::Playing;

        // 顶栏：单行，TMPV + 文件名 + 主题/播放列表开关。
        let top_bar = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.0))
            .h(px(TOP_BAR_HEIGHT))
            .px(px(12.0))
            .bg(rgb(palette.surface))
            .child(
                div()
                    .text_color(rgb(palette.text))
                    .child("TMPV".to_string()),
            )
            .child(
                div()
                    .id("open-files")
                    .flex_1()
                    .text_color(rgb(palette.muted))
                    .child(current_name)
                    .on_click(cx.listener(|view, _, _, cx| view.open_files(cx))),
            )
            .child(
                button(
                    "theme",
                    if self.state.dark_theme {
                        "夜晚"
                    } else {
                        "白天"
                    }
                    .to_string(),
                    &palette,
                    false,
                )
                .on_click(cx.listener(|view, _, _, cx| view.dispatch(Action::ToggleTheme, cx))),
            )
            .child(
                button(
                    "playlist",
                    "播放列表".to_string(),
                    &palette,
                    self.state.playlist_open,
                )
                .on_click(cx.listener(|view, _, _, cx| view.dispatch(Action::TogglePlaylist, cx))),
            );

        // 视频区：视频在下层原生图层，界面此处透明露出画面；
        // 只有视频层未打通（note 非空）时才黑底如实显示状态，不放假画面。
        let video_area = div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(8.0))
            .when(!self.video_layer_note.is_empty(), |el| {
                el.bg(rgb(0x000000))
                    .child(div().text_color(rgb(0xffffff)).child(match kind {
                        MediaKind::StillImage => "图片".to_string(),
                        MediaKind::AnimatedImage => "动图".to_string(),
                        MediaKind::Audio => "音频".to_string(),
                        _ => "视频区".to_string(),
                    }))
                    .child(
                        div()
                            .text_color(rgb(0x9aa4b2))
                            .child(self.video_layer_note.clone()),
                    )
            });

        // 右侧播放列表：满高，当前项高亮。
        let mut playlist = div()
            .flex()
            .flex_col()
            .w(px(PLAYLIST_WIDTH))
            .h_full()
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
                    .child("播放列表为空".to_string()),
            );
        }

        let middle = if self.state.playlist_open {
            div()
                .flex()
                .flex_row()
                .flex_1()
                .child(video_area)
                .child(playlist)
        } else {
            div().flex().flex_row().flex_1().child(video_area)
        };

        // 底部工具栏：只在视频区下方；静图隐藏进度/倍速（已确认照片范围）。
        let mut toolbar = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .h(px(TOOLBAR_HEIGHT))
            .px(px(12.0))
            .bg(rgb(palette.surface))
            .child(
                button("prev", "上一项".to_string(), &palette, false).on_click(
                    cx.listener(|view, _, _, cx| view.dispatch(Action::PreviousItem, cx)),
                ),
            )
            .child(
                button(
                    "play",
                    if playing { "暂停" } else { "播放" }.to_string(),
                    &palette,
                    playing,
                )
                .on_click(cx.listener(|view, _, _, cx| view.dispatch(Action::TogglePlayPause, cx))),
            )
            .child(
                button("next", "下一项".to_string(), &palette, false)
                    .on_click(cx.listener(|view, _, _, cx| view.dispatch(Action::NextItem, cx))),
            );
        if kind.shows_playback_controls() {
            toolbar = toolbar
                .child(
                    button("seek-back", "-5s".to_string(), &palette, false).on_click(
                        cx.listener(|view, _, _, cx| view.dispatch(Action::SeekBy(-5.0), cx)),
                    ),
                )
                .child(
                    button("seek-fwd", "+5s".to_string(), &palette, false).on_click(
                        cx.listener(|view, _, _, cx| view.dispatch(Action::SeekBy(5.0), cx)),
                    ),
                )
                .child(
                    button(
                        "speed",
                        format!("{:.2}×", self.state.effective_speed()),
                        &palette,
                        false,
                    )
                    .on_click(cx.listener(|view, _, _, cx| {
                        // 常规倍速档位循环：0.50/1.00/1.50/2.00/3.00（已确认规格）。
                        let options = [0.5, 1.0, 1.5, 2.0, 3.0];
                        let current = view.state.regular_speed;
                        let next = options
                            .iter()
                            .copied()
                            .find(|o| *o > current + f64::EPSILON)
                            .unwrap_or(options[0]);
                        view.dispatch(Action::SetRegularSpeed(next), cx);
                    })),
                )
                .child(
                    button("volume-down", "音量-".to_string(), &palette, false).on_click(
                        cx.listener(|view, _, _, cx| {
                            let volume = view.state.volume - 10.0;
                            view.dispatch(Action::SetVolume(volume), cx);
                        }),
                    ),
                )
                .child(
                    div()
                        .text_color(rgb(palette.muted))
                        .child(format!("{:.0}", self.state.volume)),
                )
                .child(
                    button("volume-up", "音量+".to_string(), &palette, false).on_click(
                        cx.listener(|view, _, _, cx| {
                            let volume = view.state.volume + 10.0;
                            view.dispatch(Action::SetVolume(volume), cx);
                        }),
                    ),
                );
        }
        toolbar = toolbar.child(
            button("fullscreen", "全屏".to_string(), &palette, false).on_click(cx.listener(
                |view, _, window, cx| {
                    view.dispatch(Action::ToggleFullscreen, cx);
                    window.toggle_fullscreen();
                },
            )),
        );

        // 根节点不设底色：视频区必须透明露出下层原生视频；
        // 顶栏/工具栏/播放列表各自不透明底色。
        div()
            .id("root")
            .flex()
            .flex_col()
            .size_full()
            .on_drop(cx.listener(|view, paths: &ExternalPaths, _, cx| {
                let paths = paths.paths().to_vec();
                if !paths.is_empty() {
                    view.dispatch(Action::OpenPaths(paths), cx);
                }
            }))
            .child(top_bar)
            .child(middle)
            .child(toolbar)
    }
}
