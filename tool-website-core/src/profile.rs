// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! `profile`: what a thin site tool adds to this crate. A site tool is one small `main` and one data
//! file, `profile.tsv`, compiled in. The profile is tab-separated `key<TAB>value` lines (blank lines
//! and lines starting with `#` are skipped) and holds only facts about the site: its name, title,
//! brand, an optional tenant, the pack and release it pins, an optional token release, and its page kinds.
//! A site tool carries no site-specific code (operator ruling 2026-12-28).
//!
//! Three commands are the site tool's own; everything else goes straight to [`crate::cli::run`]:
//! `profile` prints the profile, `init --site DIR --date YYYY-MM-DD` starts the site folder with the
//! profile's values, and `verify --site DIR` reads `site.lock` and says whether it matches the profile.
//! `verify` writes nothing.

use crate::cli;
use crate::pack::{is_file_name, is_pack_name, is_release};
use crate::release::is_date;
use crate::site::{self, InitArgs, INDEX_FORMAT, LOCK};
use std::fmt::Write as _;
use std::path::Path;
use std::process::ExitCode;

/// What a site's profile says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub site: String,
    pub title: String,
    pub brand: String,
    /// A site may have no tenant (the design site has none); then `site.lock` has no tenant line.
    pub tenant: Option<String>,
    /// The pack and its release come together; a site that was never taken from a pack has neither.
    pub pack: Option<String>,
    pub pack_release: Option<String>,
    pub token_release: Option<String>,
    pub kinds: Vec<String>,
}

const KEYS: [&str; 8] = [
    "site",
    "title",
    "brand",
    "tenant",
    "pack",
    "pack_release",
    "token_release",
    "kinds",
];

/// Read a profile.
///
/// # Errors
/// A line has no tab, a key is unknown or repeated, a required key is missing, or a value is malformed.
pub fn parse(text: &str) -> Result<Profile, String> {
    let mut seen: Vec<(&str, &str)> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let at = |m: &str| format!("profile line {}: {m}", n.saturating_add(1));
        let (k, v) = line
            .split_once('\t')
            .ok_or_else(|| at("expected key, a tab, then the value"))?;
        if !KEYS.contains(&k) {
            return Err(at(&format!("unknown key {k:?}")));
        }
        if seen.iter().any(|(sk, _)| *sk == k) {
            return Err(at(&format!("{k} is given twice")));
        }
        seen.push((k, v));
    }
    let get = |k: &str| seen.iter().find(|(sk, _)| *sk == k).map(|(_, v)| *v);
    let need = |k: &str| get(k).ok_or_else(|| format!("profile has no {k}"));
    let p = Profile {
        site: need("site")?.to_string(),
        title: need("title")?.to_string(),
        brand: need("brand")?.to_string(),
        tenant: get("tenant").map(str::to_string),
        pack: get("pack").map(str::to_string),
        pack_release: get("pack_release").map(str::to_string),
        token_release: get("token_release").map(str::to_string),
        kinds: need("kinds")?.split(',').map(str::to_string).collect(),
    };
    check(&p)?;
    Ok(p)
}

fn check(p: &Profile) -> Result<(), String> {
    let plain = [
        ("site", Some(&p.site)),
        ("brand", Some(&p.brand)),
        ("tenant", p.tenant.as_ref()),
    ];
    for (k, v) in plain.into_iter().filter_map(|(k, v)| v.map(|v| (k, v))) {
        if !is_file_name(v) {
            return Err(format!("{k} must be a plain name (letters, digits, . _ -)"));
        }
    }
    if p.title.is_empty() || p.title.chars().count() > 80 || p.title.chars().any(char::is_control) {
        return Err("title must be 1 to 80 characters with no control character".into());
    }
    if p.pack.is_some() != p.pack_release.is_some() {
        return Err(
            "pack and pack_release come together: give both, or neither for a site with no pack"
                .into(),
        );
    }
    if p.pack.as_deref().is_some_and(|x| !is_pack_name(x)) {
        return Err("pack must be lower-case letters, digits and hyphens".into());
    }
    if p.pack_release.as_deref().is_some_and(|r| !is_release(r))
        || p.token_release.as_deref().is_some_and(|t| !is_release(t))
    {
        return Err("pack_release and token_release must be r and a number".into());
    }
    if p.kinds.is_empty() || p.kinds.iter().any(|k| !is_pack_name(k)) {
        return Err("kinds must be a comma-separated list of lower-case names".into());
    }
    let mut sorted = p.kinds.clone();
    sorted.sort();
    sorted.dedup();
    if sorted.len() != p.kinds.len() {
        return Err("kinds names one kind twice".into());
    }
    Ok(())
}

