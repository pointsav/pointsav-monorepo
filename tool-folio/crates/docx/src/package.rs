// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Fixed package parts: content types, relationships, styles and document properties.

use crate::ctx::{style_id_with, Ctx, Media, Part};
use crate::direct::lang;
use crate::format::{font_name, half_points, hex, para_props, rfonts, run_props, twips};
use crate::options::{check_name, check_name_text, is_builtin_name};
use crate::xml::{escape_attr_into, escape_into};
use core::fmt::Write;
use tool_folio_core::{FolioError, Result};
use tool_folio_ir::{ImageFormat, Meta};
use tool_folio_layout::Family;

pub(crate) const DECL: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
pub(crate) const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub(crate) const NS_W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const NS_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const REL_DOC: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";
const REL_STYLES: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles";
const REL_CORE: &str =
    "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties";

pub(crate) fn content_types(
    parts: &[Part],
    media: &[Media],
    numbering: bool,
    settings: bool,
) -> String {
    let mut extra = String::new();
    // A default content type for each image extension the document uses (png before jpeg).
    let mut defaults = String::new();
    for (ext, kind, format) in [
        ("png", "image/png", ImageFormat::Png),
        ("jpeg", "image/jpeg", ImageFormat::Jpeg),
    ] {
        if media.iter().any(|m| m.format == format) {
            write!(
                defaults,
                "<Default Extension=\"{ext}\" ContentType=\"{kind}\"/>"
            )
            .ok();
        }
    }
    if settings {
        extra.push_str("<Override PartName=\"/word/settings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml\"/>");
    }
    if numbering {
        extra.push_str("<Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/>");
    }
    for p in parts {
        let kind = if p.footer { "footer" } else { "header" };
        write!(extra, "<Override PartName=\"/{}\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml\"/>", p.name).ok();
    }
    format!(
        "{DECL}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
{defaults}\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
<Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>\
{extra}</Types>"
    )
}

pub(crate) fn root_rels() -> String {
    format!(
        "{DECL}<Relationships xmlns=\"{NS_REL}\">\
<Relationship Id=\"rId1\" Type=\"{REL_DOC}\" Target=\"word/document.xml\"/>\
<Relationship Id=\"rId2\" Type=\"{REL_CORE}\" Target=\"docProps/core.xml\"/>\
</Relationships>"
    )
}

pub(crate) fn document_rels(cx: &Ctx, numbering: bool, settings: bool) -> Result<String> {
    let (links, parts) = (&cx.links, &cx.parts);
    let mut s = format!(
        "{DECL}<Relationships xmlns=\"{NS_REL}\"><Relationship Id=\"rId1\" Type=\"{REL_STYLES}\" Target=\"styles.xml\"/>"
    );
    for (i, t) in links.iter().enumerate() {
        write!(
            s,
            "<Relationship Id=\"rId{}\" Type=\"{NS_R}/hyperlink\" Target=\"",
            i.saturating_add(2)
        )
        .ok();
        escape_attr_into(&mut s, t)?;
        s.push_str("\" TargetMode=\"External\"/>");
    }
    if settings {
        write!(
            s,
            "<Relationship Id=\"rIdS\" Type=\"{NS_R}/settings\" Target=\"settings.xml\"/>"
        )
        .ok();
    }
    if numbering {
        write!(
            s,
            "<Relationship Id=\"rIdN\" Type=\"{NS_R}/numbering\" Target=\"numbering.xml\"/>"
        )
        .ok();
    }
    for p in parts {
        let kind = if p.footer { "footer" } else { "header" };
        let file = p.name.strip_prefix("word/").unwrap_or(&p.name);
        write!(
            s,
            "<Relationship Id=\"{}\" Type=\"{NS_R}/{kind}\" Target=\"{file}\"/>",
            p.rel_id
        )
        .ok();
    }
    for (i, m) in cx.media.iter().enumerate() {
        let file = m.name.strip_prefix("word/").unwrap_or(&m.name);
        write!(
            s,
            "<Relationship Id=\"{}\" Type=\"{NS_R}/image\" Target=\"{file}\"/>",
            Media::rel_id(i)
        )
        .ok();
    }
    s.push_str("</Relationships>");
    Ok(s)
}

