//! Motion of the interface: values that ease towards a target (hover fades,
//! gliding tabs, opening menus), the blur of a fast scroll, cross-fades
//! between pages, and the clock that steps all of it once per picture of the
//! display. At rest nothing here runs.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// What a moving value belongs to; the number tells apart several of a kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    Button(usize),
    Bookmark(usize),
    Caption(usize),
    Plus,
    TabHover(u64),
    TabActive(u64),
    TabX(u64),
    TabW(u64),
    TabClose(u64),
    Menu,
    ContextMenu,
    Dropdown,
    Suggestions,
    Tooltip,
}

#[derive(Default)]
pub struct Motion {
    values: HashMap<Key, f32>,
    /// Off (no window, tests): every value is at its target at once.
    pub enabled: bool,
    dt: f32,
    last: Option<Instant>,
    /// Something has not arrived yet: another picture is needed.
    pub moving: bool,
    /// Tab, position (CSS px) and time of the last scroll seen.
    page: Option<(u64, f32, Instant)>,
    /// Smoothed vertical scroll speed, CSS px/s.
    pub speed: f32,
    /// No blur until then: the machine is too busy for it.
    sharp_until: Option<Instant>,
}

/// Longest a page may take to paint with the blur; a picture lasts 7 ms at
/// 144 Hz and is shown on time only if the rest fits too.
const BLUR_BUDGET: Duration = Duration::from_micros(4500);

impl Motion {
    /// A new picture is being painted.
    pub fn begin(&mut self, now: Instant) {
        // After a rest the first step is one picture long.
        let dt = self.last.filter(|_| self.moving || self.speed != 0.0).map(|t| now.saturating_duration_since(t).as_secs_f32());
        self.dt = dt.unwrap_or(1.0 / 144.0).clamp(0.001, 0.05);
        self.last = Some(now);
        self.moving = false;
        if self.values.len() > 512 {
            self.values.clear();
        }
    }

    /// Ease `key` towards `target`, starting from `from` when it is new.
    pub fn ease(&mut self, key: Key, from: f32, target: f32, rate: f32) -> f32 {
        if !self.enabled {
            return target;
        }
        let v = self.values.get(&key).copied().unwrap_or(from);
        let next = target + (v - target) * (-rate * self.dt).exp();
        let near = if target.abs() > 1.0 || from.abs() > 1.0 { 0.3 } else { 0.004 };
        if (next - target).abs() < near {
            // What rests at nothing costs nothing.
            if target == 0.0 {
                self.values.remove(&key);
            } else {
                self.values.insert(key, target);
            }
            return target;
        }
        self.values.insert(key, next);
        self.moving = true;
        next
    }

    /// 0..1: how much `on` shows.
    pub fn fade(&mut self, key: Key, on: bool) -> f32 {
        self.ease(key, 0.0, if on { 1.0 } else { 0.0 }, 24.0)
    }

    pub fn known(&self, key: Key) -> bool {
        self.values.contains_key(&key)
    }

    pub fn set(&mut self, key: Key, v: f32) {
        self.values.insert(key, v);
    }

    pub fn forget(&mut self, key: Key) {
        self.values.remove(&key);
    }

    /// Follow the page's scroll; `page` is the height of the view.
    pub fn scrolled(&mut self, tab: u64, y: f32, page: f32) {
        let now = self.last.unwrap_or_else(Instant::now);
        let Some((_, old, at)) = self.page.filter(|p| p.0 == tab && self.enabled) else {
            self.page = Some((tab, y, now));
            self.speed = 0.0;
            return;
        };
        let (by, since) = (y - old, now.saturating_duration_since(at));
        if by == 0.0 {
            // A picture painted between two steps for another reason.
            if since > Duration::from_millis(30) {
                self.speed = 0.0;
            }
            return;
        }
        self.page = Some((tab, y, now));
        if by.abs() > page {
            self.speed = 0.0;
            return;
        }
        let dt = if self.speed == 0.0 { 1.0 / 144.0 } else { since.as_secs_f32().clamp(0.001, 0.05) };
        self.speed += (by / dt - self.speed) * (1.0 - (-dt * 34.0).exp());
    }

    /// A blurred page took `cost` to paint: being on time matters more.
    pub fn blurred(&mut self, cost: Duration) {
        if cost > BLUR_BUDGET {
            self.sharp_until = self.last.map(|t| t + Duration::from_secs(5));
        }
    }

