// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! The generic fuzz-ready entry points (Foundry Rust Profile rule 10): one small pure function per
//! decoder, taking raw bytes, never touching the file system, returning a `Result`. Malformed
//! input is an `Err`, never a panic. The size cap is the one the file readers use
//! (`csv::MAX_FILE_BYTES`). Decoders that belong to a tool stay in that tool's own `fuzz` module.
use crate::csv;
use crate::error::{CoreError, Result};

/// The largest input an entry point accepts: the file cap, as a length.
#[allow(
    clippy::cast_possible_truncation,
    reason = "the cap is 64 MiB, below usize::MAX on every supported target"
)]
pub const MAX_INPUT_BYTES: usize = csv::MAX_FILE_BYTES as usize;

/// The input as UTF-8 text, refused when larger than `MAX_INPUT_BYTES` or not UTF-8.
///
/// # Errors
/// The input is larger than the cap or is not UTF-8.
pub fn text(input: &[u8]) -> Result<&str> {
    text_capped(input, MAX_INPUT_BYTES)
}

/// `text` with an explicit cap (tests use a small one to check the edge).
///
/// # Errors
/// The input is larger than `cap` or is not UTF-8.
pub fn text_capped(input: &[u8], cap: usize) -> Result<&str> {
    if input.len() > cap {
        return Err(CoreError::TooLarge(format!(
            "{} bytes, the limit is {cap}",
            input.len()
        )));
    }
    std::str::from_utf8(input)
        .map_err(|e| CoreError::Other(format!("not UTF-8 at byte {}", e.valid_up_to())))
}

/// CSV: the number of records of a strict parse (an unbalanced quote is an error).
///
/// # Errors
/// The input is too large, is not UTF-8, or has an unbalanced quote.
pub fn csv(input: &[u8]) -> Result<usize> {
    Ok(csv::parse_records(text(input)?)?.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cap_and_utf8_are_enforced() {
        assert!(text_capped(b"abcd", 3).is_err());
        assert!(text_capped(b"abc", 3).is_ok());
        assert!(text(&[0xff, 0xfe]).is_err());
    }

    #[test]
    fn csv_counts_records_and_refuses_an_open_quote() {
        assert_eq!(csv(b"a,b\n1,2\n").ok(), Some(2));
        assert!(csv(b"a,\"b\n").is_err());
    }
}
