#!/usr/bin/env python3
"""Serve the synthetic Android browser preview corpus on IPv4 loopback."""

import argparse
import json
from http.client import HTTPConnection
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Lock, Thread

HERE = Path(__file__).resolve().parent
LAB = HERE.parents[1] / "lab"
MEDIA = HERE.parents[2] / "crates" / "media" / "tests" / "fixtures"
A = "127.0.0.1"
B = "localhost"
HTML = "text/html; charset=utf-8"
TEXT = "text/plain; charset=utf-8"
DOWNLOAD = 'attachment; filename="rabbithole-preview.txt"'
DOWNLOAD_BODY = b"RabbitHole Android preview fixture.\n"
EMBEDDED = HERE / "embedded"
EMBEDDED_POST = b"sample=embedded"
NAMED_FORM_POST = b"sample=top-named-v1"
FORM_MIME = "application/x-www-form-urlencoded"
EMBEDDED_CONTEXTS = {"a-top": A, "b-top": B, "b-frame": B, "a-nested": A}
PRESSURE_FRAMES = range(1, 17)
EMBEDDED_POLICIES = {
    "csp": ("CSP", "Content-Security-Policy", "frame-ancestors 'none'"),
    "xfo": ("XFO", "X-Frame-Options", "DENY"),
    "nested-csp": ("Nested CSP", "Content-Security-Policy", "frame-ancestors 'self'"),
    "nested-xfo": ("Nested XFO", "X-Frame-Options", "SAMEORIGIN"),
}
EMBEDDED_EVENTS = {
    "top-saw-peer", "top-saw-leaf", "top-saw-tap", "peer-tap", "correct-reply",
    "wrong-target-ignored", "wrong-target-delivered", "wrong-target-received", "srcdoc-readable",
    "peer-dom-readable", "peer-dom-denied", "parent-dom-readable", "parent-dom-denied",
    "leaf-parent-dom-readable", "leaf-parent-dom-denied", "policy-middle-ready",
    "sticky-visible", "sticky-clipped", "privilege-popup-clicked",
    "navigation-display-get", "navigation-display-post",
    "lifecycle-hidden", "lifecycle-shown", "lifecycle-removed", "lifecycle-mounted", "lifecycle-replaced",
    "lifecycle-unexpected-tap",
    "occlusion-ready", "occlusion-visible", "occlusion-covered", "occlusion-parent-cover",
    "occlusion-visible-targets", "occlusion-field-focus", "occlusion-field-edit",
    "pressure-bounded", "pressure-all-ready", "pressure-review", "pressure-released",
    "named-form-explicit-submit", "named-form-moved", "named-form-initial-ready", "named-form-post-display",
    "named-form-named-load", "named-form-get-start", "named-form-get-load", "named-form-get-display",
    "named-form-initial-tap", "named-form-post-tap", "named-form-get-tap",
} | {f"privilege-{case}-ran" for case in ("static", "restricted", "control", "attachment", "opaque", "popup")} | {
    f"policy-executed-{name}" for name in EMBEDDED_POLICIES
} | {
    f"lifecycle-{event}-{generation}"
    for event in ("tap", "child-tap", "child-ready")
    for generation in ("original", "replacement")
} | {
    f"pressure-{event}-{number}"
    for event in ("load", "ready", "load-without-ready")
    for number in PRESSURE_FRAMES
} | {
    f"databases-{role}-{store}-{operation}-{result}"
    for role in ("standalone", "framed")
    for store in ("idb", "cache")
    for operation in ("read", "write")
    for result in ("empty", "standalone", "framed", "unknown", "timeout", "unavailable", "error")
}


def site_cookie(site):
    return f"server{site}=1; HttpOnly; Path=/; SameSite=Strict"


