// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! The `run` and `fresh` commands. `run` executes one fixed command and writes a record; `fresh`
//! reads, compares and writes nothing.

use crate::rowscmd::create_new;
use crate::runs::{execute, fresh, valid_unit, Fresh, Tool};
use std::path::Path;
use tool_precedent_core::tree::Root;

/// What a record can and cannot show, said every time so it is not forgotten.
const LIMIT: &str =
    "the record shows what was run against which files; it does not show who ran it\n";

fn parts(unit: &str, tool: &str) -> Result<Tool, String> {
    if !valid_unit(unit) {
        return Err(
            "needs --unit NAME (a folder under --root; lower-case letters, digits and hyphens)"
                .into(),
        );
    }
    Tool::from_word(tool).ok_or_else(|| "needs --tool test, clippy or fmt".into())
}

/// Run the tool in the unit and write the record. A run that fails is recorded too.
///
/// # Errors
/// Bad arguments, the command could not run, the files changed during the run, the record could
/// not be created, or the run did not pass (the record is still written).
pub fn run(root_dir: &str, unit: &str, tool: &str, code_dir: &str) -> Result<String, String> {
    let tool = parts(unit, tool)?;
    let root = Root::new(root_dir).map_err(|e| format!("{root_dir}: {e}"))?;
    let r = execute(&root, unit, tool)?;
    std::fs::create_dir_all(code_dir).map_err(|e| format!("{code_dir}: {e}"))?;
    let code = Root::new(code_dir).map_err(|e| e.to_string())?;
    create_new(&code, &r.file_name(), &r.render())?;
    let line = format!(
        "{} {}: exit {}, {} passed, {} failed, {} ignored; tree {}\nrecord: {code_dir}/{}\n{LIMIT}",
        tool.word(),
        unit,
        r.exit,
        r.passed,
        r.failed,
        r.ignored,
        r.tree.chars().take(12).collect::<String>(),
        r.file_name()
    );
    if r.ok() {
        Ok(line)
    } else {
        Err(format!("recorded, but the run did not pass\n{line}"))
    }
}

/// Say whether a passing record exists for the unit as it is now.
///
/// # Errors
/// Bad arguments, a read failure, or no passing record for this tree (the exit code is 1).
pub fn check(root_dir: &str, unit: &str, tool: &str, code_dir: &str) -> Result<String, String> {
    let tool = parts(unit, tool)?;
    let root = Root::new(root_dir).map_err(|e| format!("{root_dir}: {e}"))?;
    match fresh(&root, unit, tool, Path::new(code_dir))? {
        Fresh::Pass(r) => Ok(format!(
            "fresh: {} {unit} passed on exactly these files ({}; {} passed)\n{LIMIT}",
            tool.word(),
            r.date,
            r.passed
        )),
        Fresh::Fail(r) => Err(format!(
            "not fresh: {} {unit} was run on exactly these files and did not pass (exit {}, {} failed, {})",
            tool.word(),
            r.exit,
            r.failed,
            r.date
        )),
        Fresh::Stale { last_date } => Err(format!(
            "not fresh: the files of {unit} changed since the last {} record ({last_date})",
            tool.word()
        )),
        Fresh::None => Err(format!(
            "not fresh: no {} record for {unit} in {code_dir}",
            tool.word()
        )),
    }
}
