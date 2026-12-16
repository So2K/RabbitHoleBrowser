//! Animated pictures in the places a tiled raster must handle (`RH_TILES`
//! switch: the paint holds a frame snapshot): every scenario runs with the
//! switch off and on. Each frame shows one frame of the picture across its
//! whole area (a damage rectangle that is too small leaves pixels of the
//! previous frame), and the steps are partial repaints.
use super::*;
use rabbithole_engine::gfx::Canvas;
use std::sync::Mutex as StdMutex;

const VIEW: (u32, u32) = (800, 600);
const GIF: &str = "data:image/gif;base64,R0lGODlhPAAoAIAAANweHh4e3CH/C05FVFNDQVBFMi4wAwEAAAAh+QQABAAAACwAAAAAPAAoAAACMoSPqcvtD6OctNqLs968+w+G4kiW5omm6sq27gvH8kzX9o3n+s73/g8MCofEovGI1BUAACH5BAAEAAAALAAAAAA8ACgAAAIyjI+py+0Po5y02ouz3rz7D4biSJbmiabqyrbuC8fyTNf2jef6zvf+DwwKh8Si8YjUFQAAOw==";

/// The switch is process-wide: scenarios take turns.
static SWITCH: StdMutex<()> = StdMutex::new(());

fn doc(body: &str) -> String {
    format!("<!doctype html><html><body style='margin:0;font:16px sans-serif'>{body}<div style='height:3000px'></div></body></html>")
}

fn img(style: &str) -> String {
    format!("<img width=60 height=40 style='{style}' src='{GIF}'>")
}

fn shown_at(f: &Frame, scroll: (f32, f32)) -> Vec<u32> {
    let mut dst = Canvas::new(VIEW.0, VIEW.1);
    f.present(&mut dst, rabbithole_engine::gfx::Rect::new(0.0, 0.0, VIEW.0 as f32, VIEW.1 as f32), scroll, 1.0);
    dst.data
}

struct Run {
    frames: usize,
    /// Distinct colours at the probe, over the frames.
    colours: std::collections::BTreeSet<u32>,
    /// Frames whose picture area was not one colour (or whose probes differ).
    torn: usize,
    partial: u64,
}

/// Load `html`, optionally scroll with `scroll`, and watch the picture(s) at
/// `probes` (the first is the colour reported; every probe of a frame must be equal).
fn watch(tab: u64, html: &str, on: bool, scroll: Option<(f32, f32)>, probes: &[(u32, u32)]) -> Run {
    rabbithole_engine::tiles::set_test_override(Some(on));
    let (sink, rx) = sink();
    let h = spawn(tab, &sink);
    load(&h, html);
    wait_for(&rx, tab, Duration::from_secs(30), is_frame).expect("first frame");
    let at = scroll.unwrap_or((0.0, 0.0));
    if let Some((x, y)) = scroll {
        h.send(ToContent::Scroll { x, y });
        wait_for(&rx, tab, Duration::from_secs(5), |m| matches!(m, FromContent::Frame(f) if f.scroll == (x, y))).expect("scrolled frame");
    }
    // Settle (the picture is decoded and placed), then count what the steps do.
    let settle = Instant::now() + Duration::from_millis(1000);
    while wait_for(&rx, tab, settle.saturating_duration_since(Instant::now()), is_frame).is_some() {}
    let before = super::super::worker::TEST_PAINT_STATS.lock().unwrap().iter().find(|e| e.0 == tab).map(|e| e.1).unwrap_or_default();
    let end = Instant::now() + Duration::from_millis(2500);
    let mut run = Run { frames: 0, colours: Default::default(), torn: 0, partial: 0 };
    while let Some((_, FromContent::Frame(f))) = wait_for(&rx, tab, end.saturating_duration_since(Instant::now()), is_frame) {
        run.frames += 1;
        let px = shown_at(&f, at);
        let at_probe = |p: &(u32, u32)| px[(p.1 * VIEW.0 + p.0) as usize];
        let first = at_probe(&probes[0]);
        run.colours.insert(first);
        // Four corners and the middle of the first picture's area: one colour.
        let (x0, y0) = probes[0];
        let spots = [(x0 - 18, y0 - 18), (x0 + 18, y0 - 18), (x0 - 18, y0 + 12), (x0 + 18, y0 + 12), (x0, y0)];
        let uniform = spots.iter().all(|&(x, y)| px[(y * VIEW.0 + x) as usize] == first);
        if !uniform || probes.iter().any(|p| at_probe(p) != first) {
            run.torn += 1;
        }
    }
    let after = super::super::worker::TEST_PAINT_STATS.lock().unwrap().iter().find(|e| e.0 == tab).map(|e| e.1).unwrap_or_default();
    run.partial = after.partial - before.partial;
    run
}

