//! GPUI 界面：顶栏、视频区、右侧播放列表、底部工作区（进度条+
//! 工具栏）、弹出面板、右键菜单、设置弹窗、媒体详情。
//!
//! 纪律（根源规则）：
//! - 界面只读 [`AppState`]、只发 [`Action`]，不直接碰 libmpv；
//!   唯一例外是进度条缩略图后台线程调 player `thumbnail_at`
//!   （第二实例，与主播放隔离，见 thumbnail 模块）。
//! - 布局只用 core `compute_layout` 一份，UI 渲染与视频层矩形
//!   共用；主题颜色只读 core `theme_colors`，与视频层底色同源。
//! - 无边框根源修复：Borderless 时布局按视频铺满
//!   （compute_layout 的 fullscreen 参数为 true）且只渲染
//!   video_area（+模态浮层），隐藏顶栏/底栏/列表；进入时窗口
//!   矩形 = 记录的视频区，布局不再二次扣减 chrome 高度，
//!   连点切换视频尺寸/位置恒定。
//! - 首帧门控：遮挡层（主题底色）保留到当前代次首帧确认呈现。
//! - 工具栏排不下换行，按钮不缩小、文字不截断、不丢按钮。

pub mod components;
mod input;
mod panels;
mod settings_ui;
mod thumbnail;

use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, ExternalPaths, FocusHandle, InteractiveElement, IntoElement, MouseButton,
    NavigationDirection, ObjectFit, ParentElement, PathPromptOptions, Render, ScrollDelta,
    StatefulInteractiveElement, Styled, StyledImage, Window, div, img, px, rgb,
};
use tmpv_core::{
    Action, AppState, Effect, Layout, Orientation, PROGRESS_GAP, PROGRESS_HEIGHT,
    PROGRESS_LABEL_WIDTH, PlaybackStatus, Rect, Size, TOOLBAR_GAP, TOOLBAR_PADDING_X,
    TOP_BAR_HEIGHT, WindowMode, compute_layout, progress_fraction, seek_seconds_at, strings,
    theme_colors, toolbar_item_width,
};

/// 效果回调：组装层注入，执行效果并把失败回灌为 Action（不吞错误）。
pub type EffectSink = Box<dyn FnMut(Vec<Effect>) -> Vec<Action>>;

/// 布局回调：core 完整布局 + 缩放 + 主题底色，组装层转交平台视频层。
pub type LayoutSink = Box<dyn FnMut(Layout, f32, u32)>;

/// 方向回调：媒体横竖变化时通知组装层更新平台最小尺寸套。
pub type OrientationSink = Box<dyn FnMut(Orientation)>;

/// 视频层状态探针：渲染线程最近错误，界面统一提示。
pub type VideoStatusProbe = Box<dyn FnMut() -> Option<String>>;

/// 无边框左拖拖动窗口回调：组装层接平台 drag_window。
pub type DragSink = Box<dyn FnMut()>;

/// 关闭软件回调：组装层接退出流程（保存设置/关播放器/关窗口）。
pub type CloseSink = Box<dyn FnMut()>;

/// 文件关联回调：组装层接平台文件关联（打开系统默认应用设置等）。
pub type FileAssocSink = Box<dyn FnMut()>;

/// 工具栏弹出面板种类（同时只开一个）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PanelKind {
    Speed,
    Volume,
    Mode,
    Subtitle,
    Audio,
    Chapter,
}

/// 右键菜单子菜单种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ContextSub {
    Subtitle,
    Audio,
    Speed,
    Mode,
    Rotate,
    Aspect,
    Crop,
    Chapter,
    Delay,
    Recent,
}

/// 设置六类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsTab {
    Appearance,
    Playback,
    Shortcuts,
    Mouse,
    Export,
    About,
}

/// 快捷键录制中：replace=Some(旧键) 为点击小框重录，
/// None 为「+」追加新绑定。
pub(crate) struct Recording {
    pub action: String,
    pub replace: Option<String>,
}

pub struct TmpvView {
    pub(crate) state: AppState,
    sink: EffectSink,
    on_layout: Option<LayoutSink>,
    last_layout: Option<(Layout, f32, u32)>,
    on_orientation: Option<OrientationSink>,
    last_orientation: Option<Orientation>,
    events: Option<Receiver<Action>>,
    video_status: Option<VideoStatusProbe>,
    /// 视频层状态说明（如实显示，不用假画面冒充已打通）。
    pub video_layer_note: String,
    on_drag: Option<DragSink>,
    on_close: Option<CloseSink>,
    on_file_assoc: Option<FileAssocSink>,
    focus_handle: Option<FocusHandle>,
    // ---- 浮层状态（纯 UI，不进 core）----
    pub(crate) menu_open: bool,
    pub(crate) panel: Option<PanelKind>,
    pub(crate) context_menu: Option<(f32, f32)>,
    pub(crate) context_sub: Option<ContextSub>,
    pub(crate) settings_open: bool,
    pub(crate) settings_tab: SettingsTab,
    pub(crate) details_open: bool,
    pub(crate) confirm_clear: bool,
    pub(crate) recent_open: bool,
    pub(crate) recording: Option<Recording>,
    // ---- 输入状态机 ----
    /// 单击判定序号：双击/拖动/打开对话框递增取消待执行单击。
    click_seq: u64,
    /// seek_forward 按下时刻与长按倍速是否已触发。
    forward_since: Option<Instant>,
    forward_long_active: bool,
    /// seek_back 按住重复的下一次触发时刻。
    back_next_repeat: Option<Instant>,
    /// 视频区左键拖动起点/上一点/是否已移动/无边框拖动是否已触发。
    drag_start: Option<(f32, f32)>,
    drag_last: Option<(f32, f32)>,
    drag_moved: bool,
    borderless_drag_fired: bool,
    /// OSD 自动清除时刻。
    osd_deadline: Option<Instant>,
    /// 进度悬停（窗口 x、目标秒数）。
    hover_progress: Option<(f32, f64)>,
    thumbnails: thumbnail::ThumbnailCache,
    /// 已解码待显示的缩略图缓存（键=路径+2秒档），避免每帧克隆字节。
    thumb_image: Option<(PathBuf, i64, std::sync::Arc<gpui::Image>)>,
    last_generation: u64,
    last_window_size: Size,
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
            on_drag: None,
            on_close: None,
            on_file_assoc: None,
            focus_handle: None,
            menu_open: false,
            panel: None,
            context_menu: None,
            context_sub: None,
            settings_open: false,
            settings_tab: SettingsTab::Appearance,
            details_open: false,
            confirm_clear: false,
            recent_open: false,
            recording: None,
            click_seq: 0,
            forward_since: None,
            forward_long_active: false,
            back_next_repeat: None,
            drag_start: None,
            drag_last: None,
            drag_moved: false,
            borderless_drag_fired: false,
            osd_deadline: None,
            hover_progress: None,
            thumbnails: thumbnail::ThumbnailCache::new(),
            thumb_image: None,
            last_generation: 0,
            last_window_size: Size::new(1240.0, 720.0),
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

