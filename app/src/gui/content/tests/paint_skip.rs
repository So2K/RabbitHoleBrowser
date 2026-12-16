//! A page that changes nothing visible (a script updating an element far
//! outside the page, or a timer that touches nothing on screen) neither
//! rasters its fixed layers again nor sends the UI the same frame again; a
//! visible change still does, and every frame equals a fresh paint.
use super::*;
use rabbithole_engine::gfx::Canvas;

const VIEW: (u32, u32) = (800, 600);

fn page(script: &str) -> String {
    format!(
        "<!doctype html><html><body style='margin:0;font:16px sans-serif'>\
         <div style='position:fixed;top:0;left:0;right:0;height:40px;background:#336;color:#fff' id=bar>fixed bar</div>\
         <div style='height:3000px;background:linear-gradient(#eee,#9ad)'><p style='margin:60px 8px'>content</p></div>\
         <div id=far style='position:fixed;left:0;top:5000px'>0</div>\
         <script>var n=0;{script}</script></body></html>"
    )
}

fn stats(tab: u64) -> super::super::worker::PaintStats {
    super::super::worker::TEST_PAINT_STATS.lock().unwrap().iter().find(|e| e.0 == tab).map(|e| e.1).unwrap_or_default()
}

fn frames_for(rx: &Received, tab: u64, span: Duration) -> Vec<Frame> {
    let mut out = Vec::new();
    let end = Instant::now() + span;
    while let Some((_, FromContent::Frame(f))) = wait_for(rx, tab, end.saturating_duration_since(Instant::now()), is_frame) {
        out.push(f);
    }
    out
}

fn shown(f: &Frame) -> Vec<u32> {
    let mut dst = Canvas::new(VIEW.0, VIEW.1);
    let area = rabbithole_engine::gfx::Rect::new(0.0, 0.0, VIEW.0 as f32, VIEW.1 as f32);
    f.present(&mut dst, area, (0.0, 0.0), 1.0);
    dst.data
}

/// The frame a new tab paints for `html`, once it is quiet.
fn fresh(tab: u64, html: &str) -> Frame {
    let (sink, rx) = sink();
    let h = spawn(tab, &sink);
    load(&h, html);
    let Some((_, FromContent::Frame(first))) = wait_for(&rx, tab, Duration::from_secs(30), is_frame) else { panic!("reference frame") };
    let mut last = Some(first);
    while let Some((_, FromContent::Frame(f))) = wait_for(&rx, tab, Duration::from_millis(400), is_frame) { last = Some(f); }
    last.expect("reference frame")
}

#[test]
fn changes_outside_the_page_repaint_nothing_and_send_nothing() {
    let tab = 810;
    let (sink, rx) = sink();
    let h = spawn(tab, &sink);
    load(&h, &page("setInterval(function(){document.getElementById('far').textContent=String(++n)},40)"));
    let Some((_, FromContent::Frame(first))) = wait_for(&rx, tab, Duration::from_secs(30), is_frame) else { panic!("first frame") };
    let settled = frames_for(&rx, tab, Duration::from_millis(1200));
    let before = stats(tab);
    let during = frames_for(&rx, tab, Duration::from_millis(1500));
    let after = stats(tab);
    assert_eq!(after.layer_rasters, before.layer_rasters, "fixed layers were rastered again: {before:?} -> {after:?}");
    assert!(during.len() <= 2, "{} identical frames sent in 1.5 s ({before:?} -> {after:?})", during.len());
    // (The page did repaint: its fixed group changes with every timer tick.)
    assert!(after.full + after.partial >= before.full + before.partial + 5, "the page was not repainted: {before:?} -> {after:?}");
    let last = during.last().or(settled.last()).unwrap_or(&first);
    let want = fresh(tab + 1000, &page(""));
    let bad = mismatches(&shown(last), &shown(&want));
    assert_eq!(bad, 0, "{bad} pixels differ from a fresh paint");
}

