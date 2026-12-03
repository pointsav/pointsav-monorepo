// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! DEFLATE and zlib compressor tests (task F1.5): round trips through the crate's own inflate,
//! an independent block walker, pinned output digests, property tests, limits and timing.

// Test code only: the deny set protects shipped code paths, not assertions.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::print_stderr,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::type_complexity,
    clippy::manual_repeat_n,
    clippy::too_many_lines,
    clippy::manual_is_multiple_of,
    clippy::panic,
    clippy::doc_markdown,
    clippy::similar_names,
    clippy::many_single_char_names,
    clippy::format_push_string
)]

#[path = "common/gen.rs"]
mod gen;
#[path = "common/walk.rs"]
mod walk;

use gen::{corpus, Rng, BIG};
use std::time::Instant;
use tool_folio_codec::{
    adler32, deflate, inflate, sha256_hex, zlib_compress, zlib_decompress, Level, BLOCK_TOKENS,
};
use tool_folio_core::{FolioError, Limits};

const LEVELS: [Level; 3] = [Level::Store, Level::Fast, Level::Default];
const PACKING: [Level; 2] = [Level::Fast, Level::Default];

fn lim() -> Limits {
    Limits::default()
}

/// Compress, inflate with the crate decoder, walk the blocks, return the raw stream.
fn check(data: &[u8], level: Level) -> Vec<u8> {
    let raw = deflate(data, level, &lim()).unwrap();
    assert_eq!(inflate(&raw, data.len()).unwrap(), data, "{level:?} raw");
    let (_, total) = walk::walk(&raw).unwrap_or_else(|e| panic!("{level:?}: {e}"));
    assert_eq!(total, data.len(), "walker length, {level:?}");
    raw
}

