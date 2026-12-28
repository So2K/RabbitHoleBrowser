//! The environment of a dedicated worker on its own thread: the engine's
//! network, storage and clock, without its page.
use crate::{Engine, Page};
use rabbithole_dom::{Document, NodeId};
use rabbithole_gfx::{FontContext, Rect};
use rabbithole_net::fetch::{ApiStreamResponse, FetchError};
use rabbithole_net::{EventSource, Fetcher, Initiator, Request, Response, Url, WebSocket};
use rabbithole_script::{HostEnv, IndexedDbRegistry, ServiceWorkerRegistry, WorkerThread};
use rabbithole_style::ComputedStyle;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Instant;

struct ThreadEnv {
    doc: Document,
    url: Url,
    viewport: (f32, f32),
    /// Who the page's requests are made for, and its origins as
    /// [`HostEnv`] tells them.
    client: Initiator,
    origin: String,
    identity: String,
    opaque: bool,
    storage_denied: bool,
    sandbox_flags: u32,
    fetcher: Fetcher,
    start: Instant,
    indexed_db: IndexedDbRegistry,
    local_storage: Arc<Mutex<crate::LocalStorage>>,
    /// For the Cache Storage; a worker thread has no registrations.
    service_workers: ServiceWorkerRegistry,
    fonts: Option<Rc<FontContext>>,
    log: Box<dyn Fn(&str, &str)>,
}

/// `None`: the page's workers run on its own thread (a service worker
/// of the site may answer their requests there).
pub(crate) fn thread(engine: &Engine, page: &Page) -> Option<WorkerThread> {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *OFF.get_or_init(|| std::env::var("RH_WORKER_THREADS").is_ok_and(|v| v == "0")) || engine.service_workers.active_for_site(&page.url) {
        return None;
    }
    let (url, viewport, client) = (page.url.clone(), (page.viewport.width, page.viewport.height), page.client());
    let identity = crate::frames::page_origin(page);
    let origin = crate::frames::serialize_origin(&identity);
    let (opaque, sandbox_flags, storage_denied) = (page.frame_origin_sandboxed, page.frame_sandbox_flags, crate::frames::storage_origin(page).is_none());
    let (mut fetcher, start) = (engine.loader.fetcher.clone(), engine.start);
    fetcher.local_files = crate::page_files(page.local_files);
    fetcher.timing = None;
    let (indexed_db, local_storage, caches) = (engine.indexed_db.clone(), engine.local_storage.clone(), engine.service_workers.cache_storage());
    Some(WorkerThread {
        waker: engine.worker_waker.clone(),
        env: Box::new(move |log| {
            let service_workers = ServiceWorkerRegistry::default();
            let _ = service_workers.configure_cache_storage(caches);
            Box::new(ThreadEnv { doc: Document::new(), url, viewport, client, origin, identity, opaque, storage_denied, sandbox_flags, fetcher, start, indexed_db, local_storage, service_workers, fonts: None, log })
        }),
    })
}

