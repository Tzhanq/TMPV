//! 设置弹窗：六类左导航（外观/播放/快捷键/鼠标/导出/关于）。
//! 改动即走 UpdateSettings/Action 一份设置、立即生效并持久化
//! （core 发 PersistSettings），不做草稿与真实状态两份数据。

use gpui::{
    Context, InteractiveElement, MouseButton, ParentElement, StatefulInteractiveElement, Styled,
    div, px, rgb,
};
use tmpv_core::{
    ACCENT_PRESETS, CornerStyle, ExportFormat, Language, Layout, PlayMode, Settings, Strings,
    ThemeColors, ThemeMode,
};

use crate::components;
use crate::input::action_label;
use crate::{Recording, SettingsTab, TmpvView};

/// 鼠标动作循环选项（动作名与快捷键同一套）。
const MOUSE_ACTIONS: [&str; 8] = [
    "play_pause",
    "fullscreen",
    "borderless",
    "previous",
    "next",
    "mute",
    "details",
    "none",
];
/// 滚轮动作循环选项（settings 编码：none/zoom/volume）。
const WHEEL_ACTIONS: [&str; 3] = ["none", "zoom", "volume"];

fn cycle<'a>(options: &[&'a str], current: &str) -> &'a str {
    let pos = options.iter().position(|o| *o == current).unwrap_or(0);
    options[(pos + 1) % options.len()]
}

