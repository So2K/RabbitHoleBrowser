//! Tiled versus whole paint over a corpus (the golden check of the tile
//! rasterizer, for directories too big for a test).
//!
//! ```text
//! tile_golden [--wpt DIR] --list FILE [--start N] [--count N] [--stride N]
//!             [--scales 1,2.625] [--max-height PX] [--out CSV] [--timeout SECS]
//! tile_golden --dir DIR [...]        (every .html file of a local directory)
//! ```
//!
//! `--list` names pages relative to the WPT checkout (`$RH_WPT_DIR`, default
//! `/mnt/hdd5tb/rabbithole/suites/wpt`), one per line; the first tab-separated
//! field is the path, so a reftest result TSV works. Each page is loaded at
//! 800x600 and compared at every scale; one CSV row per page and scale
//! (index, path, scale, size, tiles, differing pixels, max channel delta,
//! bounds, item kinds). A page that takes longer than `--timeout` ends the
//! process after writing its row (restart with `--start`).

use rabbithole_engine::reftest;
use rabbithole_engine::tile_golden::compare_page_default;
use rabbithole_engine::Viewport;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut wpt = std::env::var("RH_WPT_DIR").unwrap_or_else(|_| "/mnt/hdd5tb/rabbithole/suites/wpt".into());
    let (mut list, mut dir, mut out) = (None::<String>, None::<String>, None::<String>);
    let (mut start, mut count, mut stride) = (0usize, usize::MAX, 1usize);
    let mut scales = vec![1.0f32, 2.625];
    let mut max_height = 600.0f32;
    let mut timeout = 90u64;
    let mut i = 1;
    while i < args.len() {
        let next = |i: usize| args.get(i + 1).cloned().unwrap_or_default();
        match args[i].as_str() {
            "--wpt" => wpt = next(i),
            "--list" => list = Some(next(i)),
            "--dir" => dir = Some(next(i)),
            "--out" => out = Some(next(i)),
            "--start" => start = next(i).parse().unwrap_or(0),
            "--count" => count = next(i).parse().unwrap_or(usize::MAX),
            "--stride" => stride = next(i).parse::<usize>().unwrap_or(1).max(1),
            "--max-height" => max_height = next(i).parse().unwrap_or(600.0),
            "--timeout" => timeout = next(i).parse().unwrap_or(90),
            "--scales" => scales = next(i).split(',').filter_map(|s| s.parse().ok()).collect(),
            other => {
                eprintln!("unknown argument {other}");
                std::process::exit(2);
            }
        }
        i += 2;
    }
    let root = PathBuf::from(&wpt);
    // (index, label, url)
    let mut pages: Vec<(usize, String, String)> = Vec::new();
    let mut base = String::new();
    if let Some(d) = &dir {
        let mut files: Vec<PathBuf> = std::fs::read_dir(d).expect("dir").flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "html")).collect();
        files.sort();
        for (n, f) in files.iter().enumerate() {
            pages.push((n, f.file_name().unwrap().to_string_lossy().into_owned(), format!("file://{}", f.to_string_lossy())));
        }
    } else if let Some(l) = &list {
        base = reftest::serve_dir(root.clone()).expect("serve");
        let text = std::fs::read_to_string(l).expect("list");
        for (n, line) in text.lines().enumerate() {
            let path = line.split('\t').next().unwrap_or("").trim();
            if !path.is_empty() {
                pages.push((n, path.to_string(), format!("{base}{path}")));
            }
        }
    } else {
        eprintln!("--list or --dir needed");
        std::process::exit(2);
    }
    let mut sink: Box<dyn Write + Send> = match &out {
        Some(p) => Box::new(std::fs::OpenOptions::new().create(true).append(true).open(p).expect("out")),
        None => Box::new(std::io::stdout()),
    };
    let progress: Arc<Mutex<(Instant, String)>> = Arc::new(Mutex::new((Instant::now(), String::new())));
    {
        let progress = progress.clone();
        let out = out.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(1));
            let (since, label) = progress.lock().unwrap().clone();
            if !label.is_empty() && since.elapsed() > Duration::from_secs(timeout) {
                let line = format!("{label}\tHANG\t\t\t\t\t\t\t\n");
                match &out {
                    Some(p) => {
                        let _ = std::fs::OpenOptions::new().append(true).open(p).and_then(|mut f| f.write_all(line.as_bytes()));
                    }
                    None => print!("{line}"),
                }
                std::process::exit(3);
            }
        });
    }
    let mut engine = reftest::test_engine(&root);
    let mut done = 0usize;
    for (n, (idx, path, url)) in pages.iter().enumerate() {
        if n < start || (n - start) % stride != 0 {
            continue;
        }
        if done >= count {
            break;
        }
        done += 1;
        if done % 40 == 0 {
            engine = reftest::test_engine(&root);
        }
        engine.scripting = true;
        *progress.lock().unwrap() = (Instant::now(), format!("{idx}\t{path}"));
        let t0 = Instant::now();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut page = engine.load(url, Viewport { width: 800.0, height: 600.0 }).map_err(|e| e.to_string())?;
            engine.settle_for_snapshot(&mut page, Duration::from_secs(2));
            let mut rows = Vec::new();
            for &s in &scales {
                rows.push(compare_page_default(&engine, &page, s, max_height));
            }
            Ok::<_, String>(rows)
        }));
        *progress.lock().unwrap() = (Instant::now(), String::new());
        let ms = t0.elapsed().as_millis();
        match result {
            Ok(Ok(rows)) => {
                for r in rows {
                    let bounds = r.diff.bounds.map(|b| format!("{},{},{},{}", b.0, b.1, b.2, b.3)).unwrap_or_default();
                    let sample = r.diff.samples.first().map(|s| format!("{:x}/{:x}", s.2, s.3)).unwrap_or_default();
                    let _ = writeln!(sink, "{idx}\t{path}\t{}\t{}x{}\t{}x{}\t{}\t{}\t{}\t{}\t{}\t{ms}", r.scale, r.width, r.height, r.tiles.0, r.tiles.1, r.diff.pixels, r.diff.max_delta, bounds, r.kinds.join("|"), sample);
                }
            }
            Ok(Err(e)) => {
                let _ = writeln!(sink, "{idx}\t{path}\tERR\t\t\t\t\t\t\t{}\t{ms}", e.replace(['\t', '\n'], " "));
            }
            Err(_) => {
                let _ = writeln!(sink, "{idx}\t{path}\tPANIC\t\t\t\t\t\t\t\t{ms}");
            }
        }
        let _ = sink.flush();
    }
    let _ = Path::new(&base);
}
