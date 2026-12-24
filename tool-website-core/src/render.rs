// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! `render`: put a site's pinned shell on its captured pages and write a numbered folder you can
//! open in a browser.
//!
//! Each captured page keeps its own markup. Its stylesheet links that name a file of the pinned
//! shell are pointed at a copy of that file in the output folder (`shell/<name>`); every other
//! link is left as it was. Output goes to `<out>/rN/`, a new number each time, and an existing
//! run is never touched, so two runs can be compared with `diff`.

use crate::prov;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use tool_precedent_core::fence::hash;
use tool_precedent_core::tree::Root;
use tool_precedent_core::walk::{walk, Opts};

/// The folder inside a run that holds the shell files.
pub const SHELL_DIR: &str = "shell";
/// The note at the top of a run.
pub const NOTE: &str = "RENDER";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Links {
    pub rewritten: usize,
    pub kept: usize,
}

/// The value of `href` in one tag, with its byte range in the tag.
fn href_value(tag: &str) -> Option<(usize, usize)> {
    let lower = tag.to_ascii_lowercase();
    let at = lower.find("href=")? + 5;
    let quote = *tag.as_bytes().get(at)?;
    if quote != b'"' && quote != b'\'' {
        return None;
    }
    let len = tag.get(at + 1..)?.find(char::from(quote))?;
    Some((at + 1, at + 1 + len))
}

/// Point stylesheet links that name one of `shell_names` at `shell/<name>`.
#[must_use]
pub fn rewrite_links(html: &str, shell_names: &[String]) -> (String, Links) {
    let lower = html.to_ascii_lowercase();
    let (mut out, mut links, mut pos) = (String::new(), Links::default(), 0);
    while let Some(rel) = lower.get(pos..).and_then(|s| s.find("<link")) {
        let start = pos + rel;
        let Some(end_rel) = html.get(start..).and_then(|s| s.find('>')) else {
            break;
        };
        let end = start + end_rel + 1;
        let tag = html.get(start..end).unwrap_or_default();
        out.push_str(html.get(pos..start).unwrap_or_default());
        let stylesheet = tag.to_ascii_lowercase().contains("stylesheet");
        let target = href_value(tag).and_then(|(a, b)| {
            let value = tag.get(a..b)?;
            let file = value.split(['?', '#']).next()?.rsplit('/').next()?;
            shell_names
                .iter()
                .any(|n| n == file)
                .then(|| (a, b, file.to_string()))
        });
        match (stylesheet, target) {
            (true, Some((a, b, file))) => {
                let _ = write!(
                    out,
                    "{}{SHELL_DIR}/{file}{}",
                    tag.get(..a).unwrap_or_default(),
                    tag.get(b..).unwrap_or_default()
                );
                links.rewritten += 1;
            }
            (true, None) => {
                out.push_str(tag);
                links.kept += 1;
            }
            _ => out.push_str(tag),
        }
        pos = end;
    }
    out.push_str(html.get(pos..).unwrap_or_default());
    (out, links)
}

#[derive(Debug, PartialEq, Eq)]
pub struct Rendered {
    pub run: String,
    pub pages: usize,
    pub links: Links,
    /// Pages in which no stylesheet link was pointed at the shell.
    pub untouched: Vec<String>,
}

/// The next free run label under `out`.
fn next_run(out: &Path) -> String {
    let mut max = 0u32;
    if let Ok(rd) = fs::read_dir(out) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if let Some(num) = crate::pack::release_number(&n) {
                max = max.max(num);
            }
        }
    }
    format!("r{}", max + 1)
}

/// The captured pages in `fixtures`, flat file names only.
fn list_pages(fixtures: &Path) -> Result<Vec<String>, String> {
    let root = Root::new(fixtures).map_err(|e| format!("{}: {e}", fixtures.display()))?;
    let opts = Opts {
        exts: &["html"],
        keep: &[],
    };
    let pages: Vec<String> = walk(&root, "", &opts)
        .map_err(|e| e.to_string())?
        .files
        .into_iter()
        .filter(|f| !f.contains('/'))
        .collect();
    if pages.is_empty() {
        return Err(format!("no .html fixtures in {}", fixtures.display()));
    }
    Ok(pages)
}

