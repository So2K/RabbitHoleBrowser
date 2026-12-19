//! EGL for the Android window, through `libEGL` directly (it is part of the
//! NDK sysroot like `libandroid`): one display, one OpenGL ES 3 context that
//! outlives the window surface, and a window surface that is destroyed when
//! the native window goes away and created again for the next one.
//!
//! Every call must be made on the thread that owns the [`Egl`]; the context
//! is current there only.

use std::ffi::{c_char, c_void, CStr};

use super::policy::SwapError;

type Display = *mut c_void;
type Config = *mut c_void;
type Context = *mut c_void;
type Surface = *mut c_void;

const NO_DISPLAY: Display = std::ptr::null_mut();
const NO_CONTEXT: Context = std::ptr::null_mut();
const NO_SURFACE: Surface = std::ptr::null_mut();

const EGL_TRUE: u32 = 1;
const EGL_BAD_SURFACE: i32 = 0x300D;
const EGL_NONE: i32 = 0x3038;
const EGL_SURFACE_TYPE: i32 = 0x3033;
const EGL_WINDOW_BIT: i32 = 0x4;
const EGL_RENDERABLE_TYPE: i32 = 0x3040;
const EGL_OPENGL_ES2_BIT: i32 = 0x4;
const EGL_OPENGL_ES3_BIT: i32 = 0x40;
const EGL_RED_SIZE: i32 = 0x3024;
const EGL_GREEN_SIZE: i32 = 0x3023;
const EGL_BLUE_SIZE: i32 = 0x3022;
const EGL_CONTEXT_CLIENT_VERSION: i32 = 0x3098;
const EGL_OPENGL_ES_API: u32 = 0x30A0;

#[link(name = "EGL")]
extern "C" {
    fn eglGetDisplay(native_display: *mut c_void) -> Display;
    fn eglInitialize(d: Display, major: *mut i32, minor: *mut i32) -> u32;
    fn eglChooseConfig(d: Display, attribs: *const i32, configs: *mut Config, size: i32, num: *mut i32) -> u32;
    fn eglBindAPI(api: u32) -> u32;
    fn eglCreateContext(d: Display, cfg: Config, share: Context, attribs: *const i32) -> Context;
    fn eglCreateWindowSurface(d: Display, cfg: Config, window: *mut c_void, attribs: *const i32) -> Surface;
    fn eglMakeCurrent(d: Display, draw: Surface, read: Surface, ctx: Context) -> u32;
    fn eglSwapBuffers(d: Display, s: Surface) -> u32;
    fn eglSwapInterval(d: Display, interval: i32) -> u32;
    fn eglDestroySurface(d: Display, s: Surface) -> u32;
    fn eglDestroyContext(d: Display, c: Context) -> u32;
    fn eglGetError() -> i32;
    fn eglGetProcAddress(name: *const c_char) -> *const c_void;
}

fn last_error() -> i32 {
    // SAFETY: plain query.
    unsafe { eglGetError() }
}

pub struct Egl {
    display: Display,
    config: Config,
    context: Context,
    /// The window surface and the `ANativeWindow` it was made for.
    surface: Option<(Surface, *mut c_void)>,
}

