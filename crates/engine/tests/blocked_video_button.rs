//! The play button on a video that waits for a tap, through the real input
//! path: real layout and display list, a tap at viewport coordinates, real
//! hit-testing. The structure follows a real news page, where the video is
//! inside a link and is itself click-through (`pointer-events: none`), so the
//! click target is another element and the link would open.

use rabbithole_engine::net::Url;
use rabbithole_engine::{ClickAction, Engine, Page, Viewport};

const VIDEO: &str = "<video id=v src='https://example.test/clip.mp4' autoplay muted loop playsinline style='pointer-events:none;display:block;width:361px;height:180px'></video>";

fn load(body: &str) -> (Engine, Page) {
    let mut e = Engine::new_bundled_fonts_only();
    let html = format!("<!doctype html><body style='margin:0;font:16px sans-serif'>{body}</body>");
    let mut page = e.load_html(&html, Url::parse("https://example.test/").unwrap(), Viewport { width: 393.0, height: 700.0 });
    settle(&e, &mut page);
    (e, page)
}

fn settle(e: &Engine, page: &mut Page) {
    for _ in 0..10 {
        let _ = e.tick(page);
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
}

/// The video's box in viewport coordinates: (x, y, w, h).
fn video_box(e: &Engine, page: &mut Page) -> (f32, f32, f32, f32) {
    let s = e.eval_in_page(page, "(function(){var r=document.getElementById('v').getBoundingClientRect();return [r.left,r.top,r.width,r.height].join(',')})()");
    let v: Vec<f32> = s.trim_matches(|c| c == '\'' || c == '"').split(',').map(|n| n.parse().unwrap()).collect();
    (v[0], v[1], v[2], v[3])
}

fn eval(e: &Engine, page: &mut Page, js: &str) -> String {
    e.eval_in_page(page, js).trim_matches(|c| c == '\'' || c == '"').to_string()
}

fn tap(e: &Engine, page: &mut Page, x: f32, y: f32) -> ClickAction {
    let up = e.click_at(page, x, y, Default::default());
    settle(e, page);
    up.action
}

fn paused(e: &Engine, page: &mut Page) -> bool {
    eval(e, page, "String(document.getElementById('v').paused)") == "true"
}

const LINKED: &str = "<a id=l href='https://example.test/next' style='display:block'><div style='position:relative'><div style='pointer-events:none;position:relative;overflow:hidden'>$V</div></div></a>";

fn linked() -> String {
    LINKED.replace("$V", VIDEO)
}

#[test]
fn a_tap_on_the_button_of_a_click_through_linked_video_plays_it_and_does_not_open_the_link() {
    let (e, mut page) = load(&linked());
    assert!(paused(&e, &mut page), "autoplay is blocked");
    let (x, y, w, h) = video_box(&e, &mut page);
    let up = e.click_at(&mut page, x + w / 2.0, y + h / 2.0, Default::default());
    assert_eq!(up.action, ClickAction::None, "the link did not open");
    // The page-side state the UI mirrors: the button stays, now "starting".
    let node = page.doc.element_by_id("v").unwrap();
    let ui = page.doc.media_ui.get(&node).copied().expect("media state");
    assert!(ui.blocked && ui.starting, "{ui:?}");
    settle(&e, &mut page);
    assert!(!paused(&e, &mut page), "the video plays");
}

#[test]
fn a_tap_beside_the_button_opens_the_link_and_leaves_the_video_blocked() {
    let (e, mut page) = load(&linked());
    let (x, y, w, h) = video_box(&e, &mut page);
    let action = tap(&e, &mut page, x + 12.0, y + h - 12.0);
    assert!(matches!(action, ClickAction::Navigate { .. }), "{action:?}");
    assert!(paused(&e, &mut page));
    let _ = w;
}

#[test]
fn a_transparent_link_over_the_video_does_not_take_the_tap_from_the_button() {
    let body = format!("<div style='position:relative'>{VIDEO}<a id=l href='https://example.test/next' style='position:absolute;left:0;top:0;right:0;bottom:0'></a></div>");
    let (e, mut page) = load(&body);
    let (x, y, w, h) = video_box(&e, &mut page);
    let action = tap(&e, &mut page, x + w / 2.0, y + h / 2.0);
    assert_eq!(action, ClickAction::None);
    assert!(!paused(&e, &mut page));
    // Beside the button the overlay link opens.
    let (e, mut page) = load(&body);
    let action = tap(&e, &mut page, x + 10.0, y + 10.0);
    assert!(matches!(action, ClickAction::Navigate { .. }), "{action:?}");
    assert!(paused(&e, &mut page));
}

#[test]
fn a_transparent_div_over_the_video_inside_a_link_does_not_take_the_tap_either() {
    let body = LINKED.replace("$V", &format!("{VIDEO}<div style='position:absolute;left:0;top:0;right:0;bottom:0;background:rgba(0,0,0,0)'></div>"));
    let (e, mut page) = load(&body);
    let (x, y, w, h) = video_box(&e, &mut page);
    let action = tap(&e, &mut page, x + w / 2.0, y + h / 2.0);
    assert_eq!(action, ClickAction::None);
    assert!(!paused(&e, &mut page));
}

#[test]
fn a_page_button_painted_over_ours_gets_the_click() {
    let body = format!(
        "<div style='position:relative'>{VIDEO}<div id=pb style='position:absolute;left:150px;top:50px;width:80px;height:80px;background:#c00' onclick=\"window.pbc=(window.pbc||0)+1;document.getElementById('v').play()\"></div></div>"
    );
    let (e, mut page) = load(&body);
    let (x, y, w, h) = video_box(&e, &mut page);
    let _ = tap(&e, &mut page, x + w / 2.0, y + h / 2.0);
    assert_eq!(eval(&e, &mut page, "String(window.pbc)"), "1", "the page's button got the click");
    assert!(!paused(&e, &mut page), "and started the video itself");
}

#[test]
fn an_opaque_dialog_over_the_button_gets_the_tap() {
    let body = format!("{}<div id=dlg style='position:fixed;left:0;top:0;right:0;bottom:0;background:#fff' onclick='window.dlg=1'>dialog</div>", linked());
    let (e, mut page) = load(&body);
    let (x, y, w, h) = video_box(&e, &mut page);
    let action = tap(&e, &mut page, x + w / 2.0, y + h / 2.0);
    assert_eq!(action, ClickAction::None);
    assert_eq!(eval(&e, &mut page, "String(window.dlg)"), "1", "the dialog got the tap");
    assert!(paused(&e, &mut page), "the video stays blocked");
}

#[test]
fn a_partly_covered_button_takes_the_tap_only_where_it_is_visible() {
    // The dialog covers the video up to x = 180, just left of its middle (180.5).
    let body = format!("{}<div id=dlg style='position:fixed;left:0;top:0;width:180px;bottom:0;background:#fff' onclick='window.dlg=1'>dialog</div>", linked());
    let (e, mut page) = load(&body);
    let (x, y, w, h) = video_box(&e, &mut page);
    let _ = tap(&e, &mut page, x + w / 2.0 - 12.0, y + h / 2.0);
    assert_eq!(eval(&e, &mut page, "String(window.dlg)"), "1", "on the covered half the dialog gets it");
    assert!(paused(&e, &mut page));
    let action = tap(&e, &mut page, x + w / 2.0 + 12.0, y + h / 2.0);
    assert_eq!(action, ClickAction::None, "the visible half is ours");
    assert!(!paused(&e, &mut page));
}

#[test]
fn a_small_video_is_all_button_and_a_scrolled_one_works_too() {
    let small = "<video id=v src='https://example.test/clip.mp4' autoplay muted loop style='pointer-events:none;display:block;width:30px;height:30px'></video>";
    let (e, mut page) = load(&LINKED.replace("$V", small));
    let (x, y, w, h) = video_box(&e, &mut page);
    let action = tap(&e, &mut page, x + 3.0, y + h - 3.0);
    assert_eq!(action, ClickAction::None);
    assert!(!paused(&e, &mut page));
    let _ = w;
    // Scrolled: the tap is in viewport coordinates.
    let body = format!("<div style='height:900px'>top</div>{}<div style='height:900px'></div>", linked());
    let (e, mut page) = load(&body);
    e.set_page_scroll(&mut page, 0.0, 800.0);
    settle(&e, &mut page);
    let (x, y, w, h) = video_box(&e, &mut page);
    assert!(y >= 0.0 && y + h <= 700.0, "the video is in view after scrolling ({y})");
    let action = tap(&e, &mut page, x + w / 2.0, y + h / 2.0);
    assert_eq!(action, ClickAction::None);
    assert!(!paused(&e, &mut page));
}

#[test]
fn after_the_video_starts_taps_behave_as_for_any_video() {
    let (e, mut page) = load(&linked());
    let (x, y, w, h) = video_box(&e, &mut page);
    let _ = tap(&e, &mut page, x + w / 2.0, y + h / 2.0);
    assert!(!paused(&e, &mut page));
    // The button is gone: a second tap there follows the link.
    let action = tap(&e, &mut page, x + w / 2.0, y + h / 2.0);
    assert!(matches!(action, ClickAction::Navigate { .. }), "{action:?}");
}

#[test]
fn a_blocked_video_in_a_frame_does_not_break_the_tap() {
    // A frame's video keeps the plain rule (a tap on a blocked video that is
    // not in a link starts it); the tap must not open anything or panic.
    let body = "<iframe id=f style='width:300px;height:200px;border:0' srcdoc=\"<body style='margin:0'><video src='https://example.test/clip.mp4' autoplay muted style='display:block;width:300px;height:200px'></video></body>\"></iframe>";
    let (e, mut page) = load(body);
    let up = e.click_at(&mut page, 150.0, 100.0, Default::default());
    assert!(!matches!(up.action, ClickAction::Navigate { .. }), "{:?}", up.action);
}

#[test]
fn the_engine_sees_its_own_visible_button_and_not_one_that_is_off_target() {
    use rabbithole_engine::layout::DisplayItem;
    let (e, mut page) = load(&format!("<div style='margin:0'>{VIDEO}</div>"));
    let node = page.doc.element_by_id("v").unwrap();
    let blocked = page.doc.media_ui.get(&node).map(|u| u.blocked);
    let content = page.layout.box_of(&page.doc, node).map(|b| (b.content_rect, b.rect));
    let circles: Vec<_> = page.display_list.items.iter().filter_map(|i| match i {
        DisplayItem::Rect { rect, color, radius } if color.a == 160 => Some((*rect, *radius)),
        _ => None,
    }).collect();
    let (x, y, w, h) = video_box(&e, &mut page);
    let hit = page.video_button_visible_at(node, x + w / 2.0, y + h / 2.0);
    assert!(!page.video_button_visible_at(node, x + 5.0, y + 5.0), "a corner is outside the touch target");
    assert!(hit, "blocked={blocked:?} items={} box(content,rect)={content:?} circles={circles:?} video_box={:?}", page.display_list.items.len(), (x, y, w, h));
}

/// The second kind of hero card: the page paints over the whole video (a dark
/// gradient from the bottom left that is transparent at the middle, its own small play
/// sign and the duration) inside a link, the video and its wrappers
/// click-through.
fn hero_card(extra: &str) -> String {
    let card = format!(
        "{VIDEO}<div style='position:absolute;left:0;top:0;right:0;bottom:0;pointer-events:none;background:linear-gradient(to top right,rgba(0,0,0,.85) 0%,rgba(0,0,0,0) 35%)'></div>{extra}"
    );
    LINKED.replace("$V", &card)
}

#[test]
fn a_page_gradient_that_is_transparent_at_the_button_leaves_it_ours() {
    let (e, mut page) = load(&hero_card(""));
    let (x, y, w, h) = video_box(&e, &mut page);
    let action = tap(&e, &mut page, x + w / 2.0, y + h / 2.0);
    assert_eq!(action, ClickAction::None, "the link did not open");
    assert!(!paused(&e, &mut page), "the video plays");
}

#[test]
fn a_dark_page_gradient_over_the_button_gives_the_tap_to_the_page() {
    let dark = LINKED.replace("$V", &format!("{VIDEO}<div style='position:absolute;left:0;top:0;right:0;bottom:0;pointer-events:none;background:linear-gradient(rgba(0,0,0,.8),rgba(0,0,0,.8))'></div>"));
    let (e, mut page) = load(&dark);
    let (x, y, w, h) = video_box(&e, &mut page);
    let action = tap(&e, &mut page, x + w / 2.0, y + h / 2.0);
    assert!(matches!(action, ClickAction::Navigate { .. }), "{action:?}");
    assert!(paused(&e, &mut page));
}

#[test]
fn the_pages_own_play_sign_and_duration_text_over_the_button_take_the_tap() {
    // A 24 px sign at the middle of the box and a duration label beside it.
    let extra = "<div id=sign style='position:absolute;left:168px;top:78px;width:24px;height:24px;background:#fff;pointer-events:none'></div><div style='position:absolute;left:204px;top:80px;font-size:14px;color:#fff;pointer-events:none'>0:36</div>";
    let (e, mut page) = load(&hero_card(extra));
    let (x, y, w, h) = video_box(&e, &mut page);
    // On the sign: the page's.
    let action = tap(&e, &mut page, x + w / 2.0, y + h / 2.0);
    assert!(matches!(action, ClickAction::Navigate { .. }), "{action:?}");
    assert!(paused(&e, &mut page));
    // On the label: the page's.
    let (e, mut page) = load(&hero_card(extra));
    let action = tap(&e, &mut page, x + 214.0, y + 88.0);
    assert!(matches!(action, ClickAction::Navigate { .. }), "{action:?}");
    // Beside both, still inside our target: the button is visible and ours.
    let (e, mut page) = load(&hero_card(extra));
    let action = tap(&e, &mut page, x + w / 2.0 - 20.0, y + h / 2.0 + 10.0);
    assert_eq!(action, ClickAction::None);
    assert!(!paused(&e, &mut page));
}
