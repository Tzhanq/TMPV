//! 弹出面板与菜单：倍速合并面板、音量窄面板、模式/字幕/音轨/
//! 章节面板、右键菜单（子菜单）、主菜单、媒体详情、确认框、
//! Tab 信息叠加与 OSD。全部只读状态、只发 Action；改动走
//! core 一份状态，工具栏/菜单/快捷键处处同步。

use gpui::{
    Context, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, div, px, rgb,
};
use tmpv_core::{Action, Layout, PlayMode, Strings, ThemeColors, TrackInfo, WindowMode};

use crate::components;
use crate::input::ASPECT_OPTIONS;
use crate::{ContextSub, PanelKind, SettingsTab, TmpvView};

/// 常规/长按倍速档位（已确认规格 0.50/1.00/1.50/2.00/3.00，
/// 长按同档位表，一份清单两处用）。
pub const SPEED_OPTIONS: [f64; 5] = [0.5, 1.0, 1.5, 2.0, 3.0];
/// 自定义倍速步进。
const SPEED_STEP: f64 = 0.05;
/// 字幕/音频延迟步进（秒）。
const DELAY_STEP: f64 = 0.1;
/// 音量竖滑杆高（落点换算与渲染共用）。
const VOLUME_SLIDER_H: f32 = 120.0;

fn track_label(track: &TrackInfo, fallback: &str) -> String {
    if !track.title.trim().is_empty() {
        if track.language.trim().is_empty() {
            track.title.clone()
        } else {
            format!("{} ({})", track.title, track.language)
        }
    } else if !track.language.trim().is_empty() {
        track.language.clone()
    } else {
        format!("{fallback} {}", track.id)
    }
}

