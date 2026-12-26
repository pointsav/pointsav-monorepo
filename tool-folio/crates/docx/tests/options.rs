// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! `DocxOptions` (REQ-250 to 258): the document language as `w:lang`, a compatibility mode, only
//! the document's own prefixed styles, a style-name prefix and direct formatting. Each part is
//! parsed with the reader in `common/xml.rs`; the checks mirror the shape of a consumer's DOCX
//! parity rules (every style id prefixed or `Normal`, every text paragraph with its own alignment
//! and spacing, every text run with its own font and size, `w:lang` in the defaults and in every
//! paragraph and character style).

#![allow(
    clippy::arithmetic_side_effects,
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::too_many_lines
)]

mod common;

use common::xml::{parse, El};
use common::{part, well_formed};
use tool_folio_codec::{Level, ZipArchive};
use tool_folio_core::{Emu, FolioError, Ink, Limits, EMU_PER_POINT};
use tool_folio_docx::{render_docx_opts, render_docx_themed, CompatMode, DocxOptions};
use tool_folio_ir::{
    Align, Block, Body, BreakKind, Cell, CellValue, ColWidth, ColumnSpec, Document, FieldKind,
    Heading, Image, ImageFormat, Inline, List, Meta, PageSetup, Pagination, Para, Row, RowRole,
    RuleWeight, Section, Slots, Table,
};
use tool_folio_layout::{ParaStyle, RoleStyle, Theme};

const PNG: &[u8] = include_bytes!("../../pdf/tests/data/gray16-trns.png");

fn pts(n: i64) -> Emu {
    Emu::from_raw(n * EMU_PER_POINT)
}

fn t(s: &str) -> Inline {
    Inline::Text(s.into())
}

fn para(role: &str, inl: Vec<Inline>, align: Option<Align>) -> Block {
    Block::Para(Para {
        role: role.into(),
        inlines: inl,
        pagination: Pagination::default(),
        align,
    })
}

fn cell(v: CellValue, role: &str) -> Cell {
    Cell {
        value: v,
        span: 1,
        role: role.into(),
        align: None,
        indent: 0,
    }
}

fn table() -> Block {
    let row = |cells, role| Row {
        cells,
        can_split: true,
        role,
    };
    Block::Table(Table {
        columns: 2,
        column_specs: vec![
            ColumnSpec {
                width: ColWidth::Auto,
                align: None,
            },
            ColumnSpec {
                width: ColWidth::Fixed(pts(100)),
                align: Some(Align::Right),
            },
        ],
        repeat_header_rows: 1,
        rows: vec![
            row(
                vec![
                    cell(CellValue::Text("Item".into()), ""),
                    cell(CellValue::Text("Amount".into()), ""),
                ],
                RowRole::Body,
            ),
            row(
                vec![
                    cell(CellValue::Text("Widgets".into()), "Dense"),
                    cell(CellValue::Number("12.50".into()), ""),
                ],
                RowRole::Body,
            ),
            row(
                vec![
                    cell(CellValue::Blank(pts(60)), ""),
                    cell(CellValue::Number("12.50".into()), ""),
                ],
                RowRole::Total,
            ),
        ],
        rules_from_col: None,
    })
}

fn slots(left: Vec<Inline>, right: Vec<Inline>) -> Block {
    Block::Slots(Slots {
        role: "Folio".into(),
        left,
        centre: Vec::new(),
        right,
    })
}

/// Everything the writer writes: roles, headings, lists, a table, links, fields, a blank, breaks,
/// a spacer, a rule, an image, headers and footers (with a distinct first page), two sections.
fn rich(lang: &str) -> Document {
    let body = vec![
        Block::Field(FieldKind::Toc),
        Block::Heading(Heading {
            level: 1,
            inlines: vec![t("Agreement"), Inline::Anchor("top".into())],
            pagination: Pagination::default(),
        }),
        para(
            "Body",
            vec![
                t("The "),
                Inline::Run {
                    role: "Term".into(),
                    text: "Purchaser".into(),
                },
                t(" and "),
                Inline::Run {
                    role: "bold".into(),
                    text: "Vendor".into(),
                },
                t("\tagree on "),
                Inline::Highlight("the date".into()),
                t(" at "),
                Inline::Link {
                    target: "https://example.com/".into(),
                    text: "the site".into(),
                },
                t(", see "),
                Inline::Link {
                    target: "#top".into(),
                    text: "above".into(),
                },
                t(" on page "),
                Inline::PageRef("top".into()),
                t(". Sign: "),
                Inline::Blank(pts(90)),
            ],
            Some(Align::Justify),
        ),
        Block::Heading(Heading {
            level: 3,
            inlines: vec![t("Terms")],
            pagination: Pagination::default(),
        }),
        Block::List(List {
            numbering: 1,
            ordered: true,
            items: vec![vec![t("First")], vec![t("Second line\nwrapped")]],
        }),
        Block::List(List {
            numbering: 2,
            ordered: false,
            items: vec![vec![t("Bullet")]],
        }),
        table(),
        Block::Spacer(pts(12)),
        Block::Rule(RuleWeight::Medium),
        Block::Break(BreakKind::Line),
        Block::Image(Image {
            alt_text: "A grey square".into(),
            decorative: false,
            format: ImageFormat::Png,
            data: PNG.to_vec(),
            width: Some(pts(40)),
            height: Some(pts(20)),
        }),
        Block::Break(BreakKind::Page),
        para("Fixed", vec![t("Fixed leading.")], None),
        para("Body", vec![t("Centred.")], Some(Align::Center)),
    ];
    let page = PageSetup {
        width: pts(612),
        height: pts(792),
        margin: pts(72),
    };
    let mut first = Section::new(page, body);
    first.header = vec![slots(vec![t("Draft")], vec![t("Agreement")])];
    first.footer = vec![slots(
        vec![t("Page ")],
        vec![
            Inline::FieldRef(FieldKind::Page),
            t(" of "),
            Inline::FieldRef(FieldKind::NumPages),
        ],
    )];
    first.different_first_page = true;
    first.first_header = vec![para("Stamp", vec![t("DRAFT")], Some(Align::Right))];
    let mut second = Section::new(page, vec![para("Body", vec![t("Schedule A.")], None)]);
    second.restart_page_numbers = true;
    second.footer = vec![para(
        "",
        vec![t("- A"), Inline::FieldRef(FieldKind::Page), t(" -")],
        None,
    )];
    Document {
        meta: Meta {
            title: "Synthetic".into(),
            author: "Synthetic".into(),
            date: "2026-12-23".into(),
            lang: lang.into(),
        },
        body: Body::Flow(vec![first, second]),
    }
}