/// The stored-only zlib writer the PDF crate used before F1.5, kept here as the reference.
fn legacy_zlib_store(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let mut chunks = data.chunks(65535).peekable();
    if chunks.peek().is_none() {
        out.extend_from_slice(&[1, 0, 0, 0xFF, 0xFF]);
    }
    while let Some(c) = chunks.next() {
        let last = u8::from(chunks.peek().is_none());
        let len = u16::try_from(c.len()).unwrap();
        out.push(last);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(c);
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

// REQ: FOLIO-REQ-075
#[test]
fn the_fixed_corpus_round_trips_at_every_level() {
    for (name, data) in corpus() {
        for level in LEVELS {
            let raw = check(&data, level);
            if data.len() > 140_000 {
                continue; // the wrapper is covered by the smaller inputs; saves debug-build time
            }
            let z = zlib_compress(&data, level, &lim()).unwrap();
            assert_eq!(
                zlib_decompress(&z, data.len()).unwrap(),
                data,
                "{name} {level:?}"
            );
            assert_eq!(z[2..z.len() - 4], raw[..], "{name} {level:?}");
            assert_eq!(z[z.len() - 4..], adler32(&data).to_be_bytes());
        }
    }
}

// REQ: FOLIO-REQ-075
#[test]
fn store_level_is_byte_identical_to_the_old_stored_writer() {
    for n in [
        0_usize, 1, 2, 65_534, 65_535, 65_536, 65_537, 131_070, 131_071, 200_000,
    ] {
        let data = Rng(n as u64 + 1).bytes(n);
        assert_eq!(
            zlib_compress(&data, Level::Store, &lim()).unwrap(),
            legacy_zlib_store(&data),
            "{n}"
        );
    }
}

// REQ: FOLIO-REQ-075
#[test]
fn stored_block_boundaries_split_at_65535() {
    for n in [65_535_usize, 65_536, 65_537] {
        let data = Rng(9).bytes(n);
        let raw = check(&data, Level::Store);
        let (blocks, _) = walk::walk(&raw).unwrap();
        assert!(blocks.iter().all(|b| b.kind == 0));
        assert_eq!(blocks.len(), if n == 65_535 { 1 } else { 2 });
        assert_eq!(blocks[0].out_bytes, 65_535);
        // Incompressible data under the packing levels falls back to stored blocks too.
        for level in PACKING {
            let raw = check(&data, level);
            let (blocks, _) = walk::walk(&raw).unwrap();
            assert!(blocks.iter().any(|b| b.kind == 0), "{n} {level:?}");
            assert!(raw.len() <= n + 6 * blocks.len() + 6, "{n} {level:?}");
        }
    }
}

// REQ: FOLIO-REQ-075
#[test]
fn every_block_kind_is_written_and_matches_reach_the_format_limits() {
    let mut kinds = [0_usize; 3];
    let (mut max_match, mut max_dist) = (0, 0);
    for (_, data) in corpus() {
        for level in PACKING {
            let raw = check(&data, level);
            for b in walk::walk(&raw).unwrap().0 {
                kinds[usize::from(b.kind)] += 1;
                max_match = max_match.max(b.max_match);
                max_dist = max_dist.max(b.max_dist);
            }
        }
    }
    assert!(kinds.iter().all(|&k| k > 0), "{kinds:?}");
    assert_eq!(max_match, 258);
    assert_eq!(max_dist, 32_768, "a match at exactly the window size");
}

// REQ: FOLIO-REQ-075
#[test]
fn far_matches_use_the_whole_window_and_nothing_beyond() {
    for (d, expect_ref) in [(32_767_usize, true), (32_768, true), (32_769, false)] {
        let data = gen::far_match(d, 258, 5);
        let raw = check(&data, Level::Default);
        let m = walk::walk(&raw)
            .unwrap()
            .0
            .iter()
            .map(|b| b.max_dist)
            .max()
            .unwrap();
        assert_eq!(m == d, expect_ref, "distance {d}: max {m}");
        assert!(m <= 32_768);
    }
}

// REQ: FOLIO-REQ-075
#[test]
fn a_run_of_zeros_collapses_to_a_few_bytes() {
    let data = vec![0_u8; 1 << 20];
    let raw = check(&data, Level::Default);
    assert!(raw.len() < 1500, "{}", raw.len());
    let raw = check(&data, Level::Fast);
    assert!(raw.len() < 1500, "{}", raw.len());
}

// REQ: FOLIO-REQ-075
#[test]
fn the_empty_input_is_one_tiny_final_block() {
    for level in PACKING {
        let raw = deflate(b"", level, &lim()).unwrap();
        assert_eq!(raw, [0x03, 0x00], "fixed block with only the end code");
    }
    assert_eq!(
        deflate(b"", Level::Store, &lim()).unwrap(),
        [1, 0, 0, 0xFF, 0xFF]
    );
    let z = zlib_compress(b"", Level::Default, &lim()).unwrap();
    assert_eq!(
        z,
        [0x78, 0x9C, 0x03, 0x00, 0, 0, 0, 1],
        "same bytes as zlib level 6"
    );
}

// REQ: FOLIO-REQ-075
#[test]
fn zlib_headers_are_valid_for_every_level() {
    for (level, head) in [
        (Level::Store, [0x78, 0x01]),
        (Level::Fast, [0x78, 0x5E]),
        (Level::Default, [0x78, 0x9C]),
    ] {
        let z = zlib_compress(b"abc", level, &lim()).unwrap();
        assert_eq!(z[..2], head);
        assert_eq!((u16::from(z[0]) * 256 + u16::from(z[1])) % 31, 0);
        assert_eq!(z[z.len() - 4..], adler32(b"abc").to_be_bytes());
    }
}

/// A random input with varied structure.
fn structured(r: &mut Rng) -> Vec<u8> {
    let len = match r.below(100) {
        0..=4 => r.below(8),
        5..=69 => r.below(1500),
        70..=98 => r.below(6000),
        _ => 33_000 + r.below(40_000),
    };
    let mut out: Vec<u8> = Vec::with_capacity(len + 300);
    while out.len() < len {
        let part = 1 + r.below(900);
        match r.below(8) {
            0 => {
                let n = part.min(300);
                out.extend(r.bytes(n));
            }
            1 => out.extend(std::iter::repeat(r.next() as u8).take(part)),
            2 => {
                let k = 1 + r.below(4);
                out.extend((0..part).map(|_| b'a' + (r.next() % k as u64) as u8));
            }
            3 => {
                let seed = r.next();
                out.extend_from_slice(&gen::text(seed, part));
            }
            4 => {
                let ulen = 1 + r.below(40);
                let unit = r.bytes(ulen);
                out.extend(gen::repeat(&unit, part));
            }
            5 | 6 if out.len() > 4 => {
                let from = r.below(out.len());
                let n = part.min(out.len() - from);
                let mut chunk = out[from..from + n].to_vec();
                if r.below(3) == 0 && !chunk.is_empty() {
                    let at = r.below(chunk.len());
                    chunk[at] ^= 1 << r.below(8);
                }
                out.extend(chunk);
            }
            _ => {
                let seed = r.next();
                out.extend(gen::mixed(seed, part));
            }
        }
    }
    out.truncate(len);
    out
}

// REQ: FOLIO-REQ-075
// REQ: FOLIO-REQ-077
#[test]
fn two_thousand_random_structured_inputs_round_trip_with_complete_codes() {
    let mut r = Rng(0xF011_0000_5EED);
    for i in 0..2000 {
        let data = structured(&mut r);
        for level in LEVELS {
            let raw = deflate(&data, level, &lim()).unwrap();
            assert_eq!(
                inflate(&raw, data.len()).unwrap(),
                data,
                "case {i} {level:?}"
            );
            let (blocks, total) = walk::walk(&raw).unwrap_or_else(|e| panic!("{i} {level:?}: {e}"));
            assert_eq!(total, data.len());
            assert!(blocks.last().unwrap().last);
            assert!(blocks.iter().rev().skip(1).all(|b| !b.last));
        }
    }
}

// REQ: FOLIO-REQ-077
#[test]
fn skewed_histograms_that_need_the_length_limit_stay_valid() {
    // Fibonacci symbol counts would need codes up to 25 bits without a limit.
    let mut counts = vec![1_usize, 1];
    while counts.len() < 24 {
        counts.push(counts[counts.len() - 1] + counts[counts.len() - 2]);
    }
    let mut data: Vec<u8> = Vec::new();
    for (sym, &c) in counts.iter().enumerate() {
        data.extend(std::iter::repeat(sym as u8 * 3 + 1).take(c));
    }
    // Shuffle so runs do not turn the block into one long match.
    let mut r = Rng(31);
    for i in (1..data.len()).rev() {
        let j = r.below(i + 1);
        data.swap(i, j);
    }
    for level in PACKING {
        let raw = check(&data, level);
        let blocks = walk::walk(&raw).unwrap().0;
        for b in &blocks {
            assert!(b.lit_lens.iter().all(|&l| l <= 15));
        }
        assert!(blocks.iter().any(|b| b.kind == 2), "{level:?}");
    }
}

/// First distance of each distance code (RFC 1951 3.2.5), for building matches at chosen distances.
const DIST_LO: [usize; 31] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577, 32769,
];

/// Input whose second Default block has a distance histogram close to Fibonacci (counts 1, 1, 2,
/// 3, 5 ... 2584 over distance codes 8 to 26), which an unrestricted Huffman code would give a
/// 16-bit code. Found by search (`first` 8, 19 codes, copy length 30, seed 30): a base of 16384
/// random bytes fills block one; each later segment copies `len` bytes from a chosen distance
/// and adds one random literal.
fn skewed_distances(first: usize, codes: usize, len: usize, seed: u64) -> Vec<u8> {
    let mut counts = vec![1_usize, 1];
    while counts.len() < codes {
        counts.push(counts[counts.len() - 1] + counts[counts.len() - 2]);
    }
    counts.reverse();
    let mut r = Rng(seed);
    let mut out: Vec<u8> = (0..16_384).map(|_| (r.next() % 250) as u8).collect();
    let mut segments: Vec<usize> = Vec::new();
    for (i, c) in counts.iter().enumerate() {
        segments.extend(std::iter::repeat(first + i).take(*c));
    }
    for i in (1..segments.len()).rev() {
        let j = r.below(i + 1);
        segments.swap(i, j);
    }
    for code in segments {
        let (lo, hi) = (DIST_LO[code], DIST_LO[code + 1] - 1);
        let dist = lo + r.below(hi - lo + 1);
        let from = out.len() - dist;
        let chunk: Vec<u8> = (0..len).map(|i| out[from + i % dist]).collect();
        out.extend_from_slice(&chunk);
        out.push((r.next() % 250) as u8);
    }
    out
}

/// Longest code of an unrestricted Huffman code for `freq`.
fn unrestricted_depth(freq: &[u32]) -> usize {
    let mut nodes: Vec<(u64, usize)> = freq
        .iter()
        .filter(|&&f| f > 0)
        .map(|&f| (u64::from(f), 0))
        .collect();
    while nodes.len() > 1 {
        nodes.sort_unstable();
        let (a, b) = (nodes.remove(0), nodes.remove(0));
        nodes.push((a.0 + b.0, a.1.max(b.1) + 1));
    }
    nodes.first().map_or(0, |n| n.1)
}

// REQ: FOLIO-REQ-077
#[test]
fn a_default_block_that_needs_a_16_bit_code_is_cut_to_15_and_stays_valid() {
    let data = skewed_distances(8, 19, 30, 30);
    let raw = check(&data, Level::Default);
    let blocks = walk::walk(&raw).unwrap().0;
    let hit: Vec<_> = blocks
        .iter()
        .filter(|b| unrestricted_depth(&b.dist_freq) >= 16)
        .collect();
    assert_eq!(hit.len(), 1, "exactly one block binds the limit");
    let b = hit[0];
    assert_eq!(b.kind, 2);
    assert_eq!(
        b.dist_lens.iter().copied().max(),
        Some(15),
        "limited to 15, and 15 is used"
    );
    // Fast uses the same limit.
    let fast = check(&data, Level::Fast);
    assert!(walk::walk(&fast)
        .unwrap()
        .0
        .iter()
        .all(|b| b.dist_lens.iter().all(|&l| l <= 15)));
}

// REQ: FOLIO-REQ-077
#[test]
fn blocks_are_cut_at_the_symbol_count_and_the_last_one_is_final() {
    // Incompressible bytes give one literal per token: 3 full blocks plus a remainder.
    let data = Rng(77).bytes(3 * BLOCK_TOKENS + 100);
    let raw = check(&data, Level::Fast);
    let (blocks, _) = walk::walk(&raw).unwrap();
    assert!(blocks.len() >= 4);
    assert_eq!(blocks.iter().filter(|b| b.last).count(), 1);
    // Exactly full blocks: no empty trailing final block.
    let exact = Rng(2).bytes(2 * BLOCK_TOKENS);
    let raw = check(&exact, Level::Fast);
    let blocks = walk::walk(&raw).unwrap().0;
    assert!(blocks.last().unwrap().out_bytes > 0, "no empty last block");
}

// REQ: FOLIO-REQ-076
#[test]
fn output_is_identical_on_repeat_and_independent_of_buffer_history() {
    let data = gen::mixed(8, 200_000);
    for level in LEVELS {
        let a = deflate(&data, level, &lim()).unwrap();
        let b = deflate(&data, level, &lim()).unwrap();
        assert_eq!(a, b);
        // Another call in between (different data, different size) must not leak state.
        let _ = deflate(&gen::text(2, 70_000), level, &lim()).unwrap();
        assert_eq!(a, deflate(&data, level, &lim()).unwrap());
        // The limits other than the two caps do not change the bytes.
        let other = Limits::default().with_max_depth(3).with_max_cells(5);
        assert_eq!(a, deflate(&data, level, &other).unwrap());
    }
}

/// Pinned SHA-256 and length of the raw DEFLATE output (`name`, Fast digest, Default digest, Fast
/// length, Default length). Any change to
/// the encoder that changes a byte of output must update these knowingly. They are checked in
/// debug and release builds, so they also prove the two builds agree.
const GOLDEN: [(&str, &str, &str, usize, usize); 14] = [
    (
        "empty",
        "9b4fb24edd6d1d8830e272398263cdbf026b97392cc35387b991dc0248a628f9",
        "9b4fb24edd6d1d8830e272398263cdbf026b97392cc35387b991dc0248a628f9",
        2,
        2,
    ),
    (
        "hello",
        "4db5c8af31ae2286cbdbbdea9b1ce2956defcc72ab7d0ca5590d15fb6625d29c",
        "4db5c8af31ae2286cbdbbdea9b1ce2956defcc72ab7d0ca5590d15fb6625d29c",
        9,
        9,
    ),
    (
        "repeat-3",
        "7765fee26eb01da7ed6b47687c8b8c325523df86ede760984bd26e5afb9dd81c",
        "7765fee26eb01da7ed6b47687c8b8c325523df86ede760984bd26e5afb9dd81c",
        118,
        118,
    ),
    (
        "repeat-258",
        "0f375e06692cf1a7c27bfc029c4e3c880c2c69f3dfbe0552e4c4b8a901165913",
        "0f375e06692cf1a7c27bfc029c4e3c880c2c69f3dfbe0552e4c4b8a901165913",
        783,
        783,
    ),
    (
        "repeat-300",
        "4f9a23a0b9e777277f97933ae63e80e8cebcf40d766876fb7539018fc46cec51",
        "4f9a23a0b9e777277f97933ae63e80e8cebcf40d766876fb7539018fc46cec51",
        828,
        828,
    ),
    (
        "random-65536",
        "26f134531875b82e85b988e486f7c6db960633048c9886e2b13bd08d4d684d4a",
        "26f134531875b82e85b988e486f7c6db960633048c9886e2b13bd08d4d684d4a",
        65556,
        65556,
    ),
    (
        "text-300k",
        "3b3a006671aa773c4c25b2417f8faacd4deecd0f25527d3cdb996d02aecb1e12",
        "e8f2aae97bcd322e429a953adfc478fa2392a31991c9fc5b7c566e338d093853",
        75571,
        64700,
    ),
    (
        "text-small",
        "7c16710893ee4f9f2cba6271237c3b7ac4c822159407610fc0289494aa96cb3f",
        "b14410291f465946ed2141a1cfd1c449e2953631002029217ba60e1c55178f23",
        402,
        398,
    ),
    (
        "zeros-1mb",
        "aa75002f559814b774c053c8acc2681946774ee802d071460298d3960ed745f7",
        "aa75002f559814b774c053c8acc2681946774ee802d071460298d3960ed745f7",
        1033,
        1033,
    ),
    (
        "far-match-32768",
        "df991ca582fb68b4eac17883dbc11699f900d3298b439c01aaf62e3de7643c21",
        "df991ca582fb68b4eac17883dbc11699f900d3298b439c01aaf62e3de7643c21",
        32816,
        32816,
    ),
    (
        "max-length-matches",
        "ae4d8f011fdf574650b3d7a51e57d6a811ff99ca691993b78d23100d36c5e88d",
        "ae4d8f011fdf574650b3d7a51e57d6a811ff99ca691993b78d23100d36c5e88d",
        278,
        278,
    ),
    (
        "mixed-300k",
        "7c2680812cdcb3ebf0538bf5c4d3b39457bb3e85cab693812b3d9067662d2ef2",
        "1f565038d3d66e12795cdc6294dfcb91d7df6836f36e2946be14229cc4ee80e4",
        63608,
        61440,
    ),
    (
        "text-131072",
        "0067e704de8efd97084b67689f4ca9e00aaaf50642f4fd2e9f670437876ce19d",
        "38ec825e8556367f3c6a191b440ed7913054c687e8afc6f8a6d5fded61552bc1",
        33278,
        28850,
    ),
    (
        "all-bytes-x20",
        "5cae5386dc202a86dceee89038dba388c7bbe62f19e9785cac32476ca4c15d3f",
        "5cae5386dc202a86dceee89038dba388c7bbe62f19e9785cac32476ca4c15d3f",
        317,
        317,
    ),
];

// REQ: FOLIO-REQ-076
#[test]
fn golden_digests_pin_the_output_bytes() {
    let all = corpus();
    let mut report = String::new();
    for (name, fast, default, fast_len, default_len) in GOLDEN {
        let data = &all.iter().find(|(n, _)| n == name).unwrap().1;
        let fo = deflate(data, Level::Fast, &lim()).unwrap();
        let dout = deflate(data, Level::Default, &lim()).unwrap();
        let (f, d) = (sha256_hex(&fo), sha256_hex(&dout));
        if f != fast || d != default || fo.len() != fast_len || dout.len() != default_len {
            report += &format!(
                "    (\"{name}\", \"{f}\", \"{d}\", {}, {}),\n",
                fo.len(),
                dout.len()
            );
        }
    }
    assert!(
        report.is_empty(),
        "golden digests differ; actual:\n{report}"
    );
}

// REQ: FOLIO-REQ-078
#[test]
fn input_over_the_entry_limit_is_refused_before_any_work() {
    let big = vec![0_u8; 40 << 20];
    for level in LEVELS {
        let small = Limits::default().with_max_entry_bytes(1 << 20);
        let t = Instant::now();
        assert_eq!(
            deflate(&big, level, &small),
            Err(FolioError::Limit("deflate input"))
        );
        assert_eq!(
            zlib_compress(&big, level, &small),
            Err(FolioError::Limit("deflate input"))
        );
        assert!(
            t.elapsed().as_millis() < 500,
            "rejected without touching the data"
        );
    }
    // At the limit passes; one over fails.
    let data = gen::text(1, 5000);
    let at = Limits::default().with_max_entry_bytes(5000);
    assert!(deflate(&data, Level::Default, &at).is_ok());
    let under = Limits::default().with_max_entry_bytes(4999);
    assert!(matches!(
        deflate(&data, Level::Default, &under),
        Err(FolioError::Limit(_))
    ));
}

// REQ: FOLIO-REQ-078
#[test]
fn output_cap_holds_at_the_exact_size_and_fails_one_below() {
    let inputs = [
        Rng(4).bytes(100_000),
        gen::text(2, 50_000),
        vec![9; 3],
        Vec::new(),
        Rng(5).bytes(70_000),
    ];
    for data in &inputs {
        for level in LEVELS {
            let n = deflate(data, level, &lim()).unwrap().len();
            let at = Limits::default().with_max_file_bytes(n);
            assert!(deflate(data, level, &at).is_ok(), "{level:?} {n}");
            let below = Limits::default().with_max_file_bytes(n - 1);
            assert_eq!(
                deflate(data, level, &below),
                Err(FolioError::Limit("deflate output")),
                "{level:?} {n}"
            );
            let z = zlib_compress(data, level, &lim()).unwrap().len();
            let at = Limits::default().with_max_file_bytes(z);
            assert!(zlib_compress(data, level, &at).is_ok());
            let below = Limits::default().with_max_file_bytes(z - 1);
            assert!(matches!(
                zlib_compress(data, level, &below),
                Err(FolioError::Limit(_))
            ));
        }
    }
}

// REQ: FOLIO-REQ-078
#[test]
fn incompressible_output_stays_close_to_the_input_size() {
    let data = Rng(21).bytes(BIG);
    for level in PACKING {
        let raw = deflate(&data, level, &lim()).unwrap();
        let blocks = data.len() / BLOCK_TOKENS + 1;
        assert!(
            raw.len() <= data.len() + 6 * blocks + 6,
            "{level:?} {}",
            raw.len()
        );
    }
}

/// Inputs built to make a hash-chain matcher do the most work.
fn adversarial() -> Vec<(&'static str, Vec<u8>)> {
    let n = BIG / 4;
    // Many candidates, each matching a long way but never reaching the nice length.
    let mut near: Vec<u8> = Vec::new();
    let mut r = Rng(3);
    let unit = r.bytes(100);
    while near.len() < n {
        near.extend_from_slice(&unit);
        near.push(r.next() as u8);
    }
    // One huge bucket: only three distinct three-byte windows alternate.
    let two: Vec<u8> = (0..n).map(|i| if i % 3 == 0 { 1 } else { 2 }).collect();
    // Zeros with a periodic break so matches are long and maximal.
    let broken: Vec<u8> = (0..n).map(|i| u8::from(i % 257 == 0)).collect();
    // Same three bytes, then a different tail, over and over.
    let mut tail: Vec<u8> = Vec::new();
    let mut k = 0_u32;
    while tail.len() < n {
        tail.extend_from_slice(b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
        tail.extend_from_slice(&k.to_le_bytes());
        k += 1;
    }
    // Tiny alphabets: the longest hash chains with matches just short of the lazy limit.
    let mut r2 = Rng(8);
    let bin: Vec<u8> = (0..n).map(|_| b'a' + (r2.next() % 2) as u8).collect();
    let tri: Vec<u8> = (0..n).map(|_| b'a' + (r2.next() % 3) as u8).collect();
    vec![
        ("near-matches", near),
        ("period-3", two),
        ("broken-zeros", broken),
        ("run-tails", tail),
        ("binary-alphabet", bin),
        ("ternary-alphabet", tri),
    ]
}

// REQ: FOLIO-REQ-078
#[test]
fn adversarial_inputs_finish_quickly_and_round_trip() {
    for (name, data) in adversarial() {
        for level in PACKING {
            let t = Instant::now();
            let raw = deflate(&data, level, &lim()).unwrap();
            let ms = t.elapsed().as_millis();
            eprintln!(
                "adversarial {name} {level:?}: {} -> {} bytes, {ms} ms",
                data.len(),
                raw.len()
            );
            assert_eq!(inflate(&raw, data.len()).unwrap(), data, "{name}");
            let limit = if cfg!(debug_assertions) {
                60_000
            } else {
                5_000
            };
            assert!(ms < limit, "{name} {level:?} took {ms} ms");
        }
    }
}

// REQ: FOLIO-REQ-078
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "4 MiB in a debug build takes about 20 s: run with --ignored, or in release"
)]
fn four_megabytes_at_default_stay_within_the_time_budget() {
    let data = gen::mixed(6, 4 << 20);
    for level in PACKING {
        let t = Instant::now();
        let raw = deflate(&data, level, &lim()).unwrap();
        let ms = t.elapsed().as_millis();
        eprintln!(
            "4 MB mixed {level:?}: {} -> {} bytes, {ms} ms",
            data.len(),
            raw.len()
        );
        assert_eq!(inflate(&raw, data.len()).unwrap(), data);
        let limit = if cfg!(debug_assertions) {
            120_000
        } else {
            10_000
        };
        assert!(ms < limit, "{level:?} took {ms} ms");
    }
}

