//! Runs [`ir::Program`](super::ir::Program) for [`LANES`] invocations at once.
//!
//! Every memory cell holds one value per lane, so an instruction is decoded
//! once and its arithmetic is a short loop the compiler turns into vector
//! code. Lanes that take different branches are split into groups which run
//! one after another (the one furthest behind first) and merge again when
//! they reach the same instruction.
//!
//! For fragments the lanes are two rows of eight pixels, that is four 2×2
//! quads: derivatives are differences inside a quad.
use super::builtins::{self, Builtin, Tex};
use super::exec::{arith, conv, Textures};
use super::ir::*;
use super::types::{Base, SamplerDim, Scalar, Type};

pub(crate) const LANES: usize = 16;
const ROW: usize = LANES / 2;

/// One cell, or a mask (all bits set in the lanes it selects).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(align(64))]
pub(crate) struct Lanes(pub [u32; LANES]);

pub(crate) type Floats = [f32; LANES];

impl Lanes {
    pub const ZERO: Lanes = Lanes([0; LANES]);
    pub const ALL: Lanes = Lanes([!0; LANES]);
    #[inline(always)]
    pub fn splat(v: u32) -> Lanes {
        Lanes([v; LANES])
    }
    #[inline(always)]
    pub fn floats(&self) -> Floats {
        self.0.map(f32::from_bits)
    }
    #[inline(always)]
    pub fn of(v: Floats) -> Lanes {
        Lanes(v.map(f32::to_bits))
    }
    #[inline(always)]
    pub fn any(&self) -> bool {
        self.0.iter().fold(0, |a, b| a | b) != 0
    }
    #[inline(always)]
    pub fn and(&self, o: &Lanes) -> Lanes {
        Lanes(std::array::from_fn(|i| self.0[i] & o.0[i]))
    }
    #[inline(always)]
    pub fn or(&self, o: &Lanes) -> Lanes {
        Lanes(std::array::from_fn(|i| self.0[i] | o.0[i]))
    }
    #[inline(always)]
    fn and_not(&self, o: &Lanes) -> Lanes {
        Lanes(std::array::from_fn(|i| self.0[i] & !o.0[i]))
    }
    /// Replaces the lanes selected by `m`.
    #[inline(always)]
    pub fn put(&mut self, v: &Lanes, m: &Lanes) {
        for i in 0..LANES {
            self.0[i] = (v.0[i] & m.0[i]) | (self.0[i] & !m.0[i]);
        }
    }
}

/// A filtered texture lookup of every lane (see [`Textures::sample`]).
pub(crate) struct Lookup {
    pub unit: u32,
    pub dim: SamplerDim,
    pub coord: [Floats; 3],
    pub lod: Option<Floats>,
    pub bias: Floats,
    pub offset: [Lanes; 3],
    pub compare: Option<Floats>,
    pub grad: Option<([Floats; 3], [Floats; 3])>,
}

/// Lanes at one place of the program.
struct Group {
    pc: usize,
    mask: Lanes,
    stack: Vec<usize>,
}

pub(crate) struct Finished {
    /// Lanes that reached the end; the others were discarded.
    pub done: Lanes,
    /// The instruction budget ran out (runaway loop).
    pub aborted: bool,
}

/// Runs the lanes of `mask` from the program's entry. `quads` tells that the
/// lanes are pixels laid out as the module describes.
pub(crate) fn run(prog: &Program, mem: &mut [Lanes], tex: &dyn Textures, budget: u64, mask: &Lanes, quads: bool) -> Finished {
    #[cfg(target_arch = "x86_64")]
    if avx2() {
        // SAFETY: the processor has AVX2, the one thing the function asks for.
        return unsafe { run_avx2(prog, mem, tex, budget, mask, quads) };
    }
    run_lanes(prog, mem, tex, budget, mask, quads)
}

