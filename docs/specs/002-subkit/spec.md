# 002 — subkit: subtitle checks and fixes (Rust CLI)

- Status: implemented (2026-12-18), verification passed on the library's 31 subtitles
- Tier: M (one crate, inline task list)
- Level: spec-first

## Problem and users

The user watches films in Kodi with French SRT subtitles, mostly fetched by
fetch-subs, sometimes found elsewhere. Damaged characters (`c ur` for
`cœur`), two speakers crammed into one cue, cues that flash too fast or
drift by a constant offset or a framerate ratio are fixed today by hand or
not at all. subkit is a fast, single-binary CLI that diagnoses and fixes
one SRT file at a time. It is also the user's first Rust project: the code
is a learning reference, so idiomatic structure matters as much as features.

## Goals

- Diagnose an SRT file (`check`) with a readable report and a JSON report.
- Fix it with composable commands: `repair`, `split`, `shift`, `stretch`.
- Never surprise: the input file changes only with `--in-place`, and then a
  backup is kept.

## Non-goals

- Formats other than SRT (ASS, VTT, MicroDVD); fetch-subs converts those.
- Synchronizing against the audio track (alass/ffsubsync do it).
- Replacing fetch-subs' Python repair/split code; possible later, as a
  separate decision record.
- Batch processing of a whole library in one call (the shell or film-watch
  loops over files).
- Translation, OCR, spell checking, GUI.

## Decisions (defaults chosen without an interview, revisit freely)

- D1 Reading-speed limit 17 characters per second, 42 characters per line,
  2 lines per cue, duration 833 ms to 7 s: the Netflix French timed-text
  guidelines, the strictest public French reference.
- D2 Same split algorithm as fetch-subs (spec 001 R34): one cue per speaker
  turn, 600 ms floor per turn, the rest shared by character count.
- D3 Output is UTF-8 without BOM, LF line endings, cues renumbered from 1.
- D4 The backup of `--in-place` is `<file>.subkit-backup` (not `.srt`, so
  Kodi does not list it as a subtitle); an existing backup is never
  overwritten.
- D5 Own SRT parser rather than a crate: the format is small, the crates
  are thinly maintained, and parsing is a good Rust exercise.

## Acceptance criteria

Reading and writing

- R1 The system shall read SRT in UTF-8 (with or without BOM), UTF-16 with
  BOM, and otherwise Windows-1252.
- R2 The parser shall accept CRLF/LF/CR line endings, `,` or `.` before
  milliseconds, missing or wrong cue numbers, and extra blank lines.
- R3 IF a timestamp line is malformed THEN the system shall fail with the
  line number and exit code 2, writing nothing.
- R4 Cues with no visible text shall be dropped, and `check` shall report
  them.
- R5 Every command that writes shall output to stdout by default, to
  `-o FILE` when given, or over the input with `--in-place` (D4); `-` as
  input reads stdin, so commands can be piped.
- R6 Writing shall be atomic (temporary file then rename) so a failure
  never leaves a half-written subtitle.

`repair`

- R7 `repair` shall map C1 control characters to their Windows-1252
  meaning (`U+009C` -> `œ`), leaving the five unassigned ones unchanged.
- R8 `repair` shall replace `æ`/`Æ` standing for `œ`/`Œ` (before `u`, or
  as `æil` at a word start).
- R9 `repair` shall remove stray carriage returns inside cue text.
- R10 `repair` shall print to stderr how many characters of each kind it
  fixed.

`check`

- R11 `check` shall report, per cue: reading speed above 17 cps, a line
  above 42 characters, more than 2 lines, duration below 833 ms or above
  7 s, end not after start, overlap with the next cue, cues out of order,
  and multi-speaker cues that `split` would change.
- R12 `check` shall report file-level findings: the source encoding when it
  is not UTF-8, repairable characters (R7, R8), and unrepairable damage
  (`U+FFFD`, UTF-8 read as Windows-1252 such as `Ã©`, `Å“`, `â€`).
