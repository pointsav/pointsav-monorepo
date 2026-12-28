// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! Frontmatter split and typed access. Frontmatter is optional: a page is reported as Ok, Missing
//! (no `---` block) or Invalid (a block that is not valid YAML). The field set differs by kind of
//! page, so the fields are a map with accessors for the few that most pages carry.

use std::collections::BTreeMap;

use yaml_rust2::{Yaml, YamlLoader};

/// Deepest nesting of lists and maps in one block that is read. A block nested deeper is Invalid.
/// The parser has its own limit; this one keeps the copy into [`Value`] and its drop shallow.
const MAX_DEPTH: usize = 64;

/// One YAML value, as the crate hands it out. Numbers are not interpreted beyond whole numbers and
/// the text of a decimal. An alias (`*name`) reads as the value it names.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Integer(i64),
    /// A decimal number, as written (`1.5`, `1e3`, `.inf`).
    Float(String),
    String(String),
    Sequence(Vec<Value>),
    /// Pairs in the order written. Keys are values too.
    Mapping(Vec<(Value, Value)>),
}

impl Value {
    /// The text when this is a string value; `None` for every other kind.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    /// The items when this is a list.
    #[must_use]
    pub fn as_sequence(&self) -> Option<&[Value]> {
        match self {
            Value::Sequence(v) => Some(v),
            _ => None,
        }
    }

    /// Copy one parsed tree, with an explicit stack (no recursion). `None` when it nests deeper than
    /// [`MAX_DEPTH`]: the root is level 1, and a list or map counts as a level of its own.
    fn from_yaml(root: &Yaml) -> Option<Value> {
        let mut stack: Vec<Open> = Vec::new();
        let mut cur = root;
        loop {
            if stack.len() + 1 > MAX_DEPTH {
                return None;
            }
            let mut done = match cur {
                Yaml::Array(items) => {
                    stack.push(Open::new(items.iter().collect(), false));
                    None
                }
                Yaml::Hash(map) => {
                    stack.push(Open::new(
                        map.iter().flat_map(|(k, v)| [k, v]).collect(),
                        true,
                    ));
                    None
                }
                leaf => Some(Value::leaf(leaf)),
            };
            loop {
                if let Some(v) = done.take() {
                    match stack.last_mut() {
                        None => return Some(v),
                        Some(open) => open.out.push(v),
                    }
                }
                let open = stack.last_mut()?;
                if let Some(next) = open.nodes.get(open.next) {
                    cur = next;
                    open.next += 1;
                    break;
                }
                done = Some(stack.pop()?.finish());
            }
        }
    }

    /// A scalar (or alias, null, bad value) as a [`Value`].
    fn leaf(y: &Yaml) -> Value {
        match y {
            Yaml::Real(s) => Value::Float(s.clone()),
            Yaml::Integer(i) => Value::Integer(*i),
            Yaml::String(s) => Value::String(s.clone()),
            Yaml::Boolean(b) => Value::Bool(*b),
            _ => Value::Null,
        }
    }
}

/// A list or map being copied: its children still to read (a map's are key, value, key, value, ...),
/// the position, and the values copied so far.
struct Open<'a> {
    nodes: Vec<&'a Yaml>,
    next: usize,
    out: Vec<Value>,
    map: bool,
}

impl<'a> Open<'a> {
    fn new(nodes: Vec<&'a Yaml>, map: bool) -> Self {
        Open {
            nodes,
            next: 0,
            out: Vec::new(),
            map,
        }
    }

    fn finish(self) -> Value {
        if !self.map {
            return Value::Sequence(self.out);
        }
        let mut pairs = Vec::with_capacity(self.out.len() / 2);
        let mut it = self.out.into_iter();
        while let (Some(k), Some(v)) = (it.next(), it.next()) {
            pairs.push((k, v));
        }
        Value::Mapping(pairs)
    }
}

/// A parsed `---`-delimited YAML frontmatter block.
#[derive(Debug, Clone, Default)]
pub struct Frontmatter {
    fields: BTreeMap<String, Value>,
}