    /// Radius (device px) of the vertical blur at the present speed.
    pub fn blur_radius(&self, scale: f32) -> usize {
        if self.sharp_until.zip(self.last).is_some_and(|(until, now)| now < until) {
            return 0;
        }
        // A page stays sharp while its text can still be followed; past that
        // the blur only softens the steps between pictures.
        let deviation = ((self.speed.abs() - 700.0) * 0.0007).clamp(0.0, 2.0) * scale;
        // A box of this radius has that deviation.
        (deviation * 1.7320508).round() as usize
    }
}

/// Threads used for one large area of pixels.
const BANDS: usize = 6;

/// Blur the block `x0..x1`, `y0..y1` of a picture along y, in place: each
/// pixel becomes the mean of the `2 * radius + 1` around it. The cost does
/// not depend on the radius.
pub fn blur_rows(data: &mut [u32], stride: usize, (x0, x1): (usize, usize), (y0, y1): (usize, usize), radius: usize) {
    let y1 = y1.min(data.len() / stride.max(1));
    if radius == 0 || x0 >= x1 || x1 > stride || y0 >= y1 {
        return;
    }
    let radius = radius.min(100);
    let row = |data: &[u32], y: isize| -> Vec<u32> {
        let y = y.clamp(y0 as isize, y1 as isize - 1) as usize;
        data[y * stride + x0..y * stride + x1].to_vec()
    };
    let h = y1 - y0;
    let band = h.div_ceil(if h * (x1 - x0) < 200_000 { 1 } else { BANDS }).max(radius + 1);
    // What each band needs from its neighbours, before anything changes.
    let halos: Vec<(Vec<Vec<u32>>, Vec<Vec<u32>>)> = (0..h.div_ceil(band))
        .map(|i| {
            let (top, end) = ((y0 + i * band) as isize, (y0 + ((i + 1) * band).min(h)) as isize);
            let r = radius as isize;
            ((top - r..top).map(|y| row(data, y)).collect(), (end..end + r + 1).map(|y| row(data, y)).collect())
        })
        .collect();
    std::thread::scope(|scope| {
        for (part, (above, below)) in data[y0 * stride..y1 * stride].chunks_mut(band * stride).zip(halos) {
            scope.spawn(move || blur_band(part, stride, (x0, x1), radius, above, below));
        }
    });
}

fn bytes(row: &[u32]) -> &[u8] {
    // SAFETY: any u32 is four valid bytes and u8 has no alignment.
    unsafe { std::slice::from_raw_parts(row.as_ptr().cast(), row.len() * 4) }
}

fn blur_band(part: &mut [u32], stride: usize, (x0, x1): (usize, usize), radius: usize, above: Vec<Vec<u32>>, below: Vec<Vec<u32>>) {
    let (w, h) = (x1 - x0, part.len() / stride);
    // The originals of the rows already written.
    let mut ring = vec![vec![0u32; w]; radius + 1];
    let mut sum = vec![0u16; w * 4];
    let add = |sum: &mut [u16], row: &[u32]| sum.iter_mut().zip(bytes(row)).for_each(|(s, b)| *s += *b as u16);
    for row in &above {
        add(&mut sum, row);
    }
    let scale = (65536 / (2 * radius + 1) + 1) as u16;
    let ahead = |part: &[u32], y: usize, f: &mut dyn FnMut(&[u32])| match y < h {
        true => f(&part[y * stride + x0..y * stride + x1]),
        false => f(&below[(y - h).min(below.len() - 1)]),
    };
    for y in 0..=radius {
        ahead(part, y, &mut |row| add(&mut sum, row));
    }
    for y in 0..h {
        let out = &mut part[y * stride + x0..y * stride + x1];
        ring[y % (radius + 1)].copy_from_slice(out);
        // SAFETY: as in `bytes`, and the row is borrowed mutably.
        let out: &mut [u8] = unsafe { std::slice::from_raw_parts_mut(out.as_mut_ptr().cast(), w * 4) };
        for (o, s) in out.iter_mut().zip(&sum) {
            // (The high half of a 16 x 16 bit product: one vector instruction.)
            *o = ((*s as u32 * scale as u32) >> 16) as u16 as u8;
        }
        let old: &[u32] = if y >= radius { &ring[(y - radius) % (radius + 1)] } else { &above[y] };
        ahead(part, y + radius + 1, &mut |new| {
            for ((s, n), o) in sum.iter_mut().zip(bytes(new)).zip(bytes(old)) {
                *s = s.wrapping_add(*n as u16).wrapping_sub(*o as u16);
            }
        });
    }
}

/// A block of a canvas kept to blend with what is painted over it.
pub struct Shot {
    x: usize,
    y: usize,
    w: usize,
    data: Vec<u32>,
}

