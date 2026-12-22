//! 组装入口：接线 core / player / platform / ui，不堆业务逻辑。
//!
//! 用法：tmpv [媒体文件或文件夹...]
//! 无显示环境冒烟：tmpv --smoke（只验证 libmpv 创建与版本，不开窗口）
//! 开发日志：TMPV_DEBUG_LOG=1（默认关，错误走界面统一提示）
//!
//! 组装层职责（完整版）：
//! - 拦截平台/查询类效果（QueryTracks/QueryDetails/SetOpacity/
//!   SetPreventSleep/CopyFrame/ExportFrame），其余交播放器；
//!   失败一律回灌 `EffectFailed`，不静默、不假装生效。
//! - 事件泵：libmpv 事件 → Action 回灌 core；章节/字幕轨/音轨/
//!   轨道列表变化时在泵线程查询播放器回灌 `PlayerTracks`。
//! - 设置全字段同步、窗口恢复、最近播放/续播、同名字幕、
//!   命令行文件/文件夹、多窗口（见各函数注释与诚实标注）。

// 正式版（release）不弹控制台窗口；debug 保留控制台方便看日志。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use gpui::{
    App, AppContext, AsyncApp, Bounds, QuitMode, TaskExt, TitlebarOptions,
    WindowBackgroundAppearance, WindowBounds, WindowOptions, point, px, size,
};
use tmpv_core::{
    Action, AppState, Effect, MediaKind, Orientation, Settings, Size, min_window_size,
};
use tmpv_platform::system;
use tmpv_player::{Player, PlayerEvent};
use tmpv_ui::TmpvView;

/// 多窗口上限：命令行一次给几百个文件时不一次开几百个窗口/播放器，
/// 超出部分并入最后一个窗口的播放列表。
const MAX_WINDOWS: usize = 8;
/// 续播位置周期保存间隔（秒）。
const RESUME_SAVE_INTERVAL: Duration = Duration::from_secs(5);
/// 防休眠申请失败后的重试冷却，避免探针每 33ms 重复申请刷屏。
const PREVENT_SLEEP_RETRY: Duration = Duration::from_secs(5);
/// 同名字幕扩展名（组装层自动 sub-add 用）。
const SUBTITLE_EXTENSIONS: [&str; 5] = ["srt", "ass", "ssa", "vtt", "sub"];

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // 锁中毒说明持锁线程 panic 过；组装层继续用内层数据，
    // 不让一次 panic 把整个应用拖死。
    mutex.lock().unwrap_or_else(|err| err.into_inner())
}

/// 全进程共享的设置镜像：组装层是 recent/resume_positions/
/// window_* 字段的写入方（core 无对应 Action），其余字段以
/// core 的 PersistSettings 为准。事件泵线程也要写续播位置，
/// 故用 Arc<Mutex<>> 而非 Rc<RefCell<>>；所有设置文件写入
/// 都持此锁串行化，避免多线程/多窗口同写临时文件互相踩。
struct SharedSettings(Mutex<Settings>);

impl SharedSettings {
    fn snapshot(&self) -> Settings {
        lock(&self.0).clone()
    }

    /// 持锁状态下原子写设置文件（调用方已持锁，保证串行）。
    fn save_locked(settings: &Settings) -> Result<(), String> {
        tmpv_platform::settings_file::save(&settings.serialize())
    }
}

/// 防休眠全局登记：多窗口共用一份，任一窗口正在播放且开启
/// 防休眠就持有，全部释放才真正释放。只在 UI 线程调用
/// （Windows SetThreadExecutionState 按线程生效，开/关须同线程）。
#[derive(Default)]
struct PreventSleepRegistry {
    wanting: RefCell<HashSet<usize>>,
    applied: Cell<Option<bool>>,
    failed: RefCell<Option<(bool, Instant, String)>>,
}

impl PreventSleepRegistry {
    /// 更新某窗口的意愿并按需申请/释放；失败返回错误说明
    /// （冷却期内重复调用只回同一错误，不重复申请）。
    fn update(&self, window_id: usize, want: bool) -> Option<String> {
        if want {
            self.wanting.borrow_mut().insert(window_id);
        } else {
            self.wanting.borrow_mut().remove(&window_id);
        }
        let desired = !self.wanting.borrow().is_empty();
        if self.applied.get() == Some(desired) {
            return None;
        }
        if !desired && self.applied.get().is_none() {
            // 从未申请过，无需释放（也避免不支持的平台启动即报错）。
            self.applied.set(Some(false));
            return None;
        }
        if let Some((failed_desired, at, message)) = &*self.failed.borrow()
            && *failed_desired == desired
            && at.elapsed() < PREVENT_SLEEP_RETRY
        {
            return Some(message.clone());
        }
        match system::set_prevent_sleep(desired) {
            Ok(()) => {
                self.applied.set(Some(desired));
                *self.failed.borrow_mut() = None;
                None
            }
            Err(message) => {
                *self.failed.borrow_mut() = Some((desired, Instant::now(), message.clone()));
                Some(message)
            }
        }
    }
}

/// 一次加载待办：文件真正 Loaded 后才执行的续播跳转/同名字幕，
/// 按代次匹配，旧代次待办直接丢弃不串到新文件。
struct PendingLoad {
    generation: u64,
    resume_position: Option<f64>,
    subtitle: Option<PathBuf>,
}

/// 单窗口组装上下文：每窗口独立 state/player/事件泵，
/// 设置镜像与防休眠登记全进程共享。
///
/// 播放器用 `Arc<Mutex<Player>>`：UI 线程分发效果、事件泵线程
/// 查询轨道/详情/执行续播跳转都要碰播放器，Mutex 串行化这两方。
/// 渲染线程不走此锁（平台视频层持 RenderHandle 直读 libmpv，
/// client API 本就允许跨线程属性/命令调用），故不破坏渲染借用。
struct Assembly {
    window_id: usize,
    player: Option<Arc<Mutex<Player>>>,
    settings: Arc<SharedSettings>,
    prevent_sleep: Rc<PreventSleepRegistry>,
    /// 当前加载代次（事件泵据此标注事件，旧代次 core 丢弃）。
    generation: Arc<AtomicU64>,
    /// 实际播放中（只由事件泵按 pause/Loaded/Ended 更新，不猜）。
    playing: Arc<AtomicBool>,
    /// 设置里的防休眠意愿（与 playing 相与才是真申请）。
    prevent_wanted: AtomicBool,
    current_path: Arc<Mutex<Option<PathBuf>>>,
    pending_load: Arc<Mutex<Option<PendingLoad>>>,
    /// 已自动加载同名字幕的代次（防设置开关来回拨重复 sub-add）。
    subtitle_added_generation: Arc<AtomicU64>,
    hwnd: Cell<Option<isize>>,
    scale: Cell<f32>,
    /// 布局回调记录的窗口尺寸（逻辑像素），持久化时并入设置。
    /// 窗口位置无 UI/平台回调可读（见 persist_settings 诚实标注）。
    last_window_size: Cell<Option<(f64, f64)>>,
    /// core 上次已知的 recent/resume 值：PersistSettings 带回的值
    /// 与之相同说明 core 没动过、组装层的新增要保留；不同说明
    /// 用户在界面清过/改过，以 core 为准不复活旧记录。
    last_core_recent: RefCell<String>,
    last_core_resume: RefCell<String>,
    close_requested: Cell<bool>,
}

