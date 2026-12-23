//! WebGL on the graphics card.
//!
//! ANGLE (BSD licence, `libEGL.dll` and `libGLESv2.dll` next to the program)
//! gives OpenGL ES on Direct3D 11. [`Drawer`] runs the stream of
//! [`rabbithole_webgl::Order`]s that a page's process records: the context
//! there has checked every command already, ANGLE checks them once more
//! (its contexts are WebGL contexts), and what it refuses is not drawn.
//!
//! Without the two libraries nothing here works and pages keep the software
//! renderer of `rabbithole-webgl`.
#![cfg(windows)]

mod drawing;
mod gl;

use drawing::Drawing;
use gl::{Egl, Gl};
use rabbithole_webgl::{Order, Wire};
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::Path;

pub const LIBRARIES: [&str; 2] = ["libEGL.dll", "libGLESv2.dll"];

/// Contexts of one stream.
const MAX_CONTEXTS: usize = 32;

/// Why a stream cannot go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// What arrived is no order.
    Damaged,
    /// An order for a context that was never made (or made twice).
    Unknown,
    /// The graphics card is gone or was reset.
    Lost,
}

/// ANGLE's display and the contexts of one stream. Belongs to one thread.
pub struct Drawer {
    egl: Egl,
    gl: Gl,
    display: *mut c_void,
    config: *mut c_void,
    /// (`None`: it could not be made. Its orders are passed over and its
    /// questions get empty answers.)
    contexts: HashMap<u32, Option<Drawing>>,
    current: Option<u32>,
}

impl Drawer {
    /// Loads ANGLE from `folder` and opens the graphics card.
    pub fn open(folder: &Path) -> Result<Drawer, String> {
        let (egl, gl) = gl::load(folder)?;
        // SAFETY: the libraries are ANGLE's and stay loaded; every call has
        // the documented arguments, lists end with EGL_NONE.
        unsafe {
            let get: gl::GetPlatformDisplay = std::mem::transmute(egl.proc_address(c"eglGetPlatformDisplayEXT").ok_or("no platform displays")?);
            let attributes = [gl::PLATFORM_ANGLE_TYPE, gl::PLATFORM_ANGLE_TYPE_D3D11, gl::PLATFORM_ANGLE_DEVICE_TYPE, gl::PLATFORM_ANGLE_DEVICE_TYPE_HARDWARE, gl::NONE];
            let display = get(gl::PLATFORM_ANGLE, std::ptr::null_mut(), attributes.as_ptr());
            if display.is_null() || (egl.Initialize)(display, std::ptr::null_mut(), std::ptr::null_mut()) == 0 {
                return Err(format!("the display did not open ({:#x})", (egl.GetError)()));
            }
            let wanted = [gl::RED_SIZE, 8, gl::GREEN_SIZE, 8, gl::BLUE_SIZE, 8, gl::ALPHA_SIZE, 8, gl::SURFACE_TYPE, gl::PBUFFER_BIT, gl::NONE];
            let (mut config, mut n) = (std::ptr::null_mut(), 0);
            if (egl.ChooseConfig)(display, wanted.as_ptr(), &mut config, 1, &mut n) == 0 || n < 1 {
                return Err("no configuration".into());
            }
            Ok(Drawer { egl, gl, display, config, contexts: HashMap::new(), current: None })
        }
    }

    /// The name of the graphics card, as ANGLE tells it.
    pub fn renderer(&mut self) -> Option<String> {
        let probe = rabbithole_webgl::Init { width: 1, height: 1, version: 1, alpha: true, depth: false, stencil: false };
        self.start(u32::MAX, probe)?;
        let name = self.context(u32::MAX)?.and_then(|(gl, _)| gl.string(gl::RENDERER));
        self.end(u32::MAX);
        name
    }

