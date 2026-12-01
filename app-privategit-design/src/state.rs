// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.


use minijinja::Environment;
use moonshot_index::InvertedIndex;
use std::{collections::HashMap, path::PathBuf, sync::Arc};
use tokio::sync::{watch, RwLock};

#[derive(Clone)]
pub struct AppState {
    pub vault: PathBuf,
    pub nav: Arc<HashMap<String, Vec<String>>>,
    #[allow(dead_code)]
    pub tenant: String,
    pub watch_tx: Arc<watch::Sender<()>>,
    pub index: Arc<RwLock<InvertedIndex>>,
    pub edit_token: Arc<String>,
    pub env: Arc<Environment<'static>>,
    pub bundle_mounts: Arc<HashMap<String, PathBuf>>,
    /// `None` = serve from the binary's embedded copy (`embedded::EmbeddedStatic`);
    /// `Some(dir)` = disk override via DESIGN_STATIC_DIR. See config.rs.
    pub static_dir: Option<PathBuf>,
    /// `components/` slugs grouped by recipe.json `category` (generic vs GIS-origin vs
    /// wiki-origin) — precomputed once at startup, same pattern as `nav`.
    pub component_groups: Arc<Vec<(String, Vec<String>)>>,
    /// SEO canonical/OG/JSON-LD/sitemap base origin — see Config::site_origin.
    pub site_origin: Arc<String>,
}
