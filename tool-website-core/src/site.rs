// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! `site`: a site's own folder and the releases cut from it. Layout version 1, ruled by the operator 2026-12-28 (four entries only).
//!
//! ```text
//! websites/<site>/
//!   site.lock        key: value lines: site, [pack, pack_release (both or neither: a site may have no pack)], [pack_sha256], [token_release], [tenant], created, index_format
//!   index.csv        append-only: one row for each file of each release, and one for each change of `current`
//!   releases/rN/     create-only: the files of one release and a MANIFEST (sha256  size  name)
//!   current          one line naming the release now served (a file, not a link)
//! ```
//!
//! Only `cut` and `current` write `releases/`, `index.csv` and `current`, and each is run by a
//! person who gives the decision reference, their initials and the date. `init` writes `site.lock`
//! and the empty `index.csv`. `check` reads only. Nothing here talks to a server.
//! Hashes in this module are SHA-256 (from `tool-flatfile-core`); the pack tree hash stays FNV-1a.
//! The register is opened and its header checked before anything is written. A failure while
//! writing a release removes the folder it made. If the process is killed part-way, a folder with
//! no rows may stay behind; `check` reports it as "not a version" and a later `cut` takes the next number.

use crate::pack::{is_file_name, is_pack_name, is_release, release_number};
use crate::release::{is_date, is_decision};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use tool_flatfile_core::sha256::sha256_hex;
use tool_precedent_core::csv;

/// The site's lock file.
pub const LOCK: &str = "site.lock";
/// The append-only register of files and of `current`.
pub const INDEX: &str = "index.csv";
/// The list of a release's files, inside `releases/rN/`.
pub const MANIFEST: &str = "MANIFEST";
/// The one-line file that names the release now served.
pub const CURRENT: &str = "current";
const RELEASES: &str = "releases";
/// The second column is `version` because the shared register reader requires it; it holds `rN`.
const HEADER: &str =
    "row_id,version,kind,name,sha256,size,status,decision_ref,initials,date,prepared_by";
/// The index format written by `init` and named in `site.lock` as `index_format`. Format 2 adds the
/// `prepared_by` column at the end of each row; an index of format 1 (ten columns) is refused, not migrated.
pub const INDEX_FORMAT: u32 = 2;
/// The reserved token for a file a model prepared. It is never a person's initials (decision O3).
pub const MODEL_PREPARED: &str = "MDL";
const DEPTH: usize = 8;

/// 2 or 3 capital letters, and not the reserved token `MDL`, which marks a model's work and is never a person.
#[must_use]
pub fn is_initials(s: &str) -> bool {
    (2..=3).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_uppercase()) && s != MODEL_PREPARED
}

/// Who prepared a file: `MDL` (a model) or the preparing person's initials.
#[must_use]
pub fn is_prepared_by(s: &str) -> bool {
    s == MODEL_PREPARED || is_initials(s)
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

fn canonical_release(s: &str) -> Option<u32> {
    release_number(s).filter(|n| is_release(s) && format!("r{n}") == s)
}

/// What `init` is told. Optional values are left out of `site.lock` when absent.
#[derive(Debug, Default, Clone)]
pub struct InitArgs {
    /// The pack and its release come together; a site with no pack leaves both `None`.
    pub pack: Option<String>,
    pub pack_release: Option<String>,
    pub pack_sha256: Option<String>,
    pub token_release: Option<String>,
    pub tenant: Option<String>,
    pub date: String,
}

/// The person's own reference, initials and date for one write.
#[derive(Debug, Clone, Copy)]
pub struct Sign<'a> {
    pub decision: &'a str,
    pub initials: &'a str,
    pub date: &'a str,
    /// Who prepared the files of a cut: `MDL` or initials. Empty for `current`, which prepares nothing.
    pub prepared_by: &'a str,
}

impl Sign<'_> {
    fn check(&self) -> Result<(), String> {
        if !is_decision(self.decision) {
            return Err("--decision must be 12 to 24 lower-case hex characters".into());
        }
        if !is_initials(self.initials) {
            return Err(
                "--initials must be 2 or 3 capital letters, and MDL is reserved for a model".into(),
            );
        }
        if !is_date(self.date) {
            return Err("--date must be YYYY-MM-DD".into());
        }
        Ok(())
    }

    /// A cut also names who prepared the files.
    fn check_cut(&self) -> Result<(), String> {
        self.check()?;
        if !is_prepared_by(self.prepared_by) {
            return Err("--prepared-by must be MDL (a model) or 2 or 3 capital letters".into());
        }
        Ok(())
    }

    /// A switch prepares nothing, so it names no preparer.
    fn check_switch(&self) -> Result<(), String> {
        self.check()?;
        if self.prepared_by.is_empty() {
            Ok(())
        } else {
            Err("site current takes no --prepared-by".into())
        }
    }
}

/// What one `cut` wrote.
#[derive(Debug, PartialEq, Eq)]
pub struct Cut {
    pub release: String,
    pub files: usize,
    pub bytes: u64,
}

/// What one `current` wrote.
#[derive(Debug, PartialEq, Eq)]
pub struct Switched {
    pub release: String,
    pub previous: Option<String>,
}

/// What `check` found. Names are `rN/name`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub releases: usize,
    pub files: usize,
    pub ok: usize,
    pub changed: Vec<String>,
    pub missing: Vec<String>,
    pub not_version: Vec<String>,
    pub manifest_bad: Vec<String>,
    pub other: Vec<String>,
    pub current: Option<String>,
}

impl Report {
    /// True when nothing failed.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.changed.is_empty()
            && self.missing.is_empty()
            && self.not_version.is_empty()
            && self.manifest_bad.is_empty()
            && self.other.is_empty()
    }
}

struct Row {
    id: u64,
    release: String,
    kind: String,
    name: String,
    sha256: String,
    size: String,
    status: String,
    decision: String,
    initials: String,
    date: String,
    prepared_by: String,
}