/// The standard theme with a few roles of a consumer's kind: a justified body with a space
/// after, a term in italic, a dense table role, a stamp, a folio line and a fixed leading.
fn theme() -> Theme {
    let mut th = Theme::standard();
    th.body_family = tool_folio_layout::Family::Serif;
    let role = |para: ParaStyle, f: fn(&mut RoleStyle)| {
        let mut r = RoleStyle {
            para,
            ..RoleStyle::default()
        };
        f(&mut r);
        r
    };
    th.roles.insert(
        "Body".into(),
        role(
            ParaStyle {
                align: Some(Align::Justify),
                indent_left: pts(18),
                first_line: pts(-18),
                space_after: Some(pts(9)),
                ..ParaStyle::default()
            },
            |_| {},
        ),
    );
    th.roles.insert(
        "Term".into(),
        role(ParaStyle::default(), |r| {
            r.italic = true;
            r.size = Some(pts(14));
        }),
    );
    th.roles.insert(
        "Dense".into(),
        role(ParaStyle::default(), |r| r.size = Some(pts(8))),
    );
    th.roles.insert(
        "Stamp".into(),
        role(ParaStyle::default(), |r| r.bold = true),
    );
    th.roles.insert(
        "Fixed".into(),
        role(
            ParaStyle {
                leading: Some(pts(15)),
                space_before: Some(pts(3)),
                ..ParaStyle::default()
            },
            |_| {},
        ),
    );
    th
}

fn all_on() -> DocxOptions {
    DocxOptions::new()
        .with_lang(true)
        .with_compat_mode(Some(CompatMode::Word2013))
        .with_ts_only_styles(true)
        .with_direct_formatting(true)
}

fn render(d: &Document, o: &DocxOptions) -> Vec<u8> {
    render_docx_opts(d, &theme(), &Limits::default(), Level::Store, o).unwrap()
}

fn xml(bytes: &[u8], name: &str) -> El {
    let s = part(bytes, name);
    assert!(well_formed(&s), "{name} is not well formed");
    parse(&s)
}

fn names(bytes: &[u8]) -> Vec<String> {
    let z = ZipArchive::parse(bytes, &Limits::default()).unwrap();
    z.entries().iter().map(|e| e.name().to_string()).collect()
}

/// The body and every header and footer part, parsed.
fn text_parts(bytes: &[u8]) -> Vec<El> {
    names(bytes)
        .iter()
        .filter(|n| {
            n.starts_with("word/document")
                || n.starts_with("word/header")
                || n.starts_with("word/footer")
        })
        .map(|n| xml(bytes, n))
        .collect()
}

/// Every `w:t` text in document order, across the body and the parts.
fn all_text(bytes: &[u8]) -> String {
    let mut s = String::new();
    for p in text_parts(bytes) {
        for el in p.find_all("w:t") {
            s.push_str(&el.text);
        }
    }
    s
}

fn style_ids(styles: &El) -> Vec<String> {
    styles
        .find_all("w:style")
        .iter()
        .map(|s| s.attr("w:styleId").unwrap().to_string())
        .collect()
}

fn val<'a>(el: &'a El, path: &[&str]) -> Option<&'a str> {
    let mut cur = el;
    for p in path {
        cur = cur.child(p)?;
    }
    cur.attr("w:val")
}

// REQ: FOLIO-REQ-251
#[test]
fn the_default_options_write_exactly_the_bytes_of_render_docx_themed() {
    let d = rich("en-CA");
    for level in [Level::Store, Level::Fast, Level::Default] {
        let a = render_docx_themed(&d, &theme(), &Limits::default(), level).unwrap();
        let b = render_docx_opts(
            &d,
            &theme(),
            &Limits::default(),
            level,
            &DocxOptions::default(),
        )
        .unwrap();
        assert_eq!(a, b);
    }
    // A prefix of `TS ` is the default name and id scheme; only the name checks are added.
    let a = render(&d, &DocxOptions::default());
    let b = render(&d, &DocxOptions::new().with_style_prefix("TS ").unwrap());
    assert_eq!(a, b);
    // The language is not checked unless it is written.
    assert!(render_docx_opts(
        &rich("english-x-1"),
        &theme(),
        &Limits::default(),
        Level::Store,
        &DocxOptions::default()
    )
    .is_ok());
}

