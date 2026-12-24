//! CLI for tool-precedent-drawings. Phase 0 subcommand only:
//!   catalog [--root <data-root>] [--out <precedent/drawings.csv>]
//!
//! `--root` is never defaulted to a business-admin path -- same idiom as
//! tool-documents-core::main::run_catalog -- the caller supplies the real
//! data root (e.g. `business-admin/project-drawings`) at invocation
//! time; the compiled-in default is just `.`.
//!
//! Real document filenames/categories/structural counts must never land
//! somewhere that could reach GitHub, even though this crate's own code is
//! meant to be promoted there -- so `--out` is refused outright if it
//! resolves inside any git repo that has a remote configured. Deliberately
//! not a hardcoded path list (an archive name changed once already this
//! same day) -- the `guard` module resolves symbolic links, walks up to the
//! nearest `.git` (a folder, or a worktree or submodule file), and checks that
//! repo's own config for a `[remote ...]` section. It fails closed: if it
//! cannot tell, it refuses. A zero-remote repo (every business-admin archive)
//! passes.

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;
use tool_precedent_drawings::{catalog, guard};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first() else {
        eprintln!("usage: tool-precedent-drawings <catalog> ...");
        return ExitCode::FAILURE;
    };
    match cmd.as_str() {
        "catalog" => run_catalog(&args[1..]),
        other => {
            eprintln!("unknown subcommand: {other}");
            ExitCode::FAILURE
        }
    }
}

fn flag_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn run_catalog(args: &[String]) -> ExitCode {
    let root = flag_value(args, "--root").map_or_else(|| PathBuf::from("."), PathBuf::from);
    let out = flag_value(args, "--out").map_or_else(
        || root.join("precedent").join("drawings.csv"),
        PathBuf::from,
    );

    if let Some(reason) = guard::refusal(&out) {
        eprintln!(
            "refusing to write --out {} -- {reason}; pass an --out path outside any \
             remote-tracked repo",
            out.display()
        );
        return ExitCode::FAILURE;
    }

    let rows = catalog::scan(&root);
    if let Some(parent) = out.parent() {
        if let Err(e) = std::fs::create_dir_all(parent) {
            eprintln!("error creating {}: {e}", parent.display());
            return ExitCode::FAILURE;
        }
    }
    match catalog::write_csv(&rows, &out) {
        Ok(()) => {
            println!("wrote {} drawing rows to {}", rows.len(), out.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error writing {}: {e}", out.display());
            ExitCode::FAILURE
        }
    }
}
