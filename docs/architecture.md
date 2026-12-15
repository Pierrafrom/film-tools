# Architecture

`organize-films` is a small stdlib-only CLI built around one idea: **plan
first, apply second**. The whole library is read once into an immutable
list of operations; that list is either shown (dry run) or executed. See
[naming-convention.md](naming-convention.md) for *what* the plan enforces —
this file is about *how*.

## Pipeline

```mermaid
flowchart LR
    CLI[cli.main] --> Planner[LibraryPlanner.plan]
    Planner -->|reads disk| Plan[(Plan: operations + deletions + skips)]
    Planner --> Naming[naming.parse_media_name<br/>naming.parse_subtitle_language]
    Naming --> Quality[quality.extract_quality]
    Plan --> Report{--dry-run?}
    Report -->|yes| Done[report only]
    Report -->|no| Confirm{--yes or user says y?}
    Confirm -->|no| Cancel[cancelled]
    Confirm -->|yes| Executor[PlanExecutor.apply]
    Executor -->|moves / renames / deletes nfo in Subs| Disk[(library)]
    Executor --> Result[ExecutionResult]
```

## Modules

| Module              | Responsibility                                                                                                    | Touches disk?             |
| ------------------- | ----------------------------------------------------------------------------------------------------------------- | ------------------------- |
| `cli.py`            | `organize-films`: argument parsing, confirmation prompt, exit codes                                               | no                        |
| `after_apply.py`    | runs the optional `ORGANIZE_FILMS_AFTER_APPLY` command with the library path                                      | no (starts a process)     |
| `cli_common.py`     | library lookup (argument, `$ORGANIZE_FILMS_LIBRARY`, fallback) and console encoding, shared by both commands      | no                        |
| `show_cli.py`       | `show-films`: argument parsing and output                                                                         | no                        |
| `filetree.py`       | `scan()` and the immutable `Node` (cumulative size, counts, children); never follows links                        | reads only                |
| `tree_view.py`      | `TreeView` + `ViewOptions`: sorted tree or globally ranked list, size column rules, size formatting               | no                        |
| `logging_config.py` | console handler + JSONL file handler, default log path                                                            | writes the log only       |
| `constants.py`      | extensions, language codes and aliases, reserved folder names                                                     | no                        |
| `quality.py`        | quality token vocabulary and `extract_quality()`                                                                  | no                        |
| `naming.py`         | `FilmIdentity` (owns canonical names), `parse_media_name()`, `parse_subtitle_language()`                          | no                        |
| `operations.py`     | `FileOperation`, `Deletion`, `Skip`/`SkipReason`/`DeletionReason` value objects and the `Plan` that collects them | reads only (`exists()`)   |
| `locks.py`          | `is_locked_for_writing()`: detects a file another process still has open                                          | opens + closes only       |
| `planner.py`        | `LibraryPlanner`: walks the tree and fills a `Plan`                                                               | reads only                |
| `executor.py`       | `PlanExecutor`: applies a `Plan`, returns an `ExecutionResult`                                                    | **yes** — the only writer |

## Key decisions

### Plan/execute split instead of a `dry_run` flag

The first version threaded a `dry_run: bool` through every method and
mutated the tree while still iterating over a snapshot of it — a loose
file moved into a new folder was then re-visited as a "folder" and
produced a spurious error. Separating a read-only planner from a writer
removes both the flag and the stale-snapshot class of bugs: the dry run
*is* the planner's output, and the executor never has to re-decide anything.

### Bottom-up ordering, current paths

Inside a film folder, every operation is recorded **before** the folder's
own rename and refers to the folder's *current* path. No operation
therefore depends on a previous one having succeeded, and a failed folder
rename leaves the already-renamed contents perfectly valid where they are.
Loose files at the library root are handled before folders, so a stray
video can join an existing canonical folder instead of competing with it.

### Collisions are decided at plan time

`Plan.add()` claims each destination (case-insensitively on Windows,
including ancestor/descendant paths) and checks the disk. A second entry
aiming at a claimed or existing destination becomes a `Skip` visible in
the preview rather than an error discovered halfway through applying.
The executor re-checks `exists()` right before each move as a last guard.

### Never overwrite; delete only through one narrow, explicit path

`PlanExecutor` only calls `Path.rename` on a destination it has just
verified to be free, and creates parent folders on demand. It deliberately
avoids `shutil.move`: when a source is locked (a file still being
downloaded, for instance) `shutil.move` falls back to copy + delete, the
delete fails, and a multi-gigabyte duplicate is left behind — observed on
the very first real run. A rename is atomic on a single volume: it either
happens or it does not.

The only files ever removed are `.nfo` files already sitting in `Subs/`
(always scraped by an unreliable metadata source — see
[naming-convention.md](naming-convention.md)). This is modeled as its own
value object, `Deletion` (`path` + `DeletionReason`), never as a
`FileOperation` with no destination: a `Move` and a `Delete` are different
actions with different risk profiles, and collapsing them into one type
with an optional field would let a future change silently start deleting
things the "never overwrite" review above never anticipated. `Plan.delete()`
records it exactly like `Plan.add()` records a move — visible in the dry
run before it happens — and `PlanExecutor._apply_deletion()` is the only
method in the codebase that calls `Path.unlink()`.

### A file still downloading is a skip, not a failure

A multi-gigabyte video is often still being written by a download client
when the library is scanned. `locks.is_locked_for_writing()` probes this
*before* planning a move (open read-write, close immediately, no data
touched): if Windows refuses with `ERROR_SHARING_VIOLATION` (WinError 32),
the file becomes a `Skip(FILE_LOCKED)` instead of a planned operation, so
the dry run never promises a move that would fail. `PlanExecutor` applies
the same classification as a race-condition guard, for a file that starts
downloading again between planning and applying. Either way `FILE_LOCKED`
is logged at INFO and, unlike every other failure, never turns the CLI's
exit code to `1` — it is expected, and the next run picks the file up
automatically once it is free. A destination that already exists on disk
for another reason is still `DESTINATION_TAKEN`, reported and left alone
like any other real conflict.

### `show-films` is a second, independent read-only command

It shares the package (and its `uv tool install`) with `organize-films` but
nothing of the plan/execute pipeline: it only needs a size-aware picture of
the disk. `filetree.scan()` builds an immutable `Node` tree once, with
folder sizes computed bottom-up, and `TreeView` renders it. Scanning and
rendering are separate so every option (`--sort`, `--sizes`, `--depth`,
`--top`...) is a pure function of the tree, testable without a terminal.
Symlinks and Windows junctions are listed but never followed: a link to
another volume must not inflate the totals or loop forever. Like the rest of
the package it never writes, so it is safe to run on a library mid-download.

### Log location

The command is installed globally and run from anywhere, so the log
cannot live "next to the script". It goes to a per-user state directory
(`%LOCALAPPDATA%\organize-films\logs\` on Windows, `$XDG_STATE_HOME` or
`~/.local/state/organize-films/` elsewhere), printed at the end of each
run and overridable with `--log-file`. The file is JSONL (`ts, level, module, msg, ctx`) so a run can be filtered with `jq` without reading it
all; the console gets the human-readable `msg` only.

## Testing

`tests/test_naming.py` is parametrized over the real release names of the
library this tool was written for — it is the regression net for any
change to the parsing heuristics. `tests/conftest.py` provides
`build_library`, which materializes a fake tree from a list of relative
paths (trailing `/` = folder) so planner, executor and CLI tests run on a
real filesystem inside `tmp_path`.

```bash
uv run pytest            # full suite with coverage (threshold 80 %)
uv run pytest -k naming  # one area
```
