//! Switches of the tiled raster work (phase 1), on by default.
//!
//! Desktop: `RH_TILES=0` turns the tiles work off (`RH_TILES=1` forces it on) and `RH_TILES_NO_<FEATURE>=1`
//! turns one feature off again. Android (`adb shell setprop`):
//! `debug.rabbithole.tiles` = 0 or 1 and `debug.rabbithole.tno_<feature>` = 1
//! (lowercase; names stay under the 31 character property limit): for example
//! `tno_layers` = 1 and `tno_scrollers` = 1 turn the tiled fixed, sticky and
//! scrolling layers and the tiled overflow scrollers off. Opt-in
//! features use `RH_TILES_<FEATURE>=1` / `debug.rabbithole.ton_<feature>` = 1.
//! Answers are read once and kept for the life of the process; tests can force
//! the master switch with [`set_test_override`].
//!
//! The browser's "Tiled rendering (experimental)" setting decides the master
//! switch when `RH_TILES` / `debug.rabbithole.tiles` is not set to `0` or `1`
//! (an explicit value always wins). Each process receives the setting before
//! its first paint ([`set_setting`]: the browser at startup, a renderer with
//! its initial settings) and updates it on a change. Per-tab and per-process
//! caches decide when a change applies: new tabs use the new value.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

static OVERRIDE: AtomicU8 = AtomicU8::new(0);
static SETTING: AtomicBool = AtomicBool::new(true);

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
fn read_master() -> Option<bool> {
    extern "C" {
        fn __system_property_get(name: *const std::ffi::c_char, value: *mut std::ffi::c_char) -> i32;
    }
    let mut buf = [0 as std::ffi::c_char; 92];
    // SAFETY: valid NUL-terminated name; `buf` is PROP_VALUE_MAX bytes and gets NUL-terminated.
    let n = unsafe { __system_property_get(c"debug.rabbithole.tiles".as_ptr(), buf.as_mut_ptr()) };
    parse_explicit(if n == 1 { Some(buf[0] as u8) } else { None })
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
fn read_master() -> Option<bool> {
    let v = std::env::var("RH_TILES").ok()?;
    parse_explicit(if v.len() == 1 { v.bytes().next() } else { None })
}

fn parse_explicit(v: Option<u8>) -> Option<bool> {
    match v {
        Some(b'1') => Some(true),
        Some(b'0') => Some(false),
        _ => None,
    }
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
    static EXPLICIT: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    match *EXPLICIT.get_or_init(read_master) {
        Some(on) => on,
        None => SETTING.load(Ordering::Relaxed),
    }
}

/// The browser setting "Tiled rendering": decides [`enabled`] unless the
/// environment variable / property is set to `0` or `1`.
pub fn set_setting(on: bool) {
    SETTING.store(on, Ordering::Relaxed);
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

#[cfg(test)]
mod tests {
    use super::parse_explicit;

    #[test]
    fn only_zero_and_one_are_explicit() {
        assert_eq!(parse_explicit(Some(b'1')), Some(true));
        assert_eq!(parse_explicit(Some(b'0')), Some(false));
        assert_eq!(parse_explicit(Some(b'x')), None);
        assert_eq!(parse_explicit(None), None);
    }
}
