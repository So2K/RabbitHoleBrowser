//! The frames of a page with a blocked video list the play button for the UI's
//! pressed state (see `gui::press`), and the worker answers a tap on it.

use super::*;

const VIDEO: &str = "<video id=v src='https://example.test/clip.mp4' autoplay muted loop style='display:block;width:361px;height:180px'></video>";

fn page_with(body: &str) -> String {
    format!("<!doctype html><body style='margin:0;font:16px sans-serif'>{body}</body>")
}

fn latest_frame(rx: &Received, tab: u64) -> Frame {
    let mut last = wait_for(rx, tab, Duration::from_secs(30), is_frame).and_then(|(_, f)| if let FromContent::Frame(f) = f { Some(f) } else { None }).expect("a frame");
    while let Some((_, FromContent::Frame(f))) = wait_for(rx, tab, Duration::from_millis(400), is_frame) {
        last = f;
    }
    last
}

#[test]
fn a_frame_lists_the_button_of_a_blocked_video_and_a_page_without_one_lists_nothing() {
    let (sink, rx) = sink();
    let h = spawn(801, &sink);
    load(&h, &page_with("<p>no video here</p>"));
    let f = latest_frame(&rx, 801);
    assert!(f.blocked_buttons.is_empty(), "no blocked video, nothing listed");

    let (sink, rx) = self::sink();
    let h = spawn(802, &sink);
    load(&h, &page_with(VIDEO));
    let f = latest_frame(&rx, 802);
    assert_eq!(f.blocked_buttons.len(), 1, "{:?}", f.blocked_buttons);
    let (target, starting) = f.blocked_buttons[0];
    assert!(!starting);
    // 48+ px, around the middle of the 361x180 box.
    assert!(target.w >= 48.0 && (target.x + target.w / 2.0 - 180.5).abs() < 1.0 && (target.y + target.h / 2.0 - 90.0).abs() < 1.0, "{target:?}");
    drop(h);
}

#[test]
fn a_button_with_content_over_it_is_not_listed() {
    let (sink, rx) = sink();
    let h = spawn(803, &sink);
    let over = "<div style='position:relative'>".to_string() + VIDEO + "<div style='position:absolute;left:0;top:0;right:0;bottom:0;background:#fff'>cover</div></div>";
    load(&h, &page_with(&over));
    let f = latest_frame(&rx, 803);
    assert!(f.blocked_buttons.is_empty(), "covered: {:?}", f.blocked_buttons);
}

#[test]
fn a_tap_on_the_button_starts_the_video_and_the_next_frame_lists_it_as_starting() {
    let (sink, rx) = sink();
    let h = spawn(804, &sink);
    load(&h, &page_with(VIDEO));
    let f = latest_frame(&rx, 804);
    let (target, _) = f.blocked_buttons[0];
    let (x, y) = (target.x + target.w / 2.0, target.y + target.h / 2.0);
    let mods = rabbithole_engine::Modifiers::default();
    h.send(ToContent::PointerMove { x, y, mods });
    h.send(ToContent::PointerDown { x, y, button: 0, mods, click_count: 1 });
    h.send(ToContent::PointerUp { x, y, button: 0, mods, inside: true });
    // The frame after the tap lists the button as starting, or (the clip is
    // not reachable from a test) the video has already failed and the button
    // is gone. The page never reports that it took the tap itself.
    let mut rejected = false;
    let mut seen = None;
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline && seen.is_none() {
        let Some((_, msg)) = wait_for(&rx, 804, Duration::from_secs(5), |m| matches!(m, FromContent::Frame(_) | FromContent::PressRejected)) else { break };
        match msg {
            FromContent::PressRejected => rejected = true,
            FromContent::Frame(f) if f.blocked_buttons.first().is_some_and(|b| b.1) => seen = Some("starting"),
            FromContent::Frame(f) if f.blocked_buttons.is_empty() => seen = Some("gone"),
            _ => {}
        }
    }
    assert!(!rejected, "our handler took the tap");
    assert!(seen.is_some(), "a frame shows the button starting or gone");
}

fn listed(tab: u64, body: &str) -> Vec<(Rect, bool)> {
    let (sink, rx) = sink();
    let h = spawn(tab, &sink);
    load(&h, &page_with(body));
    let f = latest_frame(&rx, tab);
    drop(h);
    f.blocked_buttons.to_vec()
}

#[test]
fn a_button_under_a_transformed_ancestor_or_in_a_carousel_is_listed_where_it_is_painted() {
    // `translateZ(0)` moves nothing; a translation moves the button by 40 px.
    for (tab, style, dx) in [(811, "transform:translateZ(0)", 0.0), (812, "transform:translate(40px,0)", 40.0)] {
        let l = listed(tab, &format!("<div style='{style}'>{VIDEO}</div>"));
        assert_eq!(l.len(), 1, "{style}: {l:?}");
        let c = l[0].0.x + l[0].0.w / 2.0;
        assert!((c - (180.5 + dx)).abs() < 1.0, "{style}: centre {c}");
    }
    // The first card of a horizontally scrolling row, and one scrolled into view.
    let row = format!("<div style='overflow-x:auto;width:361px;white-space:nowrap'><div style='display:inline-block'>{VIDEO}</div><div style='display:inline-block'>{VIDEO}</div></div>");
    let l = listed(813, &row);
    assert_eq!(l.len(), 1, "only the card in view: {l:?}");
    // A button fixed to the viewport stays out: the UI cannot follow it from the page scroll.
    assert!(listed(814, &format!("<div style='position:fixed;top:0;left:0'>{VIDEO}</div>")).is_empty());
}

#[test]
fn more_than_sixteen_buttons_in_view_are_all_listed() {
    let small = "<video src='https://example.test/clip.mp4' autoplay muted loop style='display:block;width:100px;height:40px'></video>";
    let l = listed(815, &small.repeat(17));
    assert_eq!(l.len(), 17, "{}", l.len());
}
