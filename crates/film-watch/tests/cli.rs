//! End-to-end tests of the `film-watch` binary on temporary libraries.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;

use assert_cmd::Command;
use predicates::prelude::*;

/// A command that exits with `code`, on any system.
fn exiting_with(code: i32) -> String {
    if cfg!(windows) {
        format!("cmd /c exit {code}")
    } else {
        format!(r#"sh -c "exit {code}""#)
    }
}

struct Sandbox {
    data: tempfile::TempDir,
    library: tempfile::TempDir,
}

impl Sandbox {
    fn new(entries: &[&str]) -> Self {
        let library = tempfile::tempdir().unwrap();
        for name in entries {
            fs::create_dir(library.path().join(name)).unwrap();
        }
        Self {
            data: tempfile::tempdir().unwrap(),
            library,
        }
    }

    /// `film-watch` with its data folder in the sandbox.
    fn film_watch(&self) -> Command {
        let mut command = Command::cargo_bin("film-watch").unwrap();
        command
            .env("LOCALAPPDATA", self.data.path())
            .env_remove("ORGANIZE_FILMS_LIBRARY");
        command
    }

    fn once(&self, organize: &str) -> Command {
        let mut command = self.film_watch();
        command
            .args(["once", "--no-notify", "--command", organize, "--library"])
            .arg(self.library.path());
        command
    }

    fn log(&self) -> String {
        fs::read_to_string(
            self.data
                .path()
                .join("film-watch")
                .join("logs")
                .join("film-watch.jsonl"),
        )
        .unwrap()
    }
}

#[test]
fn once_runs_the_organizer_for_pending_entries() {
    let sandbox = Sandbox::new(&["New.Film.2024.1080p", "Done (2001)"]);
    sandbox.once(&exiting_with(0)).assert().success();
    let log = sandbox.log();
    assert!(log.contains("organize-films finished"), "{log}");
    assert!(log.contains("New.Film.2024.1080p"));
    assert!(!log.contains("Done (2001)"));
}

#[test]
fn once_reports_a_failed_organizer_with_exit_1() {
    let sandbox = Sandbox::new(&["New.Film.2024.1080p"]);
    sandbox.once(&exiting_with(3)).assert().code(1);
    let log = sandbox.log();
    assert!(log.contains(r#""status":"exit 3""#), "{log}");
}

#[test]
fn once_with_nothing_pending_runs_nothing() {
    let sandbox = Sandbox::new(&["Done (2001)"]);
    sandbox.once(&exiting_with(3)).assert().success();
    assert!(sandbox.log().contains("nothing pending"));
}

#[test]
fn a_dry_run_does_not_run_the_organizer() {
    let sandbox = Sandbox::new(&["New.Film.2024.1080p"]);
    sandbox
        .once(&exiting_with(3))
        .arg("--dry-run")
        .assert()
        .success();
    assert!(sandbox.log().contains("dry run"));
}

#[test]
fn a_missing_library_is_a_usage_error() {
    let sandbox = Sandbox::new(&[]);
    sandbox
        .film_watch()
        .args(["once", "--library"])
        .arg(sandbox.library.path().join("missing"))
        .assert()
        .code(2)
        .stderr(predicate::str::contains("is not a folder"));
    sandbox
        .film_watch()
        .args(["run"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains(
            "ORGANIZE_FILMS_LIBRARY is not set",
        ));
}

#[test]
fn an_unknown_organizer_is_a_usage_error() {
    let sandbox = Sandbox::new(&[]);
    sandbox
        .once("film-watch-no-such-program --flag")
        .assert()
        .code(2)
        .stderr(predicate::str::contains("was not found on PATH"));
}

#[test]
fn status_reports_no_running_watcher() {
    let sandbox = Sandbox::new(&[]);
    sandbox
        .film_watch()
        .arg("status")
        .assert()
        .success()
        .stdout(predicate::str::contains("watcher running: no"))
        .stdout(predicate::str::contains("film-watch.jsonl"));
}

#[test]
fn help_shows_examples() {
    Command::cargo_bin("film-watch")
        .unwrap()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("Examples:"));
}
