# 004 — filmdash: a terminal dashboard of the film library (Rust)

- Status: implemented (2026-12-18); verified on the real library except the
  interactive keys, covered by snapshot and key tests
- Tier: M (one crate, inline task list)
- Level: spec-first

## Problem and users

The user checks the library (`$ORGANIZE_FILMS_LIBRARY`) with `show-films`
(sizes only) and answers other questions by hand: which films lack French
subtitles, which have no `.nfo`, what resolution or codec a file is, whether
a film is there twice. filmdash shows all of it in one terminal table,
sortable and searchable, with the size tree of `show-films`, and runs
fetch-subs on a film from there. Once it works, `show-films` is removed
from organize-films. It is the user's third Rust project: a TUI, parallel
subprocesses, a cache, snapshot tests.

## Goals

- One screen answering "what is in my library and what is missing".
- Replace `show-films` (interactive tree plus a printable `tree` command).
- Start fetch-subs for the selected film without leaving the dashboard.

## Non-goals

- Changing the library itself (renaming, deleting): filmdash only reads;
  the one action that writes is fetch-subs, run as its own process.
- Online metadata (posters, ratings), or watching for changes live (rescan
  on demand).
- A mouse UI.

## Decisions (defaults chosen without an interview, revisit freely)

- D1 Media facts come from `ffprobe` on the video, in parallel (one worker
  per CPU, at most 8), cached in `%LOCALAPPDATA%\filmdash\probe-cache.json`
  keyed by path and validated by size and modification time.
- D2 French subtitle state, first match wins: original audio French (from
  fetch-subs' `original_language` override, else the first audio track) →
  `fr audio`; a French subtitle track in the file → `embedded`;
  `Subs/*.fr.srt` → `srt`; fetch-subs' last attempt rejected →
  `failed (<reason>)`; otherwise `missing`. Without probe data the checks
  that need it are skipped, and the result is `?` instead of `missing`
  unless the film has no video at all.
- D3 TUI with ratatui 0.30 + crossterm; `filmdash tree` prints the size
  tree for scripts, like `show-films --tree`.
- D4 fetch-subs is started with the command in `$FILMDASH_FETCH_SUBS`,
  default `fetch-subs`, plus `--film "Title (Year)"`; the variable is split
  on whitespace (a program on `PATH` plus simple flags). The dashboard
  leaves the alternate screen while it runs, so fetch-subs can ask for
  confirmation, drops keys typed meanwhile, then rescans the library (the
  probe cache makes that cheap).
- D5 ffprobe is killed after 60 s (as in fetch-subs); the selection follows
  its film through sorts, filters, searches and rescans; unorganized entries
  and unknown lengths always sort last; the library root is followed if it
  is a link or junction, nothing below it is.

## Acceptance criteria

Library

- R1 The system shall list every film folder `Title (Year)` at the root and
  inside `… (Collection)` folders, with its collection.
- R2 For each film it shall show: title, year, total folder size, video
  duration, resolution, video codec, French subtitle state (D2), whether a
  `.nfo` is present, and when the folder last changed.
- R3 It shall flag films with no video, more than one video, no `.nfo`, and
  duplicates (same title and year in two folders).
- R4 Entries at the root not in an organized form shall be listed as
  `not organized`.
- R5 Probing shall run in parallel and reuse cached results for unchanged
  files; a file ffprobe cannot read shall show `?` and never stop the
  dashboard; `--no-probe` shall skip ffprobe entirely.

Dashboard

- R6 The table shall be sortable by title, year, size, duration, and last
  change (`s` cycles the key, `r` reverses).
- R7 `/` shall filter by a case-insensitive substring of the title; `f`
  shall cycle the filters all → missing French subtitles → no `.nfo` →
  flagged → all.
- R8 A footer shall show the number of films shown, their total size, and
  the key help.
- R9 `t` shall switch to the size tree of the library (folders and files,
  biggest first, `s` sorts by size/name/date, `+`/`-` change the depth,
  `d` hides files) and back.
- R10 `o` shall open the selected film's folder in Explorer; `g` shall run
  fetch-subs for it (D4); `R` shall rescan the library.
- R13 `O` (either screen) shall run organize-films on the library outside
  the dashboard (it previews the renames and asks before applying), then
  rescan, so a film that just arrived is renamed without leaving filmdash.
  The command is `$FILMDASH_ORGANIZE` (default `organize-films`) with the
  library path appended.
- R15 `n` on a film whose folder has no `.nfo` shall run
  `$FILMDASH_NFO --film "Title (Year)"` (default `filmnfo`, spec 005) in the
  console like `g`, then rescan; on a film that has one, or on an
  unorganized entry, it shall say why nothing happened.
- R14 `c` on a film whose French subtitle state is `missing` or `failed`
  shall start an interactive Claude session on the `/subs` skill for that
  film (`$FILMDASH_CLAUDE`, default `claude`; working folder
  `$FILMDASH_CLAUDE_DIR` if set, e.g. the fetch-subs project), so Claude
  explains the failure and tries to fix it, asking before it changes
  anything; the dashboard comes back and rescans when the session ends.
  On any other line it shall say there is no failed search.

Printing

- R11 `filmdash tree [LIBRARY] [--depth N] [--sort size|name|date] [--folders-only] [--bytes]` shall print the tree with sizes and a
  `Total:` line, never following symlinks or junctions.
- R12 Exit codes: 0 success, 2 usage or environment error (library
  missing, terminal unavailable).

## Edge cases

An empty library; a film folder with no video (`no video` flag, no probe); a
locked video (ffprobe fails: `?`); a non-UTF-8 or very long title (cut in
the table); a terminal narrower than the columns (lower-priority columns
dropped); a corrupt cache file (ignored and rewritten); fetch-subs missing
(message in the footer, dashboard kept).

## Non-functional requirements

- N1 Opening on the 41-film library: under 1 s with a warm cache.
- N2 Read-only: filmdash never writes into the library (only its cache).
- N3 Same lint and coverage gates as the other crates (80%+ on the
  library code).

## Interfaces

- Crate `crates/filmdash`, binary `filmdash`.
- Library modules: `library` (scan into `Film` records), `size_tree`
  (size tree and its printing), `media` (ffprobe parsing, `Prober` trait,
  parallel probing, cache), `subtitles` (fetch-subs state and D2), `app`
  (state: sort, filter, search, selection, mode; key handling), `ui`
  (rendering), private `cli`.

## Tasks (test first, each closes with `cargo nextest run -p filmdash`)

1. Crate skeleton, CLI parsing. R11, R12
1. `library` scan on a temporary library. R1, R3, R4
1. `size_tree` and `filmdash tree`. R9 (model), R11
1. `media`: ffprobe JSON parsing, cache, parallel probing with a fake
   prober. R5
1. `subtitles`: state file and D2. R2
1. `app`: sort, filter, search, keys. R6, R7, R9, R10
1. `ui` with TestBackend snapshots (insta). R2, R8, R9
1. Event loop, actions (Explorer, fetch-subs, rescan). R10
1. README, docs; remove `show-films` from organize-films in its own
   commit (code, entry point, tests, docs).

## End-to-end verification

On the real library: `filmdash tree --depth 1` lists the 41 entries with a
total matching `show-films`; `filmdash` opens, shows every film with
duration and resolution, the French subtitle states match the fetch-subs
history (Mandy `embedded`, French films `fr audio`), a second start is under
1 s; sorting, filtering, the tree view and `o` work; `g` is tried on a film
with `--dry-run` set in `FILMDASH_FETCH_SUBS`.
