//! Numbers for the performance overlay: memory and CPU of this process, the
//! arithmetic that turns per-process readings into rows and totals, and the
//! frame counter. Nothing here runs unless the overlay is switched on.
//!
//! Every process reads its own `/proc/self` (isolated renderers run under
//! another uid, so the browser cannot read theirs) and reports over the
//! channel. Memory is PSS where the kernel offers it
//! (`smaps_rollup`, else the sum of `smaps`), RSS from `statm` as a last
//! resort, and the reading says which one it is: the two are never added up
//! without saying so.
#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

/// What a memory reading measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemKind {
    Pss,
    Rss,
}

/// One process's own reading.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    /// Monotonic milliseconds (`CLOCK_MONOTONIC`, shared by all processes of
    /// the device) when the reading was taken.
    pub at_ms: u64,
    /// CPU time of all threads (user + system), milliseconds.
    pub cpu_ms: u64,
    pub mem_kb: Option<(u64, MemKind)>,
    /// How long reading the memory took, microseconds (the overlay's cost).
    pub read_us: u32,
}

/// Adds the `Pss:` and `SwapPss:` lines of one line of `smaps` or
/// `smaps_rollup` to `acc` (`Pss_Anon:` and the like are other lines). The
/// system's own PSS total counts pages the phone has compressed into swap
/// (`SwapPss`), so a process does not look smaller exactly when memory is
/// short. Works on bytes: no allocation per line.
fn add_pss_line(line: &[u8], acc: &mut Option<u64>) {
    let rest = if let Some(r) = line.strip_prefix(b"Pss:") {
        acc.get_or_insert(0);
        r
    } else if let Some(r) = line.strip_prefix(b"SwapPss:") {
        r
    } else {
        return;
    };
    let digits = rest.iter().skip_while(|b| **b == b' ' || **b == b'\t').take_while(|b| b.is_ascii_digit());
    let kb = digits.fold(0u64, |n, d| n.saturating_mul(10).saturating_add((*d - b'0') as u64));
    if let Some(total) = acc {
        *total += kb;
    }
}

/// The PSS (with swapped pages) in a whole `smaps` or `smaps_rollup` text.
pub fn pss_from_text(text: &[u8]) -> Option<u64> {
    let mut acc = None;
    text.split(|b| *b == b'\n').for_each(|l| add_pss_line(l, &mut acc));
    acc
}

pub fn pss_from_rollup(text: &str) -> Option<u64> {
    pss_from_text(text.as_bytes())
}

pub fn pss_from_smaps(text: &str) -> Option<u64> {
    pss_from_text(text.as_bytes())
}

/// Read a `smaps`-style file line by line into one reused buffer (the file
/// of a big process is megabytes long: it is never held whole).
#[cfg(unix)]
fn pss_from_file(path: &str) -> Option<u64> {
    use std::io::{BufRead, BufReader};
    let mut file = BufReader::with_capacity(32 * 1024, std::fs::File::open(path).ok()?);
    let mut line = Vec::with_capacity(256);
    let mut acc = None;
    loop {
        line.clear();
        match file.read_until(b'\n', &mut line) {
            Ok(0) => break,
            Ok(_) => add_pss_line(&line, &mut acc),
            Err(_) => return None,
        }
    }
    acc
}

/// Resident pages of `/proc/<pid>/statm` (second field) in kB.
pub fn rss_from_statm(text: &str, page_kb: u64) -> Option<u64> {
    text.split_whitespace().nth(1)?.parse::<u64>().ok().map(|p| p * page_kb)
}

#[allow(dead_code)]
fn parse_kb(rest: &str) -> Option<u64> {
    rest.trim().trim_end_matches("kB").trim().parse().ok()
}

/// utime + stime of `/proc/<pid>/stat` in milliseconds. The command name is
/// in parentheses and may contain spaces: fields count from the last `)`.
pub fn cpu_ms_from_stat(text: &str, ticks_per_sec: u64) -> Option<u64> {
    let after = &text[text.rfind(')')? + 1..];
    let mut f = after.split_whitespace();
    // state is field 3; utime and stime are fields 14 and 15.
    let utime: u64 = f.nth(11)?.parse().ok()?;
    let stime: u64 = f.next()?.parse().ok()?;
    Some((utime + stime) * 1000 / ticks_per_sec.max(1))
}

