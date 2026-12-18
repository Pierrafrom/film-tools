//! End-to-end tests of the `filmdash` binary.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;

use assert_cmd::Command;
use predicates::prelude::*;

fn library() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    for (file, size) in [
        ("Big (1999)/big.mkv", 3_000),
        ("Big (1999)/Subs/a.srt", 2),
        ("Small (2001)/small.mkv", 10),
    ] {
        let path = root.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![0_u8; size]).unwrap();
    }
    root
}

fn filmdash() -> Command {
    let mut command = Command::cargo_bin("filmdash").unwrap();
    command.env_remove("ORGANIZE_FILMS_LIBRARY");
    command
}

#[test]
fn tree_prints_the_size_tree_and_a_total() {
    let root = library();
    filmdash()
        .arg("tree")
        .arg(root.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("├── Big (1999)\\"))
        .stdout(predicate::str::contains("│   └── Subs\\"))
        .stdout(predicate::str::contains(
            "Total: 2.94 KB — 3 file(s), 3 folder(s)",
        ));
}

#[test]
fn tree_options_limit_depth_hide_files_and_show_bytes() {
    let root = library();
    filmdash()
        .args(["tree", "-L", "1", "-d", "--bytes", "--sort", "name"])
        .arg(root.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("big.mkv").not())
        .stdout(predicate::str::contains("3012 B"))
        .stdout(predicate::str::contains("└── Small (2001)\\"));
}

#[test]
fn tree_defaults_to_the_library_variable() {
    let root = library();
    filmdash()
        .arg("tree")
        .env("ORGANIZE_FILMS_LIBRARY", root.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("Small (2001)"));
}

#[test]
fn a_missing_library_is_a_usage_error() {
    let root = library();
    for arguments in [vec!["tree"], vec![]] {
        filmdash()
            .args(arguments)
            .arg(root.path().join("missing"))
            .assert()
            .code(2)
            .stderr(predicate::str::contains("is not a folder"));
    }
}

#[test]
fn help_shows_examples() {
    filmdash()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("Examples:"));
}
