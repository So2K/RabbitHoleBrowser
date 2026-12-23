//! The interface as a list of shapes. Every bar, menu and icon is described
//! here once a picture; the video card draws the list (`screen`), and where
//! there is none it is replayed on the window's canvas.

use std::sync::Arc;

use rabbithole_engine::gfx::{Canvas, Color, FontContext, FontId, Image, Rect};

use super::icons::{self, Icon};
use super::motion::Shot;

#[derive(Debug, Clone)]
pub enum Shape {
    Rect(Rect, Color),
    /// Corners of this radius.
    Round(Rect, f32, Color),
    /// A line of this width inside the edge of a rounded box.
    Border { r: Rect, radius: f32, width: f32, color: Color },
    /// The soft shadow of a rounded box, `drop` px below it.
    Shadow { r: Rect, radius: f32, drop: f32, blur: f32, color: Color },
    /// A circle's line, `part` (0..1) of it in `color` clockwise from the top.
    Ring { center: (f32, f32), radius: f32, width: f32, part: f32, color: Color, track: Color },
    Text { font: FontId, size: f32, text: Box<str>, x: f32, baseline: f32, color: Color },
    /// A line icon, its box at whole pixels.
    Icon { icon: Icon, x: f32, y: f32, size: f32, color: Color },
    Image(Arc<Image>, Rect),
}

/// Something on its way in: what is drawn in it shows with `alpha`, `up` px
/// above its place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Group {
    pub r: Rect,
    pub alpha: f32,
    pub up: f32,
}

#[derive(Debug, Clone)]
pub struct Item {
    pub shape: Shape,
    /// Nothing is drawn outside.
    pub clip: Rect,
    /// An index into [`Sheet::groups`].
    pub group: Option<u16>,
}

const ALL: Rect = Rect::new(-1e6, -1e6, 2e6, 2e6);

#[derive(Default)]
pub struct Sheet {
    pub items: Vec<Item>,
    pub groups: Vec<Group>,
    clips: Vec<Rect>,
    group: Option<u16>,
}

impl Sheet {
    pub fn clear(&mut self) {
        self.items.clear();
        self.groups.clear();
        self.clips.clear();
        self.group = None;
    }

    fn add(&mut self, shape: Shape) {
        let clip = self.clips.last().copied().unwrap_or(ALL);
        if !clip.is_empty() {
            self.items.push(Item { shape, clip, group: self.group });
        }
    }

    pub fn push_clip(&mut self, r: Rect) {
        let r = self.clips.last().map_or(r, |c| c.intersect(&r));
        self.clips.push(r);
    }

    pub fn pop_clip(&mut self) {
        self.clips.pop();
    }

    /// Until `end_group` everything belongs to `group`.
    pub fn begin_group(&mut self, group: Group) {
        self.group = Some(self.groups.len() as u16);
        self.groups.push(group);
    }

    pub fn end_group(&mut self) {
        self.group = None;
    }

    pub fn fill_rect(&mut self, r: Rect, color: Color) {
        if color.a > 0 && !r.is_empty() {
            self.add(Shape::Rect(r, color));
        }
    }

    pub fn fill_rounded_rect(&mut self, r: Rect, radius: f32, color: Color) {
        if radius <= 0.5 {
            self.fill_rect(r, color);
        } else if color.a > 0 && !r.is_empty() {
            self.add(Shape::Round(r, radius.min(r.w / 2.0).min(r.h / 2.0), color));
        }
    }

    pub fn border(&mut self, r: Rect, radius: f32, width: f32, color: Color) {
        if color.a > 0 && width > 0.0 && !r.is_empty() {
            self.add(Shape::Border { r, radius: radius.clamp(0.0, r.w.min(r.h) / 2.0), width, color });
        }
    }

    pub fn shadow(&mut self, r: Rect, radius: f32, drop: f32, blur: f32, color: Color) {
        self.add(Shape::Shadow { r, radius, drop, blur, color });
    }

    pub fn ring(&mut self, center: (f32, f32), radius: f32, width: f32, part: f32, color: Color, track: Color) {
        self.add(Shape::Ring { center, radius, width, part: part.clamp(0.0, 1.0), color, track });
    }

    pub fn icon(&mut self, icon: Icon, x: f32, y: f32, size: f32, color: Color) {
        self.add(Shape::Icon { icon, x, y, size, color });
    }

    pub fn draw_image(&mut self, image: &Arc<Image>, r: Rect) {
        self.add(Shape::Image(image.clone(), r));
    }

    /// Returns the advance.
    pub fn draw_text(&mut self, fonts: &FontContext, font: FontId, size: f32, text: &str, x: f32, baseline: f32, color: Color) -> f32 {
        if text.is_empty() || size <= 0.0 {
            return 0.0;
        }
        if color.a > 0 {
            self.add(Shape::Text { font, size, text: text.into(), x, baseline, color });
        }
        fonts.measure(font, size, text)
    }

    /// Draw everything on `canvas`.
    pub fn replay(&self, canvas: &mut Canvas, fonts: &FontContext) {
        let mut rest = &self.items[..];
        while let Some(first) = rest.first() {
            let n = rest.iter().take_while(|i| i.group == first.group).count();
            let (run, tail) = rest.split_at(n);
            rest = tail;
            let Some(g) = first.group.map(|g| self.groups[g as usize]).filter(|g| g.alpha < 1.0) else {
                run.iter().for_each(|i| i.paint(canvas, fonts));
                continue;
            };
            let stride = canvas.width as usize;
            let under = Shot::take(&canvas.data, stride, (g.r.x, g.r.y, g.r.w, g.r.h));
            run.iter().for_each(|i| i.paint(canvas, fonts));
            if g.up >= 0.5 {
                let mut drawn = under.again(&canvas.data, stride);
                drawn.shift_up(g.up.round() as usize);
                drawn.put(&mut canvas.data, stride);
            }
            under.blend(&mut canvas.data, stride, 1.0 - g.alpha);
        }
    }
}

impl Item {
    fn paint(&self, canvas: &mut Canvas, fonts: &FontContext) {
        canvas.push_clip(self.clip);
        match &self.shape {
            Shape::Rect(r, c) => canvas.fill_rect(*r, *c),
            Shape::Round(r, radius, c) => canvas.fill_rounded_rect(*r, *radius, *c),
            Shape::Border { r, radius, width, color } => canvas.stroke_rect(*r, [*width; 4], [*color; 4], [0; 4], *radius),
            Shape::Shadow { r, radius, drop, blur, color } => canvas.draw_box_shadow(*r, [(*radius, *radius); 4], (0.0, *drop), *blur, 0.0, *color, false),
            Shape::Ring { center, radius, width, part, color, track } => {
                const STEPS: usize = 48;
                let at = |i: usize| {
                    let (s, c) = (i as f32 / STEPS as f32 * std::f32::consts::TAU).sin_cos();
                    (center.0 + s * radius, center.1 - c * radius)
                };
                for i in 0..STEPS {
                    let ((x0, y0), (x1, y1)) = (at(i), at(i + 1));
                    canvas.draw_line(x0, y0, x1, y1, *width, if (i as f32) < part * STEPS as f32 { *color } else { *track });
                }
            }
            Shape::Text { font, size, text, x, baseline, color } => {
                canvas.draw_text(fonts, *font, *size, text, *x, *baseline, *color);
            }
            Shape::Icon { icon, x, y, size, color } => icons::paint(canvas, *icon, *x, *y, *size, *color),
            Shape::Image(image, r) => canvas.draw_image(image, *r, 1.0),
        }
        canvas.pop_clip();
    }
}
