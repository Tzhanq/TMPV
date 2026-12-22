//! 输入分发：键盘（shortcuts 绑定表）与鼠标（设置里的动作名）
//! 共用同一套动作名 → 同一个执行入口。按钮/菜单/快捷键/鼠标
//! 改同一件事走同一个 core Action，不各写一份逻辑。
//!
//! seek_forward/seek_back 的按住语义（短按 +5/长按倍速、按下
//! -5 按住重复）由 lib.rs 的键盘状态机处理后才进这里；鼠标
//! 绑到这两个动作时是单击语义（立即 ±5 秒）。

use gpui::{Context, Keystroke, Window};
use tmpv_core::{Action, Strings};

use crate::{PanelKind, SettingsTab, TmpvView};

/// GPUI 按键 → core 规范化键名（修饰键顺序/命名键由 core
/// normalize_key 一份规则处理，这里只拼原始名）。
pub fn key_name(keystroke: &Keystroke) -> String {
    let m = &keystroke.modifiers;
    let mut parts: Vec<&str> = Vec::new();
    if m.control {
        parts.push("Ctrl");
    }
    if m.alt {
        parts.push("Alt");
    }
    if m.shift {
        parts.push("Shift");
    }
    if m.platform {
        parts.push("Meta");
    }
    let key = keystroke.key.as_str();
    // 纯修饰键本身不构成绑定。
    if matches!(
        key,
        "control" | "alt" | "shift" | "platform" | "meta" | "super" | "command" | "fn"
    ) {
        return String::new();
    }
    let mut name = parts.join("+");
    if !name.is_empty() {
        name.push('+');
    }
    name.push_str(key);
    tmpv_core::normalize_key(&name)
}

/// 动作名 → 界面文案（设置页列表、OSD 提示共用一份）。
pub fn action_label(name: &str, t: &Strings) -> String {
    match name {
        "play_pause" => format!("{}/{}", t.play, t.pause),
        "fullscreen" => t.fullscreen.into(),
        "seek_back" => "-5s".into(),
        "seek_forward" => "+5s".into(),
        "previous" => t.previous.into(),
        "next" => t.next.into(),
        "frame_back" => t.frame_back.into(),
        "frame_forward" => t.frame_forward.into(),
        "ab_loop" => t.ab_loop.into(),
        "play_mode" => t.play_mode.into(),
        "subtitle" => t.subtitle.into(),
        "audio_track" => t.audio_track.into(),
        "speed_panel" => t.speed.into(),
        "details" => t.details.into(),
        "volume_up" => format!("{}+", t.volume),
        "volume_down" => format!("{}-", t.volume),
        "mute" => t.mute.into(),
        "add_file" => t.add_file.into(),
        "open_folder" => t.add_folder.into(),
        "copy_frame" => t.copy_frame.into(),
        "export_frame" => t.export_frame.into(),
        "reset_zoom" => t.reset_zoom.into(),
        "info_overlay" => t.info_overlay.into(),
        "exit_fullscreen" => t.exit_fullscreen.into(),
        "borderless" => t.borderless.into(),
        "rotate_cw" => t.rotate_cw.into(),
        "rotate_ccw" => t.rotate_ccw.into(),
        "rotate_180" => t.rotate_180.into(),
        "rotate_reset" => t.rotate_reset.into(),
        "aspect" => t.aspect.into(),
        "crop" => t.crop.into(),
        "chapter" => t.chapter.into(),
        "clear_playlist" => t.clear_playlist.into(),
        "remaining" => t.remaining.into(),
        "playlist" => t.playlist.into(),
        "pin" => t.pin.into(),
        "theme" => t.theme.into(),
        "settings" => t.settings.into(),
        "about" => t.about.into(),
        "close" => t.close.into(),
        "none" => t.none.into(),
        other => other.to_string(),
    }
}

/// 画面比例/裁切循环档位（空 = 自动/不裁切，core/player 同义）。
pub const ASPECT_OPTIONS: [&str; 6] = ["", "16:9", "4:3", "21:9", "1:1", "9:16"];

fn next_option<'a>(options: &[&'a str], current: &str) -> &'a str {
    let pos = options.iter().position(|o| *o == current).unwrap_or(0);
    options[(pos + 1) % options.len()]
}

