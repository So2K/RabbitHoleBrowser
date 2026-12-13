//! Two loopback sites. The only responses are fixed synthetic fixtures.
//! There is no request path to a profile, file, native action or external URL.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

use super::localhost;

pub(super) const PAGE: &[u8] = include_bytes!("../../lab/page.html");
const PEER: Ipv4Addr = Ipv4Addr::new(127, 0, 0, 2);
const HTML: &str = "text/html; charset=utf-8";
const TEXT: &str = "text/plain";
const TIMEOUT: Duration = Duration::from_secs(2);

pub(super) fn listen() -> io::Result<SocketAddr> {
    let a = TcpListener::bind(localhost(0))?;
    let address = a.local_addr()?;
    let b = TcpListener::bind((PEER, address.port()))?;
    for (listener, peer) in [(a, false), (b, true)] {
        std::thread::Builder::new().name("rh-lab-http".into()).spawn(move || {
            for incoming in listener.incoming() {
                let Ok(mut stream) = incoming else { break };
                let _ = serve(&mut stream, peer, address.port());
            }
        })?;
    }
    // A real positive control against the exact host and path the renderer
    // will request. A closed port would not be evidence of a denial.
    let mut stream = TcpStream::connect_timeout(&address, TIMEOUT)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    write!(stream, "GET / HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n")?;
    let mut response = Vec::new();
    stream.take(128 * 1024).read_to_end(&mut response)?;
    if !response.starts_with(b"HTTP/1.1 200 ") || !response.ends_with(PAGE) {
        return Err(io::Error::other("loopback positive control failed"));
    }
    Ok(address)
}

fn cookie_check(request: &str, peer: bool) -> bool {
    let Some(cookies) = request
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find_map(|(name, value)| name.eq_ignore_ascii_case("cookie").then_some(value))
    else {
        return false;
    };
    let has = |item: &str| cookies.split(';').any(|value| value.trim() == item);
    if peer {
        has("serverB=1") && has("peer=ok") && !has("lab=ok") && !has("serverA=1")
    } else {
        has("serverA=1") && has("lab=ok") && !has("peer=ok") && !has("serverB=1")
    }
}

fn serve(stream: &mut TcpStream, peer: bool, port: u16) -> io::Result<()> {
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let mut buf = [0u8; 8192];
    let mut n = 0;
    while !buf[..n].windows(4).any(|p| p == b"\r\n\r\n") {
        let read = stream.read(&mut buf[n..])?;
        if read == 0 {
            return Ok(());
        }
        n += read;
    }
    let Ok(request) = std::str::from_utf8(&buf[..n]) else { return Ok(()) };
    let Some((path, _)) = request.strip_prefix("GET ").and_then(|r| r.split_once(" HTTP/1.")) else { return Ok(()) };
    let site = if peer { 'B' } else { 'A' };
    let mut status = "200 OK";
    let mut headers = String::new();
    let (mime, body): (&str, &[u8]) = match (peer, path) {
        (false, "/") => {
            headers = "Set-Cookie: serverA=1; HttpOnly; Path=/; SameSite=Strict\r\n".into();
            (HTML, PAGE)
        }
        (false, "/redirect" | "/popup") | (true, "/back") => {
            let target = match path {
                "/redirect" => format!("http://{PEER}:{port}/other"),
                "/popup" => format!("http://{PEER}:{port}/new"),
                _ => format!("http://127.0.0.1:{port}/return"),
            };
            status = "302 Found";
            headers = format!("Location: {target}\r\n");
            (TEXT, b"")
        }
        (true, "/other" | "/new") | (false, "/return") => {
            if peer {
                headers = "Set-Cookie: serverB=1; HttpOnly; Path=/; SameSite=Strict\r\n".into();
            }
            (HTML, include_bytes!("../../lab/sites.html"))
        }
        (_, "/cookie-check") => {
            let ok = cookie_check(request, peer);
            log::info!("lab cookie check site={site} passed={ok}");
            (TEXT, if ok { b"ok" } else { b"failed" })
        }
        (_, "/popup-passed" | "/site-passed" | "/checks-failed") => (TEXT, b"ok"),
        (_, "/checks.css") => ("text/css", include_bytes!("../../lab/checks.css")),
        (false, "/scroll") => (HTML, include_bytes!("../../lab/scroll.html")),
        (false, "/media") => (HTML, include_bytes!("../../lab/media.html")),
        (false, "/blue.webm") => ("video/webm", include_bytes!("../../../crates/media/tests/fixtures/blue-vp9.webm")),
        (false, "/tone.ogg") => ("audio/ogg", include_bytes!("../../../crates/media/tests/fixtures/tone.ogg")),
        _ => {
            status = "404 Not Found";
            (TEXT, b"")
        }
    };
    if status != "404 Not Found" {
        log::info!("lab loopback site={site} path={path} status={status} bytes={}", body.len());
    }
    write!(stream, "HTTP/1.1 {status}\r\n{headers}Content-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", body.len())?;
    stream.write_all(body)
}
