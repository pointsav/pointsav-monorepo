// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! `capture`: keep one page of a running site as a fixture file.
//!
//! Plain HTTP only, and only to this machine or its private network (loopback, 10/8, 172.16/12,
//! 192.168/16): the check is made on the address the name resolves to, before any connection. A
//! capture never overwrites a fixture: the page is written to a temporary file and linked to its
//! final name in one step that fails if the name is taken, so two captures of one name cannot both
//! succeed. A capture has an overall time limit (`DEADLINE`, counted from the start of the
//! connection) as well as a limit on each read, so a server that sends a byte at a time cannot
//! hold it open. It sends nothing but a GET for the path; it follows no redirect and runs no
//! script. `probe` is the same GET without keeping anything: it reads the reply head only and
//! reports the status, the content type and the `Location`, whatever the status. Either command can
//! be limited to loopback (`Scope::Loopback`), a narrower check than the private network.

use crate::pack::is_file_name;
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, TcpStream, ToSocketAddrs};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tool_precedent_core::fence::hash;
use tool_precedent_core::tree::Root;

/// Largest page kept.
pub const MAX_BYTES: usize = 8 * 1024 * 1024;
/// Longest wait for one connect, write or read.
const TIMEOUT: Duration = Duration::from_secs(10);
/// Longest a whole capture may take, from the start of the connection to the last byte read.
pub const DEADLINE: Duration = Duration::from_mins(1);

/// Which addresses a connection may go to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Loopback, 10/8, 172.16/12 and 192.168/16 (the default).
    Private,
    /// Loopback only: 127/8 and `::1`.
    Loopback,
}

impl Scope {
    #[must_use]
    fn allows(self, ip: IpAddr) -> bool {
        match self {
            Scope::Private => is_local(ip),
            Scope::Loopback => ip.is_loopback(),
        }
    }

    fn refusal(self) -> &'static str {
        match self {
            Scope::Private => {
                "that address is not on this machine or its private network; nothing was sent"
            }
            Scope::Loopback => "that address is not loopback (127/8 or ::1); nothing was sent",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Url {
    pub host: String,
    pub port: u16,
    pub path: String,
}

/// `http://host[:port][/path]`.
///
/// # Errors
/// The text is not an `http://` address.
pub fn parse_url(u: &str) -> Result<Url, String> {
    let rest = u
        .strip_prefix("http://")
        .ok_or("only http:// addresses on this machine or its private network can be captured")?;
    let (authority, path) = rest.split_once('/').map_or((rest, ""), |(a, p)| (a, p));
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().map_err(|_| "the port is not a number")?),
        None => (authority, 80),
    };
    if host.is_empty()
        || !host
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".-".contains(&c))
    {
        return Err("the host name has unexpected characters".into());
    }
    if path.bytes().any(|c| c <= b' ' || c == 0x7f) {
        return Err("the path has unexpected characters".into());
    }
    Ok(Url {
        host: host.to_string(),
        port,
        path: format!("/{path}"),
    })
}

/// Is this address on this machine or its private network?
#[must_use]
pub fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.is_loopback() || v.is_private(),
        IpAddr::V6(v) => v.is_loopback(),
    }
}

fn decode_chunked(body: &[u8]) -> Result<Vec<u8>, String> {
    let (mut out, mut rest) = (Vec::new(), body);
    for _ in 0..=MAX_BYTES {
        let end = rest
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or("a chunk header is cut short")?;
        let (size_line, after) = rest.split_at(end);
        let size_text = String::from_utf8_lossy(size_line);
        let size_text = size_text.split(';').next().unwrap_or_default().trim();
        let size = usize::from_str_radix(size_text, 16).map_err(|_| "a chunk size is not hex")?;
        let data = after.get(2..).ok_or("a chunk is cut short")?;
        if size == 0 {
            return Ok(out);
        }
        let chunk = data.get(..size).ok_or("a chunk is cut short")?;
        out.extend_from_slice(chunk);
        if out.len() > MAX_BYTES {
            return Err("the page is larger than the limit".into());
        }
        rest = data.get(size + 2..).ok_or("a chunk is cut short")?;
    }
    Err("too many chunks".into())
}

/// A reply taken apart.
struct Reply {
    status: u16,
    content_type: String,
    /// The `Content-Length` the server announced, when it sent one.
    announced: Option<usize>,
    body: Vec<u8>,
}

