// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! DOCX formatting of F5.10: role styles with fonts, sizes, italic, alignment, indent and
//! spacing in `styles.xml`; paragraph alignment; cell borders by row role; cell indent; spacers.
//! The XML is parsed with the reader in `common/xml.rs` and checked against the child order of
//! ECMA-376.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::unwrap_used,
    clippy::panic,
    clippy::type_complexity,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    clippy::similar_names,
    clippy::many_single_char_names
)]

mod common;

use common::xml::{in_order, parse, El};
use common::{part, well_formed};
use tool_folio_codec::Level;
use tool_folio_core::{Emu, Limits, EMU_PER_POINT};
use tool_folio_docx::{render_docx, render_docx_themed};
use tool_folio_fonts_tinos as tinos;
use tool_folio_ir::{
    Align, Block, Body, Cell, CellValue, ColWidth, ColumnSpec, Document, Inline, Meta, PageSetup,
    Pagination, Para, Row, RowRole, Section, Table,
};
use tool_folio_layout::{Family, ParaStyle, RoleStyle, Theme};

const PT: i64 = EMU_PER_POINT;

fn pts(n: i64) -> Emu {
    Emu::from_raw(n * PT)
}

fn doc(blocks: Vec<Block>) -> Document {
    Document {
        meta: Meta {
            title: "T".into(),
            author: "A".into(),
            date: "2026-11-22".into(),
            lang: "en".into(),
        },
        body: Body::Flow(vec![Section::new(
            PageSetup {
                width: pts(612),
                height: pts(792),
                margin: pts(72),
            },
            blocks,
        )]),
    }
}

fn para(role: &str, text: &str, align: Option<Align>) -> Block {
    Block::Para(Para {
        role: role.into(),
        inlines: vec![Inline::Text(text.into())],
        pagination: Pagination::default(),
        align,
    })
}

fn themed(d: &Document, th: &Theme) -> Vec<u8> {
    render_docx_themed(d, th, &Limits::default(), Level::Store).unwrap()
}

fn styles_of(d: &Document, th: &Theme) -> El {
    let bytes = themed(d, th);
    let xml = part(&bytes, "word/styles.xml");
    assert!(well_formed(&xml));
    parse(&xml)
}

fn style<'a>(root: &'a El, id: &str) -> &'a El {
    root.find_all("w:style")
        .into_iter()
        .find(|s| s.attr("w:styleId") == Some(id))
        .unwrap_or_else(|| panic!("no style {id}"))
}

const PPR_ORDER: [&str; 13] = [
    "w:pStyle",
    "w:keepNext",
    "w:keepLines",
    "w:pageBreakBefore",
    "w:widowControl",
    "w:numPr",
    "w:pBdr",
    "w:spacing",
    "w:ind",
    "w:jc",
    "w:outlineLvl",
    "w:rPr",
    "w:sectPr",
];
const RPR_ORDER: [&str; 9] = [
    "w:rStyle",
    "w:rFonts",
    "w:b",
    "w:i",
    "w:color",
    "w:sz",
    "w:highlight",
    "w:u",
    "w:vertAlign",
];

fn role_theme() -> Theme {
    let mut t = Theme::standard();
    t.body_family = Family::Serif;
    t.roles.insert(
        "legal".into(),
        RoleStyle {
            para: ParaStyle {
                align: Some(Align::Justify),
                indent_left: Emu::from_raw(180_340),
                first_line: pts(-7),
                space_before: Some(pts(3)),
                space_after: Some(pts(8)),
                leading: Some(pts(14)),
                keep_with_next: true,
                keep_lines: true,
                boxed: false,
            },
            ..RoleStyle::default()
        },
    );
    t.roles.insert(
        "see".into(),
        RoleStyle {
            italic: true,
            ..RoleStyle::default()
        },
    );
    t.roles.insert(
        "label".into(),
        RoleStyle {
            bold: true,
            italic: true,
            underline: true,
            size: Some(pts(9)),
            ink: Some(tool_folio_core::Ink::Rgb(5, 99, 193)),
            family: Some(Family::Sans),
            ..RoleStyle::default()
        },
    );
    t.roles.insert(
        "plain-serif".into(),
        RoleStyle {
            family: Some(Family::Serif),
            ..RoleStyle::default()
        },
    );
    t
}

