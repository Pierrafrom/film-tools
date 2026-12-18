# film-tools

Personal tooling for a Kodi film library on Windows: organize the files, fetch
French subtitles, and (in Rust) fix subtitles, watch downloads and browse the
library.

| Tool             | Language             | What it does                                                                       | Docs                                                                             |
| ---------------- | -------------------- | ---------------------------------------------------------------------------------- | -------------------------------------------------------------------------------- |
| `organize-films` | Python (stdlib only) | Renames a library into a strict `Title (Year)/` layout, previewed then applied     | [README](python/organize-films/README.md)                                        |
| `fetch-subs`     | Python               | Finds, syncs and embeds French subtitles (OpenSubtitles, ffsubsync, alass, ffmpeg) | [README](python/fetch-subs/README.md)                                            |
| `subkit`         | Rust                 | Subtitle checks and fixes: encoding repair, dialogue split, lint, shift, stretch   | [README](crates/subkit/README.md), [spec](docs/specs/002-subkit/spec.md)         |
| `film-watch`     | Rust                 | Watches the library and runs organize-films (then fetch-subs) on new downloads     | [README](crates/film-watch/README.md), [spec](docs/specs/003-film-watch/spec.md) |
| `filmdash`       | Rust                 | Terminal dashboard of the library (sizes, codecs, subtitle status)                 | planned                                                                          |

## Layout

```
film-tools/
├── python/organize-films/   # uv project, own pyproject.toml and uv.lock
├── python/fetch-subs/       # uv project, depends on ../organize-films
├── crates/                  # Rust tools, one Cargo workspace (root Cargo.toml)
├── docs/                    # cross-tool docs: specs, decisions
└── .github/workflows/       # ci-python.yml, ci-rust.yml
```

Each tool keeps its own README, CLAUDE.md and `docs/`. Why one repository:
[docs/decisions/0001-monorepo.md](docs/decisions/0001-monorepo.md).

## Quickstart

Prerequisites: Windows, [uv](https://docs.astral.sh/uv/), ffmpeg on `PATH`,
and for the Rust tools [rustup](https://rustup.rs/) (MSVC host).

```powershell
git clone https://github.com/Pierrafrom/film-tools.git
cd film-tools
uv tool install --editable python/organize-films   # organize-films, show-films
cd python/fetch-subs; uv sync; uv run fetch-subs --help
```

## Development

- Python gate, per package: `uv run ruff check . && uv run ruff format --check . && uv run mypy && uv run pytest`
- Rust gate, at the root: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo nextest run --workspace && cargo deny check`
- Hooks: `uvx pre-commit install` once at the root (one config for every tool).
- Git: `main` plus `feat/*`, `fix/*`, `docs/*` branches merged with `--no-ff`; Conventional Commits with the tool as scope (`feat(subkit): ...`).

## License

MIT, see [LICENSE](LICENSE).
