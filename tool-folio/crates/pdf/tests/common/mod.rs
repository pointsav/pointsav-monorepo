// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! A small PDF reader and hand-built image files shared by the image tests.

#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::panic,
    clippy::trivially_copy_pass_by_ref,
    clippy::many_single_char_names,
    clippy::format_collect
)]

use std::collections::BTreeMap;

// ---------------------------------------------------------------------------------------
// Generic PDF reader

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum V {
    Name(String),
    Int(i64),
    Real(f64),
    Str(Vec<u8>),
    Ref(usize),
    Dict(BTreeMap<String, V>),
    Arr(Vec<V>),
    Word(String),
}

impl V {
    pub(crate) fn dict(&self) -> &BTreeMap<String, V> {
        match self {
            V::Dict(d) => d,
            other => panic!("not a dictionary: {other:?}"),
        }
    }
    pub(crate) fn arr(&self) -> &[V] {
        match self {
            V::Arr(a) => a,
            other => panic!("not an array: {other:?}"),
        }
    }
    pub(crate) fn name(&self) -> &str {
        match self {
            V::Name(n) => n,
            other => panic!("not a name: {other:?}"),
        }
    }
    pub(crate) fn int(&self) -> i64 {
        match self {
            V::Int(n) => *n,
            other => panic!("not an integer: {other:?}"),
        }
    }
    pub(crate) fn rf(&self) -> usize {
        match self {
            V::Ref(n) => *n,
            other => panic!("not a reference: {other:?}"),
        }
    }
    pub(crate) fn get(&self, k: &str) -> Option<&V> {
        self.dict().get(k)
    }
}

fn skip_ws(b: &[u8], i: &mut usize) {
    while b.get(*i).is_some_and(u8::is_ascii_whitespace) {
        *i += 1;
    }
}

fn is_delim(c: u8) -> bool {
    c.is_ascii_whitespace() || b"/<>[]()".contains(&c)
}

fn parse(b: &[u8], i: &mut usize) -> V {
    skip_ws(b, i);
    match b[*i] {
        b'<' if b[*i + 1] == b'<' => {
            *i += 2;
            let mut d = BTreeMap::new();
            loop {
                skip_ws(b, i);
                if b[*i] == b'>' {
                    *i += 2;
                    return V::Dict(d);
                }
                let k = parse(b, i);
                let v = parse(b, i);
                d.insert(k.name().to_string(), v);
            }
        }
        b'<' => {
            let end = b[*i..].iter().position(|c| *c == b'>').unwrap() + *i;
            let hex: Vec<u8> = b[*i + 1..end]
                .iter()
                .copied()
                .filter(|c| !c.is_ascii_whitespace())
                .collect();
            *i = end + 1;
            V::Str(
                hex.chunks(2)
                    .map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap())
                    .collect(),
            )
        }
        b'[' => {
            *i += 1;
            let mut a = Vec::new();
            loop {
                skip_ws(b, i);
                if b[*i] == b']' {
                    *i += 1;
                    return V::Arr(a);
                }
                a.push(parse(b, i));
            }
        }
        b'/' => {
            let s = *i + 1;
            *i = s;
            while *i < b.len() && !is_delim(b[*i]) {
                *i += 1;
            }
            V::Name(String::from_utf8_lossy(&b[s..*i]).to_string())
        }
        b'(' => {
            *i += 1;
            let mut out = Vec::new();
            while b[*i] != b')' {
                if b[*i] == b'\\' {
                    *i += 1;
                    if b[*i].is_ascii_digit() {
                        let mut v = 0_u32;
                        for _ in 0..3 {
                            if b[*i].is_ascii_digit() {
                                v = v * 8 + u32::from(b[*i] - b'0');
                                *i += 1;
                            }
                        }
                        out.push(v as u8);
                        continue;
                    }
                }
                out.push(b[*i]);
                *i += 1;
            }
            *i += 1;
            V::Str(out)
        }
        c if c.is_ascii_digit() || c == b'-' || c == b'.' => {
            let s = *i;
            while *i < b.len() && !is_delim(b[*i]) {
                *i += 1;
            }
            let t = std::str::from_utf8(&b[s..*i]).unwrap();
            if let Ok(n) = t.parse::<i64>() {
                // `n 0 R` is a reference.
                let mut j = *i;
                skip_ws(b, &mut j);
                if b.get(j) == Some(&b'0') && b.get(j + 1).is_some_and(u8::is_ascii_whitespace) {
                    let mut k = j + 1;
                    skip_ws(b, &mut k);
                    if b.get(k) == Some(&b'R') && b.get(k + 1).is_none_or(|c| is_delim(*c)) {
                        *i = k + 1;
                        return V::Ref(n as usize);
                    }
                }
                V::Int(n)
            } else {
                V::Real(t.parse().unwrap())
            }
        }
        _ => {
            let s = *i;
            while *i < b.len() && !is_delim(b[*i]) {
                *i += 1;
            }
            V::Word(String::from_utf8_lossy(&b[s..*i]).to_string())
        }
    }
}

