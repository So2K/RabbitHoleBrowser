//! A worker's script heap is listed in the memory report, counted once, and
//! freed when the worker ends (terminate, close) or its page goes away.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use rabbithole_engine::net::Url;
use rabbithole_engine::{teardown_finish, Engine, Page, Viewport, LIVE_REALMS};

const VIEW: Viewport = Viewport { width: 800.0, height: 600.0 };

/// The tests share the process-wide realm counter.
static SERIAL: Mutex<()> = Mutex::new(());

const KEEP: &str = "var keep = [];
for (var i = 0; i < 40000; i++) keep.push({ a: i, b: [i] });
postMessage('ready');";

const CLOSE: &str = "var keep = [];
for (var i = 0; i < 40000; i++) keep.push({ a: i, b: [i] });
postMessage('ready');
close();";

const PAGE: &str = "<!doctype html><script>
var w = new Worker('/w');
w.onmessage = function (e) { document.title = e.data; };
</script>";

const PAGE_TERMINATE: &str = "<!doctype html><script>
var w = new Worker('/w');
w.onmessage = function (e) { w.terminate(); document.title = 'terminated'; };
</script>";

const PAGE_CLOSE: &str = "<!doctype html><script>
var w = new Worker('/wclose');
w.onmessage = function (e) { document.title = e.data; };
</script>";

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
                let (ct, body) = match path.as_str() {
                    "/page" => ("text/html", PAGE),
                    "/terminate" => ("text/html", PAGE_TERMINATE),
                    "/close" => ("text/html", PAGE_CLOSE),
                    "/w" => ("text/javascript", KEEP),
                    "/wclose" => ("text/javascript", CLOSE),
                    _ => ("text/plain", ""),
                };
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
    origin
}

fn open(engine: &mut Engine, origin: &str, path: &str) -> Page {
    let url = Url::parse(&format!("{origin}{path}")).unwrap();
    let Ok(rabbithole_engine::Loaded::Page(loaded)) = engine.loader.load_request(&rabbithole_engine::Request::get(url), VIEW) else { panic!("page load failed") };
    engine.build_page(loaded, VIEW)
}

fn tick_until(engine: &mut Engine, page: &mut Page, what: &str, done: &dyn Fn(&Page) -> bool) {
    let end = Instant::now() + Duration::from_secs(15);
    while !done(page) && Instant::now() < end {
        let _ = engine.tick(page);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(done(page), "timed out waiting for {what}");
}

fn title(page: &Page) -> String {
    page.doc.title().unwrap_or_default()
}

fn new_engine() -> Engine {
    let mut engine = Engine::new_bundled_fonts_only();
    engine.scripting = true;
    engine.loader.load_scripts = true;
    engine
}

fn report(engine: &Engine, page: &mut Page) -> serde_json::Value {
    engine.memory_json(&mut [("tab".to_string(), page)], false)
}

fn worker_heaps(report: &serde_json::Value) -> Vec<serde_json::Value> {
    report["tabs"][0]["js"].as_array().unwrap().iter().filter(|h| h["realm"].as_str().unwrap_or("").contains("worker")).cloned().collect()
}

fn realms() -> usize {
    LIVE_REALMS.load(std::sync::atomic::Ordering::Relaxed)
}

fn nothing_parked() -> bool {
    teardown_finish();
    rabbithole_engine::script::js::heap::teardown_table_bytes() == (0, 0)
}

#[test]
fn worker_heap_is_listed_in_the_memory_report_and_counted_once() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let origin = serve();
    let mut engine = new_engine();
    let mut page = open(&mut engine, &origin, "/page");
    tick_until(&mut engine, &mut page, "the worker's message", &|p| title(p) == "ready");
    let r = report(&engine, &mut page);
    let workers = worker_heaps(&r);
    assert_eq!(workers.len(), 1, "one worker heap in the report: {r}");
    let w = &workers[0];
    assert!(w["live_objects"].as_u64().unwrap() >= 40_000, "the worker's objects are counted: {w}");
    assert!(w["object_table_bytes"].as_u64().unwrap() > 0 && w["accounted_bytes"].as_u64().unwrap() > 0);
    // Counted once: the tab's JS total is the sum of its heaps, and the
    // process' live-object count is the sum of their live objects.
    let heaps = r["tabs"][0]["js"].as_array().unwrap();
    let accounted: u64 = heaps.iter().map(|h| h["accounted_bytes"].as_u64().unwrap()).sum();
    assert_eq!(r["tabs"][0]["js_accounted_bytes"].as_u64().unwrap(), accounted);
    let live: u64 = heaps.iter().map(|h| h["live_objects"].as_u64().unwrap()).sum();
    assert_eq!(r["process"]["js_live_objects"].as_u64().unwrap(), live);
    // The page's totals include the worker's heap.
    assert!(r["totals"]["accounted_bytes"].as_u64().unwrap() >= w["accounted_bytes"].as_u64().unwrap());
    drop(page);
    assert!(nothing_parked());
}

#[test]
fn terminated_worker_heap_is_dropped() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let origin = serve();
    let mut engine = new_engine();
    let base = realms();
    let mut page = open(&mut engine, &origin, "/terminate");
    tick_until(&mut engine, &mut page, "terminate", &|p| title(p) == "terminated");
    for _ in 0..40 {
        let _ = engine.tick(&mut page);
        std::thread::sleep(Duration::from_millis(5));
    }
    let r = report(&engine, &mut page);
    assert!(worker_heaps(&r).is_empty(), "a terminated worker is not in the report: {r}");
    assert_eq!(realms(), base + 1, "only the page's realm is left after terminate()");
    assert!(nothing_parked(), "the worker's heap is freed after terminate()");
    drop(page);
    assert!(nothing_parked());
    assert_eq!(realms(), base);
}

#[test]
fn worker_that_closes_itself_is_dropped() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let origin = serve();
    let mut engine = new_engine();
    let base = realms();
    let mut page = open(&mut engine, &origin, "/close");
    tick_until(&mut engine, &mut page, "the worker's message", &|p| title(p) == "ready");
    for _ in 0..40 {
        let _ = engine.tick(&mut page);
        std::thread::sleep(Duration::from_millis(5));
    }
    let r = report(&engine, &mut page);
    assert!(worker_heaps(&r).is_empty(), "a worker that closed itself is not in the report: {r}");
    assert_eq!(realms(), base + 1, "only the page's realm is left after close()");
    assert!(nothing_parked(), "the worker's heap is freed after close()");
    drop(page);
    assert!(nothing_parked());
    assert_eq!(realms(), base);
}

#[test]
fn worker_heap_goes_with_its_page() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let origin = serve();
    let mut engine = new_engine();
    let base = realms();
    let mut page = open(&mut engine, &origin, "/page");
    tick_until(&mut engine, &mut page, "the worker's message", &|p| title(p) == "ready");
    assert_eq!(realms(), base + 2, "the page's realm and the worker's");
    // Navigating away drops the old page.
    drop(page);
    assert!(nothing_parked(), "the worker's heap is freed with its page");
    assert_eq!(realms(), base, "no realm of the page or its worker is left");
}