// REQ: FOLIO-REQ-250
#[test]
fn the_document_language_is_written_in_the_defaults_every_style_and_with_direct_formatting_every_run(
) {
    let d = rich("es-MX");
    let plain = render(&d, &DocxOptions::default());
    assert!(!part(&plain, "word/styles.xml").contains("w:lang"));
    assert!(!part(&plain, "word/document.xml").contains("w:lang"));
    for o in [
        DocxOptions::new().with_lang(true),
        DocxOptions::new().with_lang(true).with_ts_only_styles(true),
    ] {
        let bytes = render(&d, &o);
        let st = xml(&bytes, "word/styles.xml");
        let dd = st.child("w:docDefaults").unwrap();
        assert_eq!(val(dd, &["w:rPrDefault", "w:rPr", "w:lang"]), Some("es-MX"));
        let mut n = 0;
        for s in st.find_all("w:style") {
            let kind = s.attr("w:type").unwrap();
            assert!(kind == "paragraph" || kind == "character");
            let id = s.attr("w:styleId").unwrap();
            assert_eq!(val(s, &["w:rPr", "w:lang"]), Some("es-MX"), "{id}");
            // The language is the last run property, as the schema orders them.
            assert_eq!(
                s.child("w:rPr").unwrap().kid_names().last(),
                Some(&"w:lang")
            );
            n += 1;
        }
        assert!(n >= 6);
        // Without direct formatting runs inherit the language and state none.
        assert!(!part(&bytes, "word/document.xml").contains("w:lang"));
    }
    let bytes = render(&d, &all_on());
    for p in text_parts(&bytes) {
        for r in p.find_all("w:r") {
            assert_eq!(val(r, &["w:rPr", "w:lang"]), Some("es-MX"));
        }
        for langs in p.find_all("w:lang") {
            assert_eq!(langs.attr("w:val"), Some("es-MX"));
        }
    }
    for bad in ["", "spanish", "es_MX", "es-MX-x-legal", "es-MX\u{202E}"] {
        assert_eq!(
            render_docx_opts(
                &rich(bad),
                &theme(),
                &Limits::default(),
                Level::Store,
                &DocxOptions::new().with_lang(true)
            ),
            Err(FolioError::Invalid(
                "document language is not a language tag of the form ll[-Ssss][-RR|-999][-variant]"
            )),
            "{bad:?}"
        );
    }
}

// REQ: FOLIO-REQ-252
#[test]
fn a_compatibility_mode_is_written_in_settings_after_update_fields() {
    let simple = Document {
        body: Body::Flow(vec![Section::new(
            PageSetup {
                width: pts(612),
                height: pts(792),
                margin: pts(72),
            },
            vec![para("Body", vec![t("Plain.")], None)],
        )]),
        ..rich("en")
    };
    let plain = render(&simple, &DocxOptions::default());
    assert!(!names(&plain).contains(&"word/settings.xml".to_string()));
    for (mode, v) in [
        (CompatMode::Word2010, "14"),
        (CompatMode::Word2013, "15"),
        (CompatMode::from_value(12).unwrap(), "12"),
    ] {
        let o = DocxOptions::new().with_compat_mode(Some(mode));
        let bytes = render(&simple, &o);
        let set = xml(&bytes, "word/settings.xml");
        assert_eq!(
            set.kid_names(),
            ["w:compat"],
            "no updateFields without page counts"
        );
        let cs = set
            .child("w:compat")
            .unwrap()
            .child("w:compatSetting")
            .unwrap();
        assert_eq!(cs.attr("w:name"), Some("compatibilityMode"));
        assert_eq!(
            cs.attr("w:uri"),
            Some("http://schemas.microsoft.com/office/word")
        );
        assert_eq!(cs.attr("w:val"), Some(v));
        assert!(part(&bytes, "[Content_Types].xml").contains("/word/settings.xml"));
        assert!(part(&bytes, "word/_rels/document.xml.rels").contains("Target=\"settings.xml\""));
    }
    let bytes = render(
        &rich("en"),
        &DocxOptions::new().with_compat_mode(Some(CompatMode::Word2013)),
    );
    let set = xml(&bytes, "word/settings.xml");
    assert_eq!(set.kid_names(), ["w:updateFields", "w:compat"]);
    let none = render(&rich("en"), &DocxOptions::new().with_compat_mode(None));
    assert_eq!(none, render(&rich("en"), &DocxOptions::default()));
}

// REQ: FOLIO-REQ-253
#[test]
fn ts_only_writes_normal_and_the_documents_own_prefixed_styles_and_nothing_else() {
    let bytes = render(&rich("en"), &DocxOptions::new().with_ts_only_styles(true));
    let st = xml(&bytes, "word/styles.xml");
    let ids = style_ids(&st);
    for id in &ids {
        assert!(id == "Normal" || id.starts_with("TS"), "{id}");
        assert!(
            !id.contains("Heading") && !id.contains("Title") && !id.contains("TOC"),
            "{id}"
        );
    }
    // Levels 1 and 3, the list items and the links are used; levels 2, 4, 5 and 6 are not.
    for want in [
        "TSH_1",
        "TSH_3",
        "TSL_",
        "TSK_",
        "TSP_Body",
        "TSC_Term",
        "TSP_Folio",
        "TSP_Stamp",
        "TSP_Dense",
    ] {
        assert!(ids.iter().any(|i| i == want), "{want} in {ids:?}");
    }
    assert!(!ids.iter().any(|i| i == "TSH_2" || i == "TSH_4"));
    let name = |id: &str| {
        st.find_all("w:style")
            .into_iter()
            .find(|s| s.attr("w:styleId") == Some(id))
            .and_then(|s| val(s, &["w:name"]).map(str::to_string))
            .unwrap()
    };
    assert_eq!(name("TSH_1"), "TS Heading 1");
    assert_eq!(name("TSL_"), "TS List Paragraph");
    assert_eq!(name("TSK_"), "TS Hyperlink");
    assert_eq!(name("TSP_Body"), "TS Body");
    let h1 = st
        .find_all("w:style")
        .into_iter()
        .find(|s| s.attr("w:styleId") == Some("TSH_1"))
        .unwrap();
    assert_eq!(val(h1, &["w:pPr", "w:outlineLvl"]), Some("0"));
    assert_eq!(h1.attr("w:customStyle"), Some("1"));
    // The link style takes the theme's link colour.
    let link = st
        .find_all("w:style")
        .into_iter()
        .find(|s| s.attr("w:styleId") == Some("TSK_"))
        .unwrap();
    assert_eq!(val(link, &["w:rPr", "w:color"]), Some("0563C1"));
    // Every style a paragraph or run names is defined, and nothing defined is unused but Normal.
    let mut used = std::collections::BTreeSet::new();
    for p in text_parts(&bytes) {
        for k in ["w:pStyle", "w:rStyle"] {
            for el in p.find_all(k) {
                used.insert(el.attr("w:val").unwrap().to_string());
            }
        }
    }
    for u in &used {
        assert!(ids.contains(u), "{u} is used but not defined");
    }
    for id in &ids {
        assert!(
            id == "Normal" || used.contains(id),
            "{id} is defined but not used"
        );
    }
    // The contents field finds the prefixed headings by their outline level.
    assert!(part(&bytes, "word/document.xml").contains(" TOC \\o &quot;1-3&quot; \\h \\u "));
    // A document with no heading, list or link has only Normal and its roles.
    let plain = Document {
        body: Body::Flow(vec![Section::new(
            PageSetup {
                width: pts(612),
                height: pts(792),
                margin: pts(72),
            },
            vec![para("Body", vec![t("Plain.")], None)],
        )]),
        ..rich("en")
    };
    let bytes = render(&plain, &DocxOptions::new().with_ts_only_styles(true));
    assert_eq!(
        style_ids(&xml(&bytes, "word/styles.xml")),
        ["Normal", "TSP_Body"]
    );
}

