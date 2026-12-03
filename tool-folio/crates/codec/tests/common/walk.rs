// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! An independent DEFLATE block walker for tests: it re-reads a stream block by block (a separate
//! implementation from the crate's decoder) and checks the structural rules an encoder can break:
//! complete Huffman codes (Kraft sum exactly one), table sizes, run-length symbols, stored length
//! checks, zero padding and no trailing bytes.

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

const LEN_BASE: [usize; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u32; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [usize; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u32; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const CL_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

#[derive(Debug, Clone, Default)]
pub struct Block {
    pub last: bool,
    /// 0 stored, 1 fixed, 2 dynamic.
    pub kind: u8,
    pub lit_lens: Vec<u8>,
    pub dist_lens: Vec<u8>,
    pub cl_lens: Vec<u8>,
    pub literals: usize,
    pub matches: usize,
    pub out_bytes: usize,
    pub max_match: usize,
    pub max_dist: usize,
    /// How often each literal/length and distance symbol occurs in the block (end code included).
    pub lit_freq: Vec<u32>,
    pub dist_freq: Vec<u32>,
}

struct Bits<'a> {
    d: &'a [u8],
    pos: usize, // bit position
}

impl Bits<'_> {
    fn bit(&mut self) -> Result<u32, String> {
        let byte = *self.d.get(self.pos / 8).ok_or("out of data")?;
        let b = u32::from(byte >> (self.pos % 8)) & 1;
        self.pos += 1;
        Ok(b)
    }
    fn bits(&mut self, n: u32) -> Result<u32, String> {
        let mut v = 0;
        for i in 0..n {
            v |= self.bit()? << i;
        }
        Ok(v)
    }
}

/// Canonical decoder (counts per length, symbols in code order).
struct Code {
    count: [u32; 16],
    symbols: Vec<usize>,
}

impl Code {
    /// Build from lengths and require a complete code (Kraft sum exactly one).
    fn complete(lens: &[u8], what: &str) -> Result<Self, String> {
        let mut count = [0_u32; 16];
        for &l in lens {
            count[usize::from(l)] += 1;
        }
        count[0] = 0;
        let kraft: u64 = (1..16).map(|l| u64::from(count[l]) << (15 - l)).sum();
        if kraft != 1 << 15 {
            return Err(format!("{what}: Kraft sum {kraft} of 32768"));
        }
        let mut symbols = Vec::new();
        for l in 1..16_u8 {
            for (s, &x) in lens.iter().enumerate() {
                if x == l {
                    symbols.push(s);
                }
            }
        }
        Ok(Self { count, symbols })
    }

    fn decode(&self, br: &mut Bits<'_>) -> Result<usize, String> {
        let (mut code, mut first, mut index) = (0_i64, 0_i64, 0_i64);
        for len in 1..16 {
            code |= i64::from(br.bit()?);
            let c = i64::from(self.count[len]);
            if code - c < first {
                return Ok(self.symbols[(index + (code - first)) as usize]);
            }
            index += c;
            first += c;
            first <<= 1;
            code <<= 1;
        }
        Err("bad code".into())
    }
}

fn fixed_lengths() -> (Vec<u8>, Vec<u8>) {
    let mut lit = vec![8_u8; 288];
    lit[144..256].fill(9);
    lit[256..280].fill(7);
    (lit, vec![5_u8; 32])
}

