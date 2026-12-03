// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! LSB-first bit writer for DEFLATE.

/// Writes bits least-significant first into a byte vector. At most seven bits are ever pending.
pub(crate) struct BitWriter {
    out: Vec<u8>,
    acc: u32,
    pending: u32,
}

impl BitWriter {
    /// A writer whose output starts with the whole bytes `prefix` (for example a zlib header).
    pub(crate) fn with_prefix(prefix: &[u8]) -> Self {
        Self {
            out: prefix.to_vec(),
            acc: 0,
            pending: 0,
        }
    }

    /// Append the low `bits` bits of `value` (`bits <= 16`).
    pub(crate) fn put(&mut self, value: u32, bits: u32) {
        let bits = bits.min(16);
        let mask = 1_u32.wrapping_shl(bits).wrapping_sub(1);
        self.acc |= (value & mask).wrapping_shl(self.pending);
        self.pending = self.pending.saturating_add(bits);
        while self.pending >= 8 {
            self.out.push(u8::try_from(self.acc & 0xFF).unwrap_or(0));
            self.acc >>= 8;
            self.pending = self.pending.saturating_sub(8);
        }
    }

    /// Pad with zero bits to the next byte boundary.
    pub(crate) fn align(&mut self) {
        if self.pending > 0 {
            self.out.push(u8::try_from(self.acc & 0xFF).unwrap_or(0));
            self.acc = 0;
            self.pending = 0;
        }
    }

    /// Append whole bytes; the writer must be byte aligned (call [`Self::align`] first).
    pub(crate) fn bytes(&mut self, data: &[u8]) {
        self.align();
        self.out.extend_from_slice(data);
    }

    /// Bits written so far, counting the pending ones.
    pub(crate) fn bit_len(&self) -> u64 {
        u64::try_from(self.out.len())
            .unwrap_or(u64::MAX)
            .saturating_mul(8)
            .saturating_add(u64::from(self.pending))
    }

    /// Bytes the stream occupies so far, counting a partly filled byte.
    pub(crate) fn total_bytes(&self) -> usize {
        self.out.len().saturating_add(usize::from(self.pending > 0))
    }

    /// Pad to a byte boundary and return the bytes.
    pub(crate) fn finish(mut self) -> Vec<u8> {
        self.align();
        self.out
    }
}
