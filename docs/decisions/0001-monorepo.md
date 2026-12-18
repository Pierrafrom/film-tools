# 0001 — One repository for all film tools

- Status: accepted (2026-12-18)

## Context

organize-films and fetch-subs lived in two repositories, fetch-subs
depending on organize-films through a relative path (`../organize-films`).
Three Rust tools (subkit, film-watch, filmdash) were planned around the
same library, and film-watch orchestrates the two Python tools.

## Decision

One repository, `film-tools`, with `python/<tool>` uv projects and a single
Cargo workspace under `crates/`. Both previous repositories were imported
with `git subtree add` (full history kept) and archived with a pointer.

## Consequences

- A cross-tool change (a new CLI flag used by film-watch) is one commit.
- The path dependency keeps working unchanged (`../organize-films`).
- CI uses path filters so a change to one tool does not run the others.
- Each Python package keeps its own lock file: no uv workspace for now,
  as the two packages have different dependency policies (organize-films
  is stdlib only). Revisit if a third Python package appears.
