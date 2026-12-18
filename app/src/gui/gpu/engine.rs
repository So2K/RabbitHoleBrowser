//! The present thread's presenter: draws a frame with the GPU, or with the
//! CPU path when the GPU is off or has failed. Lives on the present thread
//! (the GL context is current there and nowhere else).
//!
//! Failure handling: a GPU error (context creation, shader, swap, lost
//! context) is logged, the GPU state is dropped (which destroys the
//! surface, so the CPU can lock the window again), and the frame is
//! presented by the CPU. The next frame tries the GPU again, up to
//! [`policy::MAX_RETRIES`] retries; after that the session stays on the CPU.

use std::ffi::c_void;

use super::compositor::{Compositor, WINDOW_TEXTURE};
use super::egl::Egl;
use super::gl::GlBackend;
use super::plan::{plan_bytes, window_upload};
use super::policy::{self, FailKind, InStep, Retry};
use super::window::{window_frame, WindowCanvas};
use super::log;
use crate::gui::android_present::{end_cpu, thread_cpu};
use crate::gui::present_damage::Damage;
use crate::gui::scrollstats::{self, C as Stat};

/// One painted frame for the window.
pub struct FrameInput<'a> {
    /// The live `ANativeWindow`.
    pub window: *mut c_void,
    pub canvas: &'a [u32],
    pub size: (usize, usize),
    pub full: (usize, usize),
    pub origin: (usize, usize),
    pub bg: u32,
    /// What differs from the frame shown before it (`None`: everything).
    pub dirty: Damage,
}

struct Gpu {
    // Declared first: dropped before the context goes.
    comp: Compositor<GlBackend>,
    egl: Egl,
}

impl Gpu {
    fn new(window: *mut c_void) -> Result<Gpu, String> {
        let mut egl = Egl::new()?;
        egl.bind_window(window)?;
        // SAFETY: the loader returns addresses of GL functions of the context made current above, on this thread.
        let gl = unsafe { glow::Context::from_loader_function_cstr(|name| egl.proc_address(name)) };
        let backend = GlBackend::new(gl)?;
        log(&format!("presenter ready: {}", backend.description));
        Ok(Gpu { comp: Compositor::new(backend), egl })
    }
}

pub struct Engine {
    gpu: Option<Gpu>,
    retry: Retry,
    step: InStep,
    /// Window size of the last GPU frame.
    last_full: Option<(usize, usize)>,
    /// The window the CPU path has locked. A window the CPU has locked stays
    /// connected to it (there is no way to disconnect from here), and EGL
    /// cannot make a surface for it (`EGL_BAD_ALLOC`). The GPU is tried again
    /// when the window is replaced (the app comes back from the background).
    cpu_window: *mut c_void,
}

impl Default for Engine {
    fn default() -> Engine {
        Engine { gpu: None, retry: Retry::default(), step: InStep::default(), last_full: None, cpu_window: std::ptr::null_mut() }
    }
}

impl Engine {
    /// Present `inp`. `want_gpu` is the flag at the time the frame was
    /// queued. `cpu` presents with the CPU path and the damage it may use.
    /// False when nothing was posted.
    pub fn present(&mut self, inp: &FrameInput, want_gpu: bool, cpu: impl FnOnce(Damage) -> bool) -> bool {
        let start_cpu = thread_cpu();
        let mut posted = false;
        if want_gpu && self.retry.allowed() && inp.window != self.cpu_window {
            match self.gpu_frame(inp) {
                Ok(()) => {
                    self.step.gpu_shown();
                    posted = true;
                }
                Err(e) => self.failed(&e),
            }
        } else if self.gpu.is_some() {
            // Switched off: free the GPU and give the window back.
            self.stop();
        }
        if !posted {
            self.cpu_window = inp.window;
            posted = cpu(self.step.cpu_damage(inp.dirty));
            if posted {
                self.step.cpu_shown();
            } else {
                self.step.lost();
            }
        }
        end_cpu(Stat::UiPresCpuUs, start_cpu);
        posted
    }

    /// The native window is going away (or the app is paused): drop the GPU
    /// state without counting a failure.
    pub fn release(&mut self) {
        if self.gpu.is_some() {
            self.stop();
        }
        self.step.lost();
        self.cpu_window = std::ptr::null_mut();
    }

    fn stop(&mut self) {
        self.gpu = None;
        self.last_full = None;
        self.step.lost();
    }

    fn failed(&mut self, why: &str) {
        self.stop();
        scrollstats::count(Stat::UiGpuFallbacks);
        let last = self.retry.failed();
        log(&format!("failure {} of {}: {why}", self.retry.failures(), policy::MAX_RETRIES + 1));
        if last {
            log("giving up on the GPU for this session (CPU present)");
        }
    }

    fn gpu_frame(&mut self, inp: &FrameInput) -> Result<(), String> {
        let hook = policy::fail_kind();
        if self.gpu.is_none() {
            if hook == Some(FailKind::Init) {
                return Err("forced init failure".to_string());
            }
            self.gpu = Some(Gpu::new(inp.window)?);
            self.step.lost();
        }
        let gpu = self.gpu.as_mut().expect("created above");
        // A resized window (rotation) gets a new surface: the buffer geometry
        // is changed under the EGL surface by the window's own resize.
        if self.last_full.is_some_and(|f| f != inp.full) {
            gpu.egl.release_surface();
        }
        self.last_full = Some(inp.full);
        if gpu.egl.bind_window(inp.window)? {
            // A new surface: what the window showed before is unknown.
            self.step.lost();
        }
        if hook == Some(FailKind::Ctx) {
            return Err("forced context loss".to_string());
        }
        let size = (inp.size.0 as u32, inp.size.1 as u32);
        let have = gpu.comp.has_texture(WINDOW_TEXTURE, size) && self.step.texture;
        let plan = window_upload(self.step.gpu_damage(inp.dirty), inp.size, have);
        let canvas = WindowCanvas { pixels: inp.canvas, size: inp.size, full: inp.full, origin: inp.origin, bg: inp.bg };
        let frame = window_frame(&canvas, plan);
        let st = scrollstats::start();
        let stats = gpu.comp.render(&frame)?;
        scrollstats::end(Stat::UiCopyUs, st);
        debug_assert_eq!(stats.uploaded_bytes, plan_bytes(plan, inp.size));
        if stats.incomplete {
            return Err("window texture was created from a partial upload".to_string());
        }
        gpu.comp.backend_check()?;
        scrollstats::add(Stat::UiWinBytes, stats.uploaded_bytes as u64);
        if hook == Some(FailKind::Swap) {
            return Err("forced swap failure".to_string());
        }
        let st = scrollstats::start();
        let cpu = thread_cpu();
        let swapped = gpu.egl.swap();
        end_cpu(Stat::UiPostCpuUs, cpu);
        scrollstats::end(Stat::UiPostUs, st);
        swapped.map_err(|e| e.to_string())?;
        scrollstats::count(Stat::UiPresented);
        Ok(())
    }
}
