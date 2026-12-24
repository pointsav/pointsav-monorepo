// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! Command line: `items`, `copies`, `review`, `rows`, `run` and `fresh`. The reports only read; `rows commit` and
//! `run` write (approved rows and run records) and `run` runs one fixed `cargo` command.

use crate::copies::Opts;
use crate::report::{copies_report, items_report, review_report};
use crate::review::review;
use crate::rows::{self, Meta};
use crate::rowscmd::{check, commit, propose, Ctx};
use crate::runcmd;
use crate::treescan::{scan_tree, TreeScan};
use std::process::ExitCode;
use tool_precedent_core::tree::Root;

const USAGE: &str = "usage: tool-precedent-code <items|copies|review|rows|run|fresh> [--root DIR] [--units] [--names] [--min-lines N] [--near T] [--base DIR] [--include-tests]\n  items   counts of functions, unsafe items (blocks, fns, impls, traits, extern blocks, attributes), unwrap/expect, panic macros, long and recursive functions\n  copies  exact copies of functions between different top-level units; --near T (0.5 to under 1) adds near copies\n  review  what a person must decide in a change: moves, copies into another unit, near copies, unsafe items (needs --base, a checkout of the earlier state; --near defaults to 0.8)\n  rows    propose | commit <proposal file> | check: the records a person approves (needs --base; propose also --decision --initials --date, --rule for unsafe; --scratch-root DIR holds scratch/)\n  run     --unit U --tool test|clippy|fmt [--root DIR] [--code DIR]: run one fixed cargo command in the unit's folder and write a run record to code/ (fmt only checks); exit 1 if it did not pass\n  fresh   --unit U --tool T: is there a passing record for the unit's files as they are now? exit 1 if not (stale, failed or none)\n  --units shows unit names (items); --names lists function names and paths (copies); counts only otherwise";

struct Args {
    cmd: String,
    root: String,
    units: bool,
    names: bool,
    include_tests: bool,
    min_lines: usize,
    near: Option<f64>,
    base: Option<String>,
    sub: String,
    arg: String,
    decision: String,
    initials: String,
    date: String,
    rule: Option<u8>,
    scratch_root: String,
    unit: String,
    tool: String,
    code: String,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            cmd: String::new(),
            root: ".".into(),
            units: false,
            names: false,
            include_tests: false,
            min_lines: Opts::default().min_lines,
            near: None,
            base: None,
            sub: String::new(),
            arg: String::new(),
            decision: String::new(),
            initials: String::new(),
            date: String::new(),
            rule: None,
            scratch_root: ".".into(),
            unit: String::new(),
            tool: String::new(),
            code: "code".into(),
        }
    }
}

const VALUE_FLAGS: [&str; 12] = [
    "--root",
    "--min-lines",
    "--base",
    "--decision",
    "--initials",
    "--date",
    "--scratch-root",
    "--rule",
    "--near",
    "--unit",
    "--tool",
    "--code",
];

fn number<T: std::str::FromStr>(flag: &str, v: &str) -> Result<T, String> {
    v.parse().map_err(|_| format!("{flag}: not a number: {v}"))
}

fn set_value(a: &mut Args, flag: &str, v: &str) -> Result<(), String> {
    match flag {
        "--root" => a.root = v.into(),
        "--base" => a.base = Some(v.into()),
        "--decision" => a.decision = v.into(),
        "--initials" => a.initials = v.into(),
        "--date" => a.date = v.into(),
        "--scratch-root" => a.scratch_root = v.into(),
        "--unit" => a.unit = v.into(),
        "--tool" => a.tool = v.into(),
        "--code" => a.code = v.into(),
        "--min-lines" => a.min_lines = number(flag, v)?,
        "--rule" => a.rule = Some(number(flag, v)?),
        _ => {
            let n: f64 = number(flag, v)?;
            if !(0.5..1.0).contains(&n) {
                return Err(format!("--near: {v} is not in 0.5 up to (not including) 1"));
            }
            a.near = Some(n);
        }
    }
    Ok(())
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut a = Args::default();
    let mut it = args.iter();
    while let Some(x) = it.next() {
        match x.as_str() {
            "--units" => a.units = true,
            "--names" => a.names = true,
            "--include-tests" => a.include_tests = true,
            f if VALUE_FLAGS.contains(&f) => {
                let v = it.next().ok_or(format!("{f} needs a value"))?;
                set_value(&mut a, f, v)?;
            }
            s if s.starts_with("--") => return Err(format!("unknown flag {s}")),
            s if a.cmd.is_empty() => a.cmd = s.to_string(),
            s if a.cmd == "rows" && a.sub.is_empty() => a.sub = s.to_string(),
            s if a.cmd == "rows" && a.arg.is_empty() => a.arg = s.to_string(),
            s => return Err(format!("unexpected argument {s}")),
        }
    }
    Ok(a)
}