def embedded_pages(port):
    a_origin = f"http://{A}:{port}"
    b_origin = f"http://{B}:{port}"

    def page(file, **fields):
        markup = (EMBEDDED / f"{file}.html").read_text(encoding="utf-8")
        for key, value in dict(A_ORIGIN=a_origin, B_ORIGIN=b_origin, **fields).items():
            markup = markup.replace("{{" + key + "}}", value)
        return markup.encode("utf-8")

    documents = {
        "/embedded": (A, page("top"), ()),
        "/embedded/peer": (B, page("peer"), ()),
        "/embedded/leaf": (A, page("leaf"), ()),
        "/embedded/privileges": (A, page("privileges"), ()),
        "/embedded/policy": (A, page("policy"), ()),
        "/embedded/policy-child": (B, page("policy-child"), ()),
        "/embedded/navigation": (A, page("navigation"), ()),
        "/embedded/navigation-child": (B, page("navigation-child"), ()),
        "/embedded/get-result": (A, page("navigation-result", RESULT="GET redirect arrived", METHOD="get"), ()),
        "/embedded/lifecycle": (A, page("lifecycle"), ()),
        "/embedded/named-form": (A, page("named-form"), ()),
        "/embedded/named-form-initial": (B, page("named-form-child", LABEL="Named target ready", PHASE="initial"), ()),
        "/embedded/named-form-get-on-b": (B, page("named-form-child", LABEL="GET handoff reached B", PHASE="get"), ()),
        "/embedded/sticky": (A, page("sticky"), ()),
        "/embedded/sticky-child": (B, page("sticky-child"), ()),
        "/embedded/occlusion": (A, page("occlusion"), ()),
        "/embedded/occlusion-child": (B, page("occlusion-child"), ()),
        "/embedded/pressure": (A, page("pressure"), ()),
        "/embedded/databases": (A, page("databases", FRESH_PATH="/embedded/databases-fresh"), ()),
        "/embedded/databases-fresh": (A, page("databases", FRESH_PATH="/embedded/databases"), ()),
    }
    for case in ("static", "restricted", "control", "attachment", "opaque", "popup"):
        controls = ""
        if case in ("restricted", "control"):
            popup = '<button id="popup" type="button">Try popup</button>' if case == "control" else ""
            controls = (f'<form action="{a_origin}/embedded/post-result" method="post">'
                        '<input type="hidden" name="sample" value="embedded">'
                        f'<button type="submit">POST {case}</button>{popup}</form>')
        headers = (("Content-Disposition", "attachment"),) if case == "attachment" else ()
        documents[f"/embedded/privileges/{case}"] = (B, page("privilege-child", CASE=case, CONTROLS=controls), headers)
    for number in PRESSURE_FRAMES:
        documents[f"/embedded/pressure-frame/{number}"] = (B, page("pressure-child", NUMBER=str(number)), ())
    standalone = page("databases-child", LABEL="Standalone databases", ROLE="standalone", EXPECTED="standalone-or-empty",
                      NAV=f'<nav><a href="{a_origin}/embedded/databases">Top A with framed B</a></nav>')
    fresh_frame = page("databases-child", LABEL="Databases under A", ROLE="framed", EXPECTED="empty", NAV="")
    reloaded = page("databases-child", LABEL="Databases in reloaded B", ROLE="framed", EXPECTED="framed", NAV="")
    documents.update({
        "/embedded/databases-top": (B, standalone, ()),
        "/embedded/databases-frame": (B, fresh_frame, ()),
        "/embedded/databases-frame-reloaded": (B, reloaded, ()),
        "/embedded/databases-frame-reloaded-again": (B, reloaded, ()),
    })
    for case, (label, header, value) in EMBEDDED_POLICIES.items():
        documents[f"/embedded/blocked/{case}"] = (B, page("denied", CASE=case, POLICY=label), ((header, value),))
    for generation in ("original", "replacement"):
        label = generation.title()
        documents[f"/embedded/lifecycle-{generation}"] = (B, page("lifecycle-child", LABEL=label, GENERATION=generation), ())

    storage_nav = '<nav><a href="/embedded">Embedded frames</a>'
    a = page("storage", SITE="A", STYLE="", LABEL="Standalone A", CONTEXT="a-top",
             STORAGE_NAV=(storage_nav + f'<a href="{b_origin}/embedded/storage-top">Standalone B</a>'
                          '<a href="/embedded/storage-fresh">Fresh top A</a></nav>'
                          '<button id="reload-child" type="button">Reload B frame only</button>'),
             STORAGE_FRAME=(f'<iframe id="storage-child" title="Partitioned B" src="{b_origin}/embedded/storage-frame" '
                            'style="height:342px"></iframe>'))
    b = page("storage", SITE="B", STYLE="peer", LABEL="Standalone B", CONTEXT="b-top",
             STORAGE_NAV=f'<nav><a href="{a_origin}/embedded/storage">Top A with framed B</a></nav>', STORAGE_FRAME="")
    frame = page("storage", SITE="B", STYLE="peer", LABEL="B under A", CONTEXT="b-frame", STORAGE_NAV="",
                 STORAGE_FRAME=(f'<iframe title="A under B" src="{a_origin}/embedded/storage-leaf" '
                                'style="height:168px;border-color:#33458b"></iframe>'))
    leaf = page("storage", SITE="A", STYLE="leaf", LABEL="A under B", CONTEXT="a-nested", STORAGE_NAV="", STORAGE_FRAME="")
    documents.update({
        "/embedded/storage": (A, a, ()),
        "/embedded/storage-fresh": (A, a, ()),
        "/embedded/storage-top": (B, b, ()),
        "/embedded/storage-frame": (B, frame, ()),
        "/embedded/storage-frame-again": (B, frame, ()),
        "/embedded/storage-leaf": (A, leaf, ()),
    })
    post_result = page("navigation-result", RESULT="Sample POST received", METHOD="post")
    named_result = page("named-form-child", LABEL="Named POST received", PHASE="post")
    return documents, post_result, named_result