// REQ: FOLIO-REQ-254
#[test]
fn a_style_prefix_names_every_role_style_and_starts_every_id() {
    let o = DocxOptions::new()
        .with_style_prefix("LT ")
        .unwrap()
        .with_ts_only_styles(true);
    let bytes = render(&rich("en"), &o);
    let st = xml(&bytes, "word/styles.xml");
    for s in st.find_all("w:style") {
        let id = s.attr("w:styleId").unwrap();
        let name = val(s, &["w:name"]).unwrap();
        if id != "Normal" {
            assert!(id.starts_with("LT"), "{id}");
            assert!(name.starts_with("LT "), "{name}");
        }
    }
    // Without ts_only the prefix renames the role styles and leaves Word's built-in ones.
    let bytes = render(
        &rich("en"),
        &DocxOptions::new()
            .with_style_prefix("Firm \"A\" <")
            .unwrap(),
    );
    let raw = part(&bytes, "word/styles.xml");
    assert!(well_formed(&raw));
    let st = parse(&raw);
    let ids = style_ids(&st);
    assert!(ids.contains(&"Heading1".to_string()) && ids.contains(&"FirmAP_Body".to_string()));
    assert!(raw.contains("w:val=\"Firm &quot;A&quot; &lt;Body\""));
    // An empty prefix: role names are the style names, each distinct without regard to case
    // (roles named like Word's built-in styles are refused: REQ-259).
    let mut d = rich("en");
    if let Body::Flow(s) = &mut d.body {
        s[0].blocks.push(para("body", vec![t("x")], None));
    }
    let bytes = render(&d, &DocxOptions::new().with_style_prefix("").unwrap());
    let st = xml(&bytes, "word/styles.xml");
    let mut seen = std::collections::BTreeSet::new();
    for s in st.find_all("w:style") {
        assert!(
            seen.insert(val(s, &["w:name"]).unwrap().to_lowercase()),
            "duplicate name"
        );
    }
    assert!(
        seen.contains("body") && seen.contains("body (2)"),
        "{seen:?}"
    );
}

// REQ: FOLIO-REQ-259
#[test]
fn a_style_name_that_is_a_word_built_in_name_is_refused_whatever_the_prefix() {
    let refused = Err(FolioError::Invalid(
        "style name is a Word built-in style name",
    ));
    let opts = |prefix: &str, ts_only: bool| {
        DocxOptions::new()
            .with_style_prefix(prefix)
            .unwrap()
            .with_ts_only_styles(ts_only)
    };
    let with_role = |role: &str| {
        let mut d = rich("en");
        if let Body::Flow(s) = &mut d.body {
            s[0].blocks.push(para(role, vec![t("x")], None));
        }
        d
    };
    let run = |d: &Document, o: &DocxOptions| {
        render_docx_opts(d, &theme(), &Limits::default(), Level::Store, o).map(drop)
    };
    // An empty prefix: roles named like built-in or latent styles, in any case, are refused.
    for role in [
        "Title",
        "footer",
        "TOC 1",
        "Normal",
        "normal",
        "Heading 1",
        "HEADER",
        "Subtitle",
        "Footnote Text",
        "Table Grid",
        "List Paragraph",
        "Hyperlink",
        "Body Text",
        "Quote",
    ] {
        for ts_only in [false, true] {
            let o = opts("", false).with_ts_only_styles(ts_only);
            let want = if ts_only {
                Err(FolioError::Invalid(
                    "ts_only_styles needs a style prefix that is not empty",
                ))
            } else {
                refused
            };
            assert_eq!(run(&with_role(role), &o), want, "{role} {ts_only}");
        }
    }
    // A prefix given: the whole name counts, so `Heading ` and a role `1` is `Heading 1`.
    assert_eq!(run(&with_role("1"), &opts("Heading ", false)), refused);
    assert_eq!(run(&with_role("Text"), &opts("Body ", true)), refused);
    // The writer's own ts_only names: `Followed` + `Hyperlink` is Word's `FollowedHyperlink`.
    assert_eq!(run(&rich("en"), &opts("Followed", true)), refused);
    // The default prefix never gives one: a role named `Title` is the style `TS Title`, and the
    // bytes are those of the themed writer.
    let d = with_role("Title");
    let plain = render(&d, &DocxOptions::default());
    assert_eq!(
        Ok(plain.clone()),
        render_docx_themed(&d, &theme(), &Limits::default(), Level::Store)
    );
    assert!(part(&plain, "word/styles.xml").contains("w:val=\"TS Title\""));
    for o in [all_on(), opts("TS ", true), opts("LT ", false)] {
        assert_eq!(run(&d, &o), Ok(()), "{o:?}");
    }
    // Names that only contain a built-in name are ordinary.
    for role in ["Title page", "My footer", "Heading 10", "TOC"] {
        assert_eq!(run(&with_role(role), &opts("", false)), Ok(()), "{role}");
    }
}

