//! On-demand memory census of the script heap (diagnostics only: nothing
//! here runs unless a caller asks, and nothing is kept between calls).
//!
//! Every number is a shallow size computed from `size_of` and `capacity()`
//! of the structures actually reached, with shared pieces (strings,
//! bytecode, key vectors, scope name lists, ...) counted once by pointer.
//! `thread_bytes` (the allocator's net bytes for this thread) is reported
//! next to the sum so the remainder shows what the census does not see
//! (frames and stacks, native host state, allocator slack, JIT metadata).

use super::*;
use crate::bytecode::FunctionCode;
use crate::shape::MapView;
use std::collections::{HashMap, HashSet};
use std::mem::size_of;

const HIST_BUCKETS: usize = 9;
/// Bucket labels of the property-count histograms.
pub const HIST_LABELS: [&str; HIST_BUCKETS] = ["0", "1", "2", "3", "4", "5-8", "9-16", "17-32", ">32"];

fn bucket(n: usize) -> usize {
    match n {
        0..=4 => n,
        5..=8 => 5,
        9..=16 => 6,
        17..=32 => 7,
        _ => 8,
    }
}

/// Count and bytes of one category.
#[derive(Debug, Default, Clone, Copy)]
pub struct CB {
    pub count: usize,
    pub bytes: usize,
}

impl CB {
    fn add(&mut self, count: usize, bytes: usize) {
        self.count += count;
        self.bytes += bytes;
    }
}

/// Where the bytecode bytes go (reporting only).
#[derive(Debug, Default, Clone)]
pub struct CodeCensus {
    /// Functions compiled (have instructions) / lazy stubs never compiled.
    pub compiled: usize,
    pub stubs: usize,
    /// Bytes: instruction arrays, position tables, constant vectors,
    /// inline-cache and call-cache arrays (with the key table), the
    /// remaining per-function vectors, the lazy stubs (struct + snapshot).
    pub ops_bytes: usize,
    pub positions_bytes: usize,
    pub constants_bytes: usize,
    pub ic_bytes: usize,
    pub misc_bytes: usize,
    pub stub_bytes: usize,
    /// Lazy stubs that keep only a source span to parse their function
    /// again (count), and those that keep a tree (the parameters and the
    /// skipped body's record: count, estimated bytes, included in
    /// `stub_bytes`).
    pub stub_spans: usize,
    pub stub_trees: usize,
    pub stub_tree_bytes: usize,
    /// Scope views kept by lazy stubs (count, estimated bytes; counted once).
    pub scope_views: usize,
    pub scope_view_bytes: usize,
    /// Bytes of the compiled functions' struct headers (included in misc).
    pub header_bytes: usize,
    /// Distinct kept source texts (count; bytes are `code_source_bytes`).
    pub sources: usize,
    /// Compiled functions with native code (and their bytecode bytes).
    pub jitted: usize,
    pub jitted_bytes: usize,
    /// Compiled functions by calls since load (jit counter; saturates
    /// at the jit threshold): never entered, once, 2-9, more; bytecode bytes.
    pub calls_zero: CB,
    pub calls_one: CB,
    pub calls_few: CB,
    pub calls_many: CB,
    /// Compiled functions by GC cycles since they last started (0, 1, 2-3, 4+).
    pub age0: CB,
    pub age1: CB,
    pub age2_3: CB,
    pub age4p: CB,
    /// Compiled functions that could be flushed right now (see `flush`).
    pub flushable: CB,
}