// REQ: FOLIO-REQ-078
#[cfg(not(debug_assertions))]
#[test]
fn one_mebibyte_is_compressed_within_a_tight_release_budget() {
    // About ten times the measured time on the build host, so only a real regression (or an
    // algorithmic blow-up) trips it; debug builds are exempt (they are about 20 times slower).
    for (name, data) in [
        ("mixed", gen::mixed(6, 1 << 20)),
        ("text", gen::text(3, 1 << 20)),
    ] {
        for (level, budget_ms) in [(Level::Fast, 1000), (Level::Default, 2000)] {
            let t = Instant::now();
            let raw = deflate(&data, level, &lim()).unwrap();
            let ms = t.elapsed().as_millis();
            eprintln!("1 MiB {name} {level:?}: {} bytes, {ms} ms", raw.len());
            assert!(
                ms < budget_ms,
                "{name} {level:?} took {ms} ms (budget {budget_ms})"
            );
        }
    }
}

/// zlib sizes (Python `zlib.compress`, levels 1 and 6) of the text inputs below, from the
/// manual oracle run recorded in `assurance/REQUIREMENTS.md` (FOLIO-REQ-079).
const ZLIB_SIZES: [(&str, usize, usize); 7] = [
    ("text-300k", 82_986, 64_758),
    ("text-131072", 36_458, 28_873),
    ("text-131070", 36_459, 28_968),
    ("text-65536", 18_373, 14_945),
    ("text-small", 413, 404),
    ("mixed-300k", 67_981, 61_598),
    ("repeat-300", 1_095, 835),
];