    /// 无边框左拖 >4px 时调用（组装层接平台拖动窗口）。
    pub fn with_drag_sink(mut self, sink: DragSink) -> Self {
        self.on_drag = Some(sink);
        self
    }

    /// 关闭软件时调用（主菜单/右键菜单/快捷键共用）。
    pub fn with_close_sink(mut self, sink: CloseSink) -> Self {
        self.on_close = Some(sink);
        self
    }

    /// 设置页「文件关联」按钮时调用。
    pub fn with_file_assoc_sink(mut self, sink: FileAssocSink) -> Self {
        self.on_file_assoc = Some(sink);
        self
    }

    /// 启动事件轮询：libmpv 事件回灌 core，输入定时器
    /// （单击判定/长按倍速/后退重复/OSD 清除/缩略图收取）
    /// 同一 33ms 节拍驱动，不另起一堆定时器各算各的。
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
                    // 进度事件合并为最新一份，其余事件不丢。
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
                    if view.tick_timers(cx) {
                        changed = true;
                    }
                    if view.thumbnails.poll() {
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

    /// 输入定时器一拍。返回是否有状态变化需重绘。
    fn tick_timers(&mut self, cx: &mut Context<Self>) -> bool {
        let now = Instant::now();
        let mut changed = false;
        // D/→ 按住超过触发时间：长按倍速开始（不叠加 +5）。
        if let Some(since) = self.forward_since
            && !self.forward_long_active
            && now.duration_since(since)
                >= Duration::from_millis(u64::from(self.state.settings.long_press_ms))
        {
            self.forward_long_active = true;
            self.dispatch(Action::LongPressSpeedStart, cx);
            let t = strings(self.state.settings.language);
            self.show_osd(
                format!("{} {:.2}×", t.long_press_speed, self.state.long_press_speed),
                cx,
            );
            changed = true;
        }
        // A/← 按住重复 -5（按下已立即 -5，之后每 120ms 一次）。
        if let Some(next) = self.back_next_repeat
            && now >= next
        {
            self.back_next_repeat = Some(now + Duration::from_millis(120));
            self.dispatch(Action::SeekBy(-5.0), cx);
            changed = true;
        }
        // OSD 到期清除。
        if let Some(deadline) = self.osd_deadline
            && now >= deadline
        {
            self.osd_deadline = None;
            self.dispatch(Action::ShowOsd(String::new()), cx);
            changed = true;
        }
        changed
    }

    /// 单击判定延迟：280ms 内无双击/拖动才执行单击动作
    /// （默认暂停/播放）；序号变化即取消，不误触发。
    fn schedule_single_click(&mut self, cx: &mut Context<Self>) {
        self.click_seq += 1;
        let seq = self.click_seq;
        cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(280))
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                if view.click_seq == seq {
                    let action = view.state.settings.mouse_click.clone();
                    view.run_named_action(&action, window, cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn show_osd(&mut self, text: String, cx: &mut Context<Self>) {
        self.osd_deadline = Some(Instant::now() + Duration::from_millis(1600));
        self.dispatch(Action::ShowOsd(text), cx);
    }

    /// 全屏开关统一入口：状态机与 GPUI 窗口同一步切换。
    /// 无边框中不直接进全屏（先退无边框，避免窗口矩形记录错乱）。
    pub(crate) fn toggle_fullscreen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.window_mode == WindowMode::Borderless {
            let t = strings(self.state.settings.language);
            self.show_osd(t.exit_borderless.into(), cx);
            return;
        }
        self.dispatch(Action::ToggleFullscreen, cx);
        window.toggle_fullscreen();
    }

    /// 无边框开关：记录当前窗口与视频区矩形（屏幕坐标），
    /// core 决定进入/退出，平台真移动窗口。连点恒定靠 core
    /// 记录 + 布局铺满（见模块头），不在此重测已缩小的窗口。
    pub(crate) fn toggle_borderless(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.window_mode == WindowMode::Fullscreen {
            return;
        }
        let bounds = window.bounds();
        let origin = bounds.origin;
        let win = Rect::new(
            f32::from(origin.x),
            f32::from(origin.y),
            f32::from(bounds.size.width),
            f32::from(bounds.size.height),
        );
        let video = match self.last_layout {
            Some((layout, _, _)) => Rect::new(
                win.x + layout.video.x,
                win.y + layout.video.y,
                layout.video.size.width,
                layout.video.size.height,
            ),
            None => win,
        };
        self.panel = None;
        self.menu_open = false;
        self.dispatch(Action::ToggleBorderless { window: win, video }, cx);
    }

    /// Esc/退出动作：先关最上层浮层，再退全屏/无边框。
    pub(crate) fn exit_modes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.recording.is_some() {
            self.recording = None;
            cx.notify();
        } else if self.context_menu.is_some() {
            self.close_context_menu(cx);
        } else if self.confirm_clear {
            self.confirm_clear = false;
            cx.notify();
        } else if self.settings_open {
            self.settings_open = false;
            cx.notify();
        } else if self.details_open {
            self.details_open = false;
            cx.notify();
        } else if self.panel.is_some() {
            self.panel = None;
            cx.notify();
        } else if self.menu_open {
            self.menu_open = false;
            cx.notify();
        } else if self.state.window_mode == WindowMode::Fullscreen {
            self.toggle_fullscreen(window, cx);
        } else if self.state.window_mode == WindowMode::Borderless {
            self.toggle_borderless(window, cx);
        }
    }

    pub(crate) fn close_app(&mut self, cx: &mut Context<Self>) {
        if let Some(sink) = &mut self.on_close {
            sink();
        } else {
            // 未接线如实提示，不假装关闭。
            let zh = self.state.settings.language == tmpv_core::Language::Zh;
            self.show_osd(
                if zh {
                    "关闭软件未接线"
                } else {
                    "Close not wired"
                }
                .into(),
                cx,
            );
        }
    }

    pub(crate) fn file_assoc(&mut self, cx: &mut Context<Self>) {
        if let Some(sink) = &mut self.on_file_assoc {
            sink();
        } else {
            let zh = self.state.settings.language == tmpv_core::Language::Zh;
            self.show_osd(
                if zh {
                    "文件关联未接线"
                } else {
                    "File association not wired"
                }
                .into(),
                cx,
            );
        }
    }

    /// 添加文件（播放）：主菜单/快捷键/空状态共用。
    pub(crate) fn open_files(&mut self, cx: &mut Context<Self>) {
        self.click_seq += 1;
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

    /// 添加文件（只入列表不播放）：播放列表底部按钮。
    pub(crate) fn add_files(&mut self, cx: &mut Context<Self>) {
        self.click_seq += 1;
        let receiver = tmpv_platform::dialog::prompt_media_files(cx);
        cx.spawn(async move |view, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await
                && !paths.is_empty()
            {
                let _ = view.update(cx, |view, cx| {
                    view.dispatch(Action::AddPaths(paths), cx);
                });
            }
        })
        .detach();
    }

    /// 打开文件夹（扫描后播放第一项）。
    pub(crate) fn open_folder(&mut self, cx: &mut Context<Self>) {
        self.click_seq += 1;
        let receiver = tmpv_platform::dialog::prompt_folder(cx);
        cx.spawn(async move |view, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await
                && let Some(folder) = paths.into_iter().next()
            {
                let files = tmpv_platform::files::scan_folder(&folder, true);
                let _ = view.update(cx, |view, cx| {
                    if files.is_empty() {
                        let t = strings(view.state.settings.language);
                        view.show_osd(t.none.into(), cx);
                    } else {
                        view.dispatch(Action::OpenPaths(files), cx);
                    }
                });
            }
        })
        .detach();
    }