#[test]
fn visible_changes_still_repaint_and_send() {
    let tab = 811;
    let (sink, rx) = sink();
    let h = spawn(tab, &sink);
    load(&h, &page("setInterval(function(){document.getElementById('bar').style.background=(++n%2)?'#a33':'#336'},60)"));
    wait_for(&rx, tab, Duration::from_secs(30), is_frame).expect("first frame");
    let before = stats(tab);
    let during = frames_for(&rx, tab, Duration::from_millis(1500));
    let after = stats(tab);
    assert!(during.len() >= 8, "only {} frames in 1.5 s for a bar that changes colour every 60 ms", during.len());
    assert!(after.layer_rasters > before.layer_rasters, "the changed bar was not rastered: {before:?} -> {after:?}");
    // Stop the timer, let the page settle, and compare with a fresh paint of the same state.
    h.send(ToContent::Eval("1".into()));
    let last = frames_for(&rx, tab, Duration::from_millis(600)).pop().expect("a frame");
    let (a, b) = (shown(&last), shown(&fresh(tab + 1000, &page("document.getElementById('bar').style.background='#a33'"))));
    let c = shown(&fresh(tab + 2000, &page("document.getElementById('bar').style.background='#336'")));
    assert!(mismatches(&a, &b) == 0 || mismatches(&a, &c) == 0, "the last frame matches neither colour of a fresh paint");
}

#[test]
fn a_scroll_still_sends_its_frame() {
    let tab = 812;
    let (sink, rx) = sink();
    let h = spawn(tab, &sink);
    load(&h, &page(""));
    wait_for(&rx, tab, Duration::from_secs(30), is_frame).expect("first frame");
    frames_for(&rx, tab, Duration::from_millis(600));
    h.send(ToContent::Scroll { x: 0.0, y: 2000.0 });
    let f = wait_for(&rx, tab, Duration::from_secs(5), |m| matches!(m, FromContent::Frame(f) if f.scroll == (0.0, 2000.0)));
    assert!(f.is_some(), "no frame for the new scroll position");
}

/// A page wrapped in one fixed group (so the whole display list is a single
/// fixed layer) whose list changes far below the painted canvas: the layer is
/// not rastered again and the pixels equal a fresh paint.
fn wrapped(script: &str) -> String {
    format!(
        "<!doctype html><html><body style='margin:0;font:16px sans-serif'>\
         <div style='position:fixed;left:0;top:0;width:100%;height:100%;background:#fff;overflow:hidden'>\
         <p style='margin:20px'>header</p><div style='height:2400px;background:#def'></div><div id=far style='margin:10px'>0</div></div>\
         <script>var n=0;{script}</script></body></html>"
    )
}

#[test]
fn a_fixed_wrapped_page_keeps_its_layer_when_the_list_changes_off_canvas() {
    let tab = 813;
    let (sink, rx) = sink();
    let h = spawn(tab, &sink);
    load(&h, &wrapped("setInterval(function(){document.getElementById('far').textContent=String(++n)},40)"));
    let Some((_, FromContent::Frame(first))) = wait_for(&rx, tab, Duration::from_secs(30), is_frame) else { panic!("first frame") };
    frames_for(&rx, tab, Duration::from_millis(1200));
    let before = stats(tab);
    let during = frames_for(&rx, tab, Duration::from_millis(1500));
    let after = stats(tab);
    assert!(after.full + after.partial >= before.full + before.partial + 5, "the page was not repainted: {before:?} -> {after:?}");
    assert_eq!(after.layer_rasters, before.layer_rasters, "the fixed layer was rastered again: {before:?} -> {after:?}");
    let last = during.last().unwrap_or(&first);
    let want = fresh(tab + 1000, &wrapped(""));
    let bad = mismatches(&shown(last), &shown(&want));
    assert_eq!(bad, 0, "{bad} pixels differ from a fresh paint");
}