class FixtureServer(ThreadingHTTPServer):
    def __init__(self, port, record_embedded=False):
        boundary = (LAB / "sites.html").read_bytes().replace(b"127.0.0.2", B.encode("ascii"))
        session = (HERE / "session.html").read_bytes()
        self.common_pages = {
            "/checks.css": ("text/css", (LAB / "checks.css").read_bytes()),
            "/scroll": (HTML, (LAB / "scroll.html").read_bytes()),
            "/media": (HTML, (LAB / "media.html").read_bytes()),
            "/blue.webm": ("video/webm", (MEDIA / "blue-vp9.webm").read_bytes()),
            "/tone.ogg": ("audio/ogg", (MEDIA / "tone.ogg").read_bytes()),
            "/sticky": (HTML, (HERE / "sticky.html").read_bytes()),
            "/masthead": (HTML, (HERE / "masthead.html").read_bytes()),
            "/formats": (HTML, (HERE / "formats.html").read_bytes()),
            "/sources": (HTML, (HERE / "sources.html").read_bytes()),
            "/green.mp4": ("video/mp4", (MEDIA / "green-h264-frag.mp4").read_bytes()),
            "/select": (HTML, (HERE / "select.html").read_bytes()),
            "/notice": (HTML, (HERE / "notice.html").read_bytes()),
        }
        self.boundary = boundary
        self.home = (LAB / "page.html").read_bytes().replace(
            b"a server on this phone", b"a local test server")
        self.session = {
            A: session.replace(b"{{site}}", b"A"),
            B: session.replace(b"{{site}}", b"B"),
        }
        super().__init__((A, port), FixtureHandler)
        self.isolation = (HERE / "isolation.html").read_bytes().replace(
            b"{{peer}}", f"http://{B}:{self.server_port}".encode("ascii"))
        self.record_embedded = record_embedded
        self.embedded_docs, self.embedded_post_result, self.named_form_result = embedded_pages(self.server_port)
        self.named_form_counts = {"post": 0, "redirect": 0, "arrival": 0}
        self.named_form_lock = Lock()
        self.embedded_assets = {
            "/embedded/style.css": ("text/css; charset=utf-8", (EMBEDDED / "style.css").read_bytes()),
            "/embedded/check.js": ("text/javascript; charset=utf-8", (EMBEDDED / "check.js").read_bytes()),
        }

    def handle_error(self, request, client_address):
        # Browser cancellation and malformed traffic must not produce request logs.
        pass