/// The profile as `key<TAB>value` lines, in a fixed order.
#[must_use]
pub fn show(p: &Profile) -> String {
    let mut out = format!("site\t{}\ntitle\t{}\nbrand\t{}\n", p.site, p.title, p.brand);
    if let Some(t) = &p.tenant {
        let _ = writeln!(out, "tenant\t{t}");
    }
    if let (Some(pack), Some(release)) = (&p.pack, &p.pack_release) {
        let _ = writeln!(out, "pack\t{pack}\npack_release\t{release}");
    }
    if let Some(t) = &p.token_release {
        let _ = writeln!(out, "token_release\t{t}");
    }
    let _ = writeln!(out, "kinds\t{}", p.kinds.join(","));
    out
}

fn option<'a>(args: &'a [String], name: &str) -> Result<&'a str, String> {
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == name {
            return it
                .next()
                .map(String::as_str)
                .ok_or_else(|| format!("{name} needs a value"));
        }
    }
    Err(format!("{name} is required"))
}

fn folder_name(dir: &Path) -> Option<&str> {
    dir.file_name().and_then(|n| n.to_str())
}

/// Start the site folder with the profile's values.
///
/// # Errors
/// The folder is not named for the site, the date is malformed, or `site init` refuses.
pub fn init(p: &Profile, dir: &Path, date: &str) -> Result<(), String> {
    if folder_name(dir) != Some(p.site.as_str()) {
        return Err(format!(
            "the site folder must be named {} (the profile's site)",
            p.site
        ));
    }
    if !is_date(date) {
        return Err("--date must be YYYY-MM-DD".into());
    }
    site::init(
        dir,
        &InitArgs {
            pack: p.pack.clone(),
            pack_release: p.pack_release.clone(),
            token_release: p.token_release.clone(),
            tenant: p.tenant.clone(),
            date: date.into(),
            ..InitArgs::default()
        },
    )
}

/// Compare `site.lock` with the profile. Reads only. Returns every difference.
///
/// # Errors
/// `site.lock` cannot be read.
pub fn verify(p: &Profile, dir: &Path) -> Result<Vec<String>, String> {
    let path = dir.join(LOCK);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let value = |k: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(k).and_then(|r| r.strip_prefix(": ")))
    };
    let index = INDEX_FORMAT.to_string();
    let want: [(&str, Option<&str>); 5] = [
        ("site", Some(&p.site)),
        ("pack", p.pack.as_deref()),
        ("pack_release", p.pack_release.as_deref()),
        ("tenant", p.tenant.as_deref()),
        ("index_format", Some(&index)),
    ];
    let mut out = Vec::new();
    for (k, w) in want {
        if value(k) != w {
            out.push(format!(
                "{k}: site.lock says {:?}, profile says {w:?}",
                value(k)
            ));
        }
    }
    if value("token_release") != p.token_release.as_deref() {
        out.push(format!(
            "token_release: site.lock says {:?}, profile says {:?}",
            value("token_release"),
            p.token_release
        ));
    }
    Ok(out)
}

