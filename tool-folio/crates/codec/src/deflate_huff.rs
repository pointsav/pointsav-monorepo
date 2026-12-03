// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Length-limited canonical Huffman codes for the DEFLATE encoder.
//!
//! Code lengths come from the package-merge algorithm (Larmore and Hirschberg), which yields an
//! optimal code under a length limit with no heap and no data-dependent tie surprises. Ties are
//! broken in two fixed places, so equal inputs always give equal lengths:
//!
//! 1. Symbols are ordered by (frequency ascending, symbol index ascending).
//! 2. When a leaf and a package have equal weight, the leaf goes first.
//!
//! A used-symbol count below two is padded to two with the lowest-numbered unused symbols, so the
//! code is always complete (Kraft sum exactly one); every decoder, including strict ones, accepts it.

/// One entry of a package-merge list: its weight and whether it is a package of two entries of
/// the list below (otherwise it is a single symbol).
#[derive(Clone, Copy)]
struct Item {
    weight: u64,
    package: bool,
}

/// Frequency-ordered symbols with a nonzero weight, padded to at least two.
fn ordered_leaves(freq: &[u32]) -> Vec<(u64, usize)> {
    let mut leaves: Vec<(u64, usize)> = freq
        .iter()
        .enumerate()
        .filter(|(_, &f)| f > 0)
        .map(|(i, &f)| (u64::from(f), i))
        .collect();
    let mut spare = freq.iter().enumerate().filter(|(_, &f)| f == 0);
    while leaves.len() < 2 {
        match spare.next() {
            Some((i, _)) => leaves.push((0, i)),
            None => break,
        }
    }
    leaves.sort_unstable();
    leaves
}

/// The list one level up: all leaves merged with the packages of `below`, leaf first on ties.
fn next_level(leaves: &[(u64, usize)], below: &[Item]) -> Vec<Item> {
    let packages: Vec<Item> = below
        .chunks_exact(2)
        .map(|pair| Item {
            weight: pair
                .iter()
                .fold(0_u64, |acc, it| acc.saturating_add(it.weight)),
            package: true,
        })
        .collect();
    let mut out = Vec::with_capacity(leaves.len().saturating_add(packages.len()));
    let (mut li, mut pi) = (0_usize, 0_usize);
    loop {
        let leaf = leaves.get(li).map(|l| l.0);
        let pkg = packages.get(pi);
        let take_leaf = match (leaf, pkg) {
            (Some(lw), Some(p)) => lw <= p.weight,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => break,
        };
        if let (true, Some(weight)) = (take_leaf, leaf) {
            out.push(Item {
                weight,
                package: false,
            });
            li = li.saturating_add(1);
        } else if let Some(p) = pkg {
            out.push(*p);
            pi = pi.saturating_add(1);
        }
    }
    out
}

/// Optimal code lengths no longer than `max_bits` for the symbols with nonzero `freq`.
///
/// Returns one length per entry of `freq` (zero for unused symbols). `freq` must have at least two
/// entries and at most `2^max_bits` of them nonzero (true for every DEFLATE alphabet at 15 bits,
/// and for the 19-symbol code-length alphabet at 7 bits).
pub(crate) fn code_lengths(freq: &[u32], max_bits: u32) -> Vec<u8> {
    let mut lengths = vec![0_u8; freq.len()];
    let leaves = ordered_leaves(freq);
    let n = leaves.len();
    if n < 2 {
        return lengths;
    }
    let base: Vec<Item> = leaves
        .iter()
        .map(|l| Item {
            weight: l.0,
            package: false,
        })
        .collect();
    let mut levels = vec![base];
    for _ in 1..max_bits {
        let up = levels
            .last()
            .map(|below| next_level(&leaves, below))
            .unwrap_or_default();
        levels.push(up);
    }
    let mut take = n.saturating_mul(2).saturating_sub(2);
    for list in levels.iter().rev() {
        let head = list.get(..take.min(list.len())).unwrap_or(&[]);
        let packages = head.iter().filter(|it| it.package).count();
        let singles = head.len().saturating_sub(packages);
        for leaf in leaves.iter().take(singles) {
            if let Some(slot) = lengths.get_mut(leaf.1) {
                *slot = slot.saturating_add(1);
            }
        }
        take = packages.saturating_mul(2);
    }
    lengths
}

/// Canonical codes for `lengths`, bit-reversed so they can be written least-significant bit first.
/// Unused symbols get code 0.
pub(crate) fn canonical_codes(lengths: &[u8]) -> Vec<u16> {
    let mut count = [0_u32; 17];
    for &l in lengths {
        if let Some(c) = count.get_mut(usize::from(l.min(16))) {
            *c = c.saturating_add(1);
        }
    }
    if let Some(c) = count.first_mut() {
        *c = 0;
    }
    let mut next = [0_u32; 17];
    let mut code = 0_u32;
    for bits in 1..=16_usize {
        let prev = count.get(bits.saturating_sub(1)).copied().unwrap_or(0);
        code = code.saturating_add(prev).wrapping_shl(1);
        if let Some(n) = next.get_mut(bits) {
            *n = code;
        }
    }
    lengths
        .iter()
        .map(|&l| {
            if l == 0 || l > 15 {
                return 0;
            }
            let slot = next.get_mut(usize::from(l));
            let c = slot.as_ref().map_or(0, |s| **s);
            if let Some(s) = slot {
                *s = s.saturating_add(1);
            }
            let c16 = u16::try_from(c & 0xFFFF).unwrap_or(0);
            c16.reverse_bits()
                .wrapping_shr(16_u32.saturating_sub(u32::from(l)))
        })
        .collect()
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::naive_bytecount
)]
mod tests {
    use super::{canonical_codes, code_lengths};

