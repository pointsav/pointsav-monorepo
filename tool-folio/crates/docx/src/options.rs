// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Opt-in switches of the DOCX writer. The default switches nothing on, and the bytes are then
//! exactly those of a writer without this type.

use tool_folio_core::{FolioError, Result};

/// The Word layout version a document asks for (`w:compatSetting` `compatibilityMode` in
/// `word/settings.xml`). Word opens a file below its own version in compatibility mode. New
/// versions may be added: match with a wildcard arm.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompatMode {
    /// 11: Word 2003.
    Word2003,
    /// 12: Word 2007.
    Word2007,
    /// 14: Word 2010.
    Word2010,
    /// 15: Word 2013 and later.
    Word2013,
}

impl CompatMode {
    /// The number written as `w:val`.
    #[must_use]
    pub fn value(self) -> u8 {
        match self {
            Self::Word2003 => 11,
            Self::Word2007 => 12,
            Self::Word2010 => 14,
            Self::Word2013 => 15,
        }
    }

    /// The mode whose number is `v`.
    ///
    /// # Errors
    /// `Invalid` for any number but 11, 12, 14 and 15.
    pub fn from_value(v: u32) -> Result<Self> {
        match v {
            11 => Ok(Self::Word2003),
            12 => Ok(Self::Word2007),
            14 => Ok(Self::Word2010),
            15 => Ok(Self::Word2013),
            _ => Err(FolioError::Invalid(
                "compatibility mode must be 11, 12, 14 or 15",
            )),
        }
    }
}

/// Longest style-name prefix, in characters.
pub const MAX_STYLE_PREFIX_CHARS: usize = 32;
/// Longest style name, in characters (Word's own limit is 253).
pub const MAX_STYLE_NAME_CHARS: usize = 253;
/// Longest language tag, in bytes: the longest tag of the accepted shape (a three-letter language,
/// a script, a three-digit region and two eight-character variants: 3 + 5 + 4 + 9 + 9). A longer
/// tag cannot have the shape, so it is refused before any subtag is read.
pub const MAX_LANG_TAG_BYTES: usize = 30;

/// The prefix of role style names when none is set: a role `Body` is the style `TS Body`.
const DEFAULT_PREFIX: &str = "TS ";

/// Document-level switches of the DOCX writer (`render_docx_opts`, facade `Options::docx`). The
/// default switches nothing on, and the bytes are those of `render_docx_themed`. Build with
/// `DocxOptions::new().with_...`. New switches may be added; each is off by default.
#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocxOptions {
    /// Write the document's language (`Meta::lang`) as `w:lang`: in the document defaults, in
    /// every paragraph and character style, and (with `direct_formatting`) on every run and
    /// paragraph mark. The tag must be a BCP 47 language tag of the shape `ll[-Ssss][-RR|-999]`
    /// with up to two different variants, at most 30 bytes.
    pub lang: bool,
    /// Write `w:compat` with the `compatibilityMode` setting in `word/settings.xml`.
    pub compat_mode: Option<CompatMode>,
    /// Write only the styles the document uses: `Normal` (the default paragraph style Word
    /// needs) and one prefixed style per role, heading level, list and link in use. Headings,
    /// list items and links then use the prefixed styles `<prefix>Heading n`,
    /// `<prefix>List Paragraph` and `<prefix>Hyperlink` instead of Word's built-in ones.
    pub ts_only_styles: bool,
    /// The prefix of every role style name, `TS ` when `None`. Its ASCII letters and digits also
    /// start the style ids (`TS ` gives the ids of earlier versions).
    pub style_prefix: Option<String>,
    /// Write explicit paragraph and run properties on every text paragraph and run, in addition
    /// to the style reference: alignment, indent, spacing and line height on the paragraph, and
    /// font, bold, italic, colour and size on each run and on the paragraph mark, as the layout
    /// engine sets them.
    pub direct_formatting: bool,
}

impl DocxOptions {
    /// Every switch off.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Write `Meta::lang` as the document language.
    #[must_use]
    pub fn with_lang(mut self, on: bool) -> Self {
        self.lang = on;
        self
    }

    /// Ask for a Word layout version (`None` writes no compatibility setting).
    #[must_use]
    pub fn with_compat_mode(mut self, mode: Option<CompatMode>) -> Self {
        self.compat_mode = mode;
        self
    }

