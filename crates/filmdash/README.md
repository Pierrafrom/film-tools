# filmdash

A terminal dashboard of the film library: every film with its size, length,
resolution, codec, French subtitle state, `.nfo` and problems, sortable and
searchable, plus the size tree that `show-films` used to print. Read-only:
the one action that writes, fetch-subs, runs as its own process.
Spec: [004-filmdash](../../docs/specs/004-filmdash/spec.md).

## Install

```powershell
cargo install --path crates/filmdash
filmdash                       # $ORGANIZE_FILMS_LIBRARY, else the current folder
filmdash tree --depth 1        # the old `show-films`
```

Needs `ffprobe` on `PATH` for length, resolution, codec and embedded tracks
(`--no-probe` skips it). The first start probes every video in parallel;
results are cached in `%LOCALAPPDATA%\filmdash\probe-cache.json` and reused
while a file's size and date are unchanged.

## The table

| Column  | Source                                                                                                                 |
| ------- | ---------------------------------------------------------------------------------------------------------------------- |
| Size    | Whole film folder                                                                                                      |
| Length  | ffprobe, `2h01`                                                                                                        |
| Res     | From the video width: `2160p`, `1080p`, `720p`, else the height                                                        |
| FR subs | `fr audio` (original audio French) › `embedded` › `srt` (`Subs/*.fr.srt`) › `failed (reason)` (fetch-subs) › `missing` |
| Flags   | `no video`, `several videos`, `no nfo`, `duplicate` (same title and year twice), `not organized` (root entry)          |

The original language comes from fetch-subs' `set-original` override when
there is one, else from audio track 1. `?` means not probed.

## Keys

| Key             | Table                                                | Tree                          |
| --------------- | ---------------------------------------------------- | ----------------------------- |
| `↑` `↓` `j` `k` | Move (`PgUp` `PgDn` `Home` `End` too)                | Move                          |
| `s` / `r`       | Sort by title, year, size, length, changed / reverse | Sort by size, name, date      |
| `f`             | Filter: all, missing French subs, no nfo, flagged    |                               |
| `/`             | Search titles (`Enter` keeps, `Esc` clears)          |                               |
| `+` `-` `*` `d` |                                                      | Depth, all levels, hide files |
| `t`             | Tree view                                            | Back to the table             |
| `o`             | Open the folder in Explorer                          |                               |
| `g`             | Run fetch-subs for the film, then rescan             |                               |
| `R` / `q`       | Rescan / quit                                        | Rescan / quit                 |

`g` runs `$FILMDASH_FETCH_SUBS --film "Title (Year)"` (default `fetch-subs`)
outside the dashboard, so fetch-subs can ask before applying. From a clone:

```powershell
[Environment]::SetEnvironmentVariable("FILMDASH_FETCH_SUBS",
    "uv run --project C:\path\to\film-tools\python\fetch-subs fetch-subs", "User")
```

## `filmdash tree`

```text
filmdash tree [LIBRARY] [-L DEPTH] [-s size|name|date] [-d] [-b]
```

Sizes, dates and a `Total:` line, biggest first by default; `-d` hides files,
`-b` prints exact bytes. Links and junctions are listed, never followed.
Exit codes: `0` success, `2` usage or environment error.

## Development

```bash
cargo nextest run -p filmdash
cargo insta review          # after a deliberate UI change (cargo install cargo-insta)
cargo llvm-cov nextest -p filmdash
```

`app.rs` holds the state and keys with no terminal, `ui.rs` is tested with
`TestBackend` snapshots (`src/snapshots/`, dates masked), `media.rs` with a fake
prober, and `tests/cli.rs` runs the binary's `tree` command.
