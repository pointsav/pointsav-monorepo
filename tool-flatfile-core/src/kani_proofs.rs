// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//
// Bounded Kani proofs for `span`. Built only under `cargo kani`. Bounds are stated
// on each harness. Nothing is proved beyond them.

use crate::error::CoreError;
use crate::span::{apply_edit, remap_span, Edit, Span};

/// A source of 0 to 3 arbitrary bytes that is valid UTF-8 (so multi-byte characters are covered).
fn any_source(buf: &[u8; 3], len: usize) -> Option<&str> {
    core::str::from_utf8(&buf[..len]).ok()
}

/// Property: for any source of up to 3 bytes (valid UTF-8), any `start` and `end` (any usize) and
/// any replacement from {"", "x", "yz"}, `apply_edit` never panics; and
///   - it returns Ok exactly when start <= end <= len and both are character boundaries;
///   - when Ok, the result length is len - (end - start) + replacement.len(), the result begins
///     with source[..start] and ends with source[end..].
#[kani::proof]
#[kani::unwind(8)]
fn apply_edit_length_and_validity() {
    let buf: [u8; 3] = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= 3);
    let Some(src) = any_source(&buf, len) else {
        return;
    };
    let k: usize = kani::any();
    kani::assume(k < 3);
    let rep = ["", "x", "yz"][k];
    let start: usize = kani::any();
    let end: usize = kani::any();
    let edit = Edit::new(Span::new(start, end), rep);
    let valid = start <= end
        && end <= src.len()
        && src.is_char_boundary(start)
        && src.is_char_boundary(end);
    match apply_edit(src, &edit) {
        Ok(out) => {
            assert!(valid);
            assert!(out.len() == src.len() - (end - start) + rep.len());
            assert!(out.as_bytes().starts_with(&src.as_bytes()[..start]));
            assert!(out.as_bytes().ends_with(&src.as_bytes()[end..]));
        }
        Err(e) => {
            assert!(!valid);
            assert!(matches!(
                e,
                CoreError::OutOfRange { .. } | CoreError::NotCharBoundary(_)
            ));
        }
    }
}

/// Property: `remap_span` never panics for spans and edits with offsets up to 64 (small values
/// keep the checking fast; the code uses saturating arithmetic for larger ones). An unchanged or
/// shifted span keeps its length.
#[kani::proof]
#[kani::unwind(4)]
fn remap_span_keeps_length() {
    let (a, b, c, d): (usize, usize, usize, usize) =
        (kani::any(), kani::any(), kani::any(), kani::any());
    kani::assume(a <= 64 && b <= 64 && c <= 64 && d <= 64 && a <= b && c <= d);
    let k: usize = kani::any();
    kani::assume(k < 3);
    let rep = ["", "x", "yz"][k];
    let span = Span::new(a, b);
    let edit = Edit::new(Span::new(c, d), rep);
    if let Some(m) = remap_span(span, &edit) {
        assert!(m.len() == span.len());
    }
}