    /// 打开文件夹（扫描后只入列表）。
    pub(crate) fn add_folder(&mut self, cx: &mut Context<Self>) {
        self.click_seq += 1;
        let receiver = tmpv_platform::dialog::prompt_folder(cx);
        cx.spawn(async move |view, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await
                && let Some(folder) = paths.into_iter().next()
            {
                let files = tmpv_platform::files::scan_folder(&folder, true);
                let _ = view.update(cx, |view, cx| {
                    if files.is_empty() {
                        let t = strings(view.state.settings.language);
                        view.show_osd(t.none.into(), cx);
                    } else {
                        view.dispatch(Action::AddPaths(files), cx);
                    }
                });
            }
        })
        .detach();
    }

    /// 加载外挂字幕文件。
    pub(crate) fn load_subtitle(&mut self, cx: &mut Context<Self>) {
        self.click_seq += 1;
        let receiver = tmpv_platform::dialog::prompt_subtitle_file(cx);
        cx.spawn(async move |view, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = view.update(cx, |view, cx| {
                    view.dispatch(Action::AddSubtitle(path), cx);
                });
            }
        })
        .detach();
    }

    /// 选择背景图片（platform 对话框无图片专用入口，
    /// 直接用 GPUI 路径对话框，选完走 UpdateSettings）。
    pub(crate) fn choose_background(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择背景图片".into()),
        });
        cx.spawn(async move |view, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = view.update(cx, |view, cx| {
                    view.edit_settings(cx, |s| {
                        s.background_image = path.to_string_lossy().into_owned()
                    });
                });
            }
        })
        .detach();
    }

    /// 选择导出目录。
    pub(crate) fn choose_export_dir(&mut self, cx: &mut Context<Self>) {
        let receiver = tmpv_platform::dialog::prompt_folder(cx);
        cx.spawn(async move |view, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = view.update(cx, |view, cx| {
                    view.edit_settings(cx, |s| s.export_dir = path.to_string_lossy().into_owned());
                });
            }
        })
        .detach();
    }

    /// 组装层回灌（初始效果失败等）走同一分发入口。
    pub fn dispatch_feedback(&mut self, action: Action, cx: &mut Context<Self>) {
        self.dispatch(action, cx);
    }

    pub(crate) fn dispatch(&mut self, action: Action, cx: &mut Context<Self>) {
        let effects = self.state.reduce(action);
        if !effects.is_empty() {
            for feedback in (self.sink)(effects) {
                self.state.reduce(feedback);
            }
        }
        // 换媒体：旧缩略图/悬停失效，不显示上一文件的预览。
        if self.state.load_generation != self.last_generation {
            self.last_generation = self.state.load_generation;
            self.thumbnails.clear();
            self.thumb_image = None;
            self.hover_progress = None;
        }
        cx.notify();
    }

    /// 拖入路径展开：文件夹递归扫描、文件只收媒体类型。
    fn expand_drop(paths: Vec<PathBuf>) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for path in paths {
            if path.is_dir() {
                out.extend(tmpv_platform::files::scan_folder(&path, true));
            } else if tmpv_platform::files::is_media_path(&path) {
                out.push(path);
            }
        }
        out
    }
}

pub(crate) fn format_time(seconds: Option<f64>) -> String {
    let total = seconds.unwrap_or(0.0).max(0.0) as u64;
    if total >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            total / 3600,
            (total % 3600) / 60,
            total % 60
        )
    } else {
        format!("{:02}:{:02}", total / 60, total % 60)
    }
}