fn role_doc() -> Document {
    doc(vec![
        para("legal", "Whereas", None),
        Block::Para(Para {
            role: "plain-serif".into(),
            inlines: vec![
                Inline::Run {
                    role: "see".into(),
                    text: "see notes".into(),
                },
                Inline::Run {
                    role: "label".into(),
                    text: "tag".into(),
                },
            ],
            pagination: Pagination::default(),
            align: None,
        }),
    ])
}

// REQ: FOLIO-REQ-120
#[test]
fn role_styles_carry_fonts_sizes_italic_alignment_indent_and_spacing() {
    let root = styles_of(&role_doc(), &role_theme());
    // The paragraph role: keep rules, spacing, indent, alignment, in schema order.
    let legal = style(&root, "TSP_legal");
    assert_eq!(
        legal.child("w:basedOn").unwrap().attr("w:val"),
        Some("Normal")
    );
    let ppr = legal.child("w:pPr").unwrap();
    assert_eq!(
        ppr.kid_names(),
        ["w:keepNext", "w:keepLines", "w:spacing", "w:ind", "w:jc"]
    );
    assert!(in_order(&ppr.kid_names(), &PPR_ORDER));
    let sp = ppr.child("w:spacing").unwrap();
    assert_eq!(sp.attr("w:before"), Some("60"));
    assert_eq!(sp.attr("w:after"), Some("160"));
    assert_eq!(sp.attr("w:line"), Some("280"), "14 pt exact leading");
    assert_eq!(sp.attr("w:lineRule"), Some("exact"));
    let ind = ppr.child("w:ind").unwrap();
    assert_eq!(ind.attr("w:left"), Some("284"), "14.2 pt");
    assert_eq!(ind.attr("w:hanging"), Some("140"));
    assert_eq!(ind.attr("w:firstLine"), None);
    assert_eq!(ppr.child("w:jc").unwrap().attr("w:val"), Some("both"));
    assert!(
        legal.child("w:rPr").is_none(),
        "no run formatting asked for"
    );
    // An italic character role.
    let see = style(&root, "TSC_see");
    let rpr = see.child("w:rPr").unwrap();
    assert_eq!(rpr.kid_names(), ["w:i"]);
    // Every property of a character role, with a sans family in a serif document.
    let label = style(&root, "TSC_label");
    let rpr = label.child("w:rPr").unwrap();
    assert_eq!(
        rpr.kid_names(),
        ["w:rFonts", "w:b", "w:i", "w:color", "w:sz", "w:u"]
    );
    assert!(in_order(&rpr.kid_names(), &RPR_ORDER));
    assert_eq!(
        rpr.child("w:rFonts").unwrap().attr("w:ascii"),
        Some("Arial")
    );
    assert_eq!(rpr.child("w:color").unwrap().attr("w:val"), Some("0563C1"));
    assert_eq!(rpr.child("w:sz").unwrap().attr("w:val"), Some("18"));
    assert_eq!(rpr.child("w:u").unwrap().attr("w:val"), Some("single"));
    assert!(
        label.child("w:pPr").is_none(),
        "a character style has no paragraph part"
    );
    // A serif role in a serif document needs no font of its own (the defaults carry it).
    let plain = style(&root, "TSP_plain_2Dserif");
    assert!(plain.child("w:rPr").is_none());
}

