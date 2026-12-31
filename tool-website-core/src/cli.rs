// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! Command line: `pin`, `pins`, `diff`. Writes only inside the folder `pin` is given.

use crate::capture::{capture_scoped, probe, Scope, DEADLINE};
use crate::diff::diff;
use crate::pack::{embedded_sealed, from_dir_sealed, Pack, Seal};
use crate::pin::pin;
use crate::pins::report;
use crate::prov::SiteSeal;
use crate::release::record;
use crate::render::render;
use crate::site::{self, InitArgs, Sign};
use crate::tokens::check_excluding;
use std::fmt::Write as _;
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "usage: tool-website-core <pin|pins|diff|capture|probe|render|release|site|tokens> [options]
  pin  --into DIR [--pack wiki | --from PACKDIR]  copy a pack into a site's folder and write PROVENANCE (with the pack's sha256); a file the site has edited is reported and never overwritten
  pins DIR [DIR...] [--pack wiki | --from PACKDIR] [--names]  which sites are behind the core's release and how many files are forked, and how many notes have a sha256 that is verified, wrong, absent or not checkable; counts only unless --names; exit 1 if any site is not current
  diff DIR DIR  compare two folders byte for byte; exit 1 if they differ
  capture URL --name NAME --into DIR [--loopback]  keep one page of a running site as a fixture (http only; this machine or its private network only, or loopback only with --loopback; never overwrites)
  probe URL [URL...] [--loopback]  one GET each, nothing kept and no redirect followed: print status, content type and Location, tab-separated, for any status; http only; this machine or its private network only, or loopback only with --loopback; exit 1 if any address gave no reply
  render --fixtures DIR --shell DIR --out DIR  put the site's pinned shell on the captured pages and write a new numbered folder OUT/rN to open in a browser; an old run is never touched
  release --base PACKDIR (--pack wiki | --from PACKDIR) --registers DIR --decision HEX --date YYYY-MM-DD  record the step from the earlier release to this one: one change row for each file added, replaced or deleted (changes.csv) and one version row (releases.csv); refuses a release that skips, forks or is already recorded
  site init --site DIR --pack NAME --release rN [--pack-sha256 HEX] [--token-release rN] [--tenant NAME] --date YYYY-MM-DD  start a site folder: site.lock and an empty index.csv (layout version 1, ruled)
  site cut --site DIR --from DIR --decision HEX --initials XX --prepared-by MDL|XX --date YYYY-MM-DD  copy a candidate into the next releases/rN/ with a MANIFEST and one index.csv row per file
  site current --site DIR --release rN --decision HEX --initials XX --date YYYY-MM-DD  write the one-line current file; history stays in new index.csv rows
  site check --site DIR [--names]  read only: every release file has a row and a matching SHA-256; exit 1 on any failure
  tokens check --css DIR [--tokens FILE] [--exclude FILE]... [--names]  read every .css file under DIR and count the colours and lengths written out where a token (a custom property in FILE, default DIR/tokens.css) already defines the value, and the var(--x) with no definition; counts only unless --names; each --exclude names one .css file under DIR (path as the findings print it) not to read, and a name that matches no file is an error; exit 1 if any literal equals a token or any var() is broken
  --pack NAME uses a built-in pack (wiki); --from PACKDIR uses a folder with a RELEASE file (to iterate without a rebuild)";

