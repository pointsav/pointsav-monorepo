// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! The pointsav design system site tool: its profile as data, everything else in `tool-website-core`.
#![forbid(unsafe_code)]
fn main() -> std::process::ExitCode {
    let mut args = Vec::new();
    for a in std::env::args_os().skip(1) {
        let Ok(s) = a.into_string() else {
            eprintln!("error: an argument is not valid UTF-8");
            return std::process::ExitCode::from(2);
        };
        args.push(s);
    }
    tool_website_core::profile::run(include_str!("../profile.tsv"), &args)
}