/// Default styles: one paragraph default, `Normal`, and the heading styles 1 to 6, and a style for
/// every role the document uses. With a theme the document defaults take its body size and family,
/// the heading styles its sizes and spacing, and a role style its formatting; without one the role
/// styles are empty.
pub(crate) fn styles(cx: &Ctx) -> Result<String> {
    let theme = cx.theme.as_ref();
    let lang = lang(cx);
    let mut s = format!("{DECL}<w:styles xmlns:w=\"{NS_W}\">");
    s.push_str("<w:docDefaults><w:rPrDefault><w:rPr>");
    match theme {
        Some(t) => {
            match (t.body_family, t.sans_font.as_deref()) {
                (Family::Serif, _) => s.push_str(&rfonts(font_name(Family::Serif))),
                // A sans body names no font (the reader's default stays) unless the theme names its sans face.
                (Family::Sans, Some(n)) => s.push_str(&rfonts(n)),
                (Family::Sans, None) => {}
            }
            write!(s, "<w:sz w:val=\"{}\"/>", half_points(t.body_size)?).ok();
        }
        None => s.push_str("<w:sz w:val=\"22\"/>"),
    }
    write!(s, "{lang}</w:rPr></w:rPrDefault></w:docDefaults>").ok();
    if lang.is_empty() {
        s.push_str("<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style>");
    } else {
        write!(s, "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:rPr>{lang}</w:rPr></w:style>").ok();
    }
    // Role style names never take a name Word or this writer already gives a style.
    let mut names: Vec<String> = vec!["normal".to_string()];
    if cx.opts.ts_only {
        own_builtin_styles(&mut s, cx, &mut names)?;
    } else {
        builtin_styles(&mut s, cx, &lang)?;
        for n in 1..=6 {
            names.push(format!("heading {n}"));
        }
        names.push("list paragraph".to_string());
        names.push("hyperlink".to_string());
    }
    for r in &cx.para_roles {
        role_style(&mut s, ("paragraph", r), cx, &mut names)?;
    }
    for r in &cx.char_roles {
        role_style(&mut s, ("character", r), cx, &mut names)?;
    }
    s.push_str("</w:styles>");
    Ok(s)
}

/// Word's built-in styles the writer has always written: headings 1 to 6, `List Paragraph`
/// and `Hyperlink`, each with the document language when it is written.
fn builtin_styles(s: &mut String, cx: &Ctx, lang: &str) -> Result<()> {
    for outline in 0..6_u8 {
        let level = outline.saturating_add(1);
        let names = (format!("Heading{level}"), format!("heading {level}"));
        heading_style(s, outline, &names, cx)?;
    }
    let list_lang = if lang.is_empty() {
        String::new()
    } else {
        format!("<w:rPr>{lang}</w:rPr>")
    };
    write!(s, "<w:style w:type=\"paragraph\" w:styleId=\"ListParagraph\"><w:name w:val=\"List Paragraph\"/><w:basedOn w:val=\"Normal\"/><w:pPr><w:ind w:left=\"720\"/></w:pPr>{list_lang}</w:style>").ok();
    write!(s, "<w:style w:type=\"character\" w:styleId=\"Hyperlink\"><w:name w:val=\"Hyperlink\"/><w:rPr><w:color w:val=\"0563C1\"/><w:u w:val=\"single\"/>{lang}</w:rPr></w:style>").ok();
    Ok(())
}

/// With `ts_only`: the prefixed styles of the heading levels, the list items and the links the
/// document uses, and nothing else; their names are reserved in `names` before the roles'.
fn own_builtin_styles(s: &mut String, cx: &Ctx, names: &mut Vec<String>) -> Result<()> {
    let prefix = &cx.opts.prefix;
    for outline in 0..6_u8 {
        if cx.heading_levels & 1_u8.checked_shl(u32::from(outline)).unwrap_or(0) == 0 {
            continue;
        }
        let level = outline.saturating_add(1);
        let name = unique(names, &format!("{prefix}Heading {level}"), true)?;
        heading_style(s, outline, &(cx.heading_id(level), name), cx)?;
    }
    let lang = lang(cx);
    if cx.used_list {
        let name = unique(names, &format!("{prefix}List Paragraph"), true)?;
        write!(
            s,
            "<w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"{}\"><w:name w:val=\"",
            cx.list_id()
        )
        .ok();
        escape_attr_into(s, &name)?;
        s.push_str("\"/><w:basedOn w:val=\"Normal\"/><w:pPr><w:ind w:left=\"720\"/></w:pPr>");
        if !lang.is_empty() {
            write!(s, "<w:rPr>{lang}</w:rPr>").ok();
        }
        s.push_str("</w:style>");
    }
    if cx.used_link {
        let name = unique(names, &format!("{prefix}Hyperlink"), true)?;
        let ink = cx
            .theme
            .as_ref()
            .map_or_else(|| "0563C1".to_string(), |t| hex(t.link_ink));
        write!(
            s,
            "<w:style w:type=\"character\" w:customStyle=\"1\" w:styleId=\"{}\"><w:name w:val=\"",
            cx.link_style_id()
        )
        .ok();
        escape_attr_into(s, &name)?;
        write!(
            s,
            "\"/><w:rPr><w:color w:val=\"{ink}\"/><w:u w:val=\"single\"/>{lang}</w:rPr></w:style>"
        )
        .ok();
    }
    Ok(())
}

/// `base`, or `base (n)` for the first `n` from 2 whose name differs from every name in `names`
/// without regard to case (Word compares style names so), which is then reserved. With `check`
/// the name is bounded and has no control or invisible character.
///
/// # Errors
/// `Invalid` when `base` is one of Word's built-in style names (without regard to case): a style
/// the writer names never takes a built-in name, numbered or not. With the default prefix (`TS `)
/// no name is one, so this refuses only a prefix (or an empty one) that would give one.
fn unique(names: &mut Vec<String>, base: &str, check: bool) -> Result<String> {
    if is_builtin_name(base) {
        return Err(FolioError::Invalid(
            "style name is a Word built-in style name",
        ));
    }
    let mut name = base.to_string();
    let mut n = 1_u32;
    // Every pass adds one to `n`; there are at most as many names as styles, so it ends.
    while names.contains(&name.to_lowercase()) {
        n = n.saturating_add(1);
        name = format!("{base} ({n})");
    }
    if check {
        check_name(&name)?;
    }
    names.push(name.to_lowercase());
    Ok(name)
}

