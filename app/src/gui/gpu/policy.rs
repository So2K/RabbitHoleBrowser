//! When the GPU presenter is wanted and how it gives up: the flag (setting,
//! environment variable, Android property), the forced-failure test hook,
//! and the retry counter. Pure logic, no GL.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

/// How many times the GPU may be started again after it failed; then the
/// session stays on the CPU present.
pub const MAX_RETRIES: u32 = 2;

static SETTING: AtomicBool = AtomicBool::new(false);

/// `"1"` is on, `"0"` is off, anything else (or nothing) is not an answer.
pub fn parse_explicit(v: Option<&str>) -> Option<bool> {
    match v.map(str::trim) {
        Some("1") => Some(true),
        Some("0") => Some(false),
        _ => None,
    }
}

/// The flag: an explicit `RH_GPU` wins, then an explicit
/// `debug.rabbithole.gpu`, then the browser setting.
pub fn resolve(env: Option<&str>, prop: Option<&str>, setting: bool) -> bool {
    parse_explicit(env).or_else(|| parse_explicit(prop)).unwrap_or(setting)
}

/// The "GPU compositing" setting (the browser at startup and on a change).
pub fn set_setting(on: bool) {
    SETTING.store(on, Ordering::Relaxed);
}

/// Is the GPU presenter wanted? The environment and the property are read
/// once; the setting is read at every call, so a change applies to the next
/// frame.
pub fn enabled() -> bool {
    static EXPLICIT: OnceLock<(Option<String>, Option<String>)> = OnceLock::new();
    let (env, prop) = EXPLICIT.get_or_init(|| (std::env::var("RH_GPU").ok(), android_property("debug.rabbithole.gpu")));
    resolve(env.as_deref(), prop.as_deref(), SETTING.load(Ordering::Relaxed))
}

/// What the debug hook forces to fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailKind {
    /// Presenter creation fails.
    Init,
    /// The buffer swap fails.
    Swap,
    /// The context is lost at present.
    Ctx,
}

/// Parse `RH_GPU_FAIL` / `debug.rabbithole.gpu_fail`.
pub fn parse_fail(value: &str) -> Option<FailKind> {
    match value.trim() {
        "init" => Some(FailKind::Init),
        "swap" => Some(FailKind::Swap),
        "ctx" => Some(FailKind::Ctx),
        _ => None,
    }
}

/// The failure to force right now. Read on every call (the property can be
/// set while the app runs), at most once a second.
pub fn fail_kind() -> Option<FailKind> {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static CACHE: Mutex<Option<(Instant, Option<FailKind>)>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, kind)) = *cache {
        if at.elapsed() < Duration::from_secs(1) {
            return kind;
        }
    }
    let env = std::env::var("RH_GPU_FAIL").ok();
    let kind = env.as_deref().and_then(parse_fail).or_else(|| android_property("debug.rabbithole.gpu_fail").as_deref().and_then(parse_fail));
    *cache = Some((Instant::now(), kind));
    kind
}

#[cfg(target_os = "android")]
pub(super) fn android_property(name: &str) -> Option<String> {
    let v = crate::gui::memlog::system_property(name);
    (!v.is_empty()).then_some(v)
}

#[cfg(not(target_os = "android"))]
pub(super) fn android_property(_name: &str) -> Option<String> {
    None
}

/// Counts GPU failures of a session.
#[derive(Debug, Default, Clone)]
pub struct Retry {
    failures: u32,
}

impl Retry {
    /// May the GPU be started (first time, or one of the retries)?
    pub fn allowed(&self) -> bool {
        self.failures <= MAX_RETRIES
    }

    /// Record a failure. True when it was the last one the session
    /// tolerates (the caller logs the give-up once).
    pub fn failed(&mut self) -> bool {
        self.failures += 1;
        !self.allowed()
    }

    pub fn failures(&self) -> u32 {
        self.failures
    }
}

// EGL error codes: 0x3003 BAD_ALLOC, 0x300B BAD_NATIVE_WINDOW, 0x300D BAD_SURFACE, 0x300E CONTEXT_LOST.

/// Why a swap failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwapError {
    /// The context was lost (or memory ran out).
    ContextLost(i32),
    /// The window surface is no longer usable (the native window changed).
    SurfaceLost(i32),
    Other(i32),
}

impl SwapError {
    pub fn classify(code: i32) -> SwapError {
        match code {
            0x300E | 0x3003 => SwapError::ContextLost(code),
            0x300D | 0x300B => SwapError::SurfaceLost(code),
            other => SwapError::Other(other),
        }
    }
}

