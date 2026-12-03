// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! LZ77 match finding for the DEFLATE encoder: hash chains over two fixed-size tables, bounded
//! chain walks, and optional one-step lazy matching.
//!
//! Everything here is a pure function of the input bytes and the level's [`Params`]: no hash seed,
//! no clock, no allocation that depends on the data beyond the two tables. The tables hold 32-bit
//! positions, so the caller must keep inputs below `2^31` bytes.
//!
//! Work bound: a position costs at most `max_chain` candidates, and a candidate costs at most the
//! length of the match it yields (compared byte by byte, never past 258). A match found at a
//! position is skipped over, so the cost per input byte is O(`max_chain`).

use crate::deflate_tables::{MAX_MATCH, MIN_MATCH, WINDOW};
use tool_folio_core::Result;

/// Hash table size: 2^15 buckets keyed on the next three bytes.
const HASH_BITS: u32 = 15;
const HASH_SIZE: usize = 1 << HASH_BITS;
/// Empty bucket / chain end.
const NIL: u32 = u32::MAX;
/// A three-byte match farther away than this is not worth its distance bits and is ignored.
const TOO_FAR: usize = 4096;

/// Search effort of one compression level.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Params {
    /// Most hash-chain candidates examined per position.
    pub(crate) max_chain: usize,
    /// Stop searching once a match this long is found.
    pub(crate) nice: usize,
    /// When the match already held is at least this long, search a quarter of the chain.
    pub(crate) good: usize,
    /// Lazy matching: skip the next-position probe when the current match is at least this long.
    pub(crate) max_lazy: usize,
    /// Probe the next position and prefer its match when it is longer.
    pub(crate) lazy: bool,
}

/// Receives the parse: literals and matches in input order.
pub(crate) trait Sink {
    /// One literal byte.
    fn literal(&mut self, byte: u8) -> Result<()>;
    /// A match of `len` (3..=258) bytes at `dist` (1..=32768) bytes back.
    fn matched(&mut self, len: usize, dist: usize) -> Result<()>;
}

/// A match: (length, distance).
type Found = (usize, usize);

/// Hash chains over one input.
struct Matcher<'a> {
    data: &'a [u8],
    head: Vec<u32>,
    prev: Vec<u32>,
    mask: usize,
    p: Params,
}

impl<'a> Matcher<'a> {
    fn new(data: &'a [u8], p: Params) -> Self {
        // `prev` is indexed by position modulo its length. Inputs that fit in the window never wrap,
        // so a shorter table cannot change a single result.
        let slots = data.len().clamp(1, WINDOW).next_power_of_two();
        Self {
            data,
            head: vec![NIL; HASH_SIZE],
            prev: vec![NIL; slots],
            mask: slots.saturating_sub(1),
            p,
        }
    }

