#!/usr/bin/env python3
"""Serve the synthetic Android browser preview corpus on IPv4 loopback."""

import argparse
from http.client import HTTPConnection
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Thread

HERE = Path(__file__).resolve().parent
LAB = HERE.parents[1] / "lab"
MEDIA = HERE.parents[2] / "crates" / "media" / "tests" / "fixtures"
A = "127.0.0.1"
B = "localhost"
HTML = "text/html; charset=utf-8"
TEXT = "text/plain; charset=utf-8"
DOWNLOAD = 'attachment; filename="rabbithole-preview.txt"'
DOWNLOAD_BODY = b"RabbitHole Android preview fixture.\n"


def site_cookie(site):
    return f"server{site}=1; HttpOnly; Path=/; SameSite=Strict"


class FixtureServer(ThreadingHTTPServer):
    def __init__(self, port):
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

    def do_POST(self):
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
        if path == "/" and not peer:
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
    def get(host, path, cookie=None, method="GET", body=None):
        connection = HTTPConnection(A, server.server_port, timeout=4)
        headers = {"Host": f"{host}:{server.server_port}"}
        if cookie is not None:
            headers["Cookie"] = cookie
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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=8765, help="loopback TCP port (default: 8765)")
    parser.add_argument("--check", action="store_true", help="verify the corpus on an ephemeral port and exit")
    args = parser.parse_args()
    if not 1 <= args.port <= 65535:
        parser.error("--port must be between 1 and 65535")
    with FixtureServer(0 if args.check else args.port) as server:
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
