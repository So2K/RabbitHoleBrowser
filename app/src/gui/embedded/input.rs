//! Hit testing follows the browser's last composed image. Keystrokes and
//! pointer releases cannot fall through to a replacement document.

use super::{App, Document, PageState, Route, ToContent, Tree};
use super::view::Placement;
use std::cell::Cell;

#[derive(Default)]
pub(super) struct Input {
    root: Cell<PageState>,
    focus: Cell<Option<Route>>,
    revoked: Cell<bool>,
    point: Cell<(f32, f32)>,
    press: Cell<Option<Route>>,
    drag: Cell<Option<Route>>,
    vertical: Cell<bool>,
    remaining: Cell<(f32, f32)>,
}

impl Input {
    pub(super) fn revoke(&self, route: Route) {
        // Keep the focus and press tokens as tombstones until the next
        // physical press. Never redirect queued keys to another origin.
        if self.focus.get() == Some(route) { self.revoked.set(true); }
        if self.drag.get() == Some(route) {
            self.drag.set(None);
            self.remaining.set((0.0, 0.0));
        }
    }

    fn allowance(&self, route: Route, dx: f32, dy: f32) {
        if self.drag.get() != Some(route) { self.remaining.set((0.0, 0.0)); }
        self.drag.set(Some(route));
        let (x, y) = self.remaining.get();
        self.remaining.set(((x + dx).clamp(-4096.0, 4096.0), (y + dy).clamp(-4096.0, 4096.0)));
    }

    fn consume(&self, route: Route, dx: f32, dy: f32) -> (f32, f32) {
        if self.drag.get() != Some(route) || !dx.is_finite() || !dy.is_finite() {
            return (0.0, 0.0);
        }
        let (x, y) = self.remaining.get();
        let dx = dx.clamp(x.min(0.0), x.max(0.0));
        let dy = dy.clamp(y.min(0.0), y.max(0.0));
        self.remaining.set((x - dx, y - dy));
        (dx, dy)
    }
}

impl Document {
    fn bounds(&self) -> (f32, f32) {
        let Some(f) = self.frame.as_ref() else { return (0.0, 0.0) };
        ((f.content.0 - self.view.viewport.width).max(0.0), (f.content.1 - self.view.viewport.height).max(0.0))
    }

    pub(super) fn scroll_to(&mut self, x: f32, y: f32) {
        if !x.is_finite() || !y.is_finite() { return; }
        let (mx, my) = self.bounds();
        let (x, y) = (x.clamp(0.0, mx), y.clamp(0.0, my));
        self.scroll = (x, y);
        self.handle.send(ToContent::Scroll { x, y });
    }

    fn ready(&self) -> bool {
        self.url.is_some() && self.frame.as_ref().is_some_and(|f| {
            !crate::gui::touch::stale_scroll(f.hold_scroll, f.scroll, self.scroll, f.scale)
        })
    }
}

impl Tree {
    fn document(&self, route: Route) -> Option<&Document> {
        self.nodes[self.position(route)?].document.as_ref()
    }

    fn send_at(&self, hit: Placement, x: f32, y: f32, msg: impl FnOnce(f32, f32) -> ToContent) {
        if !hit.interactive { return; }
        let Some(doc) = self.document(hit.route) else { return };
        if !doc.ready() { return; }
        let (x, y) = self.display.point(hit, x, y);
        doc.handle.send(msg(x, y));
    }

    /// Android synthesizes the click on UP. Both ends of the gesture
    /// must refer to the same worker and visible document point.
    pub(in crate::gui) fn touch_target(&self, css: (f32, f32), scroll: (f32, f32)) -> Option<(u64, i32, i32)> {
        if self.nodes.is_empty() { return Some((0, 0, 0)); }
        if !self.display.current(scroll) { return None; }
        let Some(hit) = self.display.hit(css.0, css.1, scroll) else { return Some((0, 0, 0)) };
        let doc = self.document(hit.route)?;
        if !hit.interactive || !doc.ready() { return None; }
        let (x, y) = self.display.point(hit, css.0, css.1);
        Some((hit.route.epoch, ((x + doc.scroll.0) * doc.view.scale).round() as i32,
              ((y + doc.scroll.1) * doc.view.scale).round() as i32))
    }

    pub(in crate::gui) fn editor_y(&self, scroll: (f32, f32)) -> Option<f32> {
        let route = self.input.focus.get()?;
        if self.input.revoked.get() || !self.document(route)?.state.editing || !self.display.current(scroll) {
            return None;
        }
        self.display.exposed(route, self.input.point.get())
    }

    pub(in crate::gui) fn root_state(&self, mut state: PageState) -> PageState {
        self.input.root.set(state);
        self.update_focus(&mut state);
        state
    }

    pub(in crate::gui) fn update_focus(&self, state: &mut PageState) {
        let parent = self.input.root.get();
        state.editing = parent.editing;
        state.focused = parent.focused;
        state.key_listeners = parent.key_listeners;
        state.inner_scroll_target = parent.inner_scroll_target;
        if let Some(route) = self.input.focus.get() {
            // An IME resize invalidates composition. Keep focus on the same
            // live editor through that gap, but never send keys until an
            // interactive layer is visible again. A hidden or replaced
            // owner must receive a new press before receiving any more keys.
            let child = self.document(route).filter(|doc| {
                !self.input.revoked.get() && (doc.frame.is_none() || self.display.interactive(route) != Some(false))
            });
            if child.is_none() { self.input.revoke(route); }
            state.editing = child.is_some_and(|d| d.state.editing);
            state.focused = child.is_some();
            state.key_listeners = child.is_some();
            state.inner_scroll_target = child.is_some();
        }
    }

