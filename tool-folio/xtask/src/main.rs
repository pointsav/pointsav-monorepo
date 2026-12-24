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
mod fuzz_html_check_form;
mod fuzz_html_form;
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

/// The gates one invocation runs: all of them for `all`, else the one named.
fn gate_names(which: &str) -> Vec<&str> {
    if which == "all" {
        GATES.to_vec()
    } else {
        vec![which]
    }
}

/// True when standard output carries a table, so the report goes to standard error.
fn wants_stderr(args: &[String]) -> bool {
    args.iter().any(|a| a == "--print")
}

/// Run the named gates through `run`, report each verdict; true when any counts as a failure.
fn run_names(
    names: &[&str],
    strict: bool,
    to_err: bool,
    run: impl Fn(&str) -> Res<Verdict>,
) -> bool {
    let mut failed = false;
    for name in names {
        match run(name) {
            Ok(v) => failed |= report(name, &v, strict, to_err),
            Err(e) => {
                emit(to_err, &format!("GATE {name}: ERROR {e}"));
                failed = true;
            }
        }
    }
    failed
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let strict = args.iter().any(|a| a == "--strict");
    let to_err = wants_stderr(&args);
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
    let failed = run_names(&gate_names(which), strict, to_err, |name| {
        run_gate(name, &root, &args)
    });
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
    use super::{check_args, gate_names, run_gate, run_names, wants_stderr, GATES};
    use crate::util::{family_root, TempRoot, Verdict};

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

    /// `all` runs every gate, determinism and golden among them; a name runs just that gate.
    // REQ: FOLIO-REQ-186
    #[test]
    fn all_runs_every_gate_and_a_name_runs_one() {
        let all = gate_names("all");
        assert_eq!(all, GATES.to_vec());
        for g in [
            "trace",
            "rules",
            "vendor-check",
            "fuzz",
            "determinism",
            "golden",
        ] {
            assert!(all.contains(&g), "{g}");
        }
        assert_eq!(gate_names("golden"), vec!["golden"]);
        assert!(wants_stderr(&a(&["determinism", "--print"])));
        assert!(!wants_stderr(&a(&["determinism", "--strict"])));
    }

    /// Each gate name reaches its own gate with the command-line flags: `golden --bless` writes
    /// the files (to a scratch root), `determinism --print` prints rather than compares, and an
    /// unknown name is an error.
    // REQ: FOLIO-REQ-189
    #[test]
    fn a_gate_name_reaches_its_gate_with_the_flags() {
        let tmp = TempRoot::new("main-wiring");
        match run_gate("golden", &tmp.0, &a(&["--bless"])) {
            Ok(Verdict::Pass(m)) => assert!(m.contains("files written"), "{m}"),
            _ => panic!("golden --bless must write the files"),
        }
        match run_gate("golden", &tmp.0, &[]) {
            Ok(Verdict::Pass(m)) => assert!(m.contains("match fresh renders"), "{m}"),
            _ => panic!("golden must compare the files just written"),
        }
        let root = family_root().unwrap();
        match run_gate("determinism", &root, &a(&["--print"])) {
            Ok(Verdict::Pass(m)) => assert!(m.contains("rows printed"), "{m}"),
            _ => panic!("determinism --print must print the table"),
        }
        match run_gate("determinism", &root, &[]) {
            Ok(Verdict::Pass(m)) => assert!(m.contains("match the pinned table"), "{m}"),
            _ => panic!("determinism must match the pinned table"),
        }
        assert!(matches!(
            run_gate("uax-tables", &root, &[]),
            Ok(Verdict::Na(_))
        ));
        assert!(run_gate("no-such-gate", &root, &[]).is_err());
    }

    /// A failing or erroring gate fails the run; a not-applicable gate fails it only under
    /// `--strict`; passes do not.
    // REQ: FOLIO-REQ-186
    #[test]
    fn a_failing_erroring_or_strict_na_gate_fails_the_run() {
        let with = |v: fn() -> Result<Verdict, String>, strict: bool| {
            run_names(&["g"], strict, true, |_| v())
        };
        assert!(!with(|| Ok(Verdict::Pass("x".into())), true));
        assert!(with(|| Ok(Verdict::Fail(vec!["p".into()])), false));
        assert!(with(|| Err("e".into()), false));
        assert!(!with(|| Ok(Verdict::Na("x".into())), false));
        assert!(with(|| Ok(Verdict::Na("x".into())), true));
        // One failure among passes still fails; the gates all run.
        let seen = std::cell::RefCell::new(Vec::new());
        let failed = run_names(&["a", "b", "c"], false, true, |n| {
            seen.borrow_mut().push(n.to_string());
            if n == "b" {
                Ok(Verdict::Fail(vec![]))
            } else {
                Ok(Verdict::Pass(String::new()))
            }
        });
        assert!(failed);
        assert_eq!(*seen.borrow(), vec!["a", "b", "c"]);
    }
}