class FixtureHandler(BaseHTTPRequestHandler):
    def setup(self):
        self.request.settimeout(4)
        super().setup()

    def log_message(self, format, *args):
        pass

    def send_error(self, code, message=None, explain=None):
        self.respond(code)

    def respond(self, status, mime=TEXT, body=b"", headers=()):
        self.close_connection = True
        self.send_response(status)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("Connection", "close")
        for name, value in headers:
            self.send_header(name, value)
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(body)

    def redirect(self, host, path, status=302):
        location = f"http://{host}:{self.server.server_port}{path}"
        self.respond(status, headers=(("Location", location),))

    def cookie_ok(self, peer):
        cookies = {
            value.strip()
            for line in self.headers.get_all("Cookie", [])
            for value in line.split(";")
        }
        a = {"serverA=1", "lab=ok"}
        b = {"serverB=1", "peer=ok"}
        own, other = (b, a) if peer else (a, b)
        return own <= cookies and cookies.isdisjoint(other)

    def site(self):
        hosts = self.headers.get_all("Host", [])
        authority = hosts[0].lower() if len(hosts) == 1 else ""
        host, separator, port = authority.partition(":")
        if host not in (A, B) or (separator and port != str(self.server.server_port)):
            return None
        return host

    def record_embedded(self, host, marker):
        if self.server.record_embedded and self.command != "HEAD":
            site = "A" if host == A else "B"
            print(f"embedded {site} {self.command} {marker}", flush=True)

    def note_named_form_request(self, host, counter, marker):
        if self.command != "HEAD":
            with self.server.named_form_lock:
                self.server.named_form_counts[counter] += 1
            self.record_embedded(host, marker)

    def embedded(self, host, path):
        if path in self.server.embedded_assets:
            mime, body = self.server.embedded_assets[path]
            return self.respond(200, mime, body)
        if path in self.server.embedded_docs:
            site, body, headers = self.server.embedded_docs[path]
            if host != site:
                return self.respond(404)
            if path == "/embedded/named-form-get-on-b":
                self.note_named_form_request(host, "arrival", "named-form-get-arrival")
            else:
                self.record_embedded(host, path)
            return self.respond(200, HTML, body, headers)
        if host == B and path == "/embedded/get-redirect":
            self.record_embedded(host, "navigation-redirect")
            return self.redirect(A, "/embedded/get-result")
        if host == A and path == "/embedded/named-form-get-from-a":
            self.note_named_form_request(host, "redirect", "named-form-get-redirect")
            return self.redirect(B, "/embedded/named-form-get-on-b")
        if host == A and path == "/embedded/named-form-counts":
            with self.server.named_form_lock:
                body = json.dumps(self.server.named_form_counts).encode("ascii")
            return self.respond(200, "application/json", body)
        if self.command == "GET" and path.startswith("/embedded/event/"):
            marker = path.rsplit("/", 1)[-1]
            if marker in EMBEDDED_EVENTS and path == f"/embedded/event/{marker}":
                self.record_embedded(host, marker)
                return self.respond(200, TEXT, b"ok")
        for context, site in EMBEDDED_CONTEXTS.items():
            if host != site:
                continue
            if path == f"/embedded/cookies/{context}":
                return self.embedded_cookies(host, context)
            if self.command == "GET" and path == f"/embedded/cookies/set/{context}":
                self.record_embedded(host, f"cookie-set-{context}")
                cookie = f"rh_embed_http_{context}=1; HttpOnly; Path=/embedded; SameSite=None; Secure"
                return self.respond(200, TEXT, b"ok", (("Set-Cookie", cookie),))
        return self.respond(404)

    def embedded_cookies(self, host, context):
        received = {item.strip() for header in self.headers.get_all("Cookie", []) for item in header.split(";")}
        found = [f"{name} {label}" for name in EMBEDDED_CONTEXTS for kind, label in (("js", "script"), ("http", "HTTP-only"))
                 if f"rh_embed_{kind}_{name}=1" in received]
        summary = ", ".join(found) or "none"
        self.record_embedded(host, f"cookie-read-{context} {summary}")
        return self.respond(200, TEXT, summary.encode("ascii"))

    def do_POST(self):
        if self.path == "/embedded/named-form-post":
            if self.site() != B:
                return self.respond(404)
            types = self.headers.get_all("Content-Type", [])
            if len(types) != 1 or types[0].partition(";")[0].strip().lower() != FORM_MIME:
                self.record_embedded(B, "named-form-post-rejected")
                return self.respond(415)
            if (self.headers.get_all("Content-Length") != [str(len(NAMED_FORM_POST))]
                    or self.rfile.read(len(NAMED_FORM_POST)) != NAMED_FORM_POST):
                self.record_embedded(B, "named-form-post-rejected")
                return self.respond(400)
            self.note_named_form_request(B, "post", "named-form-post-request")
            return self.respond(200, HTML, self.server.named_form_result)
        if self.path == "/embedded/post-result":
            if self.site() != A:
                return self.respond(404)
            if (self.headers.get_all("Content-Length") != [str(len(EMBEDDED_POST))]
                    or self.rfile.read(len(EMBEDDED_POST)) != EMBEDDED_POST):
                return self.respond(400)
            self.record_embedded(A, "navigation-post-received")
            return self.respond(200, HTML, self.server.embedded_post_result)
        body = b"sample=one"
        forward = self.site() == A and self.path in ("/keep-post", "/become-get")
        if not forward and (self.site() != B or self.path != "/submitted"):
            self.respond(404)
        elif self.headers.get_all("Content-Length") != [str(len(body))] or self.rfile.read(len(body)) != body:
            self.respond(400)
        elif self.path == "/keep-post":
            self.redirect(B, "/submitted", 307)
        elif self.path == "/become-get":
            self.redirect(B, "/session-land", 303)
        else:
            self.respond(200, HTML, b'<!doctype html><meta name="viewport" content="width=device-width">'
                         b'<link rel="stylesheet" href="/checks.css"><header><h1>Site B</h1>'
                         b'<p>Sample POST received</p></header>')

    def do_GET(self):
        host = self.site()
        if host is None:
            self.respond(404)
            return

        path = self.path
        peer = host == B
        if path == "/embedded" or path.startswith("/embedded/"):
            self.embedded(host, path)
        elif path == "/" and not peer:
            self.respond(200, HTML, self.server.home, (("Set-Cookie", site_cookie("A")),))
        elif peer and path in ("/", "/other", "/new"):
            self.respond(200, HTML, self.server.boundary, (("Set-Cookie", site_cookie("B")),))
        elif path == "/return" and not peer:
            self.respond(200, HTML, self.server.boundary)
        elif path == "/isolation" and not peer:
            self.respond(200, HTML, self.server.isolation)
        elif path in (f"/hops/{n}" for n in range(1, 21)):
            steps = int(path.rsplit("/", 1)[1])
            self.redirect(A if peer else B, f"/hops/{steps - 1}" if steps > 1 else "/session-land")
        elif not peer and path in ("/redirect", "/popup"):
            self.redirect(B, "/other" if path == "/redirect" else "/new")
        elif peer and path == "/back":
            self.redirect(A, "/return")
        elif path == "/cookie-check":
            self.respond(200, TEXT, b"ok" if self.cookie_ok(peer) else b"failed")
        elif path in ("/popup-passed", "/site-passed", "/checks-failed"):
            self.respond(200, TEXT, b"ok")
        elif path in self.server.common_pages:
            mime, body = self.server.common_pages[path]
            self.respond(200, mime, body)
        elif path in ("/session", "/session-land"):
            self.respond(200, HTML, self.server.session[host])
        elif path in ("/session-peer", "/session-hop"):
            self.redirect(A if peer else B, "/session" if path == "/session-peer" else "/session-cross")
        elif path == "/session-cross":
            self.redirect(A if peer else B, "/session-land")
        elif path == "/preview.txt":
            self.respond(200, TEXT, DOWNLOAD_BODY, (("Content-Disposition", DOWNLOAD),))
        else:
            self.respond(404)

    do_HEAD = do_GET


