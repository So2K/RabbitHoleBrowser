//! The isolated service receives its own memory warnings. A Binder or UI
//! callback must never wait for the renderer's tab, grant or channel locks.

use jni::{objects::JClass, EnvUnowned};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

static PENDING: AtomicBool = AtomicBool::new(false);
const INTERVAL: Duration = Duration::from_secs(5);

/// Consume at most one warning per interval on the existing sampler thread.
/// Repeated callbacks during a trim leave a single pending request.
pub(super) fn take(last: &mut Option<Instant>) -> bool {
    if last.is_some_and(|t| t.elapsed() < INTERVAL) || !PENDING.swap(false, Ordering::Relaxed) {
        return false;
    }
    *last = Some(Instant::now());
    true
}

#[no_mangle]
pub extern "system" fn Java_dev_i234_rabbithole_IsolatedRenderer_notifyMemoryPressure<'l>(
    _env: EnvUnowned<'l>,
    _class: JClass<'l>,
) {
    PENDING.store(true, Ordering::Relaxed);
}