impl Shot {
    /// Copy the block; it is cut to the canvas.
    pub fn take(data: &[u32], stride: usize, (x, y, w, h): (f32, f32, f32, f32)) -> Shot {
        let rows = data.len() / stride.max(1);
        let (x0, y0) = ((x.floor().max(0.0) as usize).min(stride), (y.floor().max(0.0) as usize).min(rows));
        let (x1, y1) = (((x + w).ceil().max(0.0) as usize).clamp(x0, stride), ((y + h).ceil().max(0.0) as usize).clamp(y0, rows));
        let mut out = Vec::with_capacity((x1 - x0) * (y1 - y0));
        for y in y0..y1 {
            out.extend_from_slice(&data[y * stride + x0..y * stride + x1]);
        }
        Shot { x: x0, y: y0, w: x1 - x0, data: out }
    }

    /// Show this block with `alpha` (0..1) over the canvas.
    pub fn blend(&self, data: &mut [u32], stride: usize, alpha: f32) {
        if self.data.is_empty() || (self.y + self.data.len() / self.w) * stride > data.len() || self.x + self.w > stride {
            return;
        }
        let k = (alpha.clamp(0.0, 1.0) * 256.0) as u32;
        let rows = self.data.len() / self.w;
        let band = if self.data.len() < 200_000 { rows } else { rows.div_ceil(BANDS) }.max(1);
        std::thread::scope(|scope| {
            for (part, old) in data[self.y * stride..(self.y + rows) * stride].chunks_mut(band * stride).zip(self.data.chunks(band * self.w)) {
                let mut work = move || {
                    for (row, old) in part.chunks_mut(stride).zip(old.chunks(self.w)) {
                        for (d, o) in row[self.x..self.x + self.w].iter_mut().zip(old) {
                            *d = mix(*d, *o, k);
                        }
                    }
                };
                if band == rows {
                    work()
                } else {
                    scope.spawn(work);
                }
            }
        });
    }

    /// The same block of the canvas as it is now.
    pub fn again(&self, data: &[u32], stride: usize) -> Shot {
        let rows = self.data.len().checked_div(self.w).unwrap_or(0);
        Shot::take(data, stride, (self.x as f32, self.y as f32, self.w as f32, rows as f32))
    }

    /// Shift the block's pixels `by` rows up, repeating the last rows.
    pub fn shift_up(&mut self, by: usize) {
        let n = (by * self.w).min(self.data.len());
        self.data.copy_within(n.., 0);
    }

    /// Write the block back.
    pub fn put(&self, data: &mut [u32], stride: usize) {
        self.blend(data, stride, 1.0);
    }
}

/// `a` with `k`/256 of `b`.
fn mix(a: u32, b: u32, k: u32) -> u32 {
    let lerp = |a: u32, b: u32| ((a * (256 - k) + b * k) >> 8) & 0xff_00ff;
    lerp(a & 0xff_00ff, b & 0xff_00ff) | (lerp((a >> 8) & 0xff_00ff, (b >> 8) & 0xff_00ff) << 8)
}

/// The page that was shown before, fading out over the new one.
pub struct Crossfade {
    pub shot: Shot,
    pub start: Instant,
}

impl Crossfade {
    const LENGTH: Duration = Duration::from_millis(140);

    /// How much of the old page is left, or None when it is gone.
    pub fn left(&self, now: Instant) -> Option<f32> {
        let t = now.saturating_duration_since(self.start).as_secs_f32() / Self::LENGTH.as_secs_f32();
        (t < 1.0).then(|| (1.0 - t).powi(2))
    }
}

/// Browser-style scrolling by the middle button: the page moves away from
/// the point where the button was pressed, faster further away.
#[derive(Debug, Clone, Copy)]
pub struct AutoScroll {
    pub x: f32,
    pub y: f32,
    pub since: Instant,
    pub last: Instant,
    /// Scroll the box under the point, not the page.
    pub inner: bool,
}

impl AutoScroll {
    /// Speed (CSS px/s) for a pointer `d` logical px away.
    pub fn speed(d: f32) -> f32 {
        let far = d.abs() - 10.0;
        if far <= 0.0 {
            0.0
        } else {
            (far * 5.5 + far * far * 0.045).min(30_000.0) * d.signum()
        }
    }
}

/// The display a window is on, to wait for the start of its pictures.
/// (`DwmFlush` follows the fastest display, not this one.)
#[cfg(windows)]
#[derive(Default)]
struct Display {
    monitor: isize,
    adapter: u32,
    source: u32,
}