def check_server(server):
    def get(host, path, cookie=None, method="GET", body=None, content_type=None):
        connection = HTTPConnection(A, server.server_port, timeout=4)
        headers = {"Host": f"{host}:{server.server_port}"}
        if cookie is not None:
            headers["Cookie"] = cookie
        if content_type is not None:
            headers["Content-Type"] = content_type
        try:
            connection.request(method, path, headers=headers, body=body)
            response = connection.getresponse()
            return response.status, response.headers, response.read()
        finally:
            connection.close()

    def require(condition, label):
        if not condition:
            raise SystemExit(f"Preview corpus check failed: {label}")

    require(server.server_address[0] == A, "IPv4 loopback binding")
    worker = Thread(target=server.serve_forever)
    worker.start()
    try:
        status, headers, body = get(A, "/")
        require(status == 200 and b"a local test server" in body and b"/redirect" in body, "site A home")
        require(headers.get("Set-Cookie") == site_cookie("A"), "site A HTTP-only cookie")
        require(headers.get("Cache-Control") == "no-store", "no-store responses")
        require(get(A, "/isolation")[2].count(f"http://{B}:{server.server_port}/".encode()) == 2, "site B targets")
        require(get(B, "/submitted", method="POST", body=b"sample=one")[0] == 200, "site B receives sample")
        require(get(B, "/submitted", method="POST", body=b"sample=two")[0] == 400, "reject different body")
        require(get(A, "/submitted", method="POST", body=b"sample=one")[0] == 404, "site A never handles POST")
        require(get(B, "/submitted")[0] == 404, "GET cannot submit the form")
        require(get(A, "/keep-post", method="POST", body=b"sample=one")[0] == 307, "preserve POST")
        require(get(A, "/become-get", method="POST", body=b"sample=one")[0] == 303, "replace POST")
        require(get(A, "/hops/20")[1]["Location"] == f"http://{B}:{server.server_port}/hops/19", "handoffs")
        require(get(A, "/hops/21")[0] == 404, "bounded chain")
        check_embedded(server, get, require)
        require(b"Test notice" in get(A, "/notice")[2], "delayed overlay")
        require(b"position: sticky" in get(A, "/masthead")[2], "viewport overlay and sticky header")
        require(get(A, "/green.mp4")[1]["Content-Type"] == "video/mp4", "MP4 media type")
        require(b"canPlayType" in get(A, "/formats")[2], "format queries")
        require(b"green.mp4" in get(A, "/sources")[2], "source selection")
        boundary = (LAB / "sites.html").read_bytes().replace(b"127.0.0.2", b"localhost")
        require(b"location.hostname==='localhost'" in boundary, "site B hostname mapping")
        for path in ("/", "/other", "/new"):
            status, headers, body = get(B, path)
            require(status == 200 and body == boundary, "site B boundary page")
            require(headers.get("Set-Cookie") == site_cookie("B"), "site B HTTP-only cookie")
        require(get(A, "/return")[2] == boundary, "site A return page")
        cookie_cases = (
            (A, "lab=ok; serverA=1", "peer=ok"),
            (B, "peer=ok; serverB=1", "serverA=1"),
        )
        for host, good, foreign in cookie_cases:
            require(get(host, "/cookie-check", good)[2] == b"ok", "own cookie round trip")
            require(get(host, "/cookie-check", good + "; " + foreign)[2] == b"failed", "foreign cookie rejected")
            require(get(host, "/cookie-check")[2] == b"failed", "missing cookies rejected")
        redirects = (
            (A, "/redirect", B, "/other"), (A, "/popup", B, "/new"), (B, "/back", A, "/return"),
            (A, "/session-peer", B, "/session"), (B, "/session-peer", A, "/session"),
            (A, "/session-hop", B, "/session-cross"), (B, "/session-cross", A, "/session-land"),
            (B, "/session-hop", A, "/session-cross"), (A, "/session-cross", B, "/session-land"),
        )
        for host, path, target_host, target_path in redirects:
            status, headers, _ = get(host, path)
            expected = f"http://{target_host}:{server.server_port}{target_path}"
            require(status == 302 and headers.get("Location") == expected, path)
        for path, (mime, expected) in server.common_pages.items():
            status, headers, body = get(A, path)
            require(status == 200 and headers.get("Content-Type") == mime and body == expected, path)
        for host, site in ((A, b"A"), (B, b"B")):
            for path in ("/session", "/session-land"):
                status, _, body = get(host, path)
                require(status == 200 and b"<title>Site " + site + b" session" in body, path)
        status, headers, body = get(A, "/preview.txt")
        require(status == 200 and headers.get("Content-Disposition") == DOWNLOAD and body == DOWNLOAD_BODY, "text download")
        status, headers, body = get(A, "/preview.txt", method="HEAD")
        require(status == 200 and headers.get("Content-Length") == str(len(DOWNLOAD_BODY)) and not body, "HEAD response")
        require(get("unlisted.invalid", "/")[0] == 404, "unknown host rejected")
        for path in ("/missing", "/../../AGENTS.md", "/%2e%2e/AGENTS.md", "/preview.txt?path=AGENTS.md"):
            require(get(A, path)[0] == 404, "unknown path rejected")
    finally:
        server.shutdown()
        worker.join()


