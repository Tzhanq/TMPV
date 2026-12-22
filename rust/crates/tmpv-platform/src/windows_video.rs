//! Windows 视频层：libmpv D3D11 Render API + DirectComposition。
//!
//! 路线（用户 2026-12-22 确认「视频放下面」）：同一 HWND 两层
//! DirectComposition 目标——下层给本模块，上层给 GPUI 透明界面
//! （vendored patch 一行，见 `vendor/README.md`）。
//!
//! 下层内部再分两层（结构上永不露空）：
//! - 底色视觉：覆盖整个窗口，颜色读 core 主题单一数据源，
//!   跟随黑白主题。视频没帧/加载中/布局未跟上时露的是主题底色，
//!   永不透桌面、永不黑屏。
//! - 视频视觉：只覆盖视频区矩形，盖在底色之上。
//!
//! 布局事务（黑屏/透明闪烁的根源修复）：布局、帧、呈现统一管理。
//! core 算一份完整布局经 `set_layout` 送入；渲染线程按事务执行
//! 准备表面 → 渲染帧 → 挂内容 → 提交偏移 → 呈现，Present 必须在
//! SetContent/Commit 之后（之前呈现帧可能被系统丢弃）。渲染失败
//! 不丢布局意图：保留旧画面 + 待办布局，新帧到达自动重试
//! （图片/暂停无新帧时靠待办重试，不靠用户点列表重新加载）。
//! 事务错误不杀线程：写进共享状态供界面统一提示，下一帧重试。

#![cfg(target_os = "windows")]

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::JoinHandle;

use tmpv_core::{Rect, Size};
use tmpv_player::Player;
use tmpv_player::render::RenderHandle;
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext, ID3D11RenderTargetView, ID3D11Texture2D,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, DXGI_PRESENT, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
    IDXGIDevice, IDXGIFactory2, IDXGISwapChain1,
};
use windows::core::Interface;

/// 一份完整布局（core 计算）：窗口尺寸、视频矩形、主题底色。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VideoLayout {
    pub window: Size,
    pub video: Rect,
    pub scale: f32,
    /// 主题底色 0xRRGGBB，读 core theme_colors，与界面同源。
    pub background: u32,
}

enum Msg {
    Layout(VideoLayout),
    /// 缩放结束等时机主动刷新当前帧（播放/暂停/图片同一路径，
    /// 不靠新帧到达；图片无新帧是反复缩放黑屏的为什么）。
    RefreshCurrentFrame,
    Shutdown,
}

#[derive(Default)]
struct Wake {
    pending: Mutex<bool>,
    condvar: Condvar,
}

impl Wake {
    fn wake(&self) {
        *self.pending.lock().expect("唤醒锁") = true;
        self.condvar.notify_all();
    }
    fn wait(&self) {
        let mut pending = self.pending.lock().expect("唤醒锁");
        while !*pending {
            pending = self.condvar.wait(pending).expect("唤醒锁");
        }
        *pending = false;
    }
    fn try_take(&self) -> bool {
        let mut pending = self.pending.lock().expect("唤醒锁");
        let taken = *pending;
        *pending = false;
        taken
    }
}

unsafe extern "C" fn on_mpv_update(ctx: *mut c_void) {
    // SAFETY: ctx 指向渲染线程存活期间有效的 Wake，清除回调后不再调用。
    let wake = unsafe { &*(ctx as *const Wake) };
    wake.wake();
}

/// Windows 视频层句柄：组装层持有，布局变化时调用 `set_layout`。
pub struct VideoLayer {
    // Mutex 包 Sender 使句柄可跨线程共享（缩放结束回调在窗口过程里调用）。
    tx: Mutex<Sender<Msg>>,
    wake: Arc<Wake>,
    status: Arc<Mutex<Option<String>>>,
    thread: Option<JoinHandle<()>>,
}