#[cfg(windows)]
impl Display {
    fn close(&mut self) {
        if self.adapter != 0 {
            use windows_sys::Wdk::Graphics::Direct3D::{D3DKMTCloseAdapter, D3DKMT_CLOSEADAPTER};
            // SAFETY: the handle was opened by `find` and is closed once.
            unsafe { D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: self.adapter }) };
            self.adapter = 0;
        }
    }

    fn find(&mut self, window: isize) {
        use windows_sys::Wdk::Graphics::Direct3D::{D3DKMTOpenAdapterFromHdc, D3DKMT_OPENADAPTERFROMHDC};
        use windows_sys::Win32::Graphics::Gdi::{CreateDCW, DeleteDC, GetMonitorInfoW, MonitorFromWindow, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST};
        // SAFETY: plain queries; every structure lives through its call and
        // the device context is deleted here.
        unsafe {
            let monitor = MonitorFromWindow(window as _, MONITOR_DEFAULTTONEAREST);
            if monitor as isize == self.monitor {
                return;
            }
            self.close();
            self.monitor = monitor as isize;
            let mut info: MONITORINFOEXW = std::mem::zeroed();
            info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(monitor, (&mut info as *mut MONITORINFOEXW).cast()) == 0 {
                return;
            }
            let dc = CreateDCW(std::ptr::null(), info.szDevice.as_ptr(), std::ptr::null(), std::ptr::null());
            if dc.is_null() {
                return;
            }
            let mut open = D3DKMT_OPENADAPTERFROMHDC { hDc: dc, ..Default::default() };
            if D3DKMTOpenAdapterFromHdc(&mut open) >= 0 {
                (self.adapter, self.source) = (open.hAdapter, open.VidPnSourceId);
            }
            DeleteDC(dc);
        }
    }

    /// Wait for the next picture; false when there is nothing to wait for.
    fn wait(&mut self, window: isize) -> bool {
        use windows_sys::Wdk::Graphics::Direct3D::{D3DKMTWaitForVerticalBlankEvent, D3DKMT_WAITFORVERTICALBLANKEVENT};
        self.find(window);
        if self.adapter != 0 {
            let on = D3DKMT_WAITFORVERTICALBLANKEVENT { hAdapter: self.adapter, hDevice: 0, VidPnSourceId: self.source };
            // SAFETY: waits, with a handle that is open.
            if unsafe { D3DKMTWaitForVerticalBlankEvent(&on) } >= 0 {
                return true;
            }
            // The display went away or changed: look again next time.
            self.close();
            self.monitor = 0;
        }
        // SAFETY: waits for the compositor, takes nothing.
        unsafe { windows_sys::Win32::Graphics::Dwm::DwmFlush() >= 0 }
    }
}

#[cfg(windows)]
impl Drop for Display {
    fn drop(&mut self) {
        self.close();
    }
}

/// Calls back once per picture of the display while it is on.
pub struct Clock {
    #[cfg(windows)]
    shared: std::sync::Arc<(std::sync::Mutex<(bool, bool)>, std::sync::Condvar)>,
    /// A step was announced and not handled yet.
    pub pending: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub on: bool,
}

impl Clock {
    #[cfg(windows)]
    pub fn new(window: isize, step: impl Fn() -> bool + Send + 'static) -> Clock {
        use std::sync::atomic::Ordering::AcqRel;
        let shared = std::sync::Arc::new((std::sync::Mutex::new((false, false)), std::sync::Condvar::new()));
        let pending = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (s, p) = (shared.clone(), pending.clone());
        let mut display = Display::default();
        let run = move || loop {
            {
                let mut state = s.0.lock().unwrap();
                while !state.0 && !state.1 {
                    state = s.1.wait(state).unwrap();
                }
                if state.1 {
                    return;
                }
            }
            let t = Instant::now();
            let ok = display.wait(window);
            // Nothing to wait for (locked screen, remote session).
            if !ok || t.elapsed() < Duration::from_micros(300) {
                std::thread::sleep(Duration::from_millis(6));
            }
            if !p.swap(true, AcqRel) && !step() {
                return;
            }
        };
        let _ = std::thread::Builder::new().name("ui-clock".into()).stack_size(128 << 10).spawn(run);
        Clock { shared, pending, on: false }
    }

    pub fn run(&mut self, on: bool) {
        if self.on != on {
            self.on = on;
            #[cfg(windows)]
            {
                self.shared.0.lock().unwrap().0 = on;
                self.shared.1.notify_all();
            }
        }
    }
}

