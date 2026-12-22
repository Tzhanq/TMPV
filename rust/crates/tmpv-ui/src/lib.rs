//! GPUI 界面骨架：顶栏、视频区、右侧播放列表、底部工具栏。
//!
//! 界面只读 [`AppState`]、只发 [`Action`]，不直接碰 libmpv；
//! 效果经回调交给组装层分发给播放器/平台层。
//! 主题：夜晚黑底 + 蓝色强调（已确认默认外观），白天为白灰。

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, ExternalPaths, InteractiveElement, IntoElement, MouseButton, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div, px, rgb,
};
use tmpv_core::{
    Action, AppState, Effect, Orientation, PlaybackStatus, Rect, Size, TOOLBAR_HEIGHT,
    TOP_BAR_HEIGHT, WindowMode, playlist_width_for_window, toolbar_scale_for_window,
    video_rect_with_playlist,
};

/// 效果回调：组装层注入，负责把播放类效果给 player、窗口类给 platform。
pub type EffectSink = Box<dyn FnMut(Vec<Effect>)>;

/// 视频区矩形回调：逻辑像素矩形 + 缩放因子，组装层转交平台视频层。
pub type VideoRectSink = Box<dyn FnMut(Rect, f32)>;

/// 媒体尺寸探针：组装层注入，查播放器当前媒体宽高（逻辑像素）。
pub type MediaSizeProbe = Box<dyn FnMut() -> Option<Size>>;

/// 方向回调：媒体横竖变化时通知组装层更新平台最小尺寸套。
pub type OrientationSink = Box<dyn FnMut(Orientation)>;

pub struct TmpvView {
    state: AppState,
    sink: EffectSink,
    on_video_rect: Option<VideoRectSink>,
    last_video_rect: Option<(Rect, f32)>,
    media_size_probe: Option<MediaSizeProbe>,
    on_orientation: Option<OrientationSink>,
    last_orientation: Option<Orientation>,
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
            media_size_probe: None,
            on_orientation: None,
            last_orientation: None,
            video_layer_note,
        }
    }

    pub fn with_video_rect_sink(mut self, sink: VideoRectSink) -> Self {
        self.on_video_rect = Some(sink);
        self
    }

    pub fn with_media_size_probe(mut self, probe: MediaSizeProbe) -> Self {
        self.media_size_probe = Some(probe);
        self
    }

    pub fn with_orientation_sink(mut self, sink: OrientationSink) -> Self {
        self.on_orientation = Some(sink);
        self
    }

    /// 全屏开关统一入口：状态机与 GPUI 窗口同一步切换，不各写一份。
    fn toggle_fullscreen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(Action::ToggleFullscreen, cx);
        window.toggle_fullscreen();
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
    button_scaled(id, label, palette, active, 1.0)
}

