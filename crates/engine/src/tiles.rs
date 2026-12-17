//! Switches of the tiled raster work (phase 1), off by default.
//!
//! `RH_TILES=1` (desktop) or the system property `debug.rabbithole.tiles` = 1
//! (Android, `adb shell setprop`) turns the tiles work on.
//! Today it only makes a paint hold a frame snapshot of the animated images
//! (see `Engine::paint_snapshot`); animated-image damage is always taken from
//! the places of the pictures in the current list (no display list clone).

use std::sync::atomic::{AtomicU8, Ordering};

static OVERRIDE: AtomicU8 = AtomicU8::new(0);

fn flag(env: &str, _prop: &str) -> bool {
    #[cfg(target_os = "android")]
    {
        extern "C" {
            fn __system_property_get(name: *const std::ffi::c_char, value: *mut std::ffi::c_char) -> i32;
        }
        let name = std::ffi::CString::new(_prop).unwrap();
        let mut buf = [0 as std::ffi::c_char; 92];
        // SAFETY: valid NUL-terminated name; `buf` is PROP_VALUE_MAX bytes and gets NUL-terminated.
        let n = unsafe { __system_property_get(name.as_ptr(), buf.as_mut_ptr()) };
        let _ = env;
        n == 1 && buf[0] as u8 == b'1'
    }
    #[cfg(not(target_os = "android"))]
    {
        std::env::var(env).is_ok_and(|v| v == "1")
    }
}

/// Is the tiles work on?
pub fn enabled() -> bool {
    match OVERRIDE.load(Ordering::Relaxed) {
        1 => return true,
        2 => return false,
        _ => {}
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| flag("RH_TILES", "debug.rabbithole.tiles"))
}

/// Tests: force the switch (`None`: read the environment again).
pub fn set_test_override(on: Option<bool>) {
    OVERRIDE.store(match on { None => 0, Some(true) => 1, Some(false) => 2 }, Ordering::Relaxed);
}