impl HostEnv for ThreadEnv {
    fn indexed_db_registry(&self) -> Option<IndexedDbRegistry> { Some(self.indexed_db.clone()) }
    fn service_worker_registry(&self) -> Option<ServiceWorkerRegistry> { Some(self.service_workers.clone()) }
    fn client(&mut self) -> Initiator { self.client.clone() }
    fn security_origin(&self) -> String { self.origin.clone() }
    fn origin_identity(&self) -> String { self.identity.clone() }
    fn opaque_origin(&self) -> bool { self.opaque }
    fn storage_denied(&self) -> bool { self.storage_denied }
    fn sandbox_flags(&self) -> u32 { self.sandbox_flags }
    fn doc(&mut self) -> &mut Document { &mut self.doc }
    fn document_url(&self) -> Url { self.url.clone() }
    fn base_url(&self) -> Url { self.url.clone() }
    fn mark_dom_dirty(&mut self) {}
    fn ensure_layout(&mut self) {}
    fn node_rect(&mut self, _: NodeId) -> Option<Rect> { None }
    fn computed_style(&mut self, _: NodeId) -> Option<Rc<ComputedStyle>> { None }
    fn viewport(&self) -> (f32, f32) { self.viewport }
    fn scroll(&self) -> (f32, f32) { (0.0, 0.0) }
    fn set_scroll(&mut self, _: f32, _: f32) {}
    fn fetch(&mut self, mut req: Request) -> Result<Response, String> {
        crate::scripting::stamp_client(&mut req, self.client.clone());
        if !req.url.is_http() && req.url.scheme != "data" && req.url.scheme != "file" {
            return Err(format!("unsupported scheme {}", req.url.scheme));
        }
        // Waiting for the network is not script time.
        let t = Instant::now();
        let r = self.fetcher.request(&req).map_err(|e| e.to_string());
        rabbithole_script::exclude_from_watchdog(t.elapsed());
        r
    }
    fn request_fetcher(&mut self, req: &mut Request) -> Option<Fetcher> {
        crate::scripting::stamp_client(req, self.client.clone());
        Some(self.fetcher.clone())
    }
    fn fetch_background(&mut self, mut req: Request) -> Option<Receiver<Result<Response, String>>> {
        crate::scripting::stamp_client(&mut req, self.client.clone());
        if !req.url.is_http() { return None; }
        let fetcher = self.fetcher.clone();
        let (tx, rx) = channel();
        std::thread::spawn(move || { let _ = tx.send(fetcher.request(&req).map_err(|e| e.to_string())); });
        Some(rx)
    }
    fn fetch_background_xhr(&mut self, mut req: Request) -> Option<Receiver<(Instant, Result<Response, String>)>> {
        crate::scripting::stamp_client(&mut req, self.client.clone());
        if !req.url.is_http() { return None; }
        let fetcher = self.fetcher.clone();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let result = fetcher.request(&req).map_err(|e| e.to_string());
            let _ = tx.send((Instant::now(), result));
        });
        Some(rx)
    }
    fn fetch_background_stream(&mut self, mut req: Request) -> Option<Receiver<Result<ApiStreamResponse, FetchError>>> {
        crate::scripting::stamp_client(&mut req, self.client.clone());
        req.url.is_http().then(|| self.fetcher.fetch_api_stream_async(req))
    }
    fn media_fetcher(&mut self) -> Option<Fetcher> { Some(self.fetcher.clone()) }
    fn open_websocket(&mut self, url: Url, protocols: Vec<String>) -> Option<Result<WebSocket, String>> {
        let client = self.client.clone();
        self.open_websocket_for(url, protocols, &client)
    }
    fn open_websocket_for(&mut self, url: Url, protocols: Vec<String>, client: &Initiator) -> Option<Result<WebSocket, String>> {
        Some(WebSocket::connect(&self.fetcher, &url, &protocols, client, None))
    }
    fn open_event_source(&mut self, url: Url, with_credentials: bool) -> Option<Result<EventSource, String>> {
        let client = self.client.clone();
        self.open_event_source_for(url, with_credentials, &client)
    }
    fn open_event_source_for(&mut self, url: Url, with_credentials: bool, client: &Initiator) -> Option<Result<EventSource, String>> {
        Some(EventSource::connect(&self.fetcher, &url, with_credentials, Some(&self.url), client, None))
    }
    fn navigate(&mut self, _: Url, _: bool) {}
    fn cookies(&mut self, _: &Url) -> String { String::new() }
    fn set_cookie(&mut self, _: &Url, _: &str) {}
    fn storage_get(&mut self, _: bool, _: &str) -> Option<String> { None }
    fn storage_set(&mut self, _: bool, _: &str, _: Option<&str>) {}
    fn storage_keys(&mut self, _: bool) -> Vec<String> { Vec::new() }
    fn local_storage_estimate(&mut self, origin: &str) -> (usize, usize) {
        let usage = self.local_storage.lock().unwrap_or_else(|e| e.into_inner()).usage_bytes(origin);
        (usage, crate::scripting::STORAGE_QUOTA * 2)
    }
    fn log(&mut self, level: &str, message: &str) { (self.log)(level, message); }
    fn alert(&mut self, _: &str) {}
    fn confirm(&mut self, _: &str) -> bool { false }
    fn prompt(&mut self, _: &str, _: &str) -> Option<String> { None }
    fn user_agent(&self) -> String { self.fetcher.user_agent.clone() }
    fn accept_language(&self) -> String { self.fetcher.accept_language.clone() }
    fn title_changed(&mut self, _: &str) {}
    fn now_ms(&self) -> f64 { self.start.elapsed().as_secs_f64() * 1000.0 }
    fn random_bytes(&mut self, bytes: &mut [u8]) -> std::io::Result<()> { crate::scripting::fill_random(bytes) }
    fn open_window(&mut self, _: Url, _: bool) {}
    fn focus_node(&mut self, _: Option<NodeId>) {}
    fn submit_form(&mut self, _: NodeId, _: Option<NodeId>) {}
    fn font_context(&mut self) -> Option<Rc<FontContext>> {
        Some(self.fonts.get_or_insert_with(|| Rc::new(FontContext::new())).clone())
    }
}