#[derive(Default)]
struct Args {
    cmd: String,
    rest: Vec<String>,
    into: Option<String>,
    pack: Option<String>,
    from: Option<String>,
    names: bool,
    name: Option<String>,
    fixtures: Option<String>,
    shell: Option<String>,
    out: Option<String>,
    base: Option<String>,
    registers: Option<String>,
    decision: Option<String>,
    date: Option<String>,
    css: Option<String>,
    tokens: Option<String>,
    exclude: Vec<String>,
    loopback: bool,
    site: Option<String>,
    initials: Option<String>,
    prepared_by: Option<String>,
    release: Option<String>,
    tenant: Option<String>,
    token_release: Option<String>,
    pack_sha256: Option<String>,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut a = Args::default();
    let mut it = args.iter();
    while let Some(x) = it.next() {
        let mut value = |flag: &str| it.next().cloned().ok_or(format!("{flag} needs a value"));
        match x.as_str() {
            "--names" => a.names = true,
            "--into" => a.into = Some(value("--into")?),
            "--pack" => a.pack = Some(value("--pack")?),
            "--from" => a.from = Some(value("--from")?),
            "--name" => a.name = Some(value("--name")?),
            "--fixtures" => a.fixtures = Some(value("--fixtures")?),
            "--shell" => a.shell = Some(value("--shell")?),
            "--out" => a.out = Some(value("--out")?),
            "--base" => a.base = Some(value("--base")?),
            "--registers" => a.registers = Some(value("--registers")?),
            "--decision" => a.decision = Some(value("--decision")?),
            "--date" => a.date = Some(value("--date")?),
            "--css" => a.css = Some(value("--css")?),
            "--tokens" => a.tokens = Some(value("--tokens")?),
            "--exclude" => a.exclude.push(value("--exclude")?),
            "--loopback" => a.loopback = true,
            "--site" => a.site = Some(value("--site")?),
            "--initials" => a.initials = Some(value("--initials")?),
            "--prepared-by" => a.prepared_by = Some(value("--prepared-by")?),
            "--release" => a.release = Some(value("--release")?),
            "--tenant" => a.tenant = Some(value("--tenant")?),
            "--token-release" => a.token_release = Some(value("--token-release")?),
            "--pack-sha256" => a.pack_sha256 = Some(value("--pack-sha256")?),
            s if s.starts_with("--") => return Err(format!("unknown flag {s}")),
            s if a.cmd.is_empty() => a.cmd = s.to_string(),
            s => a.rest.push(s.to_string()),
        }
    }
    Ok(a)
}

fn pack_sealed(a: &Args) -> Result<(Pack, Seal), String> {
    match (&a.from, &a.pack) {
        (Some(_), Some(_)) => Err("give --pack or --from, not both".into()),
        (Some(dir), None) => from_dir_sealed(Path::new(dir)),
        (None, name) => embedded_sealed(name.as_deref().unwrap_or("wiki")),
    }
}

fn pack_of(a: &Args) -> Result<Pack, String> {
    pack_sealed(a).map(|(p, _)| p)
}

fn seal_words(s: Seal) -> &'static str {
    match s {
        Seal::Verified => "sha256 verified",
        Seal::Absent => "no sha256 (FNV hashes only)",
    }
}

fn site_seal_words(s: Option<SiteSeal>) -> &'static str {
    match s {
        None => "no earlier note",
        Some(SiteSeal::Verified) => "sha256 verified",
        Some(SiteSeal::Absent) => "no sha256 (older note)",
        Some(SiteSeal::NotChecked) => {
            "sha256 not checked (a file is edited, missing or from an earlier release)"
        }
        Some(SiteSeal::Mismatch) => "sha256 mismatch",
    }
}

fn do_pin(a: &Args) -> Result<String, String> {
    let into = a.into.as_deref().ok_or("pin needs --into DIR")?;
    let (pack, seal) = pack_sealed(a)?;
    let r = pin(&pack, Path::new(into))?;
    let mut out = format!(
        "pinned {} {} into {into}: {} written, {} unchanged, {} forked (kept, not overwritten)\n",
        pack.name,
        pack.release,
        r.written.len(),
        r.unchanged.len(),
        r.forked.len()
    );
    let _ = writeln!(
        out,
        "  pack RELEASE: {}; earlier PROVENANCE: {}; the new PROVENANCE records the pack's sha256",
        seal_words(seal),
        site_seal_words(r.earlier)
    );
    for f in &r.forked {
        let _ = writeln!(out, "  forked: {f}");
    }
    Ok(out)
}