/// What reading a page's frontmatter found.
#[derive(Debug, Clone)]
pub enum FrontmatterState {
    Ok(Frontmatter),
    /// No `---` block at the top of the file (a README, a page of plain notes).
    Missing,
    /// A block exists but is not valid YAML; the message is the parser's.
    Invalid(String),
}

/// Split what follows the opening `---` line into (the YAML, the body after the closing line). The
/// closing line is `---` with optional trailing spaces or tabs; it may be the very first line (an
/// empty block) or the last line of the file with no newline after it. `None` when there is none.
fn split_block(rest: &str) -> Option<(&str, &str)> {
    let mut offset = 0usize;
    for line in rest.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\n', '\r']);
        if bare
            .strip_prefix("---")
            .is_some_and(|t| t.trim_matches([' ', '\t']).is_empty())
        {
            let yaml = rest[..offset].trim_end_matches(['\n', '\r']);
            return Some((yaml, &rest[offset + line.len()..]));
        }
        offset += line.len();
    }
    None
}

/// Read the YAML text of one block into its string-keyed fields. Zero documents (empty or only
/// comments) is no fields; more than one document is an error; a block that is not a map has no
/// fields; a key that is not a string is left out.
fn read_yaml(text: &str) -> Result<BTreeMap<String, Value>, String> {
    let docs = YamlLoader::load_from_str(text).map_err(|e| e.to_string())?;
    let mut docs = docs.iter();
    let first = docs.next();
    if docs.next().is_some() {
        return Err("more than one YAML document in the block".to_string());
    }
    let mut fields = BTreeMap::new();
    if let Some(Yaml::Hash(map)) = first {
        for (k, v) in map {
            let Yaml::String(key) = k else { continue };
            let value = Value::from_yaml(v)
                .ok_or_else(|| format!("nested deeper than {MAX_DEPTH} levels"))?;
            fields.insert(key.clone(), value);
        }
    }
    Ok(fields)
}

impl FrontmatterState {
    #[must_use]
    pub fn is_ok(&self) -> bool {
        matches!(self, FrontmatterState::Ok(_))
    }
}

