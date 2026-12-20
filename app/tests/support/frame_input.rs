//! Owner pages for the input routing tests (`isolated_frames.rs`). One cross-origin child under or around
//! owner layers, a 300x200 box at (40, 40) on a #2468ac page. The expectations are what Chrome 159 does with
//! the same markup (DevTools `Input.dispatchMouseEvent` on a fresh profile): who receives the pointer
//! move, press and wheel at each point, `child` or `owner:<id of the hit element>`.

/// (case, css, markup, points as (label, x, y, "move/press/wheel" targets))
pub type Case = (&'static str, &'static str, &'static str, &'static [(&'static str, u32, u32, &'static str)]);

pub const CASES: &[Case] = &[
    ("plain", "", "<iframe id=\"f\" src=\"$B/in-child\"></iframe>", &[("mid", 190, 140, "child/child/child")]),
    ("dim-pe-none", ".ov{position:fixed;background:rgba(0,0,0,.2);pointer-events:none}", "<iframe id=\"f\" src=\"$B/in-child\"></iframe><div class=\"ov\" id=\"dim\"></div>", &[("mid", 190, 140, "child/child/child")]),
    ("dim-translucent", ".ov{position:fixed;background:rgba(0,0,0,.2)}", "<iframe id=\"f\" src=\"$B/in-child\"></iframe><div class=\"ov\" id=\"dim\"></div>", &[("mid", 190, 140, "owner:dim/owner:dim/owner:dim")]),
    ("overlay-empty-div", "", "<iframe id=\"f\" src=\"$B/in-child\"></iframe><div class=\"ov\" id=\"empty\"></div>", &[("mid", 190, 140, "owner:empty/owner:empty/owner:empty")]),
    ("overlay-transparent-bg", ".ov{background:transparent}", "<iframe id=\"f\" src=\"$B/in-child\"></iframe><div class=\"ov\" id=\"clear\"></div>", &[("mid", 190, 140, "owner:clear/owner:clear/owner:clear")]),
    ("overlay-opaque", ".ov{background:#c33}", "<iframe id=\"f\" src=\"$B/in-child\"></iframe><div class=\"ov\" id=\"solid\"></div>", &[("mid", 190, 140, "owner:solid/owner:solid/owner:solid")]),
    ("overlay-opaque-pe-none", ".ov{background:#c33;pointer-events:none}", "<iframe id=\"f\" src=\"$B/in-child\"></iframe><div class=\"ov\" id=\"solid\"></div>", &[("mid", 190, 140, "child/child/child")]),
    ("overlay-partial", ".ov{width:150px;background:rgba(0,0,0,.2)}", "<iframe id=\"f\" src=\"$B/in-child\"></iframe><div class=\"ov\" id=\"half\"></div>", &[("left", 80, 140, "owner:half/owner:half/owner:half"), ("right", 300, 140, "child/child/child")]),
    ("overlay-partial-empty", ".ov{width:150px}", "<iframe id=\"f\" src=\"$B/in-child\"></iframe><div class=\"ov\" id=\"half\"></div>", &[("left", 80, 140, "owner:half/owner:half/owner:half"), ("right", 300, 140, "child/child/child")]),
    ("overlay-below-z", "iframe{z-index:2}.ov{z-index:1;background:rgba(0,0,0,.2)}", "<iframe id=\"f\" src=\"$B/in-child\"></iframe><div class=\"ov\" id=\"below\"></div>", &[("mid", 190, 140, "child/child/child")]),
    ("overlay-above-z", "iframe{z-index:1}.ov{z-index:2;background:rgba(0,0,0,.2)}", "<iframe id=\"f\" src=\"$B/in-child\"></iframe><div class=\"ov\" id=\"above\"></div>", &[("mid", 190, 140, "owner:above/owner:above/owner:above")]),
    ("overlay-sibling-before", ".ov{background:rgba(0,0,0,.2)}", "<div class=\"ov\" id=\"before\"></div><iframe id=\"f\" src=\"$B/in-child\"></iframe>", &[("mid", 190, 140, "child/child/child")]),
    ("owner-pe-none-child-auto", ".ov{pointer-events:none;background:rgba(0,0,0,.2)}#kid{position:absolute;left:0;top:0;width:100px;height:100px;pointer-events:auto;background:rgba(255,0,0,.3)}", "<iframe id=\"f\" src=\"$B/in-child\"></iframe><div class=\"ov\" id=\"wrap\"><div id=\"kid\"></div></div>", &[("kid", 60, 60, "owner:kid/owner:kid/owner:kid"), ("outside-kid", 250, 180, "child/child/child")]),
    ("iframe-opacity0", "iframe{opacity:0}", "<iframe id=\"f\" src=\"$B/in-child\"></iframe>", &[("mid", 190, 140, "child/child/child")]),
    ("wrapper-opacity0", "#w{opacity:0}#w iframe{position:static}#w{position:absolute;left:40px;top:40px;width:300px;height:200px}", "<div id=\"w\"><iframe id=\"f\" src=\"$B/in-child\"></iframe></div>", &[("mid", 190, 140, "child/child/child")]),
    ("iframe-opacity-half", "iframe{opacity:.5}", "<iframe id=\"f\" src=\"$B/in-child\"></iframe>", &[("mid", 190, 140, "child/child/child")]),
    ("wrapper-opacity-half", "#w{opacity:.5;position:absolute;left:40px;top:40px;width:300px;height:200px}#w iframe{position:static}", "<div id=\"w\"><iframe id=\"f\" src=\"$B/in-child\"></iframe></div>", &[("mid", 190, 140, "child/child/child")]),
    ("iframe-visibility-hidden", "iframe{visibility:hidden}", "<iframe id=\"f\" src=\"$B/in-child\"></iframe>", &[("mid", 190, 140, "owner:BODY/owner:BODY/owner:BODY")]),
    ("clip-path-circle", "iframe{clip-path:circle(50px at 150px 100px)}", "<iframe id=\"f\" src=\"$B/in-child\"></iframe>", &[("mid", 190, 140, "child/child/child"), ("corner", 44, 44, "owner:BODY/owner:BODY/owner:BODY"), ("edge-inside-box", 300, 140, "owner:BODY/owner:BODY/owner:BODY")]),
    ("clip-path-inset", "iframe{clip-path:inset(0 150px 0 0)}", "<iframe id=\"f\" src=\"$B/in-child\"></iframe>", &[("left", 80, 140, "child/child/child"), ("right", 300, 140, "owner:BODY/owner:BODY/owner:BODY")]),
    ("rounded-overflow-wrapper", "#w{position:absolute;left:40px;top:40px;width:300px;height:200px;border-radius:60px;overflow:hidden}#w iframe{position:static}", "<div id=\"w\"><iframe id=\"f\" src=\"$B/in-child\"></iframe></div>", &[("mid", 190, 140, "child/child/child"), ("corner", 44, 44, "owner:BODY/owner:BODY/owner:BODY")]),
    ("iframe-border-radius", "iframe{border-radius:60px}", "<iframe id=\"f\" src=\"$B/in-child\"></iframe>", &[("mid", 190, 140, "child/child/child"), ("corner", 44, 44, "owner:BODY/owner:BODY/owner:BODY")]),
    ("overflow-clip-partial", "#w{position:absolute;left:0;top:0;width:190px;height:400px;overflow:hidden}", "<div id=\"w\"><iframe id=\"f\" src=\"$B/in-child\"></iframe></div>", &[("left", 80, 140, "child/child/child"), ("right", 300, 140, "owner:BODY/owner:BODY/owner:BODY")]),
    ("clip-path-circle0", "iframe{clip-path:circle(0)}", "<iframe id=\"f\" src=\"$B/in-child\"></iframe>", &[("mid", 190, 140, "owner:BODY/owner:BODY/owner:BODY")]),
    ("clip-path-inset50", "iframe{clip-path:inset(50%)}", "<iframe id=\"f\" src=\"$B/in-child\"></iframe>", &[("mid", 190, 140, "owner:BODY/owner:BODY/owner:BODY"), ("left", 80, 140, "owner:BODY/owner:BODY/owner:BODY")]),
    ("mask-all-transparent", "iframe{-webkit-mask-image:linear-gradient(transparent,transparent);mask-image:linear-gradient(transparent,transparent)}", "<iframe id=\"f\" src=\"$B/in-child\"></iframe>", &[("mid", 190, 140, "child/child/child")]),
    ("opacity0-clip-circle", "iframe{opacity:0;clip-path:circle(50px at 150px 100px)}", "<iframe id=\"f\" src=\"$B/in-child\"></iframe>", &[("mid", 190, 140, "owner:f/owner:f/owner:f"), ("corner", 44, 44, "owner:BODY/owner:BODY/owner:BODY")]),
    ("opacity0-pe-none-below", "iframe{opacity:0}.ov{pointer-events:none;background:#c33}", "<iframe id=\"f\" src=\"$B/in-child\"></iframe><div class=\"ov\" id=\"dim\"></div>", &[("mid", 190, 140, "child/child/child")]),
    ("mask-gradient", "iframe{-webkit-mask-image:linear-gradient(to right,#000 50%,transparent 50%);mask-image:linear-gradient(to right,#000 50%,transparent 50%)}", "<iframe id=\"f\" src=\"$B/in-child\"></iframe>", &[("left", 80, 140, "child/child/child"), ("right", 300, 140, "child/child/child")]),
    ("filter-opacity", "iframe{filter:opacity(0)}", "<iframe id=\"f\" src=\"$B/in-child\"></iframe>", &[("mid", 190, 140, "child/child/child")]),
    ("transform-translate", "iframe{transform:translate(100px,50px)}", "<iframe id=\"f\" src=\"$B/in-child\"></iframe>", &[("old-spot", 60, 60, "owner:BODY/owner:BODY/owner:BODY"), ("new-spot", 290, 190, "child/child/child")]),
];