impl Assembly {
    fn with_player<T>(&self, f: impl FnOnce(&Player) -> T) -> Option<T> {
        self.player.as_ref().map(|player| f(&lock(player)))
    }

    /// UI 线程周期维护（视频状态探针每 33ms 调用）：防休眠随
    /// 播放状态申请/释放。返回需要界面显示的错误（无则 None）。
    fn housekeeping(&self) -> Option<String> {
        let want =
            self.prevent_wanted.load(Ordering::SeqCst) && self.playing.load(Ordering::SeqCst);
        self.prevent_sleep.update(self.window_id, want)
    }

    /// 关闭前落盘：当前续播位置 + 窗口尺寸。失败经通道回灌提示
    /// 并打日志（退出在即，界面未必来得及显示，不假装已保存）。
    fn flush_on_close(&self, feedback_tx: &Sender<Action>) {
        if self.close_requested.replace(true) {
            return;
        }
        let position = self
            .with_player(|p| p.get_property_double("time-pos"))
            .flatten();
        let duration = self
            .with_player(|p| p.get_property_double("duration"))
            .flatten();
        if let Some(message) =
            save_resume_position(&self.settings, &self.current_path, position, duration)
        {
            eprintln!("{message}");
            let _ = feedback_tx.send(Action::EffectFailed { message });
        }
        if let Some((width, height)) = self.last_window_size.get() {
            let mut mirror = lock(&self.settings.0);
            mirror.window_w = width;
            mirror.window_h = height;
            if let Err(message) = SharedSettings::save_locked(&mirror) {
                eprintln!("窗口尺寸保存失败：{message}");
            }
        }
    }
}

enum PlanBounds {
    /// 恢复上次窗口位置尺寸（settings.restore_window 开启且有记录）。
    Restore { x: f64, y: f64, w: f64, h: f64 },
    /// 默认居中；多窗口时逐个错开避免完全重叠。
    Centered { offset: f32 },
}

/// 一个待打开窗口的全部组装产物。
struct WindowPlan {
    state: AppState,
    initial_effects: Vec<Effect>,
    initial_feedback: Vec<Action>,
    assembly: Rc<Assembly>,
    event_rx: Receiver<Action>,
    feedback_tx: Sender<Action>,
    bounds: PlanBounds,
    note: String,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--smoke") {
        smoke();
        return;
    }

    let caps = tmpv_platform::current_capabilities();
    let note = format!("视频层：{}（{}）", caps.video_backend, caps.verified);

    // 设置载入：损坏 fail-closed 回默认并提示（不带病运行）。
    let mut startup_warnings: Vec<String> = Vec::new();
    let settings = match tmpv_platform::settings_file::load() {
        Ok(Some(text)) => match Settings::parse(&text) {
            Ok(settings) => settings,
            Err(err) => {
                startup_warnings.push(format!("设置损坏已回默认：{err}"));
                Settings::default()
            }
        },
        Ok(None) => Settings::default(),
        Err(err) => {
            startup_warnings.push(format!("{err}，已回默认设置"));
            Settings::default()
        }
    };
    let shared_settings = Arc::new(SharedSettings(Mutex::new(settings.clone())));
    let prevent_sleep = Rc::new(PreventSleepRegistry::default());

    // 命令行：文件原样、文件夹递归扫描媒体（排序去重由平台层保证）。
    let (paths, expand_warnings) = expand_paths(&args);
    startup_warnings.extend(expand_warnings);

    // 多窗口：开启时每个文件一个窗口（独立 state/player/事件泵，
    // 同进程）；关闭时全部进一个窗口的播放列表。诚实边界：
    // multi_window 只影响启动时命令行多文件；应用内打开文件仍进
    // 当前窗口（core 无开新窗口效果、UI 无对应回调），二次启动
    // 进程也不合并（平台层无单实例 IPC）。
    let groups = group_paths(paths, settings.multi_window);

    let mut plans: Vec<WindowPlan> = Vec::new();
    for (index, group) in groups.into_iter().enumerate() {
        let warnings = if index == 0 {
            std::mem::take(&mut startup_warnings)
        } else {
            Vec::new()
        };
        plans.push(make_window_plan(
            index,
            group,
            &shared_settings,
            &prevent_sleep,
            &note,
            warnings,
        ));
    }

    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            let async_app = cx.to_async();
            for plan in plans {
                open_plan_window(cx, &async_app, plan);
            }
            cx.activate(true);
        });
}