pub(crate) struct Pdf {
    pub(crate) bytes: Vec<u8>,
    pub(crate) objs: Vec<(usize, usize)>,
}

pub(crate) fn rfind(h: &[u8], n: &[u8]) -> usize {
    h.windows(n.len()).rposition(|w| w == n).unwrap()
}

impl Pdf {
    pub(crate) fn parse(bytes: Vec<u8>) -> Self {
        let sx = rfind(&bytes, b"startxref\n");
        let xref_at: usize = String::from_utf8_lossy(&bytes[sx + 10..])
            .lines()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let table = String::from_utf8_lossy(&bytes[xref_at..sx]).to_string();
        let mut lines = table.lines();
        lines.next();
        let n: usize = lines
            .next()
            .unwrap()
            .split(' ')
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        let offsets: Vec<usize> = lines
            .skip(1)
            .take(n - 1)
            .map(|l| l[..10].parse().unwrap())
            .collect();
        let mut objs = vec![(0, 0)];
        for (i, off) in offsets.iter().enumerate() {
            let header = format!("{} 0 obj\n", i + 1);
            let end = offsets.get(i + 1).copied().unwrap_or(xref_at);
            objs.push((*off + header.len(), end - "\nendobj\n".len()));
        }
        Self { bytes, objs }
    }
    pub(crate) fn body(&self, id: usize) -> &[u8] {
        &self.bytes[self.objs[id].0..self.objs[id].1]
    }
    pub(crate) fn obj(&self, id: usize) -> V {
        let b = self.body(id);
        let end = b
            .windows(8)
            .position(|w| w == b"\nstream\n")
            .unwrap_or(b.len());
        let mut i = 0;
        parse(&b[..end], &mut i)
    }
    pub(crate) fn stream(&self, id: usize) -> &[u8] {
        let b = self.body(id);
        let s = b.windows(8).position(|w| w == b"\nstream\n").unwrap() + 8;
        &b[s..b.len() - "\nendstream".len()]
    }
    pub(crate) fn count_objects(&self) -> usize {
        self.objs.len()
    }
    pub(crate) fn catalog(&self) -> V {
        let t =
            String::from_utf8_lossy(&self.bytes[rfind(&self.bytes, b"trailer\n")..]).to_string();
        let at = t.find("/Root ").unwrap() + 6;
        let id: usize = t[at..].split_whitespace().next().unwrap().parse().unwrap();
        self.obj(id)
    }
    pub(crate) fn pages(&self) -> Vec<usize> {
        let cat = self.catalog();
        let mut out = Vec::new();
        self.collect_pages(cat.get("Pages").unwrap().rf(), &mut out);
        out
    }
    fn collect_pages(&self, node: usize, out: &mut Vec<usize>) {
        let d = self.obj(node);
        for k in d.get("Kids").unwrap().arr() {
            if self.obj(k.rf()).get("Type") == Some(&V::Name("Pages".into())) {
                self.collect_pages(k.rf(), out);
            } else {
                out.push(k.rf());
            }
        }
    }
    pub(crate) fn content(&self, page: usize) -> Vec<String> {
        let d = self.obj(page);
        let c = self.stream(d.get("Contents").unwrap().rf());
        c.split(|b| *b == b'\n')
            .map(|l| String::from_utf8_lossy(l).to_string())
            .collect()
    }
}

