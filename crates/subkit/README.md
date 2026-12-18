# subkit

Check and fix SRT subtitles from the command line: damaged characters
(`c ur` for `cœur`), dialogue cues holding two speakers, reading-speed and
line limits, constant offsets and framerate drift. One static binary, no
network. Behavior is specified in
[docs/specs/002-subkit/spec.md](../../docs/specs/002-subkit/spec.md)
(requirement ids `R1`…`R25`).

## Install

From the repository root, with [rustup](https://rustup.rs/) installed:

```powershell
cargo install --path crates/subkit     # puts subkit.exe in ~/.cargo/bin
subkit --help
```

## Usage

```powershell
subkit check "Mandy (2018).fr.srt"            # report, exit 1 if there are errors
subkit check *.srt --json                       # one JSON array, one report per file
subkit repair film.srt --in-place               # fix characters, keep film.srt.subkit-backup
subkit repair film.srt | subkit split - -o film.fixed.srt
subkit shift film.srt --by +1.5s --in-place     # or -200ms, or -00:00:01,500
subkit shift film.srt --by -2s --from 00:42:10,000
subkit stretch film.srt --fps 25:23.976         # PAL speed-up undone
subkit stretch film.srt --map 00:01:00,000=00:01:02,000 --map 01:30:00,000=01:30:05,500
```

| Command   | What it does                                                                                                                                         |
| --------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| `check`   | Reports problems per cue and per file, with a severity (see below)                                                                                   |
| `repair`  | Maps C1 control characters to Windows-1252 (`U+009C` → `œ`), `æ` standing for `œ`, stray carriage returns                                            |
| `split`   | One cue per speaker turn (lines opened by `-`, `–`, `—`); 600 ms minimum per turn, the rest shared by character count; open tags closed and reopened |
| `shift`   | Constant offset, optionally only from a time; refuses negative times unless `--clamp`                                                                |
| `stretch` | Linear retiming: framerate ratio, or through two sync points timed by ear                                                                            |

Every fixing command reads any common encoding (UTF-8, UTF-16 with BOM,
Windows-1252) and writes UTF-8 SRT, LF line endings, cues renumbered. Output
goes to stdout unless `-o FILE` or `--in-place` is given; `-` reads stdin, so
commands chain with pipes. Writes are atomic, and `--in-place` refuses to run
if the backup already exists.

### `check` rules

| Rule id                                  | Severity | Limit                                                      |
| ---------------------------------------- | -------- | ---------------------------------------------------------- |
| `corrupted-characters`                   | error    | `U+FFFD`, or UTF-8 read as Windows-1252 (`Ã©`, `Å“`, `â€`) |
| `bad-timing`, `out-of-order`, `overlap`  | error    | end after start, cues in order, no overlap                 |
| `repairable-characters`                  | warning  | anything `subkit repair` would change                      |
| `reading-speed`                          | warning  | 17 characters per second                                   |
| `line-length`, `line-count`              | warning  | 42 characters per line, 2 lines                            |
| `too-short`, `too-long`                  | warning  | 833 ms to 7 s                                              |
| `encoding`, `empty-cue`, `multi-speaker` | info     | not UTF-8; blank cue dropped; `split` would apply          |

Limits follow the Netflix French timed-text guidelines, which are strict:
expect many `reading-speed` warnings on ordinary subtitles. Exit codes: 0 no
error, 1 errors (or warnings with `--strict`), 2 unreadable input or usage
error.

## Development

Run from the repository root:

```powershell
cargo fmt --all --check
cargo clippy -p subkit --all-targets -- -D warnings
cargo nextest run -p subkit
cargo llvm-cov nextest -p subkit                       # coverage, 80% minimum
cargo test -p subkit --release -- --ignored            # 2,000-cue timing test (spec N1)
```

Layout: the library holds every operation (`src/lib.rs` lists the modules:
`timestamp`, `cue`, `markup`, `srt`, `decode`, `repair`, `split`, `timing`,
`check`, `output`, `cli`); `src/main.rs` only calls `subkit::cli::run`.
Tests sit next to the code (`#[cfg(test)] mod tests`), CLI tests in
`tests/cli.rs`. Fixtures are synthetic: real subtitles are not committed.