/// 组装一个窗口：独立播放器/事件泵/状态，设置全字段同步到
/// 初始效果，初始文件等视频层 attach 完再由窗口构建时分发
/// （vo=libmpv 必须先建渲染上下文再 loadfile，否则只有声音）。
fn make_window_plan(
    window_id: usize,
    paths: Vec<PathBuf>,
    shared_settings: &Arc<SharedSettings>,
    prevent_sleep: &Rc<PreventSleepRegistry>,
    note: &str,
    warnings: Vec<String>,
) -> WindowPlan {
    let mut initial_feedback: Vec<Action> = warnings
        .into_iter()
        .map(|message| Action::EffectFailed { message })
        .collect();

    let mut state = AppState::default();
    state.apply_settings(shared_settings.snapshot());
    let settings = state.settings.clone();

    // 播放器创建失败不阻塞界面：如实提示，界面仍可打开。
    let player = match Player::new() {
        Ok(player) => Some(Arc::new(Mutex::new(player))),
        Err(err) => {
            initial_feedback.push(Action::EffectFailed {
                message: format!("libmpv 初始化失败：{err}"),
            });
            None
        }
    };

    let (feedback_tx, event_rx) = channel::<Action>();
    let assembly = Rc::new(Assembly {
        window_id,
        player: player.clone(),
        settings: Arc::clone(shared_settings),
        prevent_sleep: Rc::clone(prevent_sleep),
        generation: Arc::new(AtomicU64::new(0)),
        playing: Arc::new(AtomicBool::new(false)),
        prevent_wanted: AtomicBool::new(settings.prevent_sleep),
        current_path: Arc::new(Mutex::new(None)),
        pending_load: Arc::new(Mutex::new(None)),
        subtitle_added_generation: Arc::new(AtomicU64::new(0)),
        hwnd: Cell::new(None),
        scale: Cell::new(1.0),
        last_window_size: Cell::new(None),
        last_core_recent: RefCell::new(settings.recent.clone()),
        last_core_resume: RefCell::new(settings.resume_positions.clone()),
        close_requested: Cell::new(false),
    });

    // 播放器级设置同步：硬解（Windows）、同名字幕改组装层手动
    // sub-add（关 mpv 自动加载防同一字幕加载两遍）、音频设备
    // （空 = auto 系统默认）。失败逐项回灌，不吞。
    if let Some(player) = &player {
        let player = lock(player);
        #[cfg(target_os = "windows")]
        if let Err(err) = player.set_property_string("hwdec", "d3d11va") {
            initial_feedback.push(Action::EffectFailed {
                message: format!("hwdec 设置失败（将软解）：{err}"),
            });
        }
        if let Err(err) = player.set_property_string("sub-auto", "no") {
            initial_feedback.push(Action::EffectFailed {
                message: format!("同名字幕自动加载设置失败：{err}"),
            });
        }
        let device = if settings.audio_device.trim().is_empty() {
            "auto"
        } else {
            settings.audio_device.trim()
        };
        if let Err(err) = player.set_audio_device(device) {
            initial_feedback.push(Action::EffectFailed {
                message: format!("音频设备设置失败（{device}）：{err}"),
            });
        }
        // 事件泵：libmpv 事件 → Action 通道 → UI 回灌 core。
        match player.event_pump() {
            Ok(pump) => spawn_event_pump(pump, feedback_tx.clone(), &assembly),
            Err(err) => initial_feedback.push(Action::EffectFailed {
                message: format!("事件泵创建失败（进度/状态不回灌）：{err}"),
            }),
        }
    }

    // 设置全字段同步到初始效果：音量/倍速/透明度/防休眠意愿/
    // 置顶；导出目录空 = 导出时动态取桌面（不写死、不预检）；
    // 媒体键平台层无 API（无 SMTC/媒体键接口），settings 仅
    // 存储、组装层无法接线，不假装生效（见交付报告诚实项）。
    let mut initial_effects = vec![
        Effect::SetVolume(state.volume),
        Effect::SetSpeed(state.regular_speed),
        Effect::SetOpacity(settings.opacity),
        Effect::SetPreventSleep(settings.prevent_sleep),
    ];
    if settings.pinned {
        initial_effects.push(Effect::SetAlwaysOnTop(true));
    }
    if !paths.is_empty() {
        initial_effects.extend(state.reduce(Action::OpenPaths(paths)));
    }

    // 窗口恢复：仅第一个窗口按记录位置尺寸，其余居中错开；
    // 未开启或无有效记录时绝对居中（已确认规格）。
    let bounds = if window_id == 0
        && settings.restore_window
        && settings.window_w >= 200.0
        && settings.window_h >= 200.0
    {
        PlanBounds::Restore {
            x: settings.window_x,
            y: settings.window_y,
            w: settings.window_w,
            h: settings.window_h,
        }
    } else {
        PlanBounds::Centered {
            offset: window_id as f32 * 36.0,
        }
    };

    WindowPlan {
        state,
        initial_effects,
        initial_feedback,
        assembly,
        event_rx,
        feedback_tx,
        bounds,
        note: note.to_string(),
    }
}

/// 打开一个组装好的窗口：标题 TMPV、横屏最小尺寸套
/// （竖屏由平台守卫动态切换）、恢复/居中边界，并接线
/// UI 的拖窗/关闭/文件关联回调。
fn open_plan_window(cx: &mut App, async_app: &AsyncApp, plan: WindowPlan) {
    let WindowPlan {
        state,
        initial_effects,
        initial_feedback,
        assembly,
        event_rx,
        feedback_tx,
        bounds,
        note,
    } = plan;
    let bounds = match bounds {
        PlanBounds::Restore { x, y, w, h } => Bounds {
            origin: point(px(x as f32), px(y as f32)),
            size: size(px(w as f32), px(h as f32)),
        },
        PlanBounds::Centered { offset } => {
            let mut bounds = Bounds::centered(None, size(px(1240.0), px(720.0)), cx);
            bounds.origin.x += px(offset);
            bounds.origin.y += px(offset);
            bounds
        }
    };
    let min_size = min_window_size(Orientation::Landscape);

    let sink_assembly = Rc::clone(&assembly);
    let sink = Box::new(move |effects: Vec<Effect>| dispatch_effects(&sink_assembly, effects));
    // 拖窗回调（无边框内左拖过阈值）：交系统标题栏拖动逻辑，
    // 阻塞到松开；失败回灌提示不假装拖动成功。
    let drag_assembly = Rc::clone(&assembly);
    let drag_tx = feedback_tx.clone();
    let drag_sink = Box::new(move || {
        if let Err(message) = drag_current_window(&drag_assembly) {
            let _ = drag_tx.send(Action::EffectFailed { message });
        }
    });
    // 关闭回调：先落盘续播/窗口尺寸，再退出整个应用。
    // AsyncApp.spawn 把 quit 排到当前事件处理之后，避免在
    // GPUI 事件分发中重入借用 App。诚实边界：多窗口时任一
    // 窗口关闭都退出全进程（当前接线语义）；要改单窗关闭需
    // UI 回调带窗口句柄，组装层单方做不到。
    let close_assembly = Rc::clone(&assembly);
    let close_tx = feedback_tx.clone();
    let close_app = async_app.clone();
    let close_sink = Box::new(move || {
        close_assembly.flush_on_close(&close_tx);
        let app = close_app.clone();
        app.spawn(async move |cx: &mut AsyncApp| cx.update(|cx| cx.quit()))
            .detach();
    });
    // 文件关联回调：打开系统默认应用设置页由用户最后确认
    // （程序不能替用户定默认应用）；成功/失败都给明确反馈。
    let assoc_tx = feedback_tx.clone();
    let file_assoc_sink = Box::new(move || match system::open_default_apps_settings() {
        Ok(()) => {
            let _ = assoc_tx.send(Action::ShowOsd(
                "已打开系统默认应用设置，请在其中选择 TMPV 完成关联".into(),
            ));
        }
        Err(message) => {
            let _ = assoc_tx.send(Action::EffectFailed { message });
        }
    });

    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(min_size.width), px(min_size.height))),
            titlebar: Some(TitlebarOptions {
                title: Some("TMPV".into()),
                appears_transparent: false,
                traffic_light_position: None,
            }),
            // Windows：视频在下层原生图层，界面背景透明露出画面；
            // 其他平台视频层未打通，保持不透明，不透出桌面。
            #[cfg(target_os = "windows")]
            window_background: WindowBackgroundAppearance::Transparent,
            #[cfg(not(target_os = "windows"))]
            window_background: WindowBackgroundAppearance::Opaque,
            ..Default::default()
        },
        move |window, cx| {
            cx.new(|cx| {
                let view = TmpvView::new(state, sink, note)
                    .with_event_receiver(event_rx)
                    .with_drag_sink(drag_sink)
                    .with_close_sink(close_sink)
                    .with_file_assoc_sink(file_assoc_sink);
                let mut view = attach_video_layer(view, window, &assembly, &feedback_tx);
                view.start_event_polling(cx);
                // 初始效果失败同样回灌状态，不吞掉。
                for feedback in dispatch_effects(&assembly, initial_effects) {
                    view.dispatch_feedback(feedback, cx);
                }
                for feedback in initial_feedback {
                    view.dispatch_feedback(feedback, cx);
                }
                view
            })
        },
    )
    .detach_and_log_err(cx);
}

