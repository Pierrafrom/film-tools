//! End-to-end tests of the `subkit` binary: exit codes, outputs, pipes.
#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

use std::fmt::Write as _;
use std::fs;
use std::time::{Duration, Instant};

use assert_cmd::Command;
use predicates::prelude::*;

const DIALOGUE: &str = "1\n00:00:01,000 --> 00:00:05,000\n- Tu viens, mon c\u{9c}ur ?\n- Oui.\n\n2\n00:00:06,000 --> 00:00:08,000\nPartons.\n";
const CLEAN: &str = "1\n00:00:01,000 --> 00:00:03,000\nBonjour à tous.\n\n";

fn subkit() -> Command {
    Command::cargo_bin("subkit").unwrap()
}

#[test]
fn check_exits_zero_on_a_clean_file() {
    subkit()
        .args(["check", "-"])
        .write_stdin(CLEAN)
        .assert()
        .success()
        .stdout(predicate::str::contains("0 errors, 0 warnings, 0 infos"));
}

#[test]
fn check_exits_one_on_errors_and_with_strict_on_warnings() {
    let overlap =
        "1\n00:00:01,000 --> 00:00:03,000\nUn\n\n2\n00:00:02,000 --> 00:00:04,000\nDeux\n";
    subkit()
        .args(["check", "-"])
        .write_stdin(overlap)
        .assert()
        .code(1);
    subkit()
        .args(["check", "-"])
        .write_stdin(DIALOGUE)
        .assert()
        .success();
    subkit()
        .args(["check", "--strict", "-"])
        .write_stdin(DIALOGUE)
        .assert()
        .code(1);
}

#[test]
fn check_exits_two_on_unreadable_input() {
    subkit()
        .args(["check", "-"])
        .write_stdin("1\n00:00:0x,000 --> 00:00:02,000\nUn\n")
        .assert()
        .code(2)
        .stderr(predicate::str::contains("<stdin>: line 2"));
}

#[test]
fn check_json_lists_findings_with_rule_ids() {
    let output = subkit()
        .args(["check", "--json", "-"])
        .write_stdin(DIALOGUE)
        .output()
        .unwrap();
    let reports: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let rules: Vec<&str> = reports[0]["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| finding["rule"].as_str().unwrap())
        .collect();
    assert_eq!(rules, ["repairable-characters", "multi-speaker"]);
}

#[test]
fn repair_split_and_check_compose_through_pipes() {
    let repaired = subkit()
        .args(["repair", "-"])
        .write_stdin(DIALOGUE)
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&repaired.stderr).contains("repaired 1 control characters"));
    let split = subkit()
        .args(["split", "-"])
        .write_stdin(repaired.stdout)
        .output()
        .unwrap();
    let text = String::from_utf8(split.stdout.clone()).unwrap();
    assert!(text.contains("Tu viens, mon cœur ?"));
    assert!(text.starts_with("1\n00:00:01,000 --> "));
    subkit()
        .args(["check", "--strict", "-"])
        .write_stdin(split.stdout)
        .assert()
        .success();
}

#[test]
fn in_place_rewrites_the_file_and_keeps_a_backup() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("film.fr.srt");
    fs::write(&path, DIALOGUE).unwrap();
    subkit()
        .arg("repair")
        .arg(&path)
        .arg("--in-place")
        .assert()
        .success();
    assert!(fs::read_to_string(&path).unwrap().contains("cœur"));
    let backup = folder.path().join("film.fr.srt.subkit-backup");
    assert_eq!(fs::read_to_string(&backup).unwrap(), DIALOGUE);
    subkit()
        .arg("repair")
        .arg(&path)
        .arg("--in-place")
        .assert()
        .code(2)
        .stderr(predicate::str::contains("already exists"));
}

#[test]
fn output_option_writes_a_file() {
    let folder = tempfile::tempdir().unwrap();
    let target = folder.path().join("out.srt");
    subkit()
        .args(["split", "-", "-o"])
        .arg(&target)
        .write_stdin(DIALOGUE)
        .assert()
        .success()
        .stdout("");
    assert!(
        fs::read_to_string(&target)
            .unwrap()
            .contains("3\n00:00:06,000")
    );
}

#[test]
fn shift_there_and_back_restores_the_normalized_file() {
    let there = subkit()
        .args(["shift", "-", "--by", "+2s"])
        .write_stdin(CLEAN)
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&there.stdout).contains("00:00:03,000 --> 00:00:05,000"));
    subkit()
        .args(["shift", "-", "--by", "-2s"])
        .write_stdin(there.stdout)
        .assert()
        .success()
        .stdout(CLEAN);
}

#[test]
fn shift_refuses_negative_times_unless_clamped() {
    subkit()
        .args(["shift", "-", "--by", "-1500ms"])
        .write_stdin(CLEAN)
        .assert()
        .code(2)
        .stderr(predicate::str::contains("cue 1 would start before"));
    subkit()
        .args(["shift", "-", "--by", "-1500ms", "--clamp"])
        .write_stdin(CLEAN)
        .assert()
        .success()
        .stdout(predicate::str::contains("00:00:00,000 --> 00:00:01,500"));
}