impl Frontmatter {
    /// Split `content` into (state, body). A leading byte-order mark is tolerated. For Missing,
    /// the body is the whole file; for Invalid, the body is what follows the block.
    #[must_use]
    pub fn parse(content: &str) -> (FrontmatterState, &str) {
        let content = content.strip_prefix('\u{feff}').unwrap_or(content);
        let rest = content
            .strip_prefix("---\n")
            .or_else(|| content.strip_prefix("---\r\n"));
        let Some(rest) = rest else {
            return (FrontmatterState::Missing, content);
        };
        let Some((yaml_str, body)) = split_block(rest) else {
            return (FrontmatterState::Missing, content);
        };
        match read_yaml(yaml_str) {
            Err(message) => (FrontmatterState::Invalid(message), body),
            Ok(fields) => (FrontmatterState::Ok(Frontmatter { fields }), body),
        }
    }

    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.fields.get(key)
    }

    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.fields.get(key).and_then(Value::as_str)
    }

    #[must_use]
    pub fn title(&self) -> Option<&str> {
        self.get_str("title")
    }

    /// Every field name present, for callers that check a schema.
    pub fn field_names(&self) -> impl Iterator<Item = &str> {
        self.fields.keys().map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_block_and_returns_the_body() {
        let (st, body) =
            Frontmatter::parse("---\ntitle: \"Made Up\"\nstatus: draft\n---\n\nBody text.\n");
        let FrontmatterState::Ok(fm) = st else {
            panic!("expected Ok")
        };
        assert_eq!(fm.title(), Some("Made Up"));
        assert_eq!(fm.get_str("status"), Some("draft"));
        assert!(body.trim_start().starts_with("Body text."));
    }

    #[test]
    fn no_block_is_missing_and_keeps_the_whole_file_as_body() {
        let text = "# Just a heading\n\nNo frontmatter here.\n";
        let (st, body) = Frontmatter::parse(text);
        assert!(matches!(st, FrontmatterState::Missing));
        assert_eq!(body, text);
    }

    #[test]
    fn a_closing_line_at_the_end_of_the_file_with_no_newline_counts() {
        let (st, body) = Frontmatter::parse("---\ntitle: x\n---");
        assert!(matches!(st, FrontmatterState::Ok(_)));
        assert_eq!(body, "");
    }

    #[test]
    fn an_empty_block_and_a_closing_line_with_trailing_spaces_count() {
        let (st, body) = Frontmatter::parse("---\n---\nBody\n");
        assert!(matches!(st, FrontmatterState::Ok(_)));
        assert_eq!(body, "Body\n");
        let (st, body) = Frontmatter::parse("---\ntitle: x\n---  \nBody\n");
        assert!(matches!(st, FrontmatterState::Ok(_)));
        assert_eq!(body, "Body\n");
        let (st, _) = Frontmatter::parse("---\ntitle: x\n---more\nBody\n");
        assert!(matches!(st, FrontmatterState::Missing));
    }

    #[test]
    fn a_whole_page_with_crlf_lines_reads_and_keeps_its_body() {
        let (st, body) = Frontmatter::parse("---\r\ntitle: x\r\n---\r\nBody\r\n");
        assert!(matches!(st, FrontmatterState::Ok(_)));
        assert_eq!(body, "Body\r\n");
    }

    #[test]
    fn an_unclosed_block_is_missing() {
        let (st, _) = Frontmatter::parse("---\ntitle: x\nno closing line\n");
        assert!(matches!(st, FrontmatterState::Missing));
    }

    #[test]
    fn bad_yaml_is_invalid_not_a_panic() {
        let (st, body) = Frontmatter::parse("---\ntitle: [unclosed\n---\nBody.\n");
        assert!(matches!(st, FrontmatterState::Invalid(_)));
        assert_eq!(body, "Body.\n");
    }

    #[test]
    fn tolerates_a_byte_order_mark() {
        let (st, _) = Frontmatter::parse("\u{feff}---\ntitle: \"X\"\n---\nBody.\n");
        assert!(st.is_ok());
    }

    #[test]
    fn the_depth_limit_is_exact_and_maps_keep_their_pairs_in_order() {
        let at = |n: usize| format!("---\nk: {}{}\n---\n", "[".repeat(n), "]".repeat(n));
        assert!(matches!(
            Frontmatter::parse(&at(MAX_DEPTH)).0,
            FrontmatterState::Ok(_)
        ));
        assert!(matches!(
            Frontmatter::parse(&at(MAX_DEPTH + 1)).0,
            FrontmatterState::Invalid(_)
        ));
        let (state, _) = Frontmatter::parse("---\nm:\n  b: [1, {x: 2}]\n  a: ~\n---\n");
        let FrontmatterState::Ok(fm) = state else {
            panic!("should parse")
        };
        let want = Value::Mapping(vec![
            (
                Value::String("b".into()),
                Value::Sequence(vec![
                    Value::Integer(1),
                    Value::Mapping(vec![(Value::String("x".into()), Value::Integer(2))]),
                ]),
            ),
            (Value::String("a".into()), Value::Null),
        ]);
        assert_eq!(fm.get("m"), Some(&want));
    }

    #[test]
    fn nested_lists_and_block_scalars_parse() {
        let text = "---\ncites:\n  - a\n  - b\nnote: |\n  line one\n  line two\n---\nBody.\n";
        let (st, _) = Frontmatter::parse(text);
        let FrontmatterState::Ok(fm) = st else {
            panic!("expected Ok")
        };
        assert!(fm.get("cites").is_some());
        assert!(fm.get_str("note").unwrap().contains("line two"));
    }

    fn fields(text: &str) -> Frontmatter {
        match Frontmatter::parse(text).0 {
            FrontmatterState::Ok(fm) => fm,
            other => panic!("expected Ok, got {other:?}"),
        }
    }

    #[test]
    fn values_keep_their_kind() {
        let fm =
            fields("---\ns: text\nn: 12\nf: 1.5\nb: true\nz: null\nl: [a, 2]\nm: {k: v}\n---\n");
        assert_eq!(fm.get("s"), Some(&Value::String("text".into())));
        assert_eq!(fm.get("n"), Some(&Value::Integer(12)));
        assert_eq!(fm.get("f"), Some(&Value::Float("1.5".into())));
        assert_eq!(fm.get("b"), Some(&Value::Bool(true)));
        assert_eq!(fm.get("z"), Some(&Value::Null));
        assert_eq!(
            fm.get("l").and_then(Value::as_sequence),
            Some(&[Value::String("a".into()), Value::Integer(2)][..])
        );
        assert_eq!(
            fm.get("m"),
            Some(&Value::Mapping(vec![(
                Value::String("k".into()),
                Value::String("v".into())
            )]))
        );
        assert_eq!(fm.get_str("n"), None);
        assert_eq!(fm.get_str("missing"), None);
        assert_eq!(fm.get("l").and_then(Value::as_str), None);
        assert_eq!(fm.get("s").and_then(Value::as_sequence), None);
    }

    #[test]
    fn a_block_that_is_not_a_map_has_no_fields_and_is_still_ok() {
        assert_eq!(fields("---\n- a\n- b\n---\n").field_names().count(), 0);
        assert_eq!(fields("---\njust text\n---\n").field_names().count(), 0);
        assert_eq!(
            fields("---\n# only a comment\n---\n").field_names().count(),
            0
        );
    }

    #[test]
    fn a_key_that_is_not_a_string_is_left_out() {
        let fm = fields("---\n1: one\ntrue: yes\ntitle: kept\n---\n");
        assert_eq!(fm.field_names().collect::<Vec<_>>(), ["title"]);
    }

    #[test]
    fn more_than_one_document_in_a_block_is_invalid() {
        let (st, _) = Frontmatter::parse("---\na: 1\n...\nb: 2\n---\nBody\n");
        assert!(matches!(st, FrontmatterState::Invalid(_)));
    }

    #[test]
    fn an_alias_reads_as_the_value_it_names() {
        let fm = fields("---\nbase: &x text\ncopy: *x\n---\n");
        assert_eq!(fm.get_str("copy"), Some("text"));
    }

    #[test]
    fn a_duplicate_key_is_invalid() {
        let (st, _) = Frontmatter::parse("---\ntitle: first\ntitle: second\n---\n");
        assert!(matches!(st, FrontmatterState::Invalid(_)));
    }

    #[test]
    fn nesting_past_the_limit_is_invalid_and_does_not_overflow_the_stack() {
        let deep = format!("---\nk: {}{}\n---\n", "[".repeat(200), "]".repeat(200));
        assert!(matches!(
            Frontmatter::parse(&deep).0,
            FrontmatterState::Invalid(_)
        ));
        let ok = format!("---\nk: {}{}\n---\n", "[".repeat(20), "]".repeat(20));
        assert!(Frontmatter::parse(&ok).0.is_ok());
        let huge = format!("---\nk: {}\n---\n", "[".repeat(200_000));
        assert!(!Frontmatter::parse(&huge).0.is_ok());
        let huge_map = format!("---\n{}\n---\n", "a: {".repeat(100_000));
        assert!(!Frontmatter::parse(&huge_map).0.is_ok());
    }

    #[test]
    fn quoted_escapes_are_decoded() {
        let fm = fields("---\nk: \"a\\tb \\u00e9 \\\"q\\\"\"\nj: 'it''s'\n---\n");
        assert_eq!(fm.get_str("k"), Some("a\tb \u{e9} \"q\""));
        assert_eq!(fm.get_str("j"), Some("it's"));
    }

    #[test]
    fn block_scalars_fold_and_keep_lines() {
        let fm = fields("---\nl: |\n  one\n  two\nf: >\n  one\n  two\n---\n");
        assert_eq!(fm.get_str("l"), Some("one\ntwo\n"));
        assert_eq!(fm.get_str("f"), Some("one two\n"));
    }
}