/// 多窗口分组：开启且多文件时每文件一窗口（上限 MAX_WINDOWS，
/// 超出并入最后一窗播放列表）；否则全部进一个窗口。
fn group_paths(paths: Vec<PathBuf>, multi_window: bool) -> Vec<Vec<PathBuf>> {
    if !multi_window || paths.len() <= 1 {
        return vec![paths];
    }
    if paths.len() <= MAX_WINDOWS {
        return paths.into_iter().map(|path| vec![path]).collect();
    }
    let mut groups: Vec<Vec<PathBuf>> = paths[..MAX_WINDOWS - 1]
        .iter()
        .map(|path| vec![path.clone()])
        .collect();
    groups.push(paths[MAX_WINDOWS - 1..].to_vec());
    groups
}

/// 命令行路径展开：文件夹递归扫描媒体文件（平台层排序去重），
/// 文件/不存在路径原样保留（不存在由播放器如实报错，不静默丢）。
fn expand_paths(args: &[String]) -> (Vec<PathBuf>, Vec<String>) {
    let mut paths = Vec::new();
    let mut warnings = Vec::new();
    for arg in args {
        let path = PathBuf::from(arg);
        if path.is_dir() {
            let scanned = tmpv_platform::files::scan_folder(&path, true);
            if scanned.is_empty() {
                warnings.push(format!("文件夹中没有媒体文件：{}", path.display()));
            }
            paths.extend(scanned);
        } else {
            paths.push(path);
        }
    }
    (paths, warnings)
}

/// 同名字幕查找：优先同名（电影.srt），其次带语言后缀
/// （电影.zh.srt 等同前缀），按路径排序取第一个，不全加。
fn find_same_name_subtitle(media_path: &Path) -> Option<PathBuf> {
    let stem = media_path.file_stem()?.to_string_lossy().into_owned();
    let parent = media_path.parent().unwrap_or_else(|| Path::new("."));
    for extension in SUBTITLE_EXTENSIONS {
        let candidate = parent.join(format!("{stem}.{extension}"));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let prefix = format!("{stem}.");
    let mut candidates: Vec<PathBuf> = std::fs::read_dir(parent)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| {
                        SUBTITLE_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str())
                    })
                && path
                    .file_stem()
                    .is_some_and(|name| name.to_string_lossy().starts_with(&prefix))
        })
        .collect();
    candidates.sort();
    candidates.into_iter().next()
}

/// 保存续播位置（节流由调用方负责）：开关关闭/位置太靠前不记；
/// 距结尾 3 秒内视为播完清记录。返回需提示的错误。
fn save_resume_position(
    settings: &SharedSettings,
    current_path: &Mutex<Option<PathBuf>>,
    position: Option<f64>,
    duration: Option<f64>,
) -> Option<String> {
    let position = position.filter(|pos| pos.is_finite() && *pos > 1.0)?;
    let path = lock(current_path).clone()?;
    let mut mirror = lock(&settings.0);
    if !mirror.resume_playback {
        return None;
    }
    let before = mirror.resume_positions.clone();
    let path_text = path.to_string_lossy();
    if duration
        .filter(|d| *d > 0.0)
        .is_some_and(|d| position >= d - 3.0)
    {
        mirror.set_resume_position(&path_text, 0.0);
    } else {
        mirror.set_resume_position(&path_text, position);
    }
    if mirror.resume_positions == before {
        return None;
    }
    SharedSettings::save_locked(&mirror)
        .err()
        .map(|err| format!("续播位置保存失败：{err}"))
}

/// 播完清除该文件续播记录（开关关着也清旧记录，不留过期位置）。
fn clear_resume_position(
    settings: &SharedSettings,
    current_path: &Mutex<Option<PathBuf>>,
) -> Option<String> {
    let path = lock(current_path).clone()?;
    let mut mirror = lock(&settings.0);
    let path_text = path.to_string_lossy();
    mirror.resume_position(&path_text)?;
    mirror.set_resume_position(&path_text, 0.0);
    SharedSettings::save_locked(&mirror)
        .err()
        .map(|err| format!("续播位置清除失败：{err}"))
}

fn tracks_action(player: &Player, generation: u64) -> Action {
    let (subtitles, audios, chapters) = player.query_tracks();
    Action::PlayerTracks {
        generation,
        subtitles,
        audios,
        chapters,
    }
}

fn details_action(player: &Player, generation: u64) -> Action {
    Action::PlayerDetails {
        generation,
        details: player.query_details(),
    }
}