/// The scenario with the switch off and on.
fn both(tab: u64, html: &str, scroll: Option<(f32, f32)>, probes: &[(u32, u32)]) {
    let _turn = SWITCH.lock().unwrap_or_else(|e| e.into_inner());
    for (n, on) in [false, true].into_iter().enumerate() {
        let r = watch(tab + n as u64, html, on, scroll, probes);
        eprintln!("anim_rects tab {} tiles={on}: {} frames, {} colours, {} torn, {} partial paints", tab + n as u64, r.frames, r.colours.len(), r.torn, r.partial);
        assert!(r.colours.len() >= 2, "tiles={on}: the picture never changed over {} frames: {:x?}", r.frames, r.colours);
        assert_eq!(r.torn, 0, "tiles={on}: {} of {} frames showed a stale or torn picture", r.torn, r.frames);
        assert!(r.partial >= 2, "tiles={on}: the steps were not partial repaints ({} partial)", r.partial);
    }
    rabbithole_engine::tiles::set_test_override(None);
}

#[test]
fn a_picture_in_the_body_animates_with_the_table_on_and_off() {
    both(900, &doc(&img("position:absolute;left:0;top:100px")), None, &[(30, 120)]);
}

#[test]
fn a_picture_in_a_fixed_bar_animates_with_the_table_on_and_off() {
    both(902, &doc(&format!("<div style='position:fixed;top:0;left:0;right:0;height:60px;background:#336'>{}</div>", img("position:absolute;left:0;top:0"))), None, &[(30, 20)]);
}

#[test]
fn a_picture_after_scrolling_animates_in_its_place() {
    both(904, &doc(&img("position:absolute;left:0;top:900px")), Some((0.0, 800.0)), &[(30, 120)]);
}

#[test]
fn a_picture_inside_a_transform_animates() {
    let html = doc(&format!("<div style='position:absolute;left:0;top:0;width:100px;height:100px;transform:translate(100px,50px) rotate(0.01deg)'>{}</div>", img("position:absolute;left:0;top:0")));
    both(906, &html, None, &[(130, 70)]);
}

#[test]
fn a_picture_in_a_sticky_header_animates_while_it_sticks() {
    let html = doc(&format!("<div style='position:sticky;top:0;height:60px;background:#336'>{}</div>", img("position:absolute;left:0;top:0")));
    both(908, &html, None, &[(30, 20)]);
}

/// Found by this test: once the page is scrolled more than 200 px, a picture in a
/// sticky header is judged "off screen" by `advance_animations` (it compares the
/// box's un-displaced document place with the viewport) and stops. Ignored until
/// that is fixed (it shares lines with the scroll-away-and-back fix).
#[test]
#[ignore]
fn a_picture_in_a_sticky_header_keeps_animating_after_the_page_scrolled_far() {
    let html = doc(&format!("<div style='position:sticky;top:0;height:60px;background:#336'>{}</div>", img("position:absolute;left:0;top:0")));
    both(910, &html, Some((0.0, 400.0)), &[(30, 20)]);
}

#[test]
fn a_picture_in_an_overflow_scroller_animates() {
    let html = doc(&format!("<div style='position:absolute;left:0;top:100px;width:300px;height:100px;overflow:auto;background:#eee'>{}<div style='height:400px'></div></div>", img("position:absolute;left:0;top:0")));
    both(912, &html, None, &[(30, 120)]);
}

#[test]
fn a_background_picture_animates() {
    both(914, &doc(&format!("<div style='position:absolute;left:0;top:100px;width:60px;height:40px;background:url({GIF})'></div>")), None, &[(30, 120)]);
}

#[test]
fn two_elements_with_one_picture_show_the_same_frame() {
    let html = doc(&format!("{}{}", img("position:absolute;left:0;top:100px"), img("position:absolute;left:300px;top:100px")));
    both(916, &html, None, &[(30, 120), (330, 120)]);
}
