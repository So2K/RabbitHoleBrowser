//! `Realm::request_idle_gc` makes the idle-time collector run one full
//! cycle even when the heap is far from its trigger, then stops.

use std::time::{Duration, Instant};

#[test]
fn requested_idle_gc_runs_one_full_cycle() {
    // Idle-time collection is off by design when the collector is stressed
    // or disabled from the environment (the stress modes run their own
    // slices at safepoints and must stay deterministic), so the behaviour
    // checked here does not exist in those runs.
    if ["RH_GC_STRESS", "RH_NO_GC"].iter().any(|k| std::env::var_os(k).is_some()) || std::env::var("RH_GC_INCREMENTAL").is_ok_and(|v| v == "0") {
        eprintln!("skipped: idle collection is disabled by RH_GC_STRESS / RH_NO_GC / RH_GC_INCREMENTAL=0");
        return;
    }
    let mut realm = rabbithole_js::Realm::new();
    realm.eval("var keep = []; for (var i = 0; i < 3000; i++) { keep.push({ a: [i, i + 1] }); } keep.length = 10; 0", "t").unwrap();
    let (live_before, _, _) = realm.heap_report();
    // Not requested and not due: idle time does nothing.
    assert!(!realm.gc_idle(Instant::now() + Duration::from_millis(50)));
    assert_eq!(realm.heap_report().0, live_before);
    assert!(!realm.idle_gc_requested());

    realm.request_idle_gc();
    assert!(realm.idle_gc_requested());
    let start = Instant::now();
    while realm.gc_idle(Instant::now() + Duration::from_millis(20)) {
        assert!(start.elapsed() < Duration::from_secs(10), "idle collection did not finish");
    }
    assert!(!realm.gc_in_progress());
    assert!(!realm.idle_gc_requested(), "request cleared by the finished cycle");
    let (live_after, _, _) = realm.heap_report();
    assert!(live_after + 2000 < live_before, "unreachable objects freed: {live_before} -> {live_after}");
    // Nothing is pending afterwards.
    assert!(!realm.gc_idle(Instant::now() + Duration::from_millis(50)));
}

/// A burst of garbage grows the object table; once it is collected, the
/// idle collector gives the capacity back (it does not stay at the peak).
#[test]
fn idle_collection_releases_the_table_after_a_burst() {
    if ["RH_GC_STRESS", "RH_NO_GC"].iter().any(|k| std::env::var_os(k).is_some()) || std::env::var("RH_GC_INCREMENTAL").is_ok_and(|v| v == "0") {
        eprintln!("skipped: idle collection is disabled by RH_GC_STRESS / RH_NO_GC / RH_GC_INCREMENTAL=0");
        return;
    }
    let mut realm = rabbithole_js::Realm::new();
    realm.eval("var keep = []; for (var i = 0; i < 300000; i++) { keep.push({ a: i }); } 0", "t").unwrap();
    let peak = realm.heap_slot_capacity();
    assert!(peak >= 300_000, "peak {peak}");
    realm.eval("keep = null; 0", "t").unwrap();
    realm.request_idle_gc();
    let start = Instant::now();
    while realm.gc_idle(Instant::now() + Duration::from_millis(20)) {
        assert!(start.elapsed() < Duration::from_secs(20), "idle collection did not finish");
    }
    // One more idle call retries a trim that a running cycle refused.
    realm.gc_idle(Instant::now() + Duration::from_millis(20));
    let (_, len, _) = realm.heap_report();
    let cap = realm.heap_slot_capacity();
    assert!(cap * 4 < peak, "capacity {cap} (peak {peak}) after collecting the burst");
    assert!(cap <= len + len / 4 + 64, "capacity {cap} for {len} slots");
}
