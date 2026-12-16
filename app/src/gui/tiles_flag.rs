//! Switches for the tiled-rendering work (default off).
//!
//! Desktop: `RH_TILES=1` turns the features on and `RH_TILES_NO_<FEATURE>=1`
//! turns one of them off again. Android: `debug.rabbithole.tiles` = 1 and
//! `debug.rabbithole.tno_<feature>` (names stay under the 31 character limit) = 1 (lowercase). Answers are
//! read once per feature and kept for the life of the process.

/// Whether tiled-rendering features are enabled at all.
pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(read_master)
}

/// Whether `feature` (an upper-case name such as `"NOCOPY"`) is enabled:
/// the master switch is on and the feature is not switched off.
pub(crate) fn feature(name: &str) -> bool {
    enabled() && !read_off(name)
}

#[cfg(target_os = "android")]
fn read_master() -> bool {
    crate::gui::memlog::system_property("debug.rabbithole.tiles") == "1"
}

#[cfg(target_os = "android")]
fn read_off(name: &str) -> bool {
    crate::gui::memlog::system_property(&format!("debug.rabbithole.tno_{}", name.to_ascii_lowercase())) == "1"
}

#[cfg(not(target_os = "android"))]
fn read_master() -> bool {
    std::env::var("RH_TILES").is_ok_and(|v| v == "1")
}

#[cfg(not(target_os = "android"))]
fn read_off(name: &str) -> bool {
    std::env::var(format!("RH_TILES_NO_{name}")).is_ok_and(|v| v == "1")
}
