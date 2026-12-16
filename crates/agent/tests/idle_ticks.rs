//! A page with nothing due is not woken every few milliseconds while the
//! agent waits for a script result, and a timer still fires on time.
use rabbithole_agent::{call, Agent, Config};
use rabbithole_engine::scripting::TICK_CALLS;
use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Server {
    address: std::net::SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Server {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if stopped.load(Ordering::Acquire) {
                    break;
                }
                let Ok(mut stream) = stream else { break };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let mut reader = BufReader::new(&mut stream);
                let mut request = String::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if request.is_empty() {
                        request = line;
                    }
                }
                let (kind, body) = if request.starts_with("GET /slow ") {
                    // A response that arrives 30 ms after the request.
                    std::thread::sleep(Duration::from_millis(30));
                    ("text/plain", "slow body")
                } else {
                    ("text/html; charset=utf-8", "<!doctype html><title>Idle fixture</title><p>Static text.</p>")
                };
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        Self { address, stop, thread: Some(thread) }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = std::net::TcpStream::connect_timeout(&self.address, Duration::from_secs(1));
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

fn eval(agent: &mut Agent, source: &str, timeout: u64) -> String {
    call(agent, "debug", &json!({"eval": source, "timeout": timeout})).unwrap().text
}

/// How late a timer of `delay` ms fired, measured inside the page.
fn lateness(agent: &mut Agent, delay: u64, timeout: u64) -> (f64, Duration) {
    let started = Instant::now();
    let result = eval(agent, &format!("new Promise(r=>{{const t=performance.now();setTimeout(()=>r('late '+(performance.now()-t-{delay})),{delay})}})"), timeout);
    let elapsed = started.elapsed();
    let late = result.split("late ").nth(1).and_then(|v| v.split(|c: char| !c.is_ascii_digit() && c != '.' && c != '-').next()?.parse().ok());
    let late = late.unwrap_or_else(|| panic!("no lateness in {result}"));
    eprintln!("{delay} ms timer: {late:.1} ms late in the page, {elapsed:?} around the call");
    (late, elapsed)
}

// Wall-clock time around a debug eval includes the tool's own work, which
// is slow under GC stress on some runners; timer lateness is measured in
// the page, and the wall clock only gets a loose sanity bound.

#[test]
fn waiting_on_an_idle_page_does_not_tick_it_every_few_milliseconds() {
    let server = Server::new();
    let mut agent = Agent::new(Config { settle_cap: Duration::from_millis(500), ..Config::default() });
    call(&mut agent, "open", &json!({"url": format!("http://{}/", server.address)})).unwrap();
    // The only deadline is the script's own 1 s timer.
    let before = TICK_CALLS.load(Ordering::Relaxed);
    let (late, elapsed) = lateness(&mut agent, 1000, 5000);
    let ticks = TICK_CALLS.load(Ordering::Relaxed) - before;
    assert!((-5.0..250.0).contains(&late), "the timer fires on time: {late} ms late");
    assert!(elapsed < Duration::from_secs(4), "{elapsed:?}");
    // About 100 with a 10 ms poll; a few with deadline-driven waiting.
    assert!(ticks < 20, "{ticks} ticks in {elapsed:?}");
}

#[test]
fn a_short_timer_still_fires_promptly_while_waiting() {
    let server = Server::new();
    let mut agent = Agent::new(Config { settle_cap: Duration::from_millis(500), ..Config::default() });
    call(&mut agent, "open", &json!({"url": format!("http://{}/", server.address)})).unwrap();
    let (late, elapsed) = lateness(&mut agent, 50, 2000);
    assert!((-5.0..150.0).contains(&late), "the timer fires on time: {late} ms late");
    assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
}

#[test]
fn a_fetch_in_flight_is_noticed_promptly_while_waiting() {
    let server = Server::new();
    let mut agent = Agent::new(Config { settle_cap: Duration::from_millis(500), ..Config::default() });
    call(&mut agent, "open", &json!({"url": format!("http://{}/", server.address)})).unwrap();
    // No timer is due while the request is in flight; the server answers after 30 ms.
    let result = eval(&mut agent, "new Promise(r=>{const t=performance.now();fetch('/slow').then(x=>x.text()).then(b=>r(b+' after '+(performance.now()-t)))})", 3000);
    let after: f64 = result.split(" after ").nth(1).and_then(|v| v.split(|c: char| !c.is_ascii_digit() && c != '.').next()?.parse().ok()).unwrap_or_else(|| panic!("{result}"));
    eprintln!("fetch with a 30 ms response: {after:.1} ms in the page");
    assert!(result.contains("slow body"), "{result}");
    assert!(after < 90.0, "the response is delivered {after} ms after the request");
}