/// Copy the pinned shell files into the run; returns a hash of what was copied and how many are
/// forked.
fn copy_shell(root: &Root, shell: &Path, note: &prov::Prov) -> Result<(String, usize), String> {
    let (mut lines, mut forked) = (String::new(), 0);
    for e in &note.entries {
        let text =
            fs::read_to_string(shell.join(&e.name)).map_err(|x| format!("{}: {x}", e.name))?;
        let _ = writeln!(lines, "{}  {}", hash(&text), e.name);
        if note.is_forked(&e.name, &text) {
            forked += 1;
        }
        root.write_atomic(&format!("{SHELL_DIR}/{}", e.name), &text, None)
            .map_err(|x| x.to_string())?;
    }
    Ok((hash(&lines), forked))
}

/// Rewrite and write every page; returns the note lines and the totals.
fn write_pages(
    root: &Root,
    fixtures: &Path,
    pages: &[String],
    names: &[String],
) -> Result<(String, Links, Vec<String>), String> {
    let (mut lines, mut total, mut untouched) = (String::new(), Links::default(), vec![]);
    for page in pages {
        let html = fs::read_to_string(fixtures.join(page)).map_err(|e| format!("{page}: {e}"))?;
        let (new, l) = rewrite_links(&html, names);
        root.write_atomic(page, &new, None)
            .map_err(|e| e.to_string())?;
        let _ = writeln!(
            lines,
            "{}  {}  {page}  {}",
            hash(&html),
            hash(&new),
            l.rewritten
        );
        if l.rewritten == 0 {
            untouched.push(page.clone());
        }
        total.rewritten += l.rewritten;
        total.kept += l.kept;
    }
    Ok((lines, total, untouched))
}

/// Render every captured page in `fixtures` with the shell pinned in `shell`.
///
/// # Errors
/// No pages, no usable `PROVENANCE`, or a write failure.
pub fn render(fixtures: &Path, shell: &Path, out: &Path) -> Result<Rendered, String> {
    let note = fs::read_to_string(shell.join(prov::FILE))
        .map_err(|_| {
            format!(
                "{} has no PROVENANCE: pin a pack there first",
                shell.display()
            )
        })
        .and_then(|t| prov::parse(&t))?;
    let pages = list_pages(fixtures)?;
    fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let run = next_run(out);
    let run_dir = out.join(&run);
    fs::create_dir(&run_dir).map_err(|e| format!("{}: {e}", run_dir.display()))?;
    // The run folder is new (`create_dir` refused an existing one), so a run that fails part-way
    // takes back only what it made; an earlier run is never touched.
    match render_into(&run_dir, fixtures, shell, &note, &pages) {
        Ok((links, untouched)) => Ok(Rendered {
            run,
            pages: pages.len(),
            links,
            untouched,
        }),
        Err(e) => {
            let _ = fs::remove_dir_all(&run_dir);
            Err(e)
        }
    }
}

