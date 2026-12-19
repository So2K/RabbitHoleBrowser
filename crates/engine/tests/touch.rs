//! Touch input through the engine entry points the Android UI uses:
//! `Engine::touch`, `touch_pointer_cancel`, `touch_listeners`,
//! `uses_touch_action` and the compatibility mouse events of a tap.

use rabbithole_engine::net::Url;
use rabbithole_engine::{ClickAction, Engine, Modifiers, Page, TouchAction, TouchPhase, Viewport};

const CSS_RESET: &str = "<style>html,body{margin:0;padding:0;font-size:16px;line-height:20px}</style>";

fn with_logger(body: &str) -> String {
    body.replace("@@LOGGER@@", LOGGER)
}

fn engine() -> Engine {
    let mut e = Engine::new_bundled_fonts_only();
    e.scripting = true;
    e.loader.load_scripts = true;
    e
}

fn load(engine: &mut Engine, body: &str) -> Page {
    let html = format!("<!doctype html><html><head>{CSS_RESET}</head><body>{body}</body></html>");
    let url = Url::parse("https://example.test/dir/page.html").unwrap();
    let mut page = engine.load_html(&html, url, Viewport { width: 800.0, height: 600.0 });
    page.pointer.touch_compat = true;
    page
}

fn eval(engine: &Engine, page: &mut Page, js: &str) -> String {
    engine.eval_in_page(page, js).trim_matches(|c| c == '\'' || c == '"').to_string()
}

const M: Modifiers = Modifiers { ctrl: false, shift: false, alt: false, meta: false };

fn start(e: &Engine, p: &mut Page, x: f32, y: f32) -> rabbithole_engine::TouchResult {
    e.touch(p, TouchPhase::Start, 0, x, y, M, true)
}
fn mv(e: &Engine, p: &mut Page, x: f32, y: f32) -> rabbithole_engine::TouchResult {
    e.touch(p, TouchPhase::Move, 0, x, y, M, true)
}
fn end(e: &Engine, p: &mut Page, x: f32, y: f32) -> rabbithole_engine::TouchResult {
    e.touch(p, TouchPhase::End, 0, x, y, M, true)
}

/// The embedder's tap path after `Touch End`: hover, press, release.
fn compat_tap(e: &Engine, p: &mut Page, x: f32, y: f32) -> rabbithole_engine::pointer::PointerUp {
    e.pointer_move(p, x, y, M);
    e.pointer_down(p, x, y, 0, M);
    e.pointer_up(p, x, y, 0, M)
}

const LOGGER: &str = r#"
<script>
window.log = [];
window.record = (el, types, extra) => types.forEach(t => el.addEventListener(t, ev => {
  log.push(ev.type + (extra ? extra(ev) : ''));
}));
const ALL_POINTER = ['pointerover','pointerenter','pointerdown','pointermove','pointerup','pointercancel','pointerout','pointerleave','gotpointercapture','lostpointercapture'];
const ALL_TOUCH = ['touchstart','touchmove','touchend','touchcancel'];
const ALL_MOUSE = ['mouseover','mouseenter','mousemove','mousedown','mouseup','click','focus'];
</script>"#;

