//! The task watchdog counts the CPU time of the tab thread. That thread
//! sleeps while the raster workers shade a parallel draw, so drawing costs a
//! script almost nothing (a small share of the wait); a script that never ends
//! is still stopped.
//!
//! The budgets are a fraction of the time the same draws take on the machine
//! running the test.
use crate::tests::{run, setup, MockEnv};
use crate::ScriptHost;
use rabbithole_gfx::Rect;
use rabbithole_js::realm::thread_cpu_time;
use std::time::Duration;

/// A full-target draw of 512x512 with a long fragment shader: well above the
/// work at which a draw runs on several threads. `paint` draws in red level
/// `n`.
const PRELUDE: &str = r#"
  window.log = [];
  const canvas = document.getElementById('c');
  const gl = canvas.getContext('webgl', { preserveDrawingBuffer: !!window.preserve });
  function compile(kind, source) { const s = gl.createShader(kind); gl.shaderSource(s, source); gl.compileShader(s); return s; }
  let body = '';
  for (let i = 0; i < 40; i++) body += 'x = sin(x * ' + (i + 1) + '.5 + uv.x) * 0.5 + 0.5;';
  const p = gl.createProgram();
  gl.attachShader(p, compile(gl.VERTEX_SHADER, 'attribute vec2 a;varying vec2 uv;void main(){uv=a*0.5+0.5;gl_Position=vec4(a,0.0,1.0);}'));
  gl.attachShader(p, compile(gl.FRAGMENT_SHADER, 'precision mediump float;varying vec2 uv;uniform float red;void main(){float x = uv.y;' + body + 'gl_FragColor=vec4(red, x * 0.001, 0.0, 1.0);}'));
  gl.linkProgram(p); gl.useProgram(p);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
  gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0); gl.enableVertexAttribArray(0);
  const red = gl.getUniformLocation(p, 'red');
  window.paint = (n) => { gl.uniform1f(red, n / 255); gl.drawArrays(gl.TRIANGLES, 0, 3); };
  window.pixel = () => { const px = new Uint8Array(4); gl.readPixels(7, 7, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, px); return px[0]; };
  // The picture the canvas shows, as a 2D canvas gets it.
  window.seen = () => { const c2 = document.getElementById('r').getContext('2d'); c2.drawImage(canvas, 0, 0); return c2.getImageData(7, 7, 1, 1).data[0]; };
"#;

struct Page {
    env: MockEnv,
    host: ScriptHost,
    now: f64,
}

impl Page {
    fn new(vars: &str) -> Page {
        Page::sized(vars, 512)
    }

    fn sized(vars: &str, height: u32) -> Page {
        let (mut env, mut host) = setup(&format!("<div style='height:5000px'></div><canvas id=c width=512 height={height}></canvas><canvas id=r width=8 height=8></canvas>"));
        env.takes_canvas_surfaces = true;
        host.document_ready(&mut env);
        let canvas = env.doc.element_by_id("c").unwrap();
        env.rects.insert(canvas, Rect::new(0.0, 5000.0, 512.0, height as f32));
        run(&mut env, &mut host, &format!("{vars}{PRELUDE}"));
        Page { env, host, now: 1000.0 }
    }

    /// Runs the timers and animation frames of one more frame; returns the
    /// CPU time this thread spent on it.
    fn step(&mut self) -> Duration {
        self.now += 17.0;
        self.env.now = self.now;
        // (Without the clock, zero: the tests that use the time skip.)
        let start = thread_cpu_time().unwrap_or_default();
        self.host.run_timers(&mut self.env, self.now);
        // (On a busy machine a round of timers can end before the last one ran.)
        while self.host.next_due().is_some_and(|due| due <= self.now) {
            self.host.run_timers(&mut self.env, self.now);
        }
        self.host.run_jobs(&mut self.env);
        thread_cpu_time().unwrap_or_default().saturating_sub(start)
    }

    /// Runs `body` as one timer task.
    fn task(&mut self, body: &str) -> Duration {
        run(&mut self.env, &mut self.host, &format!("setTimeout(() => {{ {body} }}, 0)"));
        self.step()
    }

