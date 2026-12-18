//! Content Security Policy inheritance: srcdoc and about:blank frames
//! (and blob: and data: documents) get the policies of the document that
//! created them, so `eval` stays refused inside them.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Viewport};

const VIEW: Viewport = Viewport { width: 800.0, height: 600.0 };

const PAGE: &str = "<!doctype html><script>var out = {};
function report(k, v) { out[k] = v; if (Object.keys(out).length == 4) document.title = Object.keys(out).sort().map(k => k + '=' + out[k]).join(' '); }
var blank = document.createElement('iframe');
document.body.appendChild(blank);
var r; try { blank.contentWindow.eval('1'); r = 'ran'; } catch (e) { r = 'blocked'; }
report('blank', r);
var img = blank.contentDocument.createElement('img');
img.onerror = function () { report('img', 'blocked'); };
img.onload = function () { report('img', 'loaded'); };
img.src = 'data:image/gif;base64,R0lGODlhAQABAAAAACw=';
blank.contentDocument.body.appendChild(img);
var blobUrl = URL.createObjectURL(new Blob(['<!doctype html><script>try { eval(\"1\"); parent.report(\"blob\", \"ran\"); } catch (e) { parent.report(\"blob\", \"blocked\"); }<' + '/script>'], { type: 'text/html' }));
var b = document.createElement('iframe'); b.src = blobUrl; document.body.appendChild(b);
</script><iframe srcdoc=\"<script>try { eval('1'); parent.report('srcdoc', 'ran'); } catch (e) { parent.report('srcdoc', 'blocked'); }</script>\"></iframe>";

fn serve() -> String {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", server.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in server.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                continue;
            }
            let target = line.split_whitespace().nth(1).unwrap_or_default().to_string();
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                    break;
                }
            }
            let body = if target.starts_with("/page") { PAGE } else { "" };
            let csp = "Content-Security-Policy: script-src 'unsafe-inline' blob:; img-src 'none'\r\n";
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n{csp}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    origin
}

#[test]
fn local_scheme_frames_inherit_the_creators_policies() {
    let origin = serve();
    let mut engine = Engine::new_bundled_fonts_only();
    engine.scripting = true;
    engine.loader.load_scripts = true;
    let url = Url::parse(&format!("{origin}/page")).unwrap();
    let Ok(rabbithole_engine::Loaded::Page(loaded)) = engine.loader.load_request(&rabbithole_engine::Request::get(url), VIEW) else { panic!("page load failed") };
    let mut page = engine.build_page(loaded, VIEW);
    let end = Instant::now() + Duration::from_secs(10);
    while page.doc.title().unwrap_or_default().is_empty() && Instant::now() < end {
        let _ = engine.tick(&mut page);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(page.doc.title().unwrap_or_default(), "blank=blocked blob=blocked img=blocked srcdoc=blocked");
}