def check_embedded(server, get, require):
    a_origin = f"http://{A}:{server.server_port}"
    b_origin = f"http://{B}:{server.server_port}"
    check_named_form(get, require, b_origin)
    for path, (host, expected, headers) in server.embedded_docs.items():
        status, response_headers, body = get(host, path)
        require(status == 200 and body == expected and b"{{" not in body, path)
        require(all(response_headers.get(name) == value for name, value in headers), path + " headers")
        require(get(B if host == A else A, path)[0] == 404, path + " wrong host")
    for path, (mime, expected) in server.embedded_assets.items():
        for host in (A, B):
            status, headers, body = get(host, path)
            require(status == 200 and headers.get("Content-Type") == mime and body == expected, path)
    require(f'{b_origin}/embedded/peer'.encode() in get(A, "/embedded")[2], "embedded B placement")
    require(f'{a_origin}/embedded/leaf'.encode() in get(B, "/embedded/peer")[2], "nested A placement")
    require(f'{b_origin}/embedded/storage-frame'.encode() in get(A, "/embedded/storage")[2], "framed B state probe")
    require(f'{a_origin}/embedded/storage-leaf'.encode() in get(B, "/embedded/storage-frame")[2], "nested A state probe")
    require(f"{b_origin}/embedded/occlusion-child".encode() in get(A, "/embedded/occlusion")[2], "occluded B target")
    require(b'id="text" type="text"' in get(B, "/embedded/occlusion-child")[2], "embedded keyboard input")
    require(f"{b_origin}/embedded/databases-frame".encode() in get(A, "/embedded/databases")[2], "framed databases")
    for path, role, expected in (
            ("databases-top", "standalone", "standalone-or-empty"),
            ("databases-frame", "framed", "empty"),
            ("databases-frame-reloaded", "framed", "framed"),
            ("databases-frame-reloaded-again", "framed", "framed")):
        _, _, body = get(B, f"/embedded/{path}")
        require(f"const role = '{role}';".encode() in body and f"const expected = '{expected}';".encode() in body
                and b"indexedDB.open" in body and b"caches.open" in body, path + " sentinel configuration")
    require(b'const total = 16;' in get(A, "/embedded/pressure")[2], "pressure range")
    for number in PRESSURE_FRAMES:
        path = f"/embedded/pressure-frame/{number}"
        body = get(B, path)[2]
        require(f"postMessage('pressure-ready-{number}', '{a_origin}')".encode() in body, path + " ready signal")
    status, headers, _ = get(B, "/embedded/get-redirect")
    require(status == 302 and headers.get("Location") == f"{a_origin}/embedded/get-result", "embedded GET redirect")
    status, _, body = get(A, "/embedded/post-result", method="POST", body=EMBEDDED_POST)
    require(status == 200 and b"Sample POST received" in body, "embedded POST result")
    require(get(A, "/embedded/post-result", method="POST", body=b"sample=different")[0] == 400, "embedded POST sample only")
    require(get(B, "/embedded/post-result", method="POST", body=EMBEDDED_POST)[0] == 404, "embedded POST host")
    require(get(A, "/embedded/post-result")[0] == 404, "embedded POST cannot arrive through GET")
    for context, host in EMBEDDED_CONTEXTS.items():
        path = f"/embedded/cookies/set/{context}"
        status, headers, _ = get(host, path)
        require(status == 200 and headers.get("Set-Cookie") ==
                f"rh_embed_http_{context}=1; HttpOnly; Path=/embedded; SameSite=None; Secure", path)
        require(get(B if host == A else A, path)[0] == 404, path + " wrong host")
        cookie = f"rh_embed_js_{context}=1; rh_embed_http_{context}=1; unrelated=hidden"
        status, _, body = get(host, f"/embedded/cookies/{context}", cookie)
        require(status == 200 and body == f"{context} script, {context} HTTP-only".encode(), "known fixture cookies only")
    for marker in EMBEDDED_EVENTS:
        require(get(A, f"/embedded/event/{marker}")[0] == 200, "embedded event marker " + marker)
    for path in ("/embedded/event/unknown", "/embedded/event/extra/peer-tap", "/embedded/cookies/set/unknown",
                 "/embedded/check.js?unknown", "/embedded/../../AGENTS.md", "/embedded/pressure-frame/0",
                 "/embedded/pressure-frame/17", "/embedded/pressure-frame/01", "/embedded/event/pressure-load-17",
                 "/embedded/databases-cache-key", "/embedded/event/databases-framed-idb-read-unlisted"):
        require(get(A, path)[0] == 404, path + " not admitted")


