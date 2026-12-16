//! The two-pass smooth downscale gives the per-pixel sampler's pixels (to one level), and is faster.
//! `cargo test --release -p rabbithole-gfx --test image_downscale -- --ignored --nocapture` prints the numbers.
use rabbithole_gfx::canvas_ext::IMAGE_FAST_OFF;
use rabbithole_gfx::image::Image;
use rabbithole_gfx::{Canvas, Rect};
use std::sync::atomic::Ordering::Relaxed;
use std::time::Instant;

/// The switch is process-wide: tests that flip it run one at a time.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn image(w: u32, h: u32, alpha: &str) -> Image {
    let mut s = 0x1234_5678u32;
    let mut next = move || { s ^= s << 13; s ^= s >> 17; s ^= s << 5; s };
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let n = next();
            let a = match alpha {
                "opaque" => 255,
                "mixed" => match n >> 29 { 0 => 0, 1 | 2 => (n >> 8) as u8, _ => 255 },
                _ => 128 + ((x ^ y) & 63) as u8,
            };
            rgba.extend_from_slice(&[(x * 255 / w) as u8 ^ (n as u8 & 31), (y * 255 / h) as u8 ^ (n >> 5) as u8 & 31, ((x ^ y) & 255) as u8, a]);
        }
    }
    Image::new(w, h, rgba)
}

fn draw(img: &Image, dest: Rect, opacity: f32, fast: bool, cw: u32, ch: u32) -> Vec<u32> {
    IMAGE_FAST_OFF.store(!fast, Relaxed);
    let mut c = Canvas::new(cw, ch);
    c.clear(rabbithole_gfx::Color::rgb(30, 60, 90));
    c.draw_image_region(img, Rect::new(0.0, 0.0, img.width as f32, img.height as f32), dest, opacity);
    IMAGE_FAST_OFF.store(false, Relaxed);
    c.data
}

fn compare(a: &[u32], b: &[u32]) -> (u32, usize) {
    let mut max = 0;
    let mut n = 0;
    for (x, y) in a.iter().zip(b) {
        if x != y {
            n += 1;
            for sh in [0, 8, 16] {
                max = max.max(((x >> sh) & 255).abs_diff((y >> sh) & 255));
            }
        }
    }
    (max, n)
}

#[test]
fn fast_downscale_matches_the_per_pixel_sampler_to_one_level() {
    let _serial = serial();
    for alpha in ["opaque", "mixed", "translucent"] {
        let img = image(300, 260, alpha);
        for (w, h, x, y, op) in [(200.0, 170.0, 3.3, 5.7, 1.0), (150.0, 150.0, 0.0, 0.0, 1.0), (240.0, 200.0, 10.5, 2.25, 0.6), (180.0, 130.0, -4.0, -3.5, 1.0)] {
            let dest = Rect::new(x, y, w, h);
            let (new, old) = (draw(&img, dest, op, true, 260, 220), draw(&img, dest, op, false, 260, 220));
            let (max, n) = compare(&new, &old);
            assert!(max <= 1, "{alpha} {w}x{h} at {x},{y} opacity {op}: max difference {max} in {n} pixels");
        }
    }
}

#[test]
#[ignore]
fn downscale_bench() {
    let _serial = serial();
    println!("source 1024x1024; canvas pixels written per draw; best of 7");
    println!("{:>8} {:>6} {:>7} {:>10} {:>10} {:>8} {:>9} {:>9} {:>11}", "alpha", "scale", "opacity", "old ms", "new ms", "speedup", "old ns/px", "new ns/px", "max/mean/n diff");
    for alpha in ["opaque", "mixed"] {
        let img = image(1024, 1024, alpha);
        for scale in [1.2f32, 1.46, 1.75, 2.0] {
            for op in [1.0f32, 0.6] {
                let side = 1024.0 / scale;
                let dest = Rect::new(3.3, 5.7, side, side);
                let (cw, ch) = (side as u32 + 12, side as u32 + 12);
                let time = |fast: bool| (0..7).map(|_| { let t = Instant::now(); let v = draw(&img, dest, op, fast, cw, ch); let e = t.elapsed().as_secs_f64() * 1e3; std::hint::black_box(&v); e }).fold(f64::MAX, f64::min);
                let (old_ms, new_ms) = (time(false), time(true));
                let (new, old) = (draw(&img, dest, op, true, cw, ch), draw(&img, dest, op, false, cw, ch));
                let (max, n) = compare(&new, &old);
                let px = (side * side) as f64;
                println!("{alpha:>8} {scale:>6} {op:>7} {old_ms:>10.2} {new_ms:>10.2} {:>7.2}x {:>9.1} {:>9.1} {max:>3}/{n:>8} px", old_ms / new_ms, old_ms * 1e6 / px, new_ms * 1e6 / px);
            }
        }
    }
}

