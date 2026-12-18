# film-tools

[![CI Python](https://github.com/Pierrafrom/film-tools/actions/workflows/ci-python.yml/badge.svg)](https://github.com/Pierrafrom/film-tools/actions/workflows/ci-python.yml)
[![CI Rust](https://github.com/Pierrafrom/film-tools/actions/workflows/ci-rust.yml/badge.svg)](https://github.com/Pierrafrom/film-tools/actions/workflows/ci-rust.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
![Python 3.11+](https://img.shields.io/badge/python-3.11%2B-3776AB?logo=python&logoColor=white)
![Rust 2024](https://img.shields.io/badge/rust-2024-000000?logo=rust)
![Windows](https://img.shields.io/badge/platform-Windows-0078D4?logo=windows)

Personal tooling for a Kodi film library on Windows. A download lands in the
library, gets renamed into a clean `Title (Year)/` layout, receives a French
subtitle that is checked, synced and embedded, and you can browse the result
in a terminal dashboard. Six small tools, one repository.

## How the pieces fit

```text
 download finishes        film-watch              organize-films            fetch-subs
 ─────────────────►  waits until it is  ───►  renames into Title (Year)/ ───►  French subtitle:
 in the library       stable and unlocked      (Subs/, .nfo, Extras/)          search, sync, embed
                            │
                      Windows toast

 subkit   checks and repairs any .srt on its own (broken œ, one cue per speaker, timing)
 filmdash browses the result: sizes, codecs, subtitle state, and can run fetch-subs for a film
```

| Tool             | Language             | What it does                                                                                                | Docs                                                                             |
| ---------------- | -------------------- | ----------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------- |
| `organize-films` | Python (stdlib only) | Renames a library into a strict `Title (Year)/` layout, previewed before anything changes                   | [README](python/organize-films/README.md)                                        |
| `fetch-subs`     | Python               | Finds French subtitles on OpenSubtitles, fixes their sync, embeds them in the video, keeps the `.srt`       | [README](python/fetch-subs/README.md)                                            |
| `subkit`         | Rust                 | Checks and repairs `.srt` files: broken `œ`, two speakers in one cue, reading speed, shift, framerate drift | [README](crates/subkit/README.md), [spec](docs/specs/002-subkit/spec.md)         |
| `film-watch`     | Rust                 | Background watcher: organizes new downloads once they are finished, then notifies you                       | [README](crates/film-watch/README.md), [spec](docs/specs/003-film-watch/spec.md) |
| `filmnfo`        | Rust                 | Writes the missing Kodi `.nfo` files from TMDB (exact ids, no more wrong matches), after a preview          | [README](crates/filmnfo/README.md), [spec](docs/specs/005-filmnfo/spec.md)       |
| `filmdash`       | Rust                 | Terminal dashboard of the library (size, length, codec, French subtitle state) and `tree` size listing      | [README](crates/filmdash/README.md), [spec](docs/specs/004-filmdash/spec.md)     |

## Install

Windows 11. Prerequisites:

| Needed                                   | For                  | Install                                                                                            |
| ---------------------------------------- | -------------------- | -------------------------------------------------------------------------------------------------- |
| [uv](https://docs.astral.sh/uv/)         | Python tools         | `winget install astral-sh.uv`                                                                      |
| ffmpeg and ffprobe on `PATH`             | fetch-subs, filmdash | `winget install Gyan.FFmpeg`                                                                       |
| [alass](https://github.com/kaegi/alass)  | fetch-subs           | `alass.exe` from the releases page, on `PATH`                                                      |
| [rustup](https://rustup.rs/) (MSVC host) | Rust tools           | `winget install Rustlang.Rustup`                                                                   |
| OpenSubtitles account and API key        | fetch-subs           | [setup guide](python/fetch-subs/docs/setup.md#opensubtitles-account) (free tier: 20 downloads/day) |
| TMDB account and API key                 | filmnfo              | [filmnfo README](crates/filmnfo/README.md#one-time-setup-a-tmdb-key) (free)                        |

```powershell
git clone https://github.com/Pierrafrom/film-tools.git
cd film-tools

# Python tools (editable: a `git pull` updates them)
uv tool install --editable python/organize-films
uv tool install --editable python/fetch-subs

# Rust tools
cargo install --path crates/subkit
cargo install --path crates/film-watch
cargo install --path crates/filmdash
cargo install --path crates/filmnfo

# Point everything at your library, then open a new terminal
[Environment]::SetEnvironmentVariable("ORGANIZE_FILMS_LIBRARY", "D:\Films", "User")
```

## Use it

### Everyday: let it run by itself

```powershell
film-watch install     # start at every logon, and now
film-watch status      # is it running? last log lines
```

Drop a download into the library: after two quiet minutes with no file held
open (by the downloader or Kodi), it is organized and a Windows notification
tells you what happened. To fetch the French subtitle in the same go, make
organize-films run fetch-subs after each run:

```powershell
[Environment]::SetEnvironmentVariable("ORGANIZE_FILMS_AFTER_APPLY", "fetch-subs --yes", "User")
```

The OpenSubtitles credentials fetch-subs needs are described in its
[setup guide](python/fetch-subs/docs/setup.md).

### By hand

```powershell
organize-films --dry-run          # preview the renames, change nothing
organize-films                    # preview, then ask before applying
fetch-subs --dry-run              # which films would get a subtitle
fetch-subs --film "Mandy (2018)"  # one film
filmnfo --dry-run                 # preview the missing Kodi .nfo files (needs TMDB_API_KEY)
filmdash                          # browse: s sort, f filter, / search, t tree, g fetch-subs, q quit
filmdash tree --depth 1           # biggest entries, with a total (script friendly)
subkit check "Mandy (2018).fr.srt"                          # lint a subtitle
subkit repair film.srt | subkit split - -o film.fixed.srt   # fix characters, one cue per speaker
```

`filmdash` on a made-up library (sort, filter, search, size tree, then `c` on a
film with no French subtitle starts Claude on it):

![filmdash demo](docs/assets/filmdash.gif)

The GIF is generated from the real interface, not recorded by hand; see
[docs/demo](docs/demo/README.md) to rebuild it.

Every command has `--help` with examples; each tool README documents its
options, exit codes and edge cases.

## Layout

```text
film-tools/
├── python/organize-films/   # uv project, own pyproject.toml and uv.lock
├── python/fetch-subs/       # uv project, depends on ../organize-films
├── crates/                  # Rust tools, one Cargo workspace (root Cargo.toml)
│   └── subkit/  film-watch/  filmdash/  filmnfo/
├── docs/
│   ├── specs/               # one spec per Rust tool: requirements, decisions, verification
│   └── decisions/           # ADRs, e.g. why a monorepo
└── .github/workflows/       # ci-python.yml, ci-rust.yml
```

Each tool keeps its own README, `CLAUDE.md` and tests. Why one repository:
[docs/decisions/0001-monorepo.md](docs/decisions/0001-monorepo.md). The former
`organize-films` and `fetch-subs` repositories were merged here with their
history.

## Development

- Python gate, per package: `uv run ruff check . && uv run ruff format --check . && uv run mypy && uv run pytest`
- Rust gate, at the root: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo nextest run --workspace && cargo deny check`
- Hooks: `uvx pre-commit install` once at the root (one config for every tool).
- Git: `main` plus `feat/*`, `fix/*`, `docs/*` branches merged with `--no-ff`; Conventional Commits with the tool as scope (`feat(subkit): ...`).
- Tests never write into the real library (they copy samples to a temporary folder), and fetch-subs tests use recorded fixtures because the OpenSubtitles quota is scarce.

Contributions: see [CONTRIBUTING.md](CONTRIBUTING.md).

## License

MIT, see [LICENSE](LICENSE).