// REQ: FOLIO-REQ-120
#[test]
fn the_serif_family_is_times_new_roman_and_the_defaults_follow_the_theme() {
    assert_eq!(tinos::SUBSTITUTE_FOR, "Times New Roman");
    let root = styles_of(&role_doc(), &role_theme());
    let defaults = root.child("w:docDefaults").unwrap();
    let rpr = defaults
        .child("w:rPrDefault")
        .unwrap()
        .child("w:rPr")
        .unwrap();
    let f = rpr.child("w:rFonts").unwrap();
    for a in ["w:ascii", "w:hAnsi", "w:cs"] {
        assert_eq!(f.attr(a), Some("Times New Roman"), "{a}");
    }
    assert_eq!(rpr.child("w:sz").unwrap().attr("w:val"), Some("22"));
    // A sans body names no font (the default stays as it is) and takes the body size.
    let mut sans = Theme::standard();
    sans.body_size = pts(10);
    let root = styles_of(&role_doc(), &sans);
    let rpr = root
        .child("w:docDefaults")
        .unwrap()
        .child("w:rPrDefault")
        .unwrap()
        .child("w:rPr")
        .unwrap();
    assert!(rpr.child("w:rFonts").is_none());
    assert_eq!(rpr.child("w:sz").unwrap().attr("w:val"), Some("20"));
    // A serif role in a sans document names the font itself.
    let mut t = Theme::standard();
    t.roles.insert(
        "plain-serif".into(),
        RoleStyle {
            family: Some(Family::Serif),
            ..RoleStyle::default()
        },
    );
    let root = styles_of(&role_doc(), &t);
    let rpr = style(&root, "TSP_plain_2Dserif").child("w:rPr").unwrap();
    assert_eq!(
        rpr.child("w:rFonts").unwrap().attr("w:ascii"),
        Some("Times New Roman")
    );
    // Headings take the theme's sizes and spacing.
    let h1 = style(&root, "Heading1");
    assert_eq!(
        h1.child("w:rPr")
            .unwrap()
            .child("w:sz")
            .unwrap()
            .attr("w:val"),
        Some("48")
    );
    let sp = h1.child("w:pPr").unwrap().child("w:spacing").unwrap();
    assert_eq!(
        (sp.attr("w:before"), sp.attr("w:after")),
        (Some("240"), Some("120"))
    );
    assert!(in_order(
        &h1.child("w:pPr").unwrap().kid_names(),
        &PPR_ORDER
    ));
}

// REQ: FOLIO-REQ-120
#[test]
fn a_role_the_theme_does_not_define_stays_an_empty_style_and_unthemed_output_is_unchanged() {
    let d = role_doc();
    let bytes = render_docx(&d, &Limits::default()).unwrap();
    let root = parse(&part(&bytes, "word/styles.xml"));
    for id in ["TSP_legal", "TSC_see", "TSC_label"] {
        assert_eq!(
            style(&root, id).kid_names(),
            ["w:name", "w:basedOn"][..style(&root, id).kids.len()]
        );
    }
    assert!(style(&root, "TSC_see").child("w:rPr").is_none());
    let h1 = style(&root, "Heading1");
    assert_eq!(h1.child("w:rPr").unwrap().kid_names(), ["w:b"]);
    // A role missing from a theme: the style is empty.
    let root = styles_of(&d, &Theme::standard());
    assert!(style(&root, "TSP_legal").child("w:pPr").is_none());
    assert!(style(&root, "TSC_see").child("w:rPr").is_none());
    // The "strong" role of the standard theme is bold in the style now.
    let strong = doc(vec![para("strong", "x", None)]);
    let root = styles_of(&strong, &Theme::standard());
    assert_eq!(
        style(&root, "TSP_strong")
            .child("w:rPr")
            .unwrap()
            .kid_names(),
        ["w:b"]
    );
}

