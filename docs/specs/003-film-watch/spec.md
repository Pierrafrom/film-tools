# 003 — film-watch: organize new downloads automatically (Rust)

- Status: implemented (2026-12-18), verification passed
- Tier: M (one crate, inline task list)
- Level: spec-first

## Problem and users

When a film finishes downloading into the library
(`C:\Users\pierr\Videos\Films`, `$ORGANIZE_FILMS_LIBRARY`), the user opens
a terminal and runs organize-films, which then runs fetch-subs through its
`ORGANIZE_FILMS_AFTER_APPLY` hook. film-watch runs in the background from
logon, notices a finished download, runs organize-films, and shows a
Windows notification with the outcome. It is the user's second Rust
project: filesystem events, concurrency, process management.

## Goals

- Start organize-films automatically, once, when a new download is ready.
- Never touch a file still being written (download or Kodi holding it).
- Tell the user what happened without opening a terminal.

## Non-goals

- Calling fetch-subs directly: organize-films' after-apply hook already
  does it (one source of truth for the chain).
- Organizing anything itself, or reading organize-films' internals.
- Downloads placed inside a `(Collection)` folder (rare; run
  organize-films by hand).
- A tray icon or GUI; running as a Windows service (needs admin).
- Other operating systems than Windows for `install` (the watcher itself
  is portable).

## Decisions (defaults chosen without an interview, revisit freely)

- D1 A top-level entry of the library is *pending* when its name is not
  in the organized form `Title (Year)` nor a `… (Collection)` folder, and
  it is not ignored by organize-films' rules (hidden, `Thumbs.db`,
  `desktop.ini`, `$RECYCLE.BIN`, `System Volume Information`).
- D2 A pending entry is *ready* after a quiet period with no filesystem
  event under it (default 2 min) and when none of its files is locked.
- D3 One run of `organize-films --yes <library>` handles every ready
  entry; runs never overlap; events caused while a run is in progress are
  ignored for organized folders (fetch-subs writes there).
- D4 Background start: a value under the user's `Run` registry key
  (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`) launching a
  windowless binary, `film-watch-service.exe`. Chosen over a Task Scheduler
  logon task, whose creation can require administrator rights.
- D5 Logs: JSON lines in `%LOCALAPPDATA%\film-watch\logs\film-watch.jsonl`
  (tracing JSON format), like the other tools' JSONL logs.
- D6 Only watchers take the single-instance lock: `once` works next to
  the background watcher (its main use). A starting watcher waits up to
  5 s for the lock, so `install` can replace a running one.
- D7 Events on an entry within 2 s of it being parked are echoes of the
  run (organize-films writing there, events delivered late) and do not
  unpark it (R8). A run is killed after 6 h (the fetch-subs hook can be
  long); children get no console window.

## Acceptance criteria

Detection

- R1 The system shall watch the library recursively and map every event
  to the top-level entry it concerns.
- R2 The system shall treat only pending entries (D1) as work; events in
  organized folders and collections shall be ignored.
- R3 WHEN `film-watch` starts, it shall also queue the pending entries
  already present (a download that finished while it was not running).
- R4 A pending entry shall become ready once the quiet period has passed
  since its last event and no file under it is locked by another process.
- R5 IF a file is still locked when the quiet period ends THEN the entry
  shall be checked again after another quiet period, without limit.

Running

- R6 WHEN at least one entry is ready, the system shall run the
  organize-films command with `--yes` and the library path, and wait for it.
- R7 Runs shall never overlap; entries becoming ready during a run are
  handled by the next run.
- R8 IF an entry is still pending after a run (organize-films skipped it,
  e.g. no year in the name) THEN it shall not be retried until a new event
  occurs under it, so a name organize-films cannot parse does not loop.
- R9 `--dry-run` shall log and notify what would run, without running it.

Reporting

- R10 After each run, the system shall show a Windows notification: the
  entries handled and the exit status (success, or failure with the exit
  code and where the logs are).
- R11 Every detection, readiness decision and run (command, duration, exit
  code, output tail) shall be logged as JSON lines (D5).

CLI

- R12 `film-watch run [--library P] [--quiet-period D] [--command C]
  [--dry-run]` shall watch in the foreground, logging also to the console;
  the library defaults to `$ORGANIZE_FILMS_LIBRARY`, the command to
  `organize-films`.
- R13 `film-watch once` shall handle the pending entries present now that
  are not locked, without waiting for a quiet period, then exit.
- R14 `film-watch install [same options]` shall create or replace the
  logon entry (D4) running `film-watch-service.exe` with those options and
  start it; `uninstall` shall delete it and stop the background watcher; `status` shall show whether the task exists,
  whether a watcher is running, and the last log lines.
- R15 Exit codes: 0 success, 1 organize-films failed (`once`), 2 usage or
  environment error (library missing, command not found).

## Edge cases

Library missing or renamed while watching (log error, notify once, exit 2);
an entry deleted before it is ready (drop it); a loose video file at the
root (pending like a folder); a burst of thousands of events while copying
(one timer per entry, not per event); organize-films not on `PATH`
(error at start, exit 2); a second `film-watch run` while one is running
(refuse, exit 2, via a lock file); events lost by the watcher (buffer
overflow, rescan flag) trigger a rescan that queues untracked entries only.

## Non-functional requirements

- N1 Idle CPU near zero (event-driven, no polling loop faster than 1 s).
- N2 No library write by film-watch itself; only organize-films writes.
- N3 Same lint and coverage gates as subkit (80%+ on the library code).

## Interfaces

- Crate `crates/film-watch`, binaries `film-watch` (console) and
  `film-watch-service` (windowless, same options as `run`).
- Library modules: `entry` (pending rules), `tracker` (quiet period,
  pure state taking the current instant), `probe` (lock check behind
  `LockProbe`), `runner` (organize-films process behind `Organizer`),
  `notifier` (toast behind `Notifier`), `service` (the logic tying them,
  no threads or real time), `watcher` (notify events into the service),
  `paths` (data folder, single-instance lock), `logging` (JSON lines),
  `autostart` (`Run` registry value), private `cli`. `--no-notify` turns
  notifications off (scripts, tests).

## Tasks (test first, each closes with `cargo nextest run -p film-watch`)

1. Crate skeleton, both binaries, CLI parsing. R12, R15
2. `entry`: pending rules from real library names. R2, D1
3. `tracker` with a fake clock and fake probe. R4, R5, R7, R8
4. `probe` (Windows share-mode open). R4
5. `runner` and `notifier` traits, process runner, toast. R6, R9, R10
6. `watcher` loop, startup scan, lock file. R1, R3, R11
7. `once`, `install`/`uninstall`/`status`. R13, R14
8. README, docs; verification below.

## End-to-end verification

In a temporary library: start `film-watch run --quiet-period 2s --command
<fake script>`, create `Some.Film.2001.1080p/` with a file, and check the
fake command runs once after about 2 s, not before, with `--yes <library>`;
keep a file open and check it waits. On the real library: `film-watch once
--dry-run` lists nothing (everything is organized); then `install`,
`status`, `uninstall` round-trip.
