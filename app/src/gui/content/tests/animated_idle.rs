//! An animated picture advances by itself on an idle page (no scroll, no
//! input): in normal flow at any size, and in a fixed bar. The UI must be
//! sent frames that show different pictures.
use super::*;

// Every test takes its tab id from `unique_tab()`: the paint statistics are keyed
// by tab id for the whole process, so an id shared with another test would mix
// their counts.

const GIF: &str = "data:image/gif;base64,R0lGODlhPAAoAIAAANweHh4e3CH/C05FVFNDQVBFMi4wAwEAAAAh+QQABAAAACwAAAAAPAAoAAACMoSPqcvtD6OctNqLs968+w+G4kiW5omm6sq27gvH8kzX9o3n+s73/g8MCofEovGI1BUAACH5BAAEAAAALAAAAAA8ACgAAAIyjI+py+0Po5y02ouz3rz7D4biSJbmiabqyrbuC8fyTNf2jef6zvf+DwwKh8Si8YjUFQAAOw==";

const W: u32 = 800;
const H: u32 = 600;

fn html(body: &str) -> String {
    format!("<!doctype html><html><body style='margin:0;background:#eee'>{body}<div style='height:3000px'></div></body></html>")
}

/// A grid of points over the box (x, y, w, h).
fn grid(x: u32, y: u32, w: u32, h: u32) -> Vec<(u32, u32)> {
    let mut v = Vec::new();
    for i in 1..8 {
        for j in 1..6 {
            v.push((x + w * i / 8, y + h * j / 6));
        }
    }
    v
}

/// The colours of the page at `points`, as the UI shows frame `f`.
fn sample(f: &Frame, points: &[(u32, u32)], scale: f32) -> Vec<u32> {
    let (dw, dh) = ((W as f32 * scale) as u32, (H as f32 * scale) as u32);
    let px = shown(f, f.scroll.1, dw, dh, scale);
    points.iter().map(|&(x, y)| px[((y as f32 * scale) as u32 * dw + (x as f32 * scale) as u32) as usize]).collect()
}

/// Load `body`, let the page settle, then collect the frames sent over the
/// next 2.5 s. Returns how many distinct pictures they show at `points`.
fn distinct_pictures(tab: u64, body: &str, points: &[(u32, u32)]) -> (usize, usize) {
    distinct_pictures_at(tab, body, points, 1.0)
}

fn base64(s: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    out
}

/// The picture served over HTTP: the URL of `/a.gif`.
fn serve_gif() -> String {
    let gif = base64(GIF.trim_start_matches("data:image/gif;base64,"));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { continue };
            let gif = gif.clone();
            std::thread::spawn(move || {
                use std::io::{Read, Write};
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf);
                let head = format!("HTTP/1.1 200 OK\r\nContent-Type: image/gif\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", gif.len());
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(&gif);
            });
        }
    });
    format!("http://{addr}/a.gif")
}

fn distinct_pictures_at(tab: u64, body: &str, points: &[(u32, u32)], scale: f32) -> (usize, usize) {
    let (sink, rx) = sink();
    let h = ContentHandle::spawn(tab, 1, config(ViewSize::new(W, H, scale)), sink.clone());
    h.send(ToContent::SetActive(true));
    load(&h, &html(body));
    let Some((_, FromContent::Frame(_))) = wait_for(&rx, tab, Duration::from_secs(30), is_frame) else { panic!("first frame") };
    // Settle: the picture decodes and the page lays out again.
    let settle = Instant::now() + Duration::from_millis(1500);
    while wait_for(&rx, tab, settle.saturating_duration_since(Instant::now()), is_frame).is_some() {}
    let mut seen = std::collections::BTreeSet::new();
    let mut frames = 0;
    let end = Instant::now() + Duration::from_millis(2500);
    while let Some((_, FromContent::Frame(f))) = wait_for(&rx, tab, end.saturating_duration_since(Instant::now()), is_frame) {
        frames += 1;
        seen.insert(sample(&f, points, scale));
    }
    (seen.len(), frames)
}