fn do_pins(a: &Args) -> Result<String, String> {
    if a.rest.is_empty() {
        return Err("pins needs one or more site folders".into());
    }
    let pack = pack_of(a)?;
    let dirs: Vec<&Path> = a.rest.iter().map(Path::new).collect();
    let (text, all_current) = report(&pack, &dirs, a.names);
    if all_current {
        Ok(text)
    } else {
        Err(format!("not every site is current\n{text}"))
    }
}

fn do_diff(a: &Args) -> Result<String, String> {
    let [x, y] = a.rest.as_slice() else {
        return Err("diff needs two folders".into());
    };
    let d = diff(Path::new(x), Path::new(y))?;
    let mut out = format!(
        "{} same, {} differ, {} only in the first, {} only in the second\n",
        d.same,
        d.differ.len(),
        d.only_a.len(),
        d.only_b.len()
    );
    if d.skipped_a + d.skipped_b > 0 {
        let _ = writeln!(
            out,
            "not compared: {} skipped by rule in the first folder, {} in the second (hidden folders, links, target, node_modules, vendor-*)",
            d.skipped_a, d.skipped_b
        );
    }
    for (label, list) in [
        ("differ", &d.differ),
        ("only first", &d.only_a),
        ("only second", &d.only_b),
    ] {
        for f in list {
            let _ = writeln!(out, "  {label}: {f}");
        }
    }
    if d.is_empty() {
        Ok(out)
    } else {
        Err(format!("the folders differ\n{out}"))
    }
}

fn scope_of(a: &Args) -> Scope {
    if a.loopback {
        Scope::Loopback
    } else {
        Scope::Private
    }
}

/// One tab-separated line for each address: status, content type, `Location`, address. A field
/// with nothing in it is `-`; a control character in a header value is shown as `?`. An address
/// that gives no reply is `-`, `-`, `-`, the address and the reason, and the exit code is 1.
fn do_probe(a: &Args) -> Result<String, String> {
    if a.rest.is_empty() {
        return Err("probe needs at least one address".into());
    }
    let show = |t: &str| {
        let t: String = t
            .chars()
            .map(|c| if c.is_control() { '?' } else { c })
            .take(1024)
            .collect();
        if t.is_empty() {
            "-".to_string()
        } else {
            t
        }
    };
    let mut failed = 0usize;
    for url in &a.rest {
        match probe(url, scope_of(a)) {
            Ok(p) => println!(
                "{}\t{}\t{}\t{url}",
                p.status,
                show(&p.content_type),
                show(p.location.as_deref().unwrap_or(""))
            ),
            Err(e) => {
                failed += 1;
                println!("-\t-\t-\t{url}\t{}", show(&e));
            }
        }
    }
    if failed > 0 {
        return Err(format!(
            "{failed} of {} addresses gave no reply",
            a.rest.len()
        ));
    }
    Ok(String::new())
}

fn do_capture(a: &Args) -> Result<String, String> {
    let [url] = a.rest.as_slice() else {
        return Err("capture needs one address".into());
    };
    let name = a.name.as_deref().ok_or("capture needs --name NAME")?;
    let into = a.into.as_deref().ok_or("capture needs --into DIR")?;
    let c = capture_scoped(url, name, Path::new(into), DEADLINE, scope_of(a))?;
    Ok(format!(
        "captured {into}/{}: {} bytes, hash {}\n",
        c.file, c.bytes, c.hash
    ))
}

fn do_render(a: &Args) -> Result<String, String> {
    let fixtures = a.fixtures.as_deref().ok_or("render needs --fixtures DIR")?;
    let shell = a.shell.as_deref().ok_or("render needs --shell DIR")?;
    let out = a.out.as_deref().ok_or("render needs --out DIR")?;
    let r = render(Path::new(fixtures), Path::new(shell), Path::new(out))?;
    let mut text = format!(
        "rendered {} page(s) into {out}/{}: {} stylesheet link(s) pointed at the shell, {} other stylesheet link(s) left as they were\n",
        r.pages, r.run, r.links.rewritten, r.links.kept
    );
    for p in &r.untouched {
        let _ = writeln!(text, "  no stylesheet link used the shell: {p}");
    }
    Ok(text)
}

