//! Paint evaluation: solid colors and gradients sampled per pixel.

use crate::canvas::{Color, ColorStop, Matrix, Paint, Point};

const LUT_SIZE: usize = 1024;

/// A gradient's color table over its offset domain.
pub struct Lut {
    colors: Vec<Color>,
    lo: f64,
    /// 1 / (hi - lo); 0 for a degenerate domain.
    inv_span: f64,
}

impl Lut {
    fn new(stops: &[ColorStop], repeat: bool) -> Lut {
        let (lo, hi) = crate::canvas::gradient_domain(stops, repeat);
        let span = hi - lo;
        let inv_span = if span > 1e-9 && span.is_finite() { 1.0 / span } else { 0.0 };
        Lut { colors: build_lut_range(stops, lo, hi), lo: lo as f64, inv_span: inv_span as f64 }
    }

    #[inline]
    fn lookup(&self, t: f64, repeat: bool) -> Color {
        let u = if t.is_nan() { 0.0 } else { (t - self.lo) * self.inv_span };
        let u = if repeat { u.rem_euclid(1.0) } else { u.clamp(0.0, 1.0) };
        let i = ((u * (LUT_SIZE - 1) as f64) + 0.5) as usize;
        self.colors[i.min(LUT_SIZE - 1)]
    }
}