fn read_dynamic(br: &mut Bits<'_>) -> Result<(Vec<u8>, Vec<u8>, Vec<u8>), String> {
    let hlit = br.bits(5)? as usize + 257;
    let hdist = br.bits(5)? as usize + 1;
    let hclen = br.bits(4)? as usize + 4;
    if hlit > 286 || hdist > 30 {
        return Err(format!("table sizes {hlit} {hdist}"));
    }
    let mut cl = vec![0_u8; 19];
    for &slot in CL_ORDER.iter().take(hclen) {
        cl[slot] = br.bits(3)? as u8;
    }
    let clc = Code::complete(&cl, "code-length code")?;
    let mut lens: Vec<u8> = Vec::new();
    let mut prev_end = 0;
    while lens.len() < hlit + hdist {
        let s = clc.decode(br)?;
        let before = lens.len();
        match s {
            0..=15 => lens.push(s as u8),
            16 => {
                let p = *lens.last().ok_or("16 with no previous")?;
                // A repeat must not start a new table: zlib emits runs per table.
                if before == hlit {
                    return Err("16 crosses into the distance table".into());
                }
                for _ in 0..3 + br.bits(2)? {
                    lens.push(p);
                }
            }
            17 => lens.extend(std::iter::repeat(0).take(3 + br.bits(3)? as usize)),
            _ => lens.extend(std::iter::repeat(0).take(11 + br.bits(7)? as usize)),
        }
        if before < hlit && lens.len() > hlit {
            return Err("run crosses the literal/distance boundary".into());
        }
        prev_end = lens.len();
    }
    if prev_end != hlit + hdist {
        return Err("lengths overrun".into());
    }
    let dist = lens.split_off(hlit);
    Ok((lens, dist, cl))
}

fn read_symbols(
    br: &mut Bits<'_>,
    lit: &Code,
    dist: &Code,
    b: &mut Block,
    out_len: &mut usize,
) -> Result<(), String> {
    loop {
        let s = lit.decode(br)?;
        b.lit_freq.resize(286, 0);
        b.dist_freq.resize(30, 0);
        b.lit_freq[s.min(285)] += 1;
        match s {
            0..=255 => {
                b.literals += 1;
                b.out_bytes += 1;
                *out_len += 1;
            }
            256 => return Ok(()),
            257..=285 => {
                let li = s - 257;
                let len = LEN_BASE[li] + br.bits(LEN_EXTRA[li])? as usize;
                let di = dist.decode(br)?;
                if di > 29 {
                    return Err(format!("distance symbol {di}"));
                }
                b.dist_freq[di] += 1;
                let d = DIST_BASE[di] + br.bits(DIST_EXTRA[di])? as usize;
                if d > *out_len {
                    return Err(format!("distance {d} before start ({})", *out_len));
                }
                b.matches += 1;
                b.out_bytes += len;
                *out_len += len;
                b.max_match = b.max_match.max(len);
                b.max_dist = b.max_dist.max(d);
            }
            _ => return Err(format!("length symbol {s}")),
        }
    }
}

/// Walk every block of `d`; returns the blocks and the total decoded length.
pub fn walk(d: &[u8]) -> Result<(Vec<Block>, usize), String> {
    let mut br = Bits { d, pos: 0 };
    let mut blocks = Vec::new();
    let mut out_len = 0_usize;
    loop {
        let last = br.bit()? == 1;
        let kind = br.bits(2)? as u8;
        let mut b = Block {
            last,
            kind,
            ..Block::default()
        };
        match kind {
            0 => {
                while br.pos % 8 != 0 {
                    if br.bit()? != 0 {
                        return Err("nonzero padding".into());
                    }
                }
                let len = br.bits(16)?;
                let nlen = br.bits(16)?;
                if len != !nlen & 0xFFFF {
                    return Err("stored LEN/NLEN".into());
                }
                br.pos += 8 * len as usize;
                if br.pos > d.len() * 8 {
                    return Err("stored data truncated".into());
                }
                b.out_bytes = len as usize;
                out_len += len as usize;
            }
            1 | 2 => {
                let (ll, dl) = if kind == 1 {
                    fixed_lengths()
                } else {
                    let (l, dd, cl) = read_dynamic(&mut br)?;
                    b.cl_lens = cl;
                    (l, dd)
                };
                let lit = Code::complete(&ll, "literal/length code")?;
                let dist = Code::complete(&dl, "distance code")?;
                if ll[256] == 0 {
                    return Err("no end-of-block code".into());
                }
                read_symbols(&mut br, &lit, &dist, &mut b, &mut out_len)?;
                b.lit_lens = ll;
                b.dist_lens = dl;
            }
            _ => return Err("reserved block type".into()),
        }
        blocks.push(b);
        if last {
            break;
        }
    }
    while br.pos % 8 != 0 {
        if br.bit()? != 0 {
            return Err("nonzero final padding".into());
        }
    }
    if br.pos / 8 != d.len() {
        return Err(format!("{} trailing bytes", d.len() - br.pos / 8));
    }
    Ok((blocks, out_len))
}