// REQ: FOLIO-REQ-079
#[test]
fn ratios_stay_within_two_percent_of_the_recorded_zlib_sizes() {
    // The stated requirement is 1.5x (Fast vs zlib 1) and 1.15x (Default vs zlib 6); the encoder is
    // at or below 1.0x on all of these, so a regression of a few percent is caught here, long
    // before it reaches the requirement.
    let all = corpus();
    for (name, l1, l6) in ZLIB_SIZES {
        let data = &all.iter().find(|(n, _)| n == name).unwrap().1;
        let fast = zlib_compress(data, Level::Fast, &lim()).unwrap().len();
        let def = zlib_compress(data, Level::Default, &lim()).unwrap().len();
        eprintln!("{name}: fast {fast} (zlib1 {l1}), default {def} (zlib6 {l6})");
        assert!(fast * 100 <= l1 * 102, "{name}: fast {fast} vs zlib1 {l1}");
        assert!(def * 100 <= l6 * 102, "{name}: default {def} vs zlib6 {l6}");
        assert!(fast * 10 <= l1 * 15 && def * 100 <= l6 * 115);
    }
}

/// Writes the corpus and its compressed forms for the manual oracle script when
/// `FOLIO_DEFLATE_DUMP` names a directory. Ignored by default.
#[test]
#[ignore = "manual oracle: set FOLIO_DEFLATE_DUMP to an empty directory"]
fn dump_corpus_for_the_python_oracle() {
    let dir = std::path::PathBuf::from(std::env::var("FOLIO_DEFLATE_DUMP").unwrap());
    let mut items = corpus();
    let mut r = Rng(0xF011_0000_5EED);
    for i in 0..300 {
        items.push((format!("prop-{i:03}"), structured(&mut r)));
    }
    for (name, data) in items {
        std::fs::write(dir.join(format!("{name}.orig")), &data).unwrap();
        for (tag, level) in [
            ("store", Level::Store),
            ("fast", Level::Fast),
            ("default", Level::Default),
        ] {
            let z = zlib_compress(&data, level, &lim()).unwrap();
            std::fs::write(dir.join(format!("{name}.{tag}.zz")), z).unwrap();
        }
    }
}
