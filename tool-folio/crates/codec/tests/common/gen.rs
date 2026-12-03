// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Deterministic synthetic inputs for the compressor tests (no files, no business content).

#![allow(
    dead_code,
    unreachable_pub,
    missing_docs,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::type_complexity,
    clippy::manual_repeat_n,
    clippy::too_many_lines,
    clippy::manual_is_multiple_of,
    clippy::panic,
    clippy::doc_markdown,
    clippy::similar_names,
    clippy::many_single_char_names
)]

/// xorshift64* generator.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(n.max(1)).unwrap()).unwrap()
    }

    pub fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| (self.next() >> 24) as u8).collect()
    }
}

const WORDS: [&str; 40] = [
    "the",
    "quick",
    "ledger",
    "page",
    "table",
    "entry",
    "of",
    "and",
    "section",
    "total",
    "value",
    "report",
    "note",
    "figure",
    "annual",
    "review",
    "schedule",
    "balance",
    "item",
    "date",
    "record",
    "line",
    "column",
    "row",
    "summary",
    "detail",
    "account",
    "period",
    "amount",
    "reference",
    "code",
    "index",
    "form",
    "field",
    "chapter",
    "margin",
    "heading",
    "footer",
    "header",
    "paragraph",
];

/// English-like text of about `n` bytes from a fixed word list.
pub fn text(seed: u64, n: usize) -> Vec<u8> {
    let mut r = Rng(seed | 1);
    let mut out = Vec::with_capacity(n + 16);
    while out.len() < n {
        let w = WORDS[r.below(WORDS.len())];
        out.extend_from_slice(w.as_bytes());
        out.push(match r.below(12) {
            0 => b'.',
            1 => b',',
            _ => b' ',
        });
        if r.below(14) == 0 {
            out.push(b'\n');
        }
    }
    out.truncate(n);
    out
}

/// Repeating `unit` up to `n` bytes.
pub fn repeat(unit: &[u8], n: usize) -> Vec<u8> {
    unit.iter().copied().cycle().take(n).collect()
}

/// Structured binary: runs, ramps and noise, like decoded image planes.
pub fn mixed(seed: u64, n: usize) -> Vec<u8> {
    let mut r = Rng(seed | 1);
    let mut out = Vec::with_capacity(n + 300);
    while out.len() < n {
        match r.below(5) {
            0 => {
                let (b, n) = (r.next() as u8, 1 + r.below(300));
                out.extend(std::iter::repeat(b).take(n));
            }
            1 => {
                let n = 1 + r.below(200);
                out.extend((0..n).map(|i| (i * 3) as u8));
            }
            2 => {
                let n = 1 + r.below(100);
                out.extend(r.bytes(n));
            }
            3 => {
                if out.len() > 10 {
                    let from = r.below(out.len());
                    let want = 1 + r.below(250);
                    let len = want.min(out.len() - from);
                    let chunk: Vec<u8> = out[from..from + len].to_vec();
                    out.extend(chunk);
                }
            }
            _ => {
                let (sd, n) = (r.next(), 1 + r.below(120));
                out.extend_from_slice(&text(sd, n));
            }
        }
    }
    out.truncate(n);
    out
}

/// A match at exactly `dist` bytes back: random prefix of `dist` bytes, then a copy of its start.
pub fn far_match(dist: usize, copy: usize, seed: u64) -> Vec<u8> {
    let mut r = Rng(seed | 1);
    let mut v = r.bytes(dist);
    let head: Vec<u8> = v[..copy.min(dist)].to_vec();
    v.extend_from_slice(&head);
    v
}

/// Size of the "big" inputs: 4 MiB in release builds, 1 MiB in debug builds (about 20 times slower).
pub const BIG: usize = if cfg!(debug_assertions) {
    1 << 20
} else {
    4 << 20
};

/// The fixed corpus every compressor test and oracle script shares: (name, bytes).
pub fn corpus() -> Vec<(String, Vec<u8>)> {
    let mut c: Vec<(String, Vec<u8>)> = Vec::new();
    let mut add = |name: &str, v: Vec<u8>| c.push((name.to_string(), v));
    add("empty", Vec::new());
    add("one-byte", vec![b'x']);
    add("two-bytes", b"ab".to_vec());
    add("three-same", vec![7; 3]);
    add("zeros-1mb", vec![0; 1 << 20]);
    add("ff-300", vec![0xFF; 300]);
    for period in [1_usize, 2, 3, 7, 257, 258, 259, 300] {
        let unit = Rng(period as u64 + 5).bytes(period);
        add(&format!("repeat-{period}"), repeat(&unit, 100_000));
    }
    add("random-100k", Rng(11).bytes(100_000));
    add("text-300k", text(3, 300_000));
    add("text-small", text(4, 1_000));
    add("hello", b"hello hello hello hello".to_vec());
    add("all-bytes", (0..=255_u8).collect());
    add(
        "all-bytes-x20",
        (0..=255_u8).cycle().take(256 * 20).collect(),
    );
    for n in [65_535_usize, 65_536, 65_537, 131_070, 131_071, 131_072] {
        add(&format!("random-{n}"), Rng(n as u64).bytes(n));
        add(&format!("zeros-{n}"), vec![0; n]);
        add(&format!("text-{n}"), text(n as u64, n));
    }
    for d in [32_767_usize, 32_768, 32_769, 65_536] {
        add(&format!("far-match-{d}"), far_match(d, 258, d as u64));
    }
    add("far-match-long", far_match(32_768, 20_000, 99));
    let unit = Rng(77).bytes(258);
    let mut triple = unit.clone();
    triple.extend_from_slice(&unit);
    triple.extend_from_slice(&unit);
    add("max-length-matches", triple);
    add("mixed-300k", mixed(5, 300_000));
    add("mixed-big", mixed(6, BIG));
    c
}
