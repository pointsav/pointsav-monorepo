// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! DEFLATE block writing: for each block the exact bit cost of a stored, a fixed-Huffman and a
//! dynamic-Huffman encoding is computed and the cheapest is written.
//!
//! Tie-break between equal costs: fixed beats dynamic beats stored (a later candidate must be
//! strictly smaller to replace an earlier one).

use crate::bitwriter::BitWriter;
use crate::deflate_huff::{canonical_codes, code_lengths};
use crate::deflate_tables::{
    distance_code, length_code, unpack, Token, CL_ORDER, DIST_EXTRA, LEN_EXTRA,
};

/// Literal/length alphabet size used by the encoder (symbols 286 and 287 are never produced).
const LIT_SYMBOLS: usize = 286;
const DIST_SYMBOLS: usize = 30;
const END_OF_BLOCK: usize = 256;
/// Longest stored block.
pub(crate) const STORED_MAX: usize = 65_535;

/// Symbol frequencies of one block, and the extra bits its matches carry.
struct Freqs {
    lit: [u32; LIT_SYMBOLS],
    dist: [u32; DIST_SYMBOLS],
    extra: u64,
}

fn bump<const N: usize>(table: &mut [u32; N], i: usize) {
    if let Some(c) = table.get_mut(i) {
        *c = c.saturating_add(1);
    }
}

fn count(tokens: &[u32]) -> Freqs {
    let mut f = Freqs {
        lit: [0; LIT_SYMBOLS],
        dist: [0; DIST_SYMBOLS],
        extra: 0,
    };
    for &t in tokens {
        match unpack(t) {
            Token::Literal(b) => bump(&mut f.lit, usize::from(b)),
            Token::Match(len, dist) => {
                let (li, _) = length_code(len);
                let (di, _) = distance_code(dist);
                bump(&mut f.lit, li.saturating_add(257));
                bump(&mut f.dist, di);
                let e = LEN_EXTRA
                    .get(li)
                    .copied()
                    .unwrap_or(0)
                    .saturating_add(DIST_EXTRA.get(di).copied().unwrap_or(0));
                f.extra = f.extra.saturating_add(u64::from(e));
            }
        }
    }
    bump(&mut f.lit, END_OF_BLOCK);
    f
}

/// Sum of `freq[i] * len[i]`.
fn weighted(freq: &[u32], lens: &[u8]) -> u64 {
    freq.iter().zip(lens).fold(0_u64, |acc, (&f, &l)| {
        acc.saturating_add(u64::from(f).saturating_mul(u64::from(l)))
    })
}

/// Code lengths of the fixed literal/length code. It always has 288 symbols (286 and 287 are never
/// written): the canonical codes of the longer lengths depend on all of them.
fn fixed_lit_lengths() -> Vec<u8> {
    (0..288_usize)
        .map(|i| match i {
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        })
        .collect()
}

/// One symbol of the run-length coded code-length sequence.
#[derive(Clone, Copy)]
struct ClSym {
    sym: u8,
    extra: u32,
    extra_bits: u32,
}

/// Run-length code a table of code lengths with symbols 0..=15, 16, 17 and 18.
fn rle(lens: &[u8], out: &mut Vec<ClSym>) {
    let mut i = 0_usize;
    while let Some(&v) = lens.get(i) {
        let run = lens
            .get(i..)
            .unwrap_or(&[])
            .iter()
            .take_while(|&&x| x == v)
            .count();
        let mut left = run;
        if v == 0 {
            while left >= 11 {
                let n = left.min(138);
                out.push(ClSym {
                    sym: 18,
                    extra: u32::try_from(n.saturating_sub(11)).unwrap_or(0),
                    extra_bits: 7,
                });
                left = left.saturating_sub(n);
            }
            if left >= 3 {
                out.push(ClSym {
                    sym: 17,
                    extra: u32::try_from(left.saturating_sub(3)).unwrap_or(0),
                    extra_bits: 3,
                });
                left = 0;
            }
        } else {
            out.push(ClSym {
                sym: v,
                extra: 0,
                extra_bits: 0,
            });
            left = left.saturating_sub(1);
            while left >= 3 {
                let n = left.min(6);
                out.push(ClSym {
                    sym: 16,
                    extra: u32::try_from(n.saturating_sub(3)).unwrap_or(0),
                    extra_bits: 2,
                });
                left = left.saturating_sub(n);
            }
        }
        for _ in 0..left {
            out.push(ClSym {
                sym: v,
                extra: 0,
                extra_bits: 0,
            });
        }
        i = i.saturating_add(run);
    }
}

