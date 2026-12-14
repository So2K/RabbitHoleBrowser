//! Script requests held open by the server (long polls) must outlive the
//! plain request timeout, still honour `xhr.timeout`, and fail only after
//! the idle timeout.
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};
use rabbithole_engine::{Engine, Page, Viewport};

/// `/page` serves `html`; `/poll` sends its head after `silence`, then "done".
fn serve(html: &'static str, silence: Duration) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        while let Ok((mut socket, _)) = listener.accept() {
            std::thread::spawn(move || {
                let mut reader = BufReader::new(socket.try_clone().unwrap());
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 { return; }
                loop {
                    let mut h = String::new();
                    if reader.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() { break; }
                }
                let (ctype, body) = if line.contains("/poll") {
                    std::thread::sleep(silence);
                    ("text/plain", "done")
                } else {
                    ("text/html", html)
                };
                let _ = write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
    origin
}

fn engine(timeout: Duration, idle: Duration) -> Engine {
    let mut engine = Engine::new_bundled_fonts_only();
    engine.scripting = true;
    engine.loader.load_scripts = true;
    engine.loader.fetcher.timeout = timeout;
    engine.loader.fetcher.idle_timeout = idle;
    engine
}

fn wait(engine: &Engine, page: &mut Page, condition: &str, limit: Duration) {
    let end = Instant::now() + limit;
    while Instant::now() < end {
        if engine.eval_in_page(page, condition) == "true" { return; }
        engine.tick(page);
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("condition did not settle: {condition}; console={:?}", page.take_console());
}

const VP: Viewport = Viewport { width: 320.0, height: 240.0 };

#[test]
fn fetch_and_xhr_survive_a_silence_longer_than_the_plain_timeout() {
    let html = "<!doctype html><script>var f=null,x=null;\
        fetch('/poll').then(r=>r.text()).then(t=>f=t,e=>f='err');\
        var r=new XMLHttpRequest();r.open('GET','/poll');r.onload=()=>x=r.responseText;r.onerror=()=>x='err';r.send();</script>";
    let origin = serve(html, Duration::from_millis(1800));
    let mut engine = engine(Duration::from_millis(500), Duration::from_secs(10));
    let mut page = engine.load(&format!("{origin}/page"), VP).unwrap();
    wait(&engine, &mut page, "f==='done' && x==='done'", Duration::from_secs(8));
}

#[test]
fn fetch_and_xhr_fail_once_the_idle_timeout_passes() {
    let html = "<!doctype html><script>var f=null,x=null;\
        fetch('/poll').then(r=>r.text()).then(t=>f=t,e=>f='err');\
        var r=new XMLHttpRequest();r.open('GET','/poll');r.onload=()=>x=r.responseText;r.onerror=()=>x='err';r.send();</script>";
    let origin = serve(html, Duration::from_secs(4));
    let mut engine = engine(Duration::from_millis(300), Duration::from_millis(900));
    let mut page = engine.load(&format!("{origin}/page"), VP).unwrap();
    wait(&engine, &mut page, "f==='err' && x==='err'", Duration::from_secs(3));
}

#[test]
fn xhr_timeout_still_fires_before_the_idle_timeout() {
    let html = "<!doctype html><script>var t=null;\
        var r=new XMLHttpRequest();r.open('GET','/poll');r.timeout=400;r.ontimeout=()=>t='timeout';r.onload=()=>t='load';r.send();</script>";
    let origin = serve(html, Duration::from_secs(3));
    let mut engine = engine(Duration::from_millis(300), Duration::from_secs(10));
    let mut page = engine.load(&format!("{origin}/page"), VP).unwrap();
    let started = Instant::now();
    wait(&engine, &mut page, "t==='timeout'", Duration::from_secs(2));
    assert!(started.elapsed() < Duration::from_millis(2500));
}
