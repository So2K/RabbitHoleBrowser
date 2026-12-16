//! Idle-time heap compaction: runs only as the tail of a requested idle
//! collection (see `Realm::request_idle_gc` / `Realm::gc_idle`), never in
//! the slices the allocator paces, so running programs never pay for it.
//!
//! A cursor walks the object table in time-boxed slices and, for each live
//! object,
//!
//! * replaces strings stored as values (property values, array elements,
//!   scope slots, Map/Set entries) by the first equal string seen, so that
//!   the many short equal strings built by concatenation share one
//!   allocation (property keys are never touched);
//! * gives back the unused room of property vectors and array element
//!   vectors.
//!
//! No collection is in progress while it runs (the sweep has finished) but
//! the program runs between slices: objects may be created, changed or
//! freed in between, so the cursor only walks the table by index and
//! tolerates empty slots and a table that grew or shrank.
//!
//! Replacing a stored string by an equal one is unobservable: strings have
//! no identity in JavaScript, every comparison, hash and map lookup of the
//! engine goes by contents (`JsStr: PartialEq` compares units after the
//! handle bits), and identity (`bits()` / `ptr_eq`) is used only as a fast
//! path for property keys and inline-cache keys, which are not touched here.
//! The same walk also flushes cold compiled code (see [`flush_closure`]).
//!
//! An interned string (the thread's unique instance of its text) is never
//! replaced, and is preferred as the canonical instance of its text.

use super::*;
use crate::value::FxBuild;
use std::collections::HashMap;

/// Longest string (in code units) considered for sharing.
const MAX_DEDUP_UNITS: usize = 256;
/// Most distinct strings the table remembers (bounds the pass's memory).
const MAX_TABLE: usize = 1 << 21;

/// What a compaction pass achieved.
#[derive(Debug, Default, Clone, Copy)]
pub struct CompactStats {
    /// Objects visited.
    pub objects: usize,
    /// Stored strings replaced by an equal shared one.
    pub strings_shared: usize,
    /// Distinct strings remembered at the end.
    pub table_entries: usize,
    /// Bytes released from property vectors.
    pub props_bytes: usize,
    /// Bytes released from array element vectors.
    pub array_bytes: usize,
    /// Closures put back on their lazy function (cold code flushed).
    pub code_flushed: usize,
}

/// Compiled code that did not start for this many full collections is cold.
pub const FLUSH_AGE: u32 = 2;

/// Whether cold code is flushed (`RH_NO_FLUSH` turns it off).
pub fn flush_enabled() -> bool {
    rabbithole_tls::thread_local!(static ON: bool = std::env::var_os("RH_NO_FLUSH").is_none());
    ON.with(|o| *o)
}

/// Whether cold code is flushed at every collection whatever its age
/// (`RH_FLUSH_STRESS`, for tests): see [`Realm::flush_stress`].
pub fn flush_stress_enabled() -> bool {
    rabbithole_tls::thread_local!(static ON: bool = std::env::var_os("RH_FLUSH_STRESS").is_some());
    ON.with(|o| *o)
}

/// What decides whether a closure's code goes back to its lazy function.
#[derive(Clone, Copy)]
pub(crate) struct FlushRule<'a> {
    /// `Heap::gc_cycles` now.
    pub now: u32,
    /// Collections the code must not have started for.
    pub min_age: u32,
    /// Also flush code that has native code (the age cannot be trusted for
    /// it: inline native calls do not stamp it; stress mode only).
    pub native: bool,
    /// Code that frames run right now (never flushed).
    pub running: &'a [usize],
}

impl<'a> FlushRule<'a> {
    pub(crate) fn idle(now: u32) -> FlushRule<'static> {
        FlushRule { now, min_age: FLUSH_AGE, native: false, running: &[] }
    }
}

/// Whether `code`, which closures run, can go back to its lazy function:
/// compiled from one, not run for `min_age` collections, with nothing
/// that outlives a recompilation (generator and async frames suspended
/// anywhere point into their closure's code; template objects are keyed by
/// the code; native code can run without the interpreter noticing).
pub(crate) fn code_is_cold(code: &FunctionCode, rule: FlushRule) -> bool {
    code.lazy.is_none()
        && code.origin.get().is_some()
        && !code.flags.is_generator
        && !code.flags.is_async
        && code.templates.is_empty()
        && code.eval_sites.is_empty()
        && (rule.native || !code.has_native_code())
        && rule.now.wrapping_sub(code.last_run.get()) >= rule.min_age
        && !rule.running.contains(&(code as *const FunctionCode as usize))
}

/// Put closure `cl` back on its lazy function when its code is cold: the
/// next call compiles it again, and the bytecode (with its caches) is freed
/// once no closure keeps it. Only valid when no frame runs the code (the
/// idle collector and explicit trims run with none; stress mode passes the
/// code of its frames) and followed by a bump of `Heap::collections`
/// (call-site caches point at the code).
pub(crate) fn flush_closure(cl: &mut Closure, rule: FlushRule) -> bool {
    if !code_is_cold(&cl.code, rule) {
        return false;
    }
    let Some(origin) = cl.code.origin.get().cloned() else { return false };
    cl.code = origin;
    true
}