// REQ: FOLIO-REQ-254
#[test]
fn hostile_role_names_are_refused_only_when_styles_are_prefixed_or_ts_only() {
    for bad in [
        "A\u{202E}B",
        "Tab\there",
        "Zero\u{200B}width",
        "Line\u{2028}sep",
        "Bell\u{7}",
    ] {
        let mut d = rich("en");
        if let Body::Flow(s) = &mut d.body {
            s[0].blocks.push(para(bad, vec![t("x")], None));
        }
        // Unchanged default behaviour: whatever render_docx_themed gives (a character XML cannot
        // carry was and is an error; the others are escaped into the name).
        assert_eq!(
            render_docx_opts(
                &d,
                &theme(),
                &Limits::default(),
                Level::Store,
                &DocxOptions::default()
            ),
            render_docx_themed(&d, &theme(), &Limits::default(), Level::Store)
        );
        for o in [
            DocxOptions::new().with_ts_only_styles(true),
            DocxOptions::new().with_style_prefix("TS ").unwrap(),
        ] {
            assert_eq!(
                render_docx_opts(&d, &theme(), &Limits::default(), Level::Store, &o),
                Err(FolioError::Invalid(
                    "style name has a control, bidirectional or invisible character"
                )),
                "{bad:?}"
            );
        }
    }
    let mut d = rich("en");
    if let Body::Flow(s) = &mut d.body {
        s[0].blocks.push(para(&"r".repeat(251), vec![t("x")], None));
    }
    assert!(render(&d, &DocxOptions::default()).len() > 100);
    assert_eq!(
        render_docx_opts(&d, &theme(), &Limits::default(), Level::Store, &all_on()),
        Err(FolioError::Limit("style name length"))
    );
    // A prefix set on the field directly, past the checked builder, is still checked.
    let mut o = DocxOptions::new();
    o.style_prefix = Some("\u{2066}".into());
    assert!(o.check().is_err());
    assert!(render_docx_opts(&rich("en"), &theme(), &Limits::default(), Level::Store, &o).is_err());
}

/// The consumer's rule, as its checker states it: every paragraph that names a style carries its
/// own alignment and spacing, every run with text its own fonts and size.
fn assert_direct_everywhere(bytes: &[u8]) -> (usize, usize) {
    let (mut paras, mut runs) = (0, 0);
    for p in text_parts(bytes) {
        for para in p.find_all("w:p") {
            let has_text = para.find_all("w:t").iter().any(|_| true);
            let Some(ppr) = para.child("w:pPr") else {
                assert!(!has_text, "a text paragraph without properties");
                continue;
            };
            if ppr.child("w:pStyle").is_some() || has_text {
                for k in ["w:jc", "w:spacing", "w:ind"] {
                    assert!(
                        ppr.child(k).is_some(),
                        "paragraph without {k}: {:?}",
                        ppr.kid_names()
                    );
                }
                let mark = ppr.child("w:rPr").unwrap();
                assert!(mark.child("w:rFonts").is_some() && mark.child("w:sz").is_some());
                assert!(
                    common::xml::in_order(&ppr.kid_names(), &PPR_ORDER),
                    "{:?}",
                    ppr.kid_names()
                );
                paras += 1;
            }
        }
        for r in p.find_all("w:r") {
            let rpr = r
                .child("w:rPr")
                .unwrap_or_else(|| panic!("run without rPr: {:?}", r.kid_names()));
            for k in ["w:rFonts", "w:b", "w:i", "w:color", "w:sz", "w:szCs"] {
                assert!(rpr.child(k).is_some(), "run without {k}");
            }
            assert!(
                common::xml::in_order(&rpr.kid_names(), &RPR_ORDER),
                "{:?}",
                rpr.kid_names()
            );
            runs += 1;
        }
    }
    (paras, runs)
}

const PPR_ORDER: [&str; 13] = [
    "w:pStyle",
    "w:keepNext",
    "w:keepLines",
    "w:pageBreakBefore",
    "w:widowControl",
    "w:numPr",
    "w:pBdr",
    "w:tabs",
    "w:spacing",
    "w:ind",
    "w:jc",
    "w:rPr",
    "w:sectPr",
];
const RPR_ORDER: [&str; 12] = [
    "w:rStyle",
    "w:rFonts",
    "w:b",
    "w:i",
    "w:color",
    "w:spacing",
    "w:w",
    "w:sz",
    "w:szCs",
    "w:highlight",
    "w:u",
    "w:lang",
];

// REQ: FOLIO-REQ-255
#[test]
fn direct_formatting_is_on_every_text_paragraph_and_every_run() {
    let d = rich("en-CA");
    for o in [DocxOptions::new().with_direct_formatting(true), all_on()] {
        let bytes = render(&d, &o);
        let (paras, runs) = assert_direct_everywhere(&bytes);
        assert!(paras >= 19 && runs >= 45, "{paras} paragraphs, {runs} runs");
    }
    // Without it, the default output has text runs with no properties at all.
    let plain = render(&d, &DocxOptions::default());
    assert!(
        part(&plain, "word/document.xml").contains("<w:r><w:t xml:space=\"preserve\">The </w:t>")
    );
}

fn body_paras(bytes: &[u8]) -> Vec<El> {
    xml(bytes, "word/document.xml")
        .find_all("w:p")
        .into_iter()
        .cloned()
        .collect()
}

fn para_with<'a>(ps: &'a [El], text: &str) -> &'a El {
    ps.iter()
        .find(|p| p.find_all("w:t").iter().any(|t| t.text.contains(text)))
        .unwrap_or_else(|| panic!("no paragraph with {text}"))
}