/// Whether vector code for AVX2 can be used.
#[cfg(target_arch = "x86_64")]
#[inline]
pub(crate) fn avx2() -> bool {
    std::arch::is_x86_feature_detected!("avx2")
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn run_avx2(prog: &Program, mem: &mut [Lanes], tex: &dyn Textures, budget: u64, mask: &Lanes, quads: bool) -> Finished {
    run_lanes(prog, mem, tex, budget, mask, quads)
}

/// Lets the group furthest behind run next and merges the groups that met.
#[inline(never)]
fn schedule(cur: &mut Group, waiting: &mut Vec<Group>) {
    let mut i = 0;
    while i < waiting.len() {
        let g = &waiting[i];
        if g.pc == cur.pc && g.stack == cur.stack {
            cur.mask = cur.mask.or(&g.mask);
            waiting.swap_remove(i);
            continue;
        }
        // (Inside a function first: its callers wait behind the call.)
        if (std::cmp::Reverse(g.stack.len()), g.pc) < (std::cmp::Reverse(cur.stack.len()), cur.pc) {
            std::mem::swap(cur, &mut waiting[i]);
            i = 0;
            continue;
        }
        i += 1;
    }
}

#[inline(always)]
fn float1(mem: &mut [Lanes], dst: usize, (a, s): (usize, usize), n: usize, m: &Lanes, f: impl Fn(f32) -> f32) {
    let mut out = [Lanes::ZERO; 4];
    for c in 0..n {
        let x = mem[a + c * s].floats();
        out[c] = Lanes::of(std::array::from_fn(|i| f(x[i])));
    }
    for c in 0..n {
        mem[dst + c].put(&out[c], m);
    }
}

#[inline(always)]
fn float2(mem: &mut [Lanes], dst: usize, (a, sa): (usize, usize), (b, sb): (usize, usize), n: usize, m: &Lanes, f: impl Fn(f32, f32) -> f32) {
    let mut out = [Lanes::ZERO; 4];
    for c in 0..n {
        let (x, y) = (mem[a + c * sa].floats(), mem[b + c * sb].floats());
        out[c] = Lanes::of(std::array::from_fn(|i| f(x[i], y[i])));
    }
    for c in 0..n {
        mem[dst + c].put(&out[c], m);
    }
}

#[inline(always)]
fn float3(mem: &mut [Lanes], dst: usize, a: [(usize, usize); 3], n: usize, m: &Lanes, f: impl Fn(f32, f32, f32) -> f32) {
    let mut out = [Lanes::ZERO; 4];
    for c in 0..n {
        let [x, y, z] = a.map(|(at, s)| mem[at + c * s].floats());
        out[c] = Lanes::of(std::array::from_fn(|i| f(x[i], y[i], z[i])));
    }
    for c in 0..n {
        mem[dst + c].put(&out[c], m);
    }
}

/// Component-wise `f` in order, as the one-lane interpreter does it (the
/// result may overlap an operand).
#[inline(always)]
fn cells2(mem: &mut [Lanes], dst: usize, (a, sa): (usize, bool), (b, sb): (usize, bool), n: usize, m: &Lanes, f: impl Fn(u32, u32) -> u32) {
    for c in 0..n {
        let x = mem[if sa { a } else { a + c }];
        let y = mem[if sb { b } else { b + c }];
        let v = Lanes(std::array::from_fn(|i| f(x.0[i], y.0[i])));
        mem[dst + c].put(&v, m);
    }
}

#[inline(always)]
fn dot(mem: &[Lanes], (a, sa): (usize, usize), (b, sb): (usize, usize), n: usize) -> Floats {
    let mut s = [0f32; LANES];
    for c in 0..n {
        let (x, y) = (&mem[a + c * sa].0, &mem[b + c * sb].0);
        for i in 0..LANES {
            s[i] += f32::from_bits(x[i]) * f32::from_bits(y[i]);
        }
    }
    s
}

/// Differences along x and along y inside each quad; zero where the
/// neighbour does not run.
#[inline(always)]
fn derivatives(v: &Floats, m: &Lanes) -> (Floats, Floats) {
    let diff = |a: usize, b: usize| if m.0[a] & m.0[b] != 0 { v[b] - v[a] } else { 0.0 };
    (std::array::from_fn(|i| diff(i & !1, i | 1)), std::array::from_fn(|i| diff(i % ROW, i % ROW + ROW)))
}

/// Sends the lanes of `taken` to `target`; the others go on.
fn branch(cur: &mut Group, waiting: &mut Vec<Group>, taken: Lanes, target: usize) {
    if !taken.any() {
        return;
    }
    let rest = cur.mask.and_not(&taken);
    if rest.any() {
        waiting.push(Group { pc: cur.pc, mask: rest, stack: cur.stack.clone() });
    }
    cur.mask = taken;
    cur.pc = target;
}

#[inline(always)]
fn run_lanes(prog: &Program, mem: &mut [Lanes], tex: &dyn Textures, budget: u64, mask: &Lanes, quads: bool) -> Finished {
    let code = &prog.code;
    let mut cur = Group { pc: prog.entry as usize, mask: *mask, stack: Vec::new() };
    let mut waiting: Vec<Group> = Vec::new();
    let mut done = Lanes::ZERO;
    let mut steps = 0u64;
    loop {
        steps += 1;
        if steps > budget {
            return Finished { done, aborted: true };
        }
        if !waiting.is_empty() {
            schedule(&mut cur, &mut waiting);
        }
        let op = &code[cur.pc];
        cur.pc += 1;
        let m = cur.mask;
        let m = &m;
        let mut ended = false;
        match op {
            Op::Copy { dst, src, n } => {
                let (d, s, n) = (*dst as usize, *src as usize, *n as usize);
                // (Overlapping ranges copy as if through a buffer.)
                if d <= s || d >= s + n {
                    for i in 0..n {
                        let v = mem[s + i];
                        mem[d + i].put(&v, m);
                    }
                } else {
                    for i in (0..n).rev() {
                        let v = mem[s + i];
                        mem[d + i].put(&v, m);
                    }
                }
            }
            Op::Conv { dst, src, n, from, to, splat } => {
                let (d, s, n) = (*dst as usize, *src as usize, *n as usize);
                for c in 0..n {
                    let x = mem[if *splat { s } else { s + c }];
                    let v = match (from, to) {
                        (Scalar::Int, Scalar::Float) => Lanes(x.0.map(|c| (c as i32 as f32).to_bits())),
                        _ if from == to => x,
                        _ => Lanes(x.0.map(|c| conv(c, *from, *to))),
                    };
                    mem[d + c].put(&v, m);
                }
            }
            Op::Swz { dst, src, comps, n } => {
                let n = *n as usize;
                let t: [Lanes; 4] = std::array::from_fn(|i| if i < n { mem[*src as usize + comps[i] as usize] } else { Lanes::ZERO });
                for i in 0..n {
                    mem[*dst as usize + i].put(&t[i], m);
                }
            }
            Op::Arith { op, k, dst, a, b, n, sa, sb } => {
                let (d, a, b, n) = (*dst as usize, (*a as usize, *sa), (*b as usize, *sb), *n as usize);
                let f = f32::from_bits;
                match (k, op) {
                    (Scalar::Float, AOp::Add) => cells2(mem, d, a, b, n, m, |x, y| (f(x) + f(y)).to_bits()),
                    (Scalar::Float, AOp::Sub) => cells2(mem, d, a, b, n, m, |x, y| (f(x) - f(y)).to_bits()),
                    (Scalar::Float, AOp::Mul) => cells2(mem, d, a, b, n, m, |x, y| (f(x) * f(y)).to_bits()),
                    (Scalar::Float, AOp::Div) => cells2(mem, d, a, b, n, m, |x, y| (f(x) / f(y)).to_bits()),
                    (_, AOp::Add) => cells2(mem, d, a, b, n, m, |x, y| x.wrapping_add(y)),
                    (_, AOp::Sub) => cells2(mem, d, a, b, n, m, |x, y| x.wrapping_sub(y)),
                    (_, AOp::Mul) => cells2(mem, d, a, b, n, m, |x, y| x.wrapping_mul(y)),
                    _ => cells2(mem, d, a, b, n, m, |x, y| arith(*op, *k, x, y)),
                }
            }
            Op::Neg { k, dst, a, n } => {
                for c in 0..*n as usize {
                    let x = mem[*a as usize + c];
                    let v = match k {
                        Scalar::Float => Lanes(x.0.map(|c| c ^ 0x8000_0000)),
                        _ => Lanes(x.0.map(|c| c.wrapping_neg())),
                    };
                    mem[*dst as usize + c].put(&v, m);
                }
            }
            Op::Not { dst, a } => {
                let v = Lanes(mem[*a as usize].0.map(|c| (c == 0) as u32));
                mem[*dst as usize].put(&v, m);
            }
            Op::BitNot { dst, a, n } => {
                for c in 0..*n as usize {
                    let v = Lanes(mem[*a as usize + c].0.map(|c| !c));
                    mem[*dst as usize + c].put(&v, m);
                }
            }
            Op::Cmp { op, k, dst, a, b } => {
                let (d, a, b) = (*dst as usize, (*a as usize, false), (*b as usize, false));
                let f = f32::from_bits;
                match (k, op) {
                    (Scalar::Float, COp::Lt) => cells2(mem, d, a, b, 1, m, |x, y| (f(x) < f(y)) as u32),
                    (Scalar::Float, COp::Le) => cells2(mem, d, a, b, 1, m, |x, y| (f(x) <= f(y)) as u32),
                    (Scalar::Float, COp::Gt) => cells2(mem, d, a, b, 1, m, |x, y| (f(x) > f(y)) as u32),
                    (Scalar::Float, COp::Ge) => cells2(mem, d, a, b, 1, m, |x, y| (f(x) >= f(y)) as u32),
                    (Scalar::Int, COp::Lt) => cells2(mem, d, a, b, 1, m, |x, y| ((x as i32) < y as i32) as u32),
                    (Scalar::Int, COp::Le) => cells2(mem, d, a, b, 1, m, |x, y| (x as i32 <= y as i32) as u32),
                    (Scalar::Int, COp::Gt) => cells2(mem, d, a, b, 1, m, |x, y| (x as i32 > y as i32) as u32),
                    (Scalar::Int, COp::Ge) => cells2(mem, d, a, b, 1, m, |x, y| (x as i32 >= y as i32) as u32),
                    (_, COp::Lt) => cells2(mem, d, a, b, 1, m, |x, y| (x < y) as u32),
                    (_, COp::Le) => cells2(mem, d, a, b, 1, m, |x, y| (x <= y) as u32),
                    (_, COp::Gt) => cells2(mem, d, a, b, 1, m, |x, y| (x > y) as u32),
                    (_, COp::Ge) => cells2(mem, d, a, b, 1, m, |x, y| (x >= y) as u32),
                }
            }
            Op::Eq { dst, a, b, kinds, ne } => {
                let mut eq = [1u32; LANES];
                for (c, k) in kinds.iter().enumerate() {
                    let (x, y) = (&mem[*a as usize + c].0, &mem[*b as usize + c].0);
                    for i in 0..LANES {
                        eq[i] &= match k {
                            Scalar::Float => f32::from_bits(x[i]) == f32::from_bits(y[i]),
                            Scalar::Bool => (x[i] != 0) == (y[i] != 0),
                            _ => x[i] == y[i],
                        } as u32;
                    }
                }
                let v = Lanes(eq.map(|e| e ^ *ne as u32));
                mem[*dst as usize].put(&v, m);
            }
            Op::LogicalXor { dst, a, b } => cells2(mem, *dst as usize, (*a as usize, false), (*b as usize, false), 1, m, |x, y| ((x != 0) != (y != 0)) as u32),
            Op::MatMul { dst, a, b, r, k, c } => {
                let (r, k, c) = (*r as usize, *k as usize, *c as usize);
                let mut out = [Lanes::ZERO; 16];
                for col in 0..c {
                    for row in 0..r {
                        out[col * r + row] = Lanes::of(dot(mem, (*a as usize + row, r), (*b as usize + col * k, 1), k));
                    }
                }
                for i in 0..r * c {
                    mem[*dst as usize + i].put(&out[i], m);
                }
            }
            Op::MatResize { dst, src, sc, sr, dc, dr } => {
                let (sc, sr, dc, dr) = (*sc as usize, *sr as usize, *dc as usize, *dr as usize);
                let mut out = [Lanes::ZERO; 16];
                for col in 0..dc {
                    for row in 0..dr {
                        out[col * dr + row] = if col < sc && row < sr {
                            mem[*src as usize + col * sr + row]
                        } else {
                            Lanes::splat(if col == row { 1f32.to_bits() } else { 0 })
                        };
                    }
                }
                for i in 0..dc * dr {
                    mem[*dst as usize + i].put(&out[i], m);
                }
            }
            Op::MatDiag { dst, src, c, r } => {
                let v = mem[*src as usize];
                for col in 0..*c as usize {
                    for row in 0..*r as usize {
                        mem[*dst as usize + col * *r as usize + row].put(if col == row { &v } else { &Lanes::ZERO }, m);
                    }
                }
            }
            Op::Call1 { b, dst, args, ret } => builtin(*b, *dst as usize, args, ret, mem, m, quads),
            Op::Tex { t, b, dst, args, shadow, .. } => {
                let (v, n) = texture(*t, *b, args, mem, tex, *shadow, m, quads);
                for i in 0..n {
                    mem[*dst as usize + i].put(&v[i], m);
                }
            }
            Op::Index { acc, idx, stride, len, unsigned, first } => {
                let raw = mem[*idx as usize];
                let old = mem[*acc as usize];
                let last = *len - 1;
                let v = Lanes(std::array::from_fn(|i| {
                    let at = if *unsigned { raw.0[i].min(last) } else { (raw.0[i] as i32).max(0).min(last as i32) as u32 };
                    let v = at.wrapping_mul(*stride);
                    if *first { v } else { old.0[i].wrapping_add(v) }
                }));
                mem[*acc as usize].put(&v, m);
            }
            Op::Load { dst, base, off, n, comps } => {
                let (d, base) = (*dst as usize, *base as usize);
                let n = comps.map_or(*n as usize, |(_, k)| k as usize);
                let from = |c: usize| comps.map_or(c, |(at, _)| at[c] as usize);
                match off {
                    None if n <= 4 => {
                        let t: [Lanes; 4] = std::array::from_fn(|c| if c < n { mem[base + from(c)] } else { Lanes::ZERO });
                        for c in 0..n {
                            mem[d + c].put(&t[c], m);
                        }
                    }
                    _ => {
                        let off = off.map_or(Lanes::ZERO, |o| mem[o as usize]);
                        let mut t = vec![0u32; n];
                        for i in (0..LANES).filter(|i| m.0[*i] != 0) {
                            for (c, t) in t.iter_mut().enumerate() {
                                *t = mem[base + off.0[i] as usize + from(c)].0[i];
                            }
                            for (c, t) in t.iter().enumerate() {
                                mem[d + c].0[i] = *t;
                            }
                        }
                    }
                }
            }
            Op::Store { base, off, src, n, comps } => {
                let (s, base) = (*src as usize, *base as usize);
                let n = comps.map_or(*n as usize, |(_, k)| k as usize);
                let to = |c: usize| comps.map_or(c, |(at, _)| at[c] as usize);
                match off {
                    None if n <= 4 => {
                        let t: [Lanes; 4] = std::array::from_fn(|c| if c < n { mem[s + c] } else { Lanes::ZERO });
                        for c in 0..n {
                            mem[base + to(c)].put(&t[c], m);
                        }
                    }
                    _ => {
                        let off = off.map_or(Lanes::ZERO, |o| mem[o as usize]);
                        let mut t = vec![0u32; n];
                        for i in (0..LANES).filter(|i| m.0[*i] != 0) {
                            for (c, t) in t.iter_mut().enumerate() {
                                *t = mem[s + c].0[i];
                            }
                            for (c, t) in t.iter().enumerate() {
                                mem[base + off.0[i] as usize + to(c)].0[i] = *t;
                            }
                        }
                    }
                }
            }
            Op::Jmp(t) => cur.pc = *t as usize,
            Op::Jz(c, t) => {
                let v = mem[*c as usize];
                let taken = Lanes(std::array::from_fn(|i| if v.0[i] == 0 { m.0[i] } else { 0 }));
                branch(&mut cur, &mut waiting, taken, *t as usize);
            }
            Op::Jnz(c, t) => {
                let v = mem[*c as usize];
                let taken = Lanes(std::array::from_fn(|i| if v.0[i] != 0 { m.0[i] } else { 0 }));
                branch(&mut cur, &mut waiting, taken, *t as usize);
            }
            Op::Call(t) => {
                if cur.stack.len() >= 64 {
                    return Finished { done, aborted: true };
                }
                cur.stack.push(cur.pc);
                cur.pc = *t as usize;
            }
            Op::Ret => match cur.stack.pop() {
                Some(r) => cur.pc = r,
                None => {
                    done = done.or(m);
                    ended = true;
                }
            },
            Op::Discard => ended = true,
            Op::Halt => {
                done = done.or(m);
                ended = true;
            }
            Op::Switch { sel, unsigned, cases, default } => {
                let v = mem[*sel as usize];
                let to: [u32; LANES] = std::array::from_fn(|i| {
                    let v = if *unsigned { v.0[i] as i64 } else { v.0[i] as i32 as i64 };
                    cases.iter().find(|(c, _)| *c == v).map_or(*default, |(_, t)| *t)
                });
                while let Some(first) = (0..LANES).find(|i| cur.mask.0[*i] != 0) {
                    let same = Lanes(std::array::from_fn(|i| if to[i] == to[first] { cur.mask.0[i] } else { 0 }));
                    let rest = cur.mask.and_not(&same);
                    if !rest.any() {
                        cur.pc = to[first] as usize;
                        break;
                    }
                    waiting.push(Group { pc: to[first] as usize, mask: same, stack: cur.stack.clone() });
                    cur.mask = rest;
                }
            }
        }
        if ended {
            match waiting.pop() {
                Some(g) => cur = g,
                None => return Finished { done, aborted: false },
            }
        }
    }
}

#[inline(always)]
fn builtin(b: Builtin, dst: usize, args: &[(Addr, Type)], ret: &Type, mem: &mut [Lanes], m: &Lanes, quads: bool) {
    use Builtin::*;
    // Address and stride: a scalar argument serves every component.
    let arg = |i: usize| -> (usize, usize) { (args[i].0 as usize, (args[i].1.cells() > 1) as usize) };
    let n = ret.cells();
    let float = args.first().is_some_and(|(_, t)| t.scalar_kind() == Some(Scalar::Float));
    if matches!(b, Dfdx | Dfdy | Fwidth) {
        for c in 0..n {
            let (dx, dy) = if quads { derivatives(&mem[arg(0).0 + c].floats(), m) } else { ([0.0; LANES], [0.0; LANES]) };
            let v = match b {
                Dfdx => dx,
                Dfdy => dy,
                _ => std::array::from_fn(|i| dx[i].abs() + dy[i].abs()),
            };
            mem[dst + c].put(&Lanes::of(v), m);
        }
        return;
    }
    if float && n <= 4 {
        match b {
            Abs => return float1(mem, dst, arg(0), n, m, f32::abs),
            Floor => return float1(mem, dst, arg(0), n, m, f32::floor),
            Fract => return float1(mem, dst, arg(0), n, m, |x| x - x.floor()),
            Sqrt => return float1(mem, dst, arg(0), n, m, f32::sqrt),
            InverseSqrt => return float1(mem, dst, arg(0), n, m, |x| 1.0 / x.sqrt()),
            Min => return float2(mem, dst, arg(0), arg(1), n, m, f32::min),
            Max => return float2(mem, dst, arg(0), arg(1), n, m, f32::max),
            Clamp => return float3(mem, dst, [arg(0), arg(1), arg(2)], n, m, |x, a, b| x.max(a).min(b)),
            Mix => return float3(mem, dst, [arg(0), arg(1), arg(2)], n, m, |x, y, t| x * (1.0 - t) + y * t),
            Step => return float2(mem, dst, arg(0), arg(1), n, m, |e, x| if x < e { 0.0 } else { 1.0 }),
            Smoothstep => {
                return float3(mem, dst, [arg(0), arg(1), arg(2)], n, m, |e0, e1, x| {
                    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
                    t * t * (3.0 - 2.0 * t)
                })
            }
            Mod => return float2(mem, dst, arg(0), arg(1), n, m, |x, y| x - y * (x / y).floor()),
            Dot => {
                let v = dot(mem, arg(0), arg(1), args[0].1.cells());
                mem[dst].put(&Lanes::of(v), m);
                return;
            }
            Length => {
                let v = dot(mem, arg(0), arg(0), args[0].1.cells());
                mem[dst].put(&Lanes::of(v.map(f32::sqrt)), m);
                return;
            }
            Normalize => {
                let l = Lanes::of(dot(mem, arg(0), arg(0), n).map(f32::sqrt)).floats();
                for c in 0..n {
                    let x = mem[arg(0).0 + c].floats();
                    mem[dst + c].put(&Lanes::of(std::array::from_fn(|i| x[i] / l[i])), m);
                }
                return;
            }
            _ => {}
        }
    }
    each_lane(b, dst, args, ret, mem, m);
}

/// The remaining functions, one lane after another.
#[inline(never)]
fn each_lane(b: Builtin, dst: usize, args: &[(Addr, Type)], ret: &Type, mem: &mut [Lanes], m: &Lanes) {
    let n = ret.cells();
    for i in (0..LANES).filter(|i| m.0[*i] != 0) {
        let mut cells = [[0u32; 16]; 3];
        for (cells, (at, t)) in cells.iter_mut().zip(args) {
            for (c, cell) in cells.iter_mut().enumerate().take(t.cells()) {
                *cell = mem[*at as usize + c].0[i];
            }
        }
        let mut views: [(&[u32], &Type); 3] = [(&[], ret); 3];
        for (view, (cells, (_, t))) in views.iter_mut().zip(cells.iter().zip(args)) {
            *view = (&cells[..t.cells()], t);
        }
        let mut out = [0u32; 16];
        builtins::eval(b, &views[..args.len()], ret, &mut out[..n]);
        for (c, v) in out.iter().enumerate().take(n) {
            mem[dst + c].0[i] = *v;
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn texture(t: Tex, b: Builtin, args: &[(Addr, Type)], mem: &[Lanes], tex: &dyn Textures, shadow: bool, m: &Lanes, quads: bool) -> ([Lanes; 4], usize) {
    let units = mem[args[0].0 as usize];
    let dim = match args[0].1.base {
        Base::Sampler { dim, .. } => dim,
        _ => SamplerDim::D2,
    };
    let cell = |i: usize, c: usize| -> Lanes {
        let (a, ty) = &args[i];
        if c < ty.cells() { mem[*a as usize + c] } else { Lanes::ZERO }
    };
    let three = |i: usize| -> [Lanes; 3] { [cell(i, 0), cell(i, 1), cell(i, 2)] };
    let mut out = [Lanes::ZERO; 4];
    match b {
        Builtin::TextureSize => {
            let lod = cell(1, 0);
            for i in (0..LANES).filter(|i| m.0[*i] != 0) {
                let s = tex.size(units.0[i], dim, lod.0[i] as i32);
                for c in 0..3 {
                    out[c].0[i] = s[c] as u32;
                }
            }
            return (out, if matches!(dim, SamplerDim::D2 | SamplerDim::Cube) { 2 } else { 3 });
        }
        Builtin::TexelFetch | Builtin::TexelFetchOffset => {
            let (at, lod) = (three(1), cell(2, 0));
            let off = if b == Builtin::TexelFetchOffset { three(3) } else { [Lanes::ZERO; 3] };
            for i in (0..LANES).filter(|i| m.0[*i] != 0) {
                let v = tex.fetch(units.0[i], dim, at.map(|c| c.0[i] as i32), lod.0[i] as i32, off.map(|c| c.0[i] as i32));
                for c in 0..4 {
                    out[c].0[i] = v[c];
                }
            }
            return (out, if shadow { 1 } else { 4 });
        }
        _ => {}
    }
    let given = args[1].1.cells();
    let dims = if dim == SamplerDim::D2 { 2 } else { 3 };
    let q = t.proj.then(|| cell(1, given - 1).floats());
    let project = |c: Lanes| -> Floats {
        let v = c.floats();
        q.map_or(v, |q| std::array::from_fn(|i| v[i] / q[i]))
    };
    let mut l = Lookup { unit: 0, dim, coord: [[0.0; LANES]; 3], lod: None, bias: [0.0; LANES], offset: [Lanes::ZERO; 3], compare: None, grad: None };
    for c in 0..dims {
        l.coord[c] = project(cell(1, c));
    }
    if shadow {
        l.compare = Some(project(cell(1, if t.proj { 2 } else { dims })));
    }
    let mut i = 2;
    if t.lod {
        l.lod = Some(cell(i, 0).floats());
        i += 1;
    }
    if t.grad {
        l.grad = Some((three(i).map(|c| c.floats()), three(i + 1).map(|c| c.floats())));
        i += 2;
    }
    if t.offset {
        l.offset = three(i);
        i += 1;
    }
    if t.bias {
        l.bias = cell(i, 0).floats();
    }
    if quads && l.lod.is_none() && l.grad.is_none() {
        // Implicit level of detail from the coordinate's screen-space derivatives.
        let mut g = ([[0.0; LANES]; 3], [[0.0; LANES]; 3]);
        for c in 0..dims {
            (g.0[c], g.1[c]) = derivatives(&l.coord[c], m);
        }
        l.grad = Some(g);
    }
    // (One unit for all, unless a shader indexes an array of samplers.)
    let mut left = *m;
    while let Some(first) = (0..LANES).find(|i| left.0[*i] != 0) {
        l.unit = units.0[first];
        let same = Lanes(std::array::from_fn(|i| if units.0[i] == l.unit { left.0[i] } else { 0 }));
        let v = tex.sample_lanes(&l, &same);
        for c in 0..4 {
            out[c].put(&v[c], &same);
        }
        left = left.and_not(&same);
    }
    (out, if shadow { 1 } else { 4 })
}