impl Egl {
    /// Display, configuration and an OpenGL ES 3 context, not current yet.
    pub fn new() -> Result<Egl, String> {
        // SAFETY: plain EGL calls with valid out pointers and NONE-terminated attribute lists.
        unsafe {
            let display = eglGetDisplay(std::ptr::null_mut());
            if display == NO_DISPLAY {
                return Err(format!("eglGetDisplay failed (0x{:x})", last_error()));
            }
            let (mut major, mut minor) = (0, 0);
            if eglInitialize(display, &mut major, &mut minor) != EGL_TRUE {
                return Err(format!("eglInitialize failed (0x{:x})", last_error()));
            }
            if eglBindAPI(EGL_OPENGL_ES_API) != EGL_TRUE {
                return Err(format!("eglBindAPI failed (0x{:x})", last_error()));
            }
            // An ES 3 capable configuration; some drivers only advertise
            // the ES 2 bit for ES 3 contexts.
            let mut config: Config = std::ptr::null_mut();
            let mut found = false;
            for renderable in [EGL_OPENGL_ES3_BIT, EGL_OPENGL_ES2_BIT] {
                let attribs = [EGL_SURFACE_TYPE, EGL_WINDOW_BIT, EGL_RENDERABLE_TYPE, renderable, EGL_RED_SIZE, 8, EGL_GREEN_SIZE, 8, EGL_BLUE_SIZE, 8, EGL_NONE];
                let mut n = 0;
                if eglChooseConfig(display, attribs.as_ptr(), &mut config, 1, &mut n) == EGL_TRUE && n > 0 {
                    found = true;
                    break;
                }
            }
            if !found {
                return Err("no EGL configuration with 8-bit colour and a window surface".to_string());
            }
            let attribs = [EGL_CONTEXT_CLIENT_VERSION, 3, EGL_NONE];
            let context = eglCreateContext(display, config, NO_CONTEXT, attribs.as_ptr());
            if context == NO_CONTEXT {
                return Err(format!("eglCreateContext (ES 3) failed (0x{:x})", last_error()));
            }
            Ok(Egl { display, config, context, surface: None })
        }
    }

    /// Make `window` (an `ANativeWindow`) the target and the context current
    /// here. A surface for the same window is kept; another window's surface
    /// is destroyed first. True when a new surface was made.
    pub fn bind_window(&mut self, window: *mut c_void) -> Result<bool, String> {
        if self.surface.is_some_and(|(_, w)| w == window) {
            return Ok(false);
        }
        self.release_surface();
        // SAFETY: `window` is a live ANativeWindow the caller holds a reference to.
        unsafe {
            let surface = eglCreateWindowSurface(self.display, self.config, window, std::ptr::null());
            if surface == NO_SURFACE {
                return Err(format!("eglCreateWindowSurface failed (0x{:x})", last_error()));
            }
            if eglMakeCurrent(self.display, surface, surface, self.context) != EGL_TRUE {
                let code = last_error();
                eglDestroySurface(self.display, surface);
                return Err(format!("eglMakeCurrent failed (0x{code:x})"));
            }
            self.surface = Some((surface, window));
            // The window is composed once per refresh: swaps wait for it.
            if eglSwapInterval(self.display, 1) != EGL_TRUE {
                super::log(&format!("eglSwapInterval(1) failed (0x{:x})", last_error()));
            }
        }
        Ok(true)
    }

    pub fn has_surface(&self) -> bool {
        self.surface.is_some()
    }

    /// Show the frame drawn since the last swap.
    pub fn swap(&mut self) -> Result<(), SwapError> {
        let Some((surface, _)) = self.surface else { return Err(SwapError::SurfaceLost(EGL_BAD_SURFACE)) };
        // SAFETY: the surface belongs to this display and is current here.
        if unsafe { eglSwapBuffers(self.display, surface) } == EGL_TRUE {
            return Ok(());
        }
        Err(SwapError::classify(last_error()))
    }

    /// Make the context not current and destroy the window surface, so the
    /// native window can go away or the CPU can lock it. Safe to repeat.
    pub fn release_surface(&mut self) {
        if let Some((surface, _)) = self.surface.take() {
            // SAFETY: the surface and display are valid; nothing is current afterwards.
            unsafe {
                eglMakeCurrent(self.display, NO_SURFACE, NO_SURFACE, NO_CONTEXT);
                eglDestroySurface(self.display, surface);
            }
        }
    }

    /// Address of a GL function (for `glow`).
    pub fn proc_address(&self, name: &CStr) -> *const c_void {
        // SAFETY: `name` is NUL terminated.
        let p = unsafe { eglGetProcAddress(name.as_ptr()) };
        if !p.is_null() {
            return p;
        }
        // Core functions may not be served by eglGetProcAddress on every driver.
        // SAFETY: dlsym on the default namespace with a NUL terminated name.
        unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) as *const c_void }
    }
}

impl Drop for Egl {
    fn drop(&mut self) {
        self.release_surface();
        // SAFETY: the context is not current (released above) and belongs to this display.
        unsafe {
            eglMakeCurrent(self.display, NO_SURFACE, NO_SURFACE, NO_CONTEXT);
            eglDestroyContext(self.display, self.context);
        }
    }
}