impl VideoLayer {
    /// 在给定 HWND 上创建视频层。player 必须已设置 vo=libmpv。
    /// on_presented：每代次首帧 Present 成功后回调代次（首帧门控）。
    pub fn new(
        hwnd: isize,
        player: &Player,
        generation: Arc<AtomicU64>,
        on_presented: Box<dyn Fn(u64) + Send>,
    ) -> Result<Self, String> {
        let (tx, rx) = channel::<Msg>();
        let wake = Arc::new(Wake::default());
        let status = Arc::new(Mutex::new(None));
        let (device, context) = create_device()?;
        // SAFETY: device 是刚创建的 ID3D11Device，未用 SINGLETHREADED。
        let render = unsafe {
            RenderHandle::new_d3d11(player, device.as_raw())
                .map_err(|e| format!("mpv D3D11 渲染上下文创建失败：{e}"))?
        };
        // DirectComposition 同步创建：失败直接返回 Err，界面如实提示。
        let comp = create_composition(hwnd, &device)?;
        let thread_wake = Arc::clone(&wake);
        let thread_status = Arc::clone(&status);
        let thread = std::thread::Builder::new()
            .name("tmpv-video".into())
            .spawn(move || {
                run(
                    device,
                    context,
                    render,
                    comp,
                    rx,
                    RunContext {
                        wake: &thread_wake,
                        status: &thread_status,
                        generation: &generation,
                        on_presented: &on_presented,
                    },
                );
            })
            .map_err(|e| format!("视频渲染线程创建失败：{e}"))?;
        Ok(Self {
            tx: Mutex::new(tx),
            wake,
            status,
            thread: Some(thread),
        })
    }

    pub fn set_layout(&self, layout: VideoLayout) {
        let _ = self.tx.lock().expect("发送锁").send(Msg::Layout(layout));
        self.wake.wake();
    }

    /// 主动刷新当前帧：缩放结束（WM_EXITSIZEMOVE）由组装层调用。
    pub fn refresh_current_frame(&self) {
        let _ = self
            .tx
            .lock()
            .expect("发送锁")
            .send(Msg::RefreshCurrentFrame);
        self.wake.wake();
    }

    /// 渲染线程最近错误（界面统一提示）；无错误为 None。
    pub fn status(&self) -> Option<String> {
        self.status.lock().expect("状态锁").clone()
    }
}

impl Drop for VideoLayer {
    fn drop(&mut self) {
        let _ = self.tx.lock().expect("发送锁").send(Msg::Shutdown);
        self.wake.wake();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn create_device() -> Result<(ID3D11Device, ID3D11DeviceContext), String> {
    let mut device: Option<ID3D11Device> = None;
    let mut context: Option<ID3D11DeviceContext> = None;
    let mut level = D3D_FEATURE_LEVEL::default();
    // SAFETY: 输出指针有效；不传 SINGLETHREADED，d3d11va 直通需要多线程保护。
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&[D3D_FEATURE_LEVEL_11_0]),
            D3D11_SDK_VERSION,
            Some(&mut device),
            Some(&mut level),
            Some(&mut context),
        )
    }
    .map_err(|e| format!("D3D11 设备创建失败：{e}"))?;
    Ok((
        device.ok_or_else(|| "D3D11 设备创建返回空".to_string())?,
        context.ok_or_else(|| "D3D11 设备上下文创建返回空".to_string())?,
    ))
}

struct Surface {
    swap_chain: IDXGISwapChain1,
    width: u32,
    height: u32,
}

struct Composition {
    device: IDCompositionDevice,
    underlay: IDCompositionVisual,
    video: IDCompositionVisual,
    // 目标与根视觉必须与子视觉同存活。
    _root: IDCompositionVisual,
    _target: IDCompositionTarget,
}

// SAFETY: Composition 在主线程创建后整体移交渲染线程，之后只在
// 渲染线程使用；DirectComposition 对象支持跨线程调用（free-threaded）。
unsafe impl Send for Composition {}

