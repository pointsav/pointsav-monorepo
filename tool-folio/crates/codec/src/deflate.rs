// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! DEFLATE (RFC 1951) compression and the zlib (RFC 1950) wrapper.
//!
//! The encoder is deterministic: the output is a pure function of the input bytes, the [`Level`]
//! and nothing else, identical in debug and release builds and across hosts. There is no hash
//! seed, no clock, no unordered container and no platform-dependent arithmetic.
//!
//! - [`Level::Store`] writes stored blocks only (the same bytes the PDF writer's old stored-block
//!   helper produced).
//! - [`Level::Fast`] and [`Level::Default`] parse with LZ77 over hash chains (window 32768,
//!   matches 3..=258, chain length bounded per level; `Default` also matches lazily), cut a block
//!   every [`BLOCK_TOKENS`] symbols (the last block is shorter), and write each block in the
//!   smallest of stored, fixed-Huffman and dynamic-Huffman form, comparing exact bit costs.
//!
//! Resource use: the input must be at most `Limits::max_entry_bytes`; the output is checked against
//! `Limits::max_file_bytes` after every block, so a stream is never built far past the cap. Memory is
//! the input (borrowed), the output vector (which grows geometrically, so a reallocation can briefly
//! hold about twice the output), about 330 KiB of fixed tables and one block of tokens (64 KiB). The output of
//! the compressing levels never exceeds the stored size by more than six bytes per block, because a
//! stored block is always a candidate.

use crate::adler32;
use crate::bitwriter::BitWriter;
use crate::deflate_block::{write_block, write_stored, STORED_MAX};
use crate::deflate_lz::{parse, Params, Sink};
use crate::deflate_tables::{literal_token, match_token};
use tool_folio_core::{FolioError, Limits, Result};

/// Symbols per block: a block is closed when it holds this many literals and matches.
pub const BLOCK_TOKENS: usize = 16_384;

/// Compression effort.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// Stored blocks only; no compression.
    Store,
    /// Greedy matching, short hash chains: fastest compressing level.
    Fast,
    /// Lazy matching, long hash chains: the usual size/speed trade (comparable to zlib level 6).
    Default,
}

impl Level {
    /// The search effort of a compressing level; `None` for [`Level::Store`].
    fn params(self) -> Option<Params> {
        match self {
            Self::Store => None,
            Self::Fast => Some(Params {
                max_chain: 16,
                nice: 32,
                good: 4,
                max_lazy: 0,
                lazy: false,
            }),
            Self::Default => Some(Params {
                max_chain: 128,
                nice: 128,
                good: 8,
                max_lazy: 16,
                lazy: true,
            }),
        }
    }

    /// The FLEVEL bits of the zlib header (informational only).
    fn zlib_flevel(self) -> u8 {
        match self {
            Self::Store => 0,
            Self::Fast => 1,
            Self::Default => 2,
        }
    }
}

/// Positions are stored as 32-bit values; refuse inputs that would not fit.
const MAX_INPUT: usize = 0x7FFF_FFFF;

/// Closes blocks as tokens arrive.
struct Encoder<'a> {
    data: &'a [u8],
    bw: BitWriter,
    tokens: Vec<u32>,
    start: usize,
    covered: usize,
    max_out: usize,
}

impl Encoder<'_> {
    /// Write the pending tokens as one block.
    fn flush(&mut self, last: bool) -> Result<()> {
        let end = self.start.saturating_add(self.covered);
        let raw = self.data.get(self.start..end).unwrap_or(&[]);
        write_block(&mut self.bw, &self.tokens, raw, last);
        self.start = end;
        self.covered = 0;
        self.tokens.clear();
        if self.bw.total_bytes() > self.max_out {
            return Err(FolioError::Limit("deflate output"));
        }
        Ok(())
    }

    fn push(&mut self, token: u32, bytes: usize) -> Result<()> {
        if self.tokens.len() >= BLOCK_TOKENS {
            self.flush(false)?;
        }
        self.tokens.push(token);
        self.covered = self.covered.saturating_add(bytes);
        Ok(())
    }
}

impl Sink for Encoder<'_> {
    fn literal(&mut self, byte: u8) -> Result<()> {
        self.push(literal_token(byte), 1)
    }

    fn matched(&mut self, len: usize, dist: usize) -> Result<()> {
        self.push(match_token(len, dist), len)
    }
}

/// Bytes of a stored stream of `len` input bytes: 5 bytes per piece, at least one piece.
fn stored_size(len: usize) -> usize {
    len.div_ceil(STORED_MAX)
        .max(1)
        .saturating_mul(5)
        .saturating_add(len)
}

fn check_input(len: usize, limits: &Limits) -> Result<()> {
    if len > limits.max_entry_bytes() || len > MAX_INPUT {
        return Err(FolioError::Limit("deflate input"));
    }
    Ok(())
}

/// Compress into a writer that already holds `header`, leaving room for `trailer` more bytes under
/// the output cap. The stream is built in one vector, so a wrapper costs no second copy.
fn compress(
    data: &[u8],
    level: Level,
    limits: &Limits,
    (header, trailer): (&[u8], usize),
) -> Result<BitWriter> {
    check_input(data.len(), limits)?;
    let max_out = limits.max_file_bytes().saturating_sub(trailer);
    let mut bw = BitWriter::with_prefix(header);
    let Some(params) = level.params() else {
        if stored_size(data.len()).saturating_add(header.len()) > max_out {
            return Err(FolioError::Limit("deflate output"));
        }
        write_stored(&mut bw, data, true);
        return Ok(bw);
    };
    let mut enc = Encoder {
        data,
        bw,
        tokens: Vec::with_capacity(BLOCK_TOKENS.min(data.len().saturating_add(1))),
        start: 0,
        covered: 0,
        max_out,
    };
    parse(data, params, &mut enc)?;
    enc.flush(true)?;
    Ok(enc.bw)
}

/// Compress `data` into a raw DEFLATE stream.
///
/// # Errors
/// `Limit` when `data` is longer than `limits.max_entry_bytes()` (nothing is allocated first) or
/// when the stream would exceed `limits.max_file_bytes()`.
pub fn deflate(data: &[u8], level: Level, limits: &Limits) -> Result<Vec<u8>> {
    compress(data, level, limits, (&[], 0)).map(BitWriter::finish)
}

/// Compress `data` into a zlib stream: a two-byte header, the DEFLATE stream and the Adler-32
/// trailer, all written into one vector (no second copy of the stream). The header is `78 01` for
/// `Store`, `78 5E` for `Fast` and `78 9C` for `Default`.
///
/// # Errors
/// As [`deflate`]; the six bytes of wrapper count towards `limits.max_file_bytes()`.
pub fn zlib_compress(data: &[u8], level: Level, limits: &Limits) -> Result<Vec<u8>> {
    let base = 0x78_u16
        .wrapping_mul(256)
        .wrapping_add(u16::from(level.zlib_flevel()) << 6);
    let check = (31_u16).wrapping_sub(base % 31) % 31;
    let flg = u8::try_from(base.wrapping_add(check) & 0xFF).unwrap_or(0);
    let bw = compress(data, level, limits, (&[0x78, flg], 4))?;
    let mut out = bw.finish();
    out.extend_from_slice(&adler32(data).to_be_bytes());
    Ok(out)
}
