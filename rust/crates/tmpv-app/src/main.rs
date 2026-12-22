//! 组装入口：接线 core / player / platform / ui，不堆业务逻辑。
//!
//! 用法：tmpv [媒体文件...]
//! 无显示环境冒烟：tmpv --smoke（只验证 libmpv 创建与版本，不开窗口）

// 正式版（release）不弹控制台窗口；debug 保留控制台方便看日志。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    App, AppContext, Bounds, QuitMode, TaskExt, WindowBackgroundAppearance, WindowBounds,
    WindowOptions, px, size,
};
use tmpv_core::{Action, AppState, Effect, Size};
use tmpv_player::Player;
use tmpv_ui::TmpvView;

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

    let mut state = AppState::default();
    let paths: Vec<PathBuf> = args.into_iter().map(PathBuf::from).collect();
    let initial_effects = if paths.is_empty() {
        Vec::new()
    } else {
        state.reduce(Action::OpenPaths(paths))
    };

    let sink_player = player.clone();
    let sink = Box::new(move |effects: Vec<Effect>| {
        dispatch_effects(&sink_player, effects);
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

    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(1240.0), px(720.0)), cx);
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
                    cx.new(|_| {
                        let view = TmpvView::new(state, sink, note);
                        let view = attach_video_layer(view, window, &layer_player);
                        dispatch_effects(&layer_player, initial_effects);
                        view
                    })
                },
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}

fn dispatch_effects(player: &Option<Rc<RefCell<Player>>>, effects: Vec<Effect>) {
    for effect in effects {
        match &effect {
            Effect::SetWindowRect(_) | Effect::SetFullscreen(_) => {
                // 窗口类效果归平台层；全屏已由 UI 调 GPUI 窗口切换，
                // 无边框矩形待平台接线。未接线前静默，不刷控制台、
                // 不假装已生效（状态如实标注在平台能力说明里）。
            }
            _ => {
                if let Some(player) = player
                    && let Err(err) = player.borrow().apply_effect(&effect)
                {
                    eprintln!("播放效果执行失败：{err}");
                }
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

/// 媒体尺寸探针：查 libmpv dwidth/dheight，UI 回灌 core 决定横竖套。
fn media_size_probe(player: &Option<Rc<RefCell<Player>>>) -> tmpv_ui::MediaSizeProbe {
    let player = player.clone();
    Box::new(move || {
        let player = player.as_ref()?;
        let player = player.borrow();
        let width = player.get_property_double("dwidth")?;
        let height = player.get_property_double("dheight")?;
        (width > 0.0 && height > 0.0).then(|| Size::new(width as f32, height as f32))
    })
}

/// Windows：创建 D3D11 视频层并接矩形回调；失败如实提示并保留状态文字。
#[cfg(target_os = "windows")]
fn attach_video_layer(
    view: TmpvView,
    window: &gpui::Window,
    player: &Option<Rc<RefCell<Player>>>,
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
    // 最小尺寸守卫与视频层独立：守卫失败只影响最小尺寸，如实记日志。
    let guard = match tmpv_platform::windows_min_size::MinSizeGuard::install(hwnd) {
        Ok(guard) => Some(Rc::new(guard)),
        Err(err) => {
            eprintln!("{err}");
            None
        }
    };
    let view = view.with_media_size_probe(media_size_probe(&Some(Rc::clone(player))));
    let view = match guard {
        Some(guard) => view.with_orientation_sink(Box::new(move |orientation| {
            guard.set_orientation(orientation);
        })),
        None => view,
    };
    match tmpv_platform::windows_video::VideoLayer::new(hwnd, &player.borrow()) {
        Ok(layer) => {
            let layer = Rc::new(layer);
            let rect_layer = Rc::clone(&layer);
            let mut view = view.with_video_rect_sink(Box::new(move |rect, scale| {
                rect_layer.set_rect(rect, scale);
            }));
            view.video_layer_note = String::new();
            // layer 随闭包存活到窗口关闭；view 持有回调即持有 layer。
            let _ = layer;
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
    player: &Option<Rc<RefCell<Player>>>,
) -> TmpvView {
    view.with_media_size_probe(media_size_probe(player))
}