/// Result of [`crate::realm::Realm::heap_census`].
#[derive(Debug, Default, Clone)]
pub struct HeapCensus {
    // object table
    pub table_len: usize,
    pub table_capacity: usize,
    pub free_slots: usize,
    /// Slot index (plus one) below which 50%, 90%, 99% and 100% of the live
    /// objects sit: how far the live objects reach into the table.
    pub live_slot_pct: [usize; 4],
    /// Blocks of 64, 256 and 1024 consecutive slots (5, 20 and 80 KiB at
    /// 80 B) that hold no live object, of the table's length: memory that
    /// could go back to the allocator if the table were allocated in blocks.
    pub free_blocks: [usize; 3],
    pub slot_bytes: usize,
    /// Bytes of the table's capacity (what the allocator holds).
    pub table_bytes: usize,
    /// Bytes of the table's length (slots in use plus free ones), for
    /// comparison with the capacity.
    pub table_len_bytes: usize,
    pub marks_bytes: usize,
    /// free list + grey stack + other side vectors of the heap.
    pub side_bytes: usize,
    pub size_object: usize,
    pub size_option_object: usize,
    pub size_property: usize,
    pub size_object_kind: usize,
    pub size_property_map: usize,
    pub size_str_box: usize,
    pub size_closure: usize,
    pub size_native: usize,
    pub size_value: usize,
    /// (kind name, objects, payload bytes beyond the slot), by count.
    pub kinds: Vec<(&'static str, CB)>,
    // properties
    pub shaped_objects: usize,
    /// Capacity bytes of shaped objects' `values` vectors.
    pub shaped_values_bytes: usize,
    pub shaped_values_len: usize,
    pub shaped_values_cap: usize,
    pub count_hist: [usize; HIST_BUCKETS],
    pub cap_hist: [usize; HIST_BUCKETS],
    pub accessors: CB,
    pub dict_objects: usize,
    pub dict_bytes: usize,
    pub dict_entries_len: usize,
    // arrays
    pub arrays: usize,
    pub array_cap_bytes: usize,
    pub array_len_bytes: usize,
    // payload groups
    pub scopes: CB,
    pub scope_slots: usize,
    pub closures: CB,
    pub natives: CB,
    pub hosts: CB,
    pub maps: CB,
    pub buffers: CB,
    pub other_payload: CB,
    // strings
    pub strings: usize,
    pub string_bytes: usize,
    pub str_flat: CB,
    pub str_inline: CB,
    pub str_rope: CB,
    pub str_rope_flat: CB,
    pub str_interned: CB,
    /// Equal-content strings beyond the first (hashed contents, <= 4 KB).
    pub dup_strings: usize,
    pub dup_bytes: usize,
    /// Strings over the hashing limit (count, bytes).
    pub big_strings: CB,
    /// Histogram of string lengths in units: <=20, <=64, <=256, <=1K, >1K.
    pub str_len_hist: [usize; 5],
    pub intern_entries: usize,
    pub intern_bytes: usize,
    // shapes
    pub shapes: crate::shape::ShapeCensus,
    // bytecode
    pub codes: usize,
    pub code_bytes: usize,
    pub code_ops: usize,
    pub code_source_bytes: usize,
    pub jit_code_bytes: usize,
    pub code: CodeCensus,
    // allocator
    pub thread_bytes: isize,
    /// Live bytes of the whole process (see `alloc::process_bytes_in_use`).
    pub process_bytes: isize,
}

impl HeapCensus {
    /// Bytes of everything the census accounts for.
    pub fn accounted(&self) -> usize {
        self.table_bytes
            + self.marks_bytes
            + self.side_bytes
            + self.shaped_values_bytes
            + self.accessors.bytes
            + self.dict_bytes
            + self.array_cap_bytes
            + self.scopes.bytes
            + self.closures.bytes
            + self.natives.bytes
            + self.hosts.bytes
            + self.maps.bytes
            + self.buffers.bytes
            + self.other_payload.bytes
            + self.string_bytes
            + self.shapes.shape_bytes
            + self.shapes.key_bytes
            + self.shapes.index_bytes
            + self.shapes.transition_bytes
            + self.code_bytes
            + self.intern_bytes
    }