/// A dynamic block's tables, ready to cost and to write.
struct Dynamic {
    lit_len: Vec<u8>,
    dist_len: Vec<u8>,
    cl_seq: Vec<ClSym>,
    cl_len: Vec<u8>,
    hlit: usize,
    hdist: usize,
    hclen: usize,
}

/// Count of table entries up to and including the last nonzero length, at least `min`.
fn used_prefix(lens: &[u8], min: usize) -> usize {
    lens.iter()
        .rposition(|&l| l != 0)
        .map_or(0, |p| p.saturating_add(1))
        .max(min)
}

fn plan_dynamic(f: &Freqs) -> Dynamic {
    let lit_len = code_lengths(&f.lit, 15);
    let dist_len = code_lengths(&f.dist, 15);
    let hlit = used_prefix(&lit_len, 257);
    let hdist = used_prefix(&dist_len, 1);
    let mut cl_seq = Vec::new();
    rle(lit_len.get(..hlit).unwrap_or(&[]), &mut cl_seq);
    rle(dist_len.get(..hdist).unwrap_or(&[]), &mut cl_seq);
    let mut cl_freq = [0_u32; 19];
    for s in &cl_seq {
        bump(&mut cl_freq, usize::from(s.sym));
    }
    let cl_len = code_lengths(&cl_freq, 7);
    let hclen = CL_ORDER
        .iter()
        .rposition(|&s| cl_len.get(s).copied().unwrap_or(0) != 0)
        .map_or(0, |p| p.saturating_add(1))
        .max(4);
    Dynamic {
        lit_len,
        dist_len,
        cl_seq,
        cl_len,
        hlit,
        hdist,
        hclen,
    }
}

/// Bits of a dynamic block (header and data).
fn dynamic_bits(f: &Freqs, d: &Dynamic) -> u64 {
    let mut bits = u64::try_from(d.hclen)
        .unwrap_or(0)
        .saturating_mul(3)
        .saturating_add(17);
    for s in &d.cl_seq {
        let l = d.cl_len.get(usize::from(s.sym)).copied().unwrap_or(0);
        bits = bits
            .saturating_add(u64::from(l))
            .saturating_add(u64::from(s.extra_bits));
    }
    bits.saturating_add(weighted(&f.lit, &d.lit_len))
        .saturating_add(weighted(&f.dist, &d.dist_len))
        .saturating_add(f.extra)
}

/// Bits of a fixed-Huffman block.
fn fixed_bits(f: &Freqs) -> u64 {
    3_u64
        .saturating_add(weighted(&f.lit, &fixed_lit_lengths()))
        .saturating_add(weighted(&f.dist, &[5_u8; DIST_SYMBOLS]))
        .saturating_add(f.extra)
}

/// Bits to store `len` raw bytes starting at bit position `at` (the header of each piece, the
/// padding to a byte boundary, LEN, NLEN and the data).
fn stored_bits(len: usize, at: u64) -> u64 {
    let pieces = u64::try_from(len.div_ceil(STORED_MAX).max(1)).unwrap_or(u64::MAX);
    let first_pad = 8_u64.saturating_sub(at.saturating_add(3) % 8) % 8;
    let later = pieces.saturating_sub(1).saturating_mul(8);
    let data = u64::try_from(len).unwrap_or(u64::MAX).saturating_mul(8);
    3_u64
        .saturating_add(first_pad)
        .saturating_add(later)
        .saturating_add(pieces.saturating_mul(32))
        .saturating_add(data)
}

/// Write `raw` as stored blocks; `last` marks the final one.
pub(crate) fn write_stored(bw: &mut BitWriter, raw: &[u8], last: bool) {
    let mut pieces = raw.chunks(STORED_MAX).peekable();
    if pieces.peek().is_none() {
        stored_piece(bw, &[], last);
        return;
    }
    while let Some(piece) = pieces.next() {
        stored_piece(bw, piece, last && pieces.peek().is_none());
    }
}

fn stored_piece(bw: &mut BitWriter, piece: &[u8], last: bool) {
    bw.put(u32::from(last), 1);
    bw.put(0, 2);
    bw.align();
    let len = u16::try_from(piece.len()).unwrap_or(u16::MAX);
    bw.put(u32::from(len), 16);
    bw.put(u32::from(!len), 16);
    bw.bytes(piece);
}