/// The inverse of `m` in double precision. A gradient's parameter is a
/// function of the absolute device pixel: evaluating it in f64 from the
/// pixel's own coordinates keeps it the same whichever clip, row start or
/// tile origin the canvas has.
fn invert64(m: &Matrix) -> [f64; 6] {
    let m = (*m).map(|v| v as f64);
    let det = m[0] * m[3] - m[1] * m[2];
    if det.abs() < 1e-12 {
        return [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    }
    let id = 1.0 / det;
    let a = m[3] * id;
    let b = -m[1] * id;
    let c = -m[2] * id;
    let d = m[0] * id;
    let e = -(a * m[4] + c * m[5]);
    let f = -(b * m[4] + d * m[5]);
    [a, b, c, d, e, f]
}

#[inline]
fn apply64(m: &[f64; 6], x: f64, y: f64) -> (f64, f64) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

/// A paint prepared for a specific drawing call: evaluates the color at a
/// device pixel.
pub enum Shader {
    Solid(Color),
    Linear {
        /// `t = coef.0 * X + coef.1 * Y + coef.2` at the device point (X, Y).
        coef: (f64, f64, f64),
        lut: Lut,
        repeat: bool,
    },
    Radial {
        inv: [f64; 6],
        center: (f64, f64),
        rx: f64,
        ry: f64,
        lut: Lut,
        repeat: bool,
    },
    Conic {
        inv: [f64; 6],
        center: (f64, f64),
        angle: f64,
        lut: Lut,
        repeat: bool,
    },
    /// A paint repeated over tiles (user space); pixels in the gaps
    /// between spaced tiles are transparent.
    Tiled {
        inv: [f64; 6],
        inner: Box<Shader>,
        origin: (f64, f64),
        size: (f64, f64),
        step: (f64, f64),
        repeat_x: bool,
        repeat_y: bool,
    },
    /// A shader built on the whole surface, asked at the pixels of a canvas
    /// that lies `shift` pixels into it (a tile): it evaluates at the
    /// surface's own pixel, so every canvas gets the same colour there.
    Shifted(Box<Shader>, i32, i32),
}

impl Shader {
    /// `paint` under the surface transform `m` for a canvas at `origin` on
    /// that surface.
    pub fn on_surface(paint: &Paint, m: &Matrix, origin: (i32, i32)) -> Shader {
        let inner = Shader::new(paint, m);
        if origin == (0, 0) || inner.is_solid().is_some() {
            inner
        } else {
            Shader::Shifted(Box::new(inner), origin.0, origin.1)
        }
    }

    /// Prepare `paint` for drawing under the transform `m` (user → device).
    pub fn new(paint: &Paint, m: &Matrix) -> Shader {
        match paint {
            Paint::Solid(c) => Shader::Solid(*c),
            Paint::Linear { start, end, stops, repeat } => {
                let dx = end.x as f64 - start.x as f64;
                let dy = end.y as f64 - start.y as f64;
                let len2 = dx * dx + dy * dy;
                let (dirx, diry) = if len2 > 1e-9 { (dx / len2, dy / len2) } else { (0.0, 0.0) };
                let inv = invert64(m);
                let (sx, sy) = (start.x as f64, start.y as f64);
                let coef = (
                    inv[0] * dirx + inv[1] * diry,
                    inv[2] * dirx + inv[3] * diry,
                    (inv[4] - sx) * dirx + (inv[5] - sy) * diry,
                );
                Shader::Linear { coef, lut: Lut::new(stops, *repeat), repeat: *repeat }
            }
            Paint::Radial { center, rx, ry, stops, repeat } => Shader::Radial {
                inv: invert64(m),
                center: (center.x as f64, center.y as f64),
                rx: rx.max(1e-6) as f64,
                ry: ry.max(1e-6) as f64,
                lut: Lut::new(stops, *repeat),
                repeat: *repeat,
            },
            Paint::Conic { center, angle, stops, repeat } => Shader::Conic {
                inv: invert64(m),
                center: (center.x as f64, center.y as f64),
                angle: *angle as f64,
                lut: Lut::new(stops, *repeat),
                repeat: *repeat,
            },
            Paint::Tiled { paint, origin, size, step, repeat_x, repeat_y } => Shader::Tiled {
                inv: invert64(m),
                inner: Box::new(Shader::new(paint, &crate::canvas::IDENTITY)),
                origin: (origin.x as f64, origin.y as f64),
                size: (size.0 as f64, size.1 as f64),
                step: (step.0.max(1e-3) as f64, step.1.max(1e-3) as f64),
                repeat_x: *repeat_x,
                repeat_y: *repeat_y,
            },
        }
    }

    pub fn is_solid(&self) -> Option<Color> {
        match self {
            Shader::Solid(c) => Some(*c),
            Shader::Shifted(inner, ..) => inner.is_solid(),
            _ => None,
        }
    }

    /// Color at device pixel centre (x + 0.5, y + 0.5), a function of that
    /// pixel alone.
    #[inline]
    pub fn color_at(&self, x: i32, y: i32) -> Color {
        let (dx, dy) = (x as f64 + 0.5, y as f64 + 0.5);
        match self {
            Shader::Solid(c) => *c,
            Shader::Shifted(inner, sx, sy) => inner.color_at(x + sx, y + sy),
            Shader::Linear { coef, lut, repeat } => lut.lookup(coef.0 * dx + coef.1 * dy + coef.2, *repeat),
            Shader::Radial { inv, .. } | Shader::Conic { inv, .. } | Shader::Tiled { inv, .. } => {
                let (ux, uy) = apply64(inv, dx, dy);
                self.color_at_user(ux, uy)
            }
        }
    }

    /// Color at a point in the space the paint was built in (no device pixel
    /// centring), for asking what a paint puts at a point.
    pub fn color_at_point(&self, p: Point) -> Color {
        let (x, y) = (p.x as f64, p.y as f64);
        match self {
            Shader::Solid(c) => *c,
            Shader::Shifted(inner, sx, sy) => inner.color_at_point(Point::new(p.x + *sx as f32, p.y + *sy as f32)),
            Shader::Linear { coef, lut, repeat } => lut.lookup(coef.0 * x + coef.1 * y + coef.2, *repeat),
            Shader::Radial { inv, .. } | Shader::Conic { inv, .. } | Shader::Tiled { inv, .. } => {
                let (ux, uy) = apply64(inv, x, y);
                self.color_at_user(ux, uy)
            }
        }
    }

    /// Color at a point in user space (a linear gradient built under the
    /// identity, as the inner paint of a tiled one).
    fn color_at_user(&self, px: f64, py: f64) -> Color {
        match self {
            Shader::Solid(c) => *c,
            Shader::Shifted(inner, ..) => inner.color_at_user(px, py),
            Shader::Linear { coef, lut, repeat } => lut.lookup(coef.0 * px + coef.1 * py + coef.2, *repeat),
            Shader::Radial { center, rx, ry, lut, repeat, .. } => {
                let dx = (px - center.0) / rx;
                let dy = (py - center.1) / ry;
                lut.lookup((dx * dx + dy * dy).sqrt(), *repeat)
            }
            Shader::Conic { center, angle, lut, repeat, .. } => {
                let dx = px - center.0;
                let dy = py - center.1;
                // 0 = up, clockwise (y grows downwards).
                let a = dx.atan2(-dy) - angle;
                let t = (a / std::f64::consts::TAU).rem_euclid(1.0);
                lut.lookup(t, *repeat)
            }
            Shader::Tiled { inner, origin, size, step, repeat_x, repeat_y, .. } => {
                let mut x = px - origin.0;
                let mut y = py - origin.1;
                if *repeat_x {
                    x = x.rem_euclid(step.0);
                }
                if *repeat_y {
                    y = y.rem_euclid(step.1);
                }
                if x < 0.0 || y < 0.0 || x >= size.0 || y >= size.1 {
                    return Color::TRANSPARENT;
                }
                inner.color_at_user(origin.0 + x, origin.1 + y)
            }
        }
    }
}

/// Build a lookup table of colors over t ∈ [0, 1], interpolating stops in
/// premultiplied sRGB (so transparent stops do not darken).
pub fn build_lut(stops: &[ColorStop]) -> Vec<Color> {
    let clamped: Vec<ColorStop> = stops.iter().map(|s| ColorStop { offset: s.offset.clamp(0.0, 1.0), color: s.color }).collect();
    build_lut_range(&clamped, 0.0, 1.0)
}

/// Lookup table over offsets `lo..=hi`.
fn build_lut_range(stops: &[ColorStop], lo: f32, hi: f32) -> Vec<Color> {
    let mut stops: Vec<ColorStop> = stops.to_vec();
    if stops.is_empty() {
        return vec![Color::TRANSPARENT; LUT_SIZE];
    }
    // Enforce monotonic offsets (CSS: a stop earlier than the previous is
    // clamped to it).
    let mut maxo = f32::MIN;
    for s in &mut stops {
        if !s.offset.is_finite() {
            s.offset = if s.offset > 0.0 { hi } else { lo };
        }
        if s.offset < maxo {
            s.offset = maxo;
        }
        maxo = maxo.max(s.offset);
    }
    let mut lut = Vec::with_capacity(LUT_SIZE);
    // Offsets increase with i: walk the stop segments once.
    let mut seg = 0usize;
    for i in 0..LUT_SIZE {
        let t = lo + (hi - lo) * i as f32 / (LUT_SIZE - 1) as f32;
        while seg + 1 < stops.len() && stops[seg + 1].offset < t {
            seg += 1;
        }
        lut.push(sample_stops(&stops[seg.saturating_sub(1)..], t));
    }
    lut
}

fn sample_stops(stops: &[ColorStop], t: f32) -> Color {
    if t <= stops[0].offset {
        return stops[0].color;
    }
    let last = stops[stops.len() - 1];
    if t >= last.offset {
        return last.color;
    }
    for w in stops.windows(2) {
        let (a, b) = (w[0], w[1]);
        if t >= a.offset && t <= b.offset {
            let span = b.offset - a.offset;
            let f = if span <= 1e-6 { 1.0 } else { (t - a.offset) / span };
            return lerp_premul(a.color, b.color, f);
        }
    }
    last.color
}

/// Interpolate two colors in premultiplied space.
pub fn lerp_premul(a: Color, b: Color, f: f32) -> Color {
    let fa = a.a as f32 / 255.0;
    let fb = b.a as f32 / 255.0;
    let alpha = fa + (fb - fa) * f;
    if alpha <= 0.0 {
        return Color::TRANSPARENT;
    }
    let ch = |ca: u8, cb: u8| -> u8 {
        let pa = ca as f32 * fa;
        let pb = cb as f32 * fb;
        let p = pa + (pb - pa) * f;
        (p / alpha).round().clamp(0.0, 255.0) as u8
    };
    Color { r: ch(a.r, b.r), g: ch(a.g, b.g), b: ch(a.b, b.b), a: (alpha * 255.0).round() as u8 }
}
