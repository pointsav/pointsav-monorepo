// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.


use crate::i18n::{ChromeStrings, Lang, PageLang};
use minijinja::{context, Environment};
use pulldown_cmark::{html, Options, Parser};

pub fn render_markdown(md: &str) -> String {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    let parser = Parser::new_ext(md, opts);
    let mut out = String::new();
    html::push_html(&mut out, parser);
    out
}

/// Back-matter headings excluded from a working paper's sidebar table of
/// contents — same exclusion list used on the other 2 sites this pattern has
/// already shipped on (home.woodfinegroup.com/home.pointsav.com,
/// bim.woodfinegroup.com).
const WORKING_PAPER_BACK_MATTER_HEADINGS: &[&str] = &[
    "references",
    "contributors",
    "how this paper was produced",
    "disclosures",
    "data and reproducibility",
];

/// A single-pass, github-flavored-style slug: lowercase, non-alphanumerics
/// collapse to a single `-`, no leading/trailing `-`.
fn slugify_heading(text: &str) -> String {
    let mut slug = String::new();
    let mut last_was_dash = true; // suppresses a leading dash
    for c in text.to_lowercase().chars() {
        if c.is_alphanumeric() {
            slug.push(c);
            last_was_dash = false;
        } else if !last_was_dash {
            slug.push('-');
            last_was_dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    slug
}

/// A working paper's rendered body plus the sidebar table of contents
/// extracted from the SAME pass that assigned the heading ids — computing
/// the two separately risks the ids silently desyncing the moment two
/// headings anywhere in the document share text. One pass, one `used`
/// counter, both outputs guaranteed consistent by construction.
pub struct RenderedWorkingPaper {
    pub html: String,
    /// (id, heading text) for every H2, in document order, back-matter
    /// headings excluded — the sidebar TOC's own entries.
    pub toc: Vec<(String, String)>,
}

/// Render a working paper's markdown body with real heading `id`s set
/// **directly on the heading tag itself** (`<h2 id="...">`), not on a nested
/// self-link inside it — see BRIEF-journal-research-rendering.md items 16-17
/// (project-editorial) for the exact failure mode this avoids: a different
/// markdown engine's built-in heading-anchor extension nests the real
/// jump-target id on a zero-width self-link *inside* the heading, so a
/// sticky-header `scroll-margin-top` rule written against the heading itself
/// computes correctly in devtools but is silently inert for every real
/// anchor jump (it took three separate live-review rounds on
/// home.woodfinegroup.com to find that). `pulldown_cmark::Tag::Heading`
/// carries a real `id: Option<CowStr>` field the HTML renderer writes onto
/// the heading element directly — setting it here sidesteps that whole
/// failure class by construction rather than by discipline. Same pattern
/// already shipped on bim.woodfinegroup.com (`app-privategit-bim::content::
/// render_working_paper`), ported here for this crate's pulldown-cmark 0.13.
///
/// Only used for working-paper item pages; `render_markdown` above is
/// untouched and still used for every other content type in this crate.
pub fn render_working_paper(md: &str) -> RenderedWorkingPaper {
    use pulldown_cmark::{Event, HeadingLevel, Tag, TagEnd};

    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    let mut events: Vec<Event> = Parser::new_ext(md, opts).collect();
    let mut used: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
    let mut toc = Vec::new();

    let mut i = 0;
    while i < events.len() {
        let heading_start = match &events[i] {
            Event::Start(Tag::Heading {
                level,
                classes,
                attrs,
                ..
            }) => Some((*level, classes.clone(), attrs.clone())),
            _ => None,
        };
        let Some((level, classes, attrs)) = heading_start else {
            i += 1;
            continue;
        };

        // Collect this heading's plain text by scanning forward to its
        // matching End event — headings are short and never nest, so a
        // linear scan per heading is simple and fast enough here.
        let mut text = String::new();
        let mut j = i + 1;
        while j < events.len() {
            match &events[j] {
                Event::Text(t) | Event::Code(t) => text.push_str(t),
                Event::End(TagEnd::Heading(_)) => break,
                _ => {}
            }
            j += 1;
        }

        let base = slugify_heading(&text);
        let count = used.entry(base.clone()).or_insert(0);
        let slug = if *count == 0 {
            base.clone()
        } else {
            format!("{base}-{count}")
        };
        *count += 1;

        if level == HeadingLevel::H2
            && !WORKING_PAPER_BACK_MATTER_HEADINGS.contains(&text.to_lowercase().as_str())
        {
            toc.push((slug.clone(), text));
        }

        events[i] = Event::Start(Tag::Heading {
            level,
            id: Some(slug.into()),
            classes,
            attrs,
        });
        i += 1;
    }

    let mut html_out = String::new();
    html::push_html(&mut html_out, events.into_iter());
    RenderedWorkingPaper {
        html: html_out,
        toc,
    }
}

/// Sidebar for a working-paper item page: "back to the index" link, a "Top of
/// this paper" entry (targets `#top`, which `shell.html` sets on the page's
/// own `<h1 class="page-title">` — this crate's title lives in shared chrome
/// rather than the paper body, unlike bim/home.*, so the anchor that reveals
/// the title on click is the title element itself, not a separate marker div
/// placed before it), then the paper's own H2 sections in document order.
pub fn render_working_paper_sidebar(toc: &[(String, String)]) -> String {
    fn esc(s: &str) -> String {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    }
    let mut toc_links = String::new();
    for (id, text) in toc {
        // r##"..."## (double-hash), not r#"..."# — the content contains a
        // literal `"#` sequence (`href="#`) which prematurely closes a
        // single-hash raw string. Same fix already shipped on
        // bim.woodfinegroup.com's identical pattern.
        toc_links.push_str(&format!(
            r##"<a href="#{}">{}</a>"##,
            esc(id),
            esc(text)
        ));
    }
    format!(
        r##"<aside class="wp-sidebar no-print"><a class="wp-sidebar__back" href="/working-papers">&larr; Back to Working Papers</a><nav class="wp-toc" aria-label="Sections in this paper"><span class="wp-toc__label">On this page</span><a href="#top">Top of this paper</a>{toc_links}</nav></aside>"##
    )
}

/// The sidebar only exists on component-detail pages (nav/sidebar structural rebuild —
/// the mockup has no sidebar at all on any other page type; see BRIEF Phase 25).
/// Returns an empty string for every non-component route (and `shell.html`'s
/// `{% if nav_html %}` treats empty as "no sidebar at all").
///
/// Reversed 2026-08-04 (operator request, after /tokens shipped its own 2-level
/// tier/group sidebar): Phase 25 (2026-07-15, commit 2bb342173) had deliberately
/// narrowed this to show only the current component's own category, matching a
/// design mockup at the time. Now shows every category always, matching /tokens'
/// pattern -- the two sidebars are meant to read as a considered pair, not
/// independently-shaped variants. `component_groups` already holds the full
/// dataset (`vault::discover_component_groups` runs once at startup over every
/// slug), so this needed no new data-gathering, just less filtering.
pub fn render_nav(
    env: &Environment<'static>,
    component_groups: &[(String, Vec<String>)],
    active_section: &str,
    active_slug: &str,
) -> String {
    if active_section != "components" {
        return String::new();
    }
    #[derive(serde::Serialize)]
    struct NavCategory<'a> {
        heading: &'static str,
        see_also: Option<&'static str>,
        slugs: &'a [String],
    }
    let categories: Vec<NavCategory> = component_groups
        .iter()
        .map(|(label, slugs)| {
            let (heading, see_also) = crate::vault::sidebar_heading_for_group_label(label);
            NavCategory {
                heading,
                see_also,
                slugs,
            }
        })
        .collect();
    env.get_template("nav.html")
        .expect("nav.html missing")
        .render(context! {
            categories => categories,
            active_slug => active_slug,
        })
        .expect("render nav.html failed")
}

/// Tokens-page sidebar (tier -> group links). Deliberately a separate render path from
/// render_nav rather than folding into its `if active_section != "components"` gate --
/// that gate is intentional scope (see render_nav's own doc comment), not a TODO.
pub fn render_nav_tokens(
    env: &Environment<'static>,
    tiers: &[crate::tokens_gallery::TokenTier],
) -> String {
    env.get_template("nav-tokens.html")
        .expect("nav-tokens.html missing")
        .render(context! { tiers => tiers })
        .expect("render nav-tokens.html failed")
}

pub fn render_tab_bar(
    env: &Environment<'static>,
    section: &str,
    slug: &str,
    tabs: &[String],
    active_tab: &str,
) -> String {
    env.get_template("tab_bar.html")
        .expect("tab_bar.html missing")
        .render(context! {
            section => section,
            slug => slug,
            tabs => tabs,
            active_tab => active_tab,
        })
        .expect("render tab_bar.html failed")
}

/// Generic, site-level description used as the floor for og:description/meta
/// description on pages without a more specific one. Grounded, not invented: no
/// per-page description field exists anywhere in the real vault content (checked
/// directly — the only frontmatter-shaped match across the whole vault was a
/// body-text false positive, not a real field), so callers pass an explicit,
/// per-route description rather than relying on template-side fallback logic.
pub const SITE_DESCRIPTION: &str = "PointSav design system — tokens, components, and research documentation covering visual language and UI primitives.";

#[allow(clippy::too_many_arguments)]
pub fn shell(
    env: &Environment<'static>,
    vault: &std::path::Path,
    component_groups: &[(String, Vec<String>)],
    site_origin: &str,
    title: &str,
    description: &str,
    path: &str,
    page_lang: &PageLang,
    nav_html: &str,
    tab_bar: &str,
    page_title: &str,
    content: &str,
) -> String {
    let chrome = ChromeStrings::for_lang(page_lang.lang);
    // Real, live-computed counts for the footer identity plate — never hardcoded (this
    // initiative's own locked rule: every number on the site must be real, not
    // illustrative). Token count sums every tier's flattened entries the gallery itself
    // renders; component count sums every category group's slugs.
    let total_tokens: usize = crate::tokens_gallery::load_and_flatten(vault)
        .iter()
        .map(|tier| tier.groups.iter().map(|g| g.entries.len()).sum::<usize>())
        .sum();
    let total_components: usize = component_groups.iter().map(|(_, slugs)| slugs.len()).sum();
    let lang_code = page_lang.lang.code();
    // Toggle points at THIS page's counterpart in the other language; empty when no
    // counterpart exists yet, so shell() never links to a page that isn't real.
    let toggle_href = match page_lang.lang {
        Lang::Es => page_lang.alt_en_path.clone(),
        Lang::En => page_lang.alt_es_path.clone(),
    };
    let footer_html = env
        .get_template("footer.html")
        .expect("footer.html missing")
        .render(context! {
            version => env!("CARGO_PKG_VERSION"),
            site_label => chrome.footer_site_label,
            canonical_title => chrome.footer_canonical_title,
            overview => chrome.footer_overview,
            components => chrome.footer_components,
            tokens => chrome.footer_tokens,
            guidelines => chrome.footer_guidelines,
            elements => chrome.nav_elements,
            paper => chrome.footer_paper,
            writing => chrome.footer_writing,
            bundles => chrome.footer_bundles,
            adoption => chrome.footer_adoption,
            get_started => chrome.footer_get_started,
            knowledge_platform => chrome.nav_knowledge_platform,
            org_charts => chrome.nav_org_charts,
            releases => chrome.nav_releases,
            extensions => chrome.nav_extensions,
            working_papers => chrome.nav_working_papers,
            machine_surface_title => chrome.footer_machine_surface_title,
            family_prefix => chrome.footer_family_prefix,
            copyright => chrome.footer_copyright,
            live => chrome.footer_live,
            powered_by => chrome.footer_powered_by,
            total_tokens => total_tokens,
            total_components => total_components,
            identity_tagline => chrome.footer_identity_tagline,
            identity_standards => chrome.footer_identity_standards,
            identity_license => chrome.footer_identity_license,
            identity_source_label => chrome.footer_identity_source_label,
            network_title => chrome.footer_network_title,
            network_pointsav => chrome.footer_network_pointsav,
            network_documentation => chrome.footer_network_documentation,
            network_software => chrome.footer_network_software,
            network_woodfine => chrome.footer_network_woodfine,
            locations => chrome.footer_locations,
            trademark => chrome.footer_trademark,
            disclosure_notice => chrome.footer_disclosure_notice,
            disclosure_summary => chrome.disclosure_summary,
            disclosure_label => chrome.disclosure_label,
            disclosure_body => chrome.disclosure_body,
        })
        .expect("render footer.html failed");
    // Built server-side with real JSON string escaping and inserted via `| safe` in the
    // template — letting minijinja's HTML auto-escape touch this would corrupt the `url`
    // field (it HTML-entity-escapes `/` to `&#x2f;`, which is harmless inside an HTML
    // attribute but is literal, un-decoded garbage inside a <script> block, breaking the
    // URL for any JSON-LD consumer). Confirmed by direct curl against a local test
    // instance before landing this fix.
    let json_ld = serde_json::json!({
        "@context": "https://schema.org",
        "@type": "SoftwareApplication",
        "name": "PointSav Design System",
        "applicationCategory": "DesignSystem",
        "url": format!("{site_origin}{path}"),
        "provider": {"@type": "Organization", "@id": "https://pointsav.com/#organization"},
    })
    .to_string();
    env.get_template("shell.html")
        .expect("shell.html missing")
        .render(context! {
            title => title,
            description => description,
            path => path,
            site_origin => site_origin,
            json_ld => json_ld,
            lang => lang_code,
            alt_en_path => page_lang.alt_en_path,
            alt_es_path => page_lang.alt_es_path,
            toggle_href => toggle_href,
            toggle_label => chrome.lang_switch_label,
            skip_to_content => chrome.skip_to_content,
            search_placeholder => chrome.search_placeholder,
            search_aria_label => chrome.search_aria_label,
            theme_toggle_aria_label => chrome.theme_toggle_aria_label,
            nav_toggle_aria_label => chrome.nav_toggle_aria_label,
            nav_tokens => chrome.nav_tokens,
            nav_components => chrome.nav_components,
            nav_guidelines => chrome.nav_guidelines,
            nav_accessibility => chrome.nav_accessibility,
            nav_elements => chrome.nav_elements,
            nav_writing => chrome.nav_writing,
            nav_paper => chrome.nav_paper,
            nav_agents => chrome.nav_agents,
            nav_adoption => chrome.nav_adoption,
            nav_product_lines => chrome.nav_product_lines,
            nav_knowledge_platform => chrome.nav_knowledge_platform,
            nav_org_charts => chrome.nav_org_charts,
            nav_more => chrome.nav_more,
            nav_releases => chrome.nav_releases,
            nav_extensions => chrome.nav_extensions,
            nav_working_papers => chrome.nav_working_papers,
            nav_html => nav_html,
            tab_bar => tab_bar,
            page_title => page_title,
            content => content,
            footer_html => footer_html,
        })
        .expect("render shell.html failed")
}

#[cfg(test)]
mod working_paper_tests {
    use super::*;

    #[test]
    fn heading_id_is_set_on_the_heading_tag_itself_not_a_nested_anchor() {
        let md = "## The Thesis\n\nSome body text.\n";
        let rendered = render_working_paper(md);
        assert!(
            rendered.html.contains(r#"<h2 id="the-thesis">"#),
            "expected id directly on the h2 tag, got: {}",
            rendered.html
        );
        assert!(
            !rendered.html.contains("class=\"anchor\""),
            "no nested self-link anchor should exist at all"
        );
    }

    #[test]
    fn toc_includes_h2_only_excludes_back_matter_in_document_order() {
        let md = "\
# Title\n\n\
## The Thesis\n\nBody.\n\n\
### A subsection\n\nMore body.\n\n\
## What This Changes\n\nBody.\n\n\
## References\n\nSome refs.\n\n\
## Contributors\n\nPrepared by Woodfine Management Corp.\n\
";
        let rendered = render_working_paper(md);
        assert_eq!(
            rendered.toc,
            vec![
                ("the-thesis".to_string(), "The Thesis".to_string()),
                (
                    "what-this-changes".to_string(),
                    "What This Changes".to_string()
                ),
            ]
        );
    }

    #[test]
    fn duplicate_heading_text_gets_anchorizer_style_suffixes() {
        let md = "## Overview\n\nA.\n\n## Overview\n\nB.\n";
        let rendered = render_working_paper(md);
        assert_eq!(
            rendered.toc,
            vec![
                ("overview".to_string(), "Overview".to_string()),
                ("overview-1".to_string(), "Overview".to_string()),
            ]
        );
        assert!(rendered.html.contains(r#"<h2 id="overview">"#));
        assert!(rendered.html.contains(r#"<h2 id="overview-1">"#));
    }

    #[test]
    fn plain_render_markdown_is_unaffected_no_ids_added() {
        let out = render_markdown("## A Heading\n");
        assert!(!out.contains("id="));
    }

    /// Real regression guard for the raw-string-delimiter bug found and fixed
    /// 2026-09-23: `r#"..."#` prematurely closes on a literal `"#` inside the
    /// content (`href="#..."` contains exactly that sequence). Confirms the
    /// sidebar actually renders complete, well-formed anchor tags rather than
    /// truncated/garbled markup — this specific defect was a *compile* error
    /// (caught by `cargo build`, not by any runtime test), but this test
    /// still documents the expected shape so a future edit can't reintroduce
    /// a subtler version of the same class of bug silently.
    #[test]
    fn sidebar_renders_well_formed_anchor_tags() {
        let toc = vec![("the-thesis".to_string(), "The Thesis".to_string())];
        let sidebar = render_working_paper_sidebar(&toc);
        assert!(sidebar.contains(r##"<a href="#the-thesis">The Thesis</a>"##));
        assert!(sidebar.contains(r##"<a href="#top">Top of this paper</a>"##));
        assert!(sidebar.contains(r#"<a class="wp-sidebar__back" href="/working-papers">"#));
    }
}