/// 事件泵线程：wait_event → 翻译成 Action。代次取当前加载代次，
/// 旧文件迟到事件由 core 按代次丢弃。尺寸属性成对到达才回灌。
///
/// 轨道类变化（chapter/sid/aid/track-list）在本线程锁播放器
/// 查询全量回灌 `PlayerTracks`，不轮询、不经 UI 中转；查询与
/// UI 分发效果共用同一把 Mutex 串行化，渲染线程不走此锁。
/// 诚实边界：core 的 PlayerTracks 不带当前章节，章节变化只能
/// 刷新章节列表，当前章节高亮仍只随用户点选更新。
fn spawn_event_pump(pump: tmpv_player::EventPump, tx: Sender<Action>, assembly: &Rc<Assembly>) {
    let generation = Arc::clone(&assembly.generation);
    let playing = Arc::clone(&assembly.playing);
    let player = assembly.player.clone();
    let settings = Arc::clone(&assembly.settings);
    let current_path = Arc::clone(&assembly.current_path);
    let pending_load = Arc::clone(&assembly.pending_load);
    let subtitle_added = Arc::clone(&assembly.subtitle_added_generation);
    std::thread::Builder::new()
        .name("tmpv-events".into())
        .spawn(move || {
            let mut width: Option<f64> = None;
            let mut paused = false;
            // 已确认 Loaded 的代次：换文件时旧文件 EndFile(stop)
            // 在新文件 Loaded 前到达，靠它区分真播完与换文件，
            // 不把换文件误报成播完推进列表。
            let mut loaded_generation: Option<u64> = None;
            let mut duration: Option<f64> = None;
            let mut last_position: Option<f64> = None;
            let mut last_resume_save = Instant::now();
            loop {
                let load_gen = generation.load(Ordering::SeqCst);
                let mut actions: Vec<Action> = Vec::new();
                match pump.wait_event(1.0) {
                    PlayerEvent::FileLoaded => {
                        loaded_generation = Some(load_gen);
                        duration = None;
                        last_position = None;
                        last_resume_save = Instant::now();
                        playing.store(!paused, Ordering::SeqCst);
                        actions.push(Action::PlayerLoaded {
                            generation: load_gen,
                            kind: MediaKind::Unknown,
                        });
                        // 续播跳转 + 同名字幕 + 轨道/详情全量回灌，
                        // 一次持锁完成，顺序固定不串代次。
                        if let Some(player) = &player {
                            let player = lock(player);
                            let pending = lock(&pending_load).take();
                            if let Some(pending) = pending.filter(|p| p.generation == load_gen) {
                                if let Some(position) = pending.resume_position {
                                    let total = player.get_property_double("duration");
                                    let near_end = total
                                        .filter(|d| *d > 0.0)
                                        .is_some_and(|d| position >= d - 3.0);
                                    if !near_end
                                        && let Err(err) =
                                            player.apply_effect(&Effect::SeekTo(position))
                                    {
                                        actions.push(Action::EffectFailed {
                                            message: format!("续播跳转失败：{err}"),
                                        });
                                    }
                                }
                                if let Some(subtitle) = pending.subtitle {
                                    match player.apply_effect(&Effect::AddSubtitle(subtitle)) {
                                        Ok(_) => subtitle_added.store(load_gen, Ordering::SeqCst),
                                        Err(err) => actions.push(Action::EffectFailed {
                                            message: format!("同名字幕加载失败：{err}"),
                                        }),
                                    }
                                }
                            }
                            actions.push(tracks_action(&player, load_gen));
                            actions.push(details_action(&player, load_gen));
                        }
                    }
                    PlayerEvent::EndFile {
                        error: Some(message),
                    } => {
                        loaded_generation = None;
                        playing.store(false, Ordering::SeqCst);
                        actions.push(Action::PlayerFailed {
                            generation: load_gen,
                            message,
                        });
                    }
                    PlayerEvent::EndFile { error: None } => {
                        playing.store(false, Ordering::SeqCst);
                        if loaded_generation == Some(load_gen) {
                            loaded_generation = None;
                            if let Some(message) = clear_resume_position(&settings, &current_path) {
                                actions.push(Action::EffectFailed { message });
                            }
                            actions.push(Action::PlayerEnded {
                                generation: load_gen,
                            });
                        }
                        // 未 Loaded 就 EndFile = 换文件 stop，不报播完。
                    }
                    PlayerEvent::PropertyChanged { name, value } => match name.as_str() {
                        "time-pos" => {
                            if loaded_generation == Some(load_gen) {
                                last_position = value.or(last_position);
                                actions.push(Action::PlayerProgress {
                                    generation: load_gen,
                                    position: value,
                                    duration: None,
                                });
                                // 播放中周期保存续播位置（节流写设置）。
                                if last_resume_save.elapsed() >= RESUME_SAVE_INTERVAL {
                                    last_resume_save = Instant::now();
                                    if let Some(message) = save_resume_position(
                                        &settings,
                                        &current_path,
                                        last_position,
                                        duration,
                                    ) {
                                        actions.push(Action::EffectFailed { message });
                                    }
                                }
                            }
                        }
                        "duration" => {
                            if loaded_generation == Some(load_gen) {
                                duration = value.or(duration);
                                actions.push(Action::PlayerProgress {
                                    generation: load_gen,
                                    position: None,
                                    duration: value,
                                });
                            }
                        }
                        "pause" => {
                            if let Some(value) = value {
                                paused = value != 0.0;
                                playing.store(
                                    loaded_generation.is_some() && !paused,
                                    Ordering::SeqCst,
                                );
                                if loaded_generation == Some(load_gen) {
                                    actions.push(Action::PlayerPausedChanged {
                                        generation: load_gen,
                                        paused,
                                    });
                                    // 暂停即落盘续播位置，不等周期保存。
                                    if paused
                                        && let Some(message) = save_resume_position(
                                            &settings,
                                            &current_path,
                                            last_position,
                                            duration,
                                        )
                                    {
                                        actions.push(Action::EffectFailed { message });
                                    }
                                }
                            }
                        }
                        "dwidth" => width = value,
                        "dheight" => {
                            if let (Some(w), Some(h)) = (width, value)
                                && w > 0.0
                                && h > 0.0
                            {
                                actions.push(Action::MediaSizeKnown(Size::new(w as f32, h as f32)));
                            }
                        }
                        // 章节/字幕轨/音轨/轨道列表变化：查询全量回灌。
                        "chapter" | "sid" | "aid" | "track-list" => {
                            if loaded_generation == Some(load_gen)
                                && let Some(player) = &player
                            {
                                actions.push(tracks_action(&lock(player), load_gen));
                            }
                        }
                        _ => {}
                    },
                    PlayerEvent::Shutdown => break,
                    _ => {}
                }
                for action in actions {
                    if tx.send(action).is_err() {
                        return;
                    }
                }
            }
        })
        .expect("事件泵线程创建");
}

/// 执行效果；失败回灌 Action 统一提示，不静默吞掉、不假装生效。
/// 平台/查询类效果在此拦截，其余交播放器 `apply_effect`；
/// 播放器返回未处理（false）而组装层又没拦截的，如实报错。
fn dispatch_effects(assembly: &Rc<Assembly>, effects: Vec<Effect>) -> Vec<Action> {
    let mut feedback = Vec::new();
    for effect in effects {
        match effect {
            Effect::LoadFile { path, generation } => {
                load_file(assembly, path, generation, &mut feedback);
            }
            Effect::QueryTracks => {
                let generation = assembly.generation.load(Ordering::SeqCst);
                // 无播放器时回空列表（事实如此），加载失败已另行提示，
                // 不再叠加两条查询错误。
                feedback.push(
                    match assembly.with_player(|p| tracks_action(p, generation)) {
                        Some(action) => action,
                        None => Action::PlayerTracks {
                            generation,
                            subtitles: Vec::new(),
                            audios: Vec::new(),
                            chapters: Vec::new(),
                        },
                    },
                );
            }
            Effect::QueryDetails => {
                let generation = assembly.generation.load(Ordering::SeqCst);
                feedback.push(
                    match assembly.with_player(|p| details_action(p, generation)) {
                        Some(action) => action,
                        None => Action::PlayerDetails {
                            generation,
                            details: Vec::new(),
                        },
                    },
                );
            }
            Effect::SetOpacity(percent) => {
                if let Err(message) = set_window_opacity(assembly, percent) {
                    feedback.push(Action::EffectFailed { message });
                }
            }
            Effect::SetPreventSleep(wanted) => {
                // 意愿与播放状态相与才是真申请；立即按当前状态
                // 申请/释放，播放状态变化后由探针维护跟随。
                assembly.prevent_wanted.store(wanted, Ordering::SeqCst);
                if let Some(message) = assembly.housekeeping() {
                    feedback.push(Action::EffectFailed { message });
                }
            }
            Effect::CopyFrame => copy_frame(assembly, &mut feedback),
            Effect::ExportFrame { dir, format } => {
                export_frame(assembly, dir, format, &mut feedback);
            }
            Effect::SetWindowRect(rect) => {
                // 无边框真移动窗口（Windows）；其他平台如实报错。
                #[cfg(target_os = "windows")]
                {
                    match assembly.hwnd.get() {
                        Some(hwnd) => {
                            if let Err(message) = tmpv_platform::windows::set_window_rect(
                                hwnd,
                                rect,
                                assembly.scale.get(),
                            ) {
                                feedback.push(Action::EffectFailed { message });
                            }
                        }
                        None => feedback.push(Action::EffectFailed {
                            message: "窗口句柄未就绪，无边框未生效".into(),
                        }),
                    }
                }
                #[cfg(not(target_os = "windows"))]
                {
                    let _ = rect;
                    feedback.push(Action::EffectFailed {
                        message: "当前平台无边框未实现".into(),
                    });
                }
            }
            Effect::PersistSettings(settings) => {
                persist_settings(assembly, settings, &mut feedback);
            }
            Effect::SetAlwaysOnTop(pinned) => {
                #[cfg(target_os = "windows")]
                {
                    match assembly.hwnd.get() {
                        Some(hwnd) => {
                            if let Err(message) =
                                tmpv_platform::windows::set_always_on_top(hwnd, pinned)
                            {
                                feedback.push(Action::EffectFailed { message });
                            }
                        }
                        None if pinned => feedback.push(Action::EffectFailed {
                            message: "窗口句柄未就绪，置顶未生效".into(),
                        }),
                        None => {}
                    }
                }
                #[cfg(not(target_os = "windows"))]
                {
                    // 取消置顶在不支持置顶的平台是无操作成功；
                    // 置顶本身如实报错，不假装生效。
                    if pinned {
                        feedback.push(Action::EffectFailed {
                            message: "当前平台置顶未实现".into(),
                        });
                    }
                }
            }
            Effect::SetFullscreen(_) => {
                // 全屏由 UI 统一入口调 GPUI 窗口切换，此处不重复执行。
            }
            other => match assembly.with_player(|p| p.apply_effect(&other)) {
                Some(Ok(true)) => {}
                Some(Ok(false)) => feedback.push(Action::EffectFailed {
                    message: format!("效果未被处理：{other:?}"),
                }),
                Some(Err(err)) => feedback.push(Action::EffectFailed {
                    message: err.to_string(),
                }),
                None => feedback.push(Action::EffectFailed {
                    message: "libmpv 未初始化，效果未生效".into(),
                }),
            },
        }
    }
    feedback
}