fn create_composition(hwnd: isize, device: &ID3D11Device) -> Result<Composition, String> {
    let hwnd = HWND(hwnd as *mut c_void);
    let dxgi_device: IDXGIDevice = device
        .cast()
        .map_err(|e| format!("IDXGIDevice 获取失败：{e}"))?;
    // SAFETY: dxgi_device 有效；topmost=false 把本层放下层，
    // GPUI 透明界面经 vendored patch 在上层（见模块说明）。
    let comp_device: IDCompositionDevice = unsafe { DCompositionCreateDevice(&dxgi_device) }
        .map_err(|e| format!("DirectComposition 设备创建失败：{e}"))?;
    let comp_target: IDCompositionTarget = unsafe { comp_device.CreateTargetForHwnd(hwnd, false) }
        .map_err(|e| format!("DirectComposition 目标创建失败：{e}"))?;
    let root: IDCompositionVisual = unsafe { comp_device.CreateVisual() }
        .map_err(|e| format!("DirectComposition 根视觉创建失败：{e}"))?;
    let underlay: IDCompositionVisual = unsafe { comp_device.CreateVisual() }
        .map_err(|e| format!("DirectComposition 底色视觉创建失败：{e}"))?;
    let video: IDCompositionVisual = unsafe { comp_device.CreateVisual() }
        .map_err(|e| format!("DirectComposition 视频视觉创建失败：{e}"))?;
    // SAFETY: 视觉均有效；先加底色再加视频，视频盖在底色之上。
    unsafe {
        root.AddVisual(&underlay, false, None::<&IDCompositionVisual>)
            .map_err(|e| format!("底色视觉挂载失败：{e}"))?;
        root.AddVisual(&video, true, &underlay)
            .map_err(|e| format!("视频视觉挂载失败：{e}"))?;
        comp_target
            .SetRoot(&root)
            .map_err(|e| format!("DirectComposition SetRoot 失败：{e}"))?;
    }
    Ok(Composition {
        device: comp_device,
        underlay,
        video,
        _root: root,
        _target: comp_target,
    })
}

/// 开发日志开关：TMPV_DEBUG_LOG=1 才写 tmpv-video.log，默认关。
/// 正式错误走共享状态供界面统一提示，不靠日志文件。
fn debug_log(message: &str) {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    let enabled = *ENABLED.get_or_init(|| std::env::var_os("TMPV_DEBUG_LOG").is_some());
    if !enabled {
        return;
    }
    use std::io::Write;
    let dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(std::env::temp_dir);
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("tmpv-video.log"))
    {
        let _ = writeln!(file, "{message}");
    }
}

/// 渲染线程状态：已提交表面 + 待办布局。待办不丢，新帧重试。
struct LayerState {
    underlay: Option<Surface>,
    underlay_bg: Option<u32>,
    video: Option<Surface>,
    /// 已提交的视频矩形（物理像素偏移）。
    committed_video: Option<VideoLayout>,
    /// 待办布局：事务未完成（无帧/失败）时保留，新帧到达重试。
    pending: Option<VideoLayout>,
    /// 待刷新当前帧：布局事务完成或缩放结束置位，成功呈现才清。
    refresh_pending: bool,
}

/// 渲染线程上下文：组装层注入的共享句柄打包，避免散参数。
struct RunContext<'a> {
    wake: &'a Arc<Wake>,
    status: &'a Arc<Mutex<Option<String>>>,
    generation: &'a Arc<AtomicU64>,
    on_presented: &'a (dyn Fn(u64) + Send),
}

