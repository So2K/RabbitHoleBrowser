//! ANGLE's entry points, loaded by hand.
#![allow(non_snake_case)]

use std::ffi::{c_char, c_void, CStr, CString};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32};

pub const NONE: i32 = 0x3038;
pub const ALPHA_SIZE: i32 = 0x3021;
pub const BLUE_SIZE: i32 = 0x3022;
pub const GREEN_SIZE: i32 = 0x3023;
pub const RED_SIZE: i32 = 0x3024;
pub const SURFACE_TYPE: i32 = 0x3033;
pub const PBUFFER_BIT: i32 = 1;
pub const PLATFORM_ANGLE: u32 = 0x3202;
pub const PLATFORM_ANGLE_TYPE: i32 = 0x3203;
pub const PLATFORM_ANGLE_TYPE_D3D11: i32 = 0x3208;
pub const PLATFORM_ANGLE_DEVICE_TYPE: i32 = 0x3209;
pub const PLATFORM_ANGLE_DEVICE_TYPE_HARDWARE: i32 = 0x320A;
pub const CONTEXT_CLIENT_VERSION: i32 = 0x3098;
pub const CONTEXT_WEBGL_COMPATIBILITY: i32 = 0x33AC;
pub const ROBUST_RESOURCE_INITIALIZATION: i32 = 0x3453;
pub const CONTEXT_OPENGL_ROBUST_ACCESS: i32 = 0x30BF;
pub const EXTENSIONS_ENABLED: i32 = 0x345F;
pub const CONTEXT_CLIENT_ARRAYS_ENABLED: i32 = 0x3452;
pub const RENDERER: u32 = 0x1F01;

pub type GetPlatformDisplay = unsafe extern "system" fn(u32, *mut c_void, *const i32) -> *mut c_void;

