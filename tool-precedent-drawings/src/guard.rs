//! The write guard for the CLI's `--out`.
//!
//! Real document names, categories and counts must never land somewhere that can reach GitHub.
//! `--out` is refused when it resolves inside a git repository that has a remote, and also when
//! the guard cannot tell. It fails closed: an unreadable config, a `.git` file that points
//! nowhere, a config that includes another file, or a path it cannot resolve all refuse.
//!
//! What it does, in order:
//! 1. Make the path absolute and resolve symbolic links in the part that exists. The part that
//!    does not exist yet is appended as written; a `..` in it refuses.
//! 2. Walk up from there to the nearest folder with a `.git` entry. None found: allowed.
//! 3. `.git` is a folder: read its `config`. `.git` is a file (a linked worktree or a
//!    submodule): follow `gitdir:`, and `commondir` where there is one, to the config.
//! 4. A `[remote ...]` section (any letter case) means a remote. A zero-remote repo passes,
//!    as every business-admin archive is.
//!
//! Not covered: a remote set only in the user's or the system's git config, and `config.worktree`.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

/// Why `--out` must be refused, or `None` when it may be written.
#[must_use]
pub fn refusal(out: &Path) -> Option<String> {
    let resolved = match resolve(out) {
        Ok(p) => p,
        Err(e) => return Some(format!("cannot resolve the path ({e})")),
    };
    let repo = nearest_git_repo(&resolved)?;
    match has_remote(&repo) {
        Ok(true) => Some(format!(
            "{} is a git repo with a remote configured (real document names/categories/counts \
             must never land somewhere that can reach GitHub)",
            repo.display()
        )),
        Ok(false) => None,
        Err(e) => Some(format!(
            "cannot tell whether {} has a remote ({e}); refusing rather than guessing",
            repo.display()
        )),
    }
}

/// Absolute, with symbolic links resolved in the existing part of the path.
fn resolve(path: &Path) -> Result<PathBuf, String> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| format!("current directory: {e}"))?
            .join(path)
    };
    let mut tail: Vec<OsString> = Vec::new();
    let mut cur = absolute;
    let mut base = loop {
        if let Ok(real) = cur.canonicalize() {
            break real;
        }
        let name = cur
            .file_name()
            .ok_or_else(|| "a `..` or a root in a part that does not exist".to_string())?
            .to_os_string();
        tail.push(name);
        cur = cur
            .parent()
            .ok_or_else(|| "no existing folder above the path".to_string())?
            .to_path_buf();
    };
    for name in tail.into_iter().rev() {
        base.push(name);
    }
    Ok(base)
}

/// The nearest folder above `path` that holds a `.git` entry.
fn nearest_git_repo(path: &Path) -> Option<PathBuf> {
    let mut dir = path.parent().map(Path::to_path_buf);
    while let Some(candidate) = dir {
        if candidate.join(".git").symlink_metadata().is_ok() {
            return Some(candidate);
        }
        dir = candidate.parent().map(Path::to_path_buf);
    }
    None
}

/// The repo's own config: `.git/config`, or, for a `.git` file, the config it points to.
fn config_path(repo: &Path) -> Result<PathBuf, String> {
    let git = repo.join(".git");
    let meta = fs::metadata(&git).map_err(|e| format!(".git: {e}"))?;
    if meta.is_dir() {
        return Ok(git.join("config"));
    }
    let text = fs::read_to_string(&git).map_err(|e| format!(".git: {e}"))?;
    let target = text
        .lines()
        .find_map(|l| l.strip_prefix("gitdir:"))
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .ok_or_else(|| ".git file has no gitdir line".to_string())?;
    let gitdir = repo.join(target);
    match fs::read_to_string(gitdir.join("commondir")) {
        Ok(common) => Ok(gitdir.join(common.trim()).join("config")),
        Err(_) => Ok(gitdir.join("config")),
    }
}

