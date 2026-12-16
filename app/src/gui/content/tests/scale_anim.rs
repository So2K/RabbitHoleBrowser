//! An image whose drawn size is animated is drawn with quicker scaling while the size changes, and
//! at full quality again (pixel-identical to a static page) once it has settled.
use super::*;
use rabbithole_engine::gfx::Canvas;

const VIEW: (u32, u32) = (800, 600);

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() { out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char); } else { out.push('='); }
        }
    }
    out
}

fn picture() -> String {
    let (w, h) = (200u32, 200u32);
    let mut s = 0x2468_ace1u32;
    let mut rgba = Vec::new();
    for y in 0..h {
        for x in 0..w {
            s ^= s << 13; s ^= s >> 17; s ^= s << 5;
            rgba.extend_from_slice(&[((x * 255 / w) as u8) ^ (s as u8 & 63), ((y * 255 / h) as u8) ^ ((s >> 8) as u8 & 63), (s >> 16) as u8, 255]);
        }
    }
    format!("data:image/png;base64,{}", base64(&rabbithole_engine::gfx::diff::encode_png(&rgba, w, h).unwrap()))
}

fn page(animated: bool) -> String {
    // A background image whose size animates inside a clipped, rounded box (the shape of a real
    // embedded deal tile).
    let anim = if animated { "animation:grow 400ms linear forwards" } else { "" };
    format!(
        "<!doctype html><html><head><style>@keyframes grow{{from{{background-size:140% 140%}}to{{background-size:100% 100%}}}}\
         .t{{width:100px;height:100px;margin:20px;overflow:hidden;background:url({}) no-repeat top left;background-size:100% 100%;{anim}}}\
         .c{{border-radius:10px;overflow:hidden;width:300px}}</style></head><body style='margin:0'><div class=c><div class=t></div></div></body></html>",
        picture()
    )
}

fn frames_for(rx: &Received, tab: u64, span: Duration) -> Vec<Frame> {
    let mut out = Vec::new();
    let end = Instant::now() + span;
    while let Some((_, FromContent::Frame(f))) = wait_for(rx, tab, end.saturating_duration_since(Instant::now()), is_frame) { out.push(f); }
    out
}

fn shown(f: &Frame) -> Vec<u32> {
    let mut dst = Canvas::new(VIEW.0, VIEW.1);
    f.present(&mut dst, rabbithole_engine::gfx::Rect::new(0.0, 0.0, VIEW.0 as f32, VIEW.1 as f32), (0.0, 0.0), 1.0);
    dst.data
}

#[test]
fn an_animated_image_size_settles_to_the_exact_static_picture() {
    let tab = 860;
    let (sink, rx) = sink();
    let h = spawn(tab, &sink);
    load(&h, &page(true));
    let mut frames = Vec::new();
    if let Some((_, FromContent::Frame(f))) = wait_for(&rx, tab, Duration::from_secs(30), is_frame) { frames.push(f); }
    frames.extend(frames_for(&rx, tab, Duration::from_millis(2500)));
    assert!(frames.len() >= 5, "only {} frames for a 400 ms size animation", frames.len());
    // (A rounded clip is active, as on real pages: the quicker scaling must still be used.)
    let drawn = rabbithole_engine::gfx::canvas_ext::FAST_BILINEAR_DRAWS.load(std::sync::atomic::Ordering::Relaxed);
    assert!(drawn > 0, "the animated image was never drawn with the quicker scaling");
    let last = frames.last().unwrap();
    let (sink2, rx2) = self::sink();
    let r = spawn(tab + 1000, &sink2);
    load(&r, &page(false));
    let Some((_, FromContent::Frame(mut want))) = wait_for(&rx2, tab + 1000, Duration::from_secs(30), is_frame) else { panic!("reference frame") };
    if let Some(f) = frames_for(&rx2, tab + 1000, Duration::from_millis(800)).pop() { want = f; }
    let bad = mismatches(&shown(last), &shown(&want));
    assert_eq!(bad, 0, "{bad} pixels differ from a static page once the animation has settled");
}
