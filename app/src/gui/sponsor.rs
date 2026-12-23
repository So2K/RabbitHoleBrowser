//! Skipping sponsored parts of YouTube videos with the segments people
//! submit to SponsorBlock (<https://sponsor.ajay.app>, data CC BY-NC-SA 4.0).
//! See docs/sponsorblock.md.
//!
//! The browser process asks for the segments, never the page: the server is
//! told the first five hex digits of the video id's SHA-256, answers with
//! every video that shares them, and the right one is picked here. No
//! cookies go along and nothing is reported back. The page gets the times
//! and a small script (`sponsor.js`) that seeks past them.

use super::*;
use rabbithole_net::Fetcher;

const API: &str = "https://sponsor.ajay.app/api/skipSegments/";
/// Hex digits of the hash that are sent (what the API recommends).
const PREFIX: usize = 5;
/// More than any real video has; the rest of a longer answer is dropped.
const MAX_SEGMENTS: usize = 200;
const SCRIPT: &str = include_str!("sponsor.js");

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Segment {
    start: f64,
    end: f64,
    /// Length of the video when the segment was made (0: unknown).
    length: f64,
    category: &'static str,
}

/// The id of the YouTube video whose page `url` is.
pub(crate) fn video_id(url: &Url) -> Option<String> {
    if url.scheme != "https" || !matches!(url.host.as_str(), "www.youtube.com" | "youtube.com" | "m.youtube.com" | "music.youtube.com") {
        return None;
    }
    let id = if url.path == "/watch" {
        url.query.as_deref()?.split('&').find_map(|p| p.strip_prefix("v="))?
    } else {
        let mut parts = url.path.trim_start_matches('/').split('/');
        if !matches!(parts.next()?, "shorts" | "live" | "embed") { return None; }
        parts.next()?
    };
    (id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))).then(|| id.to_string())
}

fn categories(extras: bool) -> &'static [&'static str] {
    if extras { &["sponsor", "selfpromo", "interaction"] } else { &["sponsor"] }
}

fn request_url(id: &str, extras: bool) -> String {
    let hash = rabbithole_engine::script::sha256_hex(id.as_bytes());
    let list = categories(extras).iter().map(|c| format!("%22{c}%22")).collect::<Vec<_>>().join(",");
    format!("{API}{}?categories=%5B{list}%5D&actionTypes=%5B%22skip%22%5D", &hash[..PREFIX])
}

/// The usable segments of video `id` in an answer, in order of time.
fn parse(body: &[u8], id: &str, extras: bool) -> Vec<Segment> {
    let Ok(serde_json::Value::Array(videos)) = serde_json::from_slice(body) else { return Vec::new() };
    let mut out: Vec<Segment> = videos.iter()
        .filter(|v| v["videoID"].as_str() == Some(id))
        .filter_map(|v| v["segments"].as_array())
        .flatten()
        .filter_map(|s| {
            if s["actionType"].as_str() != Some("skip") { return None; }
            let category = categories(extras).iter().copied().find(|c| s["category"].as_str() == Some(c))?;
            let (start, end) = (s["segment"][0].as_f64()?, s["segment"][1].as_f64()?);
            (start >= 0.0 && end - start >= 0.5 && end < 1e6)
                .then(|| Segment { start, end, length: s["videoDuration"].as_f64().unwrap_or(0.0).max(0.0), category })
        })
        .take(MAX_SEGMENTS)
        .collect();
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    out
}

/// What the page runs. Only checked ids, numbers and fixed words go in.
fn script(id: &str, segments: &[Segment], animate: bool) -> String {
    let list: Vec<String> = segments.iter()
        .map(|s| format!("{{start:{},end:{},length:{},category:'{}'}}", s.start, s.end, s.length, s.category))
        .collect();
    format!("{}('{id}',[{}],{animate});", SCRIPT.trim_end(), list.join(","))
}

/// Ask for the segments of `id`. Blocking. Err: no answer (try again later).
fn fetch(mut fetcher: Fetcher, id: &str, extras: bool) -> Result<Vec<Segment>, String> {
    fetcher.cookies = None;
    fetcher.user_agent = format!("RabbitHole/{}", env!("CARGO_PKG_VERSION"));
    fetcher.timeout = Duration::from_secs(15);
    fetcher.max_body = 4 << 20;
    let url = Url::parse(&request_url(id, extras)).ok_or("bad URL")?;
    let r = fetcher.fetch(&url).map_err(|e| e.to_string())?;
    match r.status {
        200 => Ok(parse(&r.body, id, extras)),
        404 => Ok(Vec::new()),
        s => Err(format!("HTTP {s}")),
    }
}