impl TmpvView {
    /// 执行一个命名动作（键盘/鼠标/菜单共用）。
    /// OSD 键盘提示：设置开启时显示动作名，同一入口统一处理。
    pub(crate) fn run_named_action(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let t = tmpv_core::strings(self.state.settings.language);
        let mut osd: Option<String> = None;
        match name {
            "none" | "" => return,
            "play_pause" => self.dispatch(Action::TogglePlayPause, cx),
            "fullscreen" => self.toggle_fullscreen(window, cx),
            "seek_back" => self.dispatch(Action::SeekBy(-5.0), cx),
            "seek_forward" => self.dispatch(Action::SeekBy(5.0), cx),
            "previous" => self.dispatch(Action::PreviousItem, cx),
            "next" => self.dispatch(Action::NextItem, cx),
            "frame_back" => self.dispatch(Action::FrameStep { forward: false }, cx),
            "frame_forward" => self.dispatch(Action::FrameStep { forward: true }, cx),
            "ab_loop" => {
                self.dispatch(Action::CycleAB, cx);
                osd = Some(match (self.state.ab_a, self.state.ab_b) {
                    (Some(_), Some(_)) => t.ab_set_b.into(),
                    (Some(_), None) => t.ab_set_a.into(),
                    _ => t.ab_cleared.into(),
                });
            }
            "play_mode" => {
                self.dispatch(Action::CyclePlayMode, cx);
                osd = Some(self.play_mode_label().into());
            }
            "subtitle" => self.toggle_panel(PanelKind::Subtitle, cx),
            "audio_track" => self.toggle_panel(PanelKind::Audio, cx),
            "speed_panel" => self.toggle_panel(PanelKind::Speed, cx),
            "details" => {
                self.details_open = !self.details_open;
                cx.notify();
            }
            "volume_up" => {
                self.dispatch(Action::VolumeStep(10.0), cx);
                osd = Some(format!("{} {:.0}", t.volume, self.state.volume));
            }
            "volume_down" => {
                self.dispatch(Action::VolumeStep(-10.0), cx);
                osd = Some(format!("{} {:.0}", t.volume, self.state.volume));
            }
            "mute" => {
                self.dispatch(Action::ToggleMute, cx);
                osd = Some(if self.state.muted { t.mute } else { t.unmute }.into());
            }
            "add_file" => self.open_files(cx),
            "open_folder" => self.open_folder(cx),
            "copy_frame" => self.dispatch(Action::CopyFrame, cx),
            "export_frame" => self.dispatch(Action::ExportFrame, cx),
            "reset_zoom" => self.dispatch(Action::ResetZoom, cx),
            "info_overlay" => self.dispatch(Action::ToggleInfoOverlay, cx),
            "exit_fullscreen" => self.exit_modes(window, cx),
            "borderless" => self.toggle_borderless(window, cx),
            "rotate_cw" => self.dispatch(Action::RotateVideo(90), cx),
            "rotate_ccw" => self.dispatch(Action::RotateVideo(-90), cx),
            "rotate_180" => self.dispatch(Action::RotateVideo(180), cx),
            "rotate_reset" => self.dispatch(Action::RotateVideo(0), cx),
            "aspect" => {
                let next = next_option(&ASPECT_OPTIONS, &self.state.aspect).to_string();
                osd = Some(format!(
                    "{} {}",
                    t.aspect,
                    if next.is_empty() { t.auto } else { &next }
                ));
                self.dispatch(Action::SetAspect(next), cx);
            }
            "crop" => {
                let next = next_option(&ASPECT_OPTIONS, &self.state.crop).to_string();
                osd = Some(format!(
                    "{} {}",
                    t.crop,
                    if next.is_empty() { t.none } else { &next }
                ));
                self.dispatch(Action::SetCrop(next), cx);
            }
            "chapter" => {
                if !self.state.chapters.is_empty() {
                    self.toggle_panel(PanelKind::Chapter, cx);
                }
            }
            "clear_playlist" => {
                self.confirm_clear = true;
                cx.notify();
            }
            "remaining" => self.dispatch(Action::ToggleRemaining, cx),
            "playlist" => self.dispatch(Action::TogglePlaylist, cx),
            "pin" => self.dispatch(Action::TogglePin, cx),
            "theme" => self.dispatch(Action::ToggleTheme, cx),
            "settings" => {
                self.settings_open = true;
                cx.notify();
            }
            "about" => {
                self.settings_tab = SettingsTab::About;
                self.settings_open = true;
                cx.notify();
            }
            "close" => self.close_app(cx),
            _ => return,
        }
        // 具体数值/状态 OSD（AB/模式/音量/比例等）始终显示；
        // 纯动作名提示才受键盘提示开关控制。
        if let Some(text) = osd {
            self.show_osd(text, cx);
        } else if self.state.settings.keyboard_hint {
            self.show_osd(action_label(name, &t), cx);
        }
    }

    /// 播放模式文案（工具栏/面板/OSD 共用一份）。
    pub(crate) fn play_mode_label(&self) -> &'static str {
        let t = tmpv_core::strings(self.state.settings.language);
        match self.state.play_mode {
            tmpv_core::PlayMode::Sequential => t.sequential,
            tmpv_core::PlayMode::ListLoop => t.list_loop,
            tmpv_core::PlayMode::SingleLoop => t.single_loop,
            tmpv_core::PlayMode::StopAfter => t.stop_after,
        }
    }
}