#[test]
fn tap_event_order_and_compat_mouse_events() {
    let mut e = engine();
    let mut p = load(&mut e, &with_logger(r#"<button id=b style="position:absolute;left:0;top:0;width:100px;height:50px">go</button>@@LOGGER@@
      <script>record(b, [...ALL_POINTER, ...ALL_TOUCH, ...ALL_MOUSE]);</script>"#));
    let s = start(&e, &mut p, 20.0, 20.0);
    assert!(!s.prevented);
    assert_eq!(s.touch_action, TouchAction::AUTO);
    mv(&e, &mut p, 21.0, 21.0);
    end(&e, &mut p, 21.0, 21.0);
    let up = compat_tap(&e, &mut p, 21.0, 21.0);
    assert!(up.clicked.is_some());
    assert_eq!(eval(&e, &mut p, "log.join(',')"),
        "pointerover,pointerenter,pointerdown,touchstart,gotpointercapture,pointermove,touchmove,pointerup,lostpointercapture,pointerout,pointerleave,touchend,mouseover,mouseenter,mousemove,mousedown,focus,mouseup,click");
}

#[test]
fn touch_pointer_event_attributes() {
    let mut e = engine();
    let mut p = load(&mut e, &with_logger(r#"<div id=d style="position:absolute;left:0;top:0;width:300px;height:300px"></div>@@LOGGER@@
      <script>
      window.rec = [];
      for (const t of ['pointerdown','pointermove','pointerup']) d.addEventListener(t, ev => rec.push([ev.type, ev.pointerType, ev.pointerId, ev.isPrimary, ev.button, ev.buttons, ev.pressure, ev.width >= 1 && ev.height >= 1, ev.clientX, ev.clientY, ev.pageX, ev.pageY, ev.cancelable, ev instanceof PointerEvent].join(':')));
      </script>"#));
    p.page_scroll = (0.0, 40.0);
    start(&e, &mut p, 30.0, 40.0);
    mv(&e, &mut p, 35.0, 45.0);
    end(&e, &mut p, 35.0, 45.0);
    assert_eq!(eval(&e, &mut p, "rec.join('|')"),
        "pointerdown:touch:2:true:0:1:0.5:true:30:40:30:80:true:true|pointermove:touch:2:true:-1:1:0.5:true:35:45:35:85:true:true|pointerup:touch:2:true:0:0:0:true:35:45:35:85:true:true");
}

#[test]
fn touchend_prevent_default_swallows_click_and_navigation() {
    let mut e = engine();
    let mut p = load(&mut e, &with_logger(r#"<a id=a href="/next" style="position:absolute;left:0;top:0;width:100px;height:50px;display:block">link</a>
      <input id=i style="position:absolute;left:0;top:100px;width:100px;height:30px">@@LOGGER@@
      <script>record(a, [...ALL_MOUSE, 'touchend']); a.addEventListener('touchend', ev => ev.preventDefault());</script>"#));
    start(&e, &mut p, 10.0, 10.0);
    let r = end(&e, &mut p, 10.0, 10.0);
    assert!(r.prevented);
    e.pointer_move(&mut p, 10.0, 10.0, M);
    let down = e.pointer_down(&mut p, 10.0, 10.0, 0, M);
    assert!(down.prevented);
    let up = e.pointer_up(&mut p, 10.0, 10.0, 0, M);
    assert!(up.clicked.is_none());
    assert_eq!(up.action, ClickAction::None);
    assert!(up.outcome.navigation.is_none());
    assert_eq!(eval(&e, &mut p, "log.join(',')"), "touchend");
    // The next tap is not swallowed.
    start(&e, &mut p, 150.0, 10.0);
    end(&e, &mut p, 150.0, 10.0);
    let up = compat_tap(&e, &mut p, 10.0, 10.0);
    assert!(matches!(up.action, ClickAction::Navigate { .. }) || up.clicked.is_some());
}

#[test]
fn touchstart_prevent_default_swallows_the_tap() {
    let mut e = engine();
    let mut p = load(&mut e, &with_logger(r#"<button id=b style="position:absolute;left:0;top:0;width:100px;height:50px">go</button>
      <input id=i style="position:absolute;left:0;top:100px;width:100px;height:30px">@@LOGGER@@
      <script>record(b, ['click','mousedown']); b.addEventListener('touchstart', ev => ev.preventDefault());</script>"#));
    assert!(start(&e, &mut p, 10.0, 10.0).prevented);
    end(&e, &mut p, 10.0, 10.0);
    let up = compat_tap(&e, &mut p, 10.0, 10.0);
    assert!(up.clicked.is_none());
    assert_eq!(eval(&e, &mut p, "log.length"), "0");
}

#[test]
fn slider_set_pointer_capture_receives_moves_outside_the_element() {
    let mut e = engine();
    let mut p = load(&mut e, &with_logger(r#"<div id=thumb style="position:absolute;left:0;top:0;width:50px;height:50px"></div>
      <div id=other style="position:absolute;left:100px;top:0;width:200px;height:50px"></div>@@LOGGER@@
      <script>
      let err = 'none';
      thumb.addEventListener('pointerdown', ev => { try { thumb.setPointerCapture(ev.pointerId); } catch (x) { err = x.name; } log.push('has:' + thumb.hasPointerCapture(ev.pointerId)); });
      record(thumb, ['gotpointercapture','pointermove','pointerup','lostpointercapture'], ev => ev.target === thumb ? '' : '!');
      record(other, ['pointerover','pointermove']);
      </script>"#));
    start(&e, &mut p, 10.0, 10.0);
    mv(&e, &mut p, 200.0, 20.0);
    mv(&e, &mut p, 250.0, 20.0);
    end(&e, &mut p, 250.0, 20.0);
    assert_eq!(eval(&e, &mut p, "err"), "none");
    assert_eq!(eval(&e, &mut p, "log.join(',')"),
        "has:true,gotpointercapture,pointermove,pointermove,pointerup,lostpointercapture");
    assert_eq!(eval(&e, &mut p, "thumb.hasPointerCapture(2)"), "false");
}

#[test]
fn implicit_capture_without_explicit_set() {
    let mut e = engine();
    let mut p = load(&mut e, &with_logger(r#"<div id=a style="position:absolute;left:0;top:0;width:50px;height:50px"></div>
      <div id=b style="position:absolute;left:100px;top:0;width:200px;height:50px"></div>@@LOGGER@@
      <script>
      a.addEventListener('pointerdown', ev => log.push('has:' + a.hasPointerCapture(ev.pointerId)));
      record(a, ['pointermove','pointerup','pointerout','pointerleave']);
      record(b, ['pointermove','pointerover','pointerenter']);
      </script>"#));
    start(&e, &mut p, 10.0, 10.0);
    mv(&e, &mut p, 200.0, 20.0);
    end(&e, &mut p, 200.0, 20.0);
    assert_eq!(eval(&e, &mut p, "log.join(',')"), "has:true,pointermove,pointerup,pointerout,pointerleave");
}

#[test]
fn release_pointer_capture_sends_moves_to_the_element_under_the_finger() {
    let mut e = engine();
    let mut p = load(&mut e, &with_logger(r#"<div id=a style="position:absolute;left:0;top:0;width:50px;height:50px"></div>
      <div id=b style="position:absolute;left:100px;top:0;width:200px;height:50px"></div>@@LOGGER@@
      <script>
      a.addEventListener('pointerdown', ev => a.releasePointerCapture(ev.pointerId));
      record(a, ['gotpointercapture','pointermove','pointerout','pointerleave','lostpointercapture']);
      record(b, ['pointermove','pointerover','pointerenter','pointerup']);
      </script>"#));
    start(&e, &mut p, 10.0, 10.0);
    mv(&e, &mut p, 200.0, 20.0);
    end(&e, &mut p, 200.0, 20.0);
    assert_eq!(eval(&e, &mut p, "log.join(',')"), "pointerout,pointerleave,pointerover,pointerenter,pointermove,pointerup");
}

#[test]
fn non_passive_touchmove_cancellation_is_reported() {
    let mut e = engine();
    let mut p = load(&mut e, &with_logger(r#"<div id=card style="position:absolute;left:0;top:0;width:300px;height:300px"></div>@@LOGGER@@
      <script>card.addEventListener('touchmove', ev => ev.preventDefault(), {passive: false});</script>"#));
    start(&e, &mut p, 10.0, 10.0);
    assert!(mv(&e, &mut p, 60.0, 10.0).prevented);
    // Not cancelable: no cancellation reported.
    assert!(!e.touch(&mut p, TouchPhase::Move, 0, 70.0, 10.0, M, false).prevented);
    end(&e, &mut p, 70.0, 10.0);
    assert_eq!(e.touch_listeners(&p), (true, true));
}

#[test]
fn passive_listeners_cannot_cancel() {
    let mut e = engine();
    let mut p = load(&mut e, &with_logger(r#"<div id=card style="position:absolute;left:0;top:0;width:300px;height:300px"></div>@@LOGGER@@
      <script>card.addEventListener('touchmove', ev => { ev.preventDefault(); log.push('d' + ev.defaultPrevented); }, {passive: true});</script>"#));
    start(&e, &mut p, 10.0, 10.0);
    assert!(!mv(&e, &mut p, 60.0, 10.0).prevented);
    assert_eq!(eval(&e, &mut p, "log.join(',')"), "dfalse");
    assert_eq!(e.touch_listeners(&p), (false, true));
}

#[test]
fn window_document_and_body_listeners_are_passive_by_default() {
    let mut e = engine();
    let mut p = load(&mut e, &with_logger(r#"<div id=card style="position:absolute;left:0;top:0;width:300px;height:300px"></div>@@LOGGER@@
      <script>
      for (const t of [window, document, document.body]) for (const type of ['touchstart', 'touchmove']) t.addEventListener(type, ev => ev.preventDefault());
      </script>"#));
    assert!(!start(&e, &mut p, 10.0, 10.0).prevented);
    assert!(!mv(&e, &mut p, 60.0, 10.0).prevented);
    assert_eq!(e.touch_listeners(&p), (false, true));
    end(&e, &mut p, 60.0, 10.0);
    // An explicit non-passive window listener can cancel.
    eval(&e, &mut p, "window.addEventListener('touchstart', ev => ev.preventDefault(), {passive:false})");
    assert!(start(&e, &mut p, 10.0, 10.0).prevented);
    assert_eq!(e.touch_listeners(&p).0, true);
}

#[test]
fn browser_takes_the_gesture_pointercancel_then_non_cancelable_touch_events() {
    let mut e = engine();
    let mut p = load(&mut e, &with_logger(r#"<div id=card style="position:absolute;left:0;top:0;width:300px;height:300px"></div>@@LOGGER@@
      <script>
      record(card, [...ALL_POINTER, ...ALL_TOUCH, 'click', 'mousedown'], ev => ev.type.startsWith('touch') ? ':' + ev.cancelable : '');
      card.addEventListener('touchmove', ev => ev.preventDefault());
      </script>"#));
    start(&e, &mut p, 10.0, 10.0);
    mv(&e, &mut p, 60.0, 10.0);
    e.touch_pointer_cancel(&mut p, 0, M);
    let r = e.touch(&mut p, TouchPhase::Move, 0, 90.0, 10.0, M, false);
    assert!(!r.prevented);
    let r = end(&e, &mut p, 90.0, 10.0);
    assert!(!r.prevented);
    assert_eq!(eval(&e, &mut p, "log.join(',')"),
        "pointerover,pointerenter,pointerdown,touchstart:true,gotpointercapture,pointermove,touchmove:true,pointercancel,pointerout,pointerleave,lostpointercapture,touchmove:false,touchend:false");
    // After the sequence the pointer is gone.
    assert_eq!(eval(&e, &mut p, "(() => { try { card.setPointerCapture(2); return 'ok'; } catch (x) { return x.name; } })()"), "NotFoundError");
}

#[test]
fn touch_cancel_dispatches_pointercancel_and_touchcancel() {
    let mut e = engine();
    let mut p = load(&mut e, &with_logger(r#"<div id=card style="position:absolute;left:0;top:0;width:300px;height:300px"></div>@@LOGGER@@
      <script>record(card, [...ALL_POINTER, ...ALL_TOUCH]);</script>"#));
    start(&e, &mut p, 10.0, 10.0);
    e.touch(&mut p, TouchPhase::Cancel, 0, 10.0, 10.0, M, false);
    assert_eq!(eval(&e, &mut p, "log.join(',')"),
        "pointerover,pointerenter,pointerdown,touchstart,gotpointercapture,pointercancel,pointerout,pointerleave,lostpointercapture,touchcancel");
}

#[test]
fn touch_events_target_touchstart_element_and_carry_touch_lists() {
    let mut e = engine();
    let mut p = load(&mut e, &with_logger(r#"<div id=a style="position:absolute;left:0;top:0;width:50px;height:400px"></div>
      <div id=b style="position:absolute;left:100px;top:0;width:200px;height:50px"></div>@@LOGGER@@
      <script>
      for (const type of ALL_TOUCH) document.addEventListener(type, ev => {
        const t = (ev.changedTouches[0]);
        log.push([ev.type, ev.target.id, ev.touches.length, ev.targetTouches.length, ev.changedTouches.length, t.identifier, t.target.id, t.clientX, t.clientY, t.pageX, t.pageY, t.screenX, t.radiusX > 0, t instanceof Touch, ev instanceof UIEvent, ev instanceof TouchEvent].join(':'));
      }, {passive: true});
      </script>"#));
    p.page_scroll = (0.0, 100.0);
    start(&e, &mut p, 10.0, 10.0);
    mv(&e, &mut p, 200.0, 20.0);
    // Chrome keeps the removed node as the target.
    eval(&e, &mut p, "a.remove()");
    end(&e, &mut p, 200.0, 25.0);
    let log = eval(&e, &mut p, "log.join('|')");
    let parts: Vec<_> = log.split('|').collect();
    assert_eq!(parts[0], "touchstart:a:1:1:1:0:a:10:10:10:110:10:true:true:true:true");
    assert_eq!(parts[1], "touchmove:a:1:1:1:0:a:200:20:200:120:200:true:true:true:true");
    // Removed from the document: the event only reaches its detached tree.
    assert_eq!(log.matches("touchend").count(), 0);
}

#[test]
fn removed_target_still_receives_touchend() {
    let mut e = engine();
    let mut p = load(&mut e, &with_logger(r#"<div id=a style="position:absolute;left:0;top:0;width:50px;height:50px"></div>@@LOGGER@@
      <script>for (const t of ALL_TOUCH) a.addEventListener(t, ev => log.push(ev.type + ':' + ev.changedTouches[0].target.id + ':' + ev.touches.length));</script>"#));
    start(&e, &mut p, 10.0, 10.0);
    eval(&e, &mut p, "a.remove()");
    mv(&e, &mut p, 300.0, 300.0);
    end(&e, &mut p, 300.0, 300.0);
    assert_eq!(eval(&e, &mut p, "log.join(',')"), "touchstart:a:1,touchmove:a:1,touchend:a:0");
}

#[test]
fn touch_and_touch_event_constructors() {
    let mut e = engine();
    let mut p = load(&mut e, r#"<div id=a></div>"#);
    let js = r#"(() => {
      const t = new Touch({identifier: 7, target: a, clientX: 3, clientY: 4, pageX: 5, pageY: 6, radiusX: 2, force: 0.5});
      const ev = new TouchEvent('touchstart', {touches: [t], targetTouches: [t], changedTouches: [t], cancelable: true, bubbles: true, ctrlKey: true});
      let got = 0;
      a.addEventListener('touchstart', e => { got = e.touches.length + e.changedTouches[0].identifier; e.preventDefault(); });
      const handled = a.dispatchEvent(ev);
      return [t.identifier, t.target === a, t.clientX, t.pageY, t.radiusX, t.radiusY, t.rotationAngle, t.force,
        ev instanceof UIEvent, ev.ctrlKey, ev.touches[0] === t, ev.touches.length, ev.cancelable, got, handled, ev.defaultPrevented,
        new TouchEvent('touchend').touches.length].join(',');
    })()"#;
    assert_eq!(eval(&e, &mut p, js), "7,true,3,6,2,0,0,0.5,true,true,true,1,true,8,false,true,0");
}

#[test]
fn ontouchstart_presence_follows_the_touch_surface() {
    let mut e = engine();
    let mut p = load(&mut e, r#"<div id=a></div>"#);
    let r = eval(&e, &mut p, "['ontouchstart' in window, 'ontouchstart' in document, 'ontouchstart' in a, typeof window.TouchEvent, navigator.maxTouchPoints].join(',')");
    eprintln!("touch surface: {r}");
    assert!(r.contains("function"));
}

fn action_page(e: &mut Engine, body: &str) -> Page {
    load(e, body)
}

fn action_at(e: &Engine, p: &mut Page, x: f32, y: f32) -> TouchAction {
    let r = start(e, p, x, y);
    e.touch(p, TouchPhase::Cancel, 0, x, y, M, false);
    r.touch_action
}

#[test]
fn touch_action_values_and_pan_decisions() {
    let mut e = engine();
    let mut p = action_page(&mut e, r#"
      <div id=none style="touch-action:none;position:absolute;left:0;top:0;width:100px;height:50px"></div>
      <div id=pany style="touch-action:pan-y;position:absolute;left:0;top:60px;width:100px;height:50px"></div>
      <div id=panx style="touch-action:pan-x pinch-zoom;position:absolute;left:0;top:120px;width:100px;height:50px"></div>
      <div id=manip style="touch-action:manipulation;position:absolute;left:0;top:180px;width:100px;height:50px"></div>
      <div id=auto style="position:absolute;left:0;top:240px;width:100px;height:50px"></div>
      <div id=outer style="touch-action:pan-x;position:absolute;left:0;top:300px;width:100px;height:100px">
        <div id=inner style="touch-action:pan-y;width:100px;height:50px"></div>
        <div id=child style="top:60px;width:100px;height:30px;position:absolute"><span id=leaf style="display:block;height:20px"></span></div>
      </div>
      <div id=contents style="touch-action:none;display:contents"><div id=under style="position:absolute;left:200px;top:0;width:50px;height:50px"></div></div>
    "#);
    let none = action_at(&e, &mut p, 10.0, 10.0);
    assert_eq!(none, TouchAction::NONE);
    assert!(!none.allows_pan(true) && !none.allows_pan(false));
    let pany = action_at(&e, &mut p, 10.0, 70.0);
    assert_eq!(pany, TouchAction::PAN_Y);
    assert!(pany.allows_pan(true) && !pany.allows_pan(false));
    let panx = action_at(&e, &mut p, 10.0, 130.0);
    assert_eq!(panx, TouchAction::PAN_X | TouchAction::PINCH);
    assert!(panx.allows_pan(false) && !panx.allows_pan(true));
    let manip = action_at(&e, &mut p, 10.0, 190.0);
    assert_eq!(manip, TouchAction::MANIPULATION);
    assert!(manip.allows_pan(true) && manip.allows_pan(false));
    assert_eq!(action_at(&e, &mut p, 10.0, 250.0), TouchAction::AUTO);
    // Nested: pan-x intersected with pan-y leaves nothing.
    assert_eq!(action_at(&e, &mut p, 10.0, 310.0), TouchAction::NONE);
    // Inherited through ancestors: the child under `outer` is limited to pan-x.
    assert_eq!(action_at(&e, &mut p, 10.0, 365.0), TouchAction::PAN_X);
    // display:contents ancestors still apply.
    assert_eq!(action_at(&e, &mut p, 210.0, 10.0), TouchAction::NONE);
    assert!(e.uses_touch_action(&p));
}

#[test]
fn uses_touch_action_is_false_without_declarations() {
    let mut e = engine();
    let mut p = load(&mut e, r#"<div id=a style="touch-action:auto">x</div>"#);
    assert!(!e.uses_touch_action(&p));
    eval(&e, &mut p, "a.style.touchAction = 'none'");
    e.tick(&mut p);
    let _ = start(&e, &mut p, 5.0, 5.0);
    assert!(e.uses_touch_action(&p));
}

#[test]
fn hover_state_only_in_compat_mode() {
    let mut e = engine();
    let mut p = load(&mut e, &with_logger(r#"<style>#a:hover{background:red}</style><div id=a style="position:absolute;left:0;top:0;width:50px;height:50px"></div>@@LOGGER@@
      <script>record(a, ['pointerover','pointermove','mouseover','mousemove','mouseout','pointerout']);</script>"#));
    e.pointer_move(&mut p, 10.0, 10.0, M);
    e.pointer_leave(&mut p, M);
    assert_eq!(eval(&e, &mut p, "log.length"), "0");
    assert!(p.pointer.hover.is_none());
}

#[test]
fn desktop_mode_is_unchanged() {
    let mut e = engine();
    let mut p = load(&mut e, &with_logger(r#"<button id=b style="position:absolute;left:0;top:0;width:100px;height:50px">go</button>@@LOGGER@@
      <script>record(b, [...ALL_POINTER.filter(t => !t.includes('capture')), 'mousedown', 'mouseup', 'click']);</script>"#));
    p.pointer.touch_compat = false;
    let up = e.click_at(&mut p, 10.0, 10.0, M);
    assert!(up.clicked.is_some());
    assert_eq!(eval(&e, &mut p, "log.join(',')"),
        "pointerover,pointerenter,pointermove,pointerdown,mousedown,pointerup,mouseup,click");
}

#[test]
fn iframe_sequence_goes_to_the_frame_document_with_frame_local_coordinates() {
    let mut e = engine();
    let mut p = load(&mut e, r#"
      <iframe id=frame style="position:absolute;left:100px;top:50px;border:0;width:200px;height:200px"
        srcdoc="<!doctype html><body style='margin:0'><div id=inner style='width:200px;height:200px;touch-action:pan-y'></div><script>
          window.log = [];
          for (const t of ['pointerdown','pointermove','pointerup','touchstart','touchmove','touchend']) inner.addEventListener(t, ev => { const c = ev.changedTouches ? ev.changedTouches[0] : ev; log.push(ev.type + ':' + c.clientX + ',' + c.clientY + ':' + (ev.pointerType || c.target.id)); });
          document.title = 'ready';
        </script>"></iframe>
      <div id=outside style="position:absolute;left:0;top:0;width:50px;height:50px"></div>"#);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while p.frames_loading() && std::time::Instant::now() < deadline {
        e.tick(&mut p);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!p.frames_loading());
    let frame = p.doc.element_by_id("frame").unwrap();
    let s = start(&e, &mut p, 130.0, 80.0);
    assert_eq!(s.target, Some(frame));
    assert_eq!(s.touch_action, TouchAction::PAN_Y);
    // The finger leaves the frame; the sequence still belongs to it.
    mv(&e, &mut p, 20.0, 20.0);
    end(&e, &mut p, 20.0, 20.0);
    let title = eval(&e, &mut p, "frame.contentWindow.log.join('|')");
    let first = title.split('|').next().unwrap();
    assert_eq!(first, "pointerdown:30,30:touch");
    assert!(title.contains("touchstart:30,30:inner"), "{title}");
    assert!(title.contains("touchmove:-80,-30:inner"), "{title}");
    assert!(title.contains("touchend:-80,-30:inner"), "{title}");
    assert!(e.touch_listeners(&p).1);
    assert!(e.uses_touch_action(&p));
}

#[test]
fn boundary_events_after_pointerup_report_no_buttons() {
    let mut e = engine();
    let mut p = load(&mut e, &with_logger(r#"<div id=d style="position:absolute;left:0;top:0;width:300px;height:300px"></div>@@LOGGER@@
      <script>for (const t of ['pointerup','lostpointercapture','pointerout','pointerleave','pointerdown']) d.addEventListener(t, ev => log.push(ev.type + ':' + ev.buttons));</script>"#));
    start(&e, &mut p, 10.0, 10.0);
    end(&e, &mut p, 10.0, 10.0);
    assert_eq!(eval(&e, &mut p, "log.join(',')"), "pointerdown:1,pointerup:0,lostpointercapture:0,pointerout:0,pointerleave:0");
}

#[test]
fn touch_idl_surface_is_on_the_prototypes() {
    let mut e = engine();
    let mut p = load(&mut e, "<div id=a></div>");
    let js = r#"(() => {
      const names = ['touches', 'targetTouches', 'changedTouches', 'ctrlKey', 'altKey'].map(k => Object.getOwnPropertyDescriptor(TouchEvent.prototype, k).get.name);
      const t = new Touch({identifier: 1, target: a, altitudeAngle: 0.1});
      return [names.join('/'), Object.getOwnPropertyDescriptor(Touch.prototype, 'identifier').get.name,
        t.altitudeAngle === Math.fround(0.1), typeof new TouchEvent('x').getModifierState, new TouchEvent('x').hasOwnProperty('touches')].join(',');
    })()"#;
    assert_eq!(eval(&e, &mut p, js), "get touches/get targetTouches/get changedTouches/get ctrlKey/get altKey,get identifier,true,function,false");
}

#[test]
fn compatibility_mouse_move_precedes_the_button_press() {
    let mut e = engine();
    let mut p = load(&mut e, &with_logger(r#"<div id=d style="width:100px;height:50px"></div>@@LOGGER@@
      <script>record(d, ['mouseover','mouseenter','mousemove','mousedown','mouseup','click'], ev => ':' + ev.buttons);</script>"#));
    start(&e, &mut p, 10.0, 10.0);
    end(&e, &mut p, 10.0, 10.0);
    compat_tap(&e, &mut p, 10.0, 10.0);
    assert_eq!(eval(&e, &mut p, "log.join(',')"), "mouseover:0,mouseenter:0,mousemove:0,mousedown:1,mouseup:0,click:0");
}

#[test]
fn compat_click_is_a_touch_pointer_event() {
    let mut e = engine();
    let mut p = load(&mut e, &with_logger(r#"<button id=b style="position:absolute;left:0;top:0;width:100px;height:50px">go</button>@@LOGGER@@
      <script>b.addEventListener('click', ev => log.push([ev instanceof PointerEvent, ev.pointerType, ev.pointerId, ev.detail, ev.buttons].join(':')));</script>"#));
    start(&e, &mut p, 10.0, 10.0);
    end(&e, &mut p, 10.0, 10.0);
    compat_tap(&e, &mut p, 10.0, 10.0);
    assert_eq!(eval(&e, &mut p, "log.join(',')"), "true:touch:2:1:0");
}

#[test]
fn cancelled_pointerdown_suppresses_compat_mousedown_but_not_click() {
    let mut e = engine();
    let mut p = load(&mut e, &with_logger(r#"<button id=b style="position:absolute;left:0;top:0;width:100px;height:50px">go</button>@@LOGGER@@
      <script>record(b, ['mouseover','mousemove','mousedown','mouseup','click']);
      b.addEventListener('pointerdown', ev => ev.preventDefault());</script>"#));
    start(&e, &mut p, 10.0, 10.0);
    end(&e, &mut p, 10.0, 10.0);
    let up = compat_tap(&e, &mut p, 10.0, 10.0);
    assert!(up.clicked.is_some());
    assert_eq!(eval(&e, &mut p, "log.join(',')"), "click");
}

#[test]
fn a_tap_does_not_leave_a_hovering_mouse_for_layout_to_refresh() {
    let mut e = engine();
    let mut p = load(&mut e, r#"
        <div id=box style="width:160px;height:120px"></div>
        <script>
        window.seen = [];
        const box = document.getElementById("box");
        for (const type of ["mouseover", "mouseout", "mouseenter", "mouseleave"]) {
            box.addEventListener(type, ev => seen.push(ev.type + "-" + ev.target.id));
        }
        box.onmouseup = () => {
            if (!box.firstChild) box.innerHTML = '<div id=child style="width:160px;height:120px"></div>';
        };
        </script>"#);
    start(&e, &mut p, 20.0, 20.0);
    end(&e, &mut p, 20.0, 20.0);
    compat_tap(&e, &mut p, 20.0, 20.0);
    // A mixed-input embedder may enable compatibility mode just for the tap.
    p.pointer.touch_compat = false;
    e.tick(&mut p);
    e.tick(&mut p);
    assert_eq!(eval(&e, &mut p, "seen.join(',')"), "mouseover-box,mouseenter-box");
    p.pointer.touch_compat = true;
    start(&e, &mut p, 20.0, 20.0);
    end(&e, &mut p, 20.0, 20.0);
    compat_tap(&e, &mut p, 20.0, 20.0);
    assert_eq!(eval(&e, &mut p, "seen.join(',')"), "mouseover-box,mouseenter-box,mouseout-box,mouseover-child");
}