impl TmpvView {
    pub(crate) fn toggle_panel(&mut self, kind: PanelKind, cx: &mut Context<Self>) {
        self.panel = if self.panel == Some(kind) {
            None
        } else {
            Some(kind)
        };
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)] // 渲染参数（调色板/圆角/上下文）显式传递
    fn delay_row(
        &self,
        id_prefix: &'static str,
        label: &str,
        value: f64,
        palette: &ThemeColors,
        radius: f32,
        cx: &mut Context<Self>,
        subtitle: bool,
    ) -> gpui::Div {
        let apply = move |view: &mut Self, next: f64, cx: &mut Context<Self>| {
            if subtitle {
                view.dispatch(Action::SetSubtitleDelay(next), cx);
            } else {
                view.dispatch(Action::SetAudioDelay(next), cx);
            }
        };
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .child(components::muted_text(palette, label.to_string()))
            .child(
                components::small_button(
                    format!("{id_prefix}-minus"),
                    "-0.1".into(),
                    palette,
                    radius,
                    false,
                )
                .on_click(cx.listener(move |view, _, _, cx| apply(view, value - DELAY_STEP, cx))),
            )
            .child(
                components::small_button(
                    format!("{id_prefix}-value"),
                    format!("{value:+.1}s"),
                    palette,
                    radius,
                    value != 0.0,
                )
                .on_click(cx.listener(move |view, _, _, cx| apply(view, 0.0, cx))),
            )
            .child(
                components::small_button(
                    format!("{id_prefix}-plus"),
                    "+0.1".into(),
                    palette,
                    radius,
                    false,
                )
                .on_click(cx.listener(move |view, _, _, cx| apply(view, value + DELAY_STEP, cx))),
            )
    }

    #[allow(clippy::too_many_arguments)] // 同上
    pub(crate) fn speed_section(
        &self,
        id_prefix: &'static str,
        title: &str,
        current: f64,
        palette: &ThemeColors,
        radius: f32,
        cx: &mut Context<Self>,
        long_press: bool,
    ) -> gpui::Div {
        let mut presets = div().flex().flex_row().flex_wrap().gap(px(6.0));
        for (index, option) in SPEED_OPTIONS.iter().enumerate() {
            let option = *option;
            presets = presets.child(
                components::small_button(
                    format!("{id_prefix}-{index}"),
                    format!("{option:.2}×"),
                    palette,
                    radius,
                    (current - option).abs() < f64::EPSILON,
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    if long_press {
                        view.dispatch(Action::SetLongPressSpeed(option), cx);
                    } else {
                        view.dispatch(Action::SetRegularSpeed(option), cx);
                    }
                })),
            );
        }
        let step = move |view: &mut Self, delta: f64, cx: &mut Context<Self>| {
            if long_press {
                let next = view.state.long_press_speed + delta;
                view.dispatch(Action::SetLongPressSpeed(next), cx);
            } else {
                let next = view.state.regular_speed + delta;
                view.dispatch(Action::SetRegularSpeed(next), cx);
            }
        };
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(components::section_title(palette, title))
            .child(presets)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        components::small_button(
                            format!("{id_prefix}-minus"),
                            "-".into(),
                            palette,
                            radius,
                            false,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| step(view, -SPEED_STEP, cx))),
                    )
                    .child(components::body_text(palette, format!("{current:.2}×")))
                    .child(
                        components::small_button(
                            format!("{id_prefix}-plus"),
                            "+".into(),
                            palette,
                            radius,
                            false,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| step(view, SPEED_STEP, cx))),
                    ),
            )
    }

    /// 工具栏弹出面板（锚定在底部工作区上方；音量窄面板靠右，
    /// 其余靠左）。bottom_h 为布局底部高，落点换算共用。
    pub(crate) fn render_panel(
        &mut self,
        kind: PanelKind,
        layout: &Layout,
        palette: &ThemeColors,
        radius: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = tmpv_core::strings(self.state.settings.language);
        let bottom_h = layout.bottom.size.height;
        let anchor_bottom = bottom_h + 6.0;
        let element = match kind {
            PanelKind::Speed => components::panel("panel-speed", palette, radius)
                .absolute()
                .left(px(12.0))
                .bottom(px(anchor_bottom))
                .w(px(300.0))
                .child(self.speed_section(
                    "speed-regular",
                    t.regular_speed,
                    self.state.regular_speed,
                    palette,
                    radius,
                    cx,
                    false,
                ))
                .child(self.speed_section(
                    "speed-long",
                    t.long_press_speed,
                    self.state.long_press_speed,
                    palette,
                    radius,
                    cx,
                    true,
                )),
            PanelKind::Volume => {
                // 竖滑杆几何：面板 bottom=anchor_bottom、内边距 10、
                // 数字行 22、间距 6、滑杆 120、间距 6、喇叭按钮约 30。
                // 滑杆底边距窗口底 = anchor_bottom + 10 + 30 + 6。
                let slider_bottom_from_window_bottom = anchor_bottom + 46.0;
                let fraction = (self.state.volume / 100.0).clamp(0.0, 1.0) as f32;
                components::panel("panel-volume", palette, radius)
                    .absolute()
                    .right(px(12.0))
                    .bottom(px(anchor_bottom))
                    .w(px(76.0))
                    .items_center()
                    .child(
                        div()
                            .h(px(22.0))
                            .text_size(px(16.0))
                            .text_color(rgb(palette.text))
                            .child(format!("{:.0}", self.state.volume)),
                    )
                    .child(
                        components::vertical_slider(
                            "volume-slider",
                            palette,
                            VOLUME_SLIDER_H,
                            fraction,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |view, event: &gpui::MouseDownEvent, window, cx| {
                                let win_h = f32::from(window.bounds().size.height);
                                let slider_bottom = win_h - slider_bottom_from_window_bottom;
                                let y = f32::from(event.position.y);
                                let frac = ((slider_bottom - y) / VOLUME_SLIDER_H).clamp(0.0, 1.0);
                                view.dispatch(Action::SetVolume(frac as f64 * 100.0), cx);
                            }),
                        ),
                    )
                    .child(
                        components::button(
                            "volume-mute",
                            if self.state.muted { "🔇" } else { "🔊" }.to_string(),
                            palette,
                            radius,
                            self.state.muted,
                        )
                        .on_click(
                            cx.listener(|view, _, _, cx| view.dispatch(Action::ToggleMute, cx)),
                        ),
                    )
            }
            PanelKind::Mode => {
                let mut panel = components::panel("panel-mode", palette, radius)
                    .absolute()
                    .left(px(12.0))
                    .bottom(px(anchor_bottom))
                    .w(px(220.0))
                    .child(components::section_title(palette, t.play_mode));
                for (index, mode) in [
                    PlayMode::Sequential,
                    PlayMode::ListLoop,
                    PlayMode::SingleLoop,
                    PlayMode::StopAfter,
                ]
                .iter()
                .enumerate()
                {
                    let mode = *mode;
                    let label = match mode {
                        PlayMode::Sequential => t.sequential,
                        PlayMode::ListLoop => t.list_loop,
                        PlayMode::SingleLoop => t.single_loop,
                        PlayMode::StopAfter => t.stop_after,
                    };
                    panel = panel.child(
                        components::menu_item(
                            format!("mode-{index}"),
                            label.into(),
                            palette,
                            radius,
                            self.state.play_mode == mode,
                            false,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.dispatch(Action::SetPlayMode(mode), cx);
                            view.panel = None;
                            cx.notify();
                        })),
                    );
                }
                panel
            }
            PanelKind::Subtitle => {
                let mut panel = components::panel("panel-subtitle", palette, radius)
                    .absolute()
                    .left(px(12.0))
                    .bottom(px(anchor_bottom))
                    .w(px(280.0))
                    .max_h(px(layout.window.height * 0.6))
                    .overflow_y_scroll()
                    .child(components::section_title(palette, t.subtitle))
                    .child(
                        components::menu_item(
                            "sub-off",
                            t.subtitle_off.into(),
                            palette,
                            radius,
                            self.state.selected_subtitle.is_none(),
                            false,
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.dispatch(Action::SetSubtitleTrack(None), cx);
                        })),
                    );
                if self.state.subtitle_tracks.is_empty() {
                    panel = panel.child(components::muted_text(palette, t.none.into()));
                }
                for track in self.state.subtitle_tracks.clone() {
                    let id = track.id;
                    panel = panel.child(
                        components::menu_item(
                            format!("sub-{id}"),
                            track_label(&track, t.subtitle),
                            palette,
                            radius,
                            track.selected,
                            false,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.dispatch(Action::SetSubtitleTrack(Some(id)), cx);
                        })),
                    );
                }
                panel
                    .child(
                        components::button(
                            "sub-load",
                            t.load_subtitle.into(),
                            palette,
                            radius,
                            false,
                        )
                        .on_click(cx.listener(|view, _, _, cx| view.load_subtitle(cx))),
                    )
                    .child(self.delay_row(
                        "sub-delay",
                        t.subtitle_delay,
                        self.state.subtitle_delay,
                        palette,
                        radius,
                        cx,
                        true,
                    ))
            }
            PanelKind::Audio => {
                let mut panel = components::panel("panel-audio", palette, radius)
                    .absolute()
                    .left(px(12.0))
                    .bottom(px(anchor_bottom))
                    .w(px(280.0))
                    .max_h(px(layout.window.height * 0.6))
                    .overflow_y_scroll()
                    .child(components::section_title(palette, t.audio_track));
                if self.state.audio_tracks.is_empty() {
                    panel = panel.child(components::muted_text(palette, t.none.into()));
                }
                for track in self.state.audio_tracks.clone() {
                    let id = track.id;
                    panel = panel.child(
                        components::menu_item(
                            format!("audio-{id}"),
                            track_label(&track, t.audio_track),
                            palette,
                            radius,
                            track.selected,
                            false,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.dispatch(Action::SetAudioTrack(id), cx);
                        })),
                    );
                }
                panel.child(self.delay_row(
                    "audio-delay",
                    t.audio_delay,
                    self.state.audio_delay,
                    palette,
                    radius,
                    cx,
                    false,
                ))
            }
            PanelKind::Chapter => {
                let mut panel = components::panel("panel-chapter", palette, radius)
                    .absolute()
                    .left(px(12.0))
                    .bottom(px(anchor_bottom))
                    .w(px(300.0))
                    .max_h(px(layout.window.height * 0.6))
                    .overflow_y_scroll()
                    .child(components::section_title(palette, t.chapter));
                let position = self.state.position.unwrap_or(0.0);
                let chapters = self.state.chapters.clone();
                for (i, chapter) in chapters.iter().enumerate() {
                    let is_current = chapter.time <= position
                        && chapters
                            .get(i + 1)
                            .map(|next| position < next.time)
                            .unwrap_or(true);
                    let index = chapter.index;
                    let title = if chapter.title.trim().is_empty() {
                        format!("{} {}", t.chapter, index + 1)
                    } else {
                        chapter.title.clone()
                    };
                    panel = panel.child(
                        components::menu_item(
                            format!("chapter-{index}"),
                            format!("{}  {}", crate::format_time(Some(chapter.time)), title),
                            palette,
                            radius,
                            is_current,
                            false,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.dispatch(Action::SelectChapter(index), cx);
                            view.panel = None;
                            cx.notify();
                        })),
                    );
                }
                panel
            }
        };
        element.into_any_element()
    }

    /// 主菜单（≡）：添加文件/打开文件夹/设置/关于/关闭。
    pub(crate) fn render_main_menu(
        &mut self,
        palette: &ThemeColors,
        radius: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let t = tmpv_core::strings(self.state.settings.language);
        components::menu("main-menu", palette, radius)
            .absolute()
            .top(px(tmpv_core::TOP_BAR_HEIGHT))
            .left(px(8.0))
            .w(px(200.0))
            .child(
                components::menu_item("main-add", t.add_file.into(), palette, radius, false, false)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.menu_open = false;
                        view.open_files(cx);
                    })),
            )
            .child(
                components::menu_item(
                    "main-folder",
                    t.add_folder.into(),
                    palette,
                    radius,
                    false,
                    false,
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.menu_open = false;
                    view.open_folder(cx);
                })),
            )
            .child(components::menu_separator(palette))
            .child(
                components::menu_item(
                    "main-settings",
                    t.settings.into(),
                    palette,
                    radius,
                    false,
                    false,
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.menu_open = false;
                    view.settings_open = true;
                    cx.notify();
                })),
            )
            .child(
                components::menu_item("main-about", t.about.into(), palette, radius, false, false)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.menu_open = false;
                        view.settings_tab = SettingsTab::About;
                        view.settings_open = true;
                        cx.notify();
                    })),
            )
            .child(components::menu_separator(palette))
            .child(
                components::menu_item("main-close", t.close.into(), palette, radius, false, false)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.menu_open = false;
                        view.close_app(cx);
                    })),
            )
    }

    fn context_submenu_items(
        &mut self,
        sub: ContextSub,
        t: &Strings,
        palette: &ThemeColors,
        radius: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let mut menu = components::menu("context-submenu", palette, radius).w(px(240.0));
        match sub {
            ContextSub::Subtitle => {
                menu = menu.child(
                    components::menu_item(
                        "ctx-sub-off",
                        t.subtitle_off.into(),
                        palette,
                        radius,
                        self.state.selected_subtitle.is_none(),
                        false,
                    )
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.dispatch(Action::SetSubtitleTrack(None), cx);
                        view.close_context_menu(cx);
                    })),
                );
                for track in self.state.subtitle_tracks.clone() {
                    let id = track.id;
                    menu = menu.child(
                        components::menu_item(
                            format!("ctx-sub-{id}"),
                            track_label(&track, t.subtitle),
                            palette,
                            radius,
                            track.selected,
                            false,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.dispatch(Action::SetSubtitleTrack(Some(id)), cx);
                            view.close_context_menu(cx);
                        })),
                    );
                }
                menu = menu.child(
                    components::menu_item(
                        "ctx-sub-load",
                        t.load_subtitle.into(),
                        palette,
                        radius,
                        false,
                        false,
                    )
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.close_context_menu(cx);
                        view.load_subtitle(cx);
                    })),
                );
            }
            ContextSub::Audio => {
                if self.state.audio_tracks.is_empty() {
                    menu = menu.child(components::muted_text(palette, t.none.into()));
                }
                for track in self.state.audio_tracks.clone() {
                    let id = track.id;
                    menu = menu.child(
                        components::menu_item(
                            format!("ctx-audio-{id}"),
                            track_label(&track, t.audio_track),
                            palette,
                            radius,
                            track.selected,
                            false,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.dispatch(Action::SetAudioTrack(id), cx);
                            view.close_context_menu(cx);
                        })),
                    );
                }
            }
            ContextSub::Speed => {
                for (index, option) in SPEED_OPTIONS.iter().enumerate() {
                    let option = *option;
                    menu = menu.child(
                        components::menu_item(
                            format!("ctx-speed-{index}"),
                            format!("{option:.2}×"),
                            palette,
                            radius,
                            (self.state.regular_speed - option).abs() < f64::EPSILON,
                            false,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.dispatch(Action::SetRegularSpeed(option), cx);
                            view.close_context_menu(cx);
                        })),
                    );
                }
            }
            ContextSub::Mode => {
                for (index, mode) in [
                    PlayMode::Sequential,
                    PlayMode::ListLoop,
                    PlayMode::SingleLoop,
                    PlayMode::StopAfter,
                ]
                .iter()
                .enumerate()
                {
                    let mode = *mode;
                    let label = match mode {
                        PlayMode::Sequential => t.sequential,
                        PlayMode::ListLoop => t.list_loop,
                        PlayMode::SingleLoop => t.single_loop,
                        PlayMode::StopAfter => t.stop_after,
                    };
                    menu = menu.child(
                        components::menu_item(
                            format!("ctx-mode-{index}"),
                            label.into(),
                            palette,
                            radius,
                            self.state.play_mode == mode,
                            false,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.dispatch(Action::SetPlayMode(mode), cx);
                            view.close_context_menu(cx);
                        })),
                    );
                }
            }
            ContextSub::Rotate => {
                for (index, (label, degrees)) in [
                    (t.rotate_cw, 90),
                    (t.rotate_ccw, -90),
                    (t.rotate_180, 180),
                    (t.rotate_reset, 0),
                ]
                .iter()
                .enumerate()
                {
                    let degrees = *degrees;
                    menu = menu.child(
                        components::menu_item(
                            format!("ctx-rotate-{index}"),
                            (*label).into(),
                            palette,
                            radius,
                            degrees == 0 && self.state.rotation == 0,
                            false,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.dispatch(Action::RotateVideo(degrees), cx);
                            view.close_context_menu(cx);
                        })),
                    );
                }
            }
            ContextSub::Aspect | ContextSub::Crop => {
                let is_aspect = sub == ContextSub::Aspect;
                let current = if is_aspect {
                    self.state.aspect.clone()
                } else {
                    self.state.crop.clone()
                };
                for (index, option) in ASPECT_OPTIONS.iter().enumerate() {
                    let option = *option;
                    let label = if option.is_empty() {
                        if is_aspect { t.auto } else { t.none }
                    } else {
                        option
                    };
                    menu = menu.child(
                        components::menu_item(
                            format!("ctx-{}-{index}", if is_aspect { "aspect" } else { "crop" }),
                            label.into(),
                            palette,
                            radius,
                            current == option,
                            false,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if is_aspect {
                                view.dispatch(Action::SetAspect(option.into()), cx);
                            } else {
                                view.dispatch(Action::SetCrop(option.into()), cx);
                            }
                            view.close_context_menu(cx);
                        })),
                    );
                }
            }
            ContextSub::Chapter => {
                for chapter in self.state.chapters.clone() {
                    let index = chapter.index;
                    let title = if chapter.title.trim().is_empty() {
                        format!("{} {}", t.chapter, index + 1)
                    } else {
                        chapter.title.clone()
                    };
                    menu = menu.child(
                        components::menu_item(
                            format!("ctx-chapter-{index}"),
                            format!("{}  {}", crate::format_time(Some(chapter.time)), title),
                            palette,
                            radius,
                            self.state.current_chapter == Some(index),
                            false,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.dispatch(Action::SelectChapter(index), cx);
                            view.close_context_menu(cx);
                        })),
                    );
                }
            }
            ContextSub::Delay => {
                menu = menu
                    .child(self.delay_row(
                        "ctx-sub-delay",
                        t.subtitle_delay,
                        self.state.subtitle_delay,
                        palette,
                        radius,
                        cx,
                        true,
                    ))
                    .child(self.delay_row(
                        "ctx-audio-delay",
                        t.audio_delay,
                        self.state.audio_delay,
                        palette,
                        radius,
                        cx,
                        false,
                    ));
            }
            ContextSub::Recent => {
                let recent = self.state.settings.recent_paths();
                if recent.is_empty() {
                    menu = menu.child(components::muted_text(palette, t.none.into()));
                }
                for (index, path) in recent.iter().take(15).enumerate() {
                    let name = std::path::Path::new(path)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.clone());
                    let path = std::path::PathBuf::from(path);
                    menu = menu.child(
                        components::menu_item(
                            format!("ctx-recent-{index}"),
                            name,
                            palette,
                            radius,
                            false,
                            false,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.dispatch(Action::OpenPaths(vec![path.clone()]), cx);
                            view.close_context_menu(cx);
                        })),
                    );
                }
            }
        }
        menu
    }

    pub(crate) fn close_context_menu(&mut self, cx: &mut Context<Self>) {
        self.context_menu = None;
        self.context_sub = None;
        cx.notify();
    }

    /// 右键菜单全项 + 子菜单第二列。位置钳制在窗口内。
    pub(crate) fn render_context_menu(
        &mut self,
        pos: (f32, f32),
        layout: &Layout,
        palette: &ThemeColors,
        radius: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let t = tmpv_core::strings(self.state.settings.language);
        let menu_w = 220.0;
        let x = pos.0.min((layout.window.width - menu_w - 8.0).max(0.0));
        let y = pos.1.min((layout.window.height - 120.0).max(0.0));
        let playing = self.state.status == tmpv_core::PlaybackStatus::Playing;
        let fullscreen = self.state.window_mode == WindowMode::Fullscreen;
        let borderless = self.state.window_mode == WindowMode::Borderless;

        // 子菜单父项：悬停或点击打开第二列。
        let parent = |view: &mut Self,
                      id: &'static str,
                      label: &str,
                      sub: ContextSub,
                      cx: &mut Context<Self>| {
            let _ = view;
            components::menu_item(id, label.into(), palette, radius, false, true)
                .on_hover(cx.listener(move |view, hovered: &bool, _, cx| {
                    if *hovered && view.context_sub != Some(sub) {
                        view.context_sub = Some(sub);
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.context_sub = Some(sub);
                    cx.notify();
                }))
        };

        let mut menu = components::menu("main-menu", palette, radius)
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(menu_w))
            .max_h(px((layout.window.height - y - 8.0).max(80.0)))
            .overflow_y_scroll();
        menu = menu
            .child(
                components::menu_item(
                    "ctx-play",
                    if playing { t.pause } else { t.play }.into(),
                    palette,
                    radius,
                    false,
                    false,
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.dispatch(Action::TogglePlayPause, cx);
                    view.close_context_menu(cx);
                })),
            )
            .child(
                components::menu_item("ctx-prev", t.previous.into(), palette, radius, false, false)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.dispatch(Action::PreviousItem, cx);
                        view.close_context_menu(cx);
                    })),
            )
            .child(
                components::menu_item("ctx-next", t.next.into(), palette, radius, false, false)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.dispatch(Action::NextItem, cx);
                        view.close_context_menu(cx);
                    })),
            )
            .child(components::menu_separator(palette))
            .child(
                components::menu_item(
                    "ctx-copy",
                    t.copy_frame.into(),
                    palette,
                    radius,
                    false,
                    false,
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.dispatch(Action::CopyFrame, cx);
                    view.close_context_menu(cx);
                })),
            )
            .child(
                components::menu_item(
                    "ctx-export",
                    t.export_frame.into(),
                    palette,
                    radius,
                    false,
                    false,
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.dispatch(Action::ExportFrame, cx);
                    view.close_context_menu(cx);
                })),
            )
            .child(components::menu_separator(palette))
            .child(parent(
                self,
                "ctx-subtitle",
                t.subtitle,
                ContextSub::Subtitle,
                cx,
            ))
            .child(parent(
                self,
                "ctx-audio",
                t.audio_track,
                ContextSub::Audio,
                cx,
            ))
            .child(parent(self, "ctx-speed", t.speed, ContextSub::Speed, cx))
            .child(parent(self, "ctx-mode", t.play_mode, ContextSub::Mode, cx))
            .child(parent(self, "ctx-rotate", t.rotate, ContextSub::Rotate, cx))
            .child(parent(self, "ctx-aspect", t.aspect, ContextSub::Aspect, cx))
            .child(parent(self, "ctx-crop", t.crop, ContextSub::Crop, cx));
        if !self.state.chapters.is_empty() {
            menu = menu.child(parent(
                self,
                "ctx-chapter",
                t.chapter,
                ContextSub::Chapter,
                cx,
            ));
        }
        menu = menu
            .child(parent(
                self,
                "ctx-delay",
                &format!("{}/{}", t.subtitle_delay, t.audio_delay),
                ContextSub::Delay,
                cx,
            ))
            .child(components::menu_separator(palette))
            .child(
                components::menu_item(
                    "ctx-resume",
                    t.resume_playback.into(),
                    palette,
                    radius,
                    self.state.settings.resume_playback,
                    false,
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    let next = !view.state.settings.resume_playback;
                    view.edit_settings(cx, |s| s.resume_playback = next);
                    view.close_context_menu(cx);
                })),
            )
            .child(parent(self, "ctx-recent", t.recent, ContextSub::Recent, cx))
            .child(components::menu_separator(palette))
            .child(
                components::menu_item(
                    "ctx-fullscreen",
                    if fullscreen {
                        t.exit_fullscreen
                    } else {
                        t.fullscreen
                    }
                    .into(),
                    palette,
                    radius,
                    fullscreen,
                    false,
                )
                .on_click(cx.listener(|view, _, window, cx| {
                    view.close_context_menu(cx);
                    view.toggle_fullscreen(window, cx);
                })),
            )
            .child(
                components::menu_item(
                    "ctx-borderless",
                    if borderless {
                        t.exit_borderless
                    } else {
                        t.borderless
                    }
                    .into(),
                    palette,
                    radius,
                    borderless,
                    false,
                )
                .on_click(cx.listener(|view, _, window, cx| {
                    view.close_context_menu(cx);
                    view.toggle_borderless(window, cx);
                })),
            )
            .child(
                components::menu_item(
                    "ctx-details",
                    t.details.into(),
                    palette,
                    radius,
                    false,
                    false,
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.details_open = true;
                    view.close_context_menu(cx);
                })),
            )
            .child(
                components::menu_item(
                    "ctx-settings",
                    t.settings.into(),
                    palette,
                    radius,
                    false,
                    false,
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.settings_open = true;
                    view.close_context_menu(cx);
                })),
            )
            .child(
                components::menu_item("ctx-about", t.about.into(), palette, radius, false, false)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.settings_tab = SettingsTab::About;
                        view.settings_open = true;
                        view.close_context_menu(cx);
                    })),
            )
            .child(components::menu_separator(palette))
            .child(
                components::menu_item("ctx-close", t.close.into(), palette, radius, false, false)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.close_context_menu(cx);
                        view.close_app(cx);
                    })),
            );

        // 子菜单第二列：右侧放不下则放左侧。
        let mut root = div().absolute().left(px(0.0)).top(px(0.0)).child(menu);
        if let Some(sub) = self.context_sub {
            let sub_w = 240.0;
            let sub_x = if x + menu_w + 4.0 + sub_w <= layout.window.width {
                x + menu_w + 4.0
            } else {
                (x - sub_w - 4.0).max(0.0)
            };
            let items = self.context_submenu_items(sub, &t, palette, radius, cx);
            root = root.child(
                div()
                    .id("context-submenu-wrap")
                    .absolute()
                    .left(px(sub_x))
                    .top(px(y))
                    .max_h(px((layout.window.height - y - 8.0).max(80.0)))
                    .overflow_y_scroll()
                    .child(items),
            );
        }
        root
    }

    /// 媒体详情弹窗：两列键值（播放器回灌），缺失如实显示。
    pub(crate) fn render_details(
        &mut self,
        layout: &Layout,
        palette: &ThemeColors,
        radius: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let t = tmpv_core::strings(self.state.settings.language);
        let width = 640.0_f32.min((layout.window.width - 32.0).max(280.0));
        let left = ((layout.window.width - width) / 2.0).max(8.0);
        let mut body = div()
            .id("details-body")
            .flex()
            .flex_col()
            .gap(px(4.0))
            .max_h(px(layout.window.height * 0.6))
            .overflow_y_scroll();
        if self.state.details.is_empty() {
            body = body.child(components::muted_text(palette, t.none.into()));
        }
        for (key, value) in self.state.details.clone() {
            body = body.child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(12.0))
                    .child(
                        div()
                            .w(px(180.0))
                            .flex_shrink_0()
                            .text_size(px(13.0))
                            .text_color(rgb(palette.muted))
                            .child(key),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_size(px(13.0))
                            .text_color(rgb(palette.text))
                            .child(value),
                    ),
            );
        }
        components::dialog("details-dialog", palette, radius, t.details.into())
            .absolute()
            .left(px(left))
            .top(px(56.0))
            .w(px(width))
            .child(body)
            .child(
                components::button("details-close", t.close.into(), palette, radius, false)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.details_open = false;
                        cx.notify();
                    })),
            )
    }

    /// 清空播放列表确认框。
    pub(crate) fn render_confirm_clear(
        &mut self,
        layout: &Layout,
        palette: &ThemeColors,
        radius: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let t = tmpv_core::strings(self.state.settings.language);
        let width = 320.0_f32.min((layout.window.width - 32.0).max(240.0));
        let left = ((layout.window.width - width) / 2.0).max(8.0);
        components::dialog("confirm-clear", palette, radius, t.clear_playlist.into())
            .absolute()
            .left(px(left))
            .top(px(layout.window.height * 0.35))
            .w(px(width))
            .child(components::body_text(palette, t.clear_confirm.into()))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap(px(8.0))
                    .child(
                        components::button("clear-cancel", t.cancel.into(), palette, radius, false)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.confirm_clear = false;
                                cx.notify();
                            })),
                    )
                    .child(
                        components::button("clear-ok", t.clear.into(), palette, radius, true)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.confirm_clear = false;
                                view.dispatch(Action::ClearPlaylist, cx);
                            })),
                    ),
            )
    }

    /// Tab 媒体信息纯文字叠加（视频区左上，不盖满画面）。
    pub(crate) fn render_info_overlay(&self, palette: &ThemeColors, radius: f32) -> gpui::Div {
        let mut lines: Vec<String> = Vec::new();
        if let Some(item) = self.state.playlist.current() {
            lines.push(item.display_name());
        }
        if self.state.details.is_empty() {
            lines.push(format!(
                "{} / {}",
                crate::format_time(self.state.position),
                crate::format_time(self.state.duration)
            ));
            lines.push(format!(
                "{:.2}×  {:.0}",
                self.state.effective_speed(),
                self.state.volume
            ));
        } else {
            for (key, value) in self.state.details.iter().take(14) {
                lines.push(format!("{key}: {value}"));
            }
        }
        let mut overlay = div()
            .absolute()
            .left(px(12.0))
            .top(px(tmpv_core::TOP_BAR_HEIGHT + 12.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .p(px(10.0))
            .rounded(px(radius))
            .bg(rgb(palette.surface));
        for line in lines {
            overlay = overlay.child(
                div()
                    .text_size(px(13.0))
                    .text_color(rgb(palette.text))
                    .child(line),
            );
        }
        overlay
    }

    /// OSD 提示（底部工作区上方居中，定时清除见轮询）。
    pub(crate) fn render_osd(
        &self,
        text: &str,
        layout: &Layout,
        palette: &ThemeColors,
        radius: f32,
    ) -> gpui::Div {
        div()
            .absolute()
            .left(px(0.0))
            .right(px(0.0))
            .bottom(px(layout.bottom.size.height + 16.0))
            .flex()
            .flex_row()
            .justify_center()
            .child(
                div()
                    .px(px(14.0))
                    .py(px(7.0))
                    .rounded(px(radius))
                    .bg(rgb(palette.surface))
                    .border_1()
                    .border_color(rgb(palette.muted))
                    .text_size(px(15.0))
                    .text_color(rgb(palette.text))
                    .child(text.to_string()),
            )
    }
}
