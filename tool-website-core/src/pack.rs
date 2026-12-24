// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! A pack: named files plus a `RELEASE` text that says what the files must hash to (FNV-1a per
//! file, and optionally one SHA-256 over all the files).

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use tool_flatfile_core::sha256::sha256_hex;
use tool_precedent_core::fence::hash;

/// The file that describes a pack.
pub const RELEASE: &str = "RELEASE";

const WIKI_FILES: [(&str, &str); 4] = [
    ("app.css", include_str!("../shell/wiki/app.css")),
    ("content.css", include_str!("../shell/wiki/content.css")),
    ("fonts.css", include_str!("../shell/wiki/fonts.css")),
    ("tokens.css", include_str!("../shell/wiki/tokens.css")),
];
const WIKI_RELEASE: &str = include_str!("../shell/wiki/RELEASE");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pack {
    pub name: String,
    /// `r1`, `r2`, ...
    pub release: String,
    pub source: String,
    /// File name and text, in the order of the `RELEASE` file.
    pub files: Vec<(String, String)>,
}

/// A file name inside a pack: plain, not hidden, no folder part.
#[must_use]
pub fn is_file_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && !s.starts_with('.')
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

/// A pack name: lower-case letters, digits and hyphens.
#[must_use]
pub fn is_pack_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

/// A release label: `r` and a number.
#[must_use]
pub fn is_release(s: &str) -> bool {
    s.strip_prefix('r')
        .is_some_and(|n| !n.is_empty() && n.len() <= 6 && n.bytes().all(|c| c.is_ascii_digit()))
}

/// The number in a release label, `r12` -> 12.
#[must_use]
pub fn release_number(s: &str) -> Option<u32> {
    s.strip_prefix('r').and_then(|n| n.parse().ok())
}

/// 64 lower-case hex characters: a SHA-256.
#[must_use]
pub fn is_sha256(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// The SHA-256 of a set of files, defined exactly: sort by name (byte order); for each file feed
/// the name, one zero byte, the file's length as eight bytes (big-endian), then the file's bytes;
/// hash the whole stream. The length makes the split between files unambiguous, even when file
/// bytes contain zero bytes. The order the files are given in does not matter; the names and the
/// bytes do.
#[must_use]
pub fn sha256_of(files: &[(&str, &[u8])]) -> String {
    let mut sorted: Vec<&(&str, &[u8])> = files.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(b.0));
    let mut stream: Vec<u8> = Vec::new();
    for (name, bytes) in sorted {
        stream.extend_from_slice(name.as_bytes());
        stream.push(0);
        stream.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
        stream.extend_from_slice(bytes);
    }
    sha256_hex(&stream)
}

/// Did a `RELEASE` carry a SHA-256 line, and did it match the files?
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seal {
    /// The line is there and matches the files.
    Verified,
    /// An older `RELEASE` with no SHA-256 line: accepted, with the FNV hashes only.
    Absent,
}

fn is_hash(s: &str) -> bool {
    s.len() == 16
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

impl Pack {
    /// `hash  name` for each file, one per line.
    #[must_use]
    pub fn manifest(&self) -> String {
        let mut out = String::new();
        for (name, text) in &self.files {
            let _ = writeln!(out, "{}  {name}", hash(text));
        }
        out
    }

    /// One hash over the manifest: the same files give the same tree.
    #[must_use]
    pub fn tree(&self) -> String {
        hash(&self.manifest())
    }

    #[must_use]
    pub fn file_hash(&self, name: &str) -> Option<String> {
        self.files
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, t)| hash(t))
    }

    /// The SHA-256 over the pack's files (see [`sha256_of`]).
    #[must_use]
    pub fn sha256(&self) -> String {
        let files: Vec<(&str, &[u8])> = self
            .files
            .iter()
            .map(|(n, t)| (n.as_str(), t.as_bytes()))
            .collect();
        sha256_of(&files)
    }

    /// The `RELEASE` text for this pack, with its SHA-256 line.
    #[must_use]
    pub fn release_text(&self) -> String {
        format!(
            "pack: {}\nrelease: {}\nsource: {}\nsha256: {}\n{}",
            self.name,
            self.release,
            self.source,
            self.sha256(),
            self.manifest()
        )
    }
}