fn do_release(a: &Args) -> Result<String, String> {
    let (base, base_seal) = from_dir_sealed(Path::new(
        a.base.as_deref().ok_or("release needs --base PACKDIR")?,
    ))?;
    let (new, new_seal) = pack_sealed(a)?;
    let dir = a
        .registers
        .as_deref()
        .ok_or("release needs --registers DIR")?;
    let decision = a
        .decision
        .as_deref()
        .ok_or("release needs --decision HEX")?;
    let date = a.date.as_deref().ok_or("release needs --date YYYY-MM-DD")?;
    let r = record(&base, &new, Path::new(dir), decision, date)?;
    let mut out = format!(
        "recorded {} {} (from {}) in {dir}: {} change row(s), 1 version row\n",
        r.pack,
        r.release,
        r.parent,
        r.changes.len()
    );
    let _ = writeln!(
        out,
        "  base RELEASE: {}; new RELEASE: {}; the registers' tree hashes are FNV",
        seal_words(base_seal),
        seal_words(new_seal)
    );
    for c in &r.changes {
        let _ = writeln!(out, "  {}: {}", c.tag, c.section);
    }
    Ok(out)
}

fn do_tokens(a: &Args) -> Result<String, String> {
    let css = a.css.as_deref().ok_or("tokens check needs --css DIR")?;
    let r = check_excluding(
        Path::new(css),
        a.tokens.as_deref().map(Path::new),
        a.names,
        &a.exclude,
    )?;
    let text = r.text(a.names);
    if r.clean() {
        Ok(text)
    } else {
        Err(format!("tokens check found problems\n{text}"))
    }
}

/// The value of a required flag of a `site` command, or the message that names it.
fn need(a: &Args, v: Option<&str>, flag: &str) -> Result<String, String> {
    v.map(str::to_string).ok_or(format!(
        "site {} needs {flag}",
        a.rest.first().map_or("", String::as_str)
    ))
}

fn do_site(a: &Args) -> Result<String, String> {
    let site = need(a, a.site.as_deref(), "--site DIR")?;
    let site = Path::new(&site);
    match a.rest.as_slice() {
        [sub] if sub == "init" => site_init(a, site),
        [sub] if sub == "check" => site_check(a, site),
        [sub] if sub == "cut" || sub == "current" => site_sign(a, site, sub == "cut"),
        _ => Err("site needs one of: init, cut, current, check".into()),
    }
}

fn site_init(a: &Args, site: &Path) -> Result<String, String> {
    site::init(
        site,
        &InitArgs {
            pack: need(a, a.pack.as_deref(), "--pack NAME")?,
            pack_release: need(a, a.release.as_deref(), "--release rN")?,
            pack_sha256: a.pack_sha256.clone(),
            token_release: a.token_release.clone(),
            tenant: a.tenant.clone(),
            date: need(a, a.date.as_deref(), "--date YYYY-MM-DD")?,
        },
    )?;
    Ok(format!(
        "started {}: {} and {} written, no release yet\n",
        site.display(),
        site::LOCK,
        site::INDEX
    ))
}

fn site_check(a: &Args, site: &Path) -> Result<String, String> {
    let r = site::check(site)?;
    let mut out = format!(
        "{} release(s), {} file(s): {} match their rows, {} changed, {} missing, {} not a version, {} manifest(s) wrong, {} other problem(s); current: {}\n",
        r.releases, r.files, r.ok, r.changed.len(), r.missing.len(), r.not_version.len(),
        r.manifest_bad.len(), r.other.len(), r.current.as_deref().unwrap_or("none")
    );
    if a.names {
        for (label, list) in [
            ("changed", &r.changed),
            ("missing", &r.missing),
            ("not a version", &r.not_version),
            ("manifest wrong", &r.manifest_bad),
            ("other", &r.other),
        ] {
            for n in list {
                let _ = writeln!(out, "  {label}: {n}");
            }
        }
    }
    if r.is_clean() {
        Ok(out)
    } else {
        Err(format!("the site does not check out\n{out}"))
    }
}

