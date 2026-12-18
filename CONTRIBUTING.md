# Contributing

Thanks for looking. This is a personal toolbox, but issues and pull requests
are welcome. For anything larger than a fix, open an issue first so we agree
on the approach.

## Set up

Prerequisites and install commands are in the [README](README.md#install).
For development you also need:

```powershell
uvx pre-commit install        # once, at the repository root
cargo install cargo-nextest cargo-deny cargo-llvm-cov
```

Tests never touch a real library (they copy samples to a temporary folder),
and fetch-subs tests use recorded fixtures: **never run a test that downloads
from OpenSubtitles**, the daily quota is 20.

## Where things live

| Path                                                 | What                                         |
| ---------------------------------------------------- | -------------------------------------------- |
| `python/organize-films`, `python/fetch-subs`         | uv projects, each with its own `uv.lock`     |
| `crates/subkit`, `film-watch`, `filmdash`, `filmnfo` | Rust crates in one Cargo workspace           |
| `docs/specs/NNN-name/spec.md`                        | Requirements (`R1`, `R2`…) of each Rust tool |
| `docs/decisions/`                                    | ADRs for hard-to-reverse choices             |

Each tool has its own `README.md` and `CLAUDE.md` with its constraints; read
them before changing it.

## Workflow

1. Branch from `main`: `feat/<topic>`, `fix/<topic>` or `docs/<topic>`.
1. Write the failing test first, then the code (TDD). Aim for 80 %+ coverage
   on logic.
1. If behavior or an interface changes, update the docs in the same change:
   the tool's README, its spec (a Rust tool's `Rxx` requirements) and
   docstrings. A stale doc is treated as a bug.
1. Run the gate for what you touched (below), then commit.
1. Open a pull request against `main`; CI must be green. Merges use
   `--no-ff`.

## Quality gate

Zero warnings, not just zero errors.

```powershell
# Python, inside python/<package>
uv run ruff check . ; uv run ruff format --check . ; uv run mypy ; uv run pytest

# Rust, at the root
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo nextest run --workspace
cargo deny check
```

The `pre-commit` hooks run ruff, mypy, mdformat, `cargo fmt` and clippy.
If mdformat rewrites a file, `git add` it again and recommit.

## Code conventions

- **English everywhere**: identifiers, comments, docs, commit messages.
- Python: strict typing (`mypy --strict`), Google-style docstrings, stdlib only
  in organize-films.
- Rust: edition 2024, the shared `[workspace.lints]` (clippy pedantic, no
  `unwrap`/`expect`/`print!` in library code, `unsafe` forbidden), rustdoc on
  every public item.
- One function, one job; no dead code; comment the *why*.
- Tools that delete or rename files must preview first and only act through
  the existing deletion/rename paths.
- Never commit secrets. OpenSubtitles credentials stay in Windows user
  environment variables.

## Commits

[Conventional Commits](https://www.conventionalcommits.org/) with the tool as
scope, one logical change per commit:

```text
feat(subkit): split cues holding two speakers
fix(film-watch): ignore echo events after a run
docs(filmdash): document the organize key
refactor(organize-films)!: remove show-films
```

Types: `feat`, `fix`, `refactor`, `test`, `docs`, `chore`, `perf`. Review your
full `git diff` first: no debug code, no leftover TODO.

## Demo GIF

If you change a filmdash screen, regenerate `docs/assets/filmdash.gif`, see
[docs/demo](docs/demo/README.md).
