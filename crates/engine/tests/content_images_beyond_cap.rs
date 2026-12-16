//! Images shown through `content: url()` on more elements than the page load
//! fetches up front are fetched when their boxes are near the viewport.

use rabbithole_engine::layout::DisplayItem;
use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Viewport};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

const PNG: &[u8] = include_bytes!("fixtures/images/red_20x10.png");

fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            std::thread::spawn(move || {
                stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                if reader.read_line(&mut first).is_err() {
                    return;
                }
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                }
                let path = first.split_whitespace().nth(1).unwrap_or("/");
                let ok = path.starts_with("/pic-");
                let body: &[u8] = if ok { PNG } else { b"not found" };
                let _ = write!(stream, "HTTP/1.1 {} OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", if ok { 200 } else { 404 }, if ok { "image/png" } else { "text/plain" }, body.len());
                let _ = stream.write_all(body);
            });
        }
    });
    origin
}

fn images_painted(page: &rabbithole_engine::Page) -> usize {
    page.display_list.items.iter().filter(|i| matches!(i, DisplayItem::Image { .. })).count()
}

#[test]
fn content_url_images_past_the_page_load_cap_get_fetched() {
    let origin = serve();
    let mut engine = Engine::new_bundled_fonts_only();
    let count = engine.loader.max_background_images + 8;
    let mut html = String::from("<!doctype html><body style=\"margin:0\">");
    for n in 0..count {
        html.push_str(&format!("<img alt=\"\" style=\"display:block;content:url(/pic-{n}.png)\">"));
    }
    let viewport = Viewport { width: 400.0, height: 2000.0 };
    let mut page = engine.load_html(&html, Url::parse(&format!("{origin}/")).unwrap(), viewport);
    let deadline = Instant::now() + Duration::from_secs(20);
    while images_painted(&page) < count {
        assert!(Instant::now() < deadline, "only {} of {count} content images painted; in flight {}, backgrounds {}", images_painted(&page), page.images_in_flight(), page.background_images.len());
        let _ = engine.tick(&mut page);
        std::thread::sleep(Duration::from_millis(5));
    }
}