fn run(
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    render: RenderHandle,
    comp: Composition,
    rx: Receiver<Msg>,
    ctx: RunContext<'_>,
) {
    let RunContext {
        wake,
        status,
        generation,
        on_presented,
    } = ctx;
    // SAFETY: wake 在本线程存活期间有效，退出前清除回调。
    unsafe { render.set_update_callback(Some(on_mpv_update), Arc::as_ptr(wake) as *mut c_void) };

    let mut notified_generation = 0u64;
    let mut state = LayerState {
        underlay: None,
        underlay_bg: None,
        video: None,
        committed_video: None,
        pending: None,
        refresh_pending: false,
    };

    'outer: loop {
        // 合并全部待处理布局，只保留最新一份（布局意图不丢）。
        loop {
            match rx.try_recv() {
                Ok(Msg::Layout(layout)) => state.pending = Some(layout),
                Ok(Msg::RefreshCurrentFrame) => state.refresh_pending = true,
                Ok(Msg::Shutdown) => break 'outer,
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break 'outer,
            }
        }

        let mut presented = false;
        // 先执行布局事务（含待办重试），再呈现新帧。
        if let Some(layout) = state.pending {
            match apply_layout(&device, &context, &render, &comp, &mut state, layout) {
                Ok(done) => {
                    set_status(status, None);
                    if done {
                        state.pending = None;
                        presented = true;
                        // 布局变了就刷新当前帧：双缓冲两面都填，
                        // 暂停/图片无新帧也不黑（横竖/视频图片同路）。
                        state.refresh_pending = true;
                    }
                    // done=false：无帧可渲染，待办保留，底色层兜底，
                    // 新帧到达（wake）自动重试。
                }
                Err(err) => {
                    // 错误不杀线程：写状态供界面提示，待办保留重试。
                    debug_log(&format!("布局事务失败，保留待办重试：{err}"));
                    set_status(status, Some(err));
                }
            }
        }

        if state.pending.is_none() && state.refresh_pending {
            // 还没有表面（首帧未到）时保留待刷新，布局事务成功后执行。
            if let Some(surface) = &state.video {
                // 渲染当前帧并呈现两次填满双缓冲：缩放后合成
                // 翻到任一面都是当前画面，不露空白面。
                match present_frame(&render, surface, 0)
                    .and_then(|()| present_frame(&render, surface, 0))
                {
                    Ok(()) => {
                        state.refresh_pending = false;
                        presented = true;
                        set_status(status, None);
                    }
                    Err(err) => {
                        debug_log(&format!("当前帧刷新失败，保留重试：{err}"));
                        set_status(status, Some(err));
                    }
                }
            }
        }

        if state.pending.is_none()
            && !state.refresh_pending
            && let Some(surface) = &state.video
            && render.has_new_frame()
        {
            match present_frame(&render, surface, 1) {
                Ok(()) => {
                    presented = true;
                    set_status(status, None);
                }
                Err(err) => {
                    debug_log(&format!("帧呈现失败，下一帧重试：{err}"));
                    set_status(status, Some(err));
                }
            }
        }

        // 首帧门控：真实 Present 成功才通知组装层撤遮挡，
        // 每代次只通知一次；旧代次帧由 core 按代次丢弃。
        if presented {
            let current_gen = generation.load(Ordering::SeqCst);
            if current_gen != 0 && current_gen != notified_generation {
                notified_generation = current_gen;
                on_presented(current_gen);
            }
        }

        if !presented && !wake.try_take() {
            match rx.try_recv() {
                Ok(Msg::Layout(layout)) => {
                    state.pending = Some(layout);
                    continue;
                }
                Ok(Msg::RefreshCurrentFrame) => {
                    state.refresh_pending = true;
                    continue;
                }
                Ok(Msg::Shutdown) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    break 'outer;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
            // 待办未完成时不能睡死：无帧也周期重试（图片/暂停场景）。
            if state.pending.is_some() || (state.refresh_pending && state.video.is_some()) {
                std::thread::sleep(std::time::Duration::from_millis(50));
            } else {
                wake.wait();
            }
        }
    }

    // SAFETY: 清除回调后 Wake 才可释放；render 随后在本线程释放。
    unsafe { render.set_update_callback(None, std::ptr::null_mut()) };
    drop(render);
}