impl Row {
    fn line(&self) -> String {
        [
            self.id.to_string(),
            self.release.clone(),
            self.kind.clone(),
            csv::field(&self.name),
            self.sha256.clone(),
            self.size.clone(),
            self.status.clone(),
            self.decision.clone(),
            self.initials.clone(),
            self.date.clone(),
            self.prepared_by.clone(),
        ]
        .join(",")
    }
}

fn site_path(site: &Path, name: &str) -> PathBuf {
    site.join(name)
}

fn require_site(site: &Path) -> Result<(), String> {
    if site_path(site, LOCK).is_file() {
        Ok(())
    } else {
        Err(format!(
            "{} is not a site: there is no {LOCK} (run site init first)",
            site.display()
        ))
    }
}

fn read_index(site: &Path) -> Result<Vec<Row>, String> {
    let path = site_path(site, INDEX);
    let at = |e: String| format!("{}: {e}", path.display());
    let text = csv::read_text(&path).map_err(|e| at(e.to_string()))?;
    let rows = csv::parse_records(&text).map_err(at)?;
    csv::check_first_is_header(&rows).map_err(at)?;
    csv::check_header(&path, HEADER)?;
    let body = rows.get(1..).unwrap_or_default();
    csv::check_widths(body, "11", |n| n == 11).map_err(at)?;
    let mut out = Vec::new();
    for (line, r) in body {
        let c = |i: usize| r.get(i).cloned().unwrap_or_default();
        let id = c(0)
            .parse::<u64>()
            .map_err(|_| format!("{}: line {line}: row_id is not a number", path.display()))?;
        out.push(Row {
            id,
            release: c(1),
            kind: c(2),
            name: c(3),
            sha256: c(4),
            size: c(5),
            status: c(6),
            decision: c(7),
            initials: c(8),
            date: c(9),
            prepared_by: c(10),
        });
    }
    Ok(out)
}

fn next_id(rows: &[Row]) -> Result<u64, String> {
    rows.iter()
        .map(|r| r.id)
        .max()
        .map_or(Ok(1), |m| m.checked_add(1).ok_or("row_id is full".into()))
}

/// Start a site: write `site.lock` and an `index.csv` with only its header.
///
/// # Errors
/// A value is malformed, the folder name is not plain, `site.lock` already exists, or a file cannot be written.
pub fn init(site: &Path, a: &InitArgs) -> Result<(), String> {
    let name = site
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| is_file_name(n))
        .ok_or("the site folder's own name must be a plain name (letters, digits, . _ -)")?;
    check_init_args(a)?;
    let lock = site_path(site, LOCK);
    if lock.exists() {
        return Err(format!(
            "{} already exists; a site is started once",
            lock.display()
        ));
    }
    let index = site_path(site, INDEX);
    let index_was_there = index.exists();
    drop(csv::open_for_append(&index, HEADER)?);
    let text = lock_text(name, a);
    if let Err(e) = csv::write_file_atomic(&lock, &text) {
        if !index_was_there {
            let _ = std::fs::remove_file(&index);
        }
        return Err(format!("{}: {e}", lock.display()));
    }
    Ok(())
}

/// Refuse a malformed value in the arguments of `init`.
fn check_init_args(a: &InitArgs) -> Result<(), String> {
    if a.pack.is_some() != a.pack_release.is_some() {
        return Err(
            "--pack and --release come together: give both, or neither for a site with no pack"
                .into(),
        );
    }
    if a.pack.as_deref().is_some_and(|p| !is_pack_name(p)) {
        return Err("--pack must be lower-case letters, digits and hyphens".into());
    }
    if a.pack_release.as_deref().is_some_and(|r| !is_release(r)) {
        return Err("--release must be r and a number".into());
    }
    if a.pack_sha256.is_some() && a.pack.is_none() {
        return Err("--pack-sha256 needs a pack".into());
    }
    if a.pack_sha256.as_deref().is_some_and(|h| !is_sha256(h)) {
        return Err("--pack-sha256 must be 64 lower-case hex characters".into());
    }
    if a.token_release.as_deref().is_some_and(|t| !is_release(t)) {
        return Err("--token-release must be r and a number".into());
    }
    if a.tenant.as_deref().is_some_and(|t| !is_file_name(t)) {
        return Err("--tenant must be a plain name".into());
    }
    if !is_date(&a.date) {
        return Err("--date must be YYYY-MM-DD".into());
    }
    Ok(())
}

/// The text of `site.lock`.
fn lock_text(name: &str, a: &InitArgs) -> String {
    let mut text = format!("site: {name}\n");
    for (k, v) in [
        ("pack", &a.pack),
        ("pack_release", &a.pack_release),
        ("pack_sha256", &a.pack_sha256),
        ("token_release", &a.token_release),
        ("tenant", &a.tenant),
    ] {
        if let Some(v) = v {
            let _ = writeln!(text, "{k}: {v}");
        }
    }
    let _ = writeln!(text, "created: {}", a.date);
    let _ = writeln!(text, "index_format: {INDEX_FORMAT}");
    text
}

struct Item {
    name: String,
    data: Vec<u8>,
}

