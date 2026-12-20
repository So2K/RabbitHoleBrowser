//! Overflow scrollers as tiled layers (`RH_TILES=1`, off with
//! `RH_TILES_NO_SCROLLERS=1`): a page whose scroller scrolls shows the same
//! pixels with the scroller as a layer of tiles as it shows without, as
//! bands, composed tiles and tiles on the wire, at whole and fractional
//! scales and at whole and fractional scroll offsets; an inner scroll rasters
//! the tiles the scroll exposes, not the scroller again.
use super::layer_tiles::{all_modes_with, max_delta, run_with, Mode};
use super::tiled_base::{diff, SWITCH, DEV1, DEV2, Step};
use crate::gui::content::tiles::TileLayerKind;

/// A fixed wrapper (a "whole page fixed" application shell): a header, one
/// big scrolling list and a footer. Every size is a multiple of 8 CSS px, so
/// the scroller's box edges are whole device px at scale 2.625.
fn shell(rows: &str, scroller: &str) -> String {
    format!(
        "<!doctype html><html><body style='margin:0;font:16px sans-serif;overflow:hidden'>\
         <div style='position:fixed;inset:0;background:#fff;overflow:hidden'>\
         <div style='height:48px;background:#246;color:#fff;padding:0 16px;line-height:48px'>fixed header</div>\
         <div id=s style='height:424px;overflow:auto;background:#f4f4f4;{scroller}'>{rows}</div>\
         <div style='height:48px;background:#642;color:#fff;padding:0 16px;line-height:48px'>fixed footer</div>\
         </div></body></html>"
    )
}

fn rows(n: usize) -> String {
    let mut out = String::new();
    for i in 0..n {
        let (r, g, b) = ((i * 37) % 120 + 120, (i * 71) % 120 + 120, (i * 11) % 120 + 120);
        out.push_str(&format!(
            "<div style='height:40px;line-height:40px;padding:0 12px;background:rgb({r},{g},{b});border-bottom:1px solid #888'>row {i} lorem ipsum dolor sit amet</div>"
        ));
    }
    out
}