fn set_status(status: &Arc<Mutex<Option<String>>>, value: Option<String>) {
    let mut guard = status.lock().expect("状态锁");
    if *guard != value {
        *guard = value;
    }
}

fn physical(value: f32, scale: f32) -> u32 {
    ((value * scale).round() as i64).max(1) as u32
}

/// 布局事务：底色层先就绪（永不露空），再视频表面。
/// 返回 Ok(true) 事务完成；Ok(false) 无帧可渲染、待办保留重试。
fn apply_layout(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    render: &RenderHandle,
    comp: &Composition,
    state: &mut LayerState,
    layout: VideoLayout,
) -> Result<bool, String> {
    // 1. 底色层：覆盖整个窗口，颜色读主题。尺寸/颜色变才重画。
    let win_w = physical(layout.window.width, layout.scale);
    let win_h = physical(layout.window.height, layout.scale);
    let underlay_stale = state
        .underlay
        .as_ref()
        .is_none_or(|s| s.width != win_w || s.height != win_h)
        || state.underlay_bg != Some(layout.background);
    if underlay_stale {
        let chain = create_swap_chain(device, win_w, win_h)?;
        clear_chain(device, context, &chain, layout.background)?;
        // SAFETY: 视觉有效；挂内容后与视频偏移同一次 Commit（见下）。
        unsafe {
            comp.underlay
                .SetContent(&chain)
                .map_err(|e| format!("底色视觉 SetContent 失败：{e}"))?;
            comp.underlay
                .SetOffsetX2(0.0)
                .map_err(|e| format!("底色视觉偏移失败：{e}"))?;
            comp.underlay
                .SetOffsetY2(0.0)
                .map_err(|e| format!("底色视觉偏移失败：{e}"))?;
        }
        present_chain(&chain, 0)?;
        state.underlay = Some(Surface {
            swap_chain: chain,
            width: win_w,
            height: win_h,
        });
        state.underlay_bg = Some(layout.background);
    }

    // 2. 视频表面：尺寸变才换链。顺序写死：
    //    准备表面 → 渲染帧 → 挂内容 → 提交偏移 → 呈现。
    let vid_w = physical(layout.video.size.width, layout.scale);
    let vid_h = physical(layout.video.size.height, layout.scale);
    let size_changed = state
        .video
        .as_ref()
        .is_none_or(|s| s.width != vid_w || s.height != vid_h);
    if size_changed {
        let chain = create_swap_chain(device, vid_w, vid_h)?;
        // 先渲染当前帧进新链；无帧（未加载/加载中）保留旧画面与
        // 待办，底色层兜底，新帧到达重试，不丢布局意图。
        if render_into(render, &chain).is_err() {
            commit(comp)?;
            return Ok(false);
        }
        // SAFETY: 视觉有效；挂内容 + 偏移同一次 Commit，之后才 Present。
        unsafe {
            comp.video
                .SetContent(&chain)
                .map_err(|e| format!("视频视觉 SetContent 失败：{e}"))?;
            set_video_offset(comp, layout)?;
        }
        commit(comp)?;
        present_chain(&chain, 0)?;
        render.report_swap();
        state.video = Some(Surface {
            swap_chain: chain,
            width: vid_w,
            height: vid_h,
        });
    } else {
        // 尺寸不变只移偏移（播放列表开关等），一次提交。
        // SAFETY: 视觉有效。
        unsafe { set_video_offset(comp, layout)? };
        commit(comp)?;
    }
    state.committed_video = Some(layout);
    Ok(true)
}

/// SAFETY: 调用方保证 comp.video 有效。
unsafe fn set_video_offset(comp: &Composition, layout: VideoLayout) -> Result<(), String> {
    // SAFETY: 见函数约定；偏移为物理像素。
    unsafe {
        comp.video
            .SetOffsetX2(layout.video.x * layout.scale)
            .map_err(|e| format!("视频视觉 SetOffsetX 失败：{e}"))?;
        comp.video
            .SetOffsetY2(layout.video.y * layout.scale)
            .map_err(|e| format!("视频视觉 SetOffsetY 失败：{e}"))?;
    }
    Ok(())
}