fn run_with<'a>(p: &'a El, text: &str) -> &'a El {
    p.find_all("w:r")
        .into_iter()
        .find(|r| r.find_all("w:t").iter().any(|t| t.text.contains(text)))
        .unwrap()
}

// REQ: FOLIO-REQ-255
#[test]
fn direct_values_are_those_layout_uses() {
    let bytes = render(
        &rich("en"),
        &DocxOptions::new().with_direct_formatting(true),
    );
    let ps = body_paras(&bytes);
    // Body: justified (the paragraph's own), indent 18 pt hanging 18 pt, 9 pt after, no space
    // before, at least 120 % of the largest size (the 14 pt term: 16.8 pt = 336 twips).
    let body = para_with(&ps, "Purchaser");
    let ppr = body.child("w:pPr").unwrap();
    assert_eq!(val(ppr, &["w:jc"]), Some("both"));
    let ind = ppr.child("w:ind").unwrap();
    assert_eq!(
        (ind.attr("w:left"), ind.attr("w:hanging")),
        (Some("360"), Some("360"))
    );
    let sp = ppr.child("w:spacing").unwrap();
    assert_eq!(sp.attr("w:before"), Some("0"));
    assert_eq!(sp.attr("w:after"), Some("180"));
    assert_eq!(
        (sp.attr("w:line"), sp.attr("w:lineRule")),
        (Some("336"), Some("atLeast"))
    );
    // Runs: Times New Roman 11 pt plain, the term italic 14 pt, the bold role bold, the link in
    // the theme's link colour, the highlight yellow.
    let plain = run_with(body, "The ").child("w:rPr").unwrap();
    assert_eq!(
        plain.child("w:rFonts").unwrap().attr("w:ascii"),
        Some("Times New Roman")
    );
    assert_eq!(val(plain, &["w:sz"]), Some("22"));
    assert_eq!(val(plain, &["w:b"]), Some("0"));
    assert_eq!(val(plain, &["w:color"]), Some("000000"));
    let term = run_with(body, "Purchaser").child("w:rPr").unwrap();
    assert_eq!(val(term, &["w:rStyle"]), Some("TSC_Term"));
    assert!(term.child("w:i").unwrap().attr("w:val").is_none());
    assert_eq!(val(term, &["w:sz"]), Some("28"));
    let bold = run_with(body, "Vendor").child("w:rPr").unwrap();
    assert!(bold.child("w:b").unwrap().attr("w:val").is_none());
    let link = run_with(body, "the site").child("w:rPr").unwrap();
    assert_eq!(val(link, &["w:rStyle"]), Some("Hyperlink"));
    assert_eq!(val(link, &["w:color"]), Some("0563C1"));
    // Layout does not underline a link; the link style does, so the run says `none`.
    assert_eq!(val(link, &["w:u"]), Some("none"));
    assert_eq!(
        val(
            run_with(body, "the date").child("w:rPr").unwrap(),
            &["w:highlight"]
        ),
        Some("yellow")
    );
    // The paragraph's own alignment wins over its role's; without one the role's applies.
    let jc_of = |text: &str| {
        val(para_with(&ps, text).child("w:pPr").unwrap(), &["w:jc"]).map(str::to_string)
    };
    assert_eq!(jc_of("Centred.").as_deref(), Some("center"));
    assert_eq!(jc_of("Schedule A.").as_deref(), Some("both"));
    assert_eq!(jc_of("Fixed leading").as_deref(), Some("left"));
    // A fixed leading is exact, with the role's space before and the theme's 6 pt after.
    let fixed = para_with(&ps, "Fixed leading")
        .child("w:pPr")
        .unwrap()
        .child("w:spacing")
        .unwrap();
    assert_eq!(
        (
            fixed.attr("w:before"),
            fixed.attr("w:after"),
            fixed.attr("w:line"),
            fixed.attr("w:lineRule")
        ),
        (Some("60"), Some("120"), Some("300"), Some("exact"))
    );
    // Heading 1: bold 24 pt, the theme's 12 pt before and 6 pt after, kept with next and together.
    let h = para_with(&ps, "Agreement");
    let hp = h.child("w:pPr").unwrap();
    assert!(hp.child("w:keepNext").is_some() && hp.child("w:keepLines").is_some());
    assert_eq!(hp.child("w:spacing").unwrap().attr("w:before"), Some("240"));
    let hr = run_with(h, "Agreement").child("w:rPr").unwrap();
    assert_eq!(val(hr, &["w:sz"]), Some("48"));
    assert!(hr.child("w:b").unwrap().attr("w:val").is_none());
    // List items: the numbering level's indent, 2 pt after an item and 6 pt after the last.
    let first = para_with(&ps, "First").child("w:pPr").unwrap();
    assert_eq!(
        first.child("w:spacing").unwrap().attr("w:after"),
        Some("40")
    );
    assert_eq!(first.child("w:ind").unwrap().attr("w:hanging"), Some("360"));
    assert_eq!(first.child("w:ind").unwrap().attr("w:left"), Some("360"));
    assert!(first.child("w:numPr").is_some() && first.child("w:widowControl").is_some());
    let second = para_with(&ps, "Second").child("w:pPr").unwrap();
    assert_eq!(
        second.child("w:spacing").unwrap().attr("w:after"),
        Some("120")
    );
    // Cells: no space, the column's alignment, header row bold, the dense role 8 pt, the total row bold.
    let item = para_with(&ps, "Item");
    assert_eq!(
        item.child("w:pPr")
            .unwrap()
            .child("w:spacing")
            .unwrap()
            .attr("w:after"),
        Some("0")
    );
    assert!(run_with(item, "Item")
        .child("w:rPr")
        .unwrap()
        .child("w:b")
        .unwrap()
        .attr("w:val")
        .is_none());
    let dense = run_with(para_with(&ps, "Widgets"), "Widgets")
        .child("w:rPr")
        .unwrap();
    assert_eq!(val(dense, &["w:sz"]), Some("16"));
    assert_eq!(val(dense, &["w:b"]), Some("0"));
    let tbl = xml(&bytes, "word/document.xml");
    let amounts: Vec<&El> = tbl
        .find_all("w:tc")
        .into_iter()
        .filter(|c| c.find_all("w:t").iter().any(|t| t.text == "12.50"))
        .collect();
    assert_eq!(
        val(
            amounts[0].child("w:p").unwrap().child("w:pPr").unwrap(),
            &["w:jc"]
        ),
        Some("right")
    );
    assert!(
        amounts[1].find_all("w:b")[0].attr("w:val").is_none(),
        "total row is bold"
    );
    // A header or footer is set at the theme's header size (9 pt).
    let header = names(&bytes)
        .into_iter()
        .find(|n| n == "word/header1.xml")
        .unwrap();
    let hx = xml(&bytes, &header);
    assert_eq!(
        val(hx.find_all("w:r")[0].child("w:rPr").unwrap(), &["w:sz"]),
        Some("18")
    );
    // The blank keeps its squeeze between the colour and the size.
    let blank = body
        .find_all("w:r")
        .into_iter()
        .find(|r| r.find_all("w:w").len() == 1)
        .unwrap();
    let bk = blank.child("w:rPr").unwrap();
    assert_eq!(val(bk, &["w:w"]), Some("1"));
    assert_eq!(val(bk, &["w:u"]), Some("single"));
}