    /// Runs `body` as a task until raster workers did a draw of it: other
    /// tests of this process may hold them all.
    fn task_on_workers(&mut self, body: &str) {
        // (The bound only ends a hang.)
        let end = std::time::Instant::now() + Duration::from_secs(60);
        let before = crate::webgl::waited();
        loop {
            self.task(body);
            if crate::webgl::waited() > before {
                return;
            }
            assert!(std::time::Instant::now() < end, "no worker ever took a draw: {body}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn eval(&mut self, src: &str) -> String {
        run(&mut self.env, &mut self.host, &format!("console.log(String({src}))")).remove(0)
    }

    /// A number of draws that take about `total`, and the time they take. (The
    /// read at the end has them done: until then they only wait.)
    fn draws_lasting(&mut self, total: Duration) -> (usize, Duration) {
        let mut draws = 4;
        loop {
            let start = std::time::Instant::now();
            self.task(&format!("for (let i = 0; i < {draws}; i++) paint(10); pixel();"));
            let took = start.elapsed();
            if took >= total || draws >= 4000 {
                return (draws, took);
            }
            draws *= 2;
        }
    }

    fn timed_out(&self) -> bool {
        self.env.errors().iter().any(|e| e.contains("timed out"))
    }
}

/// Without a thread CPU clock the watchdog counts wall time, and with one
/// core no draw is parallel: `None`. Otherwise a test holds what it gets while
/// it runs, so that these tests run one after another: side by side their draws
/// ask for more raster workers than there may be, and the draws left without
/// any are shaded by the tab thread, in its own time.
fn measurable() -> Option<std::sync::MutexGuard<'static, ()>> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let can = thread_cpu_time().is_some() && std::thread::available_parallelism().map_or(1, |n| n.get()) > 1;
    can.then(|| ONE.lock().unwrap_or_else(|failed| failed.into_inner()))
}

#[test]
fn parallel_draws_do_not_use_up_the_task_budget() {
    let Some(_one) = measurable() else { return };
    let mut page = Page::new("window.preserve = true;");
    // Draws lasting far longer than the budget.
    let (draws, took) = page.draws_lasting(Duration::from_millis(1600));
    page.host.realm().set_task_budget(Some(took / 8));
    // (The short loop after the draws lets the watchdog look once more. A long
    // one would use the budget up by itself when every step of it collects.)
    page.task(&format!("for (let i = 0; i < {draws}; i++) paint(10); paint(200); pixel(); for (let i = 0; i < 1000; i++) {{}} log.push('done');"));
    assert!(!page.timed_out(), "{:?}", page.env.errors());
    page.host.realm().set_task_budget(Some(Duration::from_secs(30)));
    assert_eq!(page.eval("log.join() + ' ' + pixel()"), "done 200");
}

/// The other way round: a task whose own work is next to nothing is stopped
/// once it has waited for the workers as long as a task may.
#[test]
fn a_task_that_only_waits_for_the_workers_is_stopped_at_the_limit() {
    let Some(_one) = measurable() else { return };
    let mut page = Page::new("");
    // Limits far below and far above what the draws can take on any machine:
    // the time they took once says little about the next time on a busy one.
    let (short, long) = (Duration::from_millis(1), Duration::from_secs(3600));
    // (The read at the end: draws wait until something needs them done.)
    let all = "for (let i = 0; i < 4; i++) paint(10); pixel(); for (let i = 0; i < 1000; i++) {} log.push('done');";
    let before = crate::webgl::waited();
    page.host.realm().set_wait_limit(short);
    page.task(all);
    let waited = crate::webgl::waited() - before;
    assert!(waited > short, "the draws were not parallel: {waited:?}");
    assert!(page.timed_out(), "waited {waited:?}");
    page.env.logs.clear();
    page.host.realm().set_wait_limit(long);
    page.task(all);
    assert!(!page.timed_out(), "{:?}", page.env.errors());
}

#[test]
fn an_endless_script_is_still_stopped() {
    let mut page = Page::new("");
    page.host.realm().set_task_budget(Some(Duration::from_millis(300)));
    page.task("paint(10); for (;;) {}");
    assert!(page.timed_out(), "a loop after a draw: {:?}", page.env.errors());
    page.env.logs.clear();
    page.task("for (;;) { paint(10); for (let i = 0, x = 0; i < 1000000; i++) x += i; }");
    assert!(page.timed_out(), "a loop with draws: {:?}", page.env.errors());
}

/// A page whose canvas, out of sight, draws `draws` heavy draws per animation
/// frame, deferred: their cost comes up in the task that reads the canvas.
fn deferred_frame(draws: usize) -> Page {
    let mut page = Page::new("");
    // (No state change between frames: that would rasterise what waits.)
    page.task(&format!("paint(150); window.frames_ = 0; const tick = () => {{ for (let i = 0; i < (frames_ < 3 ? 1 : {draws}); i++) gl.drawArrays(gl.TRIANGLES, 0, 3); if (++frames_ < 8) requestAnimationFrame(tick); }}; requestAnimationFrame(tick);"));
    for _ in 0..12 {
        page.step();
    }
    assert_eq!(page.eval("frames_"), "8");
    page
}

#[test]
fn a_deferred_frame_replayed_in_a_task_does_not_use_up_its_budget() {
    let Some(_one) = measurable() else { return };
    let draws = Page::new("").draws_lasting(Duration::from_millis(1200)).0.min(200);
    let mut page = deferred_frame(draws);
    let start = std::time::Instant::now();
    page.task("log.push(seen());");
    let took = start.elapsed();
    let mut page = deferred_frame(draws);
    page.host.realm().set_task_budget(Some(took / 8));
    page.task("log.push(seen()); for (let i = 0; i < 1000; i++) {} log.push('done');");
    assert!(!page.timed_out(), "{:?}", page.env.errors());
    page.host.realm().set_task_budget(Some(Duration::from_secs(30)));
    assert_eq!(page.eval("log.join()"), "150,done");
}

// ------------------------------------------------------------------ bound --
// What a task itself spends is its budget, however it draws.

/// Short, because a parallel draw costs the tab thread little: the loop needs
/// hundreds of them to use it up.
const BUDGET: Duration = Duration::from_millis(20);

/// What a stopped task may have been counted: the budget, the grace period
/// (as long as the budget) and the work until the engine next looks.
const AT_MOST: Duration = Duration::from_millis(600);

impl Page {
    /// Runs `step` with `budget` and returns the CPU time it was counted.
    fn counted(&mut self, budget: Duration) -> Duration {
        self.host.realm().set_task_budget(Some(budget));
        let used = self.step();
        self.host.realm().set_task_budget(Some(Duration::from_secs(30)));
        used
    }