impl TmpvView {
    /// 设置改动统一入口：克隆当前设置、改字段、整份同步。
    pub(crate) fn edit_settings(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Settings),
    ) {
        let mut settings = self.state.settings.clone();
        edit(&mut settings);
        self.dispatch(tmpv_core::Action::UpdateSettings(Box::new(settings)), cx);
    }

    #[allow(clippy::too_many_arguments)] // 渲染参数显式传递
    fn switch_row(
        &self,
        id: &'static str,
        label: &str,
        on: bool,
        palette: &ThemeColors,
        radius: f32,
        cx: &mut Context<Self>,
        apply: impl Fn(&mut Settings, bool) + 'static,
    ) -> gpui::Div {
        components::setting_row(palette, label).child(
            components::switch(id, palette, radius, on).on_click(cx.listener(
                move |view, _, _, cx| {
                    view.edit_settings(cx, |s| apply(s, !on));
                },
            )),
        )
    }

    #[allow(clippy::too_many_arguments)] // 渲染参数显式传递
    fn choice_row<T: Copy + PartialEq + 'static>(
        &self,
        id_prefix: &'static str,
        label: &str,
        options: &[(T, String)],
        current: T,
        palette: &ThemeColors,
        radius: f32,
        cx: &mut Context<Self>,
        apply: impl Fn(&mut Settings, T) + Clone + 'static,
    ) -> gpui::Div {
        let mut row = div().flex().flex_row().flex_wrap().gap(px(6.0));
        for (index, (value, text)) in options.iter().enumerate() {
            let value = *value;
            let apply = apply.clone();
            row = row.child(
                components::small_button(
                    format!("{id_prefix}-{index}"),
                    text.clone(),
                    palette,
                    radius,
                    value == current,
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.edit_settings(cx, |s| apply(s, value));
                })),
            );
        }
        components::setting_row(palette, label).child(row)
    }

    fn appearance_tab(
        &mut self,
        dialog_left: f32,
        t: &Strings,
        palette: &ThemeColors,
        radius: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let s = self.state.settings.clone();
        // 透明度滑杆几何：弹窗 p16 + 导航 140 + gap12 +
        // 标签 150 + gap12 = 滑杆左缘（与渲染结构一份公式）。
        let slider_x = dialog_left + 16.0 + 140.0 + 12.0 + 150.0 + 12.0;
        let slider_w = 220.0;
        let mut accent_row = div().flex().flex_row().gap(px(8.0));
        for (index, accent) in ACCENT_PRESETS.iter().enumerate() {
            let accent = *accent;
            accent_row = accent_row.child(
                div()
                    .id(("accent", index))
                    .w(px(28.0))
                    .h(px(28.0))
                    .flex_shrink_0()
                    .rounded(px(radius))
                    .bg(rgb(accent))
                    .border_2()
                    .border_color(rgb(if s.accent == accent {
                        palette.text
                    } else {
                        palette.surface
                    }))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.edit_settings(cx, |st| st.accent = accent);
                    })),
            );
        }
        let bg_label = if s.background_image.is_empty() {
            t.none.to_string()
        } else {
            s.background_image.clone()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(self.choice_row(
                "theme",
                t.theme,
                &[
                    (ThemeMode::Dark, t.night.into()),
                    (ThemeMode::Light, t.day.into()),
                    (ThemeMode::System, t.system_theme.into()),
                ],
                s.theme,
                palette,
                radius,
                cx,
                |st, v| st.theme = v,
            ))
            .child(self.choice_row(
                "language",
                t.language,
                &[
                    (Language::Zh, "中文".into()),
                    (Language::En, "English".into()),
                ],
                s.language,
                palette,
                radius,
                cx,
                |st, v| st.language = v,
            ))
            .child(components::setting_row(palette, t.accent).child(accent_row))
            .child(self.choice_row(
                "corner",
                t.corner,
                &[
                    (CornerStyle::Rounded, t.rounded.into()),
                    (CornerStyle::Square, t.square.into()),
                ],
                s.corner,
                palette,
                radius,
                cx,
                |st, v| st.corner = v,
            ))
            .child(
                components::setting_row(palette, t.opacity)
                    .child(
                        components::slider(
                            "opacity-slider",
                            palette,
                            slider_w,
                            (s.opacity / 100.0) as f32,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |view, event: &gpui::MouseDownEvent, _, cx| {
                                let x = f32::from(event.position.x);
                                let frac = ((x - slider_x) / slider_w).clamp(0.0, 1.0);
                                view.edit_settings(cx, |st| {
                                    st.opacity = (frac as f64 * 100.0).round()
                                });
                            }),
                        ),
                    )
                    .child(components::body_text(palette, format!("{:.0}%", s.opacity))),
            )
            .child(
                components::setting_row(palette, t.background_image)
                    .child(
                        div()
                            .id("settings-content")
                            .flex_1()
                            .min_w(px(0.0))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(13.0))
                            .text_color(rgb(palette.muted))
                            .child(bg_label),
                    )
                    .child(
                        components::small_button(
                            "bg-choose",
                            t.choose_image.into(),
                            palette,
                            radius,
                            false,
                        )
                        .on_click(cx.listener(|view, _, _, cx| view.choose_background(cx))),
                    )
                    .child(
                        components::small_button(
                            "bg-clear",
                            t.clear_image.into(),
                            palette,
                            radius,
                            false,
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.edit_settings(cx, |st| st.background_image.clear());
                        })),
                    ),
            )
            .child(self.choice_row(
                "window-pos",
                t.window_position,
                &[
                    (false, t.center_window.into()),
                    (true, t.restore_window.into()),
                ],
                s.restore_window,
                palette,
                radius,
                cx,
                |st, v| st.restore_window = v,
            ))
    }

    fn playback_tab(
        &mut self,
        t: &Strings,
        palette: &ThemeColors,
        radius: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let s = self.state.settings.clone();
        let audio_label = if s.audio_device.is_empty() {
            t.default_device.to_string()
        } else {
            s.audio_device.clone()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(self.speed_section(
                "set-speed-regular",
                t.regular_speed,
                self.state.regular_speed,
                palette,
                radius,
                cx,
                false,
            ))
            .child(self.speed_section(
                "set-speed-long",
                t.long_press_speed,
                self.state.long_press_speed,
                palette,
                radius,
                cx,
                true,
            ))
            .child(
                components::setting_row(palette, t.long_press_ms)
                    .child(
                        components::small_button(
                            "lpms-minus",
                            "-50".into(),
                            palette,
                            radius,
                            false,
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.edit_settings(cx, |st| {
                                st.long_press_ms = st.long_press_ms.saturating_sub(50)
                            });
                        })),
                    )
                    .child(components::body_text(
                        palette,
                        format!("{} ms", s.long_press_ms),
                    ))
                    .child(
                        components::small_button("lpms-plus", "+50".into(), palette, radius, false)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.edit_settings(cx, |st| st.long_press_ms += 50);
                            })),
                    ),
            )
            .child(self.choice_row(
                "play-mode",
                t.play_mode,
                &[
                    (PlayMode::Sequential, t.sequential.into()),
                    (PlayMode::ListLoop, t.list_loop.into()),
                    (PlayMode::SingleLoop, t.single_loop.into()),
                    (PlayMode::StopAfter, t.stop_after.into()),
                ],
                s.play_mode,
                palette,
                radius,
                cx,
                |st, v| st.play_mode = v,
            ))
            .child(self.choice_row(
                "open-mode",
                t.open_mode,
                &[
                    (false, t.single_window.into()),
                    (true, t.multi_window.into()),
                ],
                s.multi_window,
                palette,
                radius,
                cx,
                |st, v| st.multi_window = v,
            ))
            .child(self.switch_row(
                "sw-kbd-hint",
                t.keyboard_hint,
                s.keyboard_hint,
                palette,
                radius,
                cx,
                |st, v| st.keyboard_hint = v,
            ))
            .child(self.switch_row(
                "sw-resume",
                t.resume_playback,
                s.resume_playback,
                palette,
                radius,
                cx,
                |st, v| st.resume_playback = v,
            ))
            .child(self.switch_row(
                "sw-recent",
                t.recent_playback,
                s.recent_enabled,
                palette,
                radius,
                cx,
                |st, v| st.recent_enabled = v,
            ))
            .child(self.switch_row(
                "sw-same-sub",
                t.same_name_subtitle,
                s.same_name_subtitle,
                palette,
                radius,
                cx,
                |st, v| st.same_name_subtitle = v,
            ))
            .child(self.switch_row(
                "sw-sleep",
                t.prevent_sleep,
                s.prevent_sleep,
                palette,
                radius,
                cx,
                |st, v| st.prevent_sleep = v,
            ))
            .child(self.switch_row(
                "sw-media-keys",
                t.media_keys,
                s.media_keys,
                palette,
                radius,
                cx,
                |st, v| st.media_keys = v,
            ))
            .child(
                // 无设备列表接口进 UI（player 有列表但 UI 不持有
                // Player 实例）：显示当前值 + 自动，不编造设备。
                components::setting_row(palette, t.audio_device)
                    .child(components::muted_text(palette, audio_label))
                    .child(
                        components::small_button(
                            "audio-auto",
                            t.auto.into(),
                            palette,
                            radius,
                            s.audio_device.is_empty(),
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.edit_settings(cx, |st| st.audio_device.clear());
                        })),
                    ),
            )
            .child(
                components::setting_row(palette, t.file_association).child(
                    components::small_button(
                        "file-assoc",
                        t.file_association.into(),
                        palette,
                        radius,
                        false,
                    )
                    .on_click(cx.listener(|view, _, _, cx| view.file_assoc(cx))),
                ),
            )
    }

    fn shortcuts_tab(
        &mut self,
        t: &Strings,
        palette: &ThemeColors,
        radius: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let shortcuts = tmpv_core::shortcuts::Shortcuts::parse(&self.state.settings.shortcuts);
        let conflict_keys: Vec<String> = shortcuts
            .conflicts()
            .into_iter()
            .map(|(key, _)| key)
            .collect();
        let mut body = div().flex().flex_col().gap(px(8.0));
        if let Some(recording) = &self.recording {
            body = body.child(
                div()
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(radius))
                    .bg(rgb(palette.accent))
                    .text_color(rgb(palette.text))
                    .child(format!(
                        "{}: {}",
                        action_label(&recording.action, t),
                        t.press_key
                    )),
            );
        }
        if !conflict_keys.is_empty() {
            body = body.child(
                div()
                    .text_size(px(13.0))
                    .text_color(rgb(0xe5484d))
                    .child(format!("{}: {}", t.conflict, conflict_keys.join(", "))),
            );
        }
        for (action, keys) in shortcuts.entries() {
            let action = action.clone();
            let mut row = div().flex().flex_row().items_center().gap(px(6.0)).child(
                div()
                    .w(px(150.0))
                    .flex_shrink_0()
                    .text_size(px(14.0))
                    .text_color(rgb(palette.text))
                    .child(action_label(&action, t)),
            );
            for key in keys {
                let key = key.clone();
                let conflict = conflict_keys.contains(&key);
                let recording_this = self
                    .recording
                    .as_ref()
                    .map(|r| r.action == action && r.replace.as_deref() == Some(key.as_str()))
                    .unwrap_or(false);
                let action_for_chip = action.clone();
                let key_for_chip = key.clone();
                row = row.child(
                    div()
                        .id(format!("bind-{action}-{key}"))
                        .px(px(7.0))
                        .py(px(3.0))
                        .text_size(px(13.0))
                        .whitespace_nowrap()
                        .flex_shrink_0()
                        .rounded(px(radius))
                        .bg(rgb(if recording_this {
                            palette.accent
                        } else {
                            palette.bg
                        }))
                        .text_color(rgb(if conflict { 0xe5484d } else { palette.text }))
                        .child(key.clone())
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.recording = Some(Recording {
                                action: action_for_chip.clone(),
                                replace: Some(key_for_chip.clone()),
                            });
                            cx.notify();
                        })),
                );
                let action_for_del = action.clone();
                let key_for_del = key.clone();
                row = row.child(
                    components::small_button(
                        format!("bind-del-{action}-{key}"),
                        "×".into(),
                        palette,
                        radius,
                        false,
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        let mut table =
                            tmpv_core::shortcuts::Shortcuts::parse(&view.state.settings.shortcuts);
                        table.remove_binding(&action_for_del, &key_for_del);
                        let encoded = table.serialize();
                        view.edit_settings(cx, |st| st.shortcuts = encoded);
                    })),
                );
            }
            let action_for_add = action.clone();
            row = row.child(
                components::small_button(
                    format!("bind-add-{action}"),
                    "+".into(),
                    palette,
                    radius,
                    false,
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.recording = Some(Recording {
                        action: action_for_add.clone(),
                        replace: None,
                    });
                    cx.notify();
                })),
            );
            body = body.child(row);
        }
        body.child(
            components::button(
                "bind-restore",
                t.restore_defaults.into(),
                palette,
                radius,
                false,
            )
            .on_click(cx.listener(|view, _, _, cx| {
                view.recording = None;
                view.edit_settings(cx, |st| {
                    st.shortcuts = tmpv_core::default_shortcuts_string()
                });
            })),
        )
    }

    #[allow(clippy::too_many_arguments)] // 渲染参数显式传递
    fn mouse_row(
        &self,
        id: &'static str,
        label: &str,
        current: &str,
        wheel: bool,
        t: &Strings,
        palette: &ThemeColors,
        radius: f32,
        cx: &mut Context<Self>,
        apply: impl Fn(&mut Settings, String) + 'static,
    ) -> gpui::Div {
        let display = if wheel {
            match current {
                "zoom" => t.wheel_zoom.to_string(),
                "volume" => t.wheel_volume.to_string(),
                _ => t.none.to_string(),
            }
        } else {
            action_label(current, t)
        };
        let current = current.to_string();
        components::setting_row(palette, label).child(
            components::small_button(id, format!("{display} ▾"), palette, radius, false).on_click(
                cx.listener(move |view, _, _, cx| {
                    let next = if wheel {
                        cycle(&WHEEL_ACTIONS, &current)
                    } else {
                        cycle(&MOUSE_ACTIONS, &current)
                    }
                    .to_string();
                    view.edit_settings(cx, |st| apply(st, next));
                }),
            ),
        )
    }

    fn mouse_tab(
        &mut self,
        t: &Strings,
        palette: &ThemeColors,
        radius: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let s = self.state.settings.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(self.mouse_row(
                "mouse-click",
                t.mouse_click,
                &s.mouse_click,
                false,
                t,
                palette,
                radius,
                cx,
                |st, v| st.mouse_click = v,
            ))
            .child(self.mouse_row(
                "mouse-double",
                t.mouse_double_click,
                &s.mouse_double_click,
                false,
                t,
                palette,
                radius,
                cx,
                |st, v| st.mouse_double_click = v,
            ))
            .child(self.mouse_row(
                "mouse-middle",
                t.mouse_middle,
                &s.mouse_middle,
                false,
                t,
                palette,
                radius,
                cx,
                |st, v| st.mouse_middle = v,
            ))
            // GPUI MouseButton 有 Navigate(Back/Forward)，侧键真接。
            .child(self.mouse_row(
                "mouse-side-back",
                t.mouse_side_back,
                &s.mouse_side_back,
                false,
                t,
                palette,
                radius,
                cx,
                |st, v| st.mouse_side_back = v,
            ))
            .child(self.mouse_row(
                "mouse-side-forward",
                t.mouse_side_forward,
                &s.mouse_side_forward,
                false,
                t,
                palette,
                radius,
                cx,
                |st, v| st.mouse_side_forward = v,
            ))
            .child(self.mouse_row(
                "wheel-plain",
                t.wheel_plain,
                &s.wheel_plain,
                true,
                t,
                palette,
                radius,
                cx,
                |st, v| st.wheel_plain = v,
            ))
            .child(self.mouse_row(
                "wheel-ctrl",
                t.wheel_ctrl,
                &s.wheel_ctrl,
                true,
                t,
                palette,
                radius,
                cx,
                |st, v| st.wheel_ctrl = v,
            ))
            .child(self.mouse_row(
                "wheel-shift",
                t.wheel_shift,
                &s.wheel_shift,
                true,
                t,
                palette,
                radius,
                cx,
                |st, v| st.wheel_shift = v,
            ))
            .child(self.mouse_row(
                "wheel-alt",
                t.wheel_alt,
                &s.wheel_alt,
                true,
                t,
                palette,
                radius,
                cx,
                |st, v| st.wheel_alt = v,
            ))
    }

    fn export_tab(
        &mut self,
        t: &Strings,
        palette: &ThemeColors,
        radius: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let s = self.state.settings.clone();
        let dir_label = if s.export_dir.is_empty() {
            t.auto.to_string()
        } else {
            s.export_dir.clone()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                components::setting_row(palette, t.export_dir)
                    .child(
                        div()
                            .id("settings-content")
                            .flex_1()
                            .min_w(px(0.0))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(13.0))
                            .text_color(rgb(palette.muted))
                            .child(dir_label),
                    )
                    .child(
                        components::small_button(
                            "export-choose",
                            t.add_folder.into(),
                            palette,
                            radius,
                            false,
                        )
                        .on_click(cx.listener(|view, _, _, cx| view.choose_export_dir(cx))),
                    )
                    .child(
                        components::small_button(
                            "export-clear",
                            t.clear.into(),
                            palette,
                            radius,
                            false,
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.edit_settings(cx, |st| st.export_dir.clear());
                        })),
                    ),
            )
            .child(self.choice_row(
                "export-format",
                t.export_format,
                &[
                    (ExportFormat::Png, "PNG".into()),
                    (ExportFormat::Jpg, "JPG".into()),
                ],
                s.export_format,
                palette,
                radius,
                cx,
                |st, v| st.export_format = v,
            ))
    }

    fn about_tab(&self, t: &Strings, palette: &ThemeColors) -> gpui::Div {
        let caps = tmpv_platform::current_capabilities();
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(px(28.0))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(rgb(palette.text))
                    .child("TMPV".to_string()),
            )
            .child(components::body_text(
                palette,
                format!("{} {}", t.version, env!("CARGO_PKG_VERSION")),
            ))
            .child(components::body_text(palette, t.based_on_mpv.into()))
            .child(components::body_text(palette, t.about_intro.into()))
            .child(components::muted_text(
                palette,
                format!("{}: {}", caps.platform, caps.video_backend),
            ))
            .child(components::muted_text(palette, caps.verified.into()));
        if !self.video_layer_note.is_empty() {
            body = body.child(components::muted_text(
                palette,
                self.video_layer_note.clone(),
            ));
        }
        body
    }

    /// 设置弹窗：左导航六类 + 右内容（滚动），改动即生效。
    pub(crate) fn render_settings(
        &mut self,
        layout: &Layout,
        palette: &ThemeColors,
        radius: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let t = tmpv_core::strings(self.state.settings.language);
        let width = 760.0_f32.min((layout.window.width - 24.0).max(320.0));
        let height = 560.0_f32.min((layout.window.height - 72.0).max(300.0));
        let left = ((layout.window.width - width) / 2.0).max(8.0);
        let top = ((layout.window.height - height) / 2.0).max(8.0);

        let tabs = [
            (SettingsTab::Appearance, t.settings_appearance),
            (SettingsTab::Playback, t.settings_playback),
            (SettingsTab::Shortcuts, t.settings_shortcuts),
            (SettingsTab::Mouse, t.settings_mouse),
            (SettingsTab::Export, t.settings_export),
            (SettingsTab::About, t.settings_about),
        ];
        let mut nav = div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .w(px(140.0))
            .flex_shrink_0();
        for (index, (tab, label)) in tabs.iter().enumerate() {
            let tab = *tab;
            nav = nav.child(
                components::menu_item(
                    format!("settings-nav-{index}"),
                    (*label).into(),
                    palette,
                    radius,
                    self.settings_tab == tab,
                    false,
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.settings_tab = tab;
                    view.recording = None;
                    cx.notify();
                })),
            );
        }

        let content = match self.settings_tab {
            SettingsTab::Appearance => self.appearance_tab(left, &t, palette, radius, cx),
            SettingsTab::Playback => self.playback_tab(&t, palette, radius, cx),
            SettingsTab::Shortcuts => self.shortcuts_tab(&t, palette, radius, cx),
            SettingsTab::Mouse => self.mouse_tab(&t, palette, radius, cx),
            SettingsTab::Export => self.export_tab(&t, palette, radius, cx),
            SettingsTab::About => self.about_tab(&t, palette),
        };

        div()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .h(px(height))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .p(px(16.0))
            .rounded(px(radius))
            .bg(rgb(palette.surface))
            .border_1()
            .border_color(rgb(palette.muted))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(18.0))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(palette.text))
                            .child(t.settings.to_string()),
                    )
                    .child(
                        components::button(
                            "settings-close",
                            t.close.into(),
                            palette,
                            radius,
                            false,
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.settings_open = false;
                            view.recording = None;
                            cx.notify();
                        })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(12.0))
                    .flex_1()
                    .min_h(px(0.0))
                    .child(nav)
                    .child(
                        div()
                            .id("settings-content")
                            .flex_1()
                            .min_w(px(0.0))
                            .min_h(px(0.0))
                            .overflow_y_scroll()
                            .child(content),
                    ),
            )
    }
}