/// 加载文件：先登记代次/当前路径/续播与同名字幕待办（事件泵
/// Loaded 时执行），再 loadfile；成功后记最近播放并把整份
/// 设置回灌 core 同步（recent 只在组装层更新，不回灌会被
/// core 下一次 PersistSettings 旧值覆盖）。
fn load_file(assembly: &Rc<Assembly>, path: PathBuf, generation: u64, feedback: &mut Vec<Action>) {
    assembly.generation.store(generation, Ordering::SeqCst);
    assembly.playing.store(false, Ordering::SeqCst);
    assembly
        .subtitle_added_generation
        .store(0, Ordering::SeqCst);
    *lock(&assembly.current_path) = Some(path.clone());
    let settings = assembly.settings.snapshot();
    let path_text = path.to_string_lossy().into_owned();
    *lock(&assembly.pending_load) = Some(PendingLoad {
        generation,
        resume_position: if settings.resume_playback {
            settings
                .resume_position(&path_text)
                .filter(|position| *position > 5.0)
        } else {
            None
        },
        subtitle: if settings.same_name_subtitle {
            find_same_name_subtitle(&path)
        } else {
            None
        },
    });

    let effect = Effect::LoadFile {
        path: path.clone(),
        generation,
    };
    match assembly.with_player(|p| p.apply_effect(&effect)) {
        Some(Ok(_)) => {}
        Some(Err(err)) => {
            *lock(&assembly.pending_load) = None;
            feedback.push(Action::PlayerFailed {
                generation,
                message: err.to_string(),
            });
            return;
        }
        None => {
            *lock(&assembly.pending_load) = None;
            feedback.push(Action::PlayerFailed {
                generation,
                message: "libmpv 未初始化，无法播放".into(),
            });
            return;
        }
    }

    // 最近播放：打开即记录（开关由 Settings.push_recent 把关），
    // 落盘后整份回灌 core；回灌产生的效果由 UI 丢弃（值未变、
    // 已落盘），只起同步 core 设置的作用。
    let mut mirror = lock(&assembly.settings.0);
    let before = mirror.recent.clone();
    mirror.push_recent(&path_text);
    if mirror.recent != before {
        let snapshot = mirror.clone();
        let save_result = SharedSettings::save_locked(&snapshot);
        drop(mirror);
        if let Err(message) = save_result {
            feedback.push(Action::EffectFailed {
                message: format!("最近播放保存失败：{message}"),
            });
        }
        *assembly.last_core_recent.borrow_mut() = snapshot.recent.clone();
        *assembly.last_core_resume.borrow_mut() = snapshot.resume_positions.clone();
        feedback.push(Action::UpdateSettings(Box::new(snapshot)));
    }
}

/// 复制当前帧：播放器截临时图 → 平台剪贴板；任一步失败
/// 如实回灌（Windows 剪贴板图片平台层未实现，会明确报错）。
fn copy_frame(assembly: &Rc<Assembly>, feedback: &mut Vec<Action>) {
    let result = assembly.with_player(|player| {
        player.apply_effect(&Effect::CopyFrame)?;
        Ok::<Option<PathBuf>, tmpv_player::MpvError>(player.last_screenshot_path())
    });
    match result {
        Some(Ok(Some(path))) => {
            match tmpv_platform::clipboard::copy_image_file_to_clipboard(&path) {
                Ok(()) => feedback.push(Action::ShowOsd("已复制当前帧到剪贴板".into())),
                Err(message) => feedback.push(Action::EffectFailed { message }),
            }
        }
        Some(Ok(None)) => feedback.push(Action::EffectFailed {
            message: "复制当前帧失败：截图文件未生成".into(),
        }),
        Some(Err(err)) => feedback.push(Action::EffectFailed {
            message: err.to_string(),
        }),
        None => feedback.push(Action::EffectFailed {
            message: "libmpv 未初始化，复制当前帧未生效".into(),
        }),
    }
}

/// 导出当前帧：目录为空动态取桌面，取不到如实报错请用户在
/// 设置里指定；成功 OSD 显示实际文件路径。
fn export_frame(
    assembly: &Rc<Assembly>,
    dir: String,
    format: tmpv_core::ExportFormat,
    feedback: &mut Vec<Action>,
) {
    let dir = if dir.trim().is_empty() {
        match tmpv_platform::files::desktop_dir() {
            Some(desktop) => desktop.to_string_lossy().into_owned(),
            None => {
                feedback.push(Action::EffectFailed {
                    message: "找不到桌面目录，导出未生效；请在设置中指定导出目录".into(),
                });
                return;
            }
        }
    } else {
        dir
    };
    let effect = Effect::ExportFrame { dir, format };
    let result = assembly.with_player(|player| {
        player.apply_effect(&effect)?;
        Ok::<Option<PathBuf>, tmpv_player::MpvError>(player.last_screenshot_path())
    });
    match result {
        Some(Ok(Some(path))) => {
            feedback.push(Action::ShowOsd(format!("已导出：{}", path.display())));
        }
        Some(Ok(None)) => feedback.push(Action::ShowOsd("已导出当前帧".into())),
        Some(Err(err)) => feedback.push(Action::EffectFailed {
            message: err.to_string(),
        }),
        None => feedback.push(Action::EffectFailed {
            message: "libmpv 未初始化，导出当前帧未生效".into(),
        }),
    }
}

/// 整体透明度：100% 是不透明快路径（Windows 移除分层样式、
/// 其他平台无操作成功）；<100% 交平台层，失败如实回灌。
fn set_window_opacity(assembly: &Rc<Assembly>, percent: f64) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        match assembly.hwnd.get() {
            Some(hwnd) => system::set_window_opacity(hwnd, percent),
            None if percent >= 100.0 => Ok(()),
            None => Err("窗口句柄未就绪，透明度未生效".into()),
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if percent >= 100.0 {
            Ok(())
        } else {
            // 平台层给出诚实未实现说明，不在此另编一份。
            system::set_window_opacity(assembly.hwnd.get().unwrap_or(0), percent)
        }
    }
}

