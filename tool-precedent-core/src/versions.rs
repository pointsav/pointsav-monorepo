// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! The version lineage (`precedent/versions.csv`): every `<base>_<INITIALS><N>.html` in a folder, any author (`JW1`, `MW2`, `AI3`).
use std::collections::BTreeMap;
use std::path::Path;

/// Scans `<root>/<dir>` for `<base>_<INITIALS><N>.html` (initials 2 to 6 capital letters) and returns
/// `(base, <INITIALS><N>, file, pdf_present)`, ordered by base, then N, then initials.
pub fn scan_versions(
    root: &Path,
    dir: &str,
) -> std::io::Result<Vec<(String, String, String, bool)>> {
    let dir = root.join(dir);
    let mut found: BTreeMap<(String, u32, String), (String, bool)> = BTreeMap::new();
    for e in std::fs::read_dir(&dir)? {
        let e = e?;
        let p = e.path();
        if p.extension().and_then(|s| s.to_str()) != Some("html") {
            continue;
        }
        let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some((base, who, n)) = split_version(stem) else {
            continue;
        };
        let pdf = dir.join(format!("{stem}.pdf")).exists();
        found.insert((base, n, who), (format!("{stem}.html"), pdf));
    }
    Ok(found
        .into_iter()
        .map(|((b, n, who), (f, p))| (b, format!("{who}{n}"), f, p))
        .collect())
}

/// `Memo_A_MW2` gives `("Memo_A", "MW", 2)`: the last `_` token is 2 to 6 capital letters then digits,
/// and something comes before it.
fn split_version(stem: &str) -> Option<(String, String, u32)> {
    let (base, last) = stem.rsplit_once('_')?;
    let at = last.find(|c: char| c.is_ascii_digit())?;
    let (who, digits) = last.split_at(at);
    if base.is_empty()
        || !(2..=6).contains(&who.len())
        || !who.bytes().all(|b| b.is_ascii_uppercase())
        || !digits.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    Some((base.to_string(), who.to_string(), digits.parse().ok()?))
}

pub fn write_versions(rows: &[(String, String, String, bool)], out: &Path) -> std::io::Result<()> {
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut s = String::from("instrument,version,file,pdf_present,captured\n");
    for (b, v, f, p) in rows {
        s.push_str(&format!(
            "{},{},{},{},\n",
            crate::csv::field(b),
            v,
            crate::csv::field(f),
            p
        ));
    }
    crate::csv::write_file_atomic(out, &s)
}

#[cfg(test)]
mod tests {
    #[test]
    fn index_carries_a_blank_captured_column() {
        let p = std::env::temp_dir().join(format!("versions-test-{}.csv", std::process::id()));
        super::write_versions(
            &[("A_B".into(), "JW1".into(), "A_B_JW1.html".into(), false)],
            &p,
        )
        .unwrap();
        let t = std::fs::read_to_string(&p).unwrap();
        assert_eq!(
            t,
            "instrument,version,file,pdf_present,captured\nA_B,JW1,A_B_JW1.html,false,\n"
        );
        let _ = std::fs::remove_file(&p);
    }
}
