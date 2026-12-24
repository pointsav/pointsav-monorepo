// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! tool-precedent-code: a reader of Rust source for the precedent line. The reports (`items`, `copies`,
//! `review`, `rows check`, `fresh`) only read. `rows commit` writes approved row files and `run` runs one
//! fixed `cargo` command and writes a run record; both only when a person runs them.
#![forbid(unsafe_code)]
pub mod cli;
pub mod copies;
pub mod items;
pub mod mask;
pub mod near;
pub mod report;
pub mod review;
pub mod rows;
pub mod rowscmd;
pub mod runcmd;
pub mod runs;
pub use tool_flatfile_core::sha256;
pub mod treescan;