fn has_remote(repo: &Path) -> Result<bool, String> {
    let config = config_path(repo)?;
    let text = fs::read_to_string(&config).map_err(|e| format!("{}: {e}", config.display()))?;
    let mut remote = false;
    for line in text.lines() {
        let l = line.trim().to_ascii_lowercase();
        if l.starts_with("[include") {
            return Err("the config includes another file".to_string());
        }
        if l.starts_with("[remote") {
            remote = true;
        }
    }
    Ok(remote)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "tool-precedent-drawings-guard-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.canonicalize().unwrap()
    }

    fn repo(dir: &Path, config: &str) {
        fs::create_dir_all(dir.join(".git")).unwrap();
        fs::write(dir.join(".git/config"), config).unwrap();
    }

    const REMOTE: &str =
        "[core]\n\tbare = false\n[remote \"origin\"]\n\turl = https://example.invalid/x.git\n";
    const NO_REMOTE: &str = "[core]\n\tbare = false\n";

    #[test]
    fn a_repo_with_a_remote_is_refused_and_one_without_is_allowed() {
        let d = scratch("plain");
        repo(&d.join("with"), REMOTE);
        repo(&d.join("without"), NO_REMOTE);
        let r = refusal(&d.join("with/out.csv")).unwrap();
        assert!(r.contains("remote configured"), "{r}");
        assert!(refusal(&d.join("without/out.csv")).is_none());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn no_repo_at_all_is_allowed() {
        let d = scratch("none");
        assert!(refusal(&d.join("a/b/out.csv")).is_none());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_folder_that_does_not_exist_yet_inside_a_remote_repo_is_refused() {
        let d = scratch("future");
        repo(&d.join("with"), REMOTE);
        assert!(refusal(&d.join("with/new/deeper/out.csv")).is_some());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn an_unreadable_config_refuses() {
        let d = scratch("noconfig");
        fs::create_dir_all(d.join("r/.git")).unwrap();
        let r = refusal(&d.join("r/out.csv")).unwrap();
        assert!(r.contains("cannot tell"), "{r}");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn section_names_are_read_in_any_letter_case() {
        let d = scratch("case");
        repo(&d.join("r"), "[Remote \"origin\"]\n\turl = x\n");
        assert!(refusal(&d.join("r/out.csv")).is_some());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_config_that_includes_another_file_refuses() {
        let d = scratch("include");
        repo(&d.join("r"), "[include]\n\tpath = ../other\n");
        let r = refusal(&d.join("r/out.csv")).unwrap();
        assert!(r.contains("includes"), "{r}");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_linked_worktree_follows_its_gitdir_to_the_main_repos_config() {
        let d = scratch("worktree");
        repo(&d.join("main"), REMOTE);
        let wt_meta = d.join("main/.git/worktrees/wt");
        fs::create_dir_all(&wt_meta).unwrap();
        fs::write(wt_meta.join("commondir"), "../..\n").unwrap();
        fs::create_dir_all(d.join("wt")).unwrap();
        fs::write(
            d.join("wt/.git"),
            format!("gitdir: {}\n", wt_meta.display()),
        )
        .unwrap();
        assert!(refusal(&d.join("wt/out.csv")).is_some());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_submodule_style_git_file_reads_its_own_config() {
        let d = scratch("submodule");
        let meta = d.join("super/.git/modules/m");
        fs::create_dir_all(&meta).unwrap();
        fs::write(meta.join("config"), NO_REMOTE).unwrap();
        fs::create_dir_all(d.join("super/m")).unwrap();
        fs::write(d.join("super/m/.git"), "gitdir: ../.git/modules/m\n").unwrap();
        assert!(refusal(&d.join("super/m/out.csv")).is_none());
        fs::write(meta.join("config"), REMOTE).unwrap();
        assert!(refusal(&d.join("super/m/out.csv")).is_some());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_git_file_that_points_nowhere_refuses() {
        let d = scratch("dangling");
        fs::create_dir_all(d.join("r")).unwrap();
        fs::write(d.join("r/.git"), "gitdir: /no/such/place\n").unwrap();
        assert!(refusal(&d.join("r/out.csv")).is_some());
        fs::write(d.join("r/.git"), "not a gitdir line\n").unwrap();
        assert!(refusal(&d.join("r/out.csv")).is_some());
        let _ = fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn a_symbolic_link_into_a_remote_repo_is_refused() {
        let d = scratch("symlink");
        repo(&d.join("with"), REMOTE);
        fs::create_dir_all(d.join("with/sub")).unwrap();
        fs::create_dir_all(d.join("plain")).unwrap();
        std::os::unix::fs::symlink(d.join("with/sub"), d.join("plain/link")).unwrap();
        assert!(refusal(&d.join("plain/link/out.csv")).is_some());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn dot_dot_inside_a_folder_that_does_not_exist_refuses() {
        let d = scratch("dotdot");
        assert!(refusal(&d.join("missing/../out.csv")).is_some());
        let _ = fs::remove_dir_all(&d);
    }
}