fn commit(comp: &Composition) -> Result<(), String> {
    // SAFETY: comp.device 有效。
    unsafe { comp.device.Commit() }.map_err(|e| format!("DirectComposition Commit 失败：{e}"))
}

fn render_into(render: &RenderHandle, chain: &IDXGISwapChain1) -> Result<(), String> {
    // SAFETY: 后缓冲与 init device 同设备，格式满足 render_d3d11.h。
    let tex: ID3D11Texture2D =
        unsafe { chain.GetBuffer(0) }.map_err(|e| format!("交换链后缓冲获取失败：{e}"))?;
    // SAFETY: tex 满足 render_d3d11.h 全部要求。
    unsafe { render.render_d3d11(tex.as_raw()) }.map_err(|e| format!("mpv D3D11 渲染失败：{e}"))
}

fn present_chain(chain: &IDXGISwapChain1, sync_interval: u32) -> Result<(), String> {
    // SAFETY: chain 有效。
    unsafe { chain.Present(sync_interval, DXGI_PRESENT(0)) }
        .ok()
        .map_err(|e| format!("交换链 Present 失败：{e}"))
}

fn present_frame(
    render: &RenderHandle,
    surface: &Surface,
    sync_interval: u32,
) -> Result<(), String> {
    render_into(render, &surface.swap_chain)?;
    present_chain(&surface.swap_chain, sync_interval)?;
    render.report_swap();
    Ok(())
}

/// 底色层清屏为主题底色（0xRRGGBB，不透明）。
fn clear_chain(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    chain: &IDXGISwapChain1,
    background: u32,
) -> Result<(), String> {
    // SAFETY: 后缓冲有效。
    let tex: ID3D11Texture2D =
        unsafe { chain.GetBuffer(0) }.map_err(|e| format!("底色后缓冲获取失败：{e}"))?;
    let mut rtv: Option<ID3D11RenderTargetView> = None;
    // SAFETY: tex 为 RENDER_TARGET 输出纹理，desc 传 None 用默认。
    unsafe {
        device
            .CreateRenderTargetView(&tex, None, Some(&mut rtv))
            .map_err(|e| format!("底色渲染目标创建失败：{e}"))?;
    }
    let rtv = rtv.ok_or_else(|| "底色渲染目标创建返回空".to_string())?;
    let color = [
        ((background >> 16) & 0xff) as f32 / 255.0,
        ((background >> 8) & 0xff) as f32 / 255.0,
        (background & 0xff) as f32 / 255.0,
        1.0,
    ];
    // SAFETY: rtv 有效，color 为 RGBA。
    unsafe { context.ClearRenderTargetView(&rtv, &color) };
    Ok(())
}

fn create_swap_chain(
    device: &ID3D11Device,
    width: u32,
    height: u32,
) -> Result<IDXGISwapChain1, String> {
    // SAFETY: 工厂创建参数有效。
    let factory: IDXGIFactory2 = unsafe { CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)) }
        .map_err(|e| format!("DXGI 工厂创建失败：{e}"))?;
    let desc = DXGI_SWAP_CHAIN_DESC1 {
        Width: width,
        Height: height,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        Stereo: false.into(),
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 2,
        Scaling: DXGI_SCALING_STRETCH,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
        // 不透明：忽略 alpha，避免 mpv 写出的 alpha=0 让画面被合成成透明。
        AlphaMode: DXGI_ALPHA_MODE_IGNORE,
        Flags: 0,
    };
    // SAFETY: device 与 desc 有效。
    unsafe { factory.CreateSwapChainForComposition(device, &desc, None) }
        .map_err(|e| format!("组合交换链创建失败：{e}"))
}