#[cfg(windows)]
impl Drop for Clock {
    fn drop(&mut self) {
        self.shared.0.lock().unwrap().1 = true;
        self.shared.1.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The blur written the slow way.
    fn slow(data: &[u32], stride: usize, (x0, x1): (usize, usize), (y0, y1): (usize, usize), r: isize) -> Vec<u32> {
        let mut out = data.to_vec();
        for y in y0..y1 {
            for x in x0..x1 {
                let mut px = 0;
                for shift in [0, 8, 16, 24] {
                    let sum: u32 = (-r..=r).map(|d| (data[(y as isize + d).clamp(y0 as isize, y1 as isize - 1) as usize * stride + x] >> shift) & 255).sum();
                    px |= ((sum * (65536 / (2 * r as u32 + 1) + 1)) >> 16) << shift;
                }
                out[y * stride + x] = px;
            }
        }
        out
    }

    #[test]
    fn the_blur_is_a_box_mean_in_every_band() {
        let mut seed = 7u32;
        for (w, h, r) in [(9usize, 40usize, 3usize), (3, 5, 9), (700, 400, 11), (640, 331, 1)] {
            let mut next = || {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                seed
            };
            let data: Vec<u32> = (0..w * h).map(|_| next()).collect();
            let (xs, ys) = ((1, w), (2, h - 1));
            let mut fast = data.clone();
            blur_rows(&mut fast, w, xs, ys, r);
            assert!(fast == slow(&data, w, xs, ys, r as isize), "{w}x{h} radius {r}");
        }
        let mut flat = vec![0xfff6_f7f9u32; 50 * 50];
        blur_rows(&mut flat, 50, (0, 50), (0, 50), 7);
        assert!(flat.iter().all(|p| *p == 0xfff6_f7f9), "an even colour stays");
    }

    #[test]
    fn values_arrive_and_then_rest() {
        let t = Instant::now();
        let mut m = Motion { enabled: true, ..Default::default() };
        let mut v = 0.0;
        for i in 0..80 {
            m.begin(t + Duration::from_millis(7 * i));
            let n = m.fade(Key::Plus, true);
            assert!(n >= v);
            v = n;
        }
        assert!(v == 1.0 && !m.moving);
        for i in 80..160 {
            m.begin(t + Duration::from_millis(7 * i));
            m.fade(Key::Plus, false);
        }
        assert!(!m.moving && !m.known(Key::Plus));
        assert_eq!(Motion::default().fade(Key::Plus, true), 1.0);
    }

    #[test]
    fn only_a_fast_page_is_blurred() {
        let t = Instant::now();
        let run = |step: f32| {
            let mut m = Motion { enabled: true, ..Default::default() };
            for i in 0..40u32 {
                m.begin(t + Duration::from_millis(7 * i as u64));
                m.moving = true;
                m.scrolled(1, step * i as f32, 1000.0);
            }
            m
        };
        assert_eq!(run(1.0).blur_radius(1.5), 0);
        // (570 px/s: a page read while it moves.)
        assert_eq!(run(4.0).blur_radius(1.5), 0);
        let mut m = run(30.0);
        assert_eq!(m.blur_radius(1.5), 5);
        m.blurred(Duration::from_millis(1));
        assert_eq!(m.blur_radius(1.5), 5);
        let mut busy = run(30.0);
        busy.blurred(Duration::from_millis(20));
        assert_eq!(busy.blur_radius(1.5), 0);
        // Another tab, or a jump, is not a motion.
        m.scrolled(2, 500.0, 1000.0);
        assert_eq!(m.blur_radius(1.5), 0);
    }

    #[test]
    fn shots_blend_and_shift() {
        let mut data = vec![0u32; 20];
        let shot = Shot::take(&[0x00ff_ffffu32; 20], 5, (1.0, 1.0, 3.0, 2.0));
        shot.blend(&mut data, 5, 0.5);
        assert_eq!((data[0], data[6], data[5]), (0, 0x7f_7f7f, 0));
        let mut s = Shot::take(&(0..20).collect::<Vec<u32>>(), 5, (0.0, 0.0, 5.0, 4.0));
        s.shift_up(1);
        assert_eq!((s.data[0], s.data[15]), (5, 15));
        // Cut to the canvas.
        assert_eq!(Shot::take(&data, 5, (-3.0, 3.0, 50.0, 50.0)).data.len(), 5);
    }

    #[test]
    fn autoscroll_has_a_dead_zone() {
        assert_eq!(AutoScroll::speed(9.0), 0.0);
        assert!(AutoScroll::speed(-60.0) < 0.0 && AutoScroll::speed(200.0) > 2.0 * AutoScroll::speed(100.0));
    }
}