    /// The bucket for the three bytes at `pos`, or `None` near the end of the input.
    fn bucket(&self, pos: usize) -> Option<usize> {
        let w = self.data.get(pos..pos.checked_add(MIN_MATCH)?)?;
        let v = w.iter().fold(0_u32, |acc, &b| (acc << 8) | u32::from(b));
        let h = v.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS);
        usize::try_from(h).ok()
    }

    /// Record `pos` as the newest position of its bucket.
    fn insert(&mut self, pos: usize) {
        let (Some(b), Ok(at)) = (self.bucket(pos), u32::try_from(pos)) else {
            return;
        };
        let old = self.head.get(b).copied().unwrap_or(NIL);
        if let Some(slot) = self.prev.get_mut(pos & self.mask) {
            *slot = old;
        }
        if let Some(h) = self.head.get_mut(b) {
            *h = at;
        }
    }

    /// Length of the common prefix of the data at `first` and `second`, at most `max`. Compares
    /// eight bytes at a time; the result is the same as a byte-by-byte comparison.
    fn common(&self, first: usize, second: usize, max: usize) -> usize {
        let left = self
            .data
            .get(first..first.saturating_add(max))
            .unwrap_or(&[]);
        let right = self
            .data
            .get(second..second.saturating_add(max))
            .unwrap_or(&[]);
        let mut run = 0_usize;
        for (lw, rw) in left.chunks_exact(8).zip(right.chunks_exact(8)) {
            let lv = u64::from_le_bytes(<[u8; 8]>::try_from(lw).unwrap_or([0; 8]));
            let rv = u64::from_le_bytes(<[u8; 8]>::try_from(rw).unwrap_or([1; 8]));
            let diff = lv ^ rv;
            if diff != 0 {
                let bytes = usize::try_from(diff.trailing_zeros() / 8).unwrap_or(0);
                return run.saturating_add(bytes);
            }
            run = run.saturating_add(8);
        }
        let tails = (
            left.get(run..).unwrap_or(&[]),
            right.get(run..).unwrap_or(&[]),
        );
        run.saturating_add(
            tails
                .0
                .iter()
                .zip(tails.1)
                .take_while(|(p, q)| p == q)
                .count(),
        )
    }

    /// The longest match for the bytes at `pos` that beats `floor` bytes (at least two), looking
    /// only at positions inserted before `pos`.
    fn find(&self, pos: usize, floor: usize) -> Option<Found> {
        let max_len = MAX_MATCH.min(self.data.len().saturating_sub(pos));
        if max_len < MIN_MATCH || floor >= max_len {
            return None;
        }
        let mut cand = self.head.get(self.bucket(pos)?).copied().unwrap_or(NIL);
        let mut steps = if floor >= self.p.good {
            self.p.max_chain >> 2
        } else {
            self.p.max_chain
        }
        .max(1);
        let mut best: Option<Found> = None;
        let mut best_len = floor;
        while cand != NIL && steps > 0 && best_len < max_len {
            let c = usize::try_from(cand).unwrap_or(usize::MAX);
            let Some(dist) = pos.checked_sub(c).filter(|d| (1..=WINDOW).contains(d)) else {
                break;
            };
            let probe = (
                self.data.get(c.saturating_add(best_len)),
                self.data.get(pos.saturating_add(best_len)),
            );
            if probe.0 == probe.1 {
                let len = self.common(c, pos, max_len);
                let worth = len > best_len && (len > MIN_MATCH || dist <= TOO_FAR);
                if worth {
                    best = Some((len, dist));
                    best_len = len;
                    if len >= self.p.nice {
                        break;
                    }
                }
            }
            let next = self.prev.get(c & self.mask).copied().unwrap_or(NIL);
            if next >= cand {
                break;
            }
            cand = next;
            steps = steps.saturating_sub(1);
        }
        best
    }
}

/// Parse `data` into literals and matches and feed them to `sink`.
///
/// # Errors
/// Whatever the sink returns.
pub(crate) fn parse<S: Sink>(data: &[u8], p: Params, sink: &mut S) -> Result<()> {
    let mut m = Matcher::new(data, p);
    let mut pos = 0_usize;
    // A match for `pos` found while probing from `pos - 1`; `pos` is not yet inserted.
    let mut carried: Option<Found> = None;
    while let Some(&byte) = data.get(pos) {
        let here = match carried.take() {
            Some(f) => Some(f),
            None => m.find(pos, MIN_MATCH.saturating_sub(1)),
        };
        let Some((len, dist)) = here else {
            sink.literal(byte)?;
            m.insert(pos);
            pos = pos.saturating_add(1);
            continue;
        };
        m.insert(pos);
        if p.lazy && len < p.max_lazy {
            if let Some(next) = m.find(pos.saturating_add(1), len) {
                sink.literal(byte)?;
                carried = Some(next);
                pos = pos.saturating_add(1);
                continue;
            }
        }
        sink.matched(len, dist)?;
        let end = pos.saturating_add(len);
        for q in pos.saturating_add(1)..end {
            m.insert(q);
        }
        pos = end;
    }
    Ok(())
}