/// 工具栏按钮定义：标签先定，宽度估算与渲染共用同一份清单，
/// core 据此算换行行数，布局一次算清（不缩小、不丢按钮）。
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
        let controls = self.state.current_kind.shows_playback_controls();
        let frame = controls || self.state.current_kind == tmpv_core::MediaKind::AnimatedImage;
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
        if frame {
            items.push(ToolbarItem {
                id: "frame-back",
                label: "-1f".into(),
                active: false,
            });
            items.push(ToolbarItem {
                id: "frame-fwd",
                label: "+1f".into(),
                active: false,
            });
        }
        if controls {
            items.push(ToolbarItem {
                id: "ab",
                label: t.ab_loop.into(),
                active: self.state.ab_a.is_some(),
            });
            items.push(ToolbarItem {
                id: "mode",
                label: self.play_mode_label().into(),
                active: self.panel == Some(PanelKind::Mode),
            });
            items.push(ToolbarItem {
                id: "subtitle",
                label: t.subtitle.into(),
                active: self.panel == Some(PanelKind::Subtitle),
            });
            items.push(ToolbarItem {
                id: "audio",
                label: t.audio_track.into(),
                active: self.panel == Some(PanelKind::Audio),
            });
            if !self.state.chapters.is_empty() {
                items.push(ToolbarItem {
                    id: "chapter",
                    label: t.chapter.into(),
                    active: self.panel == Some(PanelKind::Chapter),
                });
            }
            items.push(ToolbarItem {
                id: "speed",
                label: format!("{:.2}×", self.state.effective_speed()),
                active: self.panel == Some(PanelKind::Speed),
            });
            items.push(ToolbarItem {
                id: "volume",
                label: format!(
                    "{} {:.0}",
                    if self.state.muted { "🔇" } else { "🔊" },
                    self.state.volume
                ),
                active: self.panel == Some(PanelKind::Volume),
            });
        }
        items.push(ToolbarItem {
            id: "details",
            label: t.details.into(),
            active: self.details_open,
        });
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
            "frame-back" => self.dispatch(Action::FrameStep { forward: false }, cx),
            "frame-fwd" => self.dispatch(Action::FrameStep { forward: true }, cx),
            "ab" => self.run_named_action("ab_loop", window, cx),
            "mode" => self.toggle_panel(PanelKind::Mode, cx),
            "subtitle" => self.toggle_panel(PanelKind::Subtitle, cx),
            "audio" => self.toggle_panel(PanelKind::Audio, cx),
            "chapter" => self.toggle_panel(PanelKind::Chapter, cx),
            "speed" => self.toggle_panel(PanelKind::Speed, cx),
            "volume" => self.toggle_panel(PanelKind::Volume, cx),
            "details" => {
                self.details_open = !self.details_open;
                cx.notify();
            }
            "fullscreen" => self.toggle_fullscreen(window, cx),
            _ => {}
        }
    }

    /// 键盘按下：录制捕获 > Esc > 绑定表分发。
    /// seek_forward 短按/长按、seek_back 按住重复在此状态机。
    fn on_key_down(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = input::key_name(&event.keystroke);
        if name.is_empty() {
            return;
        }
        if let Some(recording) = self.recording.take() {
            if name != "Esc" {
                let mut table =
                    tmpv_core::shortcuts::Shortcuts::parse(&self.state.settings.shortcuts);
                match &recording.replace {
                    Some(old) => {
                        let keys: Vec<String> = table
                            .bindings_for(&recording.action)
                            .iter()
                            .map(|k| if k == old { name.clone() } else { k.clone() })
                            .collect();
                        table.set_binding(&recording.action, keys);
                    }
                    None => {
                        table.add_binding(&recording.action, &name);
                    }
                }
                let encoded = table.serialize();
                self.edit_settings(cx, |s| s.shortcuts = encoded);
            }
            cx.notify();
            return;
        }
        if name == "Esc" {
            self.exit_modes(window, cx);
            return;
        }
        let table = tmpv_core::shortcuts::Shortcuts::parse(&self.state.settings.shortcuts);
        let Some(action) = table.action_for_key(&name).map(str::to_string) else {
            return;
        };
        match action.as_str() {
            "seek_forward" => {
                if !event.is_held && self.forward_since.is_none() {
                    self.forward_since = Some(Instant::now());
                    self.forward_long_active = false;
                }
                // 长按触发由轮询定时器判定（long_press_ms）。
            }
            "seek_back" => {
                if !event.is_held {
                    self.dispatch(Action::SeekBy(-5.0), cx);
                    if self.state.settings.keyboard_hint {
                        self.show_osd("-5s".into(), cx);
                    }
                    self.back_next_repeat = Some(Instant::now() + Duration::from_millis(320));
                }
            }
            "volume_up" | "volume_down" => {
                // 音量允许按住重复（系统 repeat 事件）。
                self.run_named_action(&action, window, cx);
            }
            _ => {
                if !event.is_held {
                    self.run_named_action(&action, window, cx);
                }
            }
        }
    }

    fn on_key_up(&mut self, event: &gpui::KeyUpEvent, cx: &mut Context<Self>) {
        let name = input::key_name(&event.keystroke);
        if name.is_empty() {
            return;
        }
        let table = tmpv_core::shortcuts::Shortcuts::parse(&self.state.settings.shortcuts);
        let Some(action) = table.action_for_key(&name).map(str::to_string) else {
            return;
        };
        match action.as_str() {
            "seek_forward" => {
                if self.forward_long_active {
                    // 松开恢复常规倍速，不叠加 +5。
                    self.dispatch(Action::LongPressSpeedEnd, cx);
                } else if self.forward_since.is_some() {
                    self.dispatch(Action::SeekBy(5.0), cx);
                    if self.state.settings.keyboard_hint {
                        self.show_osd("+5s".into(), cx);
                    }
                }
                self.forward_since = None;
                self.forward_long_active = false;
            }
            "seek_back" => {
                self.back_next_repeat = None;
            }
            _ => {}
        }
    }

    /// 视频区鼠标按下：左键单击判定/双击、右键菜单、中键、
    /// 侧键（GPUI MouseButton::Navigate 真支持）。
    fn video_mouse_down(
        &mut self,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pos = (f32::from(event.position.x), f32::from(event.position.y));
        match event.button {
            MouseButton::Left => {
                // 有浮层开着时点击视频区只关浮层，不误触暂停。
                if self.panel.is_some() || self.context_menu.is_some() || self.menu_open {
                    self.panel = None;
                    self.menu_open = false;
                    self.close_context_menu(cx);
                    self.click_seq += 1;
                    return;
                }
                self.drag_start = Some(pos);
                self.drag_last = Some(pos);
                self.drag_moved = false;
                self.borderless_drag_fired = false;
                if event.click_count >= 2 {
                    self.click_seq += 1;
                    let action = self.state.settings.mouse_double_click.clone();
                    self.run_named_action(&action, window, cx);
                } else {
                    self.schedule_single_click(cx);
                }
            }
            MouseButton::Right => {
                self.panel = None;
                self.menu_open = false;
                self.context_menu = Some(pos);
                self.context_sub = None;
                self.click_seq += 1;
                cx.notify();
            }
            MouseButton::Middle => {
                let action = self.state.settings.mouse_middle.clone();
                self.run_named_action(&action, window, cx);
            }
            MouseButton::Navigate(NavigationDirection::Back) => {
                let action = self.state.settings.mouse_side_back.clone();
                self.run_named_action(&action, window, cx);
            }
            MouseButton::Navigate(NavigationDirection::Forward) => {
                let action = self.state.settings.mouse_side_forward.clone();
                self.run_named_action(&action, window, cx);
            }
        }
    }

    /// 视频区拖动：无边框左拖 >4px 调 DragSink 拖窗口；
    /// 放大（zoom>1）时拖动平移画面（增量换算为 pan 分数）。
    fn video_mouse_move(
        &mut self,
        event: &gpui::MouseMoveEvent,
        video_size: Size,
        cx: &mut Context<Self>,
    ) {
        if event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let pos = (f32::from(event.position.x), f32::from(event.position.y));
        let (Some(start), Some(last)) = (self.drag_start, self.drag_last) else {
            return;
        };
        let dist = ((pos.0 - start.0).powi(2) + (pos.1 - start.1).powi(2)).sqrt();
        if dist > 4.0 {
            if !self.drag_moved {
                self.drag_moved = true;
                self.click_seq += 1; // 拖动取消单击判定
            }
            if self.state.window_mode == WindowMode::Borderless {
                if !self.borderless_drag_fired {
                    self.borderless_drag_fired = true;
                    if let Some(sink) = &mut self.on_drag {
                        sink();
                    } else {
                        let zh = self.state.settings.language == tmpv_core::Language::Zh;
                        self.show_osd(
                            if zh {
                                "拖动窗口未接线"
                            } else {
                                "Window drag not wired"
                            }
                            .into(),
                            cx,
                        );
                    }
                }
            } else if self.state.zoom > 1.01 {
                let dx = (pos.0 - last.0) as f64 / video_size.width.max(1.0) as f64;
                let dy = (pos.1 - last.1) as f64 / video_size.height.max(1.0) as f64;
                if dx != 0.0 || dy != 0.0 {
                    self.dispatch(Action::PanVideo { x: dx, y: dy }, cx);
                }
            }
        }
        self.drag_last = Some(pos);
    }

    /// 滚轮：按修饰键查设置动作（none/zoom/volume）。
    /// Ctrl+滚轮默认缩放（对角中心锚点由播放器 video-zoom
    /// 居中缩放实现，Home 恢复）；方向：上为正（Windows 实测
    /// GPUI Lines 约定），Shift 时 Windows 把量放 x 分量。
    fn video_wheel(&mut self, event: &gpui::ScrollEvent, cx: &mut Context<Self>) {
        let m = &event.modifiers;
        let action = if m.control {
            self.state.settings.wheel_ctrl.clone()
        } else if m.shift {
            self.state.settings.wheel_shift.clone()
        } else if m.alt {
            self.state.settings.wheel_alt.clone()
        } else {
            self.state.settings.wheel_plain.clone()
        };
        let amount = match event.delta {
            ScrollDelta::Lines(p) => {
                if p.y != 0.0 {
                    p.y
                } else {
                    p.x
                }
            }
            ScrollDelta::Pixels(p) => {
                let y = f32::from(p.y);
                if y != 0.0 { y } else { f32::from(p.x) }
            }
        };
        if amount == 0.0 {
            return;
        }
        let up = amount > 0.0;
        let t = strings(self.state.settings.language);
        match action.as_str() {
            "zoom" => {
                let factor = if up { 1.1 } else { 1.0 / 1.1 };
                let next = self.state.zoom * factor;
                self.dispatch(Action::SetZoom(next), cx);
                self.show_osd(format!("{} {:.0}%", t.zoom, self.state.zoom * 100.0), cx);
            }
            "volume" => {
                self.dispatch(Action::VolumeStep(if up { 5.0 } else { -5.0 }), cx);
                self.show_osd(format!("{} {:.0}", t.volume, self.state.volume), cx);
            }
            _ => {}
        }
    }
}