    /// One compact line with the headline numbers (KB).
    pub fn one_line(&self) -> String {
        let kb = |b: usize| b / 1024;
        format!(
            "census objs={}/{} table={}K props={}K acc={}K dict={}K({}) elems={}K scopes={}K clos={}K nat={}K host={}K maps={}K buf={}K str={}K({}) dup={}K shapes={}K code={}K({}) jit={}K sum={}K thread={}K",
            self.table_len - self.free_slots,
            self.table_len,
            kb(self.table_bytes + self.marks_bytes),
            kb(self.shaped_values_bytes),
            kb(self.accessors.bytes),
            kb(self.dict_bytes),
            self.dict_objects,
            kb(self.array_cap_bytes),
            kb(self.scopes.bytes),
            kb(self.closures.bytes),
            kb(self.natives.bytes),
            kb(self.hosts.bytes),
            kb(self.maps.bytes),
            kb(self.buffers.bytes),
            kb(self.string_bytes),
            self.strings,
            kb(self.dup_bytes),
            kb(self.shapes.shape_bytes + self.shapes.key_bytes + self.shapes.index_bytes + self.shapes.transition_bytes),
            kb(self.code_bytes),
            self.codes,
            kb(self.jit_code_bytes),
            kb(self.accounted()),
            self.thread_bytes.max(0) as usize / 1024,
        )
    }

