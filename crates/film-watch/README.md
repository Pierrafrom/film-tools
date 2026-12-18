# film-watch

Watches the film library and runs `organize-films --yes` once a new download
has stopped changing, then shows a Windows notification. organize-films
starts fetch-subs itself through `ORGANIZE_FILMS_AFTER_APPLY`, so a finished
download ends up renamed, filed and subtitled with no terminal opened.
Spec: [003-film-watch](../../docs/specs/003-film-watch/spec.md).

## Install

```powershell
cargo install --path crates/film-watch   # film-watch.exe and film-watch-service.exe
film-watch install                       # start at every logon, and now
film-watch status
```

Needs `organize-films` on `PATH` (`uv tool install --editable python/organize-films`)
and `ORGANIZE_FILMS_LIBRARY` set, or pass `--library`.

## How it decides

- A top-level entry of the library is *pending* when its name is not
  `Title (Year)` nor `… (Collection)`, and organize-films would not ignore it
  (hidden files, `Thumbs.db`, `desktop.ini`, …). Organized folders are never
  watched for work, so fetch-subs writing there triggers nothing.
- A pending entry is *ready* once no file under it has been created,
  modified or removed for the quiet period (default 2 min) and none is held
  open by another process (downloader, Kodi). A locked entry waits another
  quiet period, as long as needed.
- One `organize-films --yes <library>` run handles every ready entry; runs
  never overlap. An entry organize-films leaves in place (no year in the
  name) is not retried until something changes under it.
- Entries already pending at start are queued too.

## Usage

| Command                | Does                                                                     |
| ---------------------- | ------------------------------------------------------------------------ |
| `film-watch run`       | Watch in the foreground, logs on the console too (Ctrl+C to stop)        |
| `film-watch once`      | Organize the pending entries not locked now, then exit (no quiet period) |
| `film-watch install`   | Add the logon entry (user `Run` registry key, no admin) and start it     |
| `film-watch uninstall` | Remove the logon entry and stop the background watcher                   |
| `film-watch status`    | Logon entry, whether a watcher runs, last log lines                      |

Options of `run`, `once` and `install`: `--library PATH`, `--command CMD`
(default `organize-films`; `--yes <library>` is appended), `--dry-run` (log
and notify what would run), `--no-notify`; `run` and `install` also take
`--quiet-period` (`90s`, `2m`, `500ms`).

One watcher at a time: `run` exits with code 2 while the background watcher
runs; `once` works next to it. A run still going after 6 hours is killed. Exit codes: `0` success, `1` organize-films failed
(`once`), `2` usage or environment error (library missing, command not on
`PATH`, another watcher running).

Logs: JSON lines in `%LOCALAPPDATA%\film-watch\logs\film-watch.jsonl`, moved
to `.jsonl.old` past 10 MiB. Each run logs the entries, the exit code, the
duration and the last 20 lines of organize-films' output.

## Development

```bash
cargo nextest run -p film-watch
cargo clippy -p film-watch --all-targets -- -D warnings
cargo llvm-cov nextest -p film-watch
```

`src/service.rs` holds the logic with no threads or real time: tests drive it
with chosen instants and fake probe, organizer and notifier. `src/watcher.rs`
tests a real watcher on a temporary folder; `tests/cli.rs` runs the binary
with a fake organize command and its data folder in a temporary directory.
