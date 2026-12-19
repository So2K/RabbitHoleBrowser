//! A frame whose response has an error status shows an error page the embedder can still reach.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Viewport};

const VIEW: Viewport = Viewport { width: 800.0, height: 600.0 };

const PAGE: &str = "<!doctype html><script>var loaded = 0;</script>
<iframe id=empty404 src='/empty404' onload='loaded++'></iframe><iframe id=body503 src='/body503' onload='loaded++'></iframe>";

fn serve() -> String {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", server.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in server.incoming() {
            let Ok(mut stream) = stream else { break };
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                let path = line.split_whitespace().nth(1).unwrap_or_default().to_string();
                loop {
                    let mut h = String::new();
                    if reader.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                        break;
                    }
                }
                let (status, body) = match path.as_str() {
                    "/page" => ("200 OK", PAGE),
                    "/empty404" => ("404 Not Found", ""),
                    _ => ("503 Service Unavailable", "<!doctype html><body>down</body>"),
                };
                let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
    origin
}

#[test]
fn error_status_frames_keep_a_reachable_document() {
    let origin = serve();
    let mut engine = Engine::new_bundled_fonts_only();
    engine.scripting = true;
    engine.loader.load_scripts = true;
    let url = Url::parse(&format!("{origin}/page")).unwrap();
    let Ok(rabbithole_engine::Loaded::Page(loaded)) = engine.loader.load_request(&rabbithole_engine::Request::get(url), VIEW) else { panic!("page load failed") };
    let mut page = engine.build_page(loaded, VIEW);
    let end = Instant::now() + Duration::from_secs(10);
    while engine.eval_in_page(&mut page, "loaded").trim() != "2" && Instant::now() < end {
        let _ = engine.tick(&mut page);
        std::thread::sleep(Duration::from_millis(5));
    }
    let r = engine.eval_in_page(&mut page, "['empty404', 'body503'].map(id => { var d = document.getElementById(id).contentDocument; return id + ':' + (d === null ? 'null' : d.body.textContent); }).join(' ')");
    assert_eq!(r.trim_matches('\''), "empty404: body503:down");
}
