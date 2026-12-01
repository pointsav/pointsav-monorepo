// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

use rust_embed::RustEmbed;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;

/// Compiled-in copy of `templates/` — the default template source. A
/// `DESIGN_TEMPLATES_DIR` override still reads from disk instead (see `config.rs`).
#[derive(RustEmbed)]
#[folder = "templates/"]
pub struct EmbeddedTemplates;

/// Compiled-in copy of `static/` — the default static-asset source. A
/// `DESIGN_STATIC_DIR` override still reads from disk instead (see `config.rs`).
#[derive(RustEmbed)]
#[folder = "static/"]
pub struct EmbeddedStatic;

/// Versioned URL for a static asset, e.g. `/static/portal.css?v=a1b2c3d4`.
///
/// Same fleet-wide fix already shipped for `app-mediakit-marketing-2` and
/// `app-orchestration-gis` (2026-09-22, NEXT.md) — the shared nginx snippet in
/// front of every site sends `Cache-Control: public, max-age=31536000,
/// immutable` on plain unversioned `/static/*` paths, so any visitor whose
/// browser cached a file before a deploy stays stuck on the stale copy for up
/// to a year. The fix: bake the asset's actual content into the query string
/// every `<link>`/`<script>` tag uses, so a deploy that changes the content
/// changes the URL, and the browser fetches fresh.
///
/// **Deliberately NOT just `EmbeddedStatic`'s free compile-time sha256, unlike
/// the marketing/gis reference implementations.** This crate's `/static/*`
/// route serves from `DESIGN_STATIC_DIR` on disk when that env var is set
/// (`routes/mod.rs`) — which is the actual production path: `push-to-prod.sh`
/// syncs templates/static to disk independently of the binary, so a
/// CSS-only deploy (routine here — tonight's two design.pointsav.com fixes
/// were both exactly this) changes what's served without changing the
/// embedded bytes at all. Hashing the embedded copy in that case would bake
/// in a URL that never changes across a real content update — silently
/// defeating the whole fix for this crate's actual deploy model. Reads
/// whichever source `routes/mod.rs` would actually serve for this path.
///
/// Not a cryptographic hash — a cache-buster only needs to change when
/// content changes, not resist collision attacks — so `DefaultHasher` on the
/// disk-read bytes avoids pulling in a new dependency; the embedded-fallback
/// path still uses rust-embed's own free compile-time sha256 (already
/// computed, no reason not to use it there). Falls back to the bare,
/// unversioned path if the asset can't be found (should not happen for any
/// path this is called with — a missing asset is a build/deploy error, not a
/// runtime one).
pub fn asset_url(path: &str, static_dir: Option<&Path>) -> String {
    let hash_hex = match static_dir {
        Some(dir) => std::fs::read(dir.join(path)).ok().map(|bytes| {
            let mut hasher = DefaultHasher::new();
            bytes.hash(&mut hasher);
            format!("{:08x}", hasher.finish() as u32)
        }),
        None => EmbeddedStatic::get(path).map(|file| {
            file.metadata
                .sha256_hash()
                .iter()
                .take(4)
                .map(|b| format!("{b:02x}"))
                .collect()
        }),
    };
    match hash_hex {
        Some(v) => format!("/static/{path}?v={v}"),
        None => format!("/static/{path}"),
    }
}

#[cfg(test)]
mod asset_url_tests {
    use super::*;

    #[test]
    fn embedded_known_asset_gets_a_versioned_url() {
        // portal.css is a real file under static/ (compiled in via EmbeddedStatic).
        let url = asset_url("portal.css", None);
        assert!(
            url.starts_with("/static/portal.css?v="),
            "expected a versioned URL, got {url}"
        );
        let v = url.strip_prefix("/static/portal.css?v=").unwrap();
        assert_eq!(v.len(), 8, "expected 8 hex chars (4 bytes), got {v:?}");
        assert!(v.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn embedded_missing_asset_falls_back_to_bare_path() {
        let url = asset_url("this-file-does-not-exist.css", None);
        assert_eq!(url, "/static/this-file-does-not-exist.css");
    }

    #[test]
    fn disk_override_hash_changes_when_content_changes() {
        // The actual bug this fix closes: a CSS-only deploy (routine for this
        // crate, via DESIGN_STATIC_DIR) must produce a different URL, not the
        // same one every time regardless of content.
        let dir = std::env::temp_dir().join(format!(
            "app-privategit-design-asset-url-test-{}-{}",
            std::process::id(),
            "disk_override_hash_changes_when_content_changes"
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file_path = dir.join("probe.css");

        std::fs::write(&file_path, b"body { color: red; }").unwrap();
        let url_before = asset_url("probe.css", Some(&dir));

        std::fs::write(&file_path, b"body { color: blue; }").unwrap();
        let url_after = asset_url("probe.css", Some(&dir));

        std::fs::remove_dir_all(&dir).unwrap();

        assert_ne!(
            url_before, url_after,
            "changing the file's content must change its versioned URL"
        );
        assert!(url_before.starts_with("/static/probe.css?v="));
        assert!(url_after.starts_with("/static/probe.css?v="));
    }

    #[test]
    fn disk_override_missing_asset_falls_back_to_bare_path() {
        let dir = std::env::temp_dir().join(format!(
            "app-privategit-design-asset-url-test-{}-{}",
            std::process::id(),
            "disk_override_missing_asset_falls_back_to_bare_path"
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let url = asset_url("this-file-does-not-exist.css", Some(&dir));

        std::fs::remove_dir_all(&dir).unwrap();

        assert_eq!(url, "/static/this-file-does-not-exist.css");
    }
}