/// The header lines of a reply, read.
struct Head {
    status: u16,
    content_type: String,
    location: Option<String>,
    chunked: bool,
    announced: Option<usize>,
}

/// Read a reply head (everything before the blank line).
fn parse_head(head: &str) -> Result<Head, String> {
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or("the status line is not understood")?;
    let mut h = Head {
        status,
        content_type: String::new(),
        location: None,
        chunked: false,
        announced: None,
    };
    for l in lines {
        let lower = l.to_ascii_lowercase();
        if let Some(v) = lower.strip_prefix("content-type:") {
            h.content_type = v.trim().to_string();
        } else if let Some(v) = lower.strip_prefix("content-length:") {
            h.announced = Some(
                v.trim()
                    .parse::<usize>()
                    .map_err(|_| "the Content-Length is not a number")?,
            );
        } else if lower.starts_with("transfer-encoding:") && lower.contains("chunked") {
            h.chunked = true;
        } else if lower.starts_with("location:") {
            // the address keeps its case; only the field name was matched without it
            h.location = l.get("location:".len()..).map(|v| v.trim().to_string());
        }
    }
    Ok(h)
}

/// Split a raw response into its status, content type, announced length and body.
fn split_response(raw: &[u8]) -> Result<Reply, String> {
    let end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("the reply has no header end")?;
    let head = String::from_utf8_lossy(raw.get(..end).unwrap_or_default()).into_owned();
    let body = raw.get(end + 4..).unwrap_or_default();
    let h = parse_head(&head)?;
    let body = if h.chunked {
        decode_chunked(body)?
    } else {
        body.to_vec()
    };
    Ok(Reply {
        status: h.status,
        content_type: h.content_type,
        // a chunked body carries its own end marker; the length header does not apply to it
        announced: if h.chunked { None } else { h.announced },
        body,
    })
}

/// The time left of `total` since `started`, at most `TIMEOUT`; an error once it has run out.
fn time_left(started: Instant, total: Duration) -> Result<Duration, String> {
    let left = total.saturating_sub(started.elapsed());
    if left.is_zero() {
        return Err(format!(
            "timed out: the server did not finish the page within {} s",
            total.as_secs_f64()
        ));
    }
    Ok(left.min(TIMEOUT))
}

/// Connect to the first address `url` names that `scope` allows and send the GET.
fn open(
    url: &str,
    started: Instant,
    total: Duration,
    scope: Scope,
    accept: &str,
) -> Result<TcpStream, String> {
    let u = parse_url(url)?;
    let addr = (u.host.as_str(), u.port)
        .to_socket_addrs()
        .map_err(|e| format!("{}: {e}", u.host))?
        .find(|a| scope.allows(a.ip()))
        .ok_or(scope.refusal())?;
    let mut s = TcpStream::connect_timeout(&addr, time_left(started, total)?)
        .map_err(|e| format!("{addr}: {e}"))?;
    s.set_write_timeout(Some(time_left(started, total)?))
        .map_err(|e| e.to_string())?;
    let req = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nAccept: {accept}\r\nConnection: close\r\n\r\n",
        u.path, u.host
    );
    s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    Ok(s)
}