#[test]
fn a_small_animated_picture_in_normal_flow_advances_on_an_idle_page() {
    let body = format!("<div style='height:100px'></div><img width=60 height=40 src='{GIF}'>");
    let (distinct, frames) = distinct_pictures(unique_tab(), &body, &grid(0, 100, 60, 40));
    assert!(distinct >= 2, "the picture never changed over {frames} frames ({distinct} distinct)");
}

#[test]
fn a_large_animated_picture_in_normal_flow_advances_on_an_idle_page() {
    let body = format!("<div style='height:100px'></div><img width=600 height=400 src='{GIF}'>");
    let (distinct, frames) = distinct_pictures(unique_tab(), &body, &grid(0, 100, 600, 400));
    assert!(distinct >= 2, "the picture never changed over {frames} frames ({distinct} distinct)");
}

#[test]
fn a_pixelated_animated_picture_in_normal_flow_advances_on_an_idle_page() {
    let body = format!("<div style='height:100px'></div><img width=600 height=400 style='image-rendering:pixelated' src='{GIF}'>");
    let (distinct, frames) = distinct_pictures(unique_tab(), &body, &grid(0, 100, 600, 400));
    assert!(distinct >= 2, "the picture never changed over {frames} frames ({distinct} distinct)");
}

/// Control: a picture in a fixed bar.
#[test]
fn an_animated_picture_in_a_fixed_bar_advances_on_an_idle_page() {
    let body = format!("<div style='position:fixed;top:0;left:0;width:800px;height:60px;background:#336'><img width=60 height=40 src='{GIF}'></div>");
    let (distinct, frames) = distinct_pictures(unique_tab(), &body, &grid(0, 0, 60, 40));
    assert!(distinct >= 2, "the picture never changed over {frames} frames ({distinct} distinct)");
}

/// A phone: device pixel ratio 2.75.
#[test]
fn animated_pictures_in_normal_flow_advance_on_an_idle_page_at_a_phone_scale() {
    let small = format!("<div style='height:100px'></div><img width=60 height=40 src='{GIF}'>");
    let (distinct, frames) = distinct_pictures_at(unique_tab(), &small, &grid(0, 100, 60, 40), 2.75);
    assert!(distinct >= 2, "small: the picture never changed over {frames} frames ({distinct} distinct)");
    let large = format!("<div style='height:100px'></div><img width=600 height=400 src='{GIF}'>");
    let (distinct, frames) = distinct_pictures_at(unique_tab(), &large, &grid(0, 100, 600, 400), 2.75);
    assert!(distinct >= 2, "large: the picture never changed over {frames} frames ({distinct} distinct)");
}

/// A fixed bar next to a body picture: only the bar's picture used to move.
#[test]
fn a_body_picture_advances_next_to_a_fixed_bar_picture() {
    let body = format!("<div style='position:fixed;top:0;left:0;width:800px;height:60px;background:#336'><img width=60 height=40 src='{GIF}'></div><div style='height:100px'></div><img width=300 height=200 src='{GIF}'>");
    let (distinct, frames) = distinct_pictures_at(unique_tab(), &body, &grid(0, 100, 300, 200), 2.75);
    assert!(distinct >= 2, "the body picture never changed over {frames} frames ({distinct} distinct)");
}

/// The picture comes over the network, as on a real page.
#[test]
fn animated_pictures_from_the_network_advance_on_an_idle_page() {
    let url = serve_gif();
    for (tab, scale, w, h) in [(unique_tab(), 1.0f32, 60u32, 40u32), (unique_tab(), 1.0, 600, 400), (unique_tab(), 2.75, 96, 64), (unique_tab(), 2.75, 600, 400)] {
        let body = format!("<div style='height:100px'></div><img width={w} height={h} src='{url}'>");
        let (distinct, frames) = distinct_pictures_at(tab, &body, &grid(0, 100, w, h), scale);
        assert!(distinct >= 2, "{w}x{h} at {scale}: the picture never changed over {frames} frames ({distinct} distinct)");
    }
}