// REQ: FOLIO-REQ-120
#[test]
fn a_paragraphs_own_alignment_is_a_justification_after_the_pagination_properties() {
    for (a, want) in [
        (Align::Left, "left"),
        (Align::Right, "right"),
        (Align::Center, "center"),
        (Align::Justify, "both"),
    ] {
        let d = doc(vec![Block::Para(Para {
            role: "legal".into(),
            inlines: vec![Inline::Text("x".into())],
            pagination: Pagination {
                keep_with_next: true,
                widow_orphan: true,
                page_break_before: true,
            },
            align: Some(a),
        })]);
        // Without a theme as well as with one.
        for bytes in [
            render_docx(&d, &Limits::default()).unwrap(),
            themed(&d, &role_theme()),
        ] {
            let root = parse(&part(&bytes, "word/document.xml"));
            let p = root.find_all("w:p")[0];
            let ppr = p.child("w:pPr").unwrap();
            assert_eq!(
                ppr.kid_names(),
                [
                    "w:pStyle",
                    "w:keepNext",
                    "w:pageBreakBefore",
                    "w:widowControl",
                    "w:jc"
                ]
            );
            assert!(in_order(&ppr.kid_names(), &PPR_ORDER));
            assert_eq!(ppr.child("w:jc").unwrap().attr("w:val"), Some(want));
        }
    }
    // No alignment: no `w:jc`, as before.
    let bytes = render_docx(&doc(vec![para("", "x", None)]), &Limits::default()).unwrap();
    assert!(!part(&bytes, "word/document.xml").contains("w:jc"));
}

fn spacer_gaps(d: &Document) -> Vec<String> {
    let bytes = render_docx(d, &Limits::default()).unwrap();
    let root = parse(&part(&bytes, "word/document.xml"));
    root.find_all("w:spacing")
        .iter()
        .map(|s| {
            format!(
                "{}/{}/{}/{}",
                s.attr("w:before").unwrap(),
                s.attr("w:after").unwrap(),
                s.attr("w:line").unwrap(),
                s.attr("w:lineRule").unwrap()
            )
        })
        .collect()
}

// REQ: FOLIO-REQ-121
#[test]
fn a_spacer_is_an_empty_paragraph_with_an_exact_line_height() {
    let d = doc(vec![
        para("", "a", None),
        Block::Spacer(Emu::from_raw(180_340)),
        Block::Spacer(pts(12)),
        Block::Spacer(Emu::ZERO),
        para("", "b", None),
    ]);
    assert_eq!(spacer_gaps(&d), ["0/0/284/exact", "0/0/240/exact"]);
    let bytes = render_docx(&d, &Limits::default()).unwrap();
    let root = parse(&part(&bytes, "word/document.xml"));
    let paras = root.find_all("w:p");
    assert_eq!(
        paras.len(),
        4,
        "a, two spacers, b; the zero spacer writes nothing"
    );
    assert!(paras[1].child("w:r").is_none() && paras[1].child("w:t").is_none());
}

fn cell(text: &str, number: bool, span: u32, indent: u8) -> Cell {
    Cell {
        value: match (text.is_empty(), number) {
            (true, _) => CellValue::Empty,
            (false, true) => CellValue::Number(text.into()),
            (false, false) => CellValue::Text(text.into()),
        },
        span,
        role: String::new(),
        align: None,
        indent,
    }
}

fn spec(p: u32) -> ColumnSpec {
    ColumnSpec {
        width: ColWidth::Percent(p),
        align: None,
    }
}

fn statement(rules_from_col: Option<u32>) -> Document {
    let row = |role, label: &str, indent, amount: &str| Row {
        cells: vec![
            cell(label, false, 1, indent),
            cell("", false, 1, 0),
            cell(amount, true, 1, 0),
        ],
        can_split: true,
        role,
    };
    doc(vec![Block::Table(Table {
        columns: 3,
        column_specs: vec![spec(6000), spec(1500), spec(2500)],
        repeat_header_rows: 1,
        rows: vec![
            row(RowRole::Body, "Statement", 0, "2026"),
            row(RowRole::Banner, "Assets", 0, ""),
            row(RowRole::Opening, "Opening", 0, "100.00"),
            row(RowRole::Body, "Cash", 2, "250.00"),
            row(RowRole::Subtotal, "Current assets", 0, "250.00"),
            row(RowRole::Total, "Total assets", 0, "350.00"),
        ],
        rules_from_col,
    })])
}

