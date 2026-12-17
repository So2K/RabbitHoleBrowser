//! Switches of the tiled raster work (phase 1), off by default.
//!
//! Desktop: `RH_TILES=1` turns the tiles work on and `RH_TILES_NO_<FEATURE>=1`
//! turns one feature off again. Android (`adb shell setprop`):
//! `debug.rabbithole.tiles` = 1 and `debug.rabbithole.tno_<feature>` = 1
//! (lowercase; names stay under the 31 character property limit). Opt-in
//! features use `RH_TILES_<FEATURE>=1` / `debug.rabbithole.ton_<feature>` = 1.
//! Answers are read once and kept for the life of the process; tests can force
//! the master switch with [`set_test_override`].

use std::sync::atomic::{AtomicU8, Ordering};

static OVERRIDE: AtomicU8 = AtomicU8::new(0);

#[cfg(target_os = "android")]
fn property_is_one(name: &str) -> bool {
    extern "C" {
        fn __system_property_get(name: *const std::ffi::c_char, value: *mut std::ffi::c_char) -> i32;
    }
    let Ok(cname) = std::ffi::CString::new(name) else { return false };
    let mut buf = [0 as std::ffi::c_char; 92];
    // SAFETY: valid NUL-terminated name; `buf` is PROP_VALUE_MAX bytes and gets NUL-terminated.
    let n = unsafe { __system_property_get(cname.as_ptr(), buf.as_mut_ptr()) };
    n == 1 && buf[0] as u8 == b'1'
}

#[cfg(target_os = "android")]
fn read_master() -> bool {
    property_is_one("debug.rabbithole.tiles")
}

#[cfg(target_os = "android")]
fn read_off(name: &str) -> bool {
    property_is_one(&format!("debug.rabbithole.tno_{}", name.to_ascii_lowercase()))
}

#[cfg(target_os = "android")]
fn read_on(name: &str) -> bool {
    property_is_one(&format!("debug.rabbithole.ton_{}", name.to_ascii_lowercase()))
}

#[cfg(not(target_os = "android"))]
fn read_master() -> bool {
    std::env::var("RH_TILES").is_ok_and(|v| v == "1")
}

#[cfg(not(target_os = "android"))]
fn read_off(name: &str) -> bool {
    std::env::var(format!("RH_TILES_NO_{}", name.to_ascii_uppercase())).is_ok_and(|v| v == "1")
}

#[cfg(not(target_os = "android"))]
fn read_on(name: &str) -> bool {
    std::env::var(format!("RH_TILES_{}", name.to_ascii_uppercase())).is_ok_and(|v| v == "1")
}

/// Is the tiles work on?
pub fn enabled() -> bool {
    match OVERRIDE.load(Ordering::Relaxed) {
        1 => return true,
        2 => return false,
        _ => {}
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(read_master)
}

/// Is `feature` (an upper-case name such as `"COPY"`) on: the master switch is
/// on and the feature is not switched off?
pub fn feature(name: &str) -> bool {
    enabled() && !read_off(name)
}

/// Is the opt-in `feature` on: the master switch is on and the feature is
/// asked for (`RH_TILES_<FEATURE>=1`, Android `debug.rabbithole.ton_<feature>` = 1)?
/// For tiles features measured as a loss on some machines.
pub fn opt_in(name: &str) -> bool {
    enabled() && read_on(name)
}

/// Tests: force the switch (`None`: read the environment again).
pub fn set_test_override(on: Option<bool>) {
    OVERRIDE.store(match on { None => 0, Some(true) => 1, Some(false) => 2 }, Ordering::Relaxed);
}
