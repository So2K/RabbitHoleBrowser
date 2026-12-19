//! `fetchLater()` support: the quota of deferred requests, shared by the
//! documents of a page tree, and the sizing of their bodies.
//!
//! The pool of a document is the top-level document's when the document is
//! same-origin with it (those share one quota); any other document has a pool
//! of its own with the minimal quota.

use crate::env::with_env;
use crate::host::*;
use rabbithole_js::{JsResult, Realm, Value};
use std::collections::HashMap;

/// Total quota of the top-level document's pool (Fetch, "available
/// deferred-fetch quota").
pub const TOP_LEVEL_QUOTA: usize = 640 * 1024;
/// What a single request origin may hold in a pool.
pub const ORIGIN_QUOTA: usize = 64 * 1024;
/// Quota of a cross-origin document, which has a pool of its own.
pub const MINIMAL_QUOTA: usize = 8 * 1024;

#[derive(Default)]
struct Pool {
    total: usize,
    per_origin: HashMap<String, usize>,
}

rabbithole_tls::thread_local! {
    static POOLS: std::cell::RefCell<HashMap<u64, Pool>> = std::cell::RefCell::new(HashMap::new());
}

/// Quota still available to `origin` in pool `id` whose total is `cap`.
fn available(pool: Option<&Pool>, origin: &str, cap: usize) -> usize {
    let (total, used) = pool.map_or((0, 0), |p| (p.total, p.per_origin.get(origin).copied().unwrap_or(0)));
    cap.saturating_sub(total).min(ORIGIN_QUOTA.min(cap).saturating_sub(used))
}

/// Reserve `size` bytes for a request to `origin`: `None` when it fits,
/// else the quota that was available.
pub(crate) fn reserve(pool: u64, cap: usize, origin: &str, size: usize) -> Option<usize> {
    POOLS.with(|pools| {
        let mut pools = pools.borrow_mut();
        let left = available(pools.get(&pool), origin, cap);
        if size > left {
            return Some(left);
        }
        let entry = pools.entry(pool).or_default();
        entry.total += size;
        *entry.per_origin.entry(origin.to_string()).or_default() += size;
        None
    })
}

pub(crate) fn release(pool: u64, origin: &str, size: usize) {
    POOLS.with(|pools| {
        let mut pools = pools.borrow_mut();
        if let Some(entry) = pools.get_mut(&pool) {
            entry.total = entry.total.saturating_sub(size);
            if let Some(used) = entry.per_origin.get_mut(origin) {
                *used = used.saturating_sub(size);
                if *used == 0 {
                    entry.per_origin.remove(origin);
                }
            }
            if entry.total == 0 {
                pools.remove(&pool);
            }
        }
    });
}

/// `deferredReserve(requestOrigin, size)`: `[pool, null]` when the request
/// fits the quota of this document's pool (and is now counted against it),
/// `[pool, available]` when it does not.
pub(crate) fn deferred_reserve(realm: &mut Realm, _this: Value, args: &[Value]) -> JsResult<Value> {
    let origin = arg_str(realm, args, 0)?;
    let size = realm.to_number(arg(args, 1))?.max(0.0) as usize;
    let (pool, cap) = with_env(|env| env.deferred_fetch_pool());
    let left = reserve(pool, cap, &origin, size);
    let second = left.map_or(Value::Null, |n| Value::Number(n as f64));
    Ok(realm.new_array_value(vec![Value::Number(pool as f64), second]))
}

/// `deferredRelease(pool, requestOrigin, size)`.
pub(crate) fn deferred_release(realm: &mut Realm, _this: Value, args: &[Value]) -> JsResult<Value> {
    let pool = realm.to_number(arg(args, 0))? as u64;
    let origin = arg_str(realm, args, 1)?;
    let size = realm.to_number(arg(args, 2))?.max(0.0) as usize;
    release(pool, &origin, size);
    Ok(Value::Undefined)
}

/// `deferredBodyInfo(body)`: `[byteLength, contentType | null]` of a
/// `BodyInit` as it would be sent.
pub(crate) fn deferred_body_info(realm: &mut Realm, _this: Value, args: &[Value]) -> JsResult<Value> {
    let (bytes, content_type) = crate::fetch::body_bytes_from_value(realm, &arg(args, 0))?;
    let ct = content_type.map_or(Value::Null, |c| Value::str(&c));
    Ok(realm.new_array_value(vec![Value::Number(bytes.len() as f64), ct]))
}

/// `setDeferredFlushHook(fn)`: called when the document unloads, to send
/// the deferred requests that are still waiting.
pub(crate) fn set_deferred_flush_hook(realm: &mut Realm, _this: Value, args: &[Value]) -> JsResult<Value> {
    let f = arg(args, 0);
    root_value(realm, &f);
    state().borrow_mut().deferred_flush_hook = Some(f);
    Ok(Value::Undefined)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_quota_and_total_quota() {
        let (pool, cap) = (9_000_001, TOP_LEVEL_QUOTA);
        assert_eq!(reserve(pool, cap, "https://a.test", ORIGIN_QUOTA / 2), None);
        assert_eq!(reserve(pool, cap, "https://a.test", ORIGIN_QUOTA), Some(ORIGIN_QUOTA / 2));
        assert_eq!(reserve(pool, cap, "https://b.test", ORIGIN_QUOTA), None);
        release(pool, "https://a.test", ORIGIN_QUOTA / 2);
        release(pool, "https://b.test", ORIGIN_QUOTA);
        assert_eq!(reserve(pool, cap, "https://a.test", ORIGIN_QUOTA), None);
        release(pool, "https://a.test", ORIGIN_QUOTA);
    }

    #[test]
    fn minimal_quota_for_a_cross_origin_pool() {
        let (pool, cap) = (9_000_002, MINIMAL_QUOTA);
        assert_eq!(reserve(pool, cap, "https://a.test", MINIMAL_QUOTA + 1), Some(MINIMAL_QUOTA));
        assert_eq!(reserve(pool, cap, "https://a.test", MINIMAL_QUOTA), None);
        assert_eq!(reserve(pool, cap, "https://b.test", 1), Some(0));
        release(pool, "https://a.test", MINIMAL_QUOTA);
    }
}
