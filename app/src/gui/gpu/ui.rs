//! The UI-thread side of GPU page compositing: which overlays are proven
//! absent, the scene plan for a redraw, the flag of the tile path, and the
//! counters of frames by path. The plan travels to the present thread inside
//! a [`SceneJob`].

use super::scene::{cpu_plan, plan, Clearances, CpuReason, SceneConfig, SceneInput, ScenePlan, ThumbSpec};
use super::tile_cache::CacheConfig;
use crate::gui::chrome::{pal, PageScrollbar};
use crate::gui::App;
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

/// What the present thread needs to draw a page from tiles.
pub struct SceneJob {
    pub plan: ScenePlan,
    /// See `TileCache::sync`.
    pub epoch: u64,
}

impl SceneJob {
    /// The canvas rows the GPU draws the page into (the canvas holds nothing
    /// there that is shown).
    pub fn page_rows(&self) -> Option<(usize, usize)> {
        let a = self.plan.area;
        (self.plan.cpu.is_none() && !a.is_empty()).then(|| (a.y as usize, a.bottom() as usize))
    }
}

/// Is the tile path of the GPU compositor wanted (with the GPU on)? On by
/// default; `RH_GPU_TILES=0` or `debug.rabbithole.gpu_tiles=0` leaves the
/// window-texture presenter alone (a measurement arm).
pub fn tiles_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let env = std::env::var("RH_GPU_TILES").ok();
        let prop = super::policy::android_property("debug.rabbithole.gpu_tiles");
        super::policy::parse_explicit(env.as_deref()).or_else(|| super::policy::parse_explicit(prop.as_deref())).unwrap_or(true)
    })
}

/// The texture budget (`RH_GPU_TILE_MB` / `debug.rabbithole.gpu_tile_mb`).
pub fn cache_config() -> CacheConfig {
    static CFG: OnceLock<CacheConfig> = OnceLock::new();
    *CFG.get_or_init(|| {
        let env = std::env::var("RH_GPU_TILE_MB").ok();
        let prop = super::policy::android_property("debug.rabbithole.gpu_tile_mb");
        CacheConfig::parse(env.as_deref().or(prop.as_deref()))
    })
}

/// Counters of the GPU path, logged every two seconds while frames are drawn
/// (`rh_gpu stats`): the scroll statistics switch does not have to be on.
pub mod counters {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    use std::sync::Mutex;
    use std::time::Instant;

    pub static FRAMES: AtomicU64 = AtomicU64::new(0);
    pub static GPU_FRAMES: AtomicU64 = AtomicU64::new(0);
    pub static UPLOADS: AtomicU64 = AtomicU64::new(0);
    pub static UPLOAD_BYTES: AtomicU64 = AtomicU64::new(0);
    pub static DRAWS: AtomicU64 = AtomicU64::new(0);
    pub static BINDS: AtomicU64 = AtomicU64::new(0);
    pub static PAINT_US: AtomicU64 = AtomicU64::new(0);
    pub static PRESENT_US: AtomicU64 = AtomicU64::new(0);
    pub static PRESENTED: AtomicU64 = AtomicU64::new(0);
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);

    /// One UI redraw: the time the canvas took to paint.
    pub fn redraw(paint_us: u64) {
        FRAMES.fetch_add(1, Relaxed);
        PAINT_US.fetch_add(paint_us, Relaxed);
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let at = *last.get_or_insert(now);
        if now.duration_since(at).as_secs() < 2 {
            return;
        }
        *last = Some(now);
        drop(last);
        let take = |c: &AtomicU64| c.swap(0, Relaxed);
        let (frames, gpu, up, bytes, draws, binds, paint, present, shown) = (take(&FRAMES), take(&GPU_FRAMES), take(&UPLOADS), take(&UPLOAD_BYTES), take(&DRAWS), take(&BINDS), take(&PAINT_US), take(&PRESENT_US), take(&PRESENTED));
        if frames == 0 {
            return;
        }
        let secs = now.duration_since(at).as_secs_f32().max(0.001);
        super::super::log(&format!(
            "stats redraws/s={:.1} paint_ms={:.2} presented/s={:.1} present_ms={:.2} gpu_tile_frames={gpu} uploads={up} upload_kib={} draws/frame={:.1} binds/frame={:.1} paths={}",
            frames as f32 / secs,
            paint as f32 / 1000.0 / frames as f32,
            shown as f32 / secs,
            present as f32 / 1000.0 / shown.max(1) as f32,
            bytes / 1024,
            draws as f32 / gpu.max(1) as f32,
            binds as f32 / gpu.max(1) as f32,
            super::take_paths()
        ));
    }
}

