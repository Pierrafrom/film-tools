# organize-films

[![Python](https://img.shields.io/badge/python-3.11%2B-blue)](https://www.python.org/)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20Linux%20%7C%20macOS-lightgrey)](https://github.com/Pierrafrom/film-tools)
[![Checks](https://img.shields.io/badge/ruff%20%7C%20mypy%20--strict%20%7C%20pytest-passing-brightgreen)](pyproject.toml)

Rename and organize a film library into a strict, Kodi-friendly layout —
`Title (Year)/Title (Year) [Quality].mkv` with subtitles under `Subs/`.
The plan is always previewed before anything moves. The only files ever
deleted are `.nfo` files already scraped into `Subs/`; everything else is
only moved or renamed.

```text
Films/
└── The Square (2013)/
    ├── The Square (2013) [1080p WEBRip x264 DD5.1].mkv
    ├── The Square (2013).nfo
    └── Subs/
        └── The Square (2013).fr.srt
```

Full rules (collections, extras, quality tokens, languages) in
[docs/naming-convention.md](docs/naming-convention.md).

## Install — once, callable from anywhere

Requires Python 3.11+ and [uv](https://docs.astral.sh/uv/). No runtime
dependency: the tool is pure standard library.

```bash
git clone https://github.com/Pierrafrom/film-tools.git
cd film-tools/python/organize-films
uv tool install --editable .
```

This puts two commands on your `PATH` — `organize-films` and the read-only
`show-films` (see [Listing a library](#listing-a-library-show-films)) (run
`uv tool update-shell` once if your shell does not see it yet). `--editable`
means a `git pull` in the clone updates the command with no reinstall.

From WSL, the same install works against the Windows clone:
`uv tool install --editable /mnt/c/Users/<you>/Code/.../organize-films`.

## Usage

```bash
organize-films "D:\Films"             # preview the plan, then ask before applying
organize-films "D:\Films" --dry-run   # preview only
organize-films "D:\Films" --yes       # apply without asking
organize-films "D:\Films" --verbose   # also echo parsing decisions on the console
```

Set `ORGANIZE_FILMS_LIBRARY` to your library path and a bare
`organize-films` is enough:

```powershell
# PowerShell (persist with [Environment]::SetEnvironmentVariable(..., "User"))
$Env:ORGANIZE_FILMS_LIBRARY = "D:\Films"
organize-films --dry-run
```

```fish
# Fish
set -Ux ORGANIZE_FILMS_LIBRARY /mnt/d/Films
organize-films --dry-run
```

Exit codes: `0` success or cancelled, `1` some operation failed on apply,
`2` usage error (no library, folder not found).

### Chaining another tool

Set `ORGANIZE_FILMS_AFTER_APPLY` to a command line and it runs after every
run that may have changed the library (applied, or already organized; never
after `--dry-run` or a cancel), with the library path appended as its last
argument. Its exit code is logged and never changes organize-films' own. For
example, to fetch French subtitles for new films with
fetch-subs:

```powershell
[Environment]::SetEnvironmentVariable("ORGANIZE_FILMS_AFTER_APPLY",
    "uv run --project C:\Code\fetch-subs fetch-subs --yes", "User")
```

### What the preview looks like

```text
Library: D:\Films
file  The.Fugitive.1993.2160p.UHD.Blu-ray.Remux-GROUP.mkv
  move    The.Fugitive.1993.2160p.UHD.Blu-ray.Remux-GROUP.mkv  ->  The Fugitive (1993)/The Fugitive (1993) [2160p UHD BluRay Remux].mkv
folder  The.Square.2013.1080p.WEBRip.x264-Absinth/
  rename  The.Square.2013.1080p.WEBRip.x264-Absinth/The.Square.2013.1080p.WEBRip.x264-Absinth.mkv  ->  The Square (2013) [1080p WEBRip x264].mkv
  rename  The.Square.2013.1080p.WEBRip.x264-Absinth  ->  The Square (2013)
folder  Stalker (1979)/
  rename  Stalker (1979)/Featurettes  ->  Extras
  delete  Stalker (1979)/Subs/scraped.nfo  (nfo scraped into Subs/ by an unreliable source)

Planned: 4 operation(s), 1 deletion(s), 0 still downloading, 0 skipped.
Apply 4 operation(s) and delete 1 file(s)? [y/N]
```

## Listing a library: `show-films`

Read-only: shows a folder with sizes, biggest first, and the total size of the
whole directory. Without `LIBRARY` it uses `ORGANIZE_FILMS_LIBRARY`, else the
current folder.

```bash
show-films "D:\Films"                      # ranked list of the direct entries
show-films "D:\Films" --tree               # full tree, sorted by size at every level
show-films "D:\Films" -t -d                # tree of folders only
show-films "D:\Films" -t --sizes folders   # sizes on folders, none on files
show-films "D:\Films" -L 2 -n 10           # the 10 biggest entries over 2 levels
show-films "D:\Films" -s date              # newest first
```

| Option                 | Effect                                                                   |
| ---------------------- | ------------------------------------------------------------------------ |
| `-t`, `--tree`         | hierarchy instead of a ranked list                                       |
| `-s`, `--sort`         | `size` (biggest first, default), `name` (A-Z), `date` (newest first)     |
| `-r`, `--reverse`      | flip the sort direction                                                  |
| `-d`, `--folders-only` | hide files                                                               |
| `--sizes`              | which entries get a size: `all` (default), `folders`, `files`, `none`    |
| `--no-date`            | hide the modification date                                               |
| `-b`, `--bytes`        | exact sizes in bytes                                                     |
| `-L`, `--depth N`      | levels shown (default: 1 for the list, unlimited for `--tree`)           |
| `-n`, `--top N`        | keep the N first entries (per folder with `--tree`, overall in the list) |

In list mode the ranking is global across the shown depth, so `-L 3 -n 10`
finds the ten biggest things anywhere in the first three levels. Symlinks and
junctions are never followed. A `Total:` line always closes the output.

## Logs

Every run appends a full DEBUG trace, one JSON object per line, to a
per-user file whose path is printed at the end:

| Platform      | Default location                                                                |
| ------------- | ------------------------------------------------------------------------------- |
| Windows       | `%LOCALAPPDATA%\organize-films\logs\organize.jsonl`                             |
| Linux / macOS | `$XDG_STATE_HOME/organize-films/organize.jsonl` (fallback `~/.local/state/...`) |

Override with `--log-file <path>`. Filter with `jq`:

```bash
jq 'select(.level == "ERROR" or .level == "WARNING")' organize.jsonl
```

## Development

```bash
uv sync                        # create .venv with dev tools
uv run pre-commit install      # ruff, ruff-format, mdformat, mypy before each commit
uv run pytest                  # tests + coverage (threshold 80 %)
uv run ruff check . && uv run ruff format --check . && uv run mypy
```

Run the CLI from the checkout without installing: `uv run organize-films <library> --dry-run`
or `uv run python -m organize_films <library> --dry-run`.

## Project structure

```text
src/organize_films/
├── cli.py              # organize-films: argparse, preview → confirm → apply
├── after_apply.py      # optional ORGANIZE_FILMS_AFTER_APPLY command
├── cli_common.py       # library lookup, console setup shared by both commands
├── show_cli.py         # show-films: argparse and output
├── filetree.py         # read-only size scan into immutable Node objects
├── tree_view.py        # tree / ranked-list rendering, sizes, sorting
├── logging_config.py   # console + JSONL file handlers, default log path
├── constants.py        # extensions, language codes, reserved folder names
├── quality.py          # quality token vocabulary, extract_quality()
├── naming.py           # FilmIdentity, parse_media_name(), parse_subtitle_language()
├── operations.py       # FileOperation / Deletion / Skip value objects, Plan
├── planner.py          # LibraryPlanner — read-only walk producing a Plan
└── executor.py         # PlanExecutor — the only module that writes to disk
tests/                  # pytest suite, parametrized over real release names
docs/
├── naming-convention.md
└── architecture.md
```

Design and decisions: [docs/architecture.md](docs/architecture.md).

## Git workflow

`main` holds releases only; work lands on `develop` through `feature/*`
and `fix/*` branches with [Conventional Commits](https://www.conventionalcommits.org/).

## License

[MIT](LICENSE)
