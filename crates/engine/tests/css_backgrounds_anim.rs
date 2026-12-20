//! Animations and transitions of the background properties: images switch
//! halfway between two values and transition without `allow-discrete`
//! (CSS Backgrounds 3 section 2.1, CSS Transitions 2 section 3.1); the
//! attachment and repeat animate discretely.

use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Page, Viewport};

fn load(html: &str) -> (Engine, Page) {
    let mut e = Engine::new_bundled_fonts_only();
    e.scripting = true;
    e.loader.load_scripts = true;
    let page = e.load_html(html, Url::parse("https://example.test/").unwrap(), Viewport { width: 800.0, height: 600.0 });
    (e, page)
}

fn eval(e: &Engine, page: &mut Page, js: &str) -> String {
    e.eval_in_page(page, js).trim_matches(|c| c == '\'' || c == '"').to_string()
}

#[test]
fn background_image_transitions_and_attachment_animates_discretely() {
    let (e, mut page) = load(
        "<!doctype html><style>#t { transition: background-image 60s; background-image: url(a.png) }</style><div id=t>x</div>",
    );
    eval(&e, &mut page, "getComputedStyle(document.getElementById('t')).backgroundImage; document.getElementById('t').style.backgroundImage = 'url(b.png)'; 0");
    e.settle_for_snapshot(&mut page, std::time::Duration::from_millis(50));
    let r = eval(&e, &mut page, r#"(function() {
        const t = document.getElementById('t');
        const kept = getComputedStyle(t).backgroundImage.includes('a.png');
        const running = t.getAnimations().length;
        t.style.transition = 'none';
        t.style.backgroundImage = '';
        const a = t.animate([{ backgroundAttachment: 'scroll' }, { backgroundAttachment: 'fixed' }], { duration: 1000, fill: 'both' });
        a.pause();
        a.currentTime = 300;
        const early = getComputedStyle(t).backgroundAttachment;
        a.currentTime = 600;
        const late = getComputedStyle(t).backgroundAttachment;
        a.cancel();
        const r = t.animate([{ backgroundRepeat: 'repeat' }, { backgroundRepeat: 'round' }], { duration: 1000, fill: 'both' });
        r.pause();
        r.currentTime = 600;
        const repeat = getComputedStyle(t).backgroundRepeat;
        return [kept, running, early, late, repeat].join('|');
    })()"#);
    assert_eq!(r, "true|1|scroll|fixed|round");
}