#[test]
fn stretch_needs_exactly_two_sync_points() {
    subkit()
        .args(["stretch", "-", "--map", "00:00:01,000=00:00:02,000"])
        .write_stdin(CLEAN)
        .assert()
        .code(2)
        .stderr(predicate::str::contains("exactly two"));
    subkit()
        .args(["stretch", "-", "--fps", "25:23.976"])
        .write_stdin(CLEAN)
        .assert()
        .success()
        .stdout(predicate::str::contains("00:00:01,043 --> 00:00:03,128"));
}

#[test]
fn reads_windows_1252_and_utf16_input() {
    let windows_1252: &[u8] = b"1\n00:00:01,000 --> 00:00:03,000\nL'\xe9t\xe9\n";
    subkit()
        .args(["repair", "-"])
        .write_stdin(windows_1252)
        .assert()
        .success()
        .stdout(predicate::str::contains("L'été"));
    let utf16: Vec<u8> = [0xff, 0xfe]
        .into_iter()
        .chain(CLEAN.encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    subkit()
        .args(["split", "-"])
        .write_stdin(utf16)
        .assert()
        .success()
        .stdout(CLEAN);
}

#[test]
fn a_bad_input_writes_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("broken.srt");
    let broken = "1\n00:00:0x,000 --> 00:00:02,000\nUn\n";
    fs::write(&path, broken).unwrap();
    let target = folder.path().join("out.srt");
    subkit()
        .arg("repair")
        .arg(&path)
        .arg("-o")
        .arg(&target)
        .assert()
        .code(2);
    subkit()
        .arg("repair")
        .arg(&path)
        .arg("--in-place")
        .assert()
        .code(2);
    assert!(!target.exists());
    assert!(!folder.path().join("broken.srt.subkit-backup").exists());
    assert_eq!(fs::read_to_string(&path).unwrap(), broken);
}

#[test]
fn repair_reports_every_kind_of_fix() {
    subkit()
        .args(["repair", "-"])
        .write_stdin("1\r\r\n00:00:01,000 --> 00:00:03,000\r\nMa s\u{e6}ur et c\u{9c}ur\r\n")
        .assert()
        .success()
        .stderr(predicate::str::contains(
            "repaired 1 control characters, 1 æ→œ, 1 stray carriage returns",
        ));
}

#[test]
fn shift_from_moves_only_later_cues() {
    subkit()
        .args(["shift", "-", "--by", "+1s", "--from", "00:00:06,000"])
        .write_stdin(DIALOGUE)
        .assert()
        .success()
        .stdout(predicate::str::contains("00:00:01,000 --> 00:00:05,000"))
        .stdout(predicate::str::contains("00:00:07,000 --> 00:00:09,000"));
}

#[test]
fn stretch_maps_through_two_sync_points() {
    subkit()
        .args([
            "stretch",
            "-",
            "--map",
            "00:00:01,000=00:00:02,000",
            "--map",
            "00:00:03,000=00:00:06,000",
        ])
        .write_stdin(CLEAN)
        .assert()
        .success()
        .stdout(predicate::str::contains("00:00:02,000 --> 00:00:06,000"));
}

#[test]
fn check_refuses_stdin_twice() {
    subkit()
        .args(["check", "-", "-"])
        .write_stdin(CLEAN)
        .assert()
        .code(2)
        .stderr(predicate::str::contains("only once"));
}

#[test]
fn in_place_on_stdin_is_a_usage_error() {
    subkit()
        .args(["repair", "-", "--in-place"])
        .write_stdin(CLEAN)
        .assert()
        .code(2);
}

#[test]
fn help_shows_examples() {
    for command in ["check", "repair", "split", "shift", "stretch"] {
        subkit()
            .args([command, "--help"])
            .assert()
            .success()
            .stdout(predicate::str::contains("Example"));
    }
}

/// Spec N1: a 2,000-cue file in under 50 ms per command, release build.
#[test]
#[ignore = "timing: run with `cargo test -p subkit --release -- --ignored`"]
fn processes_two_thousand_cues_quickly() {
    let mut large = String::new();
    for index in 0..2_000_u64 {
        let start = index * 3_000;
        writeln!(
            large,
            "{}\n{} --> {}\n- Une réplique assez longue, mon c\u{9c}ur ?\n- Oui.\n",
            index + 1,
            subkit::timestamp::Timestamp::from_millis(start),
            subkit::timestamp::Timestamp::from_millis(start + 2_500)
        )
        .unwrap();
    }
    let started = Instant::now();
    let decoded = subkit::decode::decode(large.as_bytes());
    let (repaired, _) = subkit::repair::repair(&decoded.text);
    let parsed = subkit::srt::parse(&repaired).unwrap();
    let split = subkit::split::split_cues(&parsed.cues);
    let report = subkit::check::check("large.srt", &decoded, &parsed);
    let written = subkit::srt::write(&split);
    let elapsed = started.elapsed();
    assert!(!written.is_empty() && report.cues == 2_000);
    assert!(elapsed < Duration::from_millis(50), "took {elapsed:?}");
}
