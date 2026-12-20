//! Index tests: tiles painted through the index equal tiles painted by
//! the linear walk, and every unit the index skips draws nothing there.

use super::*;
use crate::display_list::DisplayItem as D;
use crate::paint::{paint_items, paint_items_indexed};
use rabbithole_gfx::{Canvas, Color, Family, FontContext, Image, Paint};
use rabbithole_style::{FilterOp, Shadow};
use std::sync::Arc;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn f(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (self.next() % 100_000) as f32 / 100_000.0 * (hi - lo)
    }
    fn n(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn color(r: &mut Rng) -> Color {
    Color::rgb(r.n(256) as u8, r.n(256) as u8, r.n(256) as u8)
}

fn rect(r: &mut Rng, area: (f32, f32), max: f32) -> Rect {
    Rect::new(r.f(0.0, area.0), r.f(0.0, area.1), r.f(1.0, max), r.f(1.0, max))
}

fn text(r: &mut Rng, fonts: &FontContext, area: (f32, f32)) -> D {
    const WORDS: [&str; 6] = ["Hello world", "A longer line of text for the article", "x", "Shadow", "Ünïcödé text", "0123456789 numbers"];
    let shadows = if r.n(3) == 0 {
        vec![Shadow { x: r.f(-30.0, 30.0), y: r.f(-30.0, 30.0), blur: r.f(0.0, 8.0), spread: 0.0, color: color(r), inset: false, wide: false }]
    } else {
        Vec::new()
    };
    D::Text {
        x: r.f(0.0, area.0),
        y: r.f(0.0, area.1),
        font: fonts.select_bundled(if r.n(2) == 0 { Family::Sans } else { Family::Serif }, 400, false),
        size: r.f(9.0, 40.0),
        color: color(r),
        text: WORDS[r.n(6) as usize].to_string(),
        letter_spacing: if r.n(5) == 0 { r.f(-1.0, 3.0) } else { 0.0 },
        word_spacing: if r.n(8) == 0 { r.f(0.0, 6.0) } else { 0.0 },
        shadows: shadows.into_boxed_slice(),
        stroke: None,
        small_caps: r.n(10) == 0,
        oblique: r.n(10) == 0,
    }
}

fn leaf(r: &mut Rng, fonts: &FontContext, area: (f32, f32)) -> D {
    match r.n(8) {
        0 | 1 => D::Rect { rect: rect(r, area, 300.0), color: color(r), radius: if r.n(3) == 0 { r.f(0.0, 20.0) } else { 0.0 } },
        2 => D::RectRadii { rect: rect(r, area, 250.0), radii: [(r.f(0.0, 20.0), r.f(0.0, 20.0)); 4], paint: Paint::Solid(color(r)) },
        3 => D::Border {
            rect: rect(r, area, 250.0),
            widths: [r.f(0.0, 5.0); 4],
            colors: [color(r); 4],
            styles: [rabbithole_style::BorderStyle::Solid; 4],
            radii: [(r.f(0.0, 10.0), r.f(0.0, 10.0)); 4],
        },
        4 => D::BoxShadow {
            rect: rect(r, area, 200.0),
            radii: [(r.f(0.0, 12.0), r.f(0.0, 12.0)); 4],
            offset: (r.f(-20.0, 20.0), r.f(-20.0, 20.0)),
            blur: r.f(0.0, 30.0),
            spread: r.f(-4.0, 12.0),
            color: Color::rgba(0, 0, 0, 160),
            inset: r.n(4) == 0,
        },
        5 | 6 => text(r, fonts, area),
        _ => {
            if r.n(2) == 0 {
                let rgba: Vec<u8> = (0..16 * 16 * 4).map(|i| (i * 7 % 251) as u8).collect();
                D::Image { rect: rect(r, area, 120.0), src: Rect::new(0.0, 0.0, 16.0, 16.0), image: Arc::new(Image::new(16, 16, rgba)), opacity: 1.0, zoom: 1.0, pixelated: r.n(2) == 0 }
            } else {
                let (x0, y0) = (r.f(0.0, area.0), r.f(0.0, area.1));
                D::Line { x0, y0, x1: x0 + r.f(-200.0, 200.0), y1: y0 + r.f(-5.0, 5.0), width: r.f(1.0, 4.0), color: color(r), style: rabbithole_style::TextDecorationStyle::Solid }
            }
        }
    }
}

/// A list of `n` random components: single items and nested scopes.
/// `sticky` receives the position of the sticky `PushTransform`s.
fn gen_list(seed: u64, n: usize, fonts: &FontContext, area: (f32, f32), sticky: &mut Vec<usize>) -> Vec<D> {
    let mut r = Rng(seed | 1);
    let mut v: Vec<D> = Vec::new();
    for _ in 0..n {
        match r.n(16) {
            0 => {
                let c = rect(&mut r, area, 400.0);
                v.push(D::PushClip(c));
                for _ in 0..3 {
                    // Content that spills out of the clip.
                    let l = leaf(&mut r, fonts, (c.right() + 100.0, c.bottom() + 100.0));
                    v.push(l);
                }
                v.push(D::PopClip);
            }
            1 => {
                let c = rect(&mut r, area, 300.0);
                v.push(D::PushClipRounded(c, [(r.f(1.0, 30.0), r.f(1.0, 30.0)); 4]));
                v.push(leaf(&mut r, fonts, area));
                v.push(D::PopClip);
            }
            2 => {
                let m = match r.n(3) {
                    0 => [1.0, 0.0, 0.0, 1.0, r.f(-100.0, 100.0), r.f(-100.0, 100.0)],
                    1 => {
                        let s = r.f(0.3, 2.0);
                        [s, 0.0, 0.0, s, r.f(-50.0, 50.0), r.f(-50.0, 50.0)]
                    }
                    _ => {
                        let a = r.f(-0.8, 0.8);
                        [a.cos(), a.sin(), -a.sin(), a.cos(), r.f(0.0, area.0), r.f(0.0, area.1)]
                    }
                };
                v.push(D::PushTransform(m));
                for _ in 0..3 {
                    v.push(leaf(&mut r, fonts, (500.0, 500.0)));
                }
                v.push(D::PopTransform);
            }
            3 => {
                let c = rect(&mut r, area, 300.0);
                v.push(D::PushLayer(c));
                v.push(leaf(&mut r, fonts, (c.right(), c.bottom())));
                v.push(leaf(&mut r, fonts, (c.right(), c.bottom())));
                v.push(D::PopLayer(r.f(0.2, 0.9)));
            }
            4 => {
                let b = rect(&mut r, area, 250.0);
                let filters = match r.n(3) {
                    0 => vec![FilterOp::Blur(r.f(1.0, 8.0))],
                    1 => vec![FilterOp::DropShadow { x: r.f(-10.0, 10.0), y: r.f(-10.0, 10.0), blur: r.f(0.0, 6.0), color: Color::rgba(0, 0, 0, 200), current: false }],
                    _ => vec![FilterOp::Grayscale(0.7), FilterOp::Brightness(1.2)],
                };
                let e = crate::filter::spread(&filters) + 2.0;
                let bounds = Rect::new(b.x - e, b.y - e, b.w + 2.0 * e, b.h + 2.0 * e);
                let items = vec![D::Rect { rect: b, color: color(&mut r), radius: 0.0 }, text(&mut r, fonts, (b.right(), b.bottom()))];
                v.push(D::Filtered { bounds, filters, items, svg: None });
            }
            5 => {
                let b = rect(&mut r, area, 250.0);
                v.push(D::Isolated { bounds: b, items: vec![leaf(&mut r, fonts, (b.right(), b.bottom()))] });
                v.push(D::Blended { bounds: b, mode: 1 + r.n(5) as u8, opacity: 1.0, items: vec![D::Rect { rect: b, color: color(&mut r), radius: 0.0 }] });
            }
            6 => {
                v.push(D::PushFixed);
                let vp = (800.0, 600.0);
                v.push(D::Rect { rect: rect(&mut r, vp, 200.0), color: color(&mut r), radius: 0.0 });
                v.push(text(&mut r, fonts, vp));
                v.push(D::PopFixed);
            }
            7 => {
                // clip > transform > layer, nested.
                let c = rect(&mut r, area, 500.0);
                v.push(D::PushClip(c));
                v.push(D::PushTransform([1.0, 0.0, 0.0, 1.0, r.f(-30.0, 30.0), r.f(-30.0, 30.0)]));
                v.push(D::PushLayer(c));
                v.push(leaf(&mut r, fonts, (c.right(), c.bottom())));
                v.push(D::PopLayer(0.6));
                v.push(D::PopTransform);
                v.push(D::PopClip);
            }
            8 => {
                // A sticky box: translated by a scroll-dependent amount.
                sticky.push(v.len());
                v.push(D::PushTransform([1.0, 0.0, 0.0, 1.0, 0.0, r.f(0.0, 80.0)]));
                for _ in 0..2 {
                    v.push(leaf(&mut r, fonts, area));
                }
                v.push(D::PopTransform);
            }
            9 => {
                // Fixed content nested in a clip.
                let c = rect(&mut r, area, 400.0);
                v.push(D::PushClip(c));
                v.push(D::PushFixed);
                v.push(D::Rect { rect: rect(&mut r, (800.0, 600.0), 100.0), color: color(&mut r), radius: 0.0 });
                v.push(D::PopFixed);
                v.push(D::PopClip);
            }
            10 => {
                let b = rect(&mut r, area, 250.0);
                v.push(D::BackdropFilter { rect: b, radii: [(4.0, 4.0); 4], filters: vec![FilterOp::Blur(r.f(1.0, 5.0))], svg: None });
            }
            _ => v.push(leaf(&mut r, fonts, area)),
        }
    }
    v
}

struct Case {
    scale: f32,
    /// Tile origin in device px.
    tile: (i32, i32),
    size: (u32, u32),
    scroll: (f32, f32),
    fixed_origin: (f32, f32),
}

fn raster(items: &[D], fonts: &FontContext, index: Option<&ItemIndex>, c: &Case) -> Vec<u32> {
    let mut cv = Canvas::new(c.size.0, c.size.1);
    cv.push_transform([c.scale, 0.0, 0.0, c.scale, -(c.tile.0 as f32), -(c.tile.1 as f32)]);
    // Tile rectangle in CSS px (after scroll) with the 2 px margin.
    let view = Rect::new(c.tile.0 as f32 / c.scale - 2.0, c.tile.1 as f32 / c.scale - 2.0, c.size.0 as f32 / c.scale + 4.0, c.size.1 as f32 / c.scale + 4.0);
    match index {
        Some(ix) => paint_items_indexed(ix, items, &mut cv, fonts, c.scroll.0, c.scroll.1, view, c.fixed_origin),
        None => paint_items(items, &mut cv, fonts, c.scroll.0, c.scroll.1, view, c.fixed_origin),
    }
    cv.pop_transform();
    cv.data
}

fn first_diff(a: &[u32], b: &[u32], w: u32) -> Option<(u32, u32, u32, u32)> {
    a.iter().zip(b).position(|(x, y)| x != y).map(|i| (i as u32 % w, i as u32 / w, a[i], b[i]))
}

fn random_case(r: &mut Rng, scale: f32, area: (f32, f32)) -> Case {
    let size = if r.n(4) == 0 { (256, 256) } else { (64 + r.n(200) as u32, 64 + r.n(200) as u32) };
    Case {
        scale,
        tile: (r.n((area.0 * scale) as u64) as i32 - 100, r.n((area.1 * scale) as u64) as i32 - 100),
        size,
        scroll: (r.f(0.0, 100.0).round(), r.f(0.0, 400.0).round()),
        fixed_origin: if r.n(3) == 0 { (0.0, r.f(0.0, 40.0).round()) } else { (0.0, 0.0) },
    }
}

fn check_list(items: &[D], sticky: &[usize], fonts: &FontContext, seed: u64, area: (f32, f32), tiles: usize) {
    let ix = ItemIndex::build_items(items, sticky);
    let mut r = Rng(seed.wrapping_mul(0x9e3779b97f4a7c15) | 1);
    for scale in [1.0f32, 2.625] {
        for t in 0..tiles {
            let c = random_case(&mut r, scale, area);
            let lin = raster(items, fonts, None, &c);
            let idx = raster(items, fonts, Some(&ix), &c);
            if let Some((x, y, a, b)) = first_diff(&lin, &idx, c.size.0) {
                panic!("seed {seed} scale {scale} tile #{t} {:?} size {:?} scroll {:?}: pixel ({x},{y}) linear {a:06x} indexed {b:06x}", c.tile, c.size, c.scroll);
            }
        }
    }
}

#[test]
fn indexed_tiles_equal_linear_tiles_on_random_lists() {
    let fonts = FontContext::new();
    let area = (1100.0, 3000.0);
    for seed in 1..=6u64 {
        let mut sticky = Vec::new();
        let items = gen_list(seed * 7919, 160, &fonts, area, &mut sticky);
        check_list(&items, &sticky, &fonts, seed, area, 24);
    }
}

#[test]
fn skipped_units_draw_nothing_in_the_tile() {
    let fonts = FontContext::new();
    let area = (900.0, 2000.0);
    for seed in 1..=4u64 {
        let mut sticky = Vec::new();
        let items = gen_list(seed * 104729, 120, &fonts, area, &mut sticky);
        let ix = ItemIndex::build_items(&items, &sticky);
        let mut r = Rng(seed * 31 + 5);
        for scale in [1.0f32, 2.625] {
            for _ in 0..12 {
                let c = random_case(&mut r, scale, area);
                let kept = ix.query(Rect::new(c.tile.0 as f32 / scale - 2.0, c.tile.1 as f32 / scale - 2.0, c.size.0 as f32 / scale + 4.0, c.size.1 as f32 / scale + 4.0), c.scroll, c.fixed_origin);
                let blank = raster(&[], &fonts, None, &c);
                for u in &ix.units {
                    let (s, e) = (u.start as usize, u.end as usize);
                    if kept.iter().any(|k| k.start <= s && e <= k.end) {
                        continue;
                    }
                    let alone = raster(&items[s..e], &fonts, None, &c);
                    assert!(alone == blank, "seed {seed} scale {scale}: skipped unit {s}..{e} ({:?}) draws in tile {:?}", items[s], c.tile);
                }
            }
        }
    }
}

#[test]
fn query_keeps_scopes_whole_and_in_order() {
    let fonts = FontContext::new();
    let mut sticky = Vec::new();
    let items = gen_list(99, 200, &fonts, (1000.0, 2500.0), &mut sticky);
    let ix = ItemIndex::build_items(&items, &sticky);
    let mut r = Rng(7);
    for _ in 0..100 {
        let q = Rect::new(r.f(-50.0, 1000.0), r.f(-50.0, 2500.0), r.f(10.0, 400.0), r.f(10.0, 400.0));
        let ranges = ix.query(q, (0.0, 0.0), (0.0, 0.0));
        let mut prev_end = 0;
        let mut depth = 0i32;
        for rg in &ranges {
            assert!(rg.start >= prev_end && rg.start < rg.end && rg.end <= items.len());
            prev_end = rg.end;
            for it in &items[rg.clone()] {
                match it {
                    D::PushClip(_) | D::PushClipRounded(..) | D::PushClipPath { .. } | D::PushTransform(_) | D::PushLayer(_) | D::PushFixed => depth += 1,
                    D::PopClip | D::PopTransform | D::PopLayer(_) | D::PopFixed => depth -= 1,
                    _ => {}
                }
            }
            assert_eq!(depth, 0, "range {rg:?} splits a scope");
        }
    }
}

#[test]
fn unknown_bounds_are_infinite() {
    // An unbalanced list, a stray pop and a 3D group are always painted.
    let r = Rect::new(5000.0, 5000.0, 10.0, 10.0);
    let items = vec![
        D::PopClip,
        D::Rect { rect: Rect::new(0.0, 0.0, 10.0, 10.0), color: Color::BLACK, radius: 0.0 },
        D::PushClip(r),
        D::Rect { rect: r, color: Color::BLACK, radius: 0.0 },
    ];
    let ix = ItemIndex::build_items(&items, &[]);
    assert_eq!(ix.query_doc(Rect::new(0.0, 0.0, 20.0, 20.0)), vec![0..4]);
    let st = ix.stats();
    assert_eq!((st.items, st.infinite), (4, 2));
}

#[test]
fn clips_and_transforms_bound_their_scope() {
    let rect_item = |x, y, w, h| D::Rect { rect: Rect::new(x, y, w, h), color: Color::BLACK, radius: 0.0 };
    let items = vec![
        D::PushClip(Rect::new(0.0, 0.0, 100.0, 100.0)),
        rect_item(0.0, 5000.0, 50.0, 50.0), // outside the clip: invisible
        D::PopClip,
        D::PushTransform([1.0, 0.0, 0.0, 1.0, 0.0, 3000.0]),
        rect_item(0.0, 0.0, 50.0, 50.0),
        D::PopTransform,
        D::PushTransform([2.0, 0.0, 0.0, 2.0, 0.0, 0.0]),
        rect_item(0.0, 1000.0, 50.0, 50.0), // 2000..2100 in the parent
        D::PopTransform,
    ];
    let ix = ItemIndex::build_items(&items, &[]);
    assert!(ix.query_doc(Rect::new(0.0, 5000.0, 100.0, 100.0)).is_empty());
    assert_eq!(ix.query_doc(Rect::new(0.0, 3010.0, 100.0, 10.0)), vec![3..6]);
    assert_eq!(ix.query_doc(Rect::new(0.0, 2050.0, 100.0, 10.0)), vec![6..9]);
    assert!(ix.query_doc(Rect::new(0.0, 1500.0, 100.0, 10.0)).is_empty());
}

#[test]
fn fixed_groups_are_looked_up_in_viewport_space() {
    let items = vec![
        D::Rect { rect: Rect::new(0.0, 4000.0, 10.0, 10.0), color: Color::BLACK, radius: 0.0 },
        D::PushFixed,
        D::Rect { rect: Rect::new(0.0, 0.0, 100.0, 50.0), color: Color::BLACK, radius: 0.0 },
        D::PopFixed,
    ];
    let ix = ItemIndex::build_items(&items, &[]);
    // View at the top of the viewport while scrolled far down.
    assert_eq!(ix.query(Rect::new(0.0, 0.0, 100.0, 100.0), (0.0, 4000.0), (0.0, 0.0)), vec![0..4]);
    // Same view, scrolled to the top: only the fixed group is here.
    assert_eq!(ix.query(Rect::new(0.0, 200.0, 100.0, 100.0), (0.0, 0.0), (0.0, 0.0)), Vec::<Range<usize>>::new());
    assert_eq!(ix.query(Rect::new(0.0, 0.0, 100.0, 100.0), (0.0, 0.0), (0.0, 0.0)), vec![1..4]);
    // The viewport sits 300 px down an overscanned canvas.
    assert_eq!(ix.query(Rect::new(0.0, 300.0, 100.0, 100.0), (0.0, 0.0), (0.0, 300.0)), vec![1..4]);
}