#[cfg(unix)]
pub fn monotonic_ms() -> u64 {
    // SAFETY: zeroed timespec is a valid out-parameter.
    let mut ts: libc::timespec = unsafe { std::mem::zeroed() };
    // SAFETY: plain libc call.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as u64 * 1000 + ts.tv_nsec as u64 / 1_000_000
}

#[cfg(not(unix))]
pub fn monotonic_ms() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

#[cfg(unix)]
fn ticks_per_sec() -> u64 {
    // SAFETY: plain libc call.
    let t = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if t > 0 { t as u64 } else { 100 }
}

#[cfg(unix)]
fn page_kb() -> u64 {
    // SAFETY: plain libc call.
    let p = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if p > 0 { p as u64 / 1024 } else { 4 }
}

/// Memory of this process: PSS from `smaps_rollup`, else summed from `smaps`,
/// else RSS from `statm`. None when nothing can be read.
#[cfg(unix)]
pub fn read_self_memory() -> Option<(u64, MemKind)> {
    if let Some(kb) = pss_from_file("/proc/self/smaps_rollup").or_else(|| pss_from_file("/proc/self/smaps")) {
        return Some((kb, MemKind::Pss));
    }
    std::fs::read_to_string("/proc/self/statm").ok().and_then(|t| rss_from_statm(&t, page_kb())).map(|kb| (kb, MemKind::Rss))
}

#[cfg(not(unix))]
pub fn read_self_memory() -> Option<(u64, MemKind)> {
    None
}

/// This process's reading. `memory` false reads only the (cheap) CPU time.
pub fn read_self(memory: bool) -> Reading {
    let at_ms = monotonic_ms();
    #[cfg(unix)]
    let cpu_ms = std::fs::read_to_string("/proc/self/stat").ok().and_then(|t| cpu_ms_from_stat(&t, ticks_per_sec())).unwrap_or(0);
    #[cfg(not(unix))]
    let cpu_ms = 0;
    let t = Instant::now();
    let mem_kb = if memory { read_self_memory() } else { None };
    Reading { at_ms, cpu_ms, mem_kb, read_us: if memory { t.elapsed().as_micros().min(u32::MAX as u128) as u32 } else { 0 } }
}

/// CPU percentages from the differences of successive readings of a process
/// (100% is one core). Time comes from the readings' own timestamps.
#[derive(Default)]
pub struct CpuMeter {
    prev: HashMap<u32, (u64, u64)>,
}

impl CpuMeter {
    /// None for the first reading of a process, or when time went backwards.
    pub fn percent(&mut self, pid: u32, at_ms: u64, cpu_ms: u64) -> Option<f32> {
        let old = self.prev.insert(pid, (at_ms, cpu_ms))?;
        let (dt, dc) = (at_ms.checked_sub(old.0)?, cpu_ms.checked_sub(old.1)?);
        (dt > 0).then(|| dc as f32 * 100.0 / dt as f32)
    }

    /// Forget processes that are gone (a reused pid starts afresh).
    pub fn retain(&mut self, live: &[u32]) {
        self.prev.retain(|pid, _| live.contains(pid));
    }
}

/// One process as the sampler saw it.
pub struct ProcInput {
    pub pid: u32,
    pub name: String,
    /// None: it did not answer (in time).
    pub reading: Option<Reading>,
    /// Reading of memory answered earlier and still fresh enough to show.
    pub mem_kb: Option<(u64, MemKind)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub name: String,
    pub mem_kb: Option<(u64, MemKind)>,
    pub cpu_pct: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    /// Largest memory first; rows without data last.
    pub rows: Vec<Row>,
    /// Sum of the memory of the rows that have it.
    pub total_kb: u64,
    /// Rows without memory data (the total does not include them).
    pub missing_mem: usize,
    /// Rows measured in RSS instead of PSS.
    pub rss_rows: usize,
    pub total_cpu_pct: f32,
    pub missing_cpu: usize,
}