    /// Runs every order in `stream`, sending the answers to `answer`. After an
    /// error nothing more can be done with this drawer.
    pub fn run(&mut self, mut stream: &[u8], mut answer: impl FnMut(Vec<u8>)) -> Result<(), Trouble> {
        while !stream.is_empty() {
            match Order::take(&mut stream).ok_or(Trouble::Damaged)? {
                Order::New(id, init) => self.start(id, init).ok_or(Trouble::Unknown)?,
                Order::Drop(id) => self.end(id),
                Order::Run(id, command, made) => {
                    if let Some((gl, drawing)) = self.context(id).ok_or(Trouble::Unknown)? {
                        drawing.run(gl, command, made);
                    }
                }
                Order::Uniforms(id, program, all) => {
                    if let Some((gl, drawing)) = self.context(id).ok_or(Trouble::Unknown)? {
                        drawing.uniforms(gl, program, all);
                    }
                }
                Order::BlockBinding(id, program, name, binding) => {
                    if let Some((gl, drawing)) = self.context(id).ok_or(Trouble::Unknown)? {
                        drawing.block_binding(gl, program, &name, binding);
                    }
                }
                Order::Resize(id, w, h) => {
                    if let Some((gl, drawing)) = self.context(id).ok_or(Trouble::Unknown)? {
                        if drawing.resize(gl, w, h).is_none() {
                            self.end(id);
                            self.contexts.insert(id, None);
                        }
                    }
                }
                Order::Discard(id) => {
                    if let Some((gl, drawing)) = self.context(id).ok_or(Trouble::Unknown)? {
                        drawing.discard(gl);
                    }
                }
                Order::Ask(id, ask) => match self.context(id).ok_or(Trouble::Unknown)? {
                    Some((gl, drawing)) => {
                        answer(drawing.answer(gl, ask).unwrap_or_default());
                        if gl.lost() {
                            return Err(Trouble::Lost);
                        }
                    }
                    None => answer(Vec::new()),
                },
            }
        }
        Ok(())
    }

    /// `None`: there is no such context. `Some(None)`: it could not be made.
    #[allow(clippy::option_option)]
    fn context(&mut self, id: u32) -> Option<Option<(&Gl, &mut Drawing)>> {
        let Some(drawing) = self.contexts.get_mut(&id)?.as_mut() else { return Some(None) };
        if self.current != Some(id) {
            // SAFETY: a live context of this display, without surfaces.
            if unsafe { (self.egl.MakeCurrent)(self.display, std::ptr::null_mut(), std::ptr::null_mut(), drawing.context) } == 0 {
                return None;
            }
            self.current = Some(id);
        }
        Some(Some((&self.gl, drawing)))
    }

    fn start(&mut self, id: u32, init: rabbithole_webgl::Init) -> Option<()> {
        if self.contexts.contains_key(&id) || !(1..=2).contains(&init.version) || self.contexts.len() >= 4 * MAX_CONTEXTS {
            return None;
        }
        let live = self.contexts.values().flatten().count();
        let made = if live < MAX_CONTEXTS { self.make(id, init) } else { None };
        self.contexts.insert(id, made);
        Some(())
    }

    fn make(&mut self, id: u32, init: rabbithole_webgl::Init) -> Option<Drawing> {
        let attributes = [
            gl::CONTEXT_CLIENT_VERSION, init.version as i32 + 1,
            // ANGLE's own checks of a WebGL context, and no memory of others.
            gl::CONTEXT_WEBGL_COMPATIBILITY, 1,
            gl::ROBUST_RESOURCE_INITIALIZATION, 1,
            gl::CONTEXT_OPENGL_ROBUST_ACCESS, 1,
            gl::EXTENSIONS_ENABLED, 1,
            gl::CONTEXT_CLIENT_ARRAYS_ENABLED, 0,
            gl::NONE,
        ];
        // SAFETY: the display and configuration of `open`, a list ending with
        // EGL_NONE. The context is destroyed in `end`.
        unsafe {
            let context = (self.egl.CreateContext)(self.display, self.config, std::ptr::null_mut(), attributes.as_ptr());
            if context.is_null() {
                eprintln!("rabbithole: no drawing context ({:#x})", (self.egl.GetError)());
                return None;
            }
            if (self.egl.MakeCurrent)(self.display, std::ptr::null_mut(), std::ptr::null_mut(), context) == 0 {
                (self.egl.DestroyContext)(self.display, context);
                return None;
            }
            self.current = Some(id);
            let made = Drawing::new(&self.gl, context, init);
            if made.is_none() {
                self.release(id, context);
            }
            made
        }
    }

    fn end(&mut self, id: u32) {
        if let Some(Some(drawing)) = self.contexts.remove(&id) {
            self.release(id, drawing.context);
        }
    }

    fn release(&mut self, id: u32, context: *mut c_void) {
        // SAFETY: the context is this display's and is used no more. Its
        // objects go with it.
        unsafe {
            if self.current == Some(id) {
                (self.egl.MakeCurrent)(self.display, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
                self.current = None;
            }
            (self.egl.DestroyContext)(self.display, context);
        }
    }
}

impl Drop for Drawer {
    fn drop(&mut self) {
        for id in self.contexts.keys().copied().collect::<Vec<_>>() {
            self.end(id);
        }
        // SAFETY: no context is left.
        unsafe {
            (self.egl.Terminate)(self.display);
        }
    }
}