/// `site cut` (when `is_cut`) or `site current`: both carry a decision, initials and a date.
fn site_sign(a: &Args, site: &Path, is_cut: bool) -> Result<String, String> {
    let decision = need(a, a.decision.as_deref(), "--decision HEX")?;
    let initials = need(a, a.initials.as_deref(), "--initials XX")?;
    let date = need(a, a.date.as_deref(), "--date YYYY-MM-DD")?;
    let prepared_by = if is_cut {
        need(a, a.prepared_by.as_deref(), "--prepared-by MDL|XX")?
    } else {
        a.prepared_by.clone().unwrap_or_default()
    };
    let sign = Sign {
        decision: &decision,
        initials: &initials,
        date: &date,
        prepared_by: &prepared_by,
    };
    if is_cut {
        let from = need(a, a.from.as_deref(), "--from DIR")?;
        let c = site::cut(site, Path::new(&from), &sign)?;
        Ok(format!(
            "cut {}: {} file(s), {} bytes, {} row(s) added to {}\n",
            c.release,
            c.files,
            c.bytes,
            c.files,
            site::INDEX
        ))
    } else {
        let s = site::set_current(site, &need(a, a.release.as_deref(), "--release rN")?, &sign)?;
        Ok(format!(
            "current is now {} (was {}); {} row(s) added to {}\n",
            s.release,
            s.previous.as_deref().unwrap_or("none"),
            if s.previous.is_some() { 2 } else { 1 },
            site::INDEX
        ))
    }
}

/// Run one command; returns the process exit code (0 ok, 1 failed, 2 usage).
#[must_use]
pub fn run(args: &[String]) -> ExitCode {
    let a = match parse(args) {
        Ok(a)
            if [
                "pin", "pins", "diff", "capture", "probe", "render", "release", "site", "tokens",
            ]
            .contains(&a.cmd.as_str()) =>
        {
            a
        }
        Ok(_) => return usage("a command is required"),
        Err(e) => return usage(&e),
    };
    if a.cmd == "tokens" && !(a.rest == ["check"] && a.css.is_some()) {
        return usage(
            "tokens needs: check --css DIR [--tokens FILE] [--exclude FILE]... [--names]",
        );
    }
    let res = match a.cmd.as_str() {
        "pin" => do_pin(&a),
        "pins" => do_pins(&a),
        "capture" => do_capture(&a),
        "probe" => do_probe(&a),
        "render" => do_render(&a),
        "release" => do_release(&a),
        "site" => do_site(&a),
        "tokens" => do_tokens(&a),
        _ => do_diff(&a),
    };
    match res {
        Ok(t) => {
            print!("{t}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

/// The name of the program that is running (a site tool calls this code too), so the usage line names it.
fn program() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().and_then(|n| n.to_str().map(str::to_string)))
        .filter(|n| n.starts_with("tool-"))
        .unwrap_or_else(|| "tool-website-core".to_string())
}

fn usage_text(program: &str) -> String {
    USAGE.replacen("usage: tool-website-core", &format!("usage: {program}"), 1)
}

fn usage(why: &str) -> ExitCode {
    eprintln!("error: {why}\n{}", usage_text(&program()));
    ExitCode::from(2)
}

#[cfg(test)]
mod usage_tests {
    use super::usage_text;

    #[test]
    fn the_usage_line_names_the_program_that_is_running() {
        let u = usage_text("tool-website-wiki-documentation");
        assert!(u.starts_with("usage: tool-website-wiki-documentation <pin|"));
        assert!(!u.contains("usage: tool-website-core"));
        assert!(usage_text("tool-website-core").starts_with("usage: tool-website-core <pin|"));
        assert_eq!(usage_text("x").matches("usage: ").count(), 1);
    }
}