def check_named_form(get, require, b_origin):
    counts = "/embedded/named-form-counts"
    post = "/embedded/named-form-post"
    redirect = "/embedded/named-form-get-from-a"
    _, _, markup = get(A, "/embedded/named-form")
    require(f'action="{b_origin}{post}" method="post" target="rh-top-named-fixture"'.encode() in markup
            and b'name="rh-top-named-fixture"' in markup and b'name="sample" value="top-named-v1"' in markup,
            "top A targets the named B frame with the fixed form body")

    def expect_counts(post, redirect, arrival):
        status, headers, body = get(A, counts)
        require(status == 200 and headers.get("Content-Type") == "application/json"
                and json.loads(body) == {"post": post, "redirect": redirect, "arrival": arrival}, "named form request counts")

    expect_counts(0, 0, 0)
    require(get(B, counts)[0] == 404 and get(B, redirect)[0] == 404, "named form rejects wrong origin for A routes")
    require(get(B, post)[0] == 404, "named form POST rejects GET")
    require(get(A, post, method="POST", body=NAMED_FORM_POST, content_type=FORM_MIME)[0] == 404, "named form POST rejects Site A")
    require(get(B, post, method="POST", body=NAMED_FORM_POST, content_type="text/plain")[0] == 415, "named form POST requires form MIME")
    require(get(B, post, method="POST", body=NAMED_FORM_POST[:-1] + b"2", content_type=FORM_MIME)[0] == 400,
            "named form POST rejects different samples of the same size")
    expect_counts(0, 0, 0)

    status, _, body = get(B, post, method="POST", body=NAMED_FORM_POST, content_type=FORM_MIME)
    require(status == 200 and b"Named POST received" in body and b"top-named-v1" not in body, "named form reply never echoes input")
    expect_counts(1, 0, 0)
    status, headers, _ = get(A, redirect, method="HEAD")
    require(status == 302 and headers.get("Location") == f"{b_origin}/embedded/named-form-get-on-b", "named form GET handoff location")
    expect_counts(1, 0, 0)
    status, headers, _ = get(A, redirect)
    require(status == 302 and headers.get("Location") == f"{b_origin}/embedded/named-form-get-on-b", "named form same-site start redirects to B")
    require(b"GET handoff reached B" in get(B, "/embedded/named-form-get-on-b")[2], "named form reaches B GET frame")
    expect_counts(1, 1, 1)
    require(get(B, post, method="POST", body=NAMED_FORM_POST, content_type=FORM_MIME)[0] == 200, "named form accepts another explicit POST")
    expect_counts(2, 1, 1)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=8765, help="loopback TCP port (default: 8765)")
    parser.add_argument("--check", action="store_true", help="verify the corpus on an ephemeral port and exit")
    parser.add_argument("--record-embedded", action="store_true", help="print fixed embedded fixture markers")
    args = parser.parse_args()
    if not 1 <= args.port <= 65535:
        parser.error("--port must be between 1 and 65535")
    with FixtureServer(0 if args.check else args.port, args.record_embedded) as server:
        if args.check:
            check_server(server)
            print("Preview corpus checks passed.")
            return
        print(f"Site A: http://{A}:{args.port}/    Site B: http://{B}:{args.port}/", flush=True)
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            pass


if __name__ == "__main__":
    main()