fn plain_entries(dir: &Path) -> Result<Vec<(String, std::fs::Metadata, PathBuf)>, String> {
    let mut out = Vec::new();
    let rd = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for e in rd {
        let e = e.map_err(|e| format!("{}: {e}", dir.display()))?;
        let name = e
            .file_name()
            .into_string()
            .map_err(|_| format!("{}: a name is not valid UTF-8", dir.display()))?;
        let md = std::fs::symlink_metadata(e.path())
            .map_err(|e2| format!("{}/{name}: {e2}", dir.display()))?;
        out.push((name, md, e.path()));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn read_candidate(dir: &Path) -> Result<Vec<Item>, String> {
    let mut items = Vec::new();
    for (name, md, path) in plain_entries(dir)? {
        if !is_file_name(&name) || name == MANIFEST {
            return Err(format!(
                "{name}: a candidate holds plain names only (no hidden file, no {MANIFEST}, letters, digits, . _ -, up to 64)"
            ));
        }
        if md.is_file() {
            let data = std::fs::read(&path).map_err(|e| format!("{name}: {e}"))?;
            items.push(Item { name, data });
        } else if md.is_dir() {
            let inner = plain_entries(&path)?;
            if inner.is_empty() {
                return Err(format!("{name}: an empty folder"));
            }
            for (n2, md2, p2) in inner {
                if !is_file_name(&n2) || !md2.is_file() {
                    return Err(format!(
                        "{name}/{n2}: a folder holds plain files only (one level, no link, no hidden file)"
                    ));
                }
                let data = std::fs::read(&p2).map_err(|e| format!("{name}/{n2}: {e}"))?;
                items.push(Item {
                    name: format!("{name}/{n2}"),
                    data,
                });
            }
        } else {
            return Err(format!("{name}: a link or special file is not allowed"));
        }
    }
    if items.is_empty() {
        return Err("the candidate has no files".into());
    }
    items.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(items)
}

fn manifest_text(items: &[(String, String, usize)]) -> String {
    let mut s = String::new();
    for (name, sha, size) in items {
        let _ = writeln!(s, "{sha}  {size}  {name}");
    }
    s
}

/// The release folders under `releases/`: canonical `rN` folders, and every other entry.
/// Canonical release folders (number, name) and every other entry of `releases/`.
type Listing = (Vec<(u32, String)>, Vec<String>);

fn list_releases(site: &Path) -> Result<Listing, String> {
    let dir = site_path(site, RELEASES);
    if !dir.exists() {
        return Ok((Vec::new(), Vec::new()));
    }
    let (mut good, mut odd) = (Vec::new(), Vec::new());
    for (name, md, _) in plain_entries(&dir)? {
        match canonical_release(&name) {
            Some(n) if md.is_dir() => good.push((n, name)),
            _ => odd.push(name),
        }
    }
    good.sort();
    Ok((good, odd))
}

fn create_new(path: &Path, data: &[u8]) -> Result<(), String> {
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    f.write_all(data)
        .and_then(|()| f.sync_all())
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn write_release(dir: &Path, items: &[Item], manifest: &str) -> Result<(), String> {
    std::fs::create_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for it in items {
        let p = dir.join(&it.name);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        create_new(&p, &it.data)?;
    }
    create_new(&dir.join(MANIFEST), manifest.as_bytes())
}

/// Copy a candidate into the next `releases/rN/` and record every file in `index.csv`.
///
/// # Errors
/// The decision, initials or date is malformed, the site is not started, the candidate is empty or
/// holds a name that is not plain, or something cannot be written; then nothing is left behind.
pub fn cut(site: &Path, from: &Path, sign: &Sign<'_>) -> Result<Cut, String> {
    sign.check_cut()?;
    require_site(site)?;
    let rows = read_index(site)?;
    let items = read_candidate(from)?;
    let (dirs, odd) = list_releases(site)?;
    let top = dirs
        .iter()
        .map(|d| d.0)
        .chain(rows.iter().filter_map(|r| canonical_release(&r.release)))
        .max()
        .unwrap_or(0);
    let n = top.checked_add(1).ok_or("the release numbers are full")?;
    if !odd.is_empty() {
        return Err(format!(
            "releases/ holds {} entry(ies) that are not a release folder; run site check",
            odd.len()
        ));
    }
    let release = format!("r{n}");
    let hashed: Vec<(String, String, usize)> = items
        .iter()
        .map(|i| (i.name.clone(), sha256_hex(&i.data), i.data.len()))
        .collect();
    let text = cut_rows_text(&rows, &hashed, &release, sign)?;
    write_cut(site, &release, &items, &hashed, &text)?;
    Ok(Cut {
        release,
        files: items.len(),
        bytes: items.iter().map(|i| i.data.len() as u64).sum(),
    })
}

/// The index lines for every file of a new release.
fn cut_rows_text(
    rows: &[Row],
    hashed: &[(String, String, usize)],
    release: &str,
    sign: &Sign<'_>,
) -> Result<String, String> {
    let mut id = next_id(rows)?;
    let mut text = String::new();
    for (name, sha, size) in hashed {
        let row = Row {
            id,
            release: release.to_string(),
            kind: "file".into(),
            name: name.clone(),
            sha256: sha.clone(),
            size: size.to_string(),
            status: "live".into(),
            decision: sign.decision.into(),
            initials: sign.initials.into(),
            date: sign.date.into(),
            prepared_by: sign.prepared_by.into(),
        };
        text.push_str(&row.line());
        text.push('\n');
        id = id.checked_add(1).ok_or("row_id is full")?;
    }
    Ok(text)
}

/// Write the release folder, then its rows; if either fails, remove the folder.
fn write_cut(
    site: &Path,
    release: &str,
    items: &[Item],
    hashed: &[(String, String, usize)],
    text: &str,
) -> Result<(), String> {
    let mut index = csv::open_for_append(&site_path(site, INDEX), HEADER)?;
    let releases = site_path(site, RELEASES);
    std::fs::create_dir_all(&releases).map_err(|e| format!("{}: {e}", releases.display()))?;
    let dir = releases.join(release);
    let done = write_release(&dir, items, &manifest_text(hashed)).and_then(|()| {
        index
            .write_all(text.as_bytes())
            .and_then(|()| index.sync_all())
            .map_err(|e| format!("{}: {e}", site_path(site, INDEX).display()))
    });
    if let Err(e) = done {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(e);
    }
    Ok(())
}

/// Every plain file under `dir`, as `a/b` names (the top-level MANIFEST left out), and every link
/// or special entry (named, never followed). Folders are read in name order, each one in place
/// before the entries after it; an explicit stack of entries still to visit replaces recursion.
fn walk(
    dir: &Path,
    prefix: &str,
    depth: usize,
    out: &mut (Vec<String>, Vec<String>),
) -> Result<(), String> {
    let mut todo: Vec<Pending> = Vec::new();
    push_entries(&mut todo, dir, prefix, depth)?;
    while let Some(p) = todo.pop() {
        let rel = if p.prefix.is_empty() {
            p.name.clone()
        } else {
            format!("{}/{}", p.prefix, p.name)
        };
        if p.md.is_dir() && p.depth < DEPTH {
            push_entries(&mut todo, &p.path, &rel, p.depth + 1)?;
        } else if p.md.is_file() {
            if !(p.prefix.is_empty() && p.name == MANIFEST) {
                out.0.push(rel);
            }
        } else {
            out.1.push(rel);
        }
    }
    Ok(())
}

/// An entry of a folder that `walk` has yet to visit.
struct Pending {
    name: String,
    md: std::fs::Metadata,
    path: PathBuf,
    prefix: String,
    depth: usize,
}

/// Read `dir` and put its entries on the stack so that the first by name is taken first.
fn push_entries(
    todo: &mut Vec<Pending>,
    dir: &Path,
    prefix: &str,
    depth: usize,
) -> Result<(), String> {
    for (name, md, path) in plain_entries(dir)?.into_iter().rev() {
        todo.push(Pending {
            name,
            md,
            path,
            prefix: prefix.to_string(),
            depth,
        });
    }
    Ok(())
}

fn parse_manifest(text: &str) -> Option<BTreeMap<String, (String, usize)>> {
    let mut m = BTreeMap::new();
    for line in text.lines() {
        let mut p = line.splitn(3, "  ");
        let (sha, size, name) = (p.next()?, p.next()?, p.next()?);
        if !is_sha256(sha)
            || m.insert(name.to_string(), (sha.to_string(), size.parse().ok()?))
                .is_some()
        {
            return None;
        }
    }
    Some(m)
}

/// Compare one release folder with its index rows and its MANIFEST; add what fails to `rep`.
fn verify(site: &Path, release: &str, rows: &[Row], rep: &mut Report) -> Result<(), String> {
    let dir = site_path(site, RELEASES).join(release);
    let mut found = (Vec::new(), Vec::new());
    walk(&dir, "", 0, &mut found)?;
    let label = |n: &str| format!("{release}/{n}");
    rep.not_version.extend(found.1.iter().map(|n| label(n)));
    let mut have: BTreeMap<&str, &Row> = BTreeMap::new();
    for r in rows
        .iter()
        .filter(|r| r.kind == "file" && r.release == release)
    {
        if have.insert(r.name.as_str(), r).is_some() {
            rep.other.push(format!("{} has two rows", label(&r.name)));
        }
    }
    let mut actual: BTreeMap<String, (String, usize)> = BTreeMap::new();
    for name in &found.0 {
        rep.files += 1;
        let data = std::fs::read(dir.join(name)).map_err(|e| format!("{}: {e}", label(name)))?;
        let sum = (sha256_hex(&data), data.len());
        match have.get(name.as_str()) {
            None => rep.not_version.push(label(name)),
            Some(r) if r.sha256 == sum.0 && r.size == sum.1.to_string() => rep.ok += 1,
            Some(_) => rep.changed.push(label(name)),
        }
        actual.insert(name.clone(), sum);
    }
    for name in have.keys().filter(|k| !actual.contains_key(**k)) {
        rep.missing.push(label(name));
    }
    let listed = std::fs::read_to_string(dir.join(MANIFEST))
        .ok()
        .and_then(|t| parse_manifest(&t));
    if listed.as_ref() != Some(&actual) {
        rep.manifest_bad.push(release.to_string());
    }
    Ok(())
}

fn read_current(site: &Path) -> Result<Option<String>, String> {
    let path = site_path(site, CURRENT);
    match std::fs::read_to_string(&path) {
        Ok(t) => {
            let mut lines = t.lines();
            match (lines.next(), lines.next()) {
                (Some(l), None) if canonical_release(l).is_some() => Ok(Some(l.to_string())),
                _ => Err(format!(
                    "{}: it must hold one line naming a release",
                    path.display()
                )),
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Read the whole site and report. Writes nothing.
///
/// # Errors
/// The site is not started, `index.csv` cannot be read, or a file cannot be read.
pub fn check(site: &Path) -> Result<Report, String> {
    require_site(site)?;
    let rows = read_index(site)?;
    let (dirs, odd) = list_releases(site)?;
    let mut rep = Report {
        releases: dirs.len(),
        not_version: odd.iter().map(|o| format!("releases/{o}")).collect(),
        ..Report::default()
    };
    check_lock_format(site, &mut rep);
    let mut ids = std::collections::BTreeSet::new();
    for r in &rows {
        if !ids.insert(r.id) {
            rep.other.push(format!("row_id {} is used twice", r.id));
        }
        if !["file", "current", "superseded"].contains(&r.kind.as_str()) {
            rep.other.push(format!("row {} has an unknown kind", r.id));
        }
    }
    for (_, d) in &dirs {
        verify(site, d, &rows, &mut rep)?;
    }
    for r in rows.iter().filter(|r| r.kind == "file") {
        if !dirs.iter().any(|d| d.1 == r.release) {
            rep.missing.push(format!("{}/{}", r.release, r.name));
        }
    }
    let last = rows
        .iter()
        .rev()
        .find(|r| r.kind == "current")
        .map(|r| r.release.clone());
    match read_current(site) {
        Err(e) => rep.other.push(e),
        Ok(cur) => {
            if cur
                .as_ref()
                .is_some_and(|c| !dirs.iter().any(|d| &d.1 == c))
            {
                rep.other
                    .push("current names a release that has no folder".into());
            }
            if cur != last {
                rep.other
                    .push("current does not match the last current row of the index".into());
            }
            rep.current = cur;
        }
    }
    Ok(rep)
}

/// Report a `site.lock` that does not name the index format this tool writes.
fn check_lock_format(site: &Path, rep: &mut Report) {
    let lock = site_path(site, LOCK);
    let want = format!("index_format: {INDEX_FORMAT}");
    match std::fs::read_to_string(&lock) {
        Ok(t) if t.lines().any(|l| l == want) => {}
        Ok(_) => rep.other.push(format!("{LOCK} does not say {want}")),
        Err(e) => rep.other.push(format!("{}: {e}", lock.display())),
    }
}

/// Name `release` as the one now served: write the one-line `current` file and add index rows.
///
/// # Errors
/// The decision, initials or date is malformed, the release does not exist, its files no longer
/// match its MANIFEST and rows, it is already current, or something cannot be written.
pub fn set_current(site: &Path, release: &str, sign: &Sign<'_>) -> Result<Switched, String> {
    sign.check_switch()?;
    require_site(site)?;
    if canonical_release(release).is_none() {
        return Err("--release must be r and a number, written as r1, r2, ...".into());
    }
    let rows = read_index(site)?;
    if !site_path(site, RELEASES).join(release).is_dir() {
        return Err(format!("{release} does not exist"));
    }
    require_matching(site, release, &rows)?;
    let previous = read_current(site)?;
    if previous.as_deref() == Some(release) {
        return Err(format!("{release} is already current"));
    }
    let mut index = csv::open_for_append(&site_path(site, INDEX), HEADER)?;
    let text = switch_rows_text(&rows, previous.as_deref(), release, sign)?;
    let cur = site_path(site, CURRENT);
    csv::write_file_atomic(&cur, &format!("{release}\n"))
        .map_err(|e| format!("{}: {e}", cur.display()))?;
    let wrote = index
        .write_all(text.as_bytes())
        .and_then(|()| index.sync_all());
    if let Err(e) = wrote {
        let _ = match &previous {
            Some(p) => csv::write_file_atomic(&cur, &format!("{p}\n")),
            None => std::fs::remove_file(&cur),
        };
        return Err(format!("{}: {e}", site_path(site, INDEX).display()));
    }
    Ok(Switched {
        release: release.into(),
        previous,
    })
}

/// Refuse a release whose files no longer match its MANIFEST and rows, or that has no files.
fn require_matching(site: &Path, release: &str, rows: &[Row]) -> Result<(), String> {
    let mut rep = Report::default();
    verify(site, release, rows, &mut rep)?;
    if !rep.is_clean() || rep.files == 0 {
        return Err(format!(
            "{release} does not match its MANIFEST and rows ({} changed, {} missing, {} not a version, {} manifest wrong); run site check",
            rep.changed.len(),
            rep.missing.len(),
            rep.not_version.len(),
            rep.manifest_bad.len()
        ));
    }
    Ok(())
}

/// The index lines for a switch: `superseded` for the old release if any, then `current`.
fn switch_rows_text(
    rows: &[Row],
    previous: Option<&str>,
    release: &str,
    sign: &Sign<'_>,
) -> Result<String, String> {
    let mut id = next_id(rows)?;
    let mut text = String::new();
    let mut add = |rel: &str, kind: &str| {
        let row = Row {
            id,
            release: rel.into(),
            kind: kind.into(),
            name: String::new(),
            sha256: String::new(),
            size: String::new(),
            status: kind.into(),
            decision: sign.decision.into(),
            initials: sign.initials.into(),
            date: sign.date.into(),
            prepared_by: String::new(),
        };
        text.push_str(&row.line());
        text.push('\n');
        id = id.saturating_add(1);
    };
    if let Some(p) = previous {
        add(p, "superseded");
    }
    add(release, "current");
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{put, scratch};

    const D: &str = "0123456789ab";
    const DATE: &str = "2026-12-23";
    const SIGN: Sign<'static> = Sign {
        decision: D,
        initials: "AB",
        date: DATE,
        prepared_by: "MDL",
    };
    /// A switch of `current` prepares nothing.
    const SWITCH: Sign<'static> = Sign {
        prepared_by: "",
        ..SIGN
    };

    fn args() -> InitArgs {
        InitArgs {
            pack: Some("wiki".into()),
            pack_release: Some("r1".into()),
            date: DATE.into(),
            ..InitArgs::default()
        }
    }

    fn new_site() -> PathBuf {
        let site = scratch().join("demo");
        init(&site, &args()).unwrap();
        site
    }

    fn candidate(files: &[(&str, &str)]) -> PathBuf {
        let d = scratch();
        for (n, t) in files {
            put(&d, n, t);
        }
        d
    }

    fn index_text(site: &Path) -> String {
        std::fs::read_to_string(site.join(INDEX)).unwrap()
    }

    #[test]
    fn init_writes_the_lock_in_a_fixed_order_and_an_empty_index() {
        let site = scratch().join("demo");
        let mut a = args();
        a.pack_sha256 = Some("a".repeat(64));
        a.token_release = Some("r2".into());
        a.tenant = Some("acme".into());
        init(&site, &a).unwrap();
        let lock = std::fs::read_to_string(site.join(LOCK)).unwrap();
        let keys: Vec<&str> = lock.lines().filter_map(|l| l.split(':').next()).collect();
        assert_eq!(
            keys,
            [
                "site",
                "pack",
                "pack_release",
                "pack_sha256",
                "token_release",
                "tenant",
                "created",
                "index_format"
            ]
        );
        assert!(lock.starts_with("site: demo\npack: wiki\npack_release: r1\n"));
        assert_eq!(index_text(&site), format!("{HEADER}\n"));
        let plain = scratch().join("plain");
        init(&plain, &args()).unwrap();
        assert_eq!(
            std::fs::read_to_string(plain.join(LOCK))
                .unwrap()
                .lines()
                .count(),
            5
        );
    }

    #[test]
    fn a_site_with_no_pack_has_a_lock_without_pack_lines_and_still_checks_clean() {
        let site = scratch().join("home");
        let mut a = args();
        a.pack = None;
        a.pack_release = None;
        a.tenant = Some("acme".into());
        init(&site, &a).unwrap();
        let lock = std::fs::read_to_string(site.join(LOCK)).unwrap();
        assert_eq!(
            lock,
            format!(
                "site: home
tenant: acme
created: {DATE}
index_format: 2
"
            )
        );
        assert!(!lock.contains("pack"));
        assert!(check(&site).is_ok());
    }

    #[test]
    fn a_pack_and_its_release_come_together() {
        for (pack, release, sha) in [
            (Some("wiki"), None, None),
            (None, Some("r1"), None),
            (None, None, Some("a".repeat(64))),
        ] {
            let site = scratch().join("half");
            let mut a = args();
            a.pack = pack.map(Into::into);
            a.pack_release = release.map(Into::into);
            a.pack_sha256 = sha;
            assert!(init(&site, &a).is_err());
            assert!(!site.join(LOCK).exists());
        }
    }

    #[test]
    fn init_refuses_an_existing_lock_and_bad_values_and_writes_nothing() {
        let site = new_site();
        let before = std::fs::read_to_string(site.join(LOCK)).unwrap();
        assert!(init(&site, &args()).unwrap_err().contains("already exists"));
        assert_eq!(std::fs::read_to_string(site.join(LOCK)).unwrap(), before);
        let other = scratch().join("x");
        for bad in [
            InitArgs {
                pack: Some("Wiki".into()),
                ..args()
            },
            InitArgs {
                pack_release: Some("1".into()),
                ..args()
            },
            InitArgs {
                date: "2026-13-01".into(),
                ..args()
            },
            InitArgs {
                pack_sha256: Some("abc".into()),
                ..args()
            },
            InitArgs {
                token_release: Some("t".into()),
                ..args()
            },
            InitArgs {
                tenant: Some("a b".into()),
                ..args()
            },
        ] {
            assert!(init(&other, &bad).is_err());
        }
        assert!(!other.exists());
        assert!(init(Path::new("."), &args()).is_err());
    }

    #[test]
    fn cut_copies_the_files_writes_a_manifest_and_one_row_for_each_file() {
        let site = new_site();
        let c = candidate(&[("a.html", "A\n"), ("sub/b.css", "b{}\n")]);
        let r = cut(&site, &c, &SIGN).unwrap();
        assert_eq!(
            r,
            Cut {
                release: "r1".into(),
                files: 2,
                bytes: 6
            }
        );
        let dir = site.join("releases/r1");
        assert_eq!(
            std::fs::read_to_string(dir.join("sub/b.css")).unwrap(),
            "b{}\n"
        );
        let m = std::fs::read_to_string(dir.join(MANIFEST)).unwrap();
        let lines: Vec<&str> = m.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].ends_with("  2  a.html") && lines[0].len() == 64 + 2 + 1 + 2 + 6);
        assert_eq!(lines[0].split("  ").next().unwrap(), sha256_hex(b"A\n"));
        let idx = index_text(&site);
        let rows: Vec<&str> = idx.lines().collect();
        assert_eq!(rows.len(), 3);
        assert!(
            rows[1].starts_with("1,r1,file,a.html,")
                && rows[1].ends_with(&format!(",live,{D},AB,{DATE},MDL"))
        );
        assert!(rows[2].starts_with("2,r1,file,sub/b.css,"));
        assert!(check(&site).unwrap().is_clean());
    }

    #[test]
    fn a_second_cut_is_r2_and_leaves_r1_untouched() {
        let site = new_site();
        cut(&site, &candidate(&[("a.html", "one\n")]), &SIGN).unwrap();
        let before = (
            std::fs::read(site.join("releases/r1/a.html")).unwrap(),
            std::fs::read(site.join("releases/r1").join(MANIFEST)).unwrap(),
            index_text(&site),
        );
        let r = cut(
            &site,
            &candidate(&[("a.html", "two\n"), ("b.html", "b\n")]),
            &SIGN,
        )
        .unwrap();
        assert_eq!(r.release, "r2");
        assert_eq!(
            std::fs::read(site.join("releases/r1/a.html")).unwrap(),
            before.0
        );
        assert_eq!(
            std::fs::read(site.join("releases/r1").join(MANIFEST)).unwrap(),
            before.1
        );
        let now = index_text(&site);
        assert!(now.starts_with(&before.2), "old rows are unchanged");
        assert!(now.lines().last().unwrap().starts_with("3,r2,file,b.html,"));
        let rep = check(&site).unwrap();
        assert!((rep.releases, rep.files, rep.ok) == (2, 3, 3) && rep.is_clean());
    }

    #[test]
    fn two_cuts_in_a_row_from_one_candidate_give_two_releases() {
        let site = new_site();
        let c = candidate(&[("a.html", "same\n")]);
        assert_eq!(cut(&site, &c, &SIGN).unwrap().release, "r1");
        assert_eq!(cut(&site, &c, &SIGN).unwrap().release, "r2");
        assert_eq!(index_text(&site).lines().count(), 3);
        assert!(check(&site).unwrap().is_clean());
    }

    #[test]
    fn cut_refuses_what_it_must_and_leaves_the_site_as_it_was() {
        let site = new_site();
        let before = index_text(&site);
        let good = candidate(&[("a.html", "x\n")]);
        let bad_sign = |decision, initials, date| Sign {
            decision,
            initials,
            date,
            prepared_by: "MDL",
        };
        assert!(cut(&site, &good, &bad_sign("xyz", "AB", DATE))
            .unwrap_err()
            .contains("decision"));
        assert!(cut(&site, &good, &bad_sign(D, "ab", DATE))
            .unwrap_err()
            .contains("initials"));
        assert!(cut(&site, &good, &bad_sign(D, "ABCD", DATE)).is_err());
        assert!(cut(&site, &good, &bad_sign(D, "A", DATE)).is_err());
        assert!(cut(&site, &good, &bad_sign(D, "AB", "2026-1-1"))
            .unwrap_err()
            .contains("date"));
        assert!(cut(&site, &candidate(&[]), &SIGN)
            .unwrap_err()
            .contains("no files"));
        assert!(cut(&site, &candidate(&[(".hidden", "x")]), &SIGN)
            .unwrap_err()
            .contains(".hidden"));
        assert!(cut(
            &site,
            &candidate(&[("a.html", "x"), ("sub/.h", "x")]),
            &SIGN
        )
        .is_err());
        assert!(cut(&site, &candidate(&[("sub/deeper/a.html", "x")]), &SIGN).is_err());
        assert!(cut(&site, &candidate(&[(MANIFEST, "x")]), &SIGN).is_err());
        let spaced = candidate(&[("a b.html", "x")]);
        assert!(cut(&site, &spaced, &SIGN).is_err());
        let empty_sub = candidate(&[("a.html", "x")]);
        std::fs::create_dir(empty_sub.join("sub")).unwrap();
        assert!(cut(&site, &empty_sub, &SIGN)
            .unwrap_err()
            .contains("empty folder"));
        assert!(cut(&site, &scratch().join("nope"), &SIGN).is_err());
        assert!(!site.join("releases").exists());
        assert_eq!(index_text(&site), before);
    }

    #[test]
    fn a_folder_that_is_not_a_site_is_refused() {
        let d = scratch();
        let c = candidate(&[("a.html", "x")]);
        assert!(cut(&d, &c, &SIGN).unwrap_err().contains("not a site"));
        assert!(check(&d).unwrap_err().contains("not a site"));
        assert!(set_current(&d, "r1", &SWITCH)
            .unwrap_err()
            .contains("not a site"));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_the_candidate_is_refused() {
        let site = new_site();
        let c = candidate(&[("a.html", "x")]);
        std::os::unix::fs::symlink("a.html", c.join("l.html")).unwrap();
        assert!(cut(&site, &c, &SIGN).unwrap_err().contains("link"));
    }

    #[test]
    fn check_finds_a_changed_file_a_missing_file_and_a_file_with_no_row() {
        let site = new_site();
        cut(
            &site,
            &candidate(&[("a.html", "one\n"), ("b.html", "two\n")]),
            &SIGN,
        )
        .unwrap();
        std::fs::write(site.join("releases/r1/a.html"), "edited\n").unwrap();
        std::fs::remove_file(site.join("releases/r1/b.html")).unwrap();
        std::fs::write(site.join("releases/r1/extra.html"), "x").unwrap();
        std::fs::write(site.join("releases/r1/.hid"), "x").unwrap();
        std::fs::write(site.join("releases/stray.txt"), "x").unwrap();
        let rep = check(&site).unwrap();
        assert_eq!(rep.changed, ["r1/a.html"]);
        assert_eq!(rep.missing, ["r1/b.html"]);
        assert_eq!(
            rep.not_version,
            ["releases/stray.txt", "r1/.hid", "r1/extra.html"]
        );
        assert_eq!(rep.manifest_bad, ["r1"]);
        assert!(!rep.is_clean());
    }

    #[test]
    fn check_finds_an_edited_index_row_and_an_edited_manifest() {
        let site = new_site();
        cut(&site, &candidate(&[("a.html", "one\n")]), &SIGN).unwrap();
        let idx = index_text(&site).replace(&sha256_hex(b"one\n"), &sha256_hex(b"other"));
        std::fs::write(site.join(INDEX), idx).unwrap();
        assert_eq!(check(&site).unwrap().changed, ["r1/a.html"]);
        let site2 = new_site();
        cut(&site2, &candidate(&[("a.html", "one\n")]), &SIGN).unwrap();
        std::fs::write(site2.join("releases/r1").join(MANIFEST), "").unwrap();
        assert_eq!(check(&site2).unwrap().manifest_bad, ["r1"]);
    }

    #[test]
    fn current_writes_a_one_line_file_and_keeps_the_history_in_new_rows() {
        let site = new_site();
        cut(&site, &candidate(&[("a.html", "1\n")]), &SIGN).unwrap();
        cut(&site, &candidate(&[("a.html", "2\n")]), &SIGN).unwrap();
        let s = set_current(&site, "r1", &SWITCH).unwrap();
        assert_eq!(
            s,
            Switched {
                release: "r1".into(),
                previous: None
            }
        );
        assert_eq!(std::fs::read_to_string(site.join(CURRENT)).unwrap(), "r1\n");
        let before = index_text(&site);
        let s = set_current(&site, "r2", &SWITCH).unwrap();
        assert_eq!(s.previous.as_deref(), Some("r1"));
        assert_eq!(std::fs::read_to_string(site.join(CURRENT)).unwrap(), "r2\n");
        let now = index_text(&site);
        assert!(now.starts_with(&before));
        let tail: Vec<&str> = now[before.len()..].lines().collect();
        assert_eq!(tail.len(), 2);
        assert!(tail[0].starts_with("4,r1,superseded,,,,superseded,"));
        assert!(tail[1].starts_with("5,r2,current,,,,current,"));
        let rep = check(&site).unwrap();
        assert!(rep.is_clean() && rep.current.as_deref() == Some("r2"));
        assert!(set_current(&site, "r2", &SWITCH)
            .unwrap_err()
            .contains("already current"));
    }

    #[test]
    fn current_refuses_a_missing_release_a_bad_name_bad_signs_and_a_changed_release() {
        let site = new_site();
        cut(&site, &candidate(&[("a.html", "1\n")]), &SIGN).unwrap();
        let before = index_text(&site);
        assert!(set_current(&site, "r9", &SWITCH)
            .unwrap_err()
            .contains("does not exist"));
        assert!(set_current(&site, "r01", &SWITCH).is_err());
        assert!(set_current(&site, "../r1", &SWITCH).is_err());
        let bad = Sign {
            decision: "zz",
            ..SWITCH
        };
        assert!(set_current(&site, "r1", &bad).is_err());
        let bad = Sign {
            initials: "x",
            ..SWITCH
        };
        assert!(set_current(&site, "r1", &bad).is_err());
        std::fs::write(site.join("releases/r1/a.html"), "edited\n").unwrap();
        assert!(set_current(&site, "r1", &SWITCH)
            .unwrap_err()
            .contains("1 changed"));
        std::fs::write(site.join("releases/r1/a.html"), "1\n").unwrap();
        std::fs::write(site.join("releases/r1/extra"), "x").unwrap();
        assert!(set_current(&site, "r1", &SWITCH)
            .unwrap_err()
            .contains("not a version"));
        assert!(!site.join(CURRENT).exists());
        assert_eq!(index_text(&site), before);
    }

    #[test]
    fn check_finds_a_current_that_disagrees_with_the_index_or_names_nothing() {
        let site = new_site();
        cut(&site, &candidate(&[("a.html", "1\n")]), &SIGN).unwrap();
        set_current(&site, "r1", &SWITCH).unwrap();
        std::fs::write(site.join(CURRENT), "r7\n").unwrap();
        assert_eq!(check(&site).unwrap().other.len(), 2);
        std::fs::write(site.join(CURRENT), "r1\nr2\n").unwrap();
        assert_eq!(check(&site).unwrap().other.len(), 1);
        std::fs::remove_file(site.join(CURRENT)).unwrap();
        assert_eq!(check(&site).unwrap().other.len(), 1);
    }

    #[test]
    fn check_writes_nothing() {
        let site = new_site();
        cut(&site, &candidate(&[("a.html", "1\n")]), &SIGN).unwrap();
        let snap = |p: &Path| {
            let mut v = Vec::new();
            let mut w = (Vec::new(), Vec::new());
            walk(p, "", 0, &mut w).unwrap();
            for n in w.0 {
                v.push((n.clone(), std::fs::read(p.join(&n)).unwrap()));
            }
            v
        };
        let before = snap(&site);
        check(&site).unwrap();
        assert_eq!(snap(&site), before);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_or_index_that_cannot_be_written_leaves_nothing_half_written() {
        use std::os::unix::fs::PermissionsExt;
        let mode =
            |p: &Path, m| std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
        let site = new_site();
        let c = candidate(&[("a.html", "1\n"), ("sub/b.css", "2\n")]);
        let before = index_text(&site);
        mode(&site.join(INDEX), 0o444);
        assert!(cut(&site, &c, &SIGN).is_err());
        assert!(!site.join("releases").exists());
        mode(&site.join(INDEX), 0o644);
        std::fs::create_dir(site.join("releases")).unwrap();
        mode(&site.join("releases"), 0o555);
        assert!(cut(&site, &c, &SIGN).is_err());
        mode(&site.join("releases"), 0o755);
        assert_eq!(std::fs::read_dir(site.join("releases")).unwrap().count(), 0);
        assert_eq!(index_text(&site), before);
        assert_eq!(cut(&site, &c, &SIGN).unwrap().release, "r1");
        mode(&site.join(INDEX), 0o444);
        let before = index_text(&site);
        assert!(set_current(&site, "r1", &SWITCH).is_err());
        assert!(!site.join(CURRENT).exists());
        mode(&site.join(INDEX), 0o644);
        assert_eq!(index_text(&site), before);
        mode(&site, 0o555);
        let r = set_current(&site, "r1", &SWITCH);
        mode(&site, 0o755);
        assert!(r.is_err());
        assert_eq!(index_text(&site), before);
        assert!(!site.join(CURRENT).exists());
    }

    #[test]
    fn mdl_is_never_a_persons_initials_but_is_a_preparer() {
        assert!(!is_initials("MDL"));
        assert!(is_prepared_by("MDL") && is_prepared_by("AB") && is_prepared_by("ABC"));
        assert!(!is_prepared_by("mdl") && !is_prepared_by("") && !is_prepared_by("A"));
        let site = new_site();
        let good = candidate(&[("a.html", "x\n")]);
        let as_person = Sign {
            initials: "MDL",
            ..SIGN
        };
        assert!(cut(&site, &good, &as_person)
            .unwrap_err()
            .contains("reserved"));
        assert!(!site.join("releases").exists());
    }

    #[test]
    fn a_cut_names_who_prepared_it_and_a_switch_names_nobody() {
        let site = new_site();
        let none = Sign {
            prepared_by: "",
            ..SIGN
        };
        assert!(cut(&site, &candidate(&[("a.html", "x\n")]), &none)
            .unwrap_err()
            .contains("prepared-by"));
        let by_person = Sign {
            prepared_by: "CD",
            ..SIGN
        };
        cut(&site, &candidate(&[("a.html", "x\n")]), &by_person).unwrap();
        cut(&site, &candidate(&[("a.html", "y\n")]), &SIGN).unwrap();
        set_current(&site, "r1", &SWITCH).unwrap();
        let text = index_text(&site);
        let rows: Vec<Vec<&str>> = text
            .lines()
            .skip(1)
            .map(|l| l.split(',').collect())
            .collect();
        assert!(rows.iter().all(|r| r.len() == 11));
        assert_eq!(rows[0][10], "CD");
        assert_eq!(rows[1][10], "MDL");
        assert_eq!(rows[2][10], "");
        assert!(set_current(&site, "r2", &SIGN)
            .unwrap_err()
            .contains("no --prepared-by"));
        assert!(check(&site).unwrap().is_clean());
    }

    #[test]
    fn an_index_of_the_old_ten_column_format_is_refused_and_check_wants_the_format_line() {
        let site = new_site();
        std::fs::write(
            site.join(INDEX),
            "row_id,version,kind,name,sha256,size,status,decision_ref,initials,date\n",
        )
        .unwrap();
        assert!(check(&site).is_err());
        let site = new_site();
        let lock = std::fs::read_to_string(site.join(LOCK)).unwrap();
        std::fs::write(site.join(LOCK), lock.replace("index_format: 2\n", "")).unwrap();
        let rep = check(&site).unwrap();
        assert!(!rep.is_clean() && rep.other.iter().any(|o| o.contains("index_format")));
    }

    #[test]
    fn the_checks_on_text_are_exact() {
        assert!(
            is_initials("AB")
                && is_initials("ABC")
                && !is_initials("A")
                && !is_initials("ABCD")
                && !is_initials("Ab")
        );
        assert_eq!(canonical_release("r12"), Some(12));
        assert_eq!(canonical_release("r012"), None);
        assert_eq!(canonical_release("r"), None);
    }
}
