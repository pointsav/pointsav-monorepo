// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! `tool-folio` assurance gates. Standard library only.
//!
//! Usage: `cargo xtask <gate|all> [--strict]`; `determinism --print` and `golden --bless` re-baseline (operator approval). `--strict` turns "not applicable yet" into a failure.

#![forbid(unsafe_code)]

mod corpus;
mod determinism;
mod fuzz;
mod fuzz_formula;
mod fuzz_html;
mod fuzz_html_check;
mod fuzz_pdf;
mod golden;
mod rules;
mod trace;
mod util;
mod vendor;

use std::path::Path;
use std::process::ExitCode;
use util::{family_root, Res, Verdict};

const GATES: [&str; 7] = [
    "trace",
    "rules",
    "vendor-check",
    "fuzz",
    "determinism",
    "golden",
    "uax-tables",
];

/// Gates that need generated tables that do not exist yet.
fn pending(name: &str) -> Verdict {
    Verdict::Na(format!("{name}: no table generator yet (roadmap)"))
}

/// Run one gate by name.
fn run_gate(name: &str, root: &Path, args: &[String]) -> Res<Verdict> {
    match name {
        "trace" => trace::run(root),
        "rules" => rules::run(root),
        "vendor-check" => vendor::run(root),
        "fuzz" => fuzz::run(root, args),
        "determinism" => determinism::run(root, args),
        "golden" => golden::run(root, args),
        "uax-tables" => Ok(pending(name)),
        other => Err(format!("unknown gate: {other}")),
    }
}

/// Print one line, to standard error when standard output carries a table (`--print`).
fn emit(to_err: bool, line: &str) {
    if to_err {
        eprintln!("{line}");
    } else {
        println!("{line}");
    }
}

/// Print one verdict; true when it counts as a failure.
fn report(name: &str, verdict: &Verdict, strict: bool, to_err: bool) -> bool {
    match verdict {
        Verdict::Pass(m) => emit(to_err, &format!("GATE {name}: PASS ({m})")),
        Verdict::Na(m) => emit(to_err, &format!("GATE {name}: N/A ({m})")),
        Verdict::Fail(list) => {
            emit(to_err, &format!("GATE {name}: FAIL"));
            for p in list {
                emit(to_err, &format!("  {p}"));
            }
        }
    }
    matches!(verdict, Verdict::Fail(_)) || (strict && matches!(verdict, Verdict::Na(_)))
}

/// Refuse a re-baselining flag unless exactly one gate that owns it is named: `--print` belongs to
/// `determinism` and `--bless` to `golden`, and neither may ride along with `all`.
fn check_args(which: &str, args: &[String]) -> Result<(), String> {
    for (flag, gate) in [("--print", "determinism"), ("--bless", "golden")] {
        if args.iter().any(|a| a == flag) && which != gate {
            return Err(format!(
                "{flag} needs the single gate `{gate}` (got `{which}`): re-baselining is never part of `all`"
            ));
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let strict = args.iter().any(|a| a == "--strict");
    let to_err = args.iter().any(|a| a == "--print");
    let Some(which) = args.iter().find(|a| !a.starts_with("--")) else {
        eprintln!("usage: cargo xtask <{}|all> [--strict]", GATES.join("|"));
        return ExitCode::from(2);
    };
    if let Err(e) = check_args(which, &args) {
        eprintln!("{e}");
        return ExitCode::from(2);
    }
    let root = match family_root() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let names: Vec<&str> = if which == "all" {
        GATES.to_vec()
    } else {
        vec![which.as_str()]
    };
    let mut failed = false;
    for name in names {
        match run_gate(name, &root, &args) {
            Ok(v) => failed |= report(name, &v, strict, to_err),
            Err(e) => {
                emit(to_err, &format!("GATE {name}: ERROR {e}"));
                failed = true;
            }
        }
    }
    if cfg!(debug_assertions) && which == "all" {
        emit(
            to_err,
            "NOTE: debug build: the release profile is not checked by this run; see assurance/README.md (release gate run)",
        );
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::check_args;

    fn a(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_string()).collect()
    }

    /// `--bless` and `--print` are accepted only with their own single gate.
    // REQ: FOLIO-REQ-186
    #[test]
    fn rebaselining_flags_need_their_single_gate() {
        assert!(check_args("determinism", &a(&["determinism", "--print"])).is_ok());
        assert!(check_args("golden", &a(&["golden", "--bless"])).is_ok());
        assert!(check_args("all", &a(&["all", "--bless"])).is_err());
        assert!(check_args("all", &a(&["all", "--print"])).is_err());
        assert!(check_args("golden", &a(&["golden", "--print"])).is_err());
        assert!(check_args("determinism", &a(&["determinism", "--bless"])).is_err());
        assert!(check_args("all", &a(&["all", "--strict"])).is_ok());
    }
}
