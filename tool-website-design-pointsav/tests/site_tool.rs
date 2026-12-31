// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! The shipped profile is valid, and the binary does what a site tool must: show the profile, start a
//! site, verify it, and hand everything else to the core.
use std::path::PathBuf;
use std::process::{Command, Output};

fn tool(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tool-website-design-pointsav"))
        .args(args)
        .output()
        .expect("the binary runs")
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("twdp-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).expect("scratch folder");
    d
}

#[test]
fn the_shipped_profile_is_valid_and_names_the_pointsav_design_system_site() {
    let p = tool_website_core::profile::parse(include_str!("../profile.tsv")).expect("valid");
    assert_eq!(p.site, "design-pointsav");
    assert_eq!(p.tenant, None);
    assert_eq!(p.pack, None);
    assert_eq!(p.token_release, None);
    assert_eq!(
        p.kinds,
        [
            "home",
            "token-gallery",
            "adoption",
            "paper-index",
            "item",
            "bundle",
            "search"
        ]
    );
    let out = tool(&["profile"]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("site\tdesign-pointsav\n"));
}

#[test]
fn init_then_verify_passes_and_a_changed_lock_fails() {
    let site = scratch("ok").join("design-pointsav");
    let s = site.to_str().expect("utf-8 path");
    assert!(tool(&["init", "--site", s, "--date", "2026-12-28"])
        .status
        .success());
    assert!(tool(&["verify", "--site", s]).status.success());
    assert!(tool(&["site", "check", "--site", s]).status.success());
    let lock = site.join("site.lock");
    let text = std::fs::read_to_string(&lock).expect("lock");
    std::fs::write(&lock, text.replace("created:", "tenant: other\ncreated:")).expect("edit");
    let bad = tool(&["verify", "--site", s]);
    assert_eq!(bad.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&bad.stderr).contains("tenant"));
}

#[test]
fn a_folder_with_another_name_is_refused_and_other_commands_reach_the_core() {
    let other = scratch("bad").join("other");
    let out = tool(&[
        "init",
        "--site",
        other.to_str().expect("utf-8 path"),
        "--date",
        "2026-12-28",
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(!other.exists());
    let help = tool(&["nonsense"]);
    assert!(
        String::from_utf8_lossy(&help.stderr).contains("usage: tool-website-design-pointsav <pin|")
    );
}