macro_rules! table {
    ($(#[$doc:meta])* $table:ident, $prefix:literal, $($name:ident($($t:ty),*) $(-> $r:ty)?;)*) => {
        $(#[$doc])*
        pub struct $table {
            $(pub $name: unsafe extern "system" fn($($t),*) $(-> $r)?,)*
        }
        impl $table {
            /// `find` must give the functions of the names it is asked for.
            unsafe fn load(find: impl Fn(&CStr) -> Option<*const c_void>) -> Result<Self, String> {
                Ok(Self {
                    $($name: {
                        let name = concat!($prefix, stringify!($name), "\0");
                        let name = CStr::from_bytes_with_nul(name.as_bytes()).expect("one terminator");
                        let found = find(name).ok_or_else(|| format!("no {name:?}"))?;
                        // SAFETY: the function of that name has this signature.
                        unsafe { std::mem::transmute::<*const c_void, unsafe extern "system" fn($($t),*) $(-> $r)?>(found) }
                    },)*
                })
            }
        }
    };
}

table! {
    /// Of `libEGL.dll`.
    Egl, "egl",
    GetProcAddress(*const c_char) -> *const c_void;
    GetError() -> i32;
    Initialize(*mut c_void, *mut i32, *mut i32) -> u32;
    Terminate(*mut c_void) -> u32;
    ChooseConfig(*mut c_void, *const i32, *mut *mut c_void, i32, *mut i32) -> u32;
    CreateContext(*mut c_void, *mut c_void, *mut c_void, *const i32) -> *mut c_void;
    DestroyContext(*mut c_void, *mut c_void) -> u32;
    MakeCurrent(*mut c_void, *mut c_void, *mut c_void, *mut c_void) -> u32;
}

impl Egl {
    pub fn proc_address(&self, name: &CStr) -> Option<*const c_void> {
        // SAFETY: a terminated name.
        let found = unsafe { (self.GetProcAddress)(name.as_ptr()) };
        (!found.is_null()).then_some(found)
    }
}

table! {
    /// Of `libGLESv2.dll`. Each works on the current context.
    Gl, "gl",
    ActiveTexture(u32);
    AttachShader(u32, u32);
    BeginQuery(u32, u32);
    BeginTransformFeedback(u32);
    BindAttribLocation(u32, u32, *const c_char);
    BindBuffer(u32, u32);
    BindBufferBase(u32, u32, u32);
    BindBufferRange(u32, u32, u32, isize, isize);
    BindFramebuffer(u32, u32);
    BindRenderbuffer(u32, u32);
    BindSampler(u32, u32);
    BindTexture(u32, u32);
    BindTransformFeedback(u32, u32);
    BindVertexArray(u32);
    BindVertexArrayOES(u32);
    BlendColor(f32, f32, f32, f32);
    BlendEquationSeparate(u32, u32);
    BlendFuncSeparate(u32, u32, u32, u32);
    BlitFramebuffer(i32, i32, i32, i32, i32, i32, i32, i32, u32, u32);
    BufferData(u32, isize, *const c_void, u32);
    BufferSubData(u32, isize, isize, *const c_void);
    CheckFramebufferStatus(u32) -> u32;
    Clear(u32);
    ClearBufferfi(u32, i32, f32, i32);
    ClearBufferfv(u32, i32, *const f32);
    ClearBufferiv(u32, i32, *const i32);
    ClearBufferuiv(u32, i32, *const u32);
    ClearColor(f32, f32, f32, f32);
    ClearDepthf(f32);
    ClearStencil(i32);
    ColorMask(u8, u8, u8, u8);
    CompileShader(u32);
    CopyBufferSubData(u32, u32, isize, isize, isize);
    CopyTexImage2D(u32, i32, u32, i32, i32, i32, i32, i32);
    CopyTexSubImage2D(u32, i32, i32, i32, i32, i32, i32, i32);
    CopyTexSubImage3D(u32, i32, i32, i32, i32, i32, i32, i32, i32);
    CreateProgram() -> u32;
    CreateShader(u32) -> u32;
    CullFace(u32);
    DeleteBuffers(i32, *const u32);
    DeleteFramebuffers(i32, *const u32);
    DeleteProgram(u32);
    DeleteRenderbuffers(i32, *const u32);
    DeleteSamplers(i32, *const u32);
    DeleteShader(u32);
    DeleteTextures(i32, *const u32);
    DeleteTransformFeedbacks(i32, *const u32);
    DeleteVertexArrays(i32, *const u32);
    DeleteVertexArraysOES(i32, *const u32);
    DepthFunc(u32);
    DepthMask(u8);
    DepthRangef(f32, f32);
    DetachShader(u32, u32);
    Disable(u32);
    DisableVertexAttribArray(u32);
    DrawArrays(u32, i32, i32);
    DrawArraysInstanced(u32, i32, i32, i32);
    DrawArraysInstancedANGLE(u32, i32, i32, i32);
    DrawBuffers(i32, *const u32);
    DrawBuffersEXT(i32, *const u32);
    DrawElements(u32, i32, u32, *const c_void);
    DrawElementsInstanced(u32, i32, u32, *const c_void, i32);
    DrawElementsInstancedANGLE(u32, i32, u32, *const c_void, i32);
    Enable(u32);
    EnableVertexAttribArray(u32);
    EndQuery(u32);
    EndTransformFeedback();
    FramebufferRenderbuffer(u32, u32, u32, u32);
    FramebufferTexture2D(u32, u32, u32, u32, i32);
    FramebufferTextureLayer(u32, u32, u32, i32, i32);
    FrontFace(u32);
    GenBuffers(i32, *mut u32);
    GenFramebuffers(i32, *mut u32);
    GenQueries(i32, *mut u32);
    GenRenderbuffers(i32, *mut u32);
    GenSamplers(i32, *mut u32);
    GenTextures(i32, *mut u32);
    GenTransformFeedbacks(i32, *mut u32);
    GenVertexArrays(i32, *mut u32);
    GenVertexArraysOES(i32, *mut u32);
    GenerateMipmap(u32);
    GetError() -> u32;
    GetIntegerv(u32, *mut i32);
    GetGraphicsResetStatusEXT() -> u32;
    GetProgramInfoLog(u32, i32, *mut i32, *mut c_char);
    GetProgramiv(u32, u32, *mut i32);
    GetQueryObjectuiv(u32, u32, *mut u32);
    GetShaderInfoLog(u32, i32, *mut i32, *mut c_char);
    GetShaderiv(u32, u32, *mut i32);
    GetString(u32) -> *const c_char;
    GetUniformBlockIndex(u32, *const c_char) -> u32;
    GetUniformLocation(u32, *const c_char) -> i32;
    LinkProgram(u32);
    MapBufferRange(u32, isize, isize, u32) -> *mut c_void;
    PauseTransformFeedback();
    PixelStorei(u32, i32);
    PolygonOffset(f32, f32);
    ReadBuffer(u32);
    ReadPixels(i32, i32, i32, i32, u32, u32, *mut c_void);
    RenderbufferStorage(u32, u32, i32, i32);
    RenderbufferStorageMultisample(u32, i32, u32, i32, i32);
    ResumeTransformFeedback();
    SamplerParameterf(u32, u32, f32);
    SamplerParameteri(u32, u32, i32);
    Scissor(i32, i32, i32, i32);
    ShaderSource(u32, i32, *const *const c_char, *const i32);
    StencilFuncSeparate(u32, u32, i32, u32);
    StencilMask(u32);
    StencilMaskSeparate(u32, u32);
    StencilOpSeparate(u32, u32, u32, u32);
    TexImage2D(u32, i32, i32, i32, i32, i32, u32, u32, *const c_void);
    TexImage3D(u32, i32, i32, i32, i32, i32, i32, u32, u32, *const c_void);
    TexParameterf(u32, u32, f32);
    TexParameteri(u32, u32, i32);
    TexStorage2D(u32, i32, u32, i32, i32);
    TexStorage3D(u32, i32, u32, i32, i32, i32);
    TexSubImage2D(u32, i32, i32, i32, i32, i32, u32, u32, *const c_void);
    TexSubImage3D(u32, i32, i32, i32, i32, i32, i32, i32, u32, u32, *const c_void);
    TransformFeedbackVaryings(u32, i32, *const *const c_char, u32);
    Uniform1fv(i32, i32, *const f32);
    Uniform2fv(i32, i32, *const f32);
    Uniform3fv(i32, i32, *const f32);
    Uniform4fv(i32, i32, *const f32);
    Uniform1iv(i32, i32, *const i32);
    Uniform2iv(i32, i32, *const i32);
    Uniform3iv(i32, i32, *const i32);
    Uniform4iv(i32, i32, *const i32);
    Uniform1uiv(i32, i32, *const u32);
    Uniform2uiv(i32, i32, *const u32);
    Uniform3uiv(i32, i32, *const u32);
    Uniform4uiv(i32, i32, *const u32);
    UniformBlockBinding(u32, u32, u32);
    UniformMatrix2fv(i32, i32, u8, *const f32);
    UniformMatrix3fv(i32, i32, u8, *const f32);
    UniformMatrix4fv(i32, i32, u8, *const f32);
    UniformMatrix2x3fv(i32, i32, u8, *const f32);
    UniformMatrix3x2fv(i32, i32, u8, *const f32);
    UniformMatrix2x4fv(i32, i32, u8, *const f32);
    UniformMatrix4x2fv(i32, i32, u8, *const f32);
    UniformMatrix3x4fv(i32, i32, u8, *const f32);
    UniformMatrix4x3fv(i32, i32, u8, *const f32);
    UnmapBuffer(u32) -> u8;
    UseProgram(u32);
    VertexAttrib4fv(u32, *const f32);
    VertexAttribDivisor(u32, u32);
    VertexAttribDivisorANGLE(u32, u32);
    VertexAttribI4i(u32, i32, i32, i32, i32);
    VertexAttribI4ui(u32, u32, u32, u32, u32);
    VertexAttribIPointer(u32, i32, u32, i32, *const c_void);
    VertexAttribPointer(u32, i32, u32, u8, i32, *const c_void);
    Viewport(i32, i32, i32, i32);
}

impl Gl {
    pub fn string(&self, name: u32) -> Option<String> {
        // SAFETY: GL's strings are static and terminated.
        unsafe {
            let s = (self.GetString)(name);
            (!s.is_null()).then(|| CStr::from_ptr(s).to_string_lossy().into_owned())
        }
    }

    /// Whether the graphics card was reset or removed.
    pub fn lost(&self) -> bool {
        // SAFETY: only asks.
        unsafe { (self.GetGraphicsResetStatusEXT)() != 0 }
    }
}

/// Calls `call` with `text` as a C string. (No GL name contains a zero.)
pub fn with_text<T>(text: &str, call: impl FnOnce(*const c_char) -> T) -> Option<T> {
    let text = CString::new(text).ok()?;
    Some(call(text.as_ptr()))
}

fn system_library(name: &str) -> Result<(), String> {
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: a terminated name, the system's folder only.
    let module = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if module.is_null() {
        return Err(format!("{name}: {}", std::io::Error::last_os_error()));
    }
    Ok(())
}

fn library(path: &Path) -> Result<HMODULE, String> {
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: an absolute, terminated path. Its own folder and System32 are
    // the only places its imports come from.
    let module = unsafe { LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if module.is_null() {
        return Err(format!("{} did not load: {}", path.display(), std::io::Error::last_os_error()));
    }
    Ok(module)
}

pub fn load(folder: &Path) -> Result<(Egl, Gl), String> {
    if !folder.is_absolute() {
        return Err("the folder must be absolute".into());
    }
    // The system's libraries that ANGLE looks for by name: next to the
    // program first, where a sandboxed process may not even look.
    for name in ["user32.dll", "gdi32.dll", "ole32.dll", "oleaut32.dll", "shell32.dll", "uxtheme.dll", "imm32.dll", "dwmapi.dll", "dcomp.dll", "opengl32.dll", "dxgi.dll", "d3d11.dll", "d3dcompiler_47.dll"] {
        system_library(name)?;
    }
    // (libEGL.dll would look for the other one by itself, by name only.)
    let gles = library(&folder.join("libGLESv2.dll"))?;
    let egl = library(&folder.join("libEGL.dll"))?;
    // SAFETY: live modules, terminated names.
    unsafe {
        let find = |module: HMODULE| move |name: &CStr| GetProcAddress(module, name.as_ptr().cast()).map(|f| f as *const c_void);
        let egl = Egl::load(find(egl))?;
        let gl = Gl::load(|name| find(gles)(name).or_else(|| egl.proc_address(name)))?;
        Ok((egl, gl))
    }
}