    /// Write only the document's own prefixed styles and `Normal`.
    #[must_use]
    pub fn with_ts_only_styles(mut self, on: bool) -> Self {
        self.ts_only_styles = on;
        self
    }

    /// Set the style-name prefix.
    ///
    /// # Errors
    /// `Limit` for a prefix over [`MAX_STYLE_PREFIX_CHARS`] characters; `Invalid` for one with a
    /// control, bidirectional or invisible character, or one XML cannot carry.
    pub fn with_style_prefix(mut self, prefix: &str) -> Result<Self> {
        check_prefix(prefix)?;
        self.style_prefix = Some(prefix.to_string());
        Ok(self)
    }

    /// Write explicit paragraph and run properties.
    #[must_use]
    pub fn with_direct_formatting(mut self, on: bool) -> Self {
        self.direct_formatting = on;
        self
    }

    /// The checks the writer applies to the options alone (the language tag is checked against
    /// the document when it is rendered).
    ///
    /// # Errors
    /// As [`DocxOptions::with_style_prefix`], and `Invalid` for `ts_only_styles` with a prefix
    /// that is empty or only spaces (the writer's own heading, list and link styles would then
    /// take Word's built-in names).
    pub fn check(&self) -> Result<()> {
        self.style_prefix.as_deref().map_or(Ok(()), check_prefix)?;
        if self.ts_only_styles
            && self
                .style_prefix
                .as_deref()
                .is_some_and(|p| p.trim_matches(' ').is_empty())
        {
            return Err(FolioError::Invalid(
                "ts_only_styles needs a style prefix that is not empty",
            ));
        }
        Ok(())
    }
}

/// The options as the writer uses them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Resolved {
    /// The checked language tag, when it is written.
    pub(crate) lang: Option<String>,
    /// The compatibility mode number, when it is written.
    pub(crate) compat: Option<u8>,
    /// Only the document's own styles.
    pub(crate) ts_only: bool,
    /// Prefix of role style names.
    pub(crate) prefix: String,
    /// Prefix of style ids: the ASCII letters and digits of `prefix`.
    pub(crate) id_prefix: String,
    /// Check style names for control and invisible characters and length.
    pub(crate) check_names: bool,
    /// Explicit paragraph and run properties.
    pub(crate) direct: bool,
}

impl Default for Resolved {
    fn default() -> Self {
        Self {
            lang: None,
            compat: None,
            ts_only: false,
            prefix: DEFAULT_PREFIX.to_string(),
            id_prefix: "TS".to_string(),
            check_names: false,
            direct: false,
        }
    }
}

/// Check `o` and resolve it for a document whose language is `lang`.
///
/// # Errors
/// As [`DocxOptions::check`], and `Invalid` when `o.lang` is set and `lang` is not a language
/// tag of the accepted shape.
pub(crate) fn resolve(o: &DocxOptions, lang: &str) -> Result<Resolved> {
    o.check()?;
    if o.lang {
        check_lang_tag(lang)?;
    }
    let prefix = o.style_prefix.as_deref().unwrap_or(DEFAULT_PREFIX);
    Ok(Resolved {
        lang: o.lang.then(|| lang.to_string()),
        compat: o.compat_mode.map(CompatMode::value),
        ts_only: o.ts_only_styles,
        prefix: prefix.to_string(),
        id_prefix: prefix.chars().filter(char::is_ascii_alphanumeric).collect(),
        check_names: o.ts_only_styles || o.style_prefix.is_some(),
        direct: o.direct_formatting,
    })
}

