// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! tool-flatfile-core: the one zero-dependency bottom of the flat-file tools.
//! Error, strict CSV, spans, the file tree, the walk, a std-only SHA-256, and the size cap and
//! UTF-8 check every decoder entry point shares. It reads and writes plain files and nothing else.
#![forbid(unsafe_code)]
pub mod csv;
pub mod error;
pub mod fuzz;
pub mod sha256;
pub mod span;
pub mod tree;
pub mod walk;

#[cfg(kani)]
mod kani_proofs;
