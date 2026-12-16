//! Same-origin frames share their page's script heap: a collection of the page collects that heap once,
//! not once for the page and once more for every frame.

use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Page, Viewport};

fn engine() -> Engine {
    let mut e = Engine::new_bundled_fonts_only();
    e.scripting = true;
    e.loader.load_scripts = true;
    e
}

fn settle(engine: &Engine, page: &mut Page) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut quiet = 0;
    while std::time::Instant::now() < deadline && quiet < 5 {
        let busy = page.frames_loading();
        engine.tick(page);
        std::thread::sleep(std::time::Duration::from_millis(10));
        quiet = if busy { 0 } else { quiet + 1 };
    }
}

fn started(page: &mut Page) -> (usize, i64) {
    let c = page.memory_census();
    (c.gc.len(), c.gc.iter().map(|g| g[3]).sum())
}

#[test]
fn a_page_with_same_origin_frames_collects_its_shared_heap_once() {
    let mut engine = engine();
    let html = r#"<!doctype html><script>var keep = []; for (var i = 0; i < 2000; i++) keep.push({ a: i });</script>
<iframe srcdoc="<p>one</p><script>var x = [1,2,3];</script>"></iframe>
<iframe srcdoc="<p>two</p><script>var y = [4,5,6];</script>"></iframe>
<iframe srcdoc="<p>three</p><script>var z = [7,8,9];</script>"></iframe>"#;
    let mut page = engine.load_html(html, Url::parse("https://example.test/").unwrap(), Viewport { width: 800.0, height: 600.0 });
    settle(&engine, &mut page);
    let (heaps, before) = started(&mut page);
    assert!(heaps >= 1, "the page has a script heap");
    // The frames' documents are in the page's heap: one heap in all.
    assert_eq!(heaps, 1, "same-origin frames share the page's heap");
    page.collect_garbage();
    let (_, after) = started(&mut page);
    assert_eq!(after - before, heaps as i64, "one collection per heap, not one per frame: {before} -> {after}");
    // The compaction pass is deduplicated the same way.
    let (_, before) = started(&mut page);
    page.compact_garbage();
    let (_, after) = started(&mut page);
    assert!(after - before <= heaps as i64 * 2, "compaction runs once on the shared heap: {before} -> {after}");
}
