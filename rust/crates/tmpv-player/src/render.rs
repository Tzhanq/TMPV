//! Render API 封装：平台各用最快原生后端（方案第 10 节修正）。
//!
//! - Windows：D3D11 后端（mpv 0.42+）+ DirectComposition 下层，
//!   代码结构在 tmpv-platform 的 windows 模块，本机 Linux 无法验证。
//! - macOS：OpenGL 后端 + CAOpenGLLayer 下层，未验证。
//! - Linux：OpenGL/EGL 后端。GPUI Linux（wgpu）不暴露 GL 上下文或
//!   原生子表面接口，帧如何进 GPUI 窗口是原型要验证的卡点；
//!   本模块先提供 GL 渲染上下文封装与软件渲染验证路径，
//!   软件渲染只作验证/兜底，绝不冒充流畅版默认路径。

use std::ffi::{CString, c_char, c_int, c_void};
use std::ptr::NonNull;

use crate::sys;
use crate::{MpvError, Player, check};

/// 窄能力渲染句柄：只有视频层持有，界面层拿不到。
pub struct RenderHandle {
    ctx: NonNull<sys::mpv_render_context>,
}

// SAFETY: 渲染上下文按约定只在渲染线程使用，移动所有权安全；
// 不提供 Sync，禁止多线程同时调用。
unsafe impl Send for RenderHandle {}

impl RenderHandle {
    fn create(player: &Player, params: &mut [sys::mpv_render_param]) -> Result<Self, MpvError> {
        let mut raw: *mut sys::mpv_render_context = std::ptr::null_mut();
        // SAFETY: params 以 MPV_RENDER_PARAM_INVALID 结尾，调用期间存活。
        check(unsafe {
            sys::mpv_render_context_create(&raw mut raw, player.raw_handle(), params.as_mut_ptr())
        })?;
        let ctx = NonNull::new(raw).ok_or(MpvError {
            code: -1,
            message: "mpv_render_context_create 返回空指针".into(),
        })?;
        Ok(Self { ctx })
    }

    /// 软件渲染上下文：帧画进 CPU 缓冲。仅用于无显示环境验证
    /// “libmpv 能解码并交付帧”，以及 GPU 异常兜底。
    pub fn new_software(player: &Player) -> Result<Self, MpvError> {
        let api = CString::new("sw").expect("常量字符串");
        let mut params = [
            sys::mpv_render_param {
                param_type: sys::MPV_RENDER_PARAM_API_TYPE,
                data: api.as_ptr() as *mut c_void,
            },
            sys::mpv_render_param {
                param_type: sys::MPV_RENDER_PARAM_INVALID,
                data: std::ptr::null_mut(),
            },
        ];
        Self::create(player, &mut params)
    }

    /// OpenGL 渲染上下文。调用方必须保证 GL 上下文在当前线程为
    /// current，且 `get_proc_address` 能解析 GL 函数。
    ///
    /// # Safety
    /// `get_proc_address` 必须是有效的 GL 函数解析回调，
    /// 且在渲染上下文存活期间保持可用。
    pub unsafe fn new_opengl(
        player: &Player,
        get_proc_address: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
        display: GlDisplay,
    ) -> Result<Self, MpvError> {
        let api = CString::new("opengl").expect("常量字符串");
        let mut init = sys::mpv_opengl_init_params {
            get_proc_address: Some(get_proc_address),
            get_proc_address_ctx: std::ptr::null_mut(),
        };
        let mut advanced: c_int = 1;
        let (display_type, display_ptr) = match display {
            GlDisplay::X11(ptr) => (sys::MPV_RENDER_PARAM_X11_DISPLAY, ptr),
            GlDisplay::Wayland(ptr) => (sys::MPV_RENDER_PARAM_WL_DISPLAY, ptr),
            GlDisplay::None => (sys::MPV_RENDER_PARAM_INVALID, std::ptr::null_mut()),
        };
        let mut params = vec![
            sys::mpv_render_param {
                param_type: sys::MPV_RENDER_PARAM_API_TYPE,
                data: api.as_ptr() as *mut c_void,
            },
            sys::mpv_render_param {
                param_type: sys::MPV_RENDER_PARAM_OPENGL_INIT_PARAMS,
                data: (&raw mut init).cast(),
            },
            sys::mpv_render_param {
                param_type: sys::MPV_RENDER_PARAM_ADVANCED_CONTROL,
                data: (&raw mut advanced).cast(),
            },
        ];
        if display_type != sys::MPV_RENDER_PARAM_INVALID {
            params.push(sys::mpv_render_param {
                param_type: display_type,
                data: display_ptr,
            });
        }
        params.push(sys::mpv_render_param {
            param_type: sys::MPV_RENDER_PARAM_INVALID,
            data: std::ptr::null_mut(),
        });
        Self::create(player, &mut params)
    }

