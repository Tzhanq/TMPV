//! 组装入口：接线 core / player / platform / ui，不堆业务逻辑。
//!
//! 用法：tmpv [媒体文件...]
//! 无显示环境冒烟：tmpv --smoke（只验证 libmpv 创建与版本，不开窗口）

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{App, AppContext, Bounds, QuitMode, TaskExt, WindowBounds, WindowOptions, px, size};
use tmpv_core::{Action, AppState, Effect};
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
    dispatch_effects(&player, initial_effects);

    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(1240.0), px(720.0)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(480.0), px(300.0))),
                    ..Default::default()
                },
                move |_, cx| cx.new(|_| TmpvView::new(state, sink, note)),
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}

fn dispatch_effects(player: &Option<Rc<RefCell<Player>>>, effects: Vec<Effect>) {
    for effect in effects {
        match &effect {
            Effect::SetWindowRect(_) | Effect::SetFullscreen(_) | Effect::SetPlaylistVisible(_) => {
                // 窗口类效果归平台层；原型阶段平台层未接 GPUI 窗口，
                // 如实记录，不假装已生效。
                eprintln!("平台效果未接线（原型）：{effect:?}");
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