/// The `w:tcBorders` of every cell of every row.
fn borders(d: &Document, th: Option<&Theme>) -> Vec<Vec<Option<Vec<(String, String, String)>>>> {
    let bytes = match th {
        Some(t) => themed(d, t),
        None => render_docx(d, &Limits::default()).unwrap(),
    };
    let root = parse(&part(&bytes, "word/document.xml"));
    root.find_all("w:tr")
        .iter()
        .map(|tr| {
            tr.kids
                .iter()
                .filter(|k| k.name == "w:tc")
                .map(|tc| {
                    let tcpr = tc.child("w:tcPr").unwrap();
                    assert!(in_order(
                        &tcpr.kid_names(),
                        &["w:tcW", "w:gridSpan", "w:tcBorders"]
                    ));
                    tcpr.child("w:tcBorders").map(|b| {
                        b.kids
                            .iter()
                            .map(|e| {
                                (
                                    e.name.clone(),
                                    e.attr("w:val").unwrap().to_string(),
                                    format!(
                                        "{}/{}/{}",
                                        e.attr("w:sz").unwrap(),
                                        e.attr("w:space").unwrap(),
                                        e.attr("w:color").unwrap()
                                    ),
                                )
                            })
                            .collect()
                    })
                })
                .collect()
        })
        .collect()
}

// REQ: FOLIO-REQ-121
#[test]
fn cell_borders_follow_the_row_role_and_only_the_columns_from_the_rule_column() {
    for th in [None, Some(Theme::formal()), Some(Theme::standard())] {
        let b = borders(&statement(Some(2)), th.as_ref());
        // Rows 0 to 3 (body, banner, opening, body): no borders in any cell.
        for r in &b[..4] {
            assert!(r.iter().all(Option::is_none), "{r:?}");
        }
        let top = (
            "w:top".to_string(),
            "single".to_string(),
            "4/0/000000".to_string(),
        );
        let bottom = (
            "w:bottom".to_string(),
            "double".to_string(),
            "4/0/000000".to_string(),
        );
        // The subtotal: the money cell only, a single rule above.
        assert_eq!(b[4], [None, None, Some(vec![top.clone()])]);
        // The total: a single rule above and a double rule below, again over the money cell only.
        assert_eq!(b[5], [None, None, Some(vec![top.clone(), bottom])]);
    }
    // Without `rules_from_col` every cell of a ruled row carries the rule.
    let b = borders(&statement(None), Some(&Theme::formal()));
    assert!(b[4].iter().all(Option::is_some));
    assert!(b[5].iter().all(Option::is_some));
    assert!(b[3].iter().all(Option::is_none));
}

// REQ: FOLIO-REQ-121
#[test]
fn rule_weights_and_colour_come_from_the_theme() {
    let mut th = Theme::formal();
    th.table.single = pts(1);
    th.table.double = Emu::from_raw(PT * 3 / 2);
    th.table.ink = tool_folio_core::Ink::Rgb(10, 20, 30);
    // The rules (a double rule is 2 x 1.5 + 1 = 4 pt) must fit the cell padding, as layout requires.
    th.cell_padding = pts(5);
    let b = borders(&statement(Some(2)), Some(&th));
    let total = b[5][2].clone().unwrap();
    assert_eq!(total[0].2, "8/0/0A141E");
    assert_eq!(total[1].2, "12/0/0A141E");
}