impl Heap {
    /// Flush the cold code of every closure (see [`flush_closure`]); returns
    /// how many closures went back to their lazy function. No frame may be
    /// running.
    pub fn flush_cold_code(&mut self) -> usize {
        self.flush_with(FlushRule::idle(self.gc_cycles))
    }

    pub(crate) fn flush_with(&mut self, rule: FlushRule) -> usize {
        let mut n = 0;
        for o in self.objects.iter_mut().flatten() {
            if let ObjectKind::Function(cl) = &mut o.kind {
                if flush_closure(cl, rule) {
                    n += 1;
                }
            }
        }
        if n > 0 {
            self.collections = self.collections.saturating_add(1);
        }
        n
    }
}

/// State of a pass in progress (kept by the realm between slices).
pub struct Compactor {
    cursor: usize,
    /// Also flush cold code (only when no frame runs at any slice).
    pub flush: bool,
    table: HashMap<u64, JsStr, FxBuild>,
    pub stats: CompactStats,
}

impl Default for Compactor {
    fn default() -> Self {
        Compactor::new()
    }
}

impl Compactor {
    /// Drop the table of canonical strings (the walk's position stays).
    pub(crate) fn forget_strings(&mut self) {
        if !self.table.is_empty() {
            self.table = HashMap::default();
        }
    }
    pub fn new() -> Compactor {
        Compactor { cursor: 0, flush: false, table: HashMap::default(), stats: CompactStats::default() }
    }
}

/// Make `v`, when it is a short flat string, the shared instance of its text.
fn share(table: &mut HashMap<u64, JsStr, FxBuild>, stats: &mut CompactStats, v: &mut Value) {
    let s = match v.v() {
        V::String(s) if s.len() <= MAX_DEDUP_UNITS => s.clone(),
        _ => return,
    };
    // Ropes that were not read yet are left alone (not flattened here).
    let Some(units) = s.census_units() else { return };
    let key = ((s.hash32() as u64) << 32) | units.len() as u64;
    if let Some(canon) = table.get_mut(&key) {
        if canon.bits() == s.bits() {
            return;
        }
        // Same hash and length but other contents: keep the first one.
        if canon.census_units() != Some(units) {
            return;
        }
        if s.is_interned() {
            if !canon.is_interned() {
                *canon = s;
            }
        } else {
            *v = Value::String(canon.clone());
            stats.strings_shared += 1;
        }
    } else if table.len() < MAX_TABLE {
        table.insert(key, s);
    }
}

impl Heap {
    /// Compact objects from the cursor on until the budget is spent;
    /// returns whether the whole table was walked.
    pub(crate) fn compact_step(&mut self, c: &mut Compactor, budget: &mut GcBudget) -> bool {
        let mut flushed = false;
        let done = self.compact_walk(c, budget, &mut flushed);
        if flushed {
            self.collections = self.collections.saturating_add(1);
        }
        done
    }

    fn compact_walk(&mut self, c: &mut Compactor, budget: &mut GcBudget, flushed: &mut bool) -> bool {
        let now = self.gc_cycles;
        while c.cursor < self.objects.len() {
            let i = c.cursor;
            c.cursor += 1;
            let Some(o) = self.objects[i].as_mut() else {
                if budget.spend(1) {
                    return false;
                }
                continue;
            };
            let Compactor { table, stats, flush, .. } = c;
            stats.objects += 1;
            let mut work = 1 + o.props.len() / 8;
            o.props.compact_values(&mut |v| share(table, stats, v));
            stats.props_bytes += o.props.trim_values();
            match &mut o.kind {
                ObjectKind::Array { elements, .. } => {
                    work += elements.len() / 8;
                    for v in elements.iter_mut() {
                        share(table, stats, v);
                    }
                    let (len, cap) = (elements.len(), elements.capacity());
                    if cap > len + len / 2 && cap - len >= 4 {
                        elements.shrink_to_fit();
                        stats.array_bytes += (cap - elements.capacity()) * std::mem::size_of::<Value>();
                    }
                }
                ObjectKind::Function(cl) => {
                    if *flush && flush_closure(cl, FlushRule::idle(now)) {
                        stats.code_flushed += 1;
                        // Call-site caches point at the code just let go.
                        *flushed = true;
                    }
                }
                ObjectKind::Scope(s) => {
                    work += s.slots.len() / 8;
                    for v in s.slots.iter_mut() {
                        share(table, stats, v);
                    }
                }
                ObjectKind::Map(m) | ObjectKind::Set(m) => {
                    work += m.entries.len() / 4;
                    for (k, v) in m.entries.iter_mut().flatten() {
                        share(table, stats, k);
                        share(table, stats, v);
                    }
                }
                _ => {}
            }
            if budget.spend(work) {
                return false;
            }
        }
        c.stats.table_entries = c.table.len();
        true
    }
}
