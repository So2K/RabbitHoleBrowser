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
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                }
                let html = "<!doctype html><title>Idle fixture</title><p>Static text.</p>";
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", html.len(), html);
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

#[test]
fn waiting_on_an_idle_page_does_not_tick_it_every_few_milliseconds() {
    let server = Server::new();
    let mut agent = Agent::new(Config { settle_cap: Duration::from_millis(500), ..Config::default() });
    call(&mut agent, "open", &json!({"url": format!("http://{}/", server.address)})).unwrap();
    // The only deadline is the script's own 1 s timer.
    let before = TICK_CALLS.load(Ordering::Relaxed);
    let started = Instant::now();
    let result = eval(&mut agent, "new Promise(r=>setTimeout(()=>r('fired'),1000))", 5000);
    let elapsed = started.elapsed();
    let ticks = TICK_CALLS.load(Ordering::Relaxed) - before;
    assert!(result.contains("fired"), "{result}");
    assert!(elapsed >= Duration::from_millis(990) && elapsed < Duration::from_millis(1400), "the timer fires on time: {elapsed:?}");
    // About 100 with a 10 ms poll; a few with deadline-driven waiting.
    assert!(ticks < 20, "{ticks} ticks in {elapsed:?}");
}

#[test]
fn a_short_timer_still_fires_promptly_while_waiting() {
    let server = Server::new();
    let mut agent = Agent::new(Config { settle_cap: Duration::from_millis(500), ..Config::default() });
    call(&mut agent, "open", &json!({"url": format!("http://{}/", server.address)})).unwrap();
    let started = Instant::now();
    let result = eval(&mut agent, "new Promise(r=>{const t=performance.now();setTimeout(()=>r('late '+Math.round(performance.now()-t)),50)})", 2000);
    assert!(result.contains("late "), "{result}");
    assert!(started.elapsed() < Duration::from_millis(400), "{:?}", started.elapsed());
}
