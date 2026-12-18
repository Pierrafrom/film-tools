//! End to end: the real binary against a local stand-in for TMDB.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;

use assert_cmd::Command;
use predicates::prelude::*;

const SEARCH: &str =
    r#"{"results":[{"id":64690,"title":"Drive","release_date":"2011-09-15","overview":"x"}]}"#;
const DETAILS: &str = r#"{"id":64690,"imdb_id":"tt0780504","title":"Drive","overview":"A stuntman.",
    "tagline":"t","runtime":100,"release_date":"2011-09-15","vote_average":7.5,"vote_count":10,
    "credits":{"cast":[],"crew":[]}}"#;

/// Answer `answers.len()` requests in order, then stop.
fn serve(answers: Vec<&'static str>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    thread::spawn(move || {
        for body in answers {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut head = Vec::new();
            let mut byte = [0_u8; 1];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|read| read == 1)
            {
                head.push(byte[0]);
            }
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(reply.as_bytes());
        }
    });
    base
}

fn library() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("Drive (2011)");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("Drive (2011).mkv"), b"v").unwrap();
    root
}

fn filmnfo() -> Command {
    let mut command = Command::cargo_bin("filmnfo").unwrap();
    command.env_remove("ORGANIZE_FILMS_LIBRARY");
    command
}

#[test]
fn writes_the_nfo_for_an_exact_match() {
    let root = library();
    let base = serve(vec![SEARCH, DETAILS]);
    filmnfo()
        .arg(root.path())
        .arg("--yes")
        .env("TMDB_API_KEY", "test-key")
        .env("FILMNFO_TMDB_URL", &base)
        .assert()
        .success()
        .stdout(predicate::str::contains("1 written"));
    let nfo = fs::read_to_string(root.path().join("Drive (2011)/Drive (2011).nfo")).unwrap();
    assert!(
        nfo.contains("<uniqueid type=\"imdb\">tt0780504</uniqueid>"),
        "{nfo}"
    );
}

#[test]
fn a_dry_run_writes_nothing() {
    let root = library();
    let base = serve(vec![SEARCH, DETAILS]);
    filmnfo()
        .arg(root.path())
        .arg("--dry-run")
        .env("TMDB_API_KEY", "test-key")
        .env("FILMNFO_TMDB_URL", &base)
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "dry run: 1 file(s) would be written",
        ));
    assert!(!root.path().join("Drive (2011)/Drive (2011).nfo").exists());
}

#[test]
fn a_missing_key_is_a_usage_error_that_says_how_to_fix_it() {
    let root = library();
    filmnfo()
        .arg(root.path())
        .env_remove("TMDB_API_KEY")
        .assert()
        .code(2)
        .stderr(
            predicate::str::contains("TMDB_API_KEY is not set")
                .and(predicate::str::contains("SetEnvironmentVariable")),
        );
}

#[test]
fn a_missing_library_and_an_unknown_film_exit_with_2() {
    filmnfo()
        .arg("definitely/not/here")
        .env("TMDB_API_KEY", "k")
        .assert()
        .code(2)
        .stderr(predicate::str::contains("is not a folder"));
    let root = library();
    filmnfo()
        .arg(root.path())
        .args(["--film", "Nope (1999)"])
        .env("TMDB_API_KEY", "k")
        .assert()
        .code(2);
}

#[test]
fn help_shows_examples() {
    filmnfo()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("Examples:"));
}
