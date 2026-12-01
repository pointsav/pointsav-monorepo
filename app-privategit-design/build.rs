// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Generates `static/tokens.css` from `tokens/vault-source.css` (a vendored,
//! value-confirmed copy of pointsav-design-system's DTCG vault export) plus
//! `static/theme-local-overrides.css` (this app's own hand-maintained token
//! layer). Runs on every `cargo build`; `rust_embed`'s `#[folder = "static/"]`
//! (src/embedded.rs) reads the directory at compile time, after build.rs has
//! run, so the freshly generated file is what gets embedded.
//!
//! Mirrors app-mediakit-knowledge/build.rs's generated-file architecture.
//! Differs in one respect: that crate's build.rs parses a DTCG JSON source
//! and resolves `{alias}` references itself. This crate's two source files
//! are already fully-resolved CSS (the vault's own generator already did
//! that resolution when producing dtcg-vault/exports/tokens.css, and
//! tokens/vault-source.css is a vendored copy of the relevant subset of it —
//! see that file's own header for why vendored rather than read live at
//! build time), so this build.rs only needs to concatenate.
//!
//! Fix for the 3x-repeated hand-reconciliation drift (2026-04-28, 2026-07-03,
//! flagged again 2026-08-22/24) — see static/theme-local-overrides.css's own
//! header for the full account of what's now generated vs. what remains a
//! deliberately un-migrated, flagged local value.

use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=tokens/vault-source.css");
    println!("cargo:rerun-if-changed=static/theme-local-overrides.css");

    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR set");
    let vault_source_path = Path::new(&manifest_dir).join("tokens/vault-source.css");
    let overrides_path = Path::new(&manifest_dir).join("static/theme-local-overrides.css");
    let out_path = Path::new(&manifest_dir).join("static/tokens.css");

    let vault_source = std::fs::read_to_string(&vault_source_path)
        .unwrap_or_else(|e| panic!("reading {}: {e}", vault_source_path.display()));
    let overrides = std::fs::read_to_string(&overrides_path)
        .unwrap_or_else(|e| panic!("reading {}: {e}", overrides_path.display()));

    let generated = format!(
        "/*\n * SPDX-License-Identifier: Apache-2.0\n * SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.\n *\n * GENERATED FILE — do not edit directly. Produced by build.rs from\n * tokens/vault-source.css (vendored vault export) + static/theme-local-overrides.css\n * (this app's own hand-maintained layer, appended verbatim below). Edit those two\n * files, not this one — this one is overwritten on every `cargo build`.\n */\n\n{vault_source}\n{overrides}"
    );

    std::fs::write(&out_path, generated)
        .unwrap_or_else(|e| panic!("writing {}: {e}", out_path.display()));
}