impl App {
    /// The tab shows another address: get the segments when it is a video
    /// they were not asked for yet.
    pub(crate) fn note_video(&mut self, idx: usize) {
        let on = self.settings.skip_sponsors && self.settings.javascript;
        let Some(tab) = self.tabs.get_mut(idx) else { return };
        let id = tab.current_url.as_ref().filter(|_| on).and_then(video_id);
        if tab.video == id { return; }
        tab.video = id.clone();
        let Some(id) = id else { return };
        let (proxy, tasks) = (self.proxy.clone(), self.tasks.clone());
        let (tab_id, document) = (tab.id, tab.document);
        let (fetcher, extras) = (self.engine.loader.fetcher.clone(), self.settings.skip_promotion);
        let _ = std::thread::Builder::new().name("sponsor-segments".into()).spawn(move || {
            let result = fetch(fetcher, &id, extras);
            let task: Task = Box::new(move |app: &mut App| {
                let animate = app.settings.animations;
                let wanted = app.settings.skip_sponsors && app.settings.skip_promotion == extras;
                let Some(tab) = app.tabs.iter_mut().find(|t| t.id == tab_id) else { return };
                if !wanted || tab.document != document || tab.video.as_deref() != Some(id.as_str()) { return; }
                match result {
                    Ok(segments) if segments.is_empty() => {}
                    Ok(segments) => tab.send(ToContent::Helper(script(&id, &segments, animate))),
                    Err(e) => {
                        crash::event(format_args!("sponsor segments: {e}"));
                        tab.video = None;
                    }
                }
            });
            if let Some(p) = proxy {
                let _ = p.send_event(UserEvent::Task(task));
            } else if let Some(t) = tasks {
                let _ = t.send(task);
            }
        });
    }

    /// The setting changed: apply it to the videos open now.
    pub(crate) fn refresh_videos(&mut self) {
        for idx in 0..self.tabs.len() {
            if let Some(id) = self.tabs[idx].video.take() {
                self.tabs[idx].send(ToContent::Helper(script(&id, &[], false)));
            }
            self.note_video(idx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(url: &str) -> Option<String> { video_id(&Url::parse(url).unwrap()) }

    #[test]
    fn video_pages() {
        for u in ["https://www.youtube.com/watch?v=ktxInBPfwwc", "https://m.youtube.com/watch?app=x&v=ktxInBPfwwc&t=5s#a",
            "https://www.youtube.com/shorts/ktxInBPfwwc", "https://www.youtube.com/live/ktxInBPfwwc?x=1", "https://music.youtube.com/watch?v=ktxInBPfwwc&list=q"] {
            assert_eq!(id(u).as_deref(), Some("ktxInBPfwwc"), "{u}");
        }
        for u in ["https://www.youtube.com/", "https://www.youtube.com/watch?v=short", "https://www.youtube.com/watch?v='+alert(1)+'",
            "https://youtube.com.evil.test/watch?v=ktxInBPfwwc", "https://www.youtube.com/@ktxInBPfwwc", "http://www.youtube.com/watch?v=ktxInBPfwwc",
            "https://example.test/watch?v=ktxInBPfwwc"] {
            assert_eq!(id(u), None, "{u}");
        }
    }

    #[test]
    fn only_a_hash_prefix_is_sent() {
        let u = request_url("ktxInBPfwwc", false);
        assert!(!u.contains("ktxInBPfwwc"));
        assert_eq!(u, format!("{API}{}?categories=%5B%22sponsor%22%5D&actionTypes=%5B%22skip%22%5D", &rabbithole_engine::script::sha256_hex(b"ktxInBPfwwc")[..5]));
        assert!(rabbithole_engine::script::sha256_hex(b"abc").starts_with("ba7816bf"));
    }

    #[test]
    fn answers_are_filtered() {
        let seg = |c: &str, a: &str, s: &str| format!(r#"{{"category":"{c}","actionType":"{a}","segment":{s},"UUID":"u","videoDuration":100.5,"locked":0,"votes":1,"description":"'"}}"#);
        let body = format!(r#"[{{"videoID":"aaaaaaaaaaa","segments":[{}]}},{{"videoID":"bbbbbbbbbbb","segments":[{},{},{},{},{},{},{}]}}]"#,
            seg("sponsor", "skip", "[1,2]"),
            seg("sponsor", "skip", "[50.5,60]"), seg("selfpromo", "skip", "[10,20]"), seg("sponsor", "mute", "[3,9]"),
            seg("sponsor", "skip", "[9,3]"), seg("sponsor", "skip", "[4]"), seg("x');alert(1)//", "skip", "[1,9]"), seg("sponsor", "skip", "[0,7]"));
        let got = parse(body.as_bytes(), "bbbbbbbbbbb", true);
        assert_eq!(got.iter().map(|s| (s.start, s.end, s.category)).collect::<Vec<_>>(), [(0.0, 7.0, "sponsor"), (10.0, 20.0, "selfpromo"), (50.5, 60.0, "sponsor")]);
        assert_eq!(parse(body.as_bytes(), "bbbbbbbbbbb", false).len(), 2);
        assert!(parse(body.as_bytes(), "ccccccccccc", true).is_empty());
        assert!(parse(b"Not Found", "bbbbbbbbbbb", true).is_empty());
        assert!(script("bbbbbbbbbbb", &got, true).ends_with("('bbbbbbbbbbb',[{start:0,end:7,length:100.5,category:'sponsor'},{start:10,end:20,length:100.5,category:'selfpromo'},{start:50.5,end:60,length:100.5,category:'sponsor'}],true);"));
    }
}