// REQ: FOLIO-REQ-121
#[test]
fn cell_indent_is_a_left_indent_of_the_theme_step_per_level() {
    let d = statement(Some(2));
    for (th, step) in [(None, 180), (Some(Theme::formal()), 180)] {
        let bytes = match &th {
            Some(t) => themed(&d, t),
            None => render_docx(&d, &Limits::default()).unwrap(),
        };
        let root = parse(&part(&bytes, "word/document.xml"));
        let inds = root.find_all("w:ind");
        assert_eq!(inds.len(), 1, "only the indented cell has an indent");
        assert_eq!(
            inds[0].attr("w:left"),
            Some((2 * step).to_string().as_str())
        );
        assert_eq!(inds[0].attr("w:hanging"), None);
    }
    let mut th = Theme::formal();
    th.cell_indent_step = pts(12);
    let root = parse(&part(&themed(&d, &th), "word/document.xml"));
    assert_eq!(root.find_all("w:ind")[0].attr("w:left"), Some("480"));
    // The paragraph's properties keep the schema order: style, indent, alignment.
    let cells = root.find_all("w:tc");
    for tc in cells {
        let ppr = tc.child("w:p").unwrap().child("w:pPr").unwrap();
        assert!(
            in_order(&ppr.kid_names(), &PPR_ORDER),
            "{:?}",
            ppr.kid_names()
        );
    }
}

// REQ: FOLIO-REQ-121
#[test]
fn row_styles_and_header_rows_are_run_properties_in_a_themed_document() {
    let d = statement(Some(2));
    let root = parse(&part(&themed(&d, &Theme::formal()), "word/document.xml"));
    let rows = root.find_all("w:tr");
    let bold_runs = |tr: &El| {
        tr.find_all("w:r")
            .iter()
            .filter(|r| r.child("w:rPr").is_some_and(|p| p.child("w:b").is_some()))
            .count()
    };
    assert_eq!(
        bold_runs(rows[0]),
        2,
        "the header row is bold (two cells with text)"
    );
    assert_eq!(bold_runs(rows[1]), 1, "the banner");
    assert_eq!(bold_runs(rows[2]), 0, "opening balance");
    assert_eq!(bold_runs(rows[3]), 0, "ordinary row");
    assert_eq!(bold_runs(rows[4]), 0, "subtotal");
    assert_eq!(bold_runs(rows[5]), 2, "total");
    // Without a theme nothing is bold.
    let plain = parse(&part(
        &render_docx(&d, &Limits::default()).unwrap(),
        "word/document.xml",
    ));
    assert!(plain.find_all("w:rPr").is_empty());
}

// REQ: FOLIO-REQ-120
#[test]
fn themed_output_is_deterministic_and_reads_back_when_deflated() {
    let d = role_doc();
    let th = role_theme();
    let a = themed(&d, &th);
    assert_eq!(a, themed(&d, &th));
    let z = render_docx_themed(&d, &th, &Limits::default(), Level::Default).unwrap();
    for name in ["word/document.xml", "word/styles.xml"] {
        assert_eq!(part(&a, name), part(&z, name), "{name}");
    }
    // A theme that fails its own check is refused.
    let mut bad = Theme::standard();
    bad.body_size = Emu::ZERO;
    assert!(render_docx_themed(&d, &bad, &Limits::default(), Level::Store).is_err());
}

#[test]
fn a_boxed_role_writes_a_paragraph_border_in_schema_order_with_the_table_rule() {
    let mut t = Theme::formal();
    t.roles.insert(
        "caveat".into(),
        RoleStyle {
            para: ParaStyle {
                boxed: true,
                space_after: Some(pts(4)),
                align: Some(Align::Justify),
                ..ParaStyle::default()
            },
            ..RoleStyle::default()
        },
    );
    let root = styles_of(&doc(vec![para("caveat", "x", None)]), &t);
    let ppr = style(&root, "TSP_caveat").child("w:pPr").unwrap();
    let bdr = ppr.child("w:pBdr").unwrap();
    for side in ["w:top", "w:left", "w:bottom", "w:right"] {
        let e = bdr.child(side).unwrap();
        assert_eq!(e.attr("w:val"), Some("single"), "{side}");
        assert_eq!(
            e.attr("w:sz"),
            Some("4"),
            "half a point, in eighths: {side}"
        );
        assert_eq!(e.attr("w:color"), Some("000000"), "{side}");
    }
    assert!(in_order(&ppr.kid_names(), &PPR_ORDER));
    // A role that is not boxed writes no border.
    let root = styles_of(&doc(vec![para("plain", "x", None)]), &Theme::formal());
    assert!(!part(
        &themed(&doc(vec![para("plain", "x", None)]), &Theme::formal()),
        "word/styles.xml"
    )
    .contains("w:pBdr"));
    drop(root);
}