- R13 Each finding shall have a severity: `error` (unreadable or broken
  timing, unrepairable damage), `warning` (readability limits), `info`.
- R14 `check` shall exit 0 when there is no error, 1 when there is at least
  one error, 2 when the file cannot be read; `--strict` also exits 1 on
  warnings.
- R15 `check --json` shall print one JSON document: an array with, per
  file, the summary and every finding (cue number, start time, rule id,
  severity, message).

`split`

- R16 `split` shall split a cue at each line opened by `-`, `–` or `—`;
  lines before the first dash form the first turn (D2).
- R17 IF a cue is shorter than 600 ms per turn THEN `split` shall keep it
  whole.
- R18 `split` shall keep formatting balanced: a tag (`<i>`, `<b>`, `<u>`,
  `<font …>`) open at the end of a piece is closed there and reopened at
  the start of the next piece.

`shift` and `stretch`

- R19 `shift --by <offset>` shall move every cue, the offset written as
  `+1.5s`, `-200ms`, or `-00:00:01,500`.
- R20 `shift --from <time>` shall move only the cues starting at or after
  that time.
- R21 IF a shift would make a time negative THEN the system shall fail
  naming the first cue concerned, unless `--clamp` is given.
- R22 `stretch --fps <from>:<to>` shall rescale every time by from/to
  (e.g. `25:23.976`).
- R23 `stretch --map <t1>=<t1'> --map <t2>=<t2'>` shall apply the linear
  map through two sync points (two cues the user timed by ear).

CLI

- R24 `subkit --help` and each subcommand's help shall show an example.
- R25 Errors shall be one line on stderr naming the file, no backtrace.

## Edge cases

Empty file or no cue (error, exit 2); a single cue; cues with only tags;
a dash used mid-line or for a negative number (`-5 degrés` at a line start
is a known false positive, accepted as in fetch-subs); italics spanning a
whole split cue; `--in-place` when the backup exists (refuse, exit 2);
stdin input with `--in-place` (usage error); times above 99 hours.

## Non-functional requirements

- N1 A 2,000-cue file is processed by any command in under 50 ms (release
  build), measured by a test-time benchmark.
- N2 One static `subkit.exe`, no runtime dependency, no network access.
- N3 Library code has no `unwrap`/`expect`/`panic!` on input data
  (clippy restriction lints, rules/rust/lint-strict.md); 80%+ line
  coverage.

## Interfaces

- Crate `crates/subkit`: library (public modules `timestamp`, `cue`,
  `srt`, `decode`, `repair`, `split`, `timing` with `shift`/`stretch`,
  `check`, `output`, plus `subkit::run` for the CLI) and a thin binary
  (`main.rs`, clap derive).
- Exit codes: 0 success, 1 findings (check only), 2 usage or input error.
- JSON report fields: `file`, `encoding`, `cues`, `findings[]` with
  `rule`, `severity`, `cue`, `start`, `message`.

## Tasks (test first, each closes with `cargo nextest run -p subkit`)

1. Workspace (`Cargo.toml`, lints, deny.toml, CI) and crate skeleton. R24
2. `Timestamp` parse/format, `Cue`, SRT parser and writer. R2, R3, R4, D3
3. Decoding. R1
4. `repair`. R7–R10
5. Output handling (stdout, `-o`, `--in-place`, atomic write). R5, R6, D4
6. `split` with balanced tags. R16–R18
7. `shift`, `stretch`. R19–R23
8. `check`, text and JSON reports, exit codes. R11–R15
9. CLI polish, errors, help examples, benchmark. R24, R25, N1
10. README, docs, verification on real library subtitles (copies).

## End-to-end verification

On copies of the library's subtitles: `subkit check` on every file runs
without crash; `subkit repair` on the Mandy (2018) copy turns its seven C1
characters into `œ`; `subkit repair x.srt | subkit split - | subkit check -`
reports no multi-speaker cue left; `subkit shift --by +2s` then
`--by -2s` gives back the normalized input (D3) byte for byte.