    fn check_stopped(&mut self, body: &str) {
        self.env.logs.clear();
        run(&mut self.env, &mut self.host, &format!("setTimeout(() => {{ {body} }}, 0)"));
        let start = std::time::Instant::now();
        let counted = self.counted(BUDGET);
        println!("BOUND {body}: {} draws, counted {counted:?}, {:?}", self.eval("n"), start.elapsed());
        assert!(self.timed_out(), "{body}: {:?}", self.env.errors());
        assert!(counted >= BUDGET / 2 && counted <= AT_MOST, "{body}: counted {counted:?}");
    }
}

/// A canvas 128 rows high: still drawn on several threads, at a quarter of
/// the cost.
fn low() -> Page {
    let mut page = Page::sized("", 128);
    page.task("window.n = 0; window.caught = 0;");
    page
}

#[test]
fn a_loop_of_parallel_draws_alone_is_stopped() {
    let Some(_one) = measurable() else { return };
    low().check_stopped("for (;;) { paint(10); n++; }");
}

#[test]
fn a_loop_of_parallel_draws_that_catches_the_timeout_is_stopped_for_good() {
    let Some(_one) = measurable() else { return };
    let mut page = low();
    page.check_stopped("for (;;) { try { paint(10); n++; } catch (e) { caught++; } }");
    assert_ne!(page.eval("caught"), "0", "the first error is catchable");
}

#[test]
fn an_endless_loop_after_many_given_back_draws_has_only_its_own_budget() {
    let Some(_one) = measurable() else { return };
    low().check_stopped("for (; n < 100; n++) paint(10); for (;;) {}");
}

/// An out-of-sight canvas in its fourth and later animation frames, where
/// draws wait to be rasterised; `body` runs in one of those frames.
fn in_a_deferred_frame(budget: Duration, setup: &str, body: &str) {
    let mut page = low();
    page.task("window.go = null; const tick = () => { if (go) { const f = go; go = null; f(); } else gl.drawArrays(gl.TRIANGLES, 0, 3); requestAnimationFrame(tick); }; requestAnimationFrame(tick);");
    for _ in 0..6 {
        page.step();
    }
    page.env.logs.clear();
    run(&mut page.env, &mut page.host, &format!("paint(10); {setup} go = () => {{ {body} }};"));
    let start = std::time::Instant::now();
    let counted = page.counted(budget);
    assert!(page.timed_out(), "{body}: {:?}", page.env.errors());
    assert!(counted <= budget * 2 + AT_MOST, "{body}: counted {counted:?}");
    println!("BOUND deferred {body}: {} draws, counted {counted:?}, {:?}", page.eval("n"), start.elapsed());
}

#[test]
fn a_loop_of_deferred_draws_and_readbacks_is_stopped() {
    let Some(_one) = measurable() else { return };
    in_a_deferred_frame(BUDGET, "", "for (;;) { gl.drawArrays(gl.TRIANGLES, 0, 3); seen(); n++; }");
}