/// chrome 底色：有背景图时半透明让背景透出，文字仍可读；
/// 无背景图时不透明主题面色（一份规则）。
fn chrome_bg(palette: &tmpv_core::ThemeColors, has_bg: bool) -> gpui::Rgba {
    if has_bg {
        gpui::rgba((palette.surface << 8) | 0xB3)
    } else {
        rgb(palette.surface)
    }
}

impl TmpvView {
    /// 背景图条带：视频区四周的界面区域各裁一份整窗图，
    /// 拼成连续背景且绝不盖视频区（视频在下层原生图层）。
    fn background_strips(&self, layout: &Layout) -> Vec<gpui::Div> {
        let path = self.state.settings.background_image.clone();
        if path.is_empty() {
            return Vec::new();
        }
        let (w, h) = (layout.window.width, layout.window.height);
        let v = layout.video;
        let strips = [
            (0.0, 0.0, w, v.y),
            (0.0, v.y + v.size.height, w, h - v.y - v.size.height),
            (0.0, v.y, v.x, v.size.height),
            (
                v.x + v.size.width,
                v.y,
                w - v.x - v.size.width,
                v.size.height,
            ),
        ];
        strips
            .into_iter()
            .filter(|(_, _, sw, sh)| *sw > 0.0 && *sh > 0.0)
            .map(|(x, y, sw, sh)| {
                div()
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(sw))
                    .h(px(sh))
                    .overflow_hidden()
                    .child(
                        img(PathBuf::from(path.clone()))
                            .absolute()
                            .left(px(-x))
                            .top(px(-y))
                            .w(px(w))
                            .h(px(h))
                            .object_fit(ObjectFit::Cover),
                    )
            })
            .collect()
    }

    fn render_top_bar(
        &mut self,
        palette: &tmpv_core::ThemeColors,
        radius: f32,
        has_bg: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let t = strings(self.state.settings.language);
        let current_name = self
            .state
            .playlist
            .current()
            .map(|item| item.display_name())
            .unwrap_or_else(|| t.no_media_click_open.to_string());
        let resolution = self
            .state
            .media_size
            .map(|size| format!("{:.0}×{:.0}", size.width, size.height))
            .unwrap_or_default();
        // 点播放列表隐藏时路径/文件名/分辨率立即隐藏（已确认规格）；
        // 最右侧 4 按钮固定（主题/设置/播放列表/置顶）。
        let show_file_info = self.state.playlist_open;
        let mut top_bar = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.0))
            .h(px(TOP_BAR_HEIGHT))
            .flex_shrink_0()
            .px(px(12.0))
            .bg(chrome_bg(palette, has_bg))
            .child(
                components::button("menu", "≡".to_string(), palette, radius, self.menu_open)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.menu_open = !view.menu_open;
                        view.panel = None;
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
        top_bar
            .child(
                components::button(
                    "theme",
                    if self.state.dark_theme() {
                        t.night
                    } else {
                        t.day
                    }
                    .to_string(),
                    palette,
                    radius,
                    false,
                )
                .on_click(cx.listener(|view, _, _, cx| view.dispatch(Action::ToggleTheme, cx))),
            )
            .child(
                components::button(
                    "settings",
                    "⚙".to_string(),
                    palette,
                    radius,
                    self.settings_open,
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.settings_open = !view.settings_open;
                    cx.notify();
                })),
            )
            .child(
                components::button(
                    "playlist",
                    t.playlist.to_string(),
                    palette,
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
                    palette,
                    radius,
                    self.state.settings.pinned,
                )
                .on_click(cx.listener(|view, _, _, cx| view.dispatch(Action::TogglePin, cx))),
            )
    }

    fn render_video_area(
        &mut self,
        layout: &Layout,
        palette: &tmpv_core::ThemeColors,
        radius: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let t = strings(self.state.settings.language);
        let has_media = self.state.playlist.current().is_some();
        let cover = self.state.cover_visible();
        let video_size = layout.video.size;
        let mut area = div()
            .id("video-area")
            .w(px(video_size.width))
            .h(px(video_size.height))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.0))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, event: &gpui::MouseDownEvent, window, cx| {
                    view.video_mouse_down(event, window, cx)
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|view, event: &gpui::MouseDownEvent, window, cx| {
                    view.video_mouse_down(event, window, cx)
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|view, event: &gpui::MouseDownEvent, window, cx| {
                    view.video_mouse_down(event, window, cx)
                }),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|view, event: &gpui::MouseDownEvent, window, cx| {
                    view.video_mouse_down(event, window, cx)
                }),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|view, event: &gpui::MouseDownEvent, window, cx| {
                    view.video_mouse_down(event, window, cx)
                }),
            )
            .on_mouse_move(
                cx.listener(move |view, event: &gpui::MouseMoveEvent, _, cx| {
                    view.video_mouse_move(event, video_size, cx)
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|view, _, _, _| {
                    view.drag_start = None;
                    view.drag_last = None;
                }),
            )
            .on_scroll(
                cx.listener(|view, event: &gpui::ScrollEvent, _, cx| view.video_wheel(event, cx)),
            );
        if !has_media {
            area = area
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
                    components::button("add-file", t.add_file.to_string(), palette, radius, false)
                        .on_click(cx.listener(|view, _, _, cx| view.open_files(cx))),
                );
        } else if cover {
            // 首帧门控：不透明主题底色盖住，首帧呈现才撤。
            area = area.bg(rgb(palette.bg)).child(
                div()
                    .text_color(rgb(palette.muted))
                    .child(t.loading.to_string()),
            );
            if let Some(error) = &self.state.error_message {
                area = area.child(error_pill(error.clone(), palette));
            }
        } else if let Some(error) = &self.state.error_message {
            area = area.child(error_pill(error.clone(), palette));
        } else if !self.video_layer_note.is_empty() {
            area = area.child(error_pill(self.video_layer_note.clone(), palette));
        }
        area
    }

    fn render_playlist(
        &mut self,
        layout: &Layout,
        palette: &tmpv_core::ThemeColors,
        radius: f32,
        has_bg: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let t = strings(self.state.settings.language);
        let height = layout
            .playlist
            .map(|rect| rect.size.height)
            .unwrap_or(layout.window.height);
        let mut list = div()
            .id("playlist-list")
            .flex()
            .flex_col()
            .gap(px(4.0))
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .p(px(8.0));
        if self.recent_open {
            let recent = self.state.settings.recent_paths();
            if recent.is_empty() {
                list = list.child(components::muted_text(palette, t.none.into()));
            }
            for (index, path) in recent.iter().enumerate() {
                let name = std::path::Path::new(path)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.clone());
                let path = PathBuf::from(path);
                list = list.child(
                    div()
                        .id(format!("recent-{index}"))
                        .px(px(8.0))
                        .py(px(6.0))
                        .rounded(px(radius))
                        .bg(rgb(palette.bg))
                        .text_color(rgb(palette.text))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(name)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.dispatch(Action::OpenPaths(vec![path.clone()]), cx);
                        })),
                );
            }
        } else {
            if self.state.playlist.items().is_empty() {
                list = list.child(components::muted_text(palette, t.playlist_empty.into()));
            }
            for (index, item) in self.state.playlist.items().iter().enumerate() {
                let active = self.state.playlist.current_index() == Some(index);
                let label = format!("{}{}", if active { "▶ " } else { "" }, item.display_name());
                let duration = item.duration.map(|d| format_time(Some(d)));
                let mut row = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded(px(radius))
                    .bg(rgb(if active { palette.accent } else { palette.bg }))
                    .child(
                        div()
                            .id(format!("item-{index}"))
                            .flex_1()
                            .min_w(px(0.0))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_color(rgb(palette.text))
                            .child(label)
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.dispatch(Action::SelectItem(index), cx)
                            })),
                    );
                if let Some(duration) = duration {
                    row = row.child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(12.0))
                            .text_color(rgb(palette.muted))
                            .child(duration),
                    );
                }
                row = row.child(
                    components::small_button(
                        format!("item-del-{index}"),
                        "×".into(),
                        palette,
                        radius,
                        false,
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.dispatch(Action::RemoveItem(index), cx)
                    })),
                );
                list = list.child(row);
            }
        }

        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px(px(8.0))
            .pt(px(8.0))
            .child(components::body_text(
                palette,
                if self.recent_open {
                    t.recent
                } else {
                    t.playlist
                }
                .into(),
            ))
            .child(
                components::small_button(
                    "playlist-recent-toggle",
                    if self.recent_open {
                        t.playlist
                    } else {
                        t.recent
                    }
                    .into(),
                    palette,
                    radius,
                    self.recent_open,
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.recent_open = !view.recent_open;
                    cx.notify();
                })),
            );

        let bottom_bar = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(6.0))
            .p(px(8.0))
            .child(
                components::small_button(
                    "playlist-add-file",
                    t.add_file.into(),
                    palette,
                    radius,
                    false,
                )
                .on_click(cx.listener(|view, _, _, cx| view.add_files(cx))),
            )
            .child(
                components::small_button(
                    "playlist-add-folder",
                    t.add_folder.into(),
                    palette,
                    radius,
                    false,
                )
                .on_click(cx.listener(|view, _, _, cx| view.add_folder(cx))),
            )
            .child(
                components::small_button("playlist-clear", t.clear.into(), palette, radius, false)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.confirm_clear = true;
                        cx.notify();
                    })),
            )
            .when(self.recent_open, |el| {
                el.child(
                    components::small_button(
                        "recent-clear",
                        format!("{}{}", t.clear, t.recent),
                        palette,
                        radius,
                        false,
                    )
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.edit_settings(cx, |s| s.clear_recent());
                    })),
                )
            });

        div()
            .id("playlist")
            .flex()
            .flex_col()
            .w(px(layout.playlist_width))
            .h(px(height))
            .flex_shrink_0()
            .bg(chrome_bg(palette, has_bg))
            .on_drop(cx.listener(|view, paths: &ExternalPaths, _, cx| {
                let files = Self::expand_drop(paths.paths().to_vec());
                if !files.is_empty() {
                    view.dispatch(Action::AddPaths(files), cx);
                }
            }))
            .child(header)
            .child(list)
            .child(bottom_bar)
    }

    #[allow(clippy::too_many_arguments)] // 渲染参数显式传递
    fn render_bottom(
        &mut self,
        layout: &Layout,
        items: Vec<ToolbarItem>,
        show_progress: bool,
        palette: &tmpv_core::ThemeColors,
        radius: f32,
        has_bg: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let position = self.state.position;
        let duration = self.state.duration;
        let fraction = progress_fraction(position, duration);
        let track = layout.progress_track;
        // AB 区间标记（与填充同一轨道几何）。
        let ab_marker = match (self.state.ab_a, duration) {
            (Some(a), Some(dur)) if dur > 0.0 => {
                let a_frac = (a / dur).clamp(0.0, 1.0) as f32;
                let b_frac = self
                    .state
                    .ab_b
                    .map(|b| (b / dur).clamp(0.0, 1.0) as f32)
                    .unwrap_or(a_frac);
                Some(
                    div()
                        .absolute()
                        .left(px(track.size.width * a_frac))
                        .top(px(0.0))
                        .w(px((track.size.width * (b_frac - a_frac)).max(2.0)))
                        .h_full()
                        .rounded(px(3.0))
                        .bg(gpui::rgba((palette.accent << 8) | 0x66)),
                )
            }
            _ => None,
        };
        let right_label = if self.state.remaining {
            let remain = match (position, duration) {
                (Some(p), Some(d)) => (d - p).max(0.0),
                _ => 0.0,
            };
            format!("-{}", format_time(Some(remain)))
        } else {
            format_time(duration)
        };
        let progress = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(PROGRESS_GAP))
            .h(px(PROGRESS_HEIGHT))
            .flex_shrink_0()
            .px(px(TOOLBAR_PADDING_X))
            .bg(chrome_bg(palette, has_bg))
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
                    .relative()
                    .w(px(track.size.width))
                    .flex_shrink_0()
                    .h(px(6.0))
                    .rounded(px(3.0))
                    .bg(rgb(palette.bg))
                    .when_some(ab_marker, |el, marker| el.child(marker))
                    .child(
                        div()
                            .absolute()
                            .left(px(0.0))
                            .top(px(0.0))
                            .h_full()
                            .w(px(track.size.width * fraction))
                            .rounded(px(3.0))
                            .bg(rgb(palette.accent)),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |view, event: &gpui::MouseDownEvent, _, cx| {
                            if let Some(dur) = view.state.duration.filter(|d| *d > 0.0) {
                                let x = f32::from(event.position.x);
                                view.dispatch(Action::SeekTo(seek_seconds_at(track, x, dur)), cx);
                            }
                        }),
                    )
                    .on_mouse_move(
                        cx.listener(move |view, event: &gpui::MouseMoveEvent, _, cx| {
                            if let Some(dur) = view.state.duration.filter(|d| *d > 0.0) {
                                let x = f32::from(event.position.x);
                                let secs = seek_seconds_at(track, x, dur);
                                view.hover_progress = Some((x, secs));
                                // 缩略图后台生成（缓存/在途去重在模块内）。
                                if let Some(item) = view.state.playlist.current() {
                                    let path = item.path.clone();
                                    view.thumbnails.request(path, secs);
                                }
                                cx.notify();
                            }
                        }),
                    )
                    .on_hover(cx.listener(|view, hovered: &bool, _, cx| {
                        if !*hovered {
                            view.hover_progress = None;
                            cx.notify();
                        }
                    })),
            )
            .child(
                div()
                    .id("progress-remaining")
                    .w(px(PROGRESS_LABEL_WIDTH))
                    .flex_shrink_0()
                    .text_size(px(12.0))
                    .text_color(rgb(palette.muted))
                    .child(right_label)
                    .on_click(
                        cx.listener(|view, _, _, cx| view.dispatch(Action::ToggleRemaining, cx)),
                    ),
            );

        // 工具栏高度精确等于布局底部高减进度行（一份布局）。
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
            .bg(chrome_bg(palette, has_bg));
        for item in items {
            let id = item.id;
            let button = components::button(id, item.label, palette, radius, item.active).on_click(
                cx.listener(move |view, _, window, cx| view.on_toolbar_item(id, window, cx)),
            );
            // 倍速右键重置 1.00×、音量右键重置 100（已确认规格）。
            let button = match id {
                "speed" => button.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|view, _, _, cx| view.dispatch(Action::SetRegularSpeed(1.0), cx)),
                ),
                "volume" => button.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|view, _, _, cx| view.dispatch(Action::SetVolume(100.0), cx)),
                ),
                _ => button,
            };
            toolbar = toolbar.child(button);
        }

        div()
            .flex()
            .flex_col()
            .w(px(layout.bottom.size.width))
            .h(px(layout.bottom.size.height))
            .flex_shrink_0()
            .bg(chrome_bg(palette, has_bg))
            .when(show_progress, |el| el.child(progress))
            .child(toolbar)
    }

    /// 进度悬停预览：中心对齐鼠标（钳制窗口内），有缩略图
    /// 显示图+时间，生成中/失败只显示时间不放假图。
    fn render_hover_preview(
        &mut self,
        layout: &Layout,
        palette: &tmpv_core::ThemeColors,
        radius: f32,
    ) -> Option<gpui::Div> {
        let (x, secs) = self.hover_progress?;
        let width = 180.0;
        let left = (x - width / 2.0).clamp(4.0, (layout.window.width - width - 4.0).max(4.0));
        let bottom = layout.bottom.size.height + 8.0;
        let thumb = match self.state.playlist.current().map(|item| item.path.clone()) {
            Some(path) => {
                let bucket = (secs.max(0.0) / 2.0).floor() as i64;
                let cached = self
                    .thumb_image
                    .as_ref()
                    .filter(|(p, b, _)| *p == path && *b == bucket)
                    .map(|(_, _, image)| image.clone());
                match cached {
                    Some(image) => Some(image),
                    None => self
                        .thumbnails
                        .get(&path, secs)
                        .flatten()
                        .map(|bytes| bytes.to_vec())
                        .map(|bytes| {
                            let image = std::sync::Arc::new(gpui::Image::from_bytes(
                                gpui::ImageFormat::Png,
                                bytes,
                            ));
                            self.thumb_image = Some((path, bucket, image.clone()));
                            image
                        }),
                }
            }
            None => None,
        };
        let mut preview = div()
            .absolute()
            .left(px(left))
            .bottom(px(bottom))
            .w(px(width))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(4.0))
            .p(px(6.0))
            .rounded(px(radius))
            .bg(rgb(palette.surface))
            .border_1()
            .border_color(rgb(palette.muted));
        if let Some(image) = thumb {
            preview = preview.child(
                img(image)
                    .w(px(width - 12.0))
                    .h(px(96.0))
                    .object_fit(ObjectFit::Contain),
            );
        }
        preview = preview.child(
            div()
                .text_size(px(13.0))
                .text_color(rgb(palette.text))
                .child(format_time(Some(secs))),
        );
        Some(preview)
    }
}

