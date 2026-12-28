// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! tool-website-core: the shell of a website kept as a versioned pack of files.
//!
//! A pack is a folder under `shell/<name>/` with a `RELEASE` file that names the pack, its release
//! (`r1`, `r2`, ...), where it came from, and a hash for each file. A site tool pins one pack into
//! its own folder (`pin`); the pin writes a `PROVENANCE` note. A later pin shows what changed and
//! never overwrites a file the site has edited. `capture` keeps a page of a running site on this
//! machine as a fixture; `render` puts the pinned shell on the fixtures and writes a numbered folder
//! to open in a browser. `pins` reads the notes back and says which sites
//! are behind. `diff` compares two folders byte for byte. Per-file hashes are FNV-1a 64, the same as every
//! tool-precedent-* sibling: they catch an accidental edit, they are not a security measure.
//! A pack-level SHA-256 (see `pack::sha256_of`) sits beside them in `RELEASE` and `PROVENANCE`;
//! it is optional, and an older file without it is still read.
//!
//! The pack holds no brand text: a site's colours and wording live in its tokens and data, never
//! here (operator ruling 2026-11-16).
#![forbid(unsafe_code)]
pub mod capture;
pub mod cli;
pub mod diff;
pub mod pack;
pub mod pin;
pub mod pins;
pub mod profile;
pub mod prov;
pub mod release;
pub mod render;
pub mod site;
pub mod tokens;

#[cfg(test)]
#[allow(clippy::missing_panics_doc)]
pub mod testutil {
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[must_use]
    pub fn scratch() -> std::path::PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!(
            "twc-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&d).unwrap();
        d
    }

    pub fn put(d: &std::path::Path, rel: &str, text: &str) {
        let p = d.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }
}
