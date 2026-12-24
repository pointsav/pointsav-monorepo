//! A minimal, real ISO-10303-21 ("STEP physical file") entity-type counter
//! for FreeCAD's exported IFC files (operator decision, 2026-10-02: this
//! crate parses FreeCAD's **exported IFC** interchange format, not its
//! native `.FCStd`).
//!
//! Deliberately not a full IFC schema parser -- IFC4's EXPRESS schema has
//! hundreds of entity types and a real geometry-resolution layer (placement
//! trees, representation contexts) that this crate does not need yet. What
//! it does need, and does for real: tokenize the `DATA;` section's instance
//! lines (`#<id>=<ENTITY-TYPE>(<params>);`) and count occurrences per
//! entity type -- enough for the catalog module's shard record to say
//! "this drawing has N walls, M doors" without guessing from a filename.
//!
//! Zero third-party dependencies, matching every `tool-precedent-*`
//! sibling's stated bar.

use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IfcParseError {
    pub message: String,
}

impl fmt::Display for IfcParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

/// Entity-type counts from one IFC file's `DATA;` section, keyed by the
/// entity keyword exactly as it appears in the file (e.g. `IFCWALL`,
/// `IFCDOOR`) -- deterministic order via `BTreeMap`.
///
/// # Errors
/// There is no `DATA;` statement, or the section holds no `#id=ENTITY(...)` instance.
pub fn parse_entity_counts(source: &str) -> Result<BTreeMap<String, usize>, IfcParseError> {
    parse_entity_counts_reader(source.as_bytes())
}

/// How many bytes of each statement are kept: enough for `#<id>=<ENTITY-TYPE>(`.
const PREFIX_BYTES: usize = 160;

/// Where the reader is in the bytes of the file. STEP strings are `'...'` with a doubled
/// apostrophe inside; comments are `/* ... */` and do not nest; both can hold a `;`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Code,
    Str,
    StrQuote,
    Slash,
    Comment,
    CommentStar,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    BeforeData,
    InData,
    Done,
}

/// The state of one pass over a file: it never holds more than one statement prefix.
struct Reader {
    mode: Mode,
    phase: Phase,
    prefix: Vec<u8>,
    counts: BTreeMap<String, usize>,
}

impl Reader {
    fn new() -> Self {
        Reader {
            mode: Mode::Code,
            phase: Phase::BeforeData,
            prefix: Vec::with_capacity(PREFIX_BYTES),
            counts: BTreeMap::new(),
        }
    }

    fn keep(&mut self, b: u8) {
        if self.prefix.len() < PREFIX_BYTES {
            self.prefix.push(b);
        }
    }

    /// A statement ended at a `;` outside any string or comment.
    fn end_statement(&mut self) {
        let text = String::from_utf8_lossy(&self.prefix).into_owned();
        let stmt = text.trim();
        match self.phase {
            Phase::BeforeData => {
                if stmt == "DATA" {
                    self.phase = Phase::InData;
                }
            }
            Phase::InData => {
                if stmt == "ENDSEC" {
                    self.phase = Phase::Done;
                } else if let Some(t) = extract_entity_type(stmt) {
                    *self.counts.entry(t).or_insert(0) += 1;
                }
            }
            Phase::Done => {}
        }
        self.prefix.clear();
    }

    /// One byte of plain code (outside a string or a comment).
    fn code(&mut self, b: u8) {
        match b {
            b'\'' => self.mode = Mode::Str,
            b'/' => self.mode = Mode::Slash,
            b';' => self.end_statement(),
            _ => self.keep(b),
        }
    }

    fn step(&mut self, b: u8) {
        match self.mode {
            Mode::Code => self.code(b),
            Mode::Slash => {
                if b == b'*' {
                    self.mode = Mode::Comment;
                } else {
                    // A lone `/` was code after all: keep it, then read `b` as code.
                    self.keep(b'/');
                    self.mode = Mode::Code;
                    self.code(b);
                }
            }
            Mode::Comment => {
                if b == b'*' {
                    self.mode = Mode::CommentStar;
                }
            }
            Mode::CommentStar => {
                self.mode = match b {
                    b'/' => Mode::Code,
                    b'*' => Mode::CommentStar,
                    _ => Mode::Comment,
                };
            }
            Mode::Str => {
                if b == b'\'' {
                    self.mode = Mode::StrQuote;
                }
            }
            Mode::StrQuote => {
                if b == b'\'' {
                    self.mode = Mode::Str;
                } else {
                    // The string ended with the quote before `b`: read `b` as code.
                    self.mode = Mode::Code;
                    self.code(b);
                }
            }
        }
    }
}

/// The same count, read from any byte source, a block at a time: memory stays small whatever
/// the file's size, and the read stops at `ENDSEC;` after the data. A `;` inside a string or
/// a comment does not end a statement, and `DATA;` is found only as a statement of its own.
///
/// # Errors
/// The source cannot be read, there is no `DATA;` statement, or the section holds no
/// `#id=ENTITY(...)` instance.
pub fn parse_entity_counts_reader<R: std::io::Read>(
    mut source: R,
) -> Result<BTreeMap<String, usize>, IfcParseError> {
    let mut r = Reader::new();
    let mut block = vec![0u8; 64 * 1024];
    while r.phase != Phase::Done {
        let n = source.read(&mut block).map_err(|e| IfcParseError {
            message: format!("read error: {e}"),
        })?;
        if n == 0 {
            break;
        }
        for &b in block.get(..n).unwrap_or_default() {
            if r.phase == Phase::Done {
                break;
            }
            r.step(b);
        }
    }
    if r.phase == Phase::BeforeData {
        return Err(IfcParseError {
            message: "no DATA; section found -- not a well-formed STEP physical file".to_string(),
        });
    }
    if r.counts.is_empty() {
        return Err(IfcParseError {
            message: "DATA; section present but no #id=ENTITY(...) instances recognized"
                .to_string(),
        });
    }
    Ok(r.counts)
}