#[test]
fn a_named_sans_font_is_written_for_sans_roles_and_for_a_sans_body() {
    let mut t = Theme::formal();
    t.sans_font = Some("Calibri".into());
    t.body_family = Family::Serif;
    t.roles.insert(
        "label".into(),
        RoleStyle {
            family: Some(Family::Sans),
            ..RoleStyle::default()
        },
    );
    let root = styles_of(&doc(vec![para("label", "x", None)]), &t);
    let f = style(&root, "TSP_label")
        .child("w:rPr")
        .unwrap()
        .child("w:rFonts")
        .unwrap();
    assert_eq!(f.attr("w:ascii"), Some("Calibri"));
    // A sans body with a named face names it as the document default; without one it names nothing.
    t.body_family = Family::Sans;
    let root = styles_of(&doc(vec![para("label", "x", None)]), &t);
    let d = root
        .child("w:docDefaults")
        .unwrap()
        .child("w:rPrDefault")
        .unwrap()
        .child("w:rPr")
        .unwrap();
    assert_eq!(
        d.child("w:rFonts").unwrap().attr("w:ascii"),
        Some("Calibri")
    );
    t.sans_font = None;
    let root = styles_of(&doc(vec![para("label", "x", None)]), &t);
    let d = root
        .child("w:docDefaults")
        .unwrap()
        .child("w:rPrDefault")
        .unwrap()
        .child("w:rPr")
        .unwrap();
    assert!(d.child("w:rFonts").is_none());
    // A serif role is still Times New Roman whatever the sans face is called.
    let mut t = Theme::formal();
    t.sans_font = Some("Calibri".into());
    t.roles.insert(
        "s".into(),
        RoleStyle {
            family: Some(Family::Serif),
            ..RoleStyle::default()
        },
    );
    let root = styles_of(&doc(vec![para("s", "x", None)]), &t);
    assert_eq!(
        style(&root, "TSP_s")
            .child("w:rPr")
            .unwrap()
            .child("w:rFonts")
            .unwrap()
            .attr("w:ascii"),
        Some("Times New Roman")
    );
}

#[test]
fn a_themed_table_keeps_the_theme_padding_above_and_below_the_text() {
    let cell = |t: &str| Cell {
        value: CellValue::Text(t.into()),
        span: 1,
        role: String::new(),
        align: None,
        indent: 0,
    };
    let table = Block::Table(Table {
        columns: 1,
        column_specs: vec![],
        repeat_header_rows: 0,
        rows: vec![Row {
            cells: vec![cell("a")],
            can_split: true,
            role: RowRole::Body,
        }],
        rules_from_col: None,
    });
    let d = doc(vec![table]);
    let mut t = Theme::formal();
    t.cell_padding = pts(2);
    let xml = part(&themed(&d, &t), "word/document.xml");
    assert!(xml.contains("<w:tblCellMar><w:top w:w=\"40\" w:type=\"dxa\"/><w:bottom w:w=\"40\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr>"), "{xml}");
    let plain = part(
        &render_docx(&d, &Limits::default()).unwrap(),
        "word/document.xml",
    );
    assert!(
        !plain.contains("tblCellMar"),
        "an unthemed table is written as before"
    );
}