static REASONS: Mutex<BTreeMap<&'static str, u64>> = Mutex::new(BTreeMap::new());

/// Count one frame by the path it took: `gpu-tiles` or a CPU reason.
pub fn count_path(reason: Option<CpuReason>) {
    let key = reason.map_or("gpu-tiles", |r| r.label());
    *REASONS.lock().unwrap_or_else(|e| e.into_inner()).entry(key).or_insert(0) += 1;
}

/// The counts since the last call, as `name=n,...`.
pub fn take_paths() -> String {
    let m = std::mem::take(&mut *REASONS.lock().unwrap_or_else(|e| e.into_inner()));
    m.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(",")
}

impl App {
    /// Tell every tab's content thread whether a compositor presents its frames
    /// (it then sends layer properties for compositor animations): while the
    /// GPU tile path is in use, and not otherwise.
    pub(in crate::gui) fn sync_compositor(&mut self, on: bool) {
        for tab in &mut self.tabs {
            if tab.compositor_sent != on {
                tab.compositor_sent = on;
                tab.send(crate::gui::content::ToContent::Compositor(on));
            }
        }
    }

    /// What is proven not to be painted over the page area right now.
    pub(in crate::gui) fn gpu_clearances(&self) -> Clearances {
        let tab = self.tabs.get(self.active);
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", windows))]
        let (no_embeds, no_placeholders) = match tab {
            Some(t) => (!t.embeds.has_nodes(), t.embeds.placeholders().next().is_none() && self.dropdown.is_none()),
            None => (false, false),
        };
        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "android", windows)))]
        let (no_embeds, no_placeholders) = (true, true);
        let press = self.button_press.as_ref().is_some_and(|p| tab.is_some_and(|t| t.id == p.tab_id) && !p.expired(std::time::Instant::now()));
        Clearances {
            no_embeds,
            no_placeholders,
            no_isolation_notice: tab.is_some_and(|t| t.isolation_notice.is_none()),
            no_button_press: !press,
            no_notice_bars: self.hang_bar().is_none() && self.crash_bar().is_none(),
            no_toasts: self.toasts.is_empty(),
            no_popups: self.menu.is_none() && self.context_menu.is_none() && self.dropdown.is_none() && !(self.ui_focus == crate::gui::UiFocus::Url && !self.suggestions.is_empty()),
            no_debug_overlays: !self.show_stats && !self.settings.performance_overlay,
        }
    }

    /// The scene for this redraw when the GPU draws the page from tiles;
    /// `None` when the CPU paints the page (the reason is counted).
    pub(in crate::gui) fn gpu_scene(&mut self, w: u32, h: u32) -> Option<SceneJob> {
        let on = super::enabled() && tiles_enabled();
        self.sync_compositor(on);
        if !on {
            return None;
        }
        let chrome = self.chrome();
        let area = chrome.page_area();
        let scale = self.page_scale();
        let clear = self.gpu_clearances();
        let vp = self.css_viewport();
        let tab = self.tabs.get(self.active)?;
        let thumb = PageScrollbar::new(area, chrome.s, tab.content_size().1, vp.height, tab.scroll.1).map(|b| ThumbSpec { rect: b.thumb, color: pal().scroll_thumb });
        let input = SceneInput { frame: tab.frame.as_ref(), scroll: tab.scroll, scale, area, target: (w, h), tab: tab.id, clear, thumb };
        let mut p = plan(&input, &SceneConfig::default());
        let capacity = cache_config().capacity_slots;
        if p.cpu.is_none() {
            // The page area is drawn over the whole width of the window
            // (rows are what the damage tracker leaves out), and fits the cache.
            if !(p.area.x == 0 && p.area.w == w as i32) {
                p = cpu_plan((w, h), p.area, CpuReason::Unproven("narrow-area"));
            } else if p.needed.pinned() > capacity {
                p = cpu_plan((w, h), p.area, CpuReason::CacheFull);
            }
        }
        count_path(p.cpu);
        if p.cpu.is_some() {
            return None;
        }
        Some(SceneJob { plan: p, epoch: tab.tile_store.epoch })
    }
}