/// 等比挤压按钮：小窗口字号/内边距同比例缩小，文字完整不截断。
fn button_scaled(
    id: &'static str,
    label: String,
    palette: &Palette,
    active: bool,
    scale: f32,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .px(px(10.0 * scale))
        .py(px(6.0 * scale))
        .text_size(px(14.0 * scale))
        .whitespace_nowrap()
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
        // 系统侧全屏状态与状态机对齐（Esc 由系统退出等情况）。
        if window.is_fullscreen() != (self.state.window_mode == WindowMode::Fullscreen) {
            let fullscreen = window.is_fullscreen();
            self.state.reduce(Action::FullscreenChanged(fullscreen));
        }
        let fullscreen = self.state.window_mode == WindowMode::Fullscreen;
        // 媒体尺寸探针：尺寸未知且有媒体时查一次，查到回灌 core。
        if self.state.media_size.is_none()
            && self.state.playlist.current().is_some()
            && let Some(probe) = &mut self.media_size_probe
            && let Some(size) = probe()
        {
            self.state.reduce(Action::MediaSizeKnown(size));
        }
        let orientation = self.state.orientation();
        if self.last_orientation != Some(orientation) {
            self.last_orientation = Some(orientation);
            if let Some(sink) = &mut self.on_orientation {
                sink(orientation);
            }
        }
        // 视频区矩形走 core 统一几何与布局常量，不在 UI 写死数字。
        // 全屏视频铺满全窗口；面板弹出盖在上面，视频不缩不动。
        let size = window.bounds().size;
        let window_rect = Rect::new(0.0, 0.0, f32::from(size.width), f32::from(size.height));
        // 播放列表宽随窗口等比缩放，UI 渲染与视频矩形共用同一值。
        let playlist_width = playlist_width_for_window(window_rect.size.width);
        let rect = if fullscreen {
            window_rect
        } else {
            video_rect_with_playlist(
                window_rect,
                TOP_BAR_HEIGHT,
                TOOLBAR_HEIGHT,
                playlist_width,
                self.state.playlist_open,
            )
        };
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
                    .min_w(px(0.0))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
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

        // 视频区透明规则：只有已有媒体且视频层就绪时才透明露出下层画面；
        // 空状态/视频层未就绪一律不透明黑底，任何时候不透出桌面。
        let has_media = self.state.playlist.current().is_some();
        let video_transparent = has_media && self.video_layer_note.is_empty();
        let mut video_area = div()
            .id("video-area")
            .flex_1()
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
            );
        if !video_transparent {
            video_area = video_area.bg(rgb(0x000000));
            if !has_media {
                // 空状态照旧版：暂无播放内容 + 拖入提示 + 添加文件按钮。
                video_area = video_area
                    .child(
                        div()
                            .text_size(px(20.0))
                            .text_color(rgb(0xffffff))
                            .child("暂无播放内容".to_string()),
                    )
                    .child(
                        div()
                            .text_color(rgb(0x9aa4b2))
                            .child("将视频文件或文件夹拖入窗口，或点击下方按钮添加".to_string()),
                    )
                    .child(
                        button("add-file", "添加文件".to_string(), &palette, false)
                            .on_click(cx.listener(|view, _, _, cx| view.open_files(cx))),
                    );
            } else {
                video_area = video_area.child(
                    div()
                        .text_color(rgb(0x9aa4b2))
                        .child(self.video_layer_note.clone()),
                );
            }
        }

        // 右侧播放列表：满高，当前项高亮。
        let mut playlist = div()
            .flex()
            .flex_col()
            .w(px(playlist_width))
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

        // 底部工具栏：只在视频区下方；静图隐藏进度/倍速（已确认照片范围）。
        // 小窗口工具栏等比挤压：字号/间距/内边距同比例，按钮不丢、文字不截。
        let tb_scale = toolbar_scale_for_window(window_rect.size.width);
        let mut toolbar = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0 * tb_scale))
            .h(px(TOOLBAR_HEIGHT))
            .px(px(12.0 * tb_scale))
            .bg(rgb(palette.surface))
            .child(
                button_scaled("prev", "上一项".to_string(), &palette, false, tb_scale).on_click(
                    cx.listener(|view, _, _, cx| view.dispatch(Action::PreviousItem, cx)),
                ),
            )
            .child(
                button_scaled(
                    "play",
                    if playing { "暂停" } else { "播放" }.to_string(),
                    &palette,
                    playing,
                    tb_scale,
                )
                .on_click(cx.listener(|view, _, _, cx| view.dispatch(Action::TogglePlayPause, cx))),
            )
            .child(
                button_scaled("next", "下一项".to_string(), &palette, false, tb_scale)
                    .on_click(cx.listener(|view, _, _, cx| view.dispatch(Action::NextItem, cx))),
            );
        if kind.shows_playback_controls() {
            toolbar = toolbar
                .child(
                    button_scaled("seek-back", "-5s".to_string(), &palette, false, tb_scale)
                        .on_click(
                            cx.listener(|view, _, _, cx| view.dispatch(Action::SeekBy(-5.0), cx)),
                        ),
                )
                .child(
                    button_scaled("seek-fwd", "+5s".to_string(), &palette, false, tb_scale)
                        .on_click(
                            cx.listener(|view, _, _, cx| view.dispatch(Action::SeekBy(5.0), cx)),
                        ),
                )
                .child(
                    button_scaled(
                        "speed",
                        format!("{:.2}×", self.state.effective_speed()),
                        &palette,
                        false,
                        tb_scale,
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
                    button_scaled(
                        "volume-down",
                        "音量-".to_string(),
                        &palette,
                        false,
                        tb_scale,
                    )
                    .on_click(cx.listener(|view, _, _, cx| {
                        let volume = view.state.volume - 10.0;
                        view.dispatch(Action::SetVolume(volume), cx);
                    })),
                )
                .child(
                    div()
                        .text_color(rgb(palette.muted))
                        .text_size(px(14.0 * tb_scale))
                        .child(format!("{:.0}", self.state.volume)),
                )
                .child(
                    button_scaled("volume-up", "音量+".to_string(), &palette, false, tb_scale)
                        .on_click(cx.listener(|view, _, _, cx| {
                            let volume = view.state.volume + 10.0;
                            view.dispatch(Action::SetVolume(volume), cx);
                        })),
                );
        }
        toolbar = toolbar.child(
            button_scaled(
                "fullscreen",
                if fullscreen { "退出全屏" } else { "全屏" }.to_string(),
                &palette,
                fullscreen,
                tb_scale,
            )
            .on_click(cx.listener(|view, _, window, cx| view.toggle_fullscreen(window, cx))),
        );

        // 根节点绝不能有不透明底色：它会整窗盖住下层视频
        // （黑主题黑屏、白主题白屏的根因）。不透明由各区域自己负责：
        // 顶栏/工具栏/播放列表自带底色，视频区无媒体时黑底、
        // 有媒体且视频层就绪时透明露出下层画面，与主题无关。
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
                cx.listener(|view, event: &gpui::MouseMoveEvent, window, cx| {
                    if view.state.window_mode == WindowMode::Fullscreen {
                        let size = window.bounds().size;
                        view.dispatch(
                            Action::FullscreenPointerMoved {
                                x: f32::from(event.position.x),
                                y: f32::from(event.position.y),
                                width: f32::from(size.width),
                                height: f32::from(size.height),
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
            // 真全屏：只显示视频铺满；底部工作区/播放列表按 core
            // 边缘状态绝对定位盖在视频上，视频矩形不变。
            let panels = self.state.fullscreen_panels;
            root.child(video_area)
                .when(panels.bottom, |el| {
                    el.child(
                        div()
                            .absolute()
                            .bottom(px(0.0))
                            .left(px(0.0))
                            .right(px(0.0))
                            .child(toolbar),
                    )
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
            root.child(top_bar).child(middle).child(toolbar)
        }
    }
}