pub fn summarize(inputs: &[ProcInput], meter: &mut CpuMeter) -> Snapshot {
    let mut snap = Snapshot::default();
    for p in inputs {
        let cpu = p.reading.as_ref().and_then(|r| meter.percent(p.pid, r.at_ms, r.cpu_ms));
        match cpu {
            Some(c) => snap.total_cpu_pct += c,
            None => snap.missing_cpu += 1,
        }
        match p.mem_kb {
            Some((kb, kind)) => {
                snap.total_kb += kb;
                snap.rss_rows += (kind == MemKind::Rss) as usize;
            }
            None => snap.missing_mem += 1,
        }
        snap.rows.push(Row { name: p.name.clone(), mem_kb: p.mem_kb, cpu_pct: cpu });
    }
    snap.rows.sort_by(|a, b| b.mem_kb.map(|m| m.0).cmp(&a.mem_kb.map(|m| m.0)));
    snap
}

fn mb(kb: u64) -> String {
    format!("{:.0} MB", kb as f64 / 1024.0)
}

/// The text of the box: header lines, then at most `max_rows` process lines
/// and "+N more" for the rest.
pub fn lines(snap: &Snapshot, fps: u32, max_rows: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut ram = format!("RAM {}", mb(snap.total_kb));
    if snap.rss_rows > 0 {
        ram.push_str(" (some RSS)");
    }
    if snap.missing_mem > 0 {
        ram.push_str(&format!(" +{} no data", snap.missing_mem));
    }
    out.push(ram);
    let mut cpu = format!("CPU {:.0}% (100% = 1 core)", snap.total_cpu_pct);
    if snap.missing_cpu > 0 {
        cpu.push_str(&format!(" +{} n/a", snap.missing_cpu));
    }
    out.push(cpu);
    out.push(if fps == 0 { "FPS idle".to_string() } else { format!("FPS {fps}") });
    let shown = snap.rows.len().min(max_rows);
    for r in &snap.rows[..shown] {
        let mem = match r.mem_kb {
            Some((kb, MemKind::Pss)) => mb(kb),
            Some((kb, MemKind::Rss)) => format!("{} RSS", mb(kb)),
            None => "no data".into(),
        };
        let cpu = r.cpu_pct.map(|c| format!("{c:.0}%")).unwrap_or_else(|| "n/a".into());
        out.push(format!("{} {mem} {cpu}", r.name));
    }
    if snap.rows.len() > shown {
        out.push(format!("+{} more", snap.rows.len() - shown));
    }
    out
}

/// Frames really presented in the last second.
#[derive(Default)]
pub struct FrameMeter {
    times: VecDeque<Instant>,
}

impl FrameMeter {
    pub fn record(&mut self, now: Instant) {
        self.times.push_back(now);
        self.prune(now);
    }

    pub fn fps(&mut self, now: Instant) -> u32 {
        self.prune(now);
        self.times.len() as u32
    }

    fn prune(&mut self, now: Instant) {
        while self.times.front().is_some_and(|t| now.duration_since(*t) > Duration::from_secs(1)) {
            self.times.pop_front();
        }
    }
}