/// One step of a scenario: the scroller scrolls to `y` CSS px (a touch scroll by the difference from where it is), or a script runs.
#[derive(Clone, Copy)]
enum S {
    To(f32),
    Eval(&'static str),
}

/// The steps of a scenario in the harness' terms.
fn steps(list: &[S]) -> Vec<Step> {
    let mut at = 0.0f32;
    list.iter().map(|s| match *s {
        S::To(y) => {
            // (A step holds a `&'static str`.)
            let step = Step::Eval(Box::leak(format!("@touch:{}", y - at).into_boxed_str()));
            at = y;
            step
        }
        S::Eval(src) => Step::Eval(src),
    }).collect()
}

fn to_all(ys: &[f32]) -> Vec<S> {
    ys.iter().map(|&y| S::To(y)).collect()
}

/// A scenario that moves nothing proves nothing.
fn moves(shots: Vec<super::layer_tiles::Shot>) {
    assert!(shots.iter().skip(1).any(|s| s.px != shots[0].px), "the scenario changes the pixels");
}

fn layers_of(shot: &super::layer_tiles::Shot) -> Vec<(TileLayerKind, (i32, i32), (u32, u32), (i32, i32))> {
    let t = shot.frame.tiles.as_ref().expect("a tile frame");
    assert!(t.valid());
    t.tree.layers.iter().map(|l| (l.kind, l.origin_dev, l.size_dev, l.offset_dev)).collect()
}

#[test]
fn a_scroller_in_a_fixed_wrapper_is_a_layer_of_its_own() {
    let _turn = SWITCH.lock().unwrap_or_else(|e| e.into_inner());
    let page = shell(&rows(80), "");
    let on = run_with(1600, &page, DEV1, Mode::Wire, &steps(&[S::To(120.0)]), Some(true));
    let off = run_with(1601, &page, DEV1, Mode::Wire, &steps(&[S::To(120.0)]), Some(false));
    assert_ne!(on[0].px, on[1].px, "the scroll moved the list");
    let (a, b) = (layers_of(&on[0]), layers_of(&off[0]));
    eprintln!("scroller layers on {a:?}\nscroller layers off {b:?}");
    assert!(a.len() > b.len(), "the wrapper is cut around its scroller: {a:?} vs {b:?}");
    // The scroller's layer: a window of the box (800 x 424 at y=48), anchored where the box is.
    let sc = a.iter().skip(1).find(|l| l.2 == (800, 424)).expect("a layer the size of the scroller's box");
    assert_eq!(sc.0, TileLayerKind::Fixed);
    assert_eq!(sc.3, (0, 48), "placed at the box");
    // After scrolling by 120 the window is over the grid 120 px lower; the box did not move.
    let sc = layers_of(&on[1]).into_iter().skip(1).find(|l| l.2 == (800, 424)).expect("scroller layer");
    assert_eq!(sc.1, (0, 48 + 120), "the window slid over the grid");
    assert_eq!(sc.3, (0, 48));
}

#[test]
fn a_scroller_shows_the_same_pixels_in_every_mode_at_scale_one() {
    let page = shell(&rows(80), "");
    let list = [S::To(40.0), S::To(120.0), S::To(121.0), S::To(1000.0), S::To(300.0), S::To(0.0), S::Eval("document.getElementById('s').firstChild.textContent='changed row'"), S::To(512.0)];
    moves(all_modes_with(1610, "scroller", &page, DEV1, &steps(&list), Some(true), 1));
}

#[test]
fn a_scroller_shows_the_same_pixels_in_every_mode_at_scale_2_625() {
    let page = shell(&rows(80), "");
    // Multiples of 8 CSS px are whole device px at 2.625; 100 and 333 are not (the grid starts over).
    moves(all_modes_with(1620, "scroller 2.625", &page, DEV2, &steps(&to_all(&[8.0, 48.0, 200.0, 100.0, 333.0, 1000.0, 0.0])), Some(true), 1));
}

#[test]
fn a_sticky_header_and_a_transformed_row_inside_a_scroller_keep_their_pixels() {
    // (They keep the scroller in its run: a translation inside it does not follow the scroll.)
    let mut inner = String::from("<div style='position:sticky;top:0;height:32px;line-height:32px;background:#c60;color:#fff;padding:0 12px'>sticky in scroller</div>");
    inner.push_str("<div style='height:40px;transform:translateY(3px);background:#9cf'>moved row</div>");
    inner.push_str(&rows(60));
    let page = shell(&inner, "");
    moves(all_modes_with(1630, "scroller sticky", &page, DEV1, &steps(&to_all(&[50.0, 300.0, 10.0])), Some(true), 1));
    moves(all_modes_with(1640, "scroller sticky 2.625", &page, DEV2, &steps(&to_all(&[48.0, 200.0])), Some(true), 1));
}

#[test]
fn a_scroller_with_gradients_images_borders_and_shadows_keeps_its_pixels() {
    let mut inner = String::new();
    for i in 0..40 {
        inner.push_str(&format!(
            "<div style='margin:8px;height:56px;border-radius:{}px;border:2px solid #36c;box-shadow:0 3px 8px rgba(0,0,0,.4);background:linear-gradient(90deg,#fc8,#8cf)'><p style='margin:0;line-height:52px;padding-left:10px;letter-spacing:.3px'>card {i} text <b>bold</b> <i>italic</i></p></div>",
            (i % 5) * 4
        ));
    }
    let page = shell(&inner, "");
    moves(all_modes_with(1650, "scroller cards", &page, DEV1, &steps(&to_all(&[64.0, 200.0, 33.0, 900.0])), Some(true), 2));
    moves(all_modes_with(1660, "scroller cards 2.625", &page, DEV2, &steps(&to_all(&[64.0, 200.0, 1000.0])), Some(true), 2));
}

#[test]
fn a_scroller_in_the_flow_of_a_scrolling_page_shows_the_same_pixels() {
    // Not a fixed wrapper: the scroller lives in a Scroll run of a page that scrolls itself.
    let mut page = String::from("<!doctype html><html><body style='margin:0;font:16px sans-serif'>");
    for i in 0..10 {
        page.push_str(&format!("<p style='margin:0;height:48px;line-height:48px;background:rgb({},200,220)'>intro {i}</p>", 100 + i * 12));
    }
    page.push_str(&format!("<div id=s style='height:320px;overflow:auto;background:#f4f4f4;border:1px solid #444'>{}</div>", rows(60)));
    for i in 0..30 {
        page.push_str(&format!("<p style='margin:0;height:48px;line-height:48px;background:rgb(220,{},200)'>outro {i}</p>", 100 + (i % 10) * 12));
    }
    page.push_str("</body></html>");
    let list = [
        S::Eval("document.getElementById('s').scrollTop=64"),
        S::Eval("document.getElementById('s').scrollTop=200"),
        S::Eval("window.scrollTo(0,300)"),
        S::Eval("document.getElementById('s').scrollTop=240"),
        S::Eval("window.scrollTo(0,420)"),
        S::Eval("document.getElementById('s').scrollTop=0"),
    ];
    moves(all_modes_with(1675, "scroller in flow", &page, DEV1, &steps(&list), Some(true), 1));
    moves(all_modes_with(1676, "scroller in flow 2.625", &page, DEV2, &steps(&list), Some(true), 1));
}

/// Inner scroll steps and the layer tiles they raster, with and without the scroller layer.
fn raster_counts(tab: u64, page: &str, dev: super::tiled_base::Dev, steps: &[Step], scrollers: bool) -> Vec<u64> {
    let shots = run_with(tab, page, dev, Mode::Wire, steps, Some(scrollers));
    shots.iter().skip(1).map(|s| s.layer_tiles).collect()
}

#[test]
fn an_inner_scroll_rasters_only_the_exposed_tiles() {
    let _turn = SWITCH.lock().unwrap_or_else(|e| e.into_inner());
    let page = shell(&rows(80), "");
    let list = steps(&to_all(&[16.0, 32.0, 48.0, 64.0, 80.0, 96.0, 112.0, 128.0]));
    let on = raster_counts(1670, &page, DEV1, &list, true);
    let off = raster_counts(1671, &page, DEV1, &list, false);
    eprintln!("scroller scroll@1 layer tiles rastered per step: on {on:?} off {off:?}");
    let (on_total, off_total): (u64, u64) = (on.iter().sum(), off.iter().sum());
    assert!(off_total >= 8 * list.len() as u64 / 2, "without the layer the scroller is rastered again: {off:?}");
    // Without the layer the damage of the scroller is cut to the window that clips it, so that path
    // rasters fewer tiles than it did; the layer still rasters a fraction of them.
    assert!(on_total * 4 <= off_total * 3, "the scroller layer rasters three quarters at most: on {on_total} vs off {off_total}");
    assert!(on.iter().all(|&n| n <= 8), "a step exposes at most two rows of tiles: {on:?}");
    // At scale 2.625 too (whole device px steps).
    let list = steps(&to_all(&[8.0, 16.0, 24.0, 32.0, 40.0, 48.0, 56.0, 64.0]));
    let on = raster_counts(1672, &page, DEV2, &list, true);
    let off = raster_counts(1673, &page, DEV2, &list, false);
    eprintln!("scroller scroll@2.625 layer tiles rastered per step: on {on:?} off {off:?}");
    let (on_total, off_total): (u64, u64) = (on.iter().sum(), off.iter().sum());
    assert!(on_total * 3 <= off_total, "on {on_total} vs off {off_total}");
}

/// The shell with a wrapper a little taller inside than its box (it clips, so it is a scroll container that sits at offset 0).
fn overflowing_shell(rows: &str) -> String {
    shell(rows, "").replace("fixed footer</div>", "fixed footer</div><div style='height:16px'></div>")
}

#[test]
fn a_clipping_wrapper_taller_inside_than_its_box_does_not_hide_the_scroller_and_steps_land_on_device_pixels() {
    let _turn = SWITCH.lock().unwrap_or_else(|e| e.into_inner());
    let page = overflowing_shell(&rows(80));
    // Steps of 20 CSS px: 52.5 device px at scale 2.625, so the scroll lands on whole device pixels.
    let list = steps(&to_all(&[20.0, 40.0, 60.0, 80.0, 100.0, 120.0, 140.0, 160.0]));
    for (tab, dev) in [(1690, DEV1), (1692, DEV2)] {
        let on = raster_counts(tab, &page, dev, &list, true);
        let off = raster_counts(tab + 1, &page, dev, &list, false);
        eprintln!("overflowing wrapper layer tiles rastered per step: on {on:?} off {off:?}");
        let (on_total, off_total): (u64, u64) = (on.iter().sum(), off.iter().sum());
        assert!(on_total * 4 <= off_total * 3, "the scroller layer rasters three quarters at most: on {on_total} vs off {off_total}");
    }
}

#[test]
fn a_scroller_layer_presents_like_the_untiled_scroller_after_flattening() {
    let _turn = SWITCH.lock().unwrap_or_else(|e| e.into_inner());
    let page = shell(&rows(80), "");
    let list = steps(&to_all(&[48.0, 200.0]));
    let shots = run_with(1680, &page, DEV2, Mode::Wire, &list, Some(true));
    let reference = run_with(1681, &page, DEV2, Mode::Bands, &list, Some(true));
    for (i, (s, r)) in shots.iter().zip(&reference).enumerate() {
        let flat = s.frame.flattened();
        assert!(flat.tiles.is_none());
        let area = rabbithole_engine::gfx::Rect::new(0.0, 0.0, DEV2.0 as f32, DEV2.1 as f32);
        let mut dst = rabbithole_engine::gfx::Canvas::new(DEV2.0, DEV2.1);
        flat.present(&mut dst, area, s.frame.scroll, DEV2.2);
        assert!(max_delta(&dst.data, &r.px).0 <= 1, "step {i}: flattened scroller layer vs bands: {}", diff(&dst.data, &r.px, DEV2.0));
    }
}