/// 拖动当前窗口（拖窗回调）：Windows 交系统标题栏拖动；
/// 其他平台平台层如实报错。
fn drag_current_window(assembly: &Rc<Assembly>) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        match assembly.hwnd.get() {
            Some(hwnd) => system::drag_window(hwnd),
            None => Err("窗口句柄未就绪，拖动窗口未生效".into()),
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        system::drag_window(assembly.hwnd.get().unwrap_or(0))
    }
}

/// 设置持久化：合并组装层拥有的字段（recent/resume/window_*）
/// 后原子写；音频设备/同名字幕开关变化即时同步播放器。
///
/// 诚实标注：窗口位置（x/y）无 UI 移动回调、平台层也无窗口
/// 矩形读取接口，组装层只能记录布局回调给的尺寸并保留上次
/// 记录的位置；用户拖动后的新位置暂无法记录，restore_window
/// 恢复的是上次记录位置 + 最新尺寸。需 UI 增加窗口矩形回调
/// 或平台层增加读取接口才能补全。
fn persist_settings(assembly: &Rc<Assembly>, mut settings: Settings, feedback: &mut Vec<Action>) {
    let (audio_device, subtitle_toggled_on, save_result) = {
        let mut mirror = lock(&assembly.settings.0);
        let audio_device =
            (mirror.audio_device != settings.audio_device).then(|| settings.audio_device.clone());
        let subtitle_toggled_on = !mirror.same_name_subtitle && settings.same_name_subtitle;
        // recent/resume：core 未动过则保留组装层新增；core 动过
        // （界面清除/编辑）以 core 为准，不复活旧记录。
        {
            let mut last = assembly.last_core_recent.borrow_mut();
            if settings.recent == *last {
                settings.recent = mirror.recent.clone();
            }
            *last = settings.recent.clone();
        }
        {
            let mut last = assembly.last_core_resume.borrow_mut();
            if settings.resume_positions == *last {
                settings.resume_positions = mirror.resume_positions.clone();
            }
            *last = settings.resume_positions.clone();
        }
        settings.window_x = mirror.window_x;
        settings.window_y = mirror.window_y;
        match assembly.last_window_size.get() {
            Some((width, height)) => {
                settings.window_w = width;
                settings.window_h = height;
            }
            None => {
                settings.window_w = mirror.window_w;
                settings.window_h = mirror.window_h;
            }
        }
        *mirror = settings.clone();
        let save_result = SharedSettings::save_locked(&mirror);
        (audio_device, subtitle_toggled_on, save_result)
    };
    if let Err(message) = save_result {
        feedback.push(Action::EffectFailed { message });
    }
    assembly
        .prevent_wanted
        .store(settings.prevent_sleep, Ordering::SeqCst);

    // 音频设备变化即时切换（core 无对应效果，靠此处 diff 同步）。
    if let Some(device) = audio_device {
        let device = if device.trim().is_empty() {
            "auto".to_string()
        } else {
            device.trim().to_string()
        };
        match assembly.with_player(|p| p.set_audio_device(&device)) {
            Some(Ok(())) => {}
            Some(Err(err)) => feedback.push(Action::EffectFailed {
                message: format!("音频设备设置失败（{device}）：{err}"),
            }),
            None => feedback.push(Action::EffectFailed {
                message: "libmpv 未初始化，音频设备未生效".into(),
            }),
        }
    }

    // 同名字幕开关刚打开且当前文件还没加过：立即补加，不等重开。
    if subtitle_toggled_on {
        let generation = assembly.generation.load(Ordering::SeqCst);
        let current = lock(&assembly.current_path).clone();
        if generation > 0
            && assembly.subtitle_added_generation.load(Ordering::SeqCst) != generation
            && let Some(subtitle) = current.as_deref().and_then(find_same_name_subtitle)
        {
            match assembly.with_player(|p| p.apply_effect(&Effect::AddSubtitle(subtitle))) {
                Some(Ok(_)) => assembly
                    .subtitle_added_generation
                    .store(generation, Ordering::SeqCst),
                Some(Err(err)) => feedback.push(Action::EffectFailed {
                    message: format!("同名字幕加载失败：{err}"),
                }),
                None => {}
            }
        }
    }
}

/// 无头冒烟：验证 libmpv 可创建、版本、软件渲染上下文可创建。
fn smoke() {
    let (major, minor) = Player::client_api_version();
    println!("libmpv client API: {major}.{minor}");
    match Player::new() {
        Ok(player) => {
            println!("libmpv 实例创建：成功");
            match tmpv_player::render::RenderHandle::new_software(&player) {
                Ok(handle) => {
                    println!("软件渲染上下文创建：成功（仅验证，非默认路径）");
                    drop(handle);
                }
                Err(err) => println!("软件渲染上下文创建：失败（{err}）"),
            }
            let outcome = player.shutdown(Duration::from_secs(5));
            println!("正常退出路径结果：{outcome:?}");
        }
        Err(err) => {
            println!("libmpv 实例创建：失败（{err}）");
            std::process::exit(1);
        }
    }
    let caps = tmpv_platform::current_capabilities();
    println!(
        "平台：{}；视频后端：{}；验证状态：{}",
        caps.platform, caps.video_backend, caps.verified
    );
}

/// 接布局/方向/状态探针回调；Windows 另建视频层。
/// 布局回调全平台记录窗口尺寸（持久化恢复用），Windows 再
/// 转交视频层；状态探针全平台做防休眠维护并回传错误说明，
/// 错误消失时回空串清掉界面旧提示（探针只回 Some 才更新）。
fn attach_video_layer(
    view: TmpvView,
    window: &gpui::Window,
    assembly: &Rc<Assembly>,
    feedback_tx: &Sender<Action>,
) -> TmpvView {
    #[cfg(target_os = "windows")]
    let (view, layer) = attach_windows_video_layer(view, window, assembly, feedback_tx);
    #[cfg(not(target_os = "windows"))]
    let (view, _layer) = {
        let _ = (window, feedback_tx);
        (view, None::<()>)
    };

    let layout_assembly = Rc::clone(assembly);
    #[cfg(target_os = "windows")]
    let layout_layer = layer.clone();
    let view = view.with_layout_sink(Box::new(move |layout, scale, background| {
        layout_assembly.scale.set(scale);
        layout_assembly.last_window_size.set(Some((
            f64::from(layout.window.width),
            f64::from(layout.window.height),
        )));
        #[cfg(target_os = "windows")]
        if let Some(layer) = &layout_layer {
            layer.set_layout(tmpv_platform::windows_video::VideoLayout {
                window: layout.window,
                video: layout.video,
                scale,
                background,
            });
        }
        #[cfg(not(target_os = "windows"))]
        let _ = background;
    }));

    let probe_assembly = Rc::clone(assembly);
    #[cfg(target_os = "windows")]
    let status_layer = layer;
    let mut last_reported: Option<String> = None;
    view.with_video_status_probe(Box::new(move || {
        let prevent_error = probe_assembly.housekeeping();
        #[cfg(target_os = "windows")]
        let layer_error = status_layer.as_ref().and_then(|layer| layer.status());
        #[cfg(not(target_os = "windows"))]
        let layer_error: Option<String> = None;
        let current = match (layer_error, prevent_error) {
            (Some(layer), Some(prevent)) => Some(format!("{layer}；{prevent}")),
            (Some(layer), None) => Some(layer),
            (None, prevent) => prevent,
        };
        if current == last_reported {
            None
        } else {
            last_reported = current.clone();
            Some(current.unwrap_or_default())
        }
    }))
}