/// `#123=IFCWALL(...)` -> `Some("IFCWALL")`. Returns `None` for a statement
/// that doesn't match the `#<digits>=<UPPERCASE-IDENT>(` shape (simple
/// values, malformed fragments at section boundaries, etc.).
fn extract_entity_type(statement: &str) -> Option<String> {
    let rest = statement.strip_prefix('#')?;
    let eq_pos = rest.find('=')?;
    let (id_part, after_eq) = (&rest[..eq_pos], &rest[eq_pos + 1..]);
    if id_part.is_empty() || !id_part.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let after_eq = after_eq.trim_start();
    let paren_pos = after_eq.find('(')?;
    let entity_type = after_eq[..paren_pos].trim();
    if entity_type.is_empty()
        || !entity_type
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
    {
        return None;
    }
    Some(entity_type.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = include_str!("../tests/fixtures/sample.ifc");

    #[test]
    fn counts_each_entity_type_in_the_data_section() {
        let counts = parse_entity_counts(SAMPLE).unwrap();
        assert_eq!(counts.get("IFCWALL"), Some(&2));
        assert_eq!(counts.get("IFCDOOR"), Some(&1));
        assert_eq!(counts.get("IFCPROJECT"), Some(&1));
    }

    #[test]
    fn strips_block_comments_before_counting() {
        let src =
            "DATA;\n/* a comment with #999=IFCNOISE(); inside it */\n#1=IFCWALL('g',$,$);\nENDSEC;";
        let counts = parse_entity_counts(src).unwrap();
        assert_eq!(counts.len(), 1);
        assert_eq!(counts.get("IFCWALL"), Some(&1));
        assert!(!counts.contains_key("IFCNOISE"));
    }

    #[test]
    fn rejects_a_file_with_no_data_section() {
        let err = parse_entity_counts("HEADER;\nENDSEC;").unwrap_err();
        assert!(err.message.contains("DATA;"));
    }

    #[test]
    fn rejects_a_data_section_with_no_recognizable_instances() {
        let err = parse_entity_counts("DATA;\njust some noise\nENDSEC;").unwrap_err();
        assert!(err.message.contains("no #id=ENTITY"));
    }

    #[test]
    fn ignores_non_instance_statements_between_real_ones() {
        let src = "DATA;\n#1=IFCWALL('g',$,$);\n$;\n#2=IFCDOOR('g2',$,$);\nENDSEC;";
        let counts = parse_entity_counts(src).unwrap();
        assert_eq!(counts.len(), 2);
    }

    #[test]
    fn a_semicolon_inside_a_string_does_not_split_a_statement() {
        let src = "DATA;\n#1=IFCWALL('a;b',$,$);\n#2=IFCDOOR('it''s; fine',$,$);\nENDSEC;";
        let counts = parse_entity_counts(src).unwrap();
        assert_eq!(counts.get("IFCWALL"), Some(&1));
        assert_eq!(counts.get("IFCDOOR"), Some(&1));
        assert_eq!(counts.len(), 2);
    }

    #[test]
    fn a_comment_marker_inside_a_string_does_not_start_a_comment() {
        let src = "DATA;\n#1=IFCWALL('/* not a comment',$,$);\n#2=IFCDOOR('x',$,$);\nENDSEC;";
        let counts = parse_entity_counts(src).unwrap();
        assert_eq!(
            (counts.get("IFCWALL"), counts.get("IFCDOOR")),
            (Some(&1), Some(&1))
        );
    }

    #[test]
    fn data_and_endsec_are_statements_not_text_inside_a_string() {
        let src = "HEADER;\nFILE_NAME('DATA; trap ENDSEC;');\nENDSEC;\nDATA;\n#1=IFCWALL('g',$,$);\nENDSEC;\n#9=IFCNOISE();";
        let counts = parse_entity_counts(src).unwrap();
        assert_eq!(counts.len(), 1);
        assert_eq!(counts.get("IFCWALL"), Some(&1));
    }

    #[test]
    fn a_non_utf8_byte_and_a_very_long_statement_are_handled() {
        let mut bytes = b"DATA;\n#1=IFCWALL('".to_vec();
        bytes.extend_from_slice(&[0xff, 0xfe]);
        bytes.extend(std::iter::repeat_n(b'x', 200_000));
        bytes.extend_from_slice(b"',$,$);\n#2=IFCDOOR('g',$,$);\nENDSEC;");
        let counts = parse_entity_counts_reader(&bytes[..]).unwrap();
        assert_eq!(
            (counts.get("IFCWALL"), counts.get("IFCDOOR")),
            (Some(&1), Some(&1))
        );
    }

    #[test]
    fn a_read_error_is_reported_not_hidden() {
        struct Broken;
        impl std::io::Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("disk gone"))
            }
        }
        let e = parse_entity_counts_reader(Broken).unwrap_err();
        assert!(e.message.contains("read error"), "{}", e.message);
    }
}
