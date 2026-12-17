//! An embedded document that is far from the viewport, or in a hidden tab,
//! is throttled by the browser (`ToContent::Throttle`): its CSS animation,
//! animation frames, paints and frames sent to the UI all stop, and they
//! resume at once when the throttle is lifted. A near frame is unaffected.
#![cfg(any(target_os = "linux", target_os = "macos", target_os = "android", windows))]
use super::*;
use crate::gui::ipc::embedding::Embedding;

fn embedded_config() -> ContentConfig {
    let mut cfg = config(ViewSize::new(800, 600, 1.0));
    cfg.embedding = Some(Embedding {
        partition: 0,
        ancestors: vec!["https://parent.test".to_string()],
        scripts_disabled: false,
        forms_disabled: false,
        frame_policy: Vec::new(),
    });
    cfg
}

fn spawn_embedded(tab: u64, sink: &Sink) -> ContentHandle {
    let h = ContentHandle::spawn(tab, 1, embedded_config(), sink.clone());
    h.send(ToContent::SetActive(true));
    h
}

/// A frame whose only activity is a CSS animation and an animation-frame loop.
const ANIMATED: &str = "<!doctype html><html><head><style>\
    @keyframes spin{from{transform:translateX(0)}to{transform:translateX(200px)}}\
    #m{position:absolute;top:50px;left:0;width:60px;height:40px;background:#c33;animation:spin 1s linear infinite}\
    </style></head><body style='margin:0'><div id=m></div>\
    <script>var raf=0;function f(){raf++;requestAnimationFrame(f)}requestAnimationFrame(f)</script></body></html>";

fn paints_of(tab: u64) -> u64 {
    let all = super::super::worker::TEST_PAINT_STATS.lock().unwrap();
    all.iter().find(|e| e.0 == tab).map(|e| e.1.full + e.1.partial).unwrap_or(0)
}

fn count(rx: &Received, tab: u64, span: Duration) -> usize {
    let end = Instant::now() + span;
    let mut n = 0;
    while wait_for(rx, tab, end.saturating_duration_since(Instant::now()), is_frame).is_some() { n += 1; }
    n
}

fn raf(h: &ContentHandle, rx: &Received, tab: u64) -> i64 {
    h.send(ToContent::Eval("raf".into()));
    match wait_for(rx, tab, Duration::from_secs(10), |m| matches!(m, FromContent::EvalResult(_))) {
        Some((_, FromContent::EvalResult(r))) => r.trim().trim_matches('\'').parse().unwrap_or(-1),
        _ => panic!("no evaluation result"),
    }
}

/// (paints, frames sent, animation frames) over `span`.
fn rates(h: &ContentHandle, rx: &Received, tab: u64, span: Duration) -> (u64, usize, i64) {
    let (p0, r0) = (paints_of(tab), raf(h, rx, tab));
    let frames = count(rx, tab, span);
    (paints_of(tab) - p0, frames, raf(h, rx, tab) - r0)
}

fn start(tab: u64, throttle_first: bool) -> (ContentHandle, Received) {
    let (sink, rx) = sink();
    let h = spawn_embedded(tab, &sink);
    if throttle_first { h.send(ToContent::Throttle(true)); }
    load(&h, ANIMATED);
    wait_for(&rx, tab, Duration::from_secs(30), is_frame).expect("first frame");
    count(&rx, tab, Duration::from_millis(1500));
    (h, rx)
}

#[test]
fn a_far_frame_animates_paints_and_sends_far_less_than_a_near_one() {
    let (near, far) = (unique_tab(), unique_tab());
    let (hn, rn) = start(near, false);
    let (hf, rf) = start(far, true);
    let span = Duration::from_millis(2500);
    let n = rates(&hn, &rn, near, span);
    let f = rates(&hf, &rf, far, span);
    eprintln!("near (paints, frames, raf) {n:?}, far {f:?} over 2.5 s");
    assert!(n.0 >= 20 && n.1 >= 20 && n.2 >= 20, "the near frame stopped animating: {n:?}");
    assert!(f.0 <= 2, "{} paints of a throttled frame in 2.5 s (near: {})", f.0, n.0);
    assert!(f.1 <= 2, "{} frames sent for a throttled frame in 2.5 s (near: {})", f.1, n.1);
    assert!(f.2 <= 12, "{} animation frames in a throttled frame in 2.5 s (near: {})", f.2, n.2);
}

#[test]
fn throttling_a_running_frame_stops_it_and_lifting_it_resumes_at_once() {
    let tab = unique_tab();
    let (h, rx) = start(tab, false);
    let span = Duration::from_millis(1500);
    let running = rates(&h, &rx, tab, span);
    assert!(running.0 >= 10 && running.1 >= 10, "not animating before the throttle: {running:?}");
    // What the browser sends when the frame scrolls far, or its tab goes to the background.
    h.send(ToContent::SetActive(false));
    h.send(ToContent::Throttle(true));
    count(&rx, tab, Duration::from_millis(500));
    let held = rates(&h, &rx, tab, span);
    eprintln!("running {running:?}, throttled and hidden {held:?} over 1.5 s");
    assert!(held.0 <= 1 && held.1 <= 1 && held.2 <= 8, "a throttled, hidden frame still works: {held:?}");
    h.send(ToContent::Throttle(false));
    h.send(ToContent::SetActive(true));
    let back = rates(&h, &rx, tab, span);
    assert!(back.0 >= 10 && back.1 >= 10, "the frame did not resume: {back:?}");
}

/// A tab that goes to the background sends SetActive(false) through its frame
/// tree: the frames of the tab are throttled with it, and wake with the tab.
#[test]
fn the_frames_of_a_hidden_tab_are_throttled_and_resume_with_the_tab() {
    use crate::gui::embedded::Tree;
    let tab = unique_tab();
    let (h, rx) = start(tab, false);
    let tree = Tree::with_frame_for_test(h);
    let handle = || tree.live_frames().next().expect("the frame").0;
    let span = Duration::from_millis(1500);
    let shown = rates(handle(), &rx, tab, span);
    assert!(shown.0 >= 10 && shown.1 >= 10, "not animating while the tab is shown: {shown:?}");
    tree.route(&ToContent::SetActive(false), (0.0, 0.0), None);
    count(&rx, tab, Duration::from_millis(500));
    let hidden = rates(handle(), &rx, tab, span);
    eprintln!("tab shown {shown:?}, tab hidden {hidden:?} over 1.5 s");
    assert!(hidden.0 <= 1 && hidden.1 <= 1 && hidden.2 <= 8, "the frame of a hidden tab still works: {hidden:?}");
    tree.route(&ToContent::SetActive(true), (0.0, 0.0), None);
    let back = rates(handle(), &rx, tab, span);
    assert!(back.0 >= 10 && back.1 >= 10, "the frame did not resume with its tab: {back:?}");
}