fn error_pill(text: String, palette: &tmpv_core::ThemeColors) -> gpui::Div {
    div()
        .px(px(12.0))
        .py(px(6.0))
        .rounded(px(6.0))
        .bg(rgb(palette.surface))
        .text_color(rgb(palette.text))
        .child(text)
}

impl Render for TmpvView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 系统侧全屏状态与状态机对齐（Esc 由系统退出等情况）。
        if window.is_fullscreen() != (self.state.window_mode == WindowMode::Fullscreen) {
            let fullscreen = window.is_fullscreen();
            self.state.reduce(Action::FullscreenChanged(fullscreen));
        }
        let mode = self.state.window_mode;
        let fullscreen = mode == WindowMode::Fullscreen;
        let borderless = mode == WindowMode::Borderless;
        let orientation = self.state.orientation();
        if self.last_orientation != Some(orientation) {
            self.last_orientation = Some(orientation);
            if let Some(sink) = &mut self.on_orientation {
                sink(orientation);
            }
        }
        // 键盘焦点：根节点常驻焦点，快捷键不依赖先点画面。
        if self.focus_handle.is_none() {
            let handle = cx.focus_handle();
            window.focus(&handle, cx);
            self.focus_handle = Some(handle);
        } else if window.focused(cx).is_none()
            && let Some(handle) = &self.focus_handle
        {
            window.focus(handle, cx);
        }

        let palette = theme_colors(self.state.dark_theme(), self.state.settings.accent);
        let radius = self.state.settings.corner.radius();
        let items = self.toolbar_items();
        let item_widths: Vec<f32> = items
            .iter()
            .map(|item| toolbar_item_width(&item.label))
            .collect();
        let show_progress = self.state.current_kind.shows_playback_controls();
        let size = window.bounds().size;
        let window_size = Size::new(f32::from(size.width), f32::from(size.height));
        self.last_window_size = window_size;
        // 一份完整布局。无边框按视频铺满（fullscreen 参数 true）：
        // 布局不再扣顶栏/底栏/列表，连点视频尺寸位置恒定。
        let layout = compute_layout(
            window_size,
            fullscreen || borderless,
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
        let has_bg = !self.state.settings.background_image.is_empty() && !fullscreen && !borderless;

        let video_area = self.render_video_area(&layout, &palette, radius, cx);
        let bottom =
            self.render_bottom(&layout, items, show_progress, &palette, radius, has_bg, cx);
        let playlist = self.render_playlist(&layout, &palette, radius, has_bg, cx);
        let top_bar = self.render_top_bar(&palette, radius, has_bg, cx);

        // 根节点无底色：下层底色层负责永不露空，根底色会盖住视频。
        let mut root = div()
            .id("root")
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .on_drop(cx.listener(|view, paths: &ExternalPaths, _, cx| {
                let files = Self::expand_drop(paths.paths().to_vec());
                if !files.is_empty() {
                    view.dispatch(Action::OpenPaths(files), cx);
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
                view.on_key_down(event, window, cx)
            }))
            .on_key_up(
                cx.listener(|view, event: &gpui::KeyUpEvent, _, cx| view.on_key_up(event, cx)),
            );
        if let Some(handle) = &self.focus_handle {
            root = root.track_focus(handle);
        }

        if borderless {
            // 无边框：只渲染视频区（+模态浮层），隐藏顶栏/底栏/列表。
            root = root.child(video_area);
        } else if fullscreen {
            let panels = self.state.fullscreen_panels;
            root = root
                .child(video_area)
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
                });
        } else {
            for strip in self.background_strips(&layout) {
                root = root.child(strip);
            }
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
            root = root.child(top_bar).child(middle);
        }

        // 浮层叠放顺序：面板/菜单 < 详情/设置/确认 < 信息/OSD/预览。
        if !borderless {
            if let Some(kind) = self.panel {
                let panel = self.render_panel(kind, &layout, &palette, radius, cx);
                root = root.child(panel);
            }
            if self.menu_open {
                let menu = self.render_main_menu(&palette, radius, cx);
                root = root.child(menu);
            }
            if let Some(preview) = self.render_hover_preview(&layout, &palette, radius) {
                root = root.child(preview);
            }
        }
        if let Some(pos) = self.context_menu {
            let menu = self.render_context_menu(pos, &layout, &palette, radius, cx);
            root = root.child(menu);
        }
        if self.details_open {
            let details = self.render_details(&layout, &palette, radius, cx);
            root = root.child(details);
        }
        if self.settings_open {
            let settings = self.render_settings(&layout, &palette, radius, cx);
            root = root.child(settings);
        }
        if self.confirm_clear {
            let confirm = self.render_confirm_clear(&layout, &palette, radius, cx);
            root = root.child(confirm);
        }
        if self.state.info_overlay {
            root = root.child(self.render_info_overlay(&palette, radius));
        }
        if let Some(osd) = self.state.osd.clone() {
            root = root.child(self.render_osd(&osd, &layout, &palette, radius));
        }
        root
    }
}
