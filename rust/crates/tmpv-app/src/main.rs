//! 组装入口：接线 core / player / platform / ui，不堆业务逻辑。
//!
//! 用法：tmpv [媒体文件...]
//! 无显示环境冒烟：tmpv --smoke（只验证 libmpv 创建与版本，不开窗口）
//! 开发日志：TMPV_DEBUG_LOG=1（默认关，错误走界面统一提示）

// 正式版（release）不弹控制台窗口；debug 保留控制台方便看日志。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::channel;

use gpui::{
    App, AppContext, Bounds, QuitMode, TaskExt, WindowBackgroundAppearance, WindowBounds,
    WindowOptions, px, size,
};
use tmpv_core::{Action, AppState, Effect, MediaKind, Settings, Size};
use tmpv_player::{Player, PlayerEvent};
use tmpv_ui::TmpvView;

/// 组装层共享上下文：效果分发需要的平台句柄与加载代次。
#[derive(Default)]
struct Assembly {
    /// 当前加载代次（事件泵据此标注事件，旧代次 core 丢弃）。
    generation: Arc<AtomicU64>,
    #[cfg(target_os = "windows")]
    hwnd: std::cell::Cell<Option<isize>>,
    #[cfg(target_os = "windows")]
    scale: std::cell::Cell<f32>,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--smoke") {
        smoke();
        return;
    }

    let caps = tmpv_platform::current_capabilities();
    let note = format!("视频层：{}（{}）", caps.video_backend, caps.verified);

    // 播放器创建失败不阻塞界面：如实提示，界面仍可打开。
    let player = match Player::new() {
        Ok(player) => Some(Rc::new(RefCell::new(player))),
        Err(err) => {
            eprintln!("libmpv 初始化失败：{err}");
            None
        }
    };

    let assembly = Rc::new(Assembly::default());
    // 事件泵：libmpv 事件 → Action 通道 → UI 回灌 core。
    let (event_tx, event_rx) = channel::<Action>();
    let first_frame_tx = event_tx.clone();
    if let Some(player) = &player {
        match player.borrow().event_pump() {
            Ok(pump) => spawn_event_pump(pump, event_tx, Arc::clone(&assembly.generation)),
            Err(err) => eprintln!("事件泵创建失败（进度/状态不回灌）：{err}"),
        }
    }

    let mut state = AppState::default();
    // 设置载入：损坏 fail-closed 回默认并提示（不带病运行）。
    match tmpv_platform::settings_file::load() {
        Ok(Some(text)) => match Settings::parse(&text) {
            Ok(settings) => state.apply_settings(settings),
            Err(err) => eprintln!("设置损坏已回默认：{err}"),
        },
        Ok(None) => {}
        Err(err) => eprintln!("{err}，已回默认设置"),
    }
    let initial_pinned = state.settings.pinned;
    let paths: Vec<PathBuf> = args.into_iter().map(PathBuf::from).collect();
    let mut initial_effects = vec![
        Effect::SetVolume(state.volume),
        Effect::SetSpeed(state.regular_speed),
    ];
    if initial_pinned {
        initial_effects.push(Effect::SetAlwaysOnTop(true));
    }
    if !paths.is_empty() {
        initial_effects.extend(state.reduce(Action::OpenPaths(paths)));
    }

    let sink_player = player.clone();
    let sink_assembly = Rc::clone(&assembly);
    let sink = Box::new(move |effects: Vec<Effect>| {
        dispatch_effects(&sink_player, &sink_assembly, effects)
    });
    // 初始文件不在这里加载：vo=libmpv 时必须先建渲染上下文再 loadfile，
    // 否则 mpv 没有视频输出、只有声音。等窗口里视频层 attach 完再发。

    // Windows：硬解走 d3d11va，与视频层同一 D3D11 设备直通。
    #[cfg(target_os = "windows")]
    if let Some(player) = &player
        && let Err(err) = player.borrow().set_property_string("hwdec", "d3d11va")
    {
        eprintln!("hwdec 设置失败（将软解）：{err}");
    }
    let layer_player = player.clone();
    let layer_assembly = Rc::clone(&assembly);
    let mut event_rx = Some(event_rx);

    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(1240.0), px(720.0)), cx);
            let event_rx = event_rx.take();
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(480.0), px(300.0))),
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
                        let view = TmpvView::new(state, sink, note);
                        let view = match event_rx {
                            Some(rx) => view.with_event_receiver(rx),
                            None => view,
                        };
                        let mut view = attach_video_layer(
                            view,
                            window,
                            &layer_player,
                            &layer_assembly,
                            &first_frame_tx,
                        );
                        view.start_event_polling(cx);
                        // 初始效果失败同样回灌状态，不吞掉。
                        for feedback in
                            dispatch_effects(&layer_player, &layer_assembly, initial_effects)
                        {
                            view.dispatch_feedback(feedback, cx);
                        }
                        view
                    })
                },
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}