impl std::fmt::Display for SwapError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SwapError::ContextLost(c) => write!(f, "EGL context lost (0x{c:x})"),
            SwapError::SurfaceLost(c) => write!(f, "EGL surface lost (0x{c:x})"),
            SwapError::Other(c) => write!(f, "eglSwapBuffers failed (0x{c:x})"),
        }
    }
}

/// Which of the window's two images are known to match the last canvas
/// shown. The damage the UI computes is relative to the frame before, so a
/// frame may use it only when the image it updates in place is in step.
#[derive(Debug, Default, Clone, Copy)]
pub struct InStep {
    /// The GPU texture holds the last canvas.
    pub texture: bool,
    /// The native window buffers were last written by the CPU path.
    pub cpu: bool,
}

impl InStep {
    /// The damage to use for a GPU frame (`None`: the whole canvas).
    pub fn gpu_damage<D>(&self, damage: Option<D>) -> Option<D> {
        if self.texture { damage } else { None }
    }

    /// The damage to use for a CPU frame.
    pub fn cpu_damage<D>(&self, damage: Option<D>) -> Option<D> {
        if self.cpu { damage } else { None }
    }

    pub fn gpu_shown(&mut self) {
        self.texture = true;
        self.cpu = false;
    }

    pub fn cpu_shown(&mut self) {
        self.cpu = true;
        self.texture = false;
    }

    /// A frame was lost or the window was replaced.
    pub fn lost(&mut self) {
        *self = InStep::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_values_are_only_zero_and_one() {
        assert_eq!(parse_explicit(Some("1")), Some(true));
        assert_eq!(parse_explicit(Some(" 0 ")), Some(false));
        assert_eq!(parse_explicit(Some("true")), None);
        assert_eq!(parse_explicit(Some("")), None);
        assert_eq!(parse_explicit(None), None);
    }

    #[test]
    fn environment_beats_property_beats_setting() {
        assert!(!resolve(None, None, false));
        assert!(resolve(None, None, true));
        assert!(resolve(Some("1"), None, false));
        assert!(!resolve(Some("0"), None, true));
        assert!(resolve(None, Some("1"), false));
        assert!(!resolve(None, Some("0"), true));
        assert!(!resolve(Some("0"), Some("1"), true), "the environment wins over the property");
        assert!(resolve(Some("x"), Some("1"), false), "garbage is not an answer");
        assert!(resolve(Some(""), Some(""), true));
    }

    #[test]
    fn swap_errors_are_classified() {
        assert_eq!(SwapError::classify(0x300E), SwapError::ContextLost(0x300E));
        assert_eq!(SwapError::classify(0x3003), SwapError::ContextLost(0x3003));
        assert_eq!(SwapError::classify(0x300D), SwapError::SurfaceLost(0x300D));
        assert_eq!(SwapError::classify(0x300B), SwapError::SurfaceLost(0x300B));
        assert_eq!(SwapError::classify(0x3001), SwapError::Other(0x3001));
    }

    #[test]
    fn fail_hook_values() {
        assert_eq!(parse_fail("init"), Some(FailKind::Init));
        assert_eq!(parse_fail(" swap\n"), Some(FailKind::Swap));
        assert_eq!(parse_fail("ctx"), Some(FailKind::Ctx));
        assert_eq!(parse_fail(""), None);
        assert_eq!(parse_fail("1"), None);
    }

    #[test]
    fn the_gpu_is_tried_once_and_retried_twice() {
        let mut r = Retry::default();
        assert!(r.allowed());
        assert!(!r.failed(), "first failure: retry");
        assert!(r.allowed());
        assert!(!r.failed(), "second failure: retry");
        assert!(r.allowed());
        assert!(r.failed(), "third failure: give up");
        assert!(!r.allowed());
        assert_eq!(r.failures(), MAX_RETRIES + 1);
        r.failed();
        assert!(!r.allowed(), "stays off");
    }

    #[test]
    fn damage_is_used_only_when_the_image_is_in_step() {
        let mut s = InStep::default();
        assert_eq!(s.gpu_damage(Some(1)), None);
        assert_eq!(s.cpu_damage(Some(1)), None);
        s.gpu_shown();
        assert_eq!(s.gpu_damage(Some(1)), Some(1));
        assert_eq!(s.cpu_damage(Some(1)), None, "the CPU buffers did not see the GPU frames");
        s.cpu_shown();
        assert_eq!(s.cpu_damage(Some(1)), Some(1));
        assert_eq!(s.gpu_damage(Some(1)), None, "the texture missed the CPU frames");
        s.gpu_shown();
        s.lost();
        assert_eq!(s.gpu_damage(Some(1)), None);
        assert_eq!(s.gpu_damage::<u8>(None), None);
    }
}