#[test]
fn a_network_picture_in_the_body_advances_next_to_one_in_a_fixed_bar() {
    let url = serve_gif();
    let body = format!("<div style='position:fixed;top:0;left:0;width:800px;height:60px;background:#336'><img width=60 height=40 src='{url}?bar'></div><div style='height:100px'></div><img width=300 height=200 src='{url}?body'>");
    let (distinct, frames) = distinct_pictures_at(unique_tab(), &body, &grid(0, 100, 300, 200), 2.75);
    assert!(distinct >= 2, "the body picture never changed over {frames} frames ({distinct} distinct)");
}

/// Scroll the picture out of view and back: it must animate again.
#[test]
fn an_animated_picture_animates_again_after_scrolling_away_and_back() {
    for (tab, bar) in [(unique_tab(), false), (unique_tab(), true)] {
        let (sink, rx) = sink();
        let h = spawn(tab, &sink);
        let fixed = if bar { format!("<div style='position:fixed;top:0;left:0;width:800px;height:60px;background:#336'><img width=60 height=40 src='{GIF}'></div>") } else { String::new() };
        load(&h, &html(&format!("{fixed}<div style='height:100px'></div><img width=60 height=40 src='{GIF}'>")));
        let Some((_, FromContent::Frame(_))) = wait_for(&rx, tab, Duration::from_secs(30), is_frame) else { panic!("first frame") };
        let settle = |ms: u64| {
            let end = Instant::now() + Duration::from_millis(ms);
            while wait_for(&rx, tab, end.saturating_duration_since(Instant::now()), is_frame).is_some() {}
        };
        settle(1500);
        h.send(ToContent::Scroll { x: 0.0, y: 2000.0 });
        settle(1500);
        h.send(ToContent::Scroll { x: 0.0, y: 0.0 });
        settle(1500);
        let points = grid(0, if bar { 0 } else { 100 }, 60, 40);
        let mut seen = std::collections::BTreeSet::new();
        let mut frames = 0;
        let end = Instant::now() + Duration::from_millis(2500);
        while let Some((_, FromContent::Frame(f))) = wait_for(&rx, tab, end.saturating_duration_since(Instant::now()), is_frame) {
            if f.scroll.1 != 0.0 { continue; }
            frames += 1;
            seen.insert(sample(&f, &points, 1.0));
        }
        assert!(seen.len() >= 2, "bar={bar}: the picture never changed over {frames} frames after scrolling away and back");
    }
}

/// A picture in a fixed or sticky bar keeps animating while the page is
/// scrolled down (its document position is far from the viewport).
#[test]
fn pictures_in_fixed_and_sticky_bars_keep_animating_while_scrolled() {
    for (tab, bar_style) in [(unique_tab(), "position:fixed;top:0;left:0"), (unique_tab(), "position:sticky;top:0")] {
        let (sink, rx) = sink();
        let h = spawn(tab, &sink);
        let bar = format!("<div style='{bar_style};width:800px;height:60px;background:#336'><img width=60 height=40 src='{GIF}'></div>");
        load(&h, &html(&bar));
        let Some((_, FromContent::Frame(_))) = wait_for(&rx, tab, Duration::from_secs(30), is_frame) else { panic!("first frame") };
        let settle = |ms: u64| {
            let end = Instant::now() + Duration::from_millis(ms);
            while wait_for(&rx, tab, end.saturating_duration_since(Instant::now()), is_frame).is_some() {}
        };
        settle(1500);
        h.send(ToContent::Scroll { x: 0.0, y: 2000.0 });
        settle(1500);
        let points = grid(0, 0, 60, 40);
        let mut seen = std::collections::BTreeSet::new();
        let mut frames = 0;
        let end = Instant::now() + Duration::from_millis(2500);
        while let Some((_, FromContent::Frame(f))) = wait_for(&rx, tab, end.saturating_duration_since(Instant::now()), is_frame) {
            frames += 1;
            seen.insert(sample(&f, &points, 1.0));
        }
        assert!(seen.len() >= 2, "{bar_style}: the picture never changed over {frames} frames while the page was scrolled");
    }
}