/// 事件泵线程：wait_event → 翻译成 Action。代次取当前加载代次，
/// 旧文件迟到事件由 core 按代次丢弃。尺寸属性成对到达才回灌。
fn spawn_event_pump(
    pump: tmpv_player::EventPump,
    tx: std::sync::mpsc::Sender<Action>,
    generation: Arc<AtomicU64>,
) {
    std::thread::Builder::new()
        .name("tmpv-events".into())
        .spawn(move || {
            let mut width: Option<f64> = None;
            loop {
                let load_gen = generation.load(Ordering::SeqCst);
                let action = match pump.wait_event(1.0) {
                    PlayerEvent::FileLoaded => Some(Action::PlayerLoaded {
                        generation: load_gen,
                        kind: MediaKind::Unknown,
                    }),
                    PlayerEvent::EndFile {
                        error: Some(message),
                    } => Some(Action::PlayerFailed {
                        generation: load_gen,
                        message,
                    }),
                    PlayerEvent::EndFile { error: None } => Some(Action::PlayerEnded {
                        generation: load_gen,
                    }),
                    PlayerEvent::PropertyChanged { name, value } => match name.as_str() {
                        "time-pos" => Some(Action::PlayerProgress {
                            generation: load_gen,
                            position: value,
                            duration: None,
                        }),
                        "duration" => Some(Action::PlayerProgress {
                            generation: load_gen,
                            position: None,
                            duration: value,
                        }),
                        "pause" => value.map(|v| Action::PlayerPausedChanged {
                            generation: load_gen,
                            paused: v != 0.0,
                        }),
                        "dwidth" => {
                            width = value;
                            None
                        }
                        "dheight" => match (width, value) {
                            (Some(w), Some(h)) if w > 0.0 && h > 0.0 => {
                                Some(Action::MediaSizeKnown(Size::new(w as f32, h as f32)))
                            }
                            _ => None,
                        },
                        _ => None,
                    },
                    PlayerEvent::Shutdown => break,
                    _ => None,
                };
                if let Some(action) = action
                    && tx.send(action).is_err()
                {
                    break;
                }
            }
        })
        .expect("事件泵线程创建");
}