    /// 是否有新帧待渲染（advanced control 模式下由渲染线程轮询/被唤醒后查）。
    pub fn has_new_frame(&self) -> bool {
        // SAFETY: ctx 有效。
        let flags = unsafe { sys::mpv_render_context_update(self.ctx.as_ptr()) };
        flags & sys::MPV_RENDER_UPDATE_FRAME != 0
    }

    /// 软件渲染一帧到 RGBA 缓冲，返回是否成功。
    pub fn render_software(
        &self,
        width: i32,
        height: i32,
        buffer: &mut [u8],
    ) -> Result<(), MpvError> {
        let mut size = [width, height];
        let format = CString::new("rgba").expect("常量字符串");
        let mut stride = (width * 4) as usize;
        let mut params = [
            sys::mpv_render_param {
                param_type: sys::MPV_RENDER_PARAM_SW_SIZE,
                data: size.as_mut_ptr().cast(),
            },
            sys::mpv_render_param {
                param_type: sys::MPV_RENDER_PARAM_SW_FORMAT,
                data: format.as_ptr() as *mut c_void,
            },
            sys::mpv_render_param {
                param_type: sys::MPV_RENDER_PARAM_SW_STRIDE,
                data: (&raw mut stride).cast(),
            },
            sys::mpv_render_param {
                param_type: sys::MPV_RENDER_PARAM_SW_POINTER,
                data: buffer.as_mut_ptr().cast(),
            },
            sys::mpv_render_param {
                param_type: sys::MPV_RENDER_PARAM_INVALID,
                data: std::ptr::null_mut(),
            },
        ];
        // SAFETY: buffer 长度由调用方保证 >= width*height*4，
        // params 以 INVALID 结尾。
        check(unsafe { sys::mpv_render_context_render(self.ctx.as_ptr(), params.as_mut_ptr()) })
    }

    /// OpenGL 渲染一帧到指定 FBO。GL 上下文必须为 current。
    ///
    /// # Safety
    /// 调用线程的 GL 上下文必须与创建时一致且为 current，
    /// FBO 必须存在且尺寸与参数一致。
    pub unsafe fn render_opengl_fbo(
        &self,
        fbo: i32,
        width: i32,
        height: i32,
    ) -> Result<(), MpvError> {
        let mut fbo_param = sys::mpv_opengl_fbo {
            fbo,
            w: width,
            h: height,
            internal_format: 0,
        };
        let mut flip_y: c_int = 1;
        let mut params = [
            sys::mpv_render_param {
                param_type: sys::MPV_RENDER_PARAM_OPENGL_FBO,
                data: (&raw mut fbo_param).cast(),
            },
            sys::mpv_render_param {
                param_type: sys::MPV_RENDER_PARAM_FLIP_Y,
                data: (&raw mut flip_y).cast(),
            },
            sys::mpv_render_param {
                param_type: sys::MPV_RENDER_PARAM_INVALID,
                data: std::ptr::null_mut(),
            },
        ];
        // SAFETY: 见函数安全约定。
        check(unsafe { sys::mpv_render_context_render(self.ctx.as_ptr(), params.as_mut_ptr()) })
    }
}