/// Word's built-in style names, compared without regard to case (Word's own comparison). This is a
/// list, not a schema: the names Word gives its built-in and latent styles (the English names
/// stored in `w:name`), so that no style this writer names takes one of them. Word may add more.
const BUILTIN_STYLE_NAMES: &[&str] = &[
    "Normal",
    "Heading 1",
    "Heading 2",
    "Heading 3",
    "Heading 4",
    "Heading 5",
    "Heading 6",
    "Heading 7",
    "Heading 8",
    "Heading 9",
    "Index 1",
    "Index 2",
    "Index 3",
    "Index 4",
    "Index 5",
    "Index 6",
    "Index 7",
    "Index 8",
    "Index 9",
    "TOC 1",
    "TOC 2",
    "TOC 3",
    "TOC 4",
    "TOC 5",
    "TOC 6",
    "TOC 7",
    "TOC 8",
    "TOC 9",
    "Normal Indent",
    "Footnote Text",
    "Annotation Text",
    "Header",
    "Footer",
    "Index Heading",
    "Caption",
    "Table of Figures",
    "Envelope Address",
    "Envelope Return",
    "Footnote Reference",
    "Annotation Reference",
    "Line Number",
    "Page Number",
    "Endnote Reference",
    "Endnote Text",
    "Table of Authorities",
    "Macro Text",
    "TOA Heading",
    "List",
    "List Bullet",
    "List Number",
    "List 2",
    "List 3",
    "List 4",
    "List 5",
    "List Bullet 2",
    "List Bullet 3",
    "List Bullet 4",
    "List Bullet 5",
    "List Number 2",
    "List Number 3",
    "List Number 4",
    "List Number 5",
    "Title",
    "Closing",
    "Signature",
    "Default Paragraph Font",
    "Body Text",
    "Body Text Indent",
    "List Continue",
    "List Continue 2",
    "List Continue 3",
    "List Continue 4",
    "List Continue 5",
    "Message Header",
    "Subtitle",
    "Salutation",
    "Date",
    "Body Text First Indent",
    "Body Text First Indent 2",
    "Note Heading",
    "Body Text 2",
    "Body Text 3",
    "Body Text Indent 2",
    "Body Text Indent 3",
    "Block Text",
    "Hyperlink",
    "FollowedHyperlink",
    "Strong",
    "Emphasis",
    "Document Map",
    "Plain Text",
    "E-mail Signature",
    "HTML Top of Form",
    "HTML Bottom of Form",
    "Normal (Web)",
    "HTML Acronym",
    "HTML Address",
    "HTML Cite",
    "HTML Code",
    "HTML Definition",
    "HTML Keyboard",
    "HTML Preformatted",
    "HTML Sample",
    "HTML Typewriter",
    "HTML Variable",
    "Normal Table",
    "Table Normal",
    "Annotation Subject",
    "No List",
    "Outline List 1",
    "Outline List 2",
    "Outline List 3",
    "Balloon Text",
    "Table Grid",
    "Placeholder Text",
    "No Spacing",
    "List Paragraph",
    "Revision",
    "Quote",
    "Intense Quote",
    "Subtle Emphasis",
    "Intense Emphasis",
    "Subtle Reference",
    "Intense Reference",
    "Book Title",
    "Bibliography",
    "TOC Heading",
    "Mention",
    "Smart Hyperlink",
    "Hashtag",
    "Unresolved Mention",
    "Smart Link",
];

/// `name` is one of Word's built-in style names, without regard to case.
pub(crate) fn is_builtin_name(name: &str) -> bool {
    BUILTIN_STYLE_NAMES
        .iter()
        .any(|b| b.eq_ignore_ascii_case(name))
}

/// Control, bidirectional and invisible characters: none may be part of a style name.
fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{00AD}'
                | '\u{061C}'
                | '\u{180E}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{FEFF}'
                | '\u{FFF9}'..='\u{FFFB}'
        )
}

/// XML 1.0 can carry `c` (tab, line feed and carriage return are already controls).
fn xml_legal(c: char) -> bool {
    ('\u{20}'..='\u{D7FF}').contains(&c)
        || ('\u{E000}'..='\u{FFFD}').contains(&c)
        || ('\u{10000}'..='\u{10FFFF}').contains(&c)
}

/// A style name or part of one: no control, bidirectional or invisible character, nothing XML
/// cannot carry.
///
/// # Errors
/// `Invalid` otherwise.
pub(crate) fn check_name_text(s: &str) -> Result<()> {
    if s.chars().all(|c| !hidden(c) && xml_legal(c)) {
        Ok(())
    } else {
        Err(FolioError::Invalid(
            "style name has a control, bidirectional or invisible character",
        ))
    }
}

/// A full style name: as [`check_name_text`], at most [`MAX_STYLE_NAME_CHARS`] characters.
///
/// # Errors
/// `Limit` for a longer name, `Invalid` as [`check_name_text`].
pub(crate) fn check_name(s: &str) -> Result<()> {
    if s.chars().nth(MAX_STYLE_NAME_CHARS).is_some() {
        return Err(FolioError::Limit("style name length"));
    }
    check_name_text(s)
}