/// Write the shell copy, the pages and the note into the new run folder.
fn render_into(
    run_dir: &Path,
    fixtures: &Path,
    shell: &Path,
    note: &prov::Prov,
    pages: &[String],
) -> Result<(Links, Vec<String>), String> {
    let root = Root::new(run_dir).map_err(|e| e.to_string())?;
    let (tree, forked) = copy_shell(&root, shell, note)?;
    let names: Vec<String> = note.entries.iter().map(|e| e.name.clone()).collect();
    let (page_lines, links, untouched) = write_pages(&root, fixtures, pages, &names)?;
    let head = format!(
        "pack: {}\npack_release: {}\nshell_tree: {tree}\nforked_files: {forked}\npages: {}\n",
        note.pack,
        note.release,
        pages.len()
    );
    root.write_atomic(NOTE, &format!("{head}{page_lines}"), None)
        .map_err(|e| e.to_string())?;
    Ok((links, untouched))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::Pack;
    use crate::pin::pin;
    use crate::testutil::{put, scratch};

    fn names() -> Vec<String> {
        vec!["app.css".into(), "tokens.css".into()]
    }

    #[test]
    fn only_stylesheet_links_naming_a_shell_file_are_pointed_at_the_shell() {
        let html = concat!(
            "<head><link rel=\"stylesheet\" href=\"/static/app.css?v=3\">",
            "<link rel='stylesheet' href='https://x.example/tokens.css'>",
            "<LINK REL=\"STYLESHEET\" HREF=\"/other.css\">",
            "<link rel=\"icon\" href=\"/app.css\"></head><body>app.css</body>"
        );
        let (out, l) = rewrite_links(html, &names());
        assert_eq!(
            l,
            Links {
                rewritten: 2,
                kept: 1
            }
        );
        assert!(
            out.contains("href=\"shell/app.css?v=3\"") || out.contains("href=\"shell/app.css\"")
        );
        assert!(out.contains("href='shell/tokens.css'"));
        assert!(
            out.contains("HREF=\"/other.css\"")
                && out.contains("<link rel=\"icon\" href=\"/app.css\">")
        );
        assert!(out.ends_with("<body>app.css</body>"));
        assert_eq!(
            rewrite_links("no links <link", &names()).1,
            Links::default()
        );
    }

    #[test]
    fn a_render_writes_a_new_numbered_folder_and_never_touches_an_old_one() {
        let d = scratch();
        let pack = Pack {
            name: "wiki".into(),
            release: "r1".into(),
            source: "t".into(),
            files: vec![("app.css".into(), "a{}\n".into())],
        };
        pin(&pack, &d.join("site")).unwrap();
        put(
            &d,
            "fx/home.html",
            "<link rel=\"stylesheet\" href=\"/s/app.css\"><p>x</p>",
        );
        put(&d, "fx/bare.html", "<p>no styles</p>");
        let r = render(&d.join("fx"), &d.join("site"), &d.join("wip/doc")).unwrap();
        assert_eq!((r.run.as_str(), r.pages, r.links.rewritten), ("r1", 2, 1));
        assert_eq!(r.untouched, ["bare.html"]);
        let home = fs::read_to_string(d.join("wip/doc/r1/home.html")).unwrap();
        assert!(home.contains("href=\"shell/app.css\""));
        assert_eq!(
            fs::read_to_string(d.join("wip/doc/r1/shell/app.css")).unwrap(),
            "a{}\n"
        );
        let note = fs::read_to_string(d.join("wip/doc/r1/RENDER")).unwrap();
        assert!(note.starts_with("pack: wiki\npack_release: r1\n") && note.contains("pages: 2"));
        fs::write(d.join("wip/doc/r1/home.html"), "kept").unwrap();
        let r2 = render(&d.join("fx"), &d.join("site"), &d.join("wip/doc")).unwrap();
        assert_eq!(r2.run, "r2");
        assert_eq!(
            fs::read_to_string(d.join("wip/doc/r1/home.html")).unwrap(),
            "kept"
        );
    }

    #[test]
    fn a_site_without_a_pin_or_pages_is_refused() {
        let d = scratch();
        put(&d, "fx/a.html", "<p/>");
        assert!(render(&d.join("fx"), &d.join("none"), &d.join("o"))
            .unwrap_err()
            .contains("PROVENANCE"));
        let pack = Pack {
            name: "w".into(),
            release: "r1".into(),
            source: "t".into(),
            files: vec![("a.css".into(), "x".into())],
        };
        pin(&pack, &d.join("site")).unwrap();
        assert!(render(&d.join("empty"), &d.join("site"), &d.join("o")).is_err());
    }

    #[test]
    fn a_render_that_fails_part_way_leaves_no_run_folder_and_an_earlier_run_stays() {
        let d = scratch();
        put(&d, "fx/home.html", "<p>hi</p>");
        let pack = Pack {
            name: "w".into(),
            release: "r1".into(),
            source: "t".into(),
            files: vec![("a.css".into(), "x".into())],
        };
        pin(&pack, &d.join("site")).unwrap();
        render(&d.join("fx"), &d.join("site"), &d.join("out")).unwrap();
        // the shell loses a pinned file: the next run fails after its folder was made
        fs::remove_file(d.join("site/a.css")).unwrap();
        assert!(render(&d.join("fx"), &d.join("site"), &d.join("out")).is_err());
        let runs: Vec<String> = fs::read_dir(d.join("out"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(runs, ["r1"], "only the earlier run is there");
        assert!(d.join("out/r1/RENDER").exists());
    }
}