impl RenderHandle {
    /// Windows D3D11 渲染上下文。device 为 ID3D11Device*，
    /// 不得用 D3D11_CREATE_DEVICE_SINGLETHREADED 创建（d3d11va 直通需要
    /// 多线程保护，mpv 会自行启用）。
    ///
    /// # Safety
    /// device 必须是存活的 ID3D11Device 指针；渲染期间同一 immediate
    /// context 不得被其他线程使用，mpv 不恢复 D3D11 状态。
    pub unsafe fn new_d3d11(player: &Player, device: *mut c_void) -> Result<Self, MpvError> {
        let api = CString::new("d3d11").expect("常量字符串");
        let mut init = sys::mpv_d3d11_init_params { device };
        let mut advanced: c_int = 1;
        let mut params = [
            sys::mpv_render_param {
                param_type: sys::MPV_RENDER_PARAM_API_TYPE,
                data: api.as_ptr() as *mut c_void,
            },
            sys::mpv_render_param {
                param_type: sys::MPV_RENDER_PARAM_D3D11_INIT_PARAMS,
                data: (&raw mut init).cast(),
            },
            sys::mpv_render_param {
                param_type: sys::MPV_RENDER_PARAM_ADVANCED_CONTROL,
                data: (&raw mut advanced).cast(),
            },
            sys::mpv_render_param {
                param_type: sys::MPV_RENDER_PARAM_INVALID,
                data: std::ptr::null_mut(),
            },
        ];
        Self::create(player, &mut params)
    }

    /// D3D11 渲染一帧到交换链后缓冲纹理（ID3D11Texture2D*）。
    ///
    /// # Safety
    /// tex 必须满足 render_d3d11.h 对 mpv_d3d11_fbo 的全部要求，
    /// 且调用期间 immediate context 无其他线程使用。
    pub unsafe fn render_d3d11(&self, tex: *mut c_void) -> Result<(), MpvError> {
        let mut fbo = sys::mpv_d3d11_fbo { tex };
        let mut params = [
            sys::mpv_render_param {
                param_type: sys::MPV_RENDER_PARAM_D3D11_FBO,
                data: (&raw mut fbo).cast(),
            },
            sys::mpv_render_param {
                param_type: sys::MPV_RENDER_PARAM_INVALID,
                data: std::ptr::null_mut(),
            },
        ];
        // SAFETY: 见函数安全约定。
        check(unsafe { sys::mpv_render_context_render(self.ctx.as_ptr(), params.as_mut_ptr()) })
    }

    /// 设置新帧回调：回调里只能唤醒渲染线程，禁止调用 mpv_render_*。
    ///
    /// # Safety
    /// callback 与 ctx 在清除回调（传 None）或释放本句柄前必须保持有效。
    pub unsafe fn set_update_callback(
        &self,
        callback: Option<unsafe extern "C" fn(*mut c_void)>,
        ctx: *mut c_void,
    ) {
        // SAFETY: 见函数安全约定。
        unsafe { sys::mpv_render_context_set_update_callback(self.ctx.as_ptr(), callback, ctx) }
    }

    /// Present 后通知 mpv 实际交换时间，用于帧时序。
    pub fn report_swap(&self) {
        // SAFETY: ctx 有效。
        unsafe { sys::mpv_render_context_report_swap(self.ctx.as_ptr()) }
    }
}

impl Drop for RenderHandle {
    fn drop(&mut self) {
        // SAFETY: ctx 由 mpv_render_context_create 产生；
        // OpenGL 后端要求 GL 上下文 current，调用方负责。
        unsafe { sys::mpv_render_context_free(self.ctx.as_ptr()) }
    }
}

/// Linux GL 渲染所需的显示连接（硬解直通 VAAPI 需要）。
pub enum GlDisplay {
    None,
    X11(*mut c_void),
    Wayland(*mut c_void),
}