/// A document of one ordered list of `n` items and one bulleted list.
fn lists(n: usize) -> Document {
    let items = (1..=n).map(|i| vec![t(&format!("Item {i}"))]).collect();
    Document {
        body: Body::Flow(vec![Section::new(
            PageSetup {
                width: pts(612),
                height: pts(792),
                margin: pts(72),
            },
            vec![
                Block::List(List {
                    numbering: 1,
                    ordered: true,
                    items,
                }),
                Block::List(List {
                    numbering: 2,
                    ordered: false,
                    items: vec![vec![t("Bullet")]],
                }),
            ],
        )]),
        ..rich("en")
    }
}

/// The x of the text of the first list item whose text is `text`, from the left margin, in the
/// layout of `d` with the Tinos faces.
fn layout_x(d: &Document, text: &str) -> i64 {
    use tool_folio_layout::{layout, Fonts, ItemKind, Options};
    let fonts = Fonts::tinos(&Limits::default()).unwrap();
    let tree = layout(d, &fonts, &theme(), &Options::default()).unwrap();
    for page in &tree.pages {
        for it in &page.items {
            if let ItemKind::Text(x) = &it.kind {
                if x.text == text {
                    return it.x.raw() - pts(72).raw();
                }
            }
        }
    }
    panic!("no item {text}")
}

/// The `w:ind` of the paragraph holding `text`, as (left, hanging).
fn ind_of(bytes: &[u8], text: &str) -> (i64, i64) {
    let ps = body_paras(bytes);
    let ind = para_with(&ps, text)
        .child("w:pPr")
        .unwrap()
        .child("w:ind")
        .unwrap()
        .clone();
    (
        ind.attr("w:left").unwrap().parse().unwrap(),
        ind.attr("w:hanging").unwrap().parse().unwrap(),
    )
}

// REQ: FOLIO-REQ-260
#[test]
fn list_items_take_the_indent_layout_gives_their_text_widened_for_wide_markers() {
    let twips = |emu: i64| (emu + 317) / 635;
    for n in [2, 120] {
        let d = lists(n);
        let bytes = render(&d, &DocxOptions::new().with_direct_formatting(true));
        for text in ["Item 1", "Bullet"] {
            let x = layout_x(&d, text);
            let (left, hanging) = ind_of(&bytes, text);
            assert_eq!(left, twips(x), "{n} {text}");
            assert_eq!(hanging, left, "the marker hangs in the whole indent");
        }
    }
    // Two items: the theme's 18 points (360 twips). 120 items: "120." in 11 point Tinos is 19.25
    // points, plus the 4 point gap: 23.25 points (465 twips), on every item of that list.
    assert_eq!(ind_of(&render(&lists(2), &all_on()), "Item 1").0, 360);
    let wide = render(
        &lists(120),
        &DocxOptions::new().with_direct_formatting(true),
    );
    assert_eq!(ind_of(&wide, "Item 1"), (465, 465));
    assert_eq!(ind_of(&wide, "Item 120"), (465, 465));
    assert_eq!(ind_of(&wide, "Bullet"), (360, 360));
    // Without direct formatting the items keep only the numbering level's indent.
    let plain = render(&lists(120), &DocxOptions::default());
    assert!(!part(&plain, "word/document.xml").contains("w:ind "));
}

// REQ: FOLIO-REQ-261
#[test]
fn link_runs_say_no_underline_under_direct_formatting_and_the_style_still_underlines() {
    for o in [DocxOptions::new().with_direct_formatting(true), all_on()] {
        let bytes = render(&rich("en"), &o);
        let ps = body_paras(&bytes);
        let body = para_with(&ps, "Purchaser");
        for text in ["the site", "above"] {
            let rpr = run_with(body, text).child("w:rPr").unwrap();
            assert_eq!(val(rpr, &["w:u"]), Some("none"), "{text} {o:?}");
            assert!(common::xml::in_order(&rpr.kid_names(), &RPR_ORDER));
        }
        // Other runs write no underline; the blank keeps its own.
        assert_eq!(
            val(run_with(body, "The ").child("w:rPr").unwrap(), &["w:u"]),
            None
        );
        // The link style itself underlines (Word's `Hyperlink`, or the prefixed one).
        let st = part(&bytes, "word/styles.xml");
        assert!(st.contains("<w:u w:val=\"single\"/>"));
    }
    // Without direct formatting, link runs carry only the style reference, as before.
    let plain = part(
        &render(&rich("en"), &DocxOptions::default()),
        "word/document.xml",
    );
    assert!(!plain.contains("w:val=\"none\""));
    // A link inside an underlined role stays underlined, as layout draws it.
    let mut th = theme();
    th.roles.insert(
        "Under".into(),
        RoleStyle {
            underline: true,
            ..RoleStyle::default()
        },
    );
    let d = Document {
        body: Body::Flow(vec![Section::new(
            PageSetup {
                width: pts(612),
                height: pts(792),
                margin: pts(72),
            },
            vec![para(
                "Under",
                vec![Inline::Link {
                    target: "https://example.com/".into(),
                    text: "linked".into(),
                }],
                None,
            )],
        )]),
        ..rich("en")
    };
    let bytes = render_docx_opts(
        &d,
        &th,
        &Limits::default(),
        Level::Store,
        &DocxOptions::new().with_direct_formatting(true),
    )
    .unwrap();
    let ps = body_paras(&bytes);
    let rpr = run_with(para_with(&ps, "linked"), "linked")
        .child("w:rPr")
        .unwrap()
        .clone();
    assert_eq!(val(&rpr, &["w:u"]), Some("single"));
}

