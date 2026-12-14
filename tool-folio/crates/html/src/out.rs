// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! A bounded output buffer: every write checks the size cap, so the string the renderer returns
//! (and the body buffer it is built from) never passes the configured limit. The transient peak
//! can be a small multiple of the cap: escaping copies each piece, and the body is held in one
//! buffer while the head is built and the two are joined into a second.

use tool_folio_core::{FolioError, Result};

/// A string with a hard size cap.
pub(crate) struct Out {
    buf: String,
    cap: usize,
}

impl Out {
    /// An empty buffer that refuses to grow past `cap` bytes.
    pub(crate) fn new(cap: usize) -> Self {
        Self {
            buf: String::new(),
            cap,
        }
    }

    /// Check that `extra` more bytes fit, without writing.
    pub(crate) fn room(&self, extra: usize) -> Result<()> {
        match self.buf.len().checked_add(extra) {
            Some(n) if n <= self.cap => Ok(()),
            _ => Err(FolioError::Limit("html output bytes")),
        }
    }

    /// Append `s`.
    ///
    /// # Errors
    /// `Limit` when the cap would be exceeded.
    pub(crate) fn put(&mut self, s: &str) -> Result<()> {
        self.room(s.len())?;
        self.buf.push_str(s);
        Ok(())
    }

    /// The text written so far.
    pub(crate) fn as_str(&self) -> &str {
        &self.buf
    }

    /// The finished text.
    pub(crate) fn into_string(self) -> String {
        self.buf
    }
}

#[cfg(test)]
mod tests {
    use super::Out;
    use tool_folio_core::FolioError;

    // REQ: FOLIO-REQ-102
    #[test]
    fn the_cap_is_exact() {
        let mut o = Out::new(4);
        assert!(o.put("abcd").is_ok());
        assert_eq!(o.put("e"), Err(FolioError::Limit("html output bytes")));
        assert_eq!(o.as_str(), "abcd");
        assert_eq!(
            o.room(usize::MAX),
            Err(FolioError::Limit("html output bytes"))
        );
    }
}
