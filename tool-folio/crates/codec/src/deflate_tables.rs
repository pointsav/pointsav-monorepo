// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! DEFLATE constants shared by the decoder and the encoder (RFC 1951 section 3.2.5-3.2.7), and the
//! packed token form the encoder passes from the match finder to the block writer.

/// First match length of each length symbol 257..=285.
pub(crate) const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
/// Extra bits of each length symbol.
pub(crate) const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
/// First distance of each distance symbol 0..=29.
pub(crate) const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
/// Extra bits of each distance symbol.
pub(crate) const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
/// Order in which the code-length code lengths are stored in a dynamic block header.
pub(crate) const CL_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// Shortest match DEFLATE can express.
pub(crate) const MIN_MATCH: usize = 3;
/// Longest match DEFLATE can express.
pub(crate) const MAX_MATCH: usize = 258;
/// Largest back-reference distance (the whole 32 KiB window).
pub(crate) const WINDOW: usize = 32_768;

/// Flag bit of a packed token: set for a match, clear for a literal.
const MATCH_FLAG: u32 = 0x8000_0000;

/// Pack a literal byte.
pub(crate) fn literal_token(b: u8) -> u32 {
    u32::from(b)
}

/// Pack a match of `len` (3..=258) at `dist` (1..=32768); out-of-range values are clamped.
pub(crate) fn match_token(len: usize, dist: usize) -> u32 {
    let l = u32::try_from(len.clamp(MIN_MATCH, MAX_MATCH).saturating_sub(MIN_MATCH)).unwrap_or(0);
    let d = u32::try_from(dist.clamp(1, WINDOW).saturating_sub(1)).unwrap_or(0);
    MATCH_FLAG | (l << 16) | d
}

/// A token read back: a literal byte, or a match of (length, distance).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Token {
    /// A literal byte.
    Literal(u8),
    /// A back-reference: length 3..=258, distance 1..=32768.
    Match(usize, usize),
}

/// Unpack a token.
pub(crate) fn unpack(t: u32) -> Token {
    if t & MATCH_FLAG == 0 {
        return Token::Literal(u8::try_from(t & 0xFF).unwrap_or(0));
    }
    let len = usize::try_from((t >> 16) & 0xFF).unwrap_or(0);
    let dist = usize::try_from(t & 0x7FFF).unwrap_or(0);
    Token::Match(len.saturating_add(MIN_MATCH), dist.saturating_add(1))
}

/// Length symbol index (0..=28, symbol 257 + index) and its extra-bit value for a match length.
pub(crate) fn length_code(len: usize) -> (usize, u32) {
    let i = LEN_BASE
        .partition_point(|&b| usize::from(b) <= len)
        .saturating_sub(1);
    let base = LEN_BASE.get(i).copied().map_or(0, usize::from);
    (i, u32::try_from(len.saturating_sub(base)).unwrap_or(0))
}