    fn kraft(lengths: &[u8]) -> u64 {
        lengths
            .iter()
            .filter(|&&l| l > 0)
            .map(|&l| 1_u64 << (16 - u32::from(l)))
            .sum()
    }

    /// Plain Huffman cost without a length limit, for comparison.
    fn unlimited_cost(freq: &[u32]) -> u64 {
        let mut w: Vec<u64> = freq
            .iter()
            .filter(|&&f| f > 0)
            .map(|&f| u64::from(f))
            .collect();
        let mut cost = 0;
        while w.len() > 1 {
            w.sort_unstable();
            let a = w.remove(0);
            let b = w.remove(0);
            cost += a + b;
            w.push(a + b);
        }
        cost
    }

    fn cost(freq: &[u32], lens: &[u8]) -> u64 {
        freq.iter()
            .zip(lens)
            .map(|(&f, &l)| u64::from(f) * u64::from(l))
            .sum()
    }

    // REQ: FOLIO-REQ-077
    #[test]
    fn lengths_are_complete_limited_and_optimal_when_the_limit_does_not_bind() {
        let mut x = 0x1234_5678_u64;
        for round in 0..400_u32 {
            let n = 2 + (round as usize % 60);
            let freq: Vec<u32> = (0..n)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    let skew = (x % 7) as u32;
                    ((x >> 8) % (1 << (skew * 3 + 1))) as u32
                })
                .collect();
            let lens = code_lengths(&freq, 15);
            let used = lens.iter().filter(|&&l| l > 0).count();
            if used >= 2 {
                assert_eq!(kraft(&lens), 1 << 16, "{freq:?}");
                assert!(lens.iter().all(|&l| l <= 15));
                if lens.iter().max().copied().unwrap() < 15
                    && freq.iter().filter(|&&f| f > 0).count() >= 2
                {
                    assert_eq!(cost(&freq, &lens), unlimited_cost(&freq), "{freq:?}");
                }
            }
        }
    }

    /// The least weighted length sum over every assignment of lengths 1..=`limit` with Kraft sum at
    /// most one (so a complete code is never beaten), by exhaustive search.
    fn brute_force_cost(freq: &[u32], limit: u32) -> u64 {
        fn go(freq: &[u32], limit: u32, i: usize, kraft: u64, cost: u64, best: &mut u64) {
            if kraft > 1 << limit {
                return;
            }
            let Some(&f) = freq.get(i) else {
                *best = (*best).min(cost);
                return;
            };
            for l in 1..=limit {
                go(
                    freq,
                    limit,
                    i + 1,
                    kraft + (1 << (limit - l)),
                    cost + u64::from(f) * u64::from(l),
                    best,
                );
            }
        }
        let mut best = u64::MAX;
        go(freq, limit, 0, 0, 0, &mut best);
        best
    }

    // REQ: FOLIO-REQ-077
    #[test]
    fn limited_codes_equal_the_exhaustive_optimum() {
        let mut x = 0x9E37_79B9_7F4A_7C15_u64;
        for round in 0..300_u32 {
            let n = 2 + (round as usize % 7);
            let freq: Vec<u32> = (0..n)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    1 + ((x >> 11) % (1 << (1 + x % 9))) as u32
                })
                .collect();
            let min_limit = usize::BITS - (n - 1).leading_zeros();
            for limit in min_limit..=min_limit + 2 {
                let lens = code_lengths(&freq, limit);
                assert!(
                    lens.iter().all(|&l| l >= 1 && u32::from(l) <= limit),
                    "{freq:?}"
                );
                assert_eq!(kraft(&lens), 1 << 16, "{freq:?} limit {limit}");
                assert_eq!(
                    cost(&freq, &lens),
                    brute_force_cost(&freq, limit),
                    "{freq:?} limit {limit}"
                );
            }
        }
    }

    // REQ: FOLIO-REQ-077
    #[test]
    fn a_binding_limit_is_honoured() {
        // Fibonacci weights force depth n-1 without a limit.
        let mut freq = vec![1_u32, 1];
        for i in 2..30 {
            let v = freq[i - 1] + freq[i - 2];
            freq.push(v);
        }
        for limit in [5_u32, 7, 15] {
            let lens = code_lengths(&freq, limit);
            assert!(lens.iter().all(|&l| u32::from(l) <= limit && l > 0));
            assert_eq!(kraft(&lens), 1 << 16);
        }
    }

    // REQ: FOLIO-REQ-077
    #[test]
    fn fewer_than_two_symbols_are_padded_to_a_complete_code() {
        let mut f = vec![0_u32; 19];
        f[5] = 9;
        let lens = code_lengths(&f, 7);
        assert_eq!(lens.iter().filter(|&&l| l == 1).count(), 2);
        assert_eq!(lens[5], 1);
        let lens = code_lengths(&[0_u32; 30], 15);
        assert_eq!(lens.iter().filter(|&&l| l == 1).count(), 2);
    }

    // REQ: FOLIO-REQ-077
    #[test]
    fn canonical_codes_match_the_rfc_example() {
        // RFC 1951 3.2.2: lengths (3,3,3,3,3,2,4,4) give A=010 .. H=111 read most significant first.
        let lens = [3_u8, 3, 3, 3, 3, 2, 4, 4];
        let codes = canonical_codes(&lens);
        let msb: Vec<u16> = codes
            .iter()
            .zip(&lens)
            .map(|(&c, &l)| c.reverse_bits() >> (16 - u32::from(l)))
            .collect();
        assert_eq!(
            msb,
            [0b010, 0b011, 0b100, 0b101, 0b110, 0b00, 0b1110, 0b1111]
        );
    }
}
