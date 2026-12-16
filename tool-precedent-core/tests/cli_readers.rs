// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//! Readers must not lose rows, lose an index, or read outside the root (review findings:
//! a file with no header, an unreadable folder, a symlink pointing out of the root).
//! Made-up data only.
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_tool-precedent-core");

struct Work(PathBuf);
impl Work {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("tpc-readers-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(p.join("precedent")).expect("mkdir");
        fs::create_dir_all(p.join("docs")).expect("mkdir");
        Work(p)
    }
    fn run(&self, args: &[&str]) -> Output {
        Command::new(BIN)
            .args(args)
            .arg("--root")
            .arg(&self.0)
            .output()
            .expect("run")
    }
}
impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn all(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn a_register_with_no_header_is_an_error_not_a_lost_first_row() {
    let w = Work::new("nohead");
    let cases = [
        (
            "terms",
            "terms.csv",
            "Memo_A,JW1,Term1,,active,2026-01-01\n",
        ),
        ("draws", "draws.csv", "Memo_A,JW2,Memo_A,JW1,2026-01-01,n\n"),
        (
            "changes",
            "changes.csv",
            "Memo_A,JW1,b,s,old,new,tag,ref,2026-01-01\n",
        ),
    ];
    for (cmd, file, row) in cases {
        fs::write(w.0.join("precedent").join(file), row).expect("write");
        let o = w.run(&[cmd]);
        let text = all(&o);
        assert_ne!(o.status.code(), Some(0), "{cmd}: {text}");
        assert!(text.contains("header"), "{cmd}: {text}");
    }
}

#[cfg(unix)]
#[test]
fn an_unreadable_folder_does_not_replace_the_version_index_with_an_empty_one() {
    use std::os::unix::fs::PermissionsExt;
    let w = Work::new("unreadable");
    let old = "instrument,version,file,pdf_present,captured\nMemo_A,JW1,Memo_A_JW1.html,false,\n";
    fs::write(w.0.join("precedent/versions.csv"), old).expect("old");
    fs::write(w.0.join("docs/Memo_A_JW1.html"), "<p>x</p>").expect("doc");
    fs::set_permissions(w.0.join("docs"), fs::Permissions::from_mode(0o000)).expect("chmod");
    let o = w.run(&["versions", "--dir", "docs"]);
    fs::set_permissions(w.0.join("docs"), fs::Permissions::from_mode(0o755)).expect("chmod");
    if fs::read_dir(w.0.join("docs")).is_ok() && o.status.success() {
        // running as a user who ignores permissions (root): nothing to prove here
        if fs::metadata("/proc/self").is_ok() && std::env::var("USER").as_deref() == Ok("root") {
            return;
        }
    }
    assert_ne!(o.status.code(), Some(0), "{}", all(&o));
    assert_eq!(
        fs::read_to_string(w.0.join("precedent/versions.csv")).expect("read"),
        old
    );
}

#[cfg(unix)]
#[test]
fn a_symlink_that_points_out_of_the_root_is_not_read() {
    let w = Work::new("symlink");
    let outside = std::env::temp_dir().join(format!("tpc-readers-out-{}", std::process::id()));
    fs::create_dir_all(&outside).expect("mkdir");
    fs::write(
        outside.join("Secret_JW1.html"),
        "<html><body><p>OUTSIDE SECRET WORDS here.</p></body></html>",
    )
    .expect("secret");
    fs::write(
        w.0.join("docs/Memo_A_JW1.html"),
        "<html><body><p>inside words.</p></body></html>",
    )
    .expect("doc");
    std::os::unix::fs::symlink(
        outside.join("Secret_JW1.html"),
        w.0.join("docs/Secret_JW1.html"),
    )
    .expect("link");
    let o = w.run(&["find", "--dir", "docs", "--text", "OUTSIDE SECRET"]);
    let _ = fs::remove_dir_all(&outside);
    let text = all(&o);
    assert!(text.contains("documents read: 1 "), "{text}");
    assert!(!text.contains("Secret_JW1"), "{text}");
}