/// Distance symbol (0..=29) and its extra-bit value for a distance.
pub(crate) fn distance_code(dist: usize) -> (usize, u32) {
    let i = DIST_BASE
        .partition_point(|&b| usize::from(b) <= dist)
        .saturating_sub(1);
    let base = DIST_BASE.get(i).copied().map_or(0, usize::from);
    (i, u32::try_from(dist.saturating_sub(base)).unwrap_or(0))
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
mod tests {
    use super::{distance_code, length_code, CL_ORDER, DIST_BASE, DIST_EXTRA, LEN_BASE, LEN_EXTRA};

    /// RFC 1951 section 3.2.5, length codes 257..=285: (extra bits, first length, last length).
    const RFC_LENGTHS: [(u8, u16, u16); 29] = [
        (0, 3, 3),
        (0, 4, 4),
        (0, 5, 5),
        (0, 6, 6),
        (0, 7, 7),
        (0, 8, 8),
        (0, 9, 9),
        (0, 10, 10),
        (1, 11, 12),
        (1, 13, 14),
        (1, 15, 16),
        (1, 17, 18),
        (2, 19, 22),
        (2, 23, 26),
        (2, 27, 30),
        (2, 31, 34),
        (3, 35, 42),
        (3, 43, 50),
        (3, 51, 58),
        (3, 59, 66),
        (4, 67, 82),
        (4, 83, 98),
        (4, 99, 114),
        (4, 115, 130),
        (5, 131, 162),
        (5, 163, 194),
        (5, 195, 226),
        (5, 227, 257),
        (0, 258, 258),
    ];

    /// RFC 1951 section 3.2.5, distance codes 0..=29: (extra bits, first distance, last distance).
    const RFC_DISTANCES: [(u8, u16, u16); 30] = [
        (0, 1, 1),
        (0, 2, 2),
        (0, 3, 3),
        (0, 4, 4),
        (1, 5, 6),
        (1, 7, 8),
        (2, 9, 12),
        (2, 13, 16),
        (3, 17, 24),
        (3, 25, 32),
        (4, 33, 48),
        (4, 49, 64),
        (5, 65, 96),
        (5, 97, 128),
        (6, 129, 192),
        (6, 193, 256),
        (7, 257, 384),
        (7, 385, 512),
        (8, 513, 768),
        (8, 769, 1024),
        (9, 1025, 1536),
        (9, 1537, 2048),
        (10, 2049, 3072),
        (10, 3073, 4096),
        (11, 4097, 6144),
        (11, 6145, 8192),
        (12, 8193, 12288),
        (12, 12289, 16384),
        (13, 16385, 24576),
        (13, 24577, 32768),
    ];

    // REQ: FOLIO-REQ-075
    #[test]
    fn the_tables_equal_the_values_typed_from_the_rfc() {
        for (i, (extra, lo, hi)) in RFC_LENGTHS.iter().enumerate() {
            assert_eq!(
                (LEN_EXTRA[i], LEN_BASE[i]),
                (*extra, *lo),
                "length code {}",
                257 + i
            );
            // Code 284 could carry 258 in its five extra bits but the RFC stops it at 257 (258 is
            // code 285), so its range is one short.
            let span = *lo + (1 << extra) - 1;
            assert!(
                span == *hi || (i == 27 && span == 258 && *hi == 257),
                "length code {}",
                257 + i
            );
        }
        for (i, (extra, lo, hi)) in RFC_DISTANCES.iter().enumerate() {
            assert_eq!(
                (DIST_EXTRA[i], DIST_BASE[i]),
                (*extra, *lo),
                "distance code {i}"
            );
            assert_eq!(*lo + (1 << extra) - 1, *hi, "distance code {i}");
        }
        assert_eq!(
            CL_ORDER,
            [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15]
        );
    }

    // REQ: FOLIO-REQ-075
    #[test]
    fn every_length_and_distance_maps_to_the_rfc_code_and_extra_value() {
        for len in 3_usize..=258 {
            let (i, extra) = length_code(len);
            let (bits, lo, hi) = RFC_LENGTHS[i];
            assert!(
                (usize::from(lo)..=usize::from(hi)).contains(&len),
                "length {len}"
            );
            assert_eq!(usize::try_from(extra).unwrap(), len - usize::from(lo));
            assert!(extra < (1 << bits).max(1), "length {len}");
        }
        // 258 is code 285 (no extra bits), not code 284 with extra value 31.
        assert_eq!(length_code(258).0, 28);
        assert_eq!(length_code(257).0, 27);
        for dist in 1_usize..=32_768 {
            let (i, extra) = distance_code(dist);
            let (bits, lo, hi) = RFC_DISTANCES[i];
            assert!(
                (usize::from(lo)..=usize::from(hi)).contains(&dist),
                "distance {dist}"
            );
            assert_eq!(usize::try_from(extra).unwrap(), dist - usize::from(lo));
            assert!(extra < (1 << bits), "distance {dist}");
        }
    }
}
