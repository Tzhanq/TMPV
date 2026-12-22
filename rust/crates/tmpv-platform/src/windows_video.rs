//! Windows 视频层：libmpv D3D11 Render API + DirectComposition。
//!
//! 路线（用户 2026-12-22 确认「视频放下面」）：同一 HWND 两层
//! DirectComposition 目标——下层给本模块的原生视频，上层给 GPUI
//! 透明界面。GPUI 0.3.0 的 D3D11 渲染器默认占下层，经 vendored
//! patch 一行（`CreateTargetForHwnd(hwnd, true)`）改到上层，
//! 见 `vendor/README.md`。本模块用 `CreateTargetForHwnd(hwnd, false)`
//! 占下层，只覆盖视频区矩形；界面视频区透明露出下层画面，
//! 顶栏/工具栏/播放列表不透明。全屏时工具栏/播放列表弹出来
//! 盖在视频上，视频不缩不动。
//!
//! 线程模型：独立渲染线程持有 D3D11 设备、交换链与 mpv 渲染上下文；
//! mpv update callback 只唤醒线程；布局更新只保留最新矩形。

#![cfg(target_os = "windows")]

use std::ffi::c_void;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

use tmpv_core::Rect;
use tmpv_player::Player;
use tmpv_player::render::RenderHandle;
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext, ID3D11Texture2D,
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

enum Msg {
    Rect(Rect, f32),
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

/// Windows 视频层句柄：组装层持有，矩形变化时调用 `set_rect`。
pub struct VideoLayer {
    tx: Sender<Msg>,
    wake: Arc<Wake>,
    thread: Option<JoinHandle<()>>,
}

impl VideoLayer {
    /// 在给定 HWND 上创建视频层。player 必须已设置 vo=libmpv。
    pub fn new(hwnd: isize, player: &Player) -> Result<Self, String> {
        let (tx, rx) = channel::<Msg>();
        let wake = Arc::new(Wake::default());
        // 渲染上下文在主线程创建（需要 &Player），随后移交渲染线程。
        let device = create_device()?;
        // SAFETY: device 是刚创建的 ID3D11Device，未用 SINGLETHREADED。
        let render = unsafe {
            RenderHandle::new_d3d11(player, device.as_raw())
                .map_err(|e| format!("mpv D3D11 渲染上下文创建失败：{e}"))?
        };
        // DirectComposition 目标/视觉同步创建：失败直接返回 Err，
        // 组装层把原因写进界面状态文字，不静默黑屏。
        let comp = create_composition(hwnd, &device)?;
        let thread_wake = Arc::clone(&wake);
        let thread = std::thread::Builder::new()
            .name("tmpv-video".into())
            .spawn(move || {
                if let Err(err) = run(device, render, comp, rx, &thread_wake) {
                    log_line(&format!("Windows 视频层退出：{err}"));
                }
            })
            .map_err(|e| format!("视频渲染线程创建失败：{e}"))?;
        Ok(Self {
            tx,
            wake,
            thread: Some(thread),
        })
    }