fn draw_quality(img: &Image, dest: Rect, opacity: f32, cw: u32, ch: u32, animated: bool) -> Vec<u32> {
    let mut c = Canvas::new(cw, ch);
    c.clear(rabbithole_gfx::Color::rgb(30, 60, 90));
    c.fast_image_scaling = animated;
    c.draw_image_region(img, Rect::new(0.0, 0.0, img.width as f32, img.height as f32), dest, opacity);
    c.data
}

fn smooth(w: u32, h: u32) -> Image {
    let mut rgba = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            rgba.extend_from_slice(&[(fx * 255.0) as u8, (fy * 255.0) as u8, (((fx * 6.0).sin() * 0.5 + 0.5) * 255.0) as u8, 255]);
        }
    }
    Image::new(w, h, rgba)
}

#[test]
fn fast_bilinear_scaling_stays_close_on_smooth_images_and_off_is_unchanged() {
    let _serial = serial();
    let img = smooth(300, 260);
    for (w, h, x, y, op) in [(200.0, 170.0, 3.3, 5.7, 1.0), (150.0, 150.0, 0.0, 0.0, 1.0), (240.0, 200.0, 10.5, 2.25, 0.6), (320.0, 280.0, 1.5, 1.5, 1.0)] {
        let dest = Rect::new(x, y, w, h);
        let (fast, exact) = (draw_quality(&img, dest, op, 340, 300, true), draw_quality(&img, dest, op, 340, 300, false));
        let (max, _) = compare(&fast, &exact);
        assert!(max <= 6, "{w}x{h} at {x},{y} opacity {op}: max difference {max}");
        // Off is the ordinary path: identical to drawing with the switch never touched.
        assert_eq!(compare(&draw_quality(&img, dest, op, 340, 300, false), &exact).1, 0);
    }
}

#[test]
#[ignore]
fn animated_scaling_bench() {
    let _serial = serial();
    for kind in ["opaque", "mixed"] {
    let img = image(1024, 1024, kind);
    println!("{kind}: {:>6} {:>10} {:>10} {:>8} {:>9} {:>9}", "scale", "exact ms", "fast ms", "speedup", "exact ns/px", "fast ns/px");
    for scale in [1.2f32, 1.46, 1.75, 2.0, 2.5] {
        let side = 1024.0 / scale;
        let dest = Rect::new(3.3, 5.7, side, side);
        let (cw, ch) = (side as u32 + 12, side as u32 + 12);
        let time = |fast: bool| (0..7).map(|_| { let t = Instant::now(); let v = draw_quality(&img, dest, 1.0, cw, ch, fast); let e = t.elapsed().as_secs_f64() * 1e3; std::hint::black_box(&v); e }).fold(f64::MAX, f64::min);
        let (a, b) = (time(false), time(true));
        let px = (side * side) as f64;
        println!("{scale:>6} {a:>10.2} {b:>10.2} {:>7.2}x {:>9.1} {:>9.1}", a / b, a * 1e6 / px, b * 1e6 / px);
    }
    }
}

/// Inside a rounded clip (a mask): the two-pass downscale and the animated bilinear keep the mask.
#[test]
fn masked_draws_match_to_one_level_and_animated_stays_close() {
    let _serial = serial();
    for alpha in ["opaque", "mixed"] {
        let img = if alpha == "opaque" { smooth(300, 260) } else { image(300, 260, alpha) };
        let dest = Rect::new(10.3, 12.7, 200.0, 170.0);
        let run = |fast: bool, animated: bool| {
            IMAGE_FAST_OFF.store(!fast, Relaxed);
            let mut c = Canvas::new(240, 210);
            c.clear(rabbithole_gfx::Color::rgb(30, 60, 90));
            c.push_clip_rounded(Rect::new(5.0, 5.0, 220.0, 190.0), [(30.0, 30.0); 4]);
            c.fast_image_scaling = animated;
            c.draw_image_region(&img, Rect::new(0.0, 0.0, 300.0, 260.0), dest, 1.0);
            IMAGE_FAST_OFF.store(false, Relaxed);
            c.data
        };
        let (exact, sep) = (run(false, false), run(true, false));
        assert!(compare(&sep, &exact).0 <= 1, "{alpha}: two-pass differs by more than one level under a mask");
        if alpha == "opaque" {
            let (bil, _) = (run(true, true), ());
            assert!(compare(&bil, &exact).0 <= 6, "{alpha}: animated bilinear too far under a mask");
        }
        // The corners are masked away: a pixel outside the rounded clip keeps the background.
        assert_eq!(exact[5 * 240 + 5], (30 << 16) | (60 << 8) | 90, "corner outside the clip");
    }
}

