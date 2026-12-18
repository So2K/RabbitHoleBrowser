//! GPU presenter (experimental, off by default): the window canvas is
//! uploaded as a texture and drawn as one quad through OpenGL ES 3, instead
//! of being swizzled into the `ANativeWindow` buffer by the CPU. The
//! software rasterizer still produces every pixel.
//!
//! Layers:
//! - `policy`: flag (setting / `RH_GPU` / `debug.rabbithole.gpu`), forced
//!   failures, retry counter. Pure.
//! - `backend` + `gl`: the drawing interface and its `glow` implementation;
//!   no window system code.
//! - `compositor`: frames as texture uploads by key plus quads with
//!   transform, opacity and clip. Tiles and layers use this API.
//! - `plan` + `window`: the dirty rectangle of the window canvas and the
//!   frame that shows it.
//! - `egl` + `engine` (Android): the context and surface, and the present
//!   thread's switch between GPU and CPU presenting with the fallback.
//!
//! Not compiled for use outside Android yet; everything but `egl` and
//! `engine` builds and is tested on the host.
// The compositor API is ahead of its users (tile and layer compositing).
#![allow(dead_code)]

pub mod backend;
pub mod compositor;
pub mod gl;
pub mod plan;
pub mod policy;
pub mod window;

// The scene plan, texture cache and their executor (pure, host-testable).
pub mod array_backend;
pub mod exec;
pub mod patch;
pub mod soft;
pub mod ui;
pub mod scene;
pub mod sprites;
pub mod tile_cache;
#[cfg(test)]
mod oracle;

#[cfg(all(unix, not(target_os = "android")))]
pub mod host;
#[cfg(all(unix, not(target_os = "android")))]
pub mod desktop;
#[cfg(target_os = "android")]
mod egl;
#[cfg(target_os = "android")]
pub mod engine;

pub use policy::{enabled, set_setting};

/// Log a GPU presenter event (logcat tag `RabbitHole` through the Android
/// logger, stderr elsewhere).
pub fn log(msg: &str) {
    #[cfg(target_os = "android")]
    log::info!("rh_gpu {msg}");
    #[cfg(not(target_os = "android"))]
    eprintln!("rh_gpu {msg}");
}
