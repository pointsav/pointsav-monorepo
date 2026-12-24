// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! `capture`: keep one page of a running site as a fixture file.
//!
//! Plain HTTP only, and only to this machine or its private network (loopback, 10/8, 172.16/12,
//! 192.168/16): the check is made on the address the name resolves to, before any connection. A
//! capture never overwrites a fixture. It sends nothing but a GET for the path; it follows no
//! redirect and runs no script.

use crate::pack::is_file_name;
use std::io::{Read, Write};
use std::net::{IpAddr, TcpStream, ToSocketAddrs};
use std::path::Path;
use std::time::Duration;
use tool_precedent_core::fence::hash;
use tool_precedent_core::tree::Root;

/// Largest page kept.
pub const MAX_BYTES: usize = 8 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(10);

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

/// Split a raw response into its status, content type, announced length and body.
fn split_response(raw: &[u8]) -> Result<Reply, String> {
    let end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("the reply has no header end")?;
    let head = String::from_utf8_lossy(raw.get(..end).unwrap_or_default()).into_owned();
    let body = raw.get(end + 4..).unwrap_or_default();
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or("the status line is not understood")?;
    let (mut ctype, mut chunked, mut announced) = (String::new(), false, None);
    for l in lines {
        let lower = l.to_ascii_lowercase();
        if let Some(v) = lower.strip_prefix("content-type:") {
            ctype = v.trim().to_string();
        } else if let Some(v) = lower.strip_prefix("content-length:") {
            announced = Some(
                v.trim()
                    .parse::<usize>()
                    .map_err(|_| "the Content-Length is not a number")?,
            );
        } else if lower.starts_with("transfer-encoding:") && lower.contains("chunked") {
            chunked = true;
        }
    }
    let body = if chunked {
        decode_chunked(body)?
    } else {
        body.to_vec()
    };
    Ok(Reply {
        status,
        content_type: ctype,
        // a chunked body carries its own end marker; the length header does not apply to it
        announced: if chunked { None } else { announced },
        body,
    })
}

/// Fetch a page body.
///
/// # Errors
/// The address is not local, the connection or read fails, the status is not 200, or the page is
/// not HTML, is too large or is shorter than the length the server announced.
pub fn fetch(url: &str) -> Result<String, String> {
    let u = parse_url(url)?;
    let addr = (u.host.as_str(), u.port)
        .to_socket_addrs()
        .map_err(|e| format!("{}: {e}", u.host))?
        .find(|a| is_local(a.ip()))
        .ok_or("that address is not on this machine or its private network; nothing was sent")?;
    let mut s = TcpStream::connect_timeout(&addr, TIMEOUT).map_err(|e| format!("{addr}: {e}"))?;
    s.set_read_timeout(Some(TIMEOUT))
        .map_err(|e| e.to_string())?;
    let req = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nAccept: text/html\r\nConnection: close\r\n\r\n",
        u.path, u.host
    );
    s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    s.take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut raw)
        .map_err(|e| e.to_string())?;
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

#[derive(Debug, PartialEq, Eq)]
pub struct Captured {
    pub file: String,
    pub bytes: usize,
    pub hash: String,
}

/// Capture `url` as `<name>.html` (and a `<name>.capture` note) in `into`. Never overwrites.
///
/// # Errors
/// A bad name, a failed fetch, or a fixture that already exists.
pub fn capture(url: &str, name: &str, into: &Path) -> Result<Captured, String> {
    let ok = !name.is_empty()
        && name.len() <= 48
        && name
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-');
    if !ok || !is_file_name(name) {
        return Err("--name must be lower-case letters, digits and hyphens".into());
    }
    let page = fetch(url)?;
    std::fs::create_dir_all(into).map_err(|e| format!("{}: {e}", into.display()))?;
    let root = Root::new(into).map_err(|e| e.to_string())?;
    let file = format!("{name}.html");
    if into.join(&file).exists() {
        return Err(format!("{file} already exists; a capture never overwrites"));
    }
    let h = hash(&page);
    root.write_atomic(&file, &page, None)
        .map_err(|e| e.to_string())?;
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
}