    /// Readable lines for the less compact numbers.
    pub fn detail_lines(&self) -> Vec<String> {
        let mut v = Vec::new();
        v.push(format!(
            "sizes: Object={} Option<Object>={} Property={} ObjectKind={} PropertyMap={} StrBox={} Closure={} NativeFunction={} Value={}",
            self.size_object, self.size_option_object, self.size_property, self.size_object_kind, self.size_property_map, self.size_str_box, self.size_closure, self.size_native, self.size_value
        ));
        v.push(format!(
            "table: len={} cap={} free={} slot={}B table={}B marks={}B side={}B free_blocks(64/256/1024 slots)={:?}",
            self.table_len, self.table_capacity, self.free_slots, self.slot_bytes, self.table_bytes, self.marks_bytes, self.side_bytes, self.free_blocks
        ));
        let kinds: Vec<String> = self.kinds.iter().take(12).map(|(n, cb)| format!("{}={}/{}B", n, cb.count, cb.bytes)).collect();
        v.push(format!("kinds: {}", kinds.join(" ")));
        v.push(format!(
            "shaped: objs={} values_cap_bytes={} slots_len={} slots_cap={} slack_bytes={}",
            self.shaped_objects,
            self.shaped_values_bytes,
            self.shaped_values_len,
            self.shaped_values_cap,
            (self.shaped_values_cap - self.shaped_values_len) * self.size_property
        ));
        let h = |a: &[usize; HIST_BUCKETS]| HIST_LABELS.iter().zip(a.iter()).map(|(l, n)| format!("{l}:{n}")).collect::<Vec<_>>().join(" ");
        v.push(format!("prop count hist: {}", h(&self.count_hist)));
        v.push(format!("prop cap hist: {}", h(&self.cap_hist)));
        v.push(format!("accessors={}/{}B dict objs={} entries={} bytes={}", self.accessors.count, self.accessors.bytes, self.dict_objects, self.dict_entries_len, self.dict_bytes));
        v.push(format!("arrays={} elem_cap_bytes={} elem_len_bytes={}", self.arrays, self.array_cap_bytes, self.array_len_bytes));
        v.push(format!(
            "payloads: scopes={}/{}B(slots {}) closures={}/{}B natives={}/{}B hosts={}/{}B maps={}/{}B buffers={}/{}B other={}/{}B",
            self.scopes.count, self.scopes.bytes, self.scope_slots, self.closures.count, self.closures.bytes, self.natives.count, self.natives.bytes, self.hosts.count, self.hosts.bytes, self.maps.count, self.maps.bytes, self.buffers.count, self.buffers.bytes, self.other_payload.count, self.other_payload.bytes
        ));
        v.push(format!(
            "strings: unique={} bytes={} flat={}/{}B inline={}/{}B rope={}/{}B rope_flat={}/{}B interned={}/{}B dup={}/{}B big(>4KB)={}/{}B len_hist(<=20,64,256,1K,>1K)={:?} intern_table={}/{}B",
            self.strings, self.string_bytes, self.str_flat.count, self.str_flat.bytes, self.str_inline.count, self.str_inline.bytes, self.str_rope.count, self.str_rope.bytes, self.str_rope_flat.count, self.str_rope_flat.bytes, self.str_interned.count, self.str_interned.bytes, self.dup_strings, self.dup_bytes, self.big_strings.count, self.big_strings.bytes, self.str_len_hist, self.intern_entries, self.intern_bytes
        ));
        let s = &self.shapes;
        v.push(format!(
            "shapes={} ({}B) key_vecs={} ({}B) indexes={} ({}B) transitions={}B max_len={}",
            s.shapes, s.shape_bytes, s.key_vecs, s.key_bytes, s.indexes, s.index_bytes, s.transition_bytes, s.max_len
        ));
        v.push(format!("bytecode: functions={} bytes={} ops={} source_bytes={} jit_native_bytes={}", self.codes, self.code_bytes, self.code_ops, self.code_source_bytes, self.jit_code_bytes));
        v.push(format!("accounted={}B thread_bytes={}B unaccounted={}B", self.accounted(), self.thread_bytes, self.thread_bytes - self.accounted() as isize));
        v
    }
}

/// Counts strings once by handle bits.
#[derive(Default)]
struct Strings {
    seen: HashSet<u64>,
    /// Content hash -> (length, first-seen bytes), for duplicate estimates.
    by_content: HashMap<(u64, usize), usize>,
    stack: Vec<JsStr>,
}

fn hash_units(u: &[u16]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &x in u {
        h = (h ^ x as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

impl Strings {
    fn visit(&mut self, s: &JsStr, c: &mut HeapCensus) {
        self.stack.push(s.clone());
        while let Some(s) = self.stack.pop() {
            if !self.seen.insert(s.bits()) {
                continue;
            }
            let i = s.census_info();
            c.strings += 1;
            c.string_bytes += i.bytes;
            match i.kind {
                0 => c.str_flat.add(1, i.bytes),
                1 => c.str_inline.add(1, i.bytes),
                2 => c.str_rope.add(1, i.bytes),
                _ => c.str_rope_flat.add(1, i.bytes),
            }
            if i.interned {
                c.str_interned.add(1, i.bytes);
            }
            let b = match i.len {
                0..=20 => 0,
                21..=64 => 1,
                65..=256 => 2,
                257..=1024 => 3,
                _ => 4,
            };
            c.str_len_hist[b] += 1;
            if let Some((a, b)) = i.parts {
                self.stack.push(a.clone());
                self.stack.push(b.clone());
            }
            if i.len > 2048 {
                c.big_strings.add(1, i.bytes);
            } else if let Some(u) = s.census_units() {
                let key = (hash_units(u), u.len());
                if self.by_content.insert(key, i.bytes).is_some() {
                    c.dup_strings += 1;
                    c.dup_bytes += i.bytes;
                }
            }
        }
    }

    fn value(&mut self, v: &Value, c: &mut HeapCensus) {
        if let V::String(s) = v.v() {
            self.visit(s, c);
        }
    }
}

#[derive(Default)]
struct Shared {
    scope_names: HashSet<usize>,
    buffers: HashSet<usize>,
    regex: HashSet<usize>,
    natives_data: HashSet<usize>,
    codes: HashSet<usize>,
    code_tables: HashSet<usize>,
    srcs: HashSet<usize>,
    scope_views: HashSet<usize>,
}

fn visit_code(code: &Rc<FunctionCode>, c: &mut HeapCensus, st: &mut Strings, sh: &mut Shared, epoch: u32) {
    let mut stack: Vec<Rc<FunctionCode>> = vec![code.clone()];
    while let Some(f) = stack.pop() {
        if !sh.codes.insert(Rc::as_ptr(&f) as usize) {
            continue;
        }
        c.codes += 1;
        c.code_ops += f.ops.len();
        let header = size_of::<FunctionCode>() + 2 * size_of::<usize>();
        let ops = f.ops.capacity() * size_of::<crate::bytecode::Op>();
        let pos = f.positions.capacity() * size_of::<crate::ast::Pos>();
        let cons = f.constants.capacity() * size_of::<Value>();
        let ic = std::mem::size_of_val(&*f.ics) + std::mem::size_of_val(&*f.call_ics) + std::mem::size_of_val(&*f.ic_keys);
        let mut misc = header;
        // A group of lazy stubs and their copies can share one empty table set.
        if sh.code_tables.insert(Rc::as_ptr(&f.tables) as usize) {
            misc += size_of::<crate::bytecode::FunctionTables>() + 2 * size_of::<usize>();
        }
        misc += f.functions.capacity() * size_of::<Rc<FunctionCode>>();
        misc += f.handlers.capacity() * size_of::<crate::bytecode::Handler>();
        misc += (f.reg_names.capacity() + f.slot_names.capacity()) * size_of::<JsStr>();
        misc += f.param_locs.capacity() * size_of::<crate::bytecode::VarLoc>();
        misc += f.depths.capacity() * 2;
        misc += f.templates.capacity() * size_of::<(Vec<Option<JsStr>>, Vec<JsStr>)>();
        misc += f.eval_sites.capacity() * size_of::<usize>();
        misc += f.block_names.capacity() * size_of::<usize>();
        let mut stub = 0usize;
        if let Some(lz) = &f.lazy {
            stub = lz.census_bytes();
            let (spans, tree) = lz.census_func();
            stub += tree;
            c.code.stub_spans += spans;
            c.code.stub_trees += 1 - spans;
            c.code.stub_tree_bytes += tree;
            if let Some(scope) = lz.census_scope() {
                let (n, bytes) = scope.census_chain(&mut sh.scope_views);
                c.code.scope_views += n;
                c.code.scope_view_bytes += bytes;
            }
        }
        let b = ops + pos + cons + ic + misc + stub;
        let cc = &mut c.code;
        if f.lazy.is_some() {
            cc.stubs += 1;
            cc.stub_bytes += header + stub;
        } else {
            cc.compiled += 1;
            cc.ops_bytes += ops;
            cc.positions_bytes += pos;
            cc.constants_bytes += cons;
            cc.ic_bytes += ic;
            cc.misc_bytes += misc;
            cc.header_bytes += header;
            #[cfg(feature = "jit")]
            if f.jit.s.entry.get() != 0 {
                cc.jitted += 1;
                cc.jitted_bytes += b;
            }
            #[cfg(feature = "jit")]
            {
                let n = f.jit.s.counter.get();
                let cb = match n {
                    0 => &mut cc.calls_zero,
                    1 => &mut cc.calls_one,
                    2..=9 => &mut cc.calls_few,
                    _ => &mut cc.calls_many,
                };
                cb.add(1, b);
            }
            let age = epoch.wrapping_sub(f.last_run.get());
            let ab = match age {
                0 => &mut cc.age0,
                1 => &mut cc.age1,
                2..=3 => &mut cc.age2_3,
                _ => &mut cc.age4p,
            };
            ab.add(1, b);
            if crate::heap::code_is_cold(&f, crate::heap::FlushRule::idle(epoch)) {
                cc.flushable.add(1, b);
            }
        }
        c.code_bytes += b;
        if let Some(src) = &f.source {
            if sh.srcs.insert(src.as_ptr() as usize) {
                c.code_source_bytes += src.len();
                c.code_bytes += src.len();
                c.code.sources += 1;
            }
        }
        for k in &f.constants {
            st.value(k, c);
        }
        for n in f.reg_names.iter().chain(f.slot_names.iter()) {
            st.visit(n, c);
        }
        st.visit(&f.name, c);
        for n in f.functions.iter() {
            stack.push(n.clone());
        }
        if let Some(n) = f.compiled_code() {
            stack.push(n);
        }
        if let Some(n) = f.shared_code.get() {
            stack.push(n.clone());
        }
    }
}

impl Heap {
    /// Walk every live object once (see the module comment).
    pub fn census(&self) -> HeapCensus {
        self.census_with_sources(&mut HashSet::new())
    }

    /// Count a source allocation just once when the caller visits several
    /// heaps or the DOM retains that same source as text.
    pub fn census_with_sources(&self, sources: &mut HashSet<usize>) -> HeapCensus {
        let mut c = HeapCensus {
            table_len: self.objects.len(),
            table_capacity: self.objects.capacity(),
            slot_bytes: SLOT_BYTES,
            table_bytes: self.objects.capacity() * SLOT_BYTES,
            table_len_bytes: self.objects.len() * SLOT_BYTES,
            marks_bytes: self.marks.capacity(),
            side_bytes: self.free.capacity() * 4 + self.grey.capacity() * 4 + self.weak.capacity() * 4 + self.swept.capacity() * 4,
            size_object: size_of::<Object>(),
            size_option_object: size_of::<Option<Object>>(),
            size_property: size_of::<Property>(),
            size_object_kind: size_of::<ObjectKind>(),
            size_property_map: size_of::<crate::shape::PropertyMap>(),
            size_str_box: size_of::<crate::value::StrBox>(),
            size_closure: size_of::<Closure>(),
            size_native: size_of::<NativeFunction>(),
            size_value: size_of::<Value>(),
            ..Default::default()
        };
        let mut st = Strings::default();
        let mut sh = Shared { srcs: std::mem::take(sources), ..Default::default() };
        let mut kinds: HashMap<&'static str, CB> = HashMap::new();
        let total_live = self.objects.iter().filter(|o| o.is_some()).count();
        let marks = [total_live / 2, total_live * 9 / 10, total_live * 99 / 100, total_live.saturating_sub(1)];
        for (k, n) in [64usize, 256, 1024].iter().enumerate() {
            c.free_blocks[k] = self.objects.chunks_exact(*n).filter(|b| b.iter().all(|o| o.is_none())).count();
        }
        let mut seen = 0usize;
        for (slot_index, slot) in self.objects.iter().enumerate() {
            let Some(o) = slot else {
                c.free_slots += 1;
                continue;
            };
            for (k, m) in marks.iter().enumerate() {
                if seen == *m {
                    c.live_slot_pct[k] = slot_index + 1;
                }
            }
            seen += 1;
            let mut payload = 0usize;
            // properties
            match o.props.census_view() {
                MapView::Shaped { values, capacity, .. } => {
                    c.shaped_objects += 1;
                    c.shaped_values_bytes += capacity * size_of::<Property>();
                    c.shaped_values_len += values.len();
                    c.shaped_values_cap += capacity;
                    c.count_hist[bucket(values.len())] += 1;
                    c.cap_hist[bucket(capacity)] += 1;
                    for p in values {
                        st.value(&p.value, &mut c);
                        if p.is_accessor() {
                            // Accessors are stored inline: no extra bytes.
                            c.accessors.add(1, 0);
                            if let Some(g) = p.setter() {
                                st.value(&g, &mut c);
                            }
                        }
                    }
                }
                MapView::Dict { entries, entries_capacity, index_capacity } => {
                    c.dict_objects += 1;
                    c.dict_entries_len += entries.iter().flatten().count();
                    c.dict_bytes += entries_capacity * size_of::<Option<(crate::value::PropertyKey, Property)>>() + index_capacity * (size_of::<(crate::value::PropertyKey, usize)>() + 1) + 64;
                    for (k, p) in entries.iter().flatten() {
                        if let crate::value::PropertyKey::String(s) = k {
                            st.visit(s, &mut c);
                        }
                        st.value(&p.value, &mut c);
                        if p.is_accessor() {
                            // Accessors are stored inline: no extra bytes.
                            c.accessors.add(1, 0);
                            if let Some(g) = p.setter() {
                                st.value(&g, &mut c);
                            }
                        }
                    }
                }
            }
            // kind payloads
            match &o.kind {
                ObjectKind::Array { elements, .. } => {
                    c.arrays += 1;
                    c.array_cap_bytes += elements.capacity() * size_of::<Value>();
                    c.array_len_bytes += elements.len() * size_of::<Value>();
                    for e in elements {
                        st.value(e, &mut c);
                    }
                }
                ObjectKind::Function(cl) => {
                    payload = size_of::<Closure>();
                    c.closures.add(1, payload);
                    if let Some(e) = &cl.extra {
                        c.closures.add(0, size_of::<crate::heap::ClosureExtra>() + size_of::<usize>());
                        for v in [&e.this_value, &e.new_target, &e.fields, &e.arguments] {
                            st.value(v, &mut c);
                        }
                    }
                    visit_code(&cl.code, &mut c, &mut st, &mut sh, self.collections);
                }
                ObjectKind::Native(n) => {
                    payload = size_of::<NativeFunction>() + n.captures.capacity() * size_of::<Value>();
                    if let Some(d) = &n.data {
                        if sh.natives_data.insert(Rc::as_ptr(d) as *const () as usize) {
                            payload += std::mem::size_of_val(&**d);
                        }
                    }
                    c.natives.add(1, payload);
                    st.visit(&n.name, &mut c);
                    for v in &n.captures {
                        st.value(v, &mut c);
                    }
                }
                ObjectKind::Bound(b) => {
                    payload = size_of::<BoundFunction>() + b.args.capacity() * size_of::<Value>();
                    c.other_payload.add(1, payload);
                    st.value(&b.this, &mut c);
                    for v in &b.args {
                        st.value(v, &mut c);
                    }
                }
                ObjectKind::Scope(s) => {
                    let n = s.slots.len();
                    payload = ScopeBox::layout(n).0.size();
                    c.scopes.add(1, payload);
                    c.scope_slots += n;
                    for v in s.slots.iter() {
                        st.value(v, &mut c);
                    }
                    if let Some(names) = &s.names {
                        if sh.scope_names.insert(Rc::as_ptr(names) as usize) {
                            c.scopes.bytes += names.capacity() * size_of::<JsStr>() + 40;
                            for n in names.iter() {
                                st.visit(n, &mut c);
                            }
                        }
                    }
                }
                ObjectKind::MappedArguments(m) => {
                    payload = size_of::<ArgMap>() + m.slots.capacity() * 4;
                    c.other_payload.add(1, payload);
                }
                ObjectKind::String(s) => st.visit(s, &mut c),
                ObjectKind::RegExp(r) => {
                    payload = size_of::<RegExpData>();
                    if sh.regex.insert(Rc::as_ptr(&r.regex) as usize) {
                        payload += size_of::<crate::regex::Regex>();
                    }
                    c.other_payload.add(1, payload);
                    st.visit(&r.source, &mut c);
                    st.visit(&r.flags, &mut c);
                    st.visit(&r.original_source, &mut c);
                }
                ObjectKind::Map(m) | ObjectKind::Set(m) | ObjectKind::WeakMap(m) | ObjectKind::WeakSet(m) => {
                    payload = size_of::<MapData>() + m.entries.capacity() * size_of::<Option<(Value, Value)>>() + m.hashes.capacity() * 4 + m.table.capacity() * 4;
                    c.maps.add(1, payload);
                    for (k, v) in m.entries.iter().flatten() {
                        st.value(k, &mut c);
                        st.value(v, &mut c);
                    }
                }
                ObjectKind::Generator(g) => {
                    payload = size_of::<GeneratorData>() + g.frame.as_ref().map_or(0, |_| size_of::<Frame>()) + g.queue.capacity() * size_of::<(GenRequestKind, Value, ObjectId)>();
                    c.other_payload.add(1, payload);
                }
                ObjectKind::Promise(p) => {
                    payload = size_of::<PromiseData>() + (p.fulfill_reactions.capacity() + p.reject_reactions.capacity()) * size_of::<PromiseReaction>();
                    c.other_payload.add(1, payload);
                    st.value(&p.value, &mut c);
                }
                ObjectKind::ArrayBuffer(b) => {
                    payload = size_of::<ArrayBufferData>();
                    if sh.buffers.insert(Rc::as_ptr(&b.bytes) as usize) {
                        payload += b.bytes.borrow().capacity() + size_of::<std::cell::RefCell<Vec<u8>>>();
                    }
                    c.buffers.add(1, payload);
                }
                ObjectKind::TypedArray(_) | ObjectKind::DataView(_) => {
                    payload = size_of::<TypedArrayData>();
                    c.other_payload.add(1, payload);
                }
                ObjectKind::ArrayIterator { target, .. } => st.value(target, &mut c),
                ObjectKind::StringIterator { string, .. } | ObjectKind::RegExpStringIterator { string, .. } => st.visit(string, &mut c),
                ObjectKind::ForInIterator(f) => {
                    payload = size_of::<ForInState>() + f.keys.capacity() * size_of::<JsStr>();
                    c.other_payload.add(1, payload);
                    for k in &f.keys {
                        st.visit(k, &mut c);
                    }
                }
                ObjectKind::Host(h) => {
                    payload = std::mem::size_of_val(&**h);
                    c.hosts.add(1, payload);
                }
                ObjectKind::ModuleBinding { name, .. } => st.visit(name, &mut c),
                ObjectKind::Slots(s) => {
                    payload = size_of::<SlotData>() + (s.values.capacity() + s.list.capacity()) * size_of::<Value>();
                    c.other_payload.add(1, payload);
                    for v in s.values.iter().chain(s.list.iter()) {
                        st.value(v, &mut c);
                    }
                }
                _ => {}
            }
            let e = kinds.entry(o.kind.name()).or_default();
            e.count += 1;
            e.bytes += payload;
        }
        let mut kinds: Vec<_> = kinds.into_iter().collect();
        kinds.sort_by(|a, b| b.1.count.cmp(&a.1.count));
        c.kinds = kinds;
        // Shapes (their key strings join the string census).
        let mut keys: Vec<JsStr> = Vec::new();
        c.shapes = crate::shape::shape_census(&mut |s| keys.push(s.clone()));
        for k in &keys {
            st.visit(k, &mut c);
        }
        let (n, b) = crate::value::intern_table_stats();
        c.intern_entries = n;
        c.intern_bytes = b;
        #[cfg(feature = "jit")]
        {
            c.jit_code_bytes = crate::jit::code_bytes();
        }
        c.thread_bytes = crate::alloc::thread_bytes_in_use();
        c.process_bytes = crate::alloc::process_bytes_in_use();
        *sources = sh.srcs;
        c
    }
}

#[cfg(test)]
mod tests {
    use crate::realm::Realm;

    #[test]
    fn a_script_source_already_counted_in_the_dom_is_not_charged_twice() {
        let mut realm = Realm::new();
        let text = format!("/*{}*/function keepSource() {{return 17}}", "test".repeat(18000));
        let Some(source) = crate::srcshare::share_large(&text) else { return };
        realm.eval(&text, "shared.js").unwrap();
        let standalone = realm.heap_census();
        let mut sources = std::collections::HashSet::from([source.as_ptr() as usize]);
        let together = realm.heap.census_with_sources(&mut sources);
        assert_eq!(standalone.code_source_bytes, together.code_source_bytes + text.len());
        assert_eq!(standalone.code_bytes, together.code_bytes + text.len());
    }

    #[test]
    fn census_counts_are_sane() {
        let mut realm = Realm::new();
        let before = realm.heap_census();
        realm
            .eval(
                r#"
                var keep = [];
                for (var i = 0; i < 300; i++) {
                    var o = { a: i, b: 'v' + i, c: [i, i + 1], f: function () { return i; } };
                    keep.push(o);
                }
                var same = []; for (var j = 0; j < 50; j++) same.push('rep' + 'eated-string-' + 'x'.repeat(30) + String(j % 2));
                var m = new Map(); m.set(1, 'a'); var big = {}; for (var k = 0; k < 200; k++) big['k' + k] = k;
                "#,
                "census.js",
            )
            .unwrap();
        let c = realm.heap_census();
        assert!(c.table_len - c.free_slots >= before.table_len - before.free_slots + 600, "{c:?}");
        assert_eq!(c.table_bytes, c.table_capacity * c.slot_bytes);
        assert_eq!(c.count_hist.iter().sum::<usize>(), c.shaped_objects);
        assert_eq!(c.cap_hist.iter().sum::<usize>(), c.shaped_objects);
        assert!(c.shaped_values_cap >= c.shaped_values_len);
        assert!(c.dict_objects >= 1, "an object with 200 keys is a dictionary");
        assert!(c.arrays >= 300);
        assert!(c.closures.count >= 300 && c.codes >= 1);
        assert!(c.maps.count >= 1);
        assert!(c.strings > 300 && c.string_bytes > 0);
        assert!(c.dup_strings >= 40, "repeated strings are found: {}", c.dup_strings);
        assert!(c.shapes.shapes > 1 && c.shapes.key_vecs >= 1);
        assert!(c.accounted() > 0);
        assert!(!c.one_line().is_empty() && c.detail_lines().len() > 8);
        assert!(c.kinds.iter().any(|(n, cb)| *n == "Array" && cb.count >= 300));
    }
}