/// Read the reply until the server closes, the limit on size is passed, or time runs out. Each
/// read waits no longer than the time left of `total`.
fn read_reply(s: &mut TcpStream, started: Instant, total: Duration) -> Result<Vec<u8>, String> {
    let (mut raw, mut buf) = (Vec::new(), [0u8; 8192]);
    while raw.len() <= MAX_BYTES {
        s.set_read_timeout(Some(time_left(started, total)?))
            .map_err(|e| e.to_string())?;
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(buf.get(..n).unwrap_or_default()),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => {
                return Err("timed out: the server stopped sending".into());
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(raw)
}

/// Fetch a page body, within `DEADLINE`.
///
/// # Errors
/// The address is not local, the connection or read fails or times out, the status is not 200, or
/// the page is not HTML, is too large or is shorter than the length the server announced.
pub fn fetch(url: &str) -> Result<String, String> {
    fetch_within(url, DEADLINE)
}

/// As `fetch`, with the whole fetch (connect and every read) limited to `total`.
///
/// # Errors
/// As `fetch`; a fetch not finished within `total` fails with a `timed out` message.
pub fn fetch_within(url: &str, total: Duration) -> Result<String, String> {
    fetch_scoped(url, total, Scope::Private)
}

/// As `fetch_within`, with the addresses limited to `scope`.
///
/// # Errors
/// As `fetch`; an address `scope` does not allow fails before anything is sent.
pub fn fetch_scoped(url: &str, total: Duration, scope: Scope) -> Result<String, String> {
    let started = Instant::now();
    let mut s = open(url, started, total, scope, "text/html")?;
    let raw = read_reply(&mut s, started, total)?;
    if raw.len() > MAX_BYTES {
        return Err("the page is larger than the limit".into());
    }
    let Reply {
        status,
        content_type,
        announced,
        mut body,
    } = split_response(&raw)?;
    if status != 200 {
        return Err(format!(
            "the server answered {status}, not 200 (no redirect is followed)"
        ));
    }
    if !content_type.contains("text/html") {
        return Err(format!("the page is `{content_type}`, not text/html"));
    }
    if let Some(n) = announced {
        if body.len() < n {
            return Err(format!(
                "the page was cut short: the server announced {n} bytes and sent {}",
                body.len()
            ));
        }
        body.truncate(n);
    }
    String::from_utf8(body).map_err(|_| "the page is not UTF-8".into())
}

/// Longest a probe may take, from the start of the connection to the end of the reply head.
pub const PROBE_DEADLINE: Duration = Duration::from_secs(15);
/// Largest reply head read; a longer one is refused.
const MAX_HEAD: usize = 64 * 1024;

/// What a route answered: the status line, content type and `Location` of its reply.
#[derive(Debug, PartialEq, Eq)]
pub struct Probed {
    pub status: u16,
    /// Empty when the reply has no `Content-Type`.
    pub content_type: String,
    pub location: Option<String>,
}

/// Read bytes until the blank line that ends a reply head (or the limit, or time, runs out).
fn read_head(s: &mut TcpStream, started: Instant, total: Duration) -> Result<String, String> {
    let (mut raw, mut buf) = (Vec::new(), [0u8; 4096]);
    loop {
        if let Some(end) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            return Ok(String::from_utf8_lossy(raw.get(..end).unwrap_or_default()).into_owned());
        }
        if raw.len() > MAX_HEAD {
            return Err("the reply head is longer than the limit".into());
        }
        s.set_read_timeout(Some(time_left(started, total)?))
            .map_err(|e| e.to_string())?;
        match s.read(&mut buf) {
            Ok(0) => return Err("the reply ended before its head did".into()),
            Ok(n) => raw.extend_from_slice(buf.get(..n).unwrap_or_default()),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => {
                return Err("timed out: the server stopped sending".into());
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// Send one GET to `url` and report what came back, whatever the status. Nothing is followed,
/// kept or written; the body is never read.
///
/// # Errors
/// The address is not allowed by `scope`, the connection fails or times out within `total`, or
/// the reply head is not understood.
pub fn probe_within(url: &str, total: Duration, scope: Scope) -> Result<Probed, String> {
    let started = Instant::now();
    let mut s = open(url, started, total, scope, "*/*")?;
    let h = parse_head(&read_head(&mut s, started, total)?)?;
    Ok(Probed {
        status: h.status,
        content_type: h.content_type,
        location: h.location,
    })
}

/// As `probe_within`, within `PROBE_DEADLINE`.
///
/// # Errors
/// As `probe_within`.
pub fn probe(url: &str, scope: Scope) -> Result<Probed, String> {
    probe_within(url, PROBE_DEADLINE, scope)
}

#[derive(Debug, PartialEq, Eq)]
pub struct Captured {
    pub file: String,
    pub bytes: usize,
    pub hash: String,
}

/// Put `content` at `path` as a new file, never replacing one. It is written and synced under a
/// temporary name beside `path`, then hard-linked to `path`: the link fails with `AlreadyExists`
/// if the name is taken, so of two simultaneous placements one fails. Where the folder cannot
/// hold hard links the file is created in place with `create_new`, which is just as exclusive.
fn place_new(path: &Path, content: &str) -> Result<(), String> {
    static N: AtomicUsize = AtomicUsize::new(0);
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let taken = || format!("{name} already exists; a capture never overwrites");
    let tmp = path.with_file_name(format!(
        ".{name}.new.{}.{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let res = (|| {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        f.write_all(content.as_bytes())?;
        f.sync_all()?;
        match std::fs::hard_link(&tmp, path) {
            Err(e) if e.kind() != ErrorKind::AlreadyExists => {
                let mut f = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(path)?;
                f.write_all(content.as_bytes())?;
                f.sync_all()
            }
            other => other,
        }
    })();
    let _ = std::fs::remove_file(&tmp);
    res.map_err(|e| {
        if e.kind() == ErrorKind::AlreadyExists {
            taken()
        } else {
            format!("{}: {e}", path.display())
        }
    })
}

/// Capture `url` as `<name>.html` (and a `<name>.capture` note) in `into`. Never overwrites.
///
/// # Errors
/// A bad name, a failed or timed-out fetch, or a fixture that already exists.
pub fn capture(url: &str, name: &str, into: &Path) -> Result<Captured, String> {
    capture_within(url, name, into, DEADLINE)
}

/// As `capture`, with the fetch limited to `total` in all.
///
/// # Errors
/// As `capture`.
pub fn capture_within(
    url: &str,
    name: &str,
    into: &Path,
    total: Duration,
) -> Result<Captured, String> {
    capture_scoped(url, name, into, total, Scope::Private)
}

/// As `capture_within`, with the addresses limited to `scope`.
///
/// # Errors
/// As `capture`.
pub fn capture_scoped(
    url: &str,
    name: &str,
    into: &Path,
    total: Duration,
    scope: Scope,
) -> Result<Captured, String> {
    let ok = !name.is_empty()
        && name.len() <= 48
        && name
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-');
    if !ok || !is_file_name(name) {
        return Err("--name must be lower-case letters, digits and hyphens".into());
    }
    let page = fetch_scoped(url, total, scope)?;
    std::fs::create_dir_all(into).map_err(|e| format!("{}: {e}", into.display()))?;
    let root = Root::new(into).map_err(|e| e.to_string())?;
    let file = format!("{name}.html");
    let target = root.resolve(&file).map_err(|e| e.to_string())?;
    place_new(&target, &page)?;
    let h = hash(&page);
    let note = format!("url: {url}\nbytes: {}\nhash: {h}\n", page.len());
    root.write_atomic(&format!("{name}.capture"), &note, None)
        .map_err(|e| e.to_string())?;
    Ok(Captured {
        file,
        bytes: page.len(),
        hash: h,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::scratch;
    use std::net::TcpListener;

    fn serve_once(reply: Vec<u8>) -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut s, _)) = l.accept() {
                let mut buf = [0u8; 1024];
                let _ = s.read(&mut buf);
                let _ = s.write_all(&reply);
            }
        });
        port
    }

    #[test]
    fn urls_and_addresses_are_checked_before_anything_is_sent() {
        assert_eq!(
            parse_url("http://192.0.2.9:9090/a/b").unwrap(),
            Url {
                host: "192.0.2.9".into(),
                port: 9090,
                path: "/a/b".into()
            }
        );
        assert_eq!(parse_url("http://localhost").unwrap().path, "/");
        assert!(parse_url("https://localhost/").is_err());
        assert!(parse_url("http://a b/").is_err());
        assert!(is_local("127.0.0.1".parse().unwrap()) && is_local("10.1.2.3".parse().unwrap()));
        assert!(
            is_local("192.168.1.1".parse().unwrap()) && is_local("172.16.0.1".parse().unwrap())
        );
        assert!(!is_local("8.8.8.8".parse().unwrap()) && !is_local("172.32.0.1".parse().unwrap()));
        assert!(fetch("http://8.8.8.8/")
            .unwrap_err()
            .contains("not on this machine"));
    }

    #[test]
    fn a_plain_and_a_chunked_page_are_read_and_a_capture_never_overwrites() {
        let plain =
            b"HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>hi</p>".to_vec();
        let port = serve_once(plain);
        assert_eq!(
            fetch(&format!("http://127.0.0.1:{port}/")).unwrap(),
            "<p>hi</p>"
        );
        let chunked = b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nTransfer-Encoding: chunked\r\n\r\n4\r\n<p>h\r\n3\r\ni</\r\n2\r\np>\r\n0\r\n\r\n".to_vec();
        let port = serve_once(chunked);
        let d = scratch();
        let c = capture(&format!("http://127.0.0.1:{port}/x"), "home", &d.join("fx")).unwrap();
        assert_eq!(c.bytes, 9);
        assert_eq!(
            std::fs::read_to_string(d.join("fx/home.html")).unwrap(),
            "<p>hi</p>"
        );
        assert!(std::fs::read_to_string(d.join("fx/home.capture"))
            .unwrap()
            .contains("bytes: 9"));
        let port = serve_once(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\nx".to_vec());
        let again = capture(&format!("http://127.0.0.1:{port}/"), "home", &d.join("fx"));
        assert!(again.unwrap_err().contains("never overwrites"));
    }

    #[test]
    fn a_probe_reports_status_type_and_location_for_any_status_and_follows_nothing() {
        let r = b"HTTP/1.1 301 Moved Permanently\r\nLocation: /New/Path?A=b\r\nContent-Type: text/plain\r\nContent-Length: 4000\r\n\r\nmoved".to_vec();
        let port = serve_once(r);
        let p = probe(&format!("http://127.0.0.1:{port}/old"), Scope::Loopback).unwrap();
        assert_eq!(
            p,
            Probed {
                status: 301,
                content_type: "text/plain".into(),
                location: Some("/New/Path?A=b".into())
            }
        );
        let port =
            serve_once(b"HTTP/1.1 404 Not Found\r\nContent-Type: text/html\r\n\r\n".to_vec());
        let p = probe(&format!("http://127.0.0.1:{port}/"), Scope::Private).unwrap();
        assert_eq!((p.status, p.location), (404, None));
        // a reply that ends before its head does is an error, not a guess
        let port = serve_once(b"HTTP/1.1 200 OK\r\nContent-Ty".to_vec());
        assert!(probe(&format!("http://127.0.0.1:{port}/"), Scope::Private)
            .unwrap_err()
            .contains("before its head"));
    }

    #[test]
    fn a_probe_sends_only_a_get_and_loopback_scope_refuses_a_private_address_unsent() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = [0u8; 2048];
            let n = s.read(&mut buf).unwrap();
            let _ = s.write_all(b"HTTP/1.1 204 No Content\r\n\r\n");
            String::from_utf8_lossy(&buf[..n]).into_owned()
        });
        probe(&format!("http://127.0.0.1:{port}/a/b"), Scope::Loopback).unwrap();
        let sent = h.join().unwrap();
        assert!(sent.starts_with("GET /a/b HTTP/1.1\r\n"), "{sent}");
        assert_eq!(sent.matches("\r\n").count(), 5, "{sent}");
        // 10.0.0.1 is private, so Private would try it (and nothing listens); Loopback must
        // refuse before any connection
        let e = probe("http://10.0.0.1:9/", Scope::Loopback).unwrap_err();
        assert!(
            e.contains("not loopback") && e.contains("nothing was sent"),
            "{e}"
        );
        let e = fetch_scoped("http://192.168.1.1/", DEADLINE, Scope::Loopback).unwrap_err();
        assert!(e.contains("not loopback"), "{e}");
        let d = scratch();
        let e =
            capture_scoped("http://172.16.0.1/", "x", &d, DEADLINE, Scope::Loopback).unwrap_err();
        assert!(e.contains("not loopback") && !d.join("x.html").exists());
        assert!(probe("http://8.8.8.8/", Scope::Private)
            .unwrap_err()
            .contains("not on this machine"));
    }

    #[test]
    fn a_probe_has_its_own_overall_limit() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            for b in b"HTTP/1.1 200 OK\r\nX: ".iter().cycle().take(40) {
                if s.write_all(&[*b]).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(40));
            }
        });
        let e = probe_within(
            &format!("http://127.0.0.1:{port}/"),
            Duration::from_millis(300),
            Scope::Loopback,
        )
        .unwrap_err();
        assert!(e.contains("timed out"), "{e}");
        h.join().unwrap();
    }

    #[test]
    fn a_page_shorter_than_its_announced_length_is_refused() {
        let cut =
            b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 5000\r\n\r\n<p>cut"
                .to_vec();
        let port = serve_once(cut);
        let e = fetch(&format!("http://127.0.0.1:{port}/")).unwrap_err();
        assert!(e.contains("cut short") && e.contains("5000"), "{e}");
        let d = scratch();
        let port = serve_once(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 5000\r\n\r\n<p>cut"
                .to_vec(),
        );
        assert!(capture(&format!("http://127.0.0.1:{port}/"), "home", &d.join("fx")).is_err());
        assert!(!d.join("fx/home.html").exists());
        // the exact length, and a length with extra bytes after it, are read as announced
        let port = serve_once(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 9\r\n\r\n<p>hi</p>EXTRA".to_vec());
        assert_eq!(
            fetch(&format!("http://127.0.0.1:{port}/")).unwrap(),
            "<p>hi</p>"
        );
        let port = serve_once(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: nine\r\n\r\nx".to_vec(),
        );
        assert!(fetch(&format!("http://127.0.0.1:{port}/"))
            .unwrap_err()
            .contains("not a number"));
    }

    #[test]
    fn other_answers_are_refused() {
        let port = serve_once(b"HTTP/1.1 302 Found\r\nLocation: /x\r\n\r\n".to_vec());
        assert!(fetch(&format!("http://127.0.0.1:{port}/"))
            .unwrap_err()
            .contains("302"));
        let port = serve_once(b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\n\r\nx".to_vec());
        assert!(fetch(&format!("http://127.0.0.1:{port}/"))
            .unwrap_err()
            .contains("not text/html"));
        assert!(capture("http://127.0.0.1:1/", "Bad Name", &scratch()).is_err());
    }

    /// A server that sends a good header, then one byte at a time, until the client goes away.
    fn serve_drip(gap: Duration) -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut s, _)) = l.accept() {
                let mut buf = [0u8; 1024];
                let _ = s.read(&mut buf);
                let head = b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\n";
                if s.write_all(head).is_err() {
                    return;
                }
                for _ in 0..200 {
                    std::thread::sleep(gap);
                    if s.write_all(b"x").is_err() {
                        return;
                    }
                }
            }
        });
        port
    }

    #[test]
    fn a_server_that_drips_bytes_cannot_hold_a_capture_past_the_deadline() {
        let d = scratch();
        let port = serve_drip(Duration::from_millis(100));
        let total = Duration::from_millis(600);
        let t = Instant::now();
        let e = capture_within(
            &format!("http://127.0.0.1:{port}/"),
            "slow",
            &d.join("fx"),
            total,
        )
        .unwrap_err();
        let took = t.elapsed();
        assert!(e.contains("timed out"), "{e}");
        assert!(took >= total, "{took:?}");
        // each read alone would wait 10 s and the drip lasts 20 s: only the deadline stops it
        assert!(took < total + Duration::from_secs(2), "{took:?}");
        assert!(
            !d.join("fx").exists(),
            "nothing is written when the deadline passes"
        );
        let port = serve_drip(Duration::from_millis(100));
        let e = fetch_within(&format!("http://127.0.0.1:{port}/"), total).unwrap_err();
        assert!(e.contains("timed out"), "{e}");
    }

    #[test]
    fn a_fast_page_is_unaffected_by_the_deadline() {
        let port =
            serve_once(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\n<p>hi</p>".to_vec());
        let url = format!("http://127.0.0.1:{port}/");
        assert_eq!(
            fetch_within(&url, Duration::from_secs(5)).unwrap(),
            "<p>hi</p>"
        );
    }

    #[test]
    fn simultaneous_captures_of_one_name_have_exactly_one_winner() {
        const THREADS: usize = 16;
        for round in 0..10 {
            let d = scratch();
            let into = d.join("fx");
            let gate = std::sync::Arc::new(std::sync::Barrier::new(THREADS));
            let urls: Vec<String> = (0..THREADS)
                .map(|i| {
                    let body = format!("<p>writer {i} of round {round}</p>");
                    let reply = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\n{body}");
                    format!("http://127.0.0.1:{}/", serve_once(reply.into_bytes()))
                })
                .collect();
            let handles: Vec<_> = urls
                .into_iter()
                .map(|u| {
                    let (gate, into) = (gate.clone(), into.clone());
                    std::thread::spawn(move || {
                        gate.wait();
                        capture(&u, "home", &into)
                    })
                })
                .collect();
            let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
            let wins: Vec<_> = results.iter().filter_map(|r| r.as_ref().ok()).collect();
            assert_eq!(wins.len(), 1, "round {round}: {results:?}");
            for r in results.iter().filter_map(|r| r.as_ref().err()) {
                assert!(r.contains("never overwrites"), "{r}");
            }
            let kept = std::fs::read_to_string(into.join("home.html")).unwrap();
            assert_eq!(hash(&kept), wins[0].hash, "round {round}");
            assert_eq!(kept.len(), wins[0].bytes);
            assert!(std::fs::read_to_string(into.join("home.capture"))
                .unwrap()
                .contains(&wins[0].hash));
            let mut names: Vec<String> = std::fs::read_dir(&into)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            assert_eq!(
                names,
                ["home.capture", "home.html"],
                "no temporary file is left"
            );
        }
    }
}
