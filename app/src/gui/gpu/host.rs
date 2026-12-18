//! Desktop GL contexts through `glutin` (CGL on macOS, EGL or GLX on Linux):
//! a surfaceless one for the correctness harness and the bench, and one for
//! a window for the desktop presenter. Android has its own (`egl.rs`).

use glutin::config::{Config, ConfigTemplateBuilder, GlConfig};
use glutin::context::{ContextApi, ContextAttributesBuilder, NotCurrentContext, Version};
use glutin::display::{Display, DisplayApiPreference, GlDisplay};

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub(super) fn preference() -> DisplayApiPreference {
    #[cfg(target_os = "macos")]
    return DisplayApiPreference::Cgl;
    #[cfg(not(target_os = "macos"))]
    return DisplayApiPreference::Egl;
}

/// Pick the configuration with the fewest samples (no multisampling needed).
pub(super) fn pick_config(display: &Display, template: glutin::config::ConfigTemplate) -> Result<Config, String> {
    let configs = unsafe { display.find_configs(template) }.map_err(err)?;
    configs.reduce(|a, b| if b.num_samples() < a.num_samples() { b } else { a }).ok_or_else(|| "no GL configuration".to_string())
}

/// The context APIs to try, best first: desktop GL core (4.1 is what macOS
/// offers), then OpenGL ES 3.
pub(super) fn context_apis() -> [ContextApi; 3] {
    [ContextApi::OpenGl(Some(Version::new(4, 1))), ContextApi::OpenGl(Some(Version::new(3, 3))), ContextApi::Gles(Some(Version::new(3, 0)))]
}

pub(super) fn create_context(display: &Display, config: &Config, window: Option<winit::raw_window_handle::RawWindowHandle>) -> Result<NotCurrentContext, String> {
    let mut last = String::from("no context API");
    for api in context_apis() {
        let attrs = ContextAttributesBuilder::new().with_context_api(api).build(window);
        match unsafe { display.create_context(config, &attrs) } {
            Ok(c) => return Ok(c),
            Err(e) => last = err(e),
        }
    }
    Err(last)
}

pub(super) fn load(display: &Display) -> glow::Context {
    // SAFETY: the loader returns the addresses of the functions of the context that is current on this thread.
    unsafe { glow::Context::from_loader_function_cstr(|s| display.get_proc_address(s)) }
}

/// A context that is current on the creating thread, without a surface.
/// Dropping it destroys the context.
pub struct Offscreen {
    pub gl: Option<glow::Context>,
    _context: Box<dyn std::any::Any>,
    _display: Option<Display>,
}

impl Offscreen {
    /// Take the `glow` context (once).
    pub fn take_gl(&mut self) -> glow::Context {
        self.gl.take().expect("taken once")
    }
}

/// A raw CGL context, current on the creating thread. Plain CGL (not the
/// AppKit based `NSOpenGLContext` that glutin makes) has no main-thread
/// requirement, which the test harness (tests run on spawned threads) needs.
#[cfg(target_os = "macos")]
struct CglContext(cgl::CGLContextObj);

#[cfg(target_os = "macos")]
impl Drop for CglContext {
    fn drop(&mut self) {
        // SAFETY: the context was made by `CGLCreateContext` and is destroyed once.
        unsafe {
            cgl::CGLSetCurrentContext(std::ptr::null_mut());
            cgl::CGLDestroyContext(self.0);
        }
    }
}

#[cfg(target_os = "macos")]
fn cgl_offscreen() -> Result<Offscreen, String> {
    use cgl::*;
    // OpenGL profile versions: 0x4100 is 4.1 core, 0x3200 is 3.2 core.
    // Attribute sets, best first: a hardware renderer; any renderer (a
    // session without a window server may have only the software one);
    // the generic software renderer (kCGLRendererGenericFloatID).
    let mut last = String::new();
    for set in 0..3 {
        for profile in [0x4100, 0x3200] {
            let mut attrs = vec![kCGLPFAOpenGLProfile, profile, kCGLPFAColorSize, 24];
            match set {
                0 => attrs.push(kCGLPFAAccelerated),
                1 => {}
                _ => attrs.extend([kCGLPFARendererID, 0x0002_0400]),
            }
            attrs.push(0);
            let mut pf: CGLPixelFormatObj = std::ptr::null_mut();
            let mut n: GLint = 0;
            // SAFETY: plain CGL calls with a zero terminated attribute list and valid out pointers; the context is owned by `CglContext`.
            unsafe {
                let e = CGLChoosePixelFormat(attrs.as_ptr(), &mut pf, &mut n);
                if e != 0 || pf.is_null() {
                    last = format!("pixel format error {e} (set {set}, profile 0x{profile:x})");
                    continue;
                }
                let mut ctx: CGLContextObj = std::ptr::null_mut();
                let e = CGLCreateContext(pf, std::ptr::null_mut(), &mut ctx);
                CGLReleasePixelFormat(pf);
                if e != 0 || ctx.is_null() {
                    last = format!("context error {e} (set {set}, profile 0x{profile:x})");
                    continue;
                }
                let ctx = CglContext(ctx);
                if CGLSetCurrentContext(ctx.0) != 0 {
                    last = "could not make the context current".to_string();
                    continue;
                }
                let loader = |name: &std::ffi::CStr| libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) as *const std::ffi::c_void;
                return Ok(Offscreen { gl: Some(glow::Context::from_loader_function_cstr(loader)), _context: Box::new(ctx), _display: None });
            }
        }
    }
    Err(format!("no CGL context: {last}"))
}

#[cfg(not(target_os = "macos"))]
fn headless_display() -> winit::raw_window_handle::RawDisplayHandle {
    use winit::raw_window_handle as rwh;
    winit::raw_window_handle::RawDisplayHandle::Xlib(rwh::XlibDisplayHandle::new(None, 0))
}

/// Make a surfaceless context current on this thread. Fails (a message) where
/// no GL is available: callers skip their GL work then.
pub fn offscreen() -> Result<Offscreen, String> {
    #[cfg(target_os = "macos")]
    return cgl_offscreen();
    #[cfg(not(target_os = "macos"))]
    {
        // SAFETY: the display handle is a plain marker; glutin opens the connection itself where it needs one.
        let display = unsafe { Display::new(headless_display(), preference()) }.map_err(err)?;
        let config = pick_config(&display, ConfigTemplateBuilder::new().build())?;
        let not_current = create_context(&display, &config, None)?;
        let context = match not_current {
            NotCurrentContext::Egl(c) => c.make_current_surfaceless().map(|c| Box::new(c) as Box<dyn std::any::Any>).map_err(err)?,
            #[allow(unreachable_patterns)]
            _ => return Err("surfaceless contexts are not supported here".to_string()),
        };
        Ok(Offscreen { gl: Some(load(&display)), _context: context, _display: Some(display) })
    }
}
