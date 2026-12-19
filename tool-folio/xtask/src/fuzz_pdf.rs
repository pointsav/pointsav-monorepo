// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! The `pdf` fuzz kind: the mutant is a PDF part. Merging it (twice, as two parts) with
//! `merge_pdfs` must not panic and must give the same answer twice. Half the mutants have their
//! trailer `/ID` recomputed first, so a change that keeps the file length reaches the structure
//! checks behind the strict reader's checksum.

use tool_folio_codec::sha256;
use tool_folio_pdf::{merge_pdfs, MergeOptions, MergePart};

/// Recompute the trailer `/ID` (the first 16 bytes of the SHA-256 of everything before the
/// cross-reference table) of a mutant, where the layout still allows it.
pub(crate) fn repair_id(v: &mut [u8]) {
    let Some(x) = v.windows(6).rposition(|w| w == b"\nxref\n") else {
        return;
    };
    let Some(at) = v.windows(6).rposition(|w| w == b"/ID [<") else {
        return;
    };
    let body_end = x.saturating_add(1);
    let mut hex = Vec::with_capacity(32);
    for b in sha256(v.get(..body_end).unwrap_or(&[])).iter().take(16) {
        hex.extend_from_slice(format!("{b:02X}").as_bytes());
    }
    let first = at.saturating_add(6);
    let second = first.saturating_add(35);
    for start in [first, second] {
        if let Some(slot) = v.get_mut(start..start.saturating_add(32)) {
            slot.copy_from_slice(&hex);
        }
    }
}

/// Run one mutant; a panic here is the gate's failure.
pub(crate) fn exercise(data: &[u8]) {
    let opts = MergeOptions {
        limits: crate::fuzz::tight(),
        ..MergeOptions::default()
    };
    let parts = [
        MergePart {
            title: "One",
            bytes: data,
        },
        MergePart {
            title: "Two",
            bytes: data,
        },
    ];
    let first = merge_pdfs(&parts, &opts);
    let second = merge_pdfs(&parts, &opts);
    assert_eq!(first, second, "merge is not deterministic");
}