/// Windows：创建视频层并接方向回调；失败如实提示。
/// 返回的视频层句柄供布局/探针回调共用。
#[cfg(target_os = "windows")]
fn attach_windows_video_layer(
    view: TmpvView,
    window: &gpui::Window,
    assembly: &Rc<Assembly>,
    feedback_tx: &Sender<Action>,
) -> (
    TmpvView,
    Option<Arc<tmpv_platform::windows_video::VideoLayer>>,
) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Some(player) = &assembly.player else {
        let mut view = view;
        view.video_layer_note = "视频层未创建：libmpv 初始化失败".into();
        return (view, None);
    };
    let hwnd = match HasWindowHandle::window_handle(window) {
        Ok(handle) => match handle.as_raw() {
            RawWindowHandle::Win32(win32) => win32.hwnd.get(),
            _ => {
                let mut view = view;
                view.video_layer_note = "视频层创建失败：非 Win32 窗口句柄".into();
                return (view, None);
            }
        },
        Err(err) => {
            let mut view = view;
            view.video_layer_note = format!("视频层创建失败：窗口句柄获取失败：{err}");
            return (view, None);
        }
    };
    assembly.hwnd.set(Some(hwnd));
    assembly.scale.set(window.scale_factor());
    // 最小尺寸守卫与视频层独立：守卫失败只影响最小尺寸，如实提示。
    let guard = match tmpv_platform::windows_min_size::MinSizeGuard::install(hwnd) {
        Ok(guard) => Some(Rc::new(guard)),
        Err(err) => {
            eprintln!("{err}");
            None
        }
    };
    let guard_for_resize = guard.clone();
    let view = match guard {
        Some(guard) => view.with_orientation_sink(Box::new(move |orientation| {
            guard.set_orientation(orientation);
        })),
        None => view,
    };
    let tx = feedback_tx.clone();
    let on_presented = Box::new(move |generation: u64| {
        let _ = tx.send(Action::FirstFramePresented { generation });
    });
    // 持锁只为取 &Player 建渲染上下文；渲染线程之后不走此锁。
    let layer_result = tmpv_platform::windows_video::VideoLayer::new(
        hwnd,
        &lock(player),
        Arc::clone(&assembly.generation),
        on_presented,
    );
    match layer_result {
        Ok(layer) => {
            let layer = Arc::new(layer);
            // 缩放结束主动刷新当前帧（视频/图片同一路径）。
            if let Some(guard) = &guard_for_resize {
                let refresh_layer = Arc::clone(&layer);
                guard.set_resize_end_callback(Box::new(move || {
                    refresh_layer.refresh_current_frame();
                }));
            }
            let mut view = view;
            view.video_layer_note = String::new();
            (view, Some(layer))
        }
        Err(err) => {
            let mut view = view;
            view.video_layer_note = format!("视频层创建失败：{err}");
            (view, None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "tmpv-app-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn expand_paths_folder_scan_and_files() {
        let dir = temp_dir("expand");
        std::fs::write(dir.join("b.mp4"), b"x").unwrap();
        std::fs::write(dir.join("a.mkv"), b"x").unwrap();
        std::fs::write(dir.join("c.txt"), b"x").unwrap();
        let single = dir.join("单文件.mp4");
        let (paths, warnings) = expand_paths(&[
            dir.to_string_lossy().into_owned(),
            single.to_string_lossy().into_owned(),
        ]);
        assert_eq!(paths, vec![dir.join("a.mkv"), dir.join("b.mp4"), single]);
        assert!(warnings.is_empty());
        // 空文件夹如实警告，不静默。
        let empty = temp_dir("expand-empty");
        let (paths, warnings) = expand_paths(&[empty.to_string_lossy().into_owned()]);
        assert!(paths.is_empty());
        assert_eq!(warnings.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&empty);
    }

    #[test]
    fn same_name_subtitle_priority() {
        let dir = temp_dir("subtitle");
        let movie = dir.join("电影.2024.mp4");
        std::fs::write(&movie, b"x").unwrap();
        assert_eq!(find_same_name_subtitle(&movie), None);
        // 语言后缀版。
        std::fs::write(dir.join("电影.2024.zh.srt"), b"x").unwrap();
        std::fs::write(dir.join("电影.2024.en.ass"), b"x").unwrap();
        assert_eq!(
            find_same_name_subtitle(&movie),
            Some(dir.join("电影.2024.en.ass"))
        );
        // 同名版优先于语言后缀版，连查 20 次恒定。
        std::fs::write(dir.join("电影.2024.srt"), b"x").unwrap();
        for _ in 0..20 {
            assert_eq!(
                find_same_name_subtitle(&movie),
                Some(dir.join("电影.2024.srt"))
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn group_paths_multi_window_bounds() {
        let paths: Vec<PathBuf> = (0..20).map(|i| PathBuf::from(format!("{i}.mp4"))).collect();
        // 单窗口：全部一组。
        assert_eq!(group_paths(paths.clone(), false).len(), 1);
        // 多窗口未超上限：每文件一组，不多出空窗口，连测 20 次恒定。
        for _ in 0..20 {
            let groups = group_paths(paths[..3].to_vec(), true);
            assert_eq!(groups.len(), 3);
            assert!(groups.iter().all(|group| group.len() == 1));
        }
        // 超上限：MAX_WINDOWS 组，最后一组收剩余全部。
        let groups = group_paths(paths, true);
        assert_eq!(groups.len(), MAX_WINDOWS);
        assert_eq!(groups[MAX_WINDOWS - 1].len(), 20 - (MAX_WINDOWS - 1));
        // 空/单文件：一组。
        assert_eq!(group_paths(Vec::new(), true).len(), 1);
        assert_eq!(group_paths(vec![PathBuf::from("a.mp4")], true).len(), 1);
    }

    #[test]
    fn prevent_sleep_registry_idempotent() {
        let registry = PreventSleepRegistry::default();
        // 从未申请时释放是无操作成功，连调 20 次恒定。
        for _ in 0..20 {
            assert!(registry.update(0, false).is_none());
        }
        // 申请：成功或诚实错误（取决于平台/logind），不假成功。
        match registry.update(0, true) {
            None => {
                // 另一窗口不想要也不能释放掉正在用的。
                assert!(registry.update(1, false).is_none());
                assert!(registry.update(0, true).is_none());
                assert!(registry.update(0, false).is_none());
            }
            Some(message) => assert!(!message.is_empty()),
        }
    }
}