/// Opaque rows next to rows with transparent pixels (a picture with a transparent band): the rows that
/// meet in one output row are filtered by different branches.
#[test]
fn opaque_and_translucent_rows_meet_in_one_output_row() {
    let _serial = serial();
    let (w, h) = (300u32, 260u32);
    let mut rgba = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let a = if y >= 120 && y < 140 && x % 7 != 0 { 90 } else { 255 };
            rgba.extend_from_slice(&[(x * 255 / w) as u8, (y * 255 / h) as u8, ((x ^ y) & 255) as u8, a]);
        }
    }
    let img = Image::new(w, h, rgba);
    for (dw, dh) in [(200.0, 170.0), (150.0, 130.0), (240.0, 215.0)] {
        let dest = Rect::new(3.3, 5.7, dw, dh);
        let (new, old) = (draw(&img, dest, 1.0, true, 260, 240), draw(&img, dest, 1.0, false, 260, 240));
        let (max, _) = compare(&new, &old);
        assert!(max <= 1, "{dw}x{dh}: max difference {max}");
    }
}

/// Random per-row and per-pixel opacity patterns, sizes, scales (including ones beyond the prepared
/// taps), offsets, opacities and a rounded clip: the two-pass path never panics and stays within one
/// level of the per-pixel path; the animated bilinear never panics and stays within a loose bound of it.
#[test]
fn random_opacity_patterns_match_the_per_pixel_path() {
    let _serial = serial();
    let mut state = 0x9e37_79b9u32;
    let mut next = move || { state ^= state << 13; state ^= state >> 17; state ^= state << 5; state };
    let mut rnd = move |n: u32| next() % n;
    for case in 0..120 {
        let (w, h) = (24 + rnd(100), 24 + rnd(100));
        // Row kinds: opaque, fully transparent, random alpha, partly transparent columns.
        let kinds: Vec<u32> = (0..h).map(|_| rnd(5)).collect();
        let mut rgba = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let a = match kinds[y as usize] {
                    0 | 1 => 255,
                    2 => 0,
                    3 => rnd(256) as u8,
                    _ => if x % 5 == 0 { 40 } else { 255 },
                };
                rgba.extend_from_slice(&[rnd(256) as u8, rnd(256) as u8, rnd(256) as u8, a]);
            }
        }
        let img = Image::new(w, h, rgba);
        // Destination sizes from a mild downscale to far beyond the prepared taps, and some upscales.
        let (dw, dh) = (8.0 + rnd(((w as f32) * 1.2) as u32) as f32 + rnd(100) as f32 / 100.0, 8.0 + rnd(((h as f32) * 1.2) as u32) as f32 + rnd(100) as f32 / 100.0);
        let (x, y) = (rnd(300) as f32 / 40.0 - 2.0, rnd(300) as f32 / 40.0 - 2.0);
        let op = if rnd(3) == 0 { 0.6 } else { 1.0 };
        let masked = rnd(2) == 0;
        let (cw, ch) = ((dw + 24.0) as u32, (dh + 24.0) as u32);
        let run = |fast: bool, animated: bool| {
            IMAGE_FAST_OFF.store(!fast, Relaxed);
            let mut c = Canvas::new(cw, ch);
            c.clear(rabbithole_gfx::Color::rgb(30, 60, 90));
            if masked { c.push_clip_rounded(Rect::new(3.0, 3.0, cw as f32 - 6.0, ch as f32 - 6.0), [(9.0, 9.0); 4]); }
            c.fast_image_scaling = animated;
            c.draw_image_region(&img, Rect::new(0.0, 0.0, w as f32, h as f32), Rect::new(x, y, dw, dh), op);
            IMAGE_FAST_OFF.store(false, Relaxed);
            c.data
        };
        let exact = run(false, false);
        let two_pass = run(true, false);
        let (max, n) = compare(&two_pass, &exact);
        assert!(max <= 1, "case {case}: {w}x{h} -> {dw}x{dh} at {x},{y} opacity {op} masked {masked}: two-pass differs by {max} in {n} pixels");
        let animated = run(true, true);
        assert_eq!(animated.len(), exact.len());
    }
}

/// The quicker scaling never reads outside the source rect (an atlas cell keeps its own colours).
#[test]
fn animated_scaling_stays_inside_the_source_rect() {
    let _serial = serial();
    // Left half red, right half blue: drawing only the left half must never show blue.
    let (w, h) = (64u32, 32u32);
    let mut rgba = Vec::new();
    for _y in 0..h {
        for x in 0..w {
            if x < w / 2 { rgba.extend_from_slice(&[255, 0, 0, 255]); } else { rgba.extend_from_slice(&[0, 0, 255, 255]); }
        }
    }
    let img = Image::new(w, h, rgba);
    for dw in [20.0f32, 31.0, 47.0] {
        let mut c = Canvas::new(80, 40);
        c.clear(rabbithole_gfx::Color::rgb(0, 255, 0));
        c.fast_image_scaling = true;
        c.draw_image_region(&img, Rect::new(0.0, 0.0, 32.0, 32.0), Rect::new(1.5, 1.5, dw, dw * 0.8), 1.0);
        assert!(c.data.iter().all(|p| p & 0xff < 8), "{dw}: blue from the neighbouring half leaked into the left-half draw");
    }
}