/// How long a memory value stays on screen without a newer one.
pub const MEM_STALE_INTERVALS: u32 = 3;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pss_sources() {
        assert_eq!(pss_from_rollup("Rss: 10 kB\nPss:   1234 kB\nPss_Anon: 5 kB\n"), Some(1234));
        // Swapped pages count: Pss 1000 + SwapPss 500.
        assert_eq!(pss_from_rollup("Pss: 1000 kB\nPss_Anon: 5 kB\nSwap: 900 kB\nSwapPss: 500 kB\n"), Some(1500));
        // The long form of a whole mapping list; lines like Pss_Anon never count.
        let maps = "7f00-7f10 r-xp 0 0 0 /x\nSize: 8 kB\nPss: 4 kB\nPss_Anon: 4 kB\nSwapPss: 1 kB\n7f10-7f20 rw-p 0 0 0\nPss:\t6 kB\nSwapPss: 0 kB\n";
        assert_eq!(pss_from_smaps(maps), Some(11));
        assert_eq!(pss_from_smaps("a\nPss: 10 kB\nPss_Anon: 3 kB\nb\nPss: 5 kB\nSwapPss: 7 kB\n"), Some(22));
        assert_eq!(pss_from_smaps("nothing"), None);
        assert_eq!(rss_from_statm("100 25 3 4", 4), Some(100));
    }

    #[test]
    fn cpu_from_stat_handles_spaces_in_name() {
        let line = "42 (my proc) ) S 1 2 3 4 5 6 7 8 9 10 250 150 0 0 20 0 1 0 5 6";
        assert_eq!(cpu_ms_from_stat(line, 100), Some(4000));
        assert_eq!(cpu_ms_from_stat("garbage", 100), None);
    }

    #[test]
    fn cpu_percent_from_known_differences() {
        let mut m = CpuMeter::default();
        assert_eq!(m.percent(1, 1000, 100), None);
        assert_eq!(m.percent(1, 2000, 600), Some(50.0));
        // Two cores busy for a second: 200%.
        assert_eq!(m.percent(2, 0, 0), None);
        assert_eq!(m.percent(2, 1000, 2000), Some(200.0));
        // Time or CPU going backwards (pid reuse): no value, then recovers.
        assert_eq!(m.percent(1, 3000, 100), None);
        assert_eq!(m.percent(1, 4000, 600), Some(50.0));
        m.retain(&[2]);
        assert_eq!(m.percent(1, 5000, 700), None);
    }

    fn input(pid: u32, name: &str, mem: Option<(u64, MemKind)>, answered: Option<(u64, u64)>) -> ProcInput {
        ProcInput { pid, name: name.into(), mem_kb: mem, reading: answered.map(|(at_ms, cpu_ms)| Reading { at_ms, cpu_ms, mem_kb: mem, read_us: 0 }) }
    }

    #[test]
    fn totals_are_the_sum_and_silent_processes_show_no_data() {
        let mut m = CpuMeter::default();
        let first = [input(1, "Main", Some((1000, MemKind::Pss)), Some((0, 0))), input(2, "A", Some((3000, MemKind::Pss)), Some((0, 0))), input(3, "B", None, None)];
        summarize(&first, &mut m);
        let second = [input(1, "Main", Some((1000, MemKind::Pss)), Some((1000, 100))), input(2, "A", Some((3000, MemKind::Pss)), Some((1000, 300))), input(3, "B", None, None)];
        let s = summarize(&second, &mut m);
        assert_eq!(s.total_kb, 4000);
        assert_eq!(s.rows.iter().filter_map(|r| r.mem_kb).map(|m| m.0).sum::<u64>(), s.total_kb);
        assert_eq!(s.missing_mem, 1);
        assert_eq!(s.missing_cpu, 1);
        assert!((s.total_cpu_pct - 40.0).abs() < 0.01);
        assert_eq!(s.rows[0].name, "A");
        assert_eq!(s.rows.last().unwrap().mem_kb, None);
        let text = lines(&s, 0, 8);
        assert!(text[0].contains("+1 no data"));
        assert!(text[1].contains("100% = 1 core"));
        assert_eq!(text[2], "FPS idle");
        assert!(text.last().unwrap().contains("no data"));
    }

    #[test]
    fn rows_are_limited_and_counted() {
        let inputs: Vec<_> = (0..6).map(|i| input(i, "R", Some((1024 * (i as u64 + 1), MemKind::Pss)), None)).collect();
        let s = summarize(&inputs, &mut CpuMeter::default());
        let text = lines(&s, 30, 4);
        assert_eq!(text.len(), 3 + 4 + 1);
        assert_eq!(text.last().unwrap(), "+2 more");
        assert!(text[0].contains("21")); // the total covers all six: 21 MB
        assert_eq!(text[2], "FPS 30");
    }

    #[test]
    fn rss_is_labelled() {
        let s = summarize(&[input(1, "R", Some((2048, MemKind::Rss)), None)], &mut CpuMeter::default());
        let text = lines(&s, 0, 4);
        assert!(text[0].contains("some RSS"));
        assert!(text[3].contains("RSS"));
    }

    #[test]
    fn fps_counts_only_the_last_second() {
        let mut f = FrameMeter::default();
        let t0 = Instant::now();
        for i in 0..10 {
            f.record(t0 + Duration::from_millis(i * 50));
        }
        assert_eq!(f.fps(t0 + Duration::from_millis(500)), 10);
        assert_eq!(f.fps(t0 + Duration::from_millis(1200)), 6);
        assert_eq!(f.fps(t0 + Duration::from_secs(5)), 0);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn reads_this_process() {
        let r = read_self(true);
        assert!(r.mem_kb.is_some_and(|m| m.0 > 0));
        assert!(r.at_ms > 0);
        assert_eq!(read_self(false).mem_kb, None);
    }
}