/// The page served at `path` (`/in-<case>` or `/in-child`), with `$A` and `$B` for the two origins.
pub fn page(path: &str) -> Option<String> {
    if path == "/in-child" {
        return Some(r#"<!doctype html><style>html,body{margin:0;background:#fff;height:100%}</style><body>
<script>for (const t of ['mousedown','mousemove','wheel']) addEventListener(t, () => parent.postMessage(t, '$A'));</script>"#.into());
    }
    let (_, css, markup, _) = CASES.iter().find(|c| path.strip_prefix("/in-") == Some(c.0))?;
    Some(format!(r#"<!doctype html><style>html,body{{margin:0;background:#2468ac;height:1600px}}
iframe{{position:absolute;left:40px;top:40px;width:300px;height:200px;border:0;display:block}}
.ov{{position:absolute;left:40px;top:40px;width:300px;height:200px}}
{css}</style><script>
window.log = [];
for (const t of ['mousedown','mousemove','wheel']) document.addEventListener(t, e => log.push('owner:' + t + ':' + (e.target.id || e.target.tagName)), true);
addEventListener('message', e => {{ if (e.origin === '$B') log.push('child:' + e.data); }});
function who(t) {{ const h = log.filter(e => e === 'child:' + t || e.startsWith('owner:' + t + ':')); return h.length ? [...new Set(h.map(e => e.replace('owner:' + t + ':', 'owner:').replace('child:' + t, 'child')))].sort().join(',') : '-'; }}
function seen() {{ return ['mousedown', 'mousemove', 'wheel'].map(who).join('/'); }}
</script><body>{markup}"#))
}