/// Run one command; returns the process exit code (0 ok, 1 failed, 2 usage).
#[must_use]
pub fn run(args: &[String]) -> ExitCode {
    let a = match parse(args) {
        Ok(a)
            if ["items", "copies", "review", "rows", "run", "fresh"].contains(&a.cmd.as_str()) =>
        {
            a
        }
        Ok(_) => return usage("a command is required"),
        Err(e) => return usage(&e),
    };
    match dispatch(&a) {
        Ok(text) => print(&text),
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

fn scan_at(dir: &str) -> Result<TreeScan, String> {
    Root::new(dir)
        .map_err(|e| format!("{dir}: {e}"))
        .and_then(|r| scan_tree(&r))
}

fn dispatch(a: &Args) -> Result<String, String> {
    let o = Opts {
        min_lines: a.min_lines,
        include_tests: a.include_tests,
    };
    match a.cmd.as_str() {
        "run" => return runcmd::run(&a.root, &a.unit, &a.tool, &a.code),
        "fresh" => return runcmd::check(&a.root, &a.unit, &a.tool, &a.code),
        _ => {}
    }
    let now = scan_at(&a.root)?;
    match a.cmd.as_str() {
        "items" => Ok(items_report(&now, a.units)),
        "copies" => Ok(copies_report(&now, o, a.names, a.near)),
        "rows" => rows_cmd(a, o, &now),
        _ => {
            let base = a
                .base
                .as_deref()
                .ok_or("review needs --base DIR (a checkout of the earlier state)")?;
            let r = review(&scan_at(base)?, &now, o, a.near.unwrap_or(0.8));
            Ok(review_report(&r, a.names))
        }
    }
}

fn rows_cmd(a: &Args, o: Opts, now: &TreeScan) -> Result<String, String> {
    let root = Root::new(&a.root).map_err(|e| e.to_string())?;
    let base_dir = a.base.as_deref();
    let base = match base_dir {
        Some(d) => scan_at(d)?,
        None if a.sub == "check" => TreeScan::default(),
        None => return Err("rows needs --base DIR (a checkout of the earlier state)".into()),
    };
    let ctx = Ctx {
        root: &root,
        base: &base,
        now,
        opts: o,
        near: a.near.unwrap_or(0.8),
    };
    let meta = || -> Result<Meta, String> {
        let m = Meta {
            decision: a.decision.clone(),
            initials: a.initials.clone(),
            date: a.date.clone(),
            rule: a.rule.filter(|r| (1..=12).contains(r)),
        };
        let fits = rows::is_decision(&m.decision)
            && rows::is_initials(&m.initials)
            && rows::is_date(&m.date);
        if fits && (a.rule.is_none() || m.rule.is_some()) {
            Ok(m)
        } else {
            Err("rows propose needs --decision (12 to 24 lower-case hex characters), --initials (2 to 3 capitals), --date YYYY-MM-DD, and --rule 1 to 12 when given".into())
        }
    };
    match a.sub.as_str() {
        "propose" => propose(&ctx, &meta()?, std::path::Path::new(&a.scratch_root)),
        "commit" if !a.arg.is_empty() => commit(&ctx, std::path::Path::new(&a.arg)),
        "commit" => Err("rows commit needs the proposal file".into()),
        "check" => check(&ctx, base_dir.is_some(), a.names).and_then(|(t, ok)| {
            if ok {
                Ok(t)
            } else {
                Err(format!("rows check failed\n{t}"))
            }
        }),
        _ => Err("rows needs propose, commit or check".into()),
    }
}

fn print(s: &str) -> ExitCode {
    print!("{s}");
    ExitCode::SUCCESS
}

fn usage(why: &str) -> ExitCode {
    eprintln!("error: {why}\n{USAGE}");
    ExitCode::from(2)
}