/// Heading style `outline + 1` with id and name `id_name`: bold and kept with the next
/// paragraph; with a theme also the theme's size and spacing; with the document language.
fn heading_style(s: &mut String, outline: u8, id_name: &(String, String), cx: &Ctx) -> Result<()> {
    let theme = cx.theme.as_ref();
    let (id, name) = id_name;
    let (spacing, size) = match theme {
        Some(t) => {
            let sz = t
                .heading_sizes
                .get(usize::from(outline))
                .copied()
                .unwrap_or(t.body_size);
            (
                format!(
                    "<w:spacing w:before=\"{}\" w:after=\"{}\"/>",
                    twips(t.heading_before)?,
                    twips(t.heading_after)?
                ),
                format!("<w:sz w:val=\"{}\"/>", half_points(sz)?),
            )
        }
        None => (String::new(), String::new()),
    };
    let custom = if cx.opts.ts_only {
        " w:customStyle=\"1\""
    } else {
        ""
    };
    write!(
        s,
        "<w:style w:type=\"paragraph\"{custom} w:styleId=\"{id}\"><w:name w:val=\""
    )
    .ok();
    escape_attr_into(s, name)?;
    write!(
        s,
        "\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:pPr><w:keepNext/>{spacing}<w:outlineLvl w:val=\"{outline}\"/></w:pPr><w:rPr><w:b/>{size}{}</w:rPr></w:style>",
        lang(cx)
    )
    .ok();
    Ok(())
}

/// A role style. Without a theme (or for a role the theme does not define) it has no formatting
/// of its own. Word compares style names without regard to case, so a name that collides after
/// case folding gets a numeric suffix.
fn role_style(
    s: &mut String,
    (kind, role): (&str, &str),
    cx: &Ctx,
    names: &mut Vec<String>,
) -> Result<()> {
    let theme = cx.theme.as_ref();
    let k = if kind == "paragraph" { 'P' } else { 'C' };
    let check = cx.opts.check_names;
    if check {
        check_name_text(role)?;
    }
    let name = unique(names, &format!("{}{role}", cx.opts.prefix), check)?;
    write!(
        s,
        "<w:style w:type=\"{kind}\" w:customStyle=\"1\" w:styleId=\"{}\"><w:name w:val=\"",
        style_id_with(&cx.opts.id_prefix, k, role)
    )
    .ok();
    escape_attr_into(s, &name)?;
    s.push_str("\"/>");
    if kind == "paragraph" {
        s.push_str("<w:basedOn w:val=\"Normal\"/>");
    }
    let mut rpr = String::new();
    if let Some((t, r)) = theme.and_then(|t| t.roles.get(role).map(|r| (t, r))) {
        if kind == "paragraph" {
            let ppr = para_props(&r.para, &t.table)?;
            if !ppr.is_empty() {
                write!(s, "<w:pPr>{ppr}</w:pPr>").ok();
            }
        }
        rpr = run_props(r, t.body_family, t.sans_font.as_deref())?;
    }
    rpr.push_str(&lang(cx));
    if !rpr.is_empty() {
        write!(s, "<w:rPr>{rpr}</w:rPr>").ok();
    }
    s.push_str("</w:style>");
    Ok(())
}

/// Core properties. Every value comes from the caller; no clock is read.
pub(crate) fn core_props(m: &Meta) -> Result<String> {
    let mut s = format!(
        "{DECL}<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"><dc:title>"
    );
    escape_into(&mut s, &m.title)?;
    s.push_str("</dc:title><dc:creator>");
    escape_into(&mut s, &m.author)?;
    s.push_str("</dc:creator><dc:language>");
    escape_into(&mut s, &m.lang)?;
    s.push_str("</dc:language><dcterms:created xsi:type=\"dcterms:W3CDTF\">");
    escape_into(&mut s, &m.date)?;
    s.push_str("T00:00:00Z</dcterms:created></cp:coreProperties>");
    Ok(s)
}

/// Document settings. `updateFields` (when `update`) makes Word refresh page-count and
/// table-of-contents fields when the file is opened, because cached results cannot know the
/// final pagination; `compat` asks for a Word layout version. The schema puts `updateFields`
/// before `compat`.
pub(crate) fn settings(update: bool, compat: Option<u8>) -> String {
    let mut s = format!("{DECL}<w:settings xmlns:w=\"{NS_W}\">");
    if update {
        s.push_str("<w:updateFields w:val=\"true\"/>");
    }
    if let Some(v) = compat {
        write!(s, "<w:compat><w:compatSetting w:name=\"compatibilityMode\" w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"{v}\"/></w:compat>").ok();
    }
    s.push_str("</w:settings>");
    s
}