/// Run a site tool: `profile_text` is the compiled-in `profile.tsv`.
#[must_use]
pub fn run(profile_text: &str, args: &[String]) -> ExitCode {
    let p = match parse(profile_text) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };
    let done = match args.first().map(String::as_str) {
        Some("profile") => {
            print!("{}", show(&p));
            return ExitCode::SUCCESS;
        }
        Some("init") => option(args, "--site").and_then(|s| {
            let d = option(args, "--date")?;
            init(&p, Path::new(s), d).map(|()| format!("started {s}\n"))
        }),
        Some("verify") => option(args, "--site").and_then(|s| {
            let diffs = verify(&p, Path::new(s))?;
            if diffs.is_empty() {
                Ok("site.lock matches the profile\n".to_string())
            } else {
                Err(format!(
                    "site.lock does not match the profile\n{}",
                    diffs.join("\n")
                ))
            }
        }),
        _ => return cli::run(args),
    };
    match done {
        Ok(m) => {
            print!("{m}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::scratch;

    const OK: &str = "# a site\nsite\tdemo\ntitle\tDemo Docs\nbrand\tpointsav\ntenant\tdemo\npack\twiki\npack_release\tr1\nkinds\tarticle,search\n";

    #[test]
    fn a_good_profile_is_read_and_shown_in_a_fixed_order() {
        let p = parse(OK).unwrap();
        assert_eq!(p.site, "demo");
        assert_eq!(p.kinds, ["article", "search"]);
        assert_eq!(p.token_release, None);
        assert!(show(&p).starts_with("site\tdemo\ntitle\tDemo Docs\n"));
        assert!(show(&p).ends_with("kinds\tarticle,search\n"));
        let t = parse(&format!("{OK}token_release\tr2\n")).unwrap();
        assert!(show(&t).contains("token_release\tr2\n"));
    }

    #[test]
    fn a_site_with_no_tenant_is_read_shown_started_and_verified() {
        let text = OK.replace("tenant\tdemo\n", "");
        let p = parse(&text).unwrap();
        assert_eq!(p.tenant, None);
        assert!(!show(&p).contains("tenant"));
        let dir = scratch().join("demo");
        init(&p, &dir, "2026-12-31").unwrap();
        assert!(!std::fs::read_to_string(dir.join(LOCK))
            .unwrap()
            .contains("tenant"));
        assert!(verify(&p, &dir).unwrap().is_empty());
        let with_tenant = parse(OK).unwrap();
        let d = verify(&with_tenant, &dir).unwrap();
        assert!(d.iter().any(|l| l.starts_with("tenant")));
        assert!(parse(&text.replace("kinds", "tenant\ta b\nkinds"))
            .unwrap_err()
            .contains("tenant must be a plain name"));
    }

    #[test]
    fn a_site_with_no_pack_is_read_shown_started_and_verified() {
        let text = OK.replace("pack\twiki\npack_release\tr1\n", "");
        let p = parse(&text).unwrap();
        assert_eq!((p.pack.as_deref(), p.pack_release.as_deref()), (None, None));
        assert!(!show(&p).contains("pack"));
        let dir = scratch().join("demo");
        init(&p, &dir, "2026-12-28").unwrap();
        assert!(!std::fs::read_to_string(dir.join(LOCK))
            .unwrap()
            .contains("pack"));
        assert!(verify(&p, &dir).unwrap().is_empty());
        let with_pack = parse(OK).unwrap();
        let d = verify(&with_pack, &dir).unwrap();
        assert!(
            d.iter().any(|l| l.starts_with("pack:"))
                && d.iter().any(|l| l.starts_with("pack_release"))
        );
        for half in [
            text.replace("kinds", "pack\twiki\nkinds"),
            text.replace("kinds", "pack_release\tr1\nkinds"),
        ] {
            assert!(parse(&half).unwrap_err().contains("come together"));
        }
    }

    #[test]
    fn a_bad_profile_is_refused_with_its_line() {
        for (text, word) in [
            ("site demo\n", "tab"),
            (&format!("{OK}colour\tred\n"), "unknown key"),
            (&format!("{OK}site\tother\n"), "twice"),
            (&OK.replace("brand\tpointsav\n", ""), "no brand"),
            (&OK.replace("r1", "1"), "r and a number"),
            (&OK.replace("wiki", "Wiki"), "pack"),
            (&OK.replace("article,search", "article,article"), "twice"),
            (&OK.replace("article,search", ""), "kinds"),
            (&OK.replace("demo\ntitle", "../x\ntitle"), "plain name"),
            (&OK.replace("Demo Docs", ""), "title"),
        ] {
            let e = parse(text).unwrap_err();
            assert!(e.contains(word), "{text:?}: {e}");
        }
    }

    #[test]
    fn init_writes_a_lock_that_verify_accepts_and_a_change_is_found() {
        let p = parse(OK).unwrap();
        let dir = scratch().join("demo");
        init(&p, &dir, "2026-12-28").unwrap();
        assert!(verify(&p, &dir).unwrap().is_empty());
        let mut other = p.clone();
        other.tenant = Some("elsewhere".into());
        other.token_release = Some("r3".into());
        let d = verify(&other, &dir).unwrap();
        assert!(d.iter().any(|l| l.starts_with("tenant")));
        assert!(d.iter().any(|l| l.starts_with("token_release")));
    }

    #[test]
    fn init_refuses_a_folder_with_another_name_a_bad_date_and_a_second_start() {
        let p = parse(OK).unwrap();
        let wrong = scratch().join("not-demo");
        assert!(init(&p, &wrong, "2026-12-28")
            .unwrap_err()
            .contains("named demo"));
        assert!(!wrong.exists());
        let dir = scratch().join("demo");
        assert!(init(&p, &dir, "28-12-2026").is_err());
        assert!(!dir.join(LOCK).exists());
        init(&p, &dir, "2026-12-28").unwrap();
        assert!(init(&p, &dir, "2026-12-28").is_err());
    }

    #[test]
    fn verify_of_a_folder_with_no_lock_is_an_error_and_writes_nothing() {
        let p = parse(OK).unwrap();
        let dir = scratch().join("demo");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(verify(&p, &dir).is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    }
}