    pub fn set_rect(&self, rect: Rect, scale_factor: f32) {
        let _ = self.tx.send(Msg::Rect(rect, scale_factor));
        self.wake.wake();
    }
}

impl Drop for VideoLayer {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Shutdown);
        self.wake.wake();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn create_device() -> Result<ID3D11Device, String> {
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
    device.ok_or_else(|| "D3D11 设备创建返回空".to_string())
}

struct Surface {
    swap_chain: IDXGISwapChain1,
    width: u32,
    height: u32,
}

struct Composition {
    device: IDCompositionDevice,
    visual: IDCompositionVisual,
    // 目标必须与视觉同存活。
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
    // SAFETY: dxgi_device 有效；topmost=false 把视频视觉放下层，
    // GPUI 透明界面经 vendored patch 在上层（见模块说明）。
    let comp_device: IDCompositionDevice = unsafe { DCompositionCreateDevice(&dxgi_device) }
        .map_err(|e| format!("DirectComposition 设备创建失败：{e}"))?;
    let comp_target: IDCompositionTarget = unsafe { comp_device.CreateTargetForHwnd(hwnd, false) }
        .map_err(|e| format!("DirectComposition 目标创建失败：{e}"))?;
    let comp_visual: IDCompositionVisual = unsafe { comp_device.CreateVisual() }
        .map_err(|e| format!("DirectComposition 视觉创建失败：{e}"))?;
    unsafe { comp_target.SetRoot(&comp_visual) }
        .map_err(|e| format!("DirectComposition SetRoot 失败：{e}"))?;
    Ok(Composition {
        device: comp_device,
        visual: comp_visual,
        _target: comp_target,
    })
}

/// 诊断日志：写到 exe 同目录 tmpv-video.log（失败静默，不影响播放）。
fn log_line(message: &str) {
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

fn run(
    device: ID3D11Device,
    render: RenderHandle,
    comp: Composition,
    rx: Receiver<Msg>,
    wake: &Arc<Wake>,
) -> Result<(), String> {
    let comp_device = comp.device;
    let comp_visual = comp.visual;
    let _comp_target = comp._target;

    // SAFETY: wake 在本线程存活期间有效，退出前清除回调。
    unsafe { render.set_update_callback(Some(on_mpv_update), Arc::as_ptr(wake) as *mut c_void) };

    let mut surface: Option<Surface> = None;
    let mut presented_once = false;
    let mut rect: Option<(Rect, f32)> = None;
    let mut dirty_layout = false;

    'outer: loop {
        // 先处理全部待处理消息，只保留最新矩形。
        loop {
            match rx.try_recv() {
                Ok(Msg::Rect(r, scale)) => {
                    rect = Some((r, scale));
                    dirty_layout = true;
                }
                Ok(Msg::Shutdown) => break 'outer,
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break 'outer,
            }
        }

        if dirty_layout {
            dirty_layout = false;
            if let Some((r, scale)) = rect {
                apply_layout(
                    &device,
                    &render,
                    &comp_device,
                    &comp_visual,
                    &mut surface,
                    r,
                    scale,
                )?;
            }
        }

        let mut presented = false;
        if let Some(surface) = &surface
            && render.has_new_frame()
        {
            // SAFETY: 后缓冲纹理与 init device 同设备，格式
            // B8G8R8A8_UNORM、RENDER_TARGET 输出，满足 render_d3d11.h。
            let tex: ID3D11Texture2D = unsafe { surface.swap_chain.GetBuffer(0) }
                .map_err(|e| format!("交换链后缓冲获取失败：{e}"))?;
            unsafe { render.render_d3d11(tex.as_raw()) }
                .map_err(|e| format!("mpv D3D11 渲染失败：{e}"))?;
            // SAFETY: swap_chain 有效，sync interval 1 跟随垂直同步。
            unsafe { surface.swap_chain.Present(1, DXGI_PRESENT(0)) }
                .ok()
                .map_err(|e| format!("交换链 Present 失败：{e}"))?;
            render.report_swap();
            presented = true;
            if !presented_once {
                presented_once = true;
                log_line(&format!(
                    "首帧已 Present：{}x{}",
                    surface.width, surface.height
                ));
            }
        }

        if !presented && !wake.try_take() {
            // 无新帧也无新消息时阻塞等待，update callback 或 set_rect 唤醒。
            // 先再查一次消息，避免刚到的矩形被睡过去。
            match rx.try_recv() {
                Ok(Msg::Rect(r, scale)) => {
                    rect = Some((r, scale));
                    dirty_layout = true;
                    continue;
                }
                Ok(Msg::Shutdown) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    break 'outer;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
            wake.wait();
        }
    }

    // SAFETY: 清除回调后 Wake 才可释放；render 随后在本线程释放。
    unsafe { render.set_update_callback(None, std::ptr::null_mut()) };
    drop(render);
    Ok(())
}

/// 布局应用（Iris 经验）：只保留最新矩形（调用方已合并）；
/// 尺寸变化时先建新交换链、把当前帧渲染进新链并 Present，
/// 成功后才一次提交新内容+偏移，旧画面在此之前一直保留，
/// 反复拉扯不露黑底/透明。无帧可渲染时保留旧链等下一帧。
fn apply_layout(
    device: &ID3D11Device,
    render: &RenderHandle,
    comp_device: &IDCompositionDevice,
    comp_visual: &IDCompositionVisual,
    surface: &mut Option<Surface>,
    rect: Rect,
    scale: f32,
) -> Result<(), String> {
    let width = ((rect.size.width * scale).round() as i64).max(1) as u32;
    let height = ((rect.size.height * scale).round() as i64).max(1) as u32;
    match surface {
        None => {
            let swap_chain = create_swap_chain(device, width, height)?;
            // SAFETY: visual/target/device 均有效。
            unsafe {
                comp_visual
                    .SetContent(&swap_chain)
                    .map_err(|e| format!("视觉 SetContent 失败：{e}"))?;
            }
            *surface = Some(Surface {
                swap_chain,
                width,
                height,
            });
        }
        Some(s) if s.width != width || s.height != height => {
            let new_chain = create_swap_chain(device, width, height)?;
            // SAFETY: 后缓冲与 init device 同设备，格式满足 render_d3d11.h。
            let tex: ID3D11Texture2D = unsafe { new_chain.GetBuffer(0) }
                .map_err(|e| format!("新交换链后缓冲获取失败：{e}"))?;
            match unsafe { render.render_d3d11(tex.as_raw()) } {
                Ok(()) => {
                    // SAFETY: new_chain 有效；resize 首帧不等待垂直同步，
                    // 跟手优先，正常帧仍 Present(1)。
                    unsafe { new_chain.Present(0, DXGI_PRESENT(0)) }
                        .ok()
                        .map_err(|e| format!("新交换链 Present 失败：{e}"))?;
                    render.report_swap();
                    // SAFETY: visual 有效；新内容与下方偏移同一次 Commit。
                    unsafe {
                        comp_visual
                            .SetContent(&new_chain)
                            .map_err(|e| format!("视觉 SetContent 失败：{e}"))?;
                    }
                    *surface = Some(Surface {
                        swap_chain: new_chain,
                        width,
                        height,
                    });
                }
                Err(err) => {
                    // 无帧可渲染（未加载媒体等）：保留旧链画面，
                    // 只更新偏移，下一帧到达时主循环按旧尺寸呈现，
                    // 后续布局消息再重试新尺寸。不露黑底。
                    log_line(&format!("resize 首帧渲染未就绪，保留旧画面：{err}"));
                }
            }
        }
        _ => {}
    }
    // SAFETY: visual 有效；偏移为物理像素。
    unsafe {
        comp_visual
            .SetOffsetX2(rect.x * scale)
            .map_err(|e| format!("视觉 SetOffsetX 失败：{e}"))?;
        comp_visual
            .SetOffsetY2(rect.y * scale)
            .map_err(|e| format!("视觉 SetOffsetY 失败：{e}"))?;
        comp_device
            .Commit()
            .map_err(|e| format!("DirectComposition Commit 失败：{e}"))?;
    }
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
        // 视频不透明：忽略 alpha，避免 mpv 写出的 alpha=0 让画面被合成成透明。
        AlphaMode: DXGI_ALPHA_MODE_IGNORE,
        Flags: 0,
    };
    // SAFETY: device 与 desc 有效。
    unsafe { factory.CreateSwapChainForComposition(device, &desc, None) }
        .map_err(|e| format!("组合交换链创建失败：{e}"))
}