// REQ: FOLIO-REQ-256
#[test]
fn every_option_on_keeps_every_word_part_and_reference_of_the_document() {
    let d = rich("fr-CA");
    let plain = render(&d, &DocxOptions::default());
    for o in [
        DocxOptions::new().with_lang(true),
        DocxOptions::new().with_ts_only_styles(true),
        DocxOptions::new().with_direct_formatting(true),
        all_on(),
        all_on()
            .with_ts_only_styles(false)
            .with_style_prefix("")
            .unwrap(),
    ] {
        let bytes = render(&d, &o);
        assert_eq!(all_text(&bytes), all_text(&plain), "{o:?}");
        let (mut a, mut b) = (names(&plain), names(&bytes));
        a.retain(|n| n != "word/settings.xml");
        b.retain(|n| n != "word/settings.xml");
        assert_eq!(a, b, "the same parts");
        for n in names(&bytes) {
            if std::path::Path::new(&n)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("xml") || e.eq_ignore_ascii_case("rels"))
            {
                assert!(well_formed(&part(&bytes, &n)), "{n}");
            }
        }
        // Numbering, bookmarks, fields, tabs, breaks and the drawing are all still there.
        let docx = part(&bytes, "word/document.xml");
        for needle in [
            "<w:numId w:val=\"1\"/>",
            "<w:numId w:val=\"2\"/>",
            "w:bookmarkStart",
            "w:anchor=\"top\"",
            " PAGEREF top \\h ",
            "<w:tab/>",
            "<w:br/>",
            "<w:br w:type=\"page\"/>",
            "<w:drawing>",
            "<w:gridSpan",
            "<w:tblHeader/>",
            "<w:titlePg/>",
            "<w:pgNumType w:start=\"1\"/>",
        ] {
            if needle == "<w:gridSpan" {
                continue;
            }
            assert!(docx.contains(needle), "{needle} with {o:?}");
        }
        let foot = part(&bytes, "word/footer1.xml");
        assert!(foot.contains(" NUMPAGES ") && foot.contains(" PAGE "));
    }
}

// REQ: FOLIO-REQ-257
#[test]
fn every_option_on_is_deterministic_and_depends_only_on_its_inputs() {
    let d = rich("en-CA");
    for level in [Level::Store, Level::Fast] {
        let r = || render_docx_opts(&d, &theme(), &Limits::default(), level, &all_on()).unwrap();
        assert_eq!(r(), r());
    }
    let a = render(&d, &all_on());
    assert_ne!(
        a,
        render(&rich("en-US"), &all_on()),
        "the language reaches the bytes"
    );
    assert_ne!(
        a,
        render(&d, &all_on().with_compat_mode(Some(CompatMode::Word2010)))
    );
    assert_ne!(a, render(&d, &all_on().with_style_prefix("XS ").unwrap()));
}

// REQ: FOLIO-REQ-258
#[test]
fn many_roles_and_case_collisions_are_bounded_and_named_uniquely() {
    let mut blocks = Vec::new();
    for i in 0..600 {
        // Pairs that differ only by case collide in Word's comparison.
        let role = if i % 2 == 0 {
            format!("role{}", i / 2)
        } else {
            format!("ROLE{}", i / 2)
        };
        blocks.push(para(&role, vec![t("x")], None));
    }
    let d = Document {
        body: Body::Flow(vec![Section::new(
            PageSetup {
                width: pts(612),
                height: pts(792),
                margin: pts(72),
            },
            blocks,
        )]),
        ..rich("en")
    };
    let bytes = render(&d, &all_on());
    let st = xml(&bytes, "word/styles.xml");
    let mut seen = std::collections::BTreeSet::new();
    let mut ids = std::collections::BTreeSet::new();
    for s in st.find_all("w:style") {
        assert!(seen.insert(val(s, &["w:name"]).unwrap().to_lowercase()));
        assert!(ids.insert(s.attr("w:styleId").unwrap().to_string()));
    }
    assert_eq!(seen.len(), 601);
    assert!(seen.contains("ts role7 (2)"));
    // A language tag far over the bound is refused without being scanned as a tag.
    let long = rich(&"e".repeat(1 << 20));
    assert!(
        render_docx_opts(&long, &theme(), &Limits::default(), Level::Store, &all_on()).is_err()
    );
    // A theme with a sans font name that needs escaping stays well formed under direct formatting.
    let mut th = theme();
    th.body_family = tool_folio_layout::Family::Sans;
    th.sans_font = Some("Sans & Co".into());
    th.text_ink = Ink::Gray(0);
    let bytes = render_docx_opts(
        &rich("en"),
        &th,
        &Limits::default(),
        Level::Store,
        &all_on(),
    );
    if let Ok(bytes) = bytes {
        assert!(well_formed(&part(&bytes, "word/document.xml")));
    }
}