type RelLines<'a> = std::iter::Peekable<std::str::Lines<'a>>;

/// Read the optional `sha256:` line of a `RELEASE`.
fn read_claimed(lines: &mut RelLines<'_>) -> Result<Option<String>, String> {
    match lines.next_if(|l| l.starts_with("sha256: ")) {
        Some(l) => {
            let v = l.strip_prefix("sha256: ").unwrap_or_default();
            if !is_sha256(v) {
                return Err("RELEASE: bad sha256 line (want 64 lower-case hex characters)".into());
            }
            Ok(Some(v.to_string()))
        }
        None => Ok(None),
    }
}

/// Read the file lines of a `RELEASE`, fetching each file and checking its hash.
fn read_files<F>(lines: RelLines<'_>, fetch: &F) -> Result<Vec<(String, String)>, String>
where
    F: Fn(&str) -> Option<String>,
{
    let mut files = Vec::new();
    for line in lines {
        let (h, n) = line
            .split_once("  ")
            .filter(|(h, n)| is_hash(h) && is_file_name(n))
            .ok_or_else(|| format!("RELEASE: bad file line `{line}`"))?;
        let text = fetch(n).ok_or_else(|| format!("RELEASE names {n}, which is missing"))?;
        if hash(&text) != h {
            return Err(format!("{n} does not match its hash in RELEASE"));
        }
        files.push((n.to_string(), text));
    }
    if files.is_empty() {
        return Err("RELEASE lists no files".into());
    }
    Ok(files)
}

/// Compare the claimed pack-level SHA-256, if any, with the files.
fn check_seal(pack: &Pack, claimed: Option<String>) -> Result<Seal, String> {
    match claimed {
        Some(c) if c != pack.sha256() => Err(format!(
            "sha256 mismatch: RELEASE of {} {} says {c}, the files give {}",
            pack.name,
            pack.release,
            pack.sha256()
        )),
        Some(_) => Ok(Seal::Verified),
        None => Ok(Seal::Absent),
    }
}

/// Build a pack from a `RELEASE` text and a way to fetch each named file. Every hash in the
/// `RELEASE` must match the file, so a release that does not describe its files is refused. A
/// `sha256:` line, when there, must match the files too; a `RELEASE` without one is accepted.
///
/// # Errors
/// The text is malformed, a file is missing, or a hash does not match.
pub fn from_texts<F>(release_text: &str, fetch: F) -> Result<Pack, String>
where
    F: Fn(&str) -> Option<String>,
{
    from_texts_sealed(release_text, fetch).map(|(p, _)| p)
}

/// Like [`from_texts`], and says whether the `RELEASE` carried a SHA-256 that matched.
///
/// # Errors
/// As [`from_texts`], and `sha256 mismatch` when the line is there and does not match the files.
pub fn from_texts_sealed<F>(release_text: &str, fetch: F) -> Result<(Pack, Seal), String>
where
    F: Fn(&str) -> Option<String>,
{
    let mut lines = release_text.lines().peekable();
    let mut head = |key: &str| -> Result<String, String> {
        lines
            .next()
            .and_then(|l| l.strip_prefix(&format!("{key}: ")))
            .map(str::to_string)
            .ok_or_else(|| format!("RELEASE: expected `{key}: ...`"))
    };
    let (name, release, source) = (head("pack")?, head("release")?, head("source")?);
    if !is_pack_name(&name) || !is_release(&release) {
        return Err("RELEASE: bad pack name or release label".into());
    }
    let claimed = read_claimed(&mut lines)?;
    let files = read_files(lines, &fetch)?;
    let pack = Pack {
        name,
        release,
        source,
        files,
    };
    let seal = check_seal(&pack, claimed)?;
    Ok((pack, seal))
}

/// A pack that is compiled into this program.
///
/// # Errors
/// The name is not a built-in pack.
pub fn embedded(name: &str) -> Result<Pack, String> {
    embedded_sealed(name).map(|(p, _)| p)
}

/// Like [`embedded`], and says whether the `RELEASE` carried a SHA-256 that matched.
///
/// # Errors
/// The name is not a built-in pack.
pub fn embedded_sealed(name: &str) -> Result<(Pack, Seal), String> {
    match name {
        "wiki" => from_texts_sealed(WIKI_RELEASE, |n| {
            WIKI_FILES
                .iter()
                .find(|(f, _)| *f == n)
                .map(|(_, t)| (*t).to_string())
        }),
        _ => Err(format!("no built-in pack named {name} (try: wiki)")),
    }
}

/// A pack read from a folder that holds a `RELEASE` file (for iterating with `--from`).
///
/// # Errors
/// The folder or a file cannot be read, or the `RELEASE` does not describe the files.
pub fn from_dir(dir: &Path) -> Result<Pack, String> {
    from_dir_sealed(dir).map(|(p, _)| p)
}

/// Like [`from_dir`], and says whether the `RELEASE` carried a SHA-256 that matched.
///
/// # Errors
/// As [`from_dir`], and `sha256 mismatch` when the line is there and does not match.
pub fn from_dir_sealed(dir: &Path) -> Result<(Pack, Seal), String> {
    let text = fs::read_to_string(dir.join(RELEASE))
        .map_err(|e| format!("{}: {e}", dir.join(RELEASE).display()))?;
    from_texts_sealed(&text, |n| fs::read_to_string(dir.join(n)).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{put, scratch};

    #[test]
    fn the_built_in_wiki_pack_matches_its_release_file() {
        let p = embedded("wiki").unwrap();
        assert_eq!((p.name.as_str(), p.release.as_str()), ("wiki", "r1"));
        assert_eq!(p.files.len(), 4);
        assert_eq!(p.release_text(), WIKI_RELEASE);
        assert_eq!(embedded_sealed("wiki").unwrap().1, Seal::Verified);
        assert!(embedded("nothing").is_err());
    }

    #[test]
    fn a_release_that_lies_about_a_file_is_refused() {
        let d = scratch();
        put(&d, "a.css", "a{}\n");
        let good = format!(
            "pack: x\nrelease: r1\nsource: s\n{}  a.css\n",
            hash("a{}\n")
        );
        put(&d, RELEASE, &good);
        assert!(from_dir(&d).is_ok());
        put(&d, "a.css", "a{color:red}\n");
        assert!(from_dir(&d).unwrap_err().contains("does not match"));
        put(&d, RELEASE, &good.replace("r1", "one"));
        assert!(from_dir(&d).is_err());
        put(&d, RELEASE, &good.replace("a.css", "../a.css"));
        assert!(from_dir(&d).is_err());
    }

    fn dir_with(release_extra: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
        let d = scratch();
        let mut text = String::from("pack: x\nrelease: r1\nsource: s\n");
        text.push_str(release_extra);
        for (n, t) in files {
            put(&d, n, t);
            let _ = writeln!(text, "{}  {n}", hash(t));
        }
        put(&d, RELEASE, &text);
        d
    }

    /// The stream `sha256_of` feeds, built by hand: name, zero byte, length (eight bytes, big-endian),
    /// bytes, for the files in the order given.
    fn stream(files: &[(&str, &str)]) -> Vec<u8> {
        let mut v = Vec::new();
        for (n, t) in files {
            v.extend_from_slice(n.as_bytes());
            v.push(0);
            v.extend_from_slice(&(t.len() as u64).to_be_bytes());
            v.extend_from_slice(t.as_bytes());
        }
        v
    }

    fn sha_of(files: &[(&str, &str)]) -> String {
        let f: Vec<(&str, &[u8])> = files.iter().map(|(n, t)| (*n, t.as_bytes())).collect();
        sha256_of(&f)
    }

    #[test]
    fn the_sha256_is_over_sorted_names_lengths_and_bytes() {
        let framed = stream(&[("a.css", "a{}\n"), ("b.css", "b{}\n")]);
        assert_eq!(
            sha_of(&[("b.css", "b{}\n"), ("a.css", "a{}\n")]),
            sha256_hex(&framed)
        );
        assert_eq!(
            sha_of(&[("a.css", "a{}\n"), ("b.css", "b{}\n")]),
            sha_of(&[("b.css", "b{}\n"), ("a.css", "a{}\n")])
        );
        assert_ne!(sha_of(&[("a.css", "a{}\n")]), sha_of(&[("c.css", "a{}\n")]));
        assert_ne!(
            sha_of(&[("a.css", "a{}\n")]),
            sha_of(&[("a.css", "a{ }\n")])
        );
    }

    #[test]
    fn a_different_split_into_files_gives_a_different_sha256_even_with_zero_bytes() {
        // Without lengths these two sets would feed the same stream: "a", 0, "x", 0, "b", 0, "y", 0.
        let one = sha_of(&[("a", "x\0b\0y")]);
        let two = sha_of(&[("a", "x"), ("b", "y")]);
        assert_ne!(one, two);
    }

    #[test]
    fn a_name_that_sorts_differently_is_hashed_in_sorted_order_not_release_order() {
        // `B.css` sorts before `a.css` in byte order, though the RELEASE lists `a.css` first.
        let files = [("a.css", "a{}\n"), ("B.css", "b{}\n")];
        let want = sha256_hex(&stream(&[("B.css", "b{}\n"), ("a.css", "a{}\n")]));
        assert_eq!(sha_of(&files), want);
        let d = dir_with(&format!("sha256: {want}\n"), &files);
        let (p, seal) = from_dir_sealed(&d).unwrap();
        assert_eq!(seal, Seal::Verified);
        assert_eq!(p.files[0].0, "a.css");
        assert_eq!(p.sha256(), want);
    }

    #[test]
    fn a_matching_sha256_is_verified() {
        let files = [("a.css", "a{}\n")];
        let d = dir_with(&format!("sha256: {}\n", sha_of(&files)), &files);
        assert_eq!(from_dir_sealed(&d).unwrap().1, Seal::Verified);
        assert!(from_dir(&d).is_ok());
    }

    #[test]
    fn a_wrong_sha256_is_refused_by_name() {
        let files = [("a.css", "a{}\n")];
        let wrong = "0".repeat(64);
        let d = dir_with(&format!("sha256: {wrong}\n"), &files);
        let e = from_dir_sealed(&d).unwrap_err();
        assert!(e.starts_with("sha256 mismatch"), "{e}");
        assert!(from_dir(&d).is_err());
        for bad in [
            "sha256: abc\n".to_string(),
            format!("sha256: {}\n", "A".repeat(64)),
        ] {
            let d = dir_with(&bad, &files);
            assert!(from_dir_sealed(&d).unwrap_err().contains("bad sha256"));
        }
    }

    #[test]
    fn a_release_without_a_sha256_is_accepted_and_says_so() {
        let d = dir_with("", &[("a.css", "a{}\n")]);
        let (p, seal) = from_dir_sealed(&d).unwrap();
        assert_eq!(seal, Seal::Absent);
        assert_eq!(p.files.len(), 1);
    }

    #[test]
    fn a_file_edited_after_the_sha256_was_written_is_refused() {
        let files = [("a.css", "a{}\n"), ("b.css", "b{}\n")];
        let d = dir_with(&format!("sha256: {}\n", sha_of(&files)), &files);
        assert!(from_dir_sealed(&d).is_ok());
        put(&d, "b.css", "b{color:red}\n");
        // the FNV line catches it first
        assert!(from_dir_sealed(&d)
            .unwrap_err()
            .contains("does not match its hash"));
        // with the FNV line corrected and the sha256 line left alone, the sha256 line refuses
        let mut text = format!(
            "pack: x\nrelease: r1\nsource: s\nsha256: {}\n",
            sha_of(&files)
        );
        for n in ["a.css", "b.css"] {
            let t = fs::read_to_string(d.join(n)).unwrap();
            let _ = writeln!(text, "{}  {n}", hash(&t));
        }
        put(&d, RELEASE, &text);
        assert!(from_dir_sealed(&d)
            .unwrap_err()
            .starts_with("sha256 mismatch"));
    }

    #[test]
    fn names_and_labels_are_checked() {
        assert!(is_file_name("app.css") && !is_file_name(".hidden") && !is_file_name("a/b"));
        assert!(is_release("r12") && !is_release("12") && !is_release("r"));
        assert_eq!(release_number("r7"), Some(7));
    }
}