    /// Control operations are mirrored only to live children. No tab-level
    /// navigation, browser action, file path or clipboard is broadcast.
    pub(in crate::gui) fn route(&self, msg: &ToContent, scroll: (f32, f32)) -> bool {
        match msg {
            ToContent::SetActive(_) | ToContent::Settings(_) | ToContent::TrimMemory
            | ToContent::Settle | ToContent::MemReport(_) | ToContent::PointerLeave { .. } => {
                for node in &self.nodes {
                    let Some(doc) = node.document.as_ref() else { continue };
                    if let ToContent::SetActive(active) = msg {
                        doc.handle.send(ToContent::SetActive(*active && !node.spec.clip.is_empty()));
                    } else {
                        doc.handle.send(msg.clone());
                    }
                }
            }
            &ToContent::PointerDown { x, y, button, mods, click_count } => {
                let hit = self.display.hit(x, y, scroll);
                let route = hit.map(|p| p.route);
                self.input.press.set(route);
                self.input.focus.set(route);
                self.input.revoked.set(hit.is_some_and(|p| !p.interactive));
                if let Some(hit) = hit {
                    self.input.point.set(self.display.document_point(hit, x, y));
                    self.send_at(hit, x, y, |x, y| ToContent::PointerDown { x, y, button, mods, click_count });
                    return true;
                }
            }
            &ToContent::PointerUp { x, y, button, mods, inside } => {
                let hit = self.display.hit(x, y, scroll);
                if let Some(press) = self.input.press.take() {
                    if let Some(layer) = self.display.layer(press) {
                        let inside = inside && hit.is_some_and(|p| p.route == press);
                        self.send_at(layer, x, y, |x, y| ToContent::PointerUp { x, y, button, mods, inside });
                    }
                    return true;
                }
                if hit.is_some() { return true; }
            }
            &ToContent::PointerMove { x, y, mods } => {
                if let Some(hit) = self.display.hit(x, y, scroll) {
                    self.send_at(hit, x, y, |x, y| ToContent::PointerMove { x, y, mods });
                    return true;
                }
            }
            &ToContent::TouchScroll { x, y, dx, dy } => {
                if let Some(route) = self.input.drag.get() {
                    if let (Some(p), Some(doc)) = (self.display.layer(route), self.document(route)) {
                        let (x, y) = self.display.point(p, x, y);
                        let (dx, dy) = crate::gui::touch::frame_step(self.input.vertical.get(), dx, dy);
                        self.input.allowance(route, dx, dy);
                        doc.handle.send(ToContent::TouchScroll {
                            x: x.clamp(0.0, doc.view.viewport.width),
                            y: y.clamp(0.0, doc.view.viewport.height), dx, dy,
                        });
                        return true;
                    }
                }
            }
            &ToContent::Wheel { x, y, dx, dy, mods, scrolled } => {
                if let Some(hit) = self.display.hit(x, y, scroll) {
                    if !scrolled { self.input.allowance(hit.route, dx, dy); }
                    self.send_at(hit, x, y, |x, y| ToContent::Wheel { x, y, dx, dy, mods, scrolled });
                    return true;
                }
            }
            ToContent::Key(_) | ToContent::Text(_) => {
                if let Some(route) = self.input.focus.get() {
                    if let Some(doc) = self.document(route).filter(|doc| {
                        !self.input.revoked.get() && doc.ready() && self.display.current(scroll)
                            && self.display.exposed(route, self.input.point.get()).is_some()
                    }) {
                        doc.handle.send(msg.clone());
                    }
                    return true;
                }
            }
            _ => {}
        }
        false
    }

    pub(in crate::gui) fn begin_scroll(&self, css: (f32, f32), scroll: (f32, f32), vertical: bool) -> bool {
        self.input.drag.set(None);
        self.input.remaining.set((0.0, 0.0));
        self.input.vertical.set(vertical);
        let mut layer = self.display.hit(css.0, css.1, scroll);
        while let Some(hit) = layer.filter(|h| h.interactive) {
            let Some(pos) = self.position(hit.route) else { return false };
            let Some(doc) = &self.nodes[pos].document else { return false };
            let (mx, my) = doc.bounds();
            let viewport = if vertical { !doc.state.scroll_lock_y && my > 0.0 } else { !doc.state.scroll_lock_x && mx > 0.0 };
            let local = self.display.point(hit, css.0, css.1);
            let inner = doc.frame.as_ref().is_some_and(|f| f.scroll_container_at_axis(local, doc.scroll, vertical));
            if viewport || inner {
                self.input.drag.set(Some(hit.route));
                return true;
            }
            // An unscrollable nested frame yields to its closest scrollable
            // ancestor, even when both live in different services.
            layer = self.display.layer(self.nodes[pos].owner);
        }
        false
    }

    pub(super) fn scroll_by(&mut self, app: &mut App, pos: usize, dx: f32, dy: f32) {
        let Some(doc) = self.nodes[pos].document.as_mut() else { return };
        let (dx, dy) = self.input.consume(Route::of(&doc.handle), dx, dy);
        if dx == 0.0 && dy == 0.0 { return; }
        let (x, y) = doc.scroll;
        doc.scroll_to(x + if doc.state.scroll_lock_x { 0.0 } else { dx },
                      y + if doc.state.scroll_lock_y { 0.0 } else { dy });
        let (dx, dy) = (dx - (doc.scroll.0 - x), dy - (doc.scroll.1 - y));
        if dx.abs() < 0.01 && dy.abs() < 0.01 { return; }
        let Some(tab) = app.tab() else { return };
        let (dx, dy) = (if tab.state.scroll_lock_x { 0.0 } else { dx }, if tab.state.scroll_lock_y { 0.0 } else { dy });
        if !app.chain_touch_scroll(dx, dy) {
            app.scroll_by(dx, dy);
        }
    }
}