/// Write the tokens with the given codes, then the end-of-block symbol.
fn write_tokens(bw: &mut BitWriter, tokens: &[u32], lit: (&[u8], &[u16]), dist: (&[u8], &[u16])) {
    let emit = |bw: &mut BitWriter, table: (&[u8], &[u16]), sym: usize| {
        let l = table.0.get(sym).copied().unwrap_or(0);
        bw.put(
            u32::from(table.1.get(sym).copied().unwrap_or(0)),
            u32::from(l),
        );
    };
    for &t in tokens {
        match unpack(t) {
            Token::Literal(b) => emit(bw, lit, usize::from(b)),
            Token::Match(len, d) => {
                let (li, lx) = length_code(len);
                emit(bw, lit, li.saturating_add(257));
                bw.put(lx, u32::from(LEN_EXTRA.get(li).copied().unwrap_or(0)));
                let (di, dx) = distance_code(d);
                emit(bw, dist, di);
                bw.put(dx, u32::from(DIST_EXTRA.get(di).copied().unwrap_or(0)));
            }
        }
    }
    emit(bw, lit, END_OF_BLOCK);
}

fn write_fixed(bw: &mut BitWriter, tokens: &[u32], last: bool) {
    bw.put(u32::from(last), 1);
    bw.put(1, 2);
    let lit_len = fixed_lit_lengths();
    let lit_codes = canonical_codes(&lit_len);
    let dist_len = [5_u8; 32];
    let dist_codes = canonical_codes(&dist_len);
    write_tokens(bw, tokens, (&lit_len, &lit_codes), (&dist_len, &dist_codes));
}

fn write_dynamic(bw: &mut BitWriter, tokens: &[u32], d: &Dynamic, last: bool) {
    bw.put(u32::from(last), 1);
    bw.put(2, 2);
    bw.put(u32::try_from(d.hlit.saturating_sub(257)).unwrap_or(0), 5);
    bw.put(u32::try_from(d.hdist.saturating_sub(1)).unwrap_or(0), 5);
    bw.put(u32::try_from(d.hclen.saturating_sub(4)).unwrap_or(0), 4);
    for &slot in CL_ORDER.iter().take(d.hclen) {
        bw.put(u32::from(d.cl_len.get(slot).copied().unwrap_or(0)), 3);
    }
    let cl_codes = canonical_codes(&d.cl_len);
    for s in &d.cl_seq {
        let sym = usize::from(s.sym);
        let l = d.cl_len.get(sym).copied().unwrap_or(0);
        bw.put(
            u32::from(cl_codes.get(sym).copied().unwrap_or(0)),
            u32::from(l),
        );
        bw.put(s.extra, s.extra_bits);
    }
    let lit_codes = canonical_codes(&d.lit_len);
    let dist_codes = canonical_codes(&d.dist_len);
    write_tokens(
        bw,
        tokens,
        (&d.lit_len, &lit_codes),
        (&d.dist_len, &dist_codes),
    );
}

/// Write one block covering `tokens`, which stand for exactly the bytes `raw`, in whichever of the
/// three forms is smallest at the writer's current bit position.
pub(crate) fn write_block(bw: &mut BitWriter, tokens: &[u32], raw: &[u8], last: bool) {
    let f = count(tokens);
    let fixed = fixed_bits(&f);
    let plan = plan_dynamic(&f);
    let dynamic = dynamic_bits(&f, &plan);
    let stored = stored_bits(raw.len(), bw.bit_len());
    if stored < fixed && stored < dynamic {
        write_stored(bw, raw, last);
    } else if dynamic < fixed {
        write_dynamic(bw, tokens, &plan, last);
    } else {
        write_fixed(bw, tokens, last);
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
mod tests {
    use super::fixed_lit_lengths;
    use crate::deflate_huff::canonical_codes;

    // REQ: FOLIO-REQ-075
    #[test]
    fn the_fixed_code_is_the_rfc_one_over_288_symbols() {
        // RFC 1951 3.2.6: 0..=143 are 8 bits, 144..=255 are 9, 256..=279 are 7, 280..=287 are 8.
        let lens = fixed_lit_lengths();
        assert_eq!(lens.len(), 288);
        for (sym, &l) in lens.iter().enumerate() {
            let want = match sym {
                0..=143 | 280..=287 => 8,
                144..=255 => 9,
                _ => 7, // 256..=279
            };
            assert_eq!(l, want, "symbol {sym}");
        }
        // The same section gives the first code of each range (most significant bit first):
        // 00110000 for 0, 110010000 for 144, 0000000 for 256, 11000000 for 280.
        let codes = canonical_codes(&lens);
        let msb = |sym: usize| u32::from(codes[sym].reverse_bits() >> (16 - u32::from(lens[sym])));
        assert_eq!(msb(0), 0b0011_0000);
        assert_eq!(msb(143), 0b1011_1111);
        assert_eq!(msb(144), 0b1_1001_0000);
        assert_eq!(msb(255), 0b1_1111_1111);
        assert_eq!(msb(256), 0);
        assert_eq!(msb(279), 0b001_0111);
        assert_eq!(msb(280), 0b1100_0000);
        assert_eq!(msb(287), 0b1100_0111);
    }
}