/// `bytes` rebuilt with every object body passed through `edit(id, body)` and the bodies in `extra`
/// added as new objects after the last one, with the offsets, the cross-reference table and the
/// trailer `/ID` recomputed, so the result passes the strict reader's checksum and layout checks
/// and reaches its structure checks (a forged file). `/Root` and `/Info` stay as they were.
pub(crate) fn forge_objects(
    bytes: &[u8],
    edit: &dyn Fn(usize, &[u8]) -> Vec<u8>,
    extra: &[&[u8]],
) -> Vec<u8> {
    let pdf = Pdf::parse(bytes.to_vec());
    let trailer = String::from_utf8_lossy(&bytes[rfind(bytes, b"trailer\n")..]).to_string();
    let number = |key: &str| -> String {
        let at = trailer.find(key).unwrap() + key.len();
        trailer[at..].split_whitespace().next().unwrap().to_string()
    };
    let (root, info) = (number("/Root "), number("/Info "));
    let mut out = bytes[..15].to_vec();
    let mut offsets = Vec::new();
    let bodies: Vec<Vec<u8>> = (1..pdf.count_objects())
        .map(|id| edit(id, pdf.body(id)))
        .chain(extra.iter().map(|b| b.to_vec()))
        .collect();
    for (i, body) in bodies.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let id: String = tool_folio_codec::sha256(&out)[..16]
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect();
    let xref_at = out.len();
    let n = offsets.len() + 1;
    out.extend_from_slice(format!("xref\n0 {n}\n0000000000 65535 f \n").as_bytes());
    for off in offsets {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {n} /Root {root} 0 R /Info {info} 0 R /ID [<{id}> <{id}>] >>\nstartxref\n{xref_at}\n%%EOF\n"
        )
        .as_bytes(),
    );
    out
}

/// `body` with the first `from` replaced by `to` (any length); panics if `from` is absent.
pub(crate) fn swap(body: &[u8], from: &str, to: &str) -> Vec<u8> {
    let at = body
        .windows(from.len())
        .position(|w| w == from.as_bytes())
        .unwrap();
    [&body[..at], to.as_bytes(), &body[at + from.len()..]].concat()
}

/// A PNG chunk: length, type, body, CRC.
pub(crate) fn chunk(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut covered = kind.to_vec();
    covered.extend_from_slice(body);
    let mut out = (body.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(&covered);
    out.extend_from_slice(&tool_folio_codec::crc32(&covered).to_be_bytes());
    out
}

/// A zlib stream of stored blocks.
pub(crate) fn stored(raw: &[u8]) -> Vec<u8> {
    let mut z = vec![0x78, 0x01];
    let mut chunks = raw.chunks(65535).peekable();
    if chunks.peek().is_none() {
        z.extend_from_slice(&[1, 0, 0, 0xFF, 0xFF]);
    }
    while let Some(c) = chunks.next() {
        z.push(u8::from(chunks.peek().is_none()));
        z.extend_from_slice(&(c.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(c.len() as u16)).to_le_bytes());
        z.extend_from_slice(c);
    }
    z.extend_from_slice(&tool_folio_codec::adler32(raw).to_be_bytes());
    z
}

/// A PNG from filtered scanline data `raw` (each row starts with a filter byte); `before` are
/// chunks (type, body) between IHDR and IDAT.
pub(crate) fn png(
    w: u32,
    h: u32,
    color: u8,
    depth: u8,
    raw: &[u8],
    before: &[(&[u8; 4], Vec<u8>)],
) -> Vec<u8> {
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut ihdr = w.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[depth, color, 0, 0, 0]);
    out.extend(chunk(b"IHDR", &ihdr));
    for (k, b) in before {
        out.extend(chunk(k, b));
    }
    out.extend(chunk(b"IDAT", &stored(raw)));
    out.extend(chunk(b"IEND", &[]));
    out
}

/// The IDAT body of a PNG built by [`png`].
pub(crate) fn idat_of(png: &[u8]) -> Vec<u8> {
    let at = png.windows(4).position(|w| w == b"IDAT").unwrap();
    let len = u32::from_be_bytes([png[at - 4], png[at - 3], png[at - 2], png[at - 1]]) as usize;
    png[at + 4..at + 4 + len].to_vec()
}
