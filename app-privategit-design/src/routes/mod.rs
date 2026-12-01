// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.


pub mod browse;
pub mod bundle;
pub mod edit;
pub mod search;
pub mod seo;
pub mod sse;

use crate::embedded::EmbeddedStatic;
use crate::state::AppState;
use axum::{
    extract::Path,
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Router,
};
use tower_http::services::ServeDir;

pub fn build_router(state: AppState) -> Router {
    let static_dir = state.static_dir.clone();

    let router = Router::new()
        .route("/healthz", get(healthz))
        .route("/robots.txt", get(seo::robots_txt))
        .route("/sitemap.xml", get(seo::sitemap_xml))
        .route("/llms.txt", get(seo::llms_txt))
        .route("/", get(browse::index))
        .route("/es", get(browse::index_es))
        .route("/tokens", get(browse::tokens_gallery_page))
        // "Foundations" is the v3 redesign's decided replacement vocabulary for
        // "Tokens" (BRIEF-design-pointsav-v3-ground-up-rethink.md, Phase 1 result) --
        // added 2026-08-02 as a real, working alias to the same handler so the
        // refreshed mockups' "Browse the tokens" CTA resolves to something real.
        // Deliberately NOT yet a full IA rename: /tokens stays live and is still
        // what every existing nav label, sitemap entry, and llms.txt line points at.
        // Full vocabulary migration (renaming the nav label, updating sitemap/
        // llms.txt generation, and the homepage copy rewrite to match) is scoped as
        // its own follow-up -- see NEXT.md.
        .route("/foundations", get(browse::tokens_gallery_page))
        // Phase 8 IA follow-up (2026-09-23, NEXT.md "Remaining follow-up work" items
        // 1/4): clean top-level URLs for content that already lives at a nested vault
        // path (/paper/paper/overview etc.) — same low-risk alias pattern as
        // /foundations above. See browse::{paper,writing,releases,install,agents}_redirect
        // doc comments for the full rationale.
        .route("/paper", get(browse::paper_redirect))
        .route("/writing", get(browse::writing_redirect))
        .route("/releases", get(browse::releases_redirect))
        .route("/install", get(browse::install_redirect))
        .route("/agents", get(browse::agents_redirect))
        // "Running at PointSav" (mockup: extensions.html) — deliberately aliased to the
        // existing, real adoption_page rather than a new bespoke page: both answer the
        // same real question ("which internal product lines draw components from this
        // registry, and which ones"), and adoption_page's data is already genuinely
        // live (component_groups, derived from each component's own recipe.json
        // category field). The mockup's richer "Running at PointSav" treatment (teal
        // accent, per-extension token counts, adoption-path narrative) is a real,
        // larger design pass tracked as a follow-up, not faked here — see NEXT.md.
        .route("/extensions", get(browse::adoption_page))
        .route("/tokens.json", get(bundle::tokens_json_redirect))
        .route("/adoption", get(browse::adoption_page))
        .route("/working-papers", get(browse::working_papers_index))
        .route("/elements/:slug/download", get(browse::bundle_download))
        .route(
            "/components/:slug/recipe.json",
            get(browse::component_recipe),
        )
        .route("/:section/:slug", get(browse::item_redirect))
        .route("/:section/:slug/:tab", get(browse::item_tab))
        .route("/tokens/search", get(search::token_search))
        .route("/bundles/:name", get(bundle::list))
        .route("/bundles/:name/download", get(bundle::download))
        .route("/bundles/:name/:filename", get(bundle::file))
        .route("/sidebar/sse", get(sse::sidebar_sse))
        .route("/vault/:section/:slug/:tab/raw", get(edit::get_raw))
        .route("/vault/:section/:slug/:tab", put(edit::put_save))
        .route("/mcp", post(crate::mcp::mcp_handler));

    let router = match static_dir {
        Some(dir) => router.nest_service("/static", ServeDir::new(dir)),
        None => router.route("/static/*path", get(serve_embedded_static)),
    };

    router.with_state(state)
}

async fn healthz() -> &'static str {
    "ok"
}

/// Serves `/static/*` from the binary's embedded copy when no `DESIGN_STATIC_DIR`
/// disk override is configured — see `state::AppState::static_dir`.
async fn serve_embedded_static(Path(path): Path<String>) -> Response {
    match EmbeddedStatic::get(&path) {
        Some(file) => {
            let mime = mime_guess::from_path(&path).first_or_octet_stream();
            (
                [(header::CONTENT_TYPE, mime.as_ref().to_string())],
                file.data.into_owned(),
            )
                .into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}