fn check_prefix(p: &str) -> Result<()> {
    if p.chars().nth(MAX_STYLE_PREFIX_CHARS).is_some() {
        return Err(FolioError::Limit("style prefix length"));
    }
    check_name_text(p)
}

/// A variant subtag: five to eight letters or digits, or a digit and three letters or digits.
fn is_variant(p: &str) -> bool {
    let alnum = p.bytes().all(|b| b.is_ascii_alphanumeric());
    let digit_first = p.bytes().next().is_some_and(|b| b.is_ascii_digit());
    alnum && ((5..=8).contains(&p.len()) || (p.len() == 4 && digit_first))
}

/// A BCP 47 language tag of the shape `language[-script][-region][-variant]*` with a two- or
/// three-letter language, a four-letter script, a two-letter or three-digit region and at most
/// two variants, which differ without regard to case (RFC 5646 forbids a repeated variant); at
/// most [`MAX_LANG_TAG_BYTES`] bytes. Extensions and private use are refused.
///
/// # Errors
/// `Invalid` for anything else.
pub(crate) fn check_lang_tag(t: &str) -> Result<()> {
    let bad = FolioError::Invalid(
        "document language is not a language tag of the form ll[-Ssss][-RR|-999][-variant]",
    );
    if t.len() > MAX_LANG_TAG_BYTES || !t.is_ascii() {
        return Err(bad);
    }
    let mut parts = t.split('-');
    let lang = parts.next().unwrap_or("");
    if !(2..=3).contains(&lang.len()) || !lang.bytes().all(|b| b.is_ascii_alphabetic()) {
        return Err(bad);
    }
    // 0: after the language, 1: after the script, 2: after the region; variants count apart, and
    // the first is kept so that a second equal to it (`de-CH-1996-1996`) is refused.
    let (mut stage, mut variants) = (0_u8, 0_u8);
    let mut first_variant: Option<&str> = None;
    for p in parts {
        let alpha = p.bytes().all(|b| b.is_ascii_alphabetic());
        let digits = p.bytes().all(|b| b.is_ascii_digit());
        if stage < 1 && variants == 0 && p.len() == 4 && alpha {
            stage = 1;
        } else if stage < 2
            && variants == 0
            && ((p.len() == 2 && alpha) || (p.len() == 3 && digits))
        {
            stage = 2;
        } else if is_variant(p)
            && variants < 2
            && !first_variant.is_some_and(|v| v.eq_ignore_ascii_case(p))
        {
            first_variant = first_variant.or(Some(p));
            variants = variants.saturating_add(1);
        } else {
            return Err(bad);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // REQ: FOLIO-REQ-250
    #[test]
    fn language_tags_of_the_accepted_shape_pass_and_others_are_refused() {
        for ok in [
            "en",
            "en-CA",
            "es-MX",
            "es-419",
            "zh-Hant-TW",
            "sr-Latn",
            "de-CH-1996",
            "sl-rozaj",
            "fr-CA-1694acad-rozaj",
            "haw",
        ] {
            assert_eq!(check_lang_tag(ok), Ok(()), "{ok}");
        }
        for bad in [
            "",
            "e",
            "english",
            "en_CA",
            "en-",
            "-en",
            "en--CA",
            "en-CA-CA",
            "en-x-private",
            "en-u-ca-gregory",
            "en-Latn-Latn",
            "en-CA-Latn",
            "é",
            "en-CA\u{202E}",
            "en CA",
            "en-1996-1997-1998",
            "en-ABCDEFGHI",
        ] {
            assert!(check_lang_tag(bad).is_err(), "{bad:?}");
        }
        let long = format!("en-{}", ["abcdefgh"; 5].join("-"));
        assert!(long.len() > MAX_LANG_TAG_BYTES);
        assert!(check_lang_tag(&long).is_err());
    }

    // REQ: FOLIO-REQ-263
    #[test]
    fn a_repeated_variant_is_refused_and_the_longest_tag_of_the_shape_passes() {
        for bad in [
            "de-CH-1996-1996",
            "sl-rozaj-ROZAJ",
            "en-1996-1996",
            "fr-abcdefgh-ABCDEFGH",
        ] {
            assert!(check_lang_tag(bad).is_err(), "{bad:?}");
        }
        for ok in ["de-CH-1996-1901", "sl-rozaj-biske", "sl-IT-rozaj-1994"] {
            assert_eq!(check_lang_tag(ok), Ok(()), "{ok}");
        }
        // The bound is the longest tag the shape admits: 3 + 5 + 4 + 9 + 9 bytes.
        let longest = "haw-Latn-419-abcdefgh-abcdefgi";
        assert_eq!(longest.len(), MAX_LANG_TAG_BYTES);
        assert_eq!(check_lang_tag(longest), Ok(()));
        // One byte more is refused (a 9-character variant has no accepted shape either).
        assert!(check_lang_tag("haw-Latn-419-abcdefgh-abcdefghi").is_err());
    }

    // REQ: FOLIO-REQ-259
    #[test]
    fn word_built_in_names_are_known_without_regard_to_case_and_an_empty_ts_only_prefix_is_refused()
    {
        for n in [
            "Normal",
            "heading 1",
            "HEADING 9",
            "Title",
            "subtitle",
            "header",
            "footer",
            "Footnote Text",
            "table grid",
            "toc 1",
            "TOC 9",
            "List Paragraph",
            "hyperlink",
            "Body Text",
            "Quote",
            "Caption",
            "Normal (Web)",
        ] {
            assert!(is_builtin_name(n), "{n}");
        }
        for n in [
            "TS Title",
            "Body",
            "Heading",
            "Heading 10",
            "TOC",
            "Title 2",
            "T\u{ed}tulo",
        ] {
            assert!(!is_builtin_name(n), "{n}");
        }
        let refused = Err(FolioError::Invalid(
            "ts_only_styles needs a style prefix that is not empty",
        ));
        for p in ["", " ", "   "] {
            let o = DocxOptions::new()
                .with_style_prefix(p)
                .unwrap()
                .with_ts_only_styles(true);
            assert_eq!(o.check(), refused, "{p:?}");
            assert_eq!(resolve(&o, "en"), refused.map(|()| Resolved::default()));
            // Without ts_only an empty prefix is still accepted (role names are then checked).
            assert_eq!(
                DocxOptions::new().with_style_prefix(p).unwrap().check(),
                Ok(())
            );
        }
        // The default prefix with ts_only is fine.
        assert_eq!(DocxOptions::new().with_ts_only_styles(true).check(), Ok(()));
    }

    // REQ: FOLIO-REQ-252
    #[test]
    fn compat_modes_round_trip_and_other_numbers_are_refused() {
        for m in [
            CompatMode::Word2003,
            CompatMode::Word2007,
            CompatMode::Word2010,
            CompatMode::Word2013,
        ] {
            assert_eq!(CompatMode::from_value(u32::from(m.value())), Ok(m));
        }
        for v in [0, 10, 13, 16, u32::MAX] {
            assert!(CompatMode::from_value(v).is_err());
        }
    }

    // REQ: FOLIO-REQ-254
    #[test]
    fn prefixes_and_names_are_bounded_and_refuse_hidden_characters() {
        assert!(DocxOptions::new().with_style_prefix("TS ").is_ok());
        assert!(DocxOptions::new().with_style_prefix("").is_ok());
        assert!(DocxOptions::new()
            .with_style_prefix(&"x".repeat(32))
            .is_ok());
        assert_eq!(
            DocxOptions::new().with_style_prefix(&"x".repeat(33)),
            Err(FolioError::Limit("style prefix length"))
        );
        for c in [
            '\n', '\t', '\u{7}', '\u{85}', '\u{202E}', '\u{2066}', '\u{200B}', '\u{FEFF}',
        ] {
            assert!(
                DocxOptions::new()
                    .with_style_prefix(&format!("T{c}"))
                    .is_err(),
                "{c:?}"
            );
            assert!(check_name(&format!("TS a{c}b")).is_err());
        }
        assert!(check_name(&"y".repeat(MAX_STYLE_NAME_CHARS)).is_ok());
        assert_eq!(
            check_name(&"y".repeat(MAX_STYLE_NAME_CHARS + 1)),
            Err(FolioError::Limit("style name length"))
        );
        // Accented and non-Latin names are ordinary text.
        assert!(check_name("TS Título Ünder 見出し").is_ok());
        let r = resolve(
            &DocxOptions::new().with_style_prefix("T-S \u{e9}").unwrap(),
            "en",
        )
        .unwrap();
        assert_eq!(r.id_prefix, "TS");
        assert!(r.check_names);
        assert_eq!(
            resolve(&DocxOptions::new(), "not a tag"),
            Ok(Resolved::default())
        );
    }
}