/// 执行效果；失败回灌 Action 统一提示，不静默吞掉、不假装生效。
fn dispatch_effects(
    player: &Option<Rc<RefCell<Player>>>,
    assembly: &Rc<Assembly>,
    effects: Vec<Effect>,
) -> Vec<Action> {
    let mut feedback = Vec::new();
    for effect in effects {
        match &effect {
            Effect::LoadFile { generation, .. } => {
                assembly.generation.store(*generation, Ordering::SeqCst);
                if let Some(player) = player
                    && let Err(err) = player.borrow().apply_effect(&effect)
                {
                    feedback.push(Action::PlayerFailed {
                        generation: *generation,
                        message: err.to_string(),
                    });
                }
            }
            Effect::SetWindowRect(rect) => {
                // 无边框真移动窗口（Windows）；其他平台无入口不发此效果。
                #[cfg(target_os = "windows")]
                {
                    if let Some(hwnd) = assembly.hwnd.get() {
                        if let Err(err) = tmpv_platform::windows::set_window_rect(
                            hwnd,
                            *rect,
                            assembly.scale.get(),
                        ) {
                            feedback.push(Action::EffectFailed { message: err });
                        }
                    } else {
                        feedback.push(Action::EffectFailed {
                            message: "窗口句柄未就绪，无边框未生效".into(),
                        });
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
                if let Err(err) = tmpv_platform::settings_file::save(&settings.serialize()) {
                    feedback.push(Action::EffectFailed { message: err });
                }
            }
            Effect::SetAlwaysOnTop(pinned) => {
                #[cfg(target_os = "windows")]
                {
                    if let Some(hwnd) = assembly.hwnd.get() {
                        if let Err(err) = tmpv_platform::windows::set_always_on_top(hwnd, *pinned) {
                            feedback.push(Action::EffectFailed { message: err });
                        }
                    } else {
                        feedback.push(Action::EffectFailed {
                            message: "窗口句柄未就绪，置顶未生效".into(),
                        });
                    }
                }
                #[cfg(not(target_os = "windows"))]
                {
                    let _ = pinned;
                    feedback.push(Action::EffectFailed {
                        message: "当前平台置顶未实现".into(),
                    });
                }
            }
            Effect::SetFullscreen(_) => {
                // 全屏由 UI 统一入口调 GPUI 窗口切换，此处不重复执行。
            }
            _ => {
                if let Some(player) = player
                    && let Err(err) = player.borrow().apply_effect(&effect)
                {
                    feedback.push(Action::EffectFailed {
                        message: err.to_string(),
                    });
                }
            }
        }
    }
    feedback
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
            let outcome = player.shutdown(std::time::Duration::from_secs(5));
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

/// Windows：创建视频层并接布局回调；失败如实提示。
#[cfg(target_os = "windows")]
fn attach_video_layer(
    view: TmpvView,
    window: &gpui::Window,
    player: &Option<Rc<RefCell<Player>>>,
    assembly: &Rc<Assembly>,
    first_frame_tx: &std::sync::mpsc::Sender<Action>,
) -> TmpvView {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Some(player) = player else {
        let mut view = view;
        view.video_layer_note = "视频层未创建：libmpv 初始化失败".into();
        return view;
    };
    let hwnd = match HasWindowHandle::window_handle(window) {
        Ok(handle) => match handle.as_raw() {
            RawWindowHandle::Win32(win32) => win32.hwnd.get(),
            _ => {
                let mut view = view;
                view.video_layer_note = "视频层创建失败：非 Win32 窗口句柄".into();
                return view;
            }
        },
        Err(err) => {
            let mut view = view;
            view.video_layer_note = format!("视频层创建失败：窗口句柄获取失败：{err}");
            return view;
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
    let tx = first_frame_tx.clone();
    let on_presented = Box::new(move |generation: u64| {
        let _ = tx.send(Action::FirstFramePresented { generation });
    });
    match tmpv_platform::windows_video::VideoLayer::new(
        hwnd,
        &player.borrow(),
        Arc::clone(&assembly.generation),
        on_presented,
    ) {
        Ok(layer) => {
            let layer = Arc::new(layer);
            // 缩放结束主动刷新当前帧（视频/图片同一路径）。
            if let Some(guard) = &guard_for_resize {
                let refresh_layer = Arc::clone(&layer);
                guard.set_resize_end_callback(Box::new(move || {
                    refresh_layer.refresh_current_frame();
                }));
            }
            let layout_layer = Arc::clone(&layer);
            let status_layer = Arc::clone(&layer);
            let scale_assembly = Rc::clone(assembly);
            let mut view = view
                .with_layout_sink(Box::new(move |layout, scale, background| {
                    scale_assembly.scale.set(scale);
                    layout_layer.set_layout(tmpv_platform::windows_video::VideoLayout {
                        window: layout.window,
                        video: layout.video,
                        scale,
                        background,
                    });
                }))
                .with_video_status_probe(Box::new(move || status_layer.status()));
            view.video_layer_note = String::new();
            view
        }
        Err(err) => {
            let mut view = view;
            view.video_layer_note = format!("视频层创建失败：{err}");
            view
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn attach_video_layer(
    view: TmpvView,
    _window: &gpui::Window,
    _player: &Option<Rc<RefCell<Player>>>,
    _assembly: &Rc<Assembly>,
    _first_frame_tx: &std::sync::mpsc::Sender<Action>,
) -> TmpvView {
    view
}
