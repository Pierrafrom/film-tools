# 005 — filmnfo: Kodi .nfo files from TMDB (Rust)

- Status: implemented (2026-12-18); verified except a live TMDB call (no key on the
  machine where it was built)
- Tier: M (one crate, inline task list)
- Level: spec-first

## Problem and users

Kodi guesses each film from its folder and file name; for ambiguous titles
(two films called *Drive*) it picks wrongly and the user fixes it by hand.
A `.nfo` next to the video that carries the TMDB and IMDb ids makes the match
exact and lets Kodi work offline. Of 46 films in the library, most have no
`.nfo` (the ones that do are scene-release text files, not Kodi XML).
filmnfo writes the missing ones from TMDB, after a preview.

## Goals

- Write a Kodi-format `.nfo` for every film that has none.
- Pick the right TMDB film without guessing: exact match automatically,
  otherwise ask.
- Be reachable from filmdash with one key.

## Non-goals

- Posters, fanart, trailers (a later extension reusing the same lookup).
- TV shows, music videos, editing or replacing an existing `.nfo`.
- Running unattended from film-watch.
- Scraping any source other than TMDB.

## Decisions (defaults chosen without an interview, revisit freely)

- D1 New crate `filmnfo` with one binary of the same name.
- D2 Source: TMDB API v3 over HTTPS (`ureq`, blocking). The key is read from
  the user environment variable `TMDB_API_KEY`: either a v3 API key (sent as
  `api_key`) or a v4 read access token (a long value containing dots, sent as
  a Bearer header). It is never printed, logged or written.
- D3 A film that already has any `.nfo` is skipped: filmnfo never overwrites
  or edits one (files are created with `create_new`). Kodi reads the IMDb
  URL of scene `.nfo` files by itself.
- D4 The file is named after the video (`<video stem>.nfo`), Kodi's first
  naming rule. A film folder with several videos is skipped with a message.
- D5 French metadata (`fr-FR`), with the plot and tagline taken from `en-US`
  when the French ones are empty. `--language` changes the first choice.
- D6 Nothing is written without a preview and a yes, unless `--yes`.
  Ambiguous matches are never resolved by `--yes`: they are skipped and
  counted.

## Acceptance criteria

Matching

- R1 For a film `Title (Year)`, filmnfo shall search TMDB by title and year (searching again without the year when
  that finds nothing, since the folder year can be one off) and accept a candidate automatically only if exactly one candidate has a
  release year within one year of the folder's and, when several do, exactly
  one of them has the same normalized title.
- R2 Otherwise it shall list up to five candidates (title, year, TMDB id,
  start of plot) and ask for a number or Enter to skip; with `--yes` or when
  input is not a terminal it shall skip the film and say which of the two reasons applied.

Output

- R3 The `.nfo` shall be UTF-8 XML with root `<movie>` and: `title`,
  `originaltitle`, `ratings` (themoviedb, max 10), `plot`, `tagline`,
  `runtime` (minutes), `premiered`, `genre`, `country`, `studio`,
  `director`, `credits` (writers), `uniqueid` for `tmdb` (default) and
  `imdb` when known, and up to 15 `actor` entries with name, role and order.
  Text shall be XML-escaped; absent fields shall be omitted, not empty.
- R4 filmnfo shall never overwrite an existing file; if the target appears
  between the preview and the write, it reports it and goes on.

Command line

- R5 `filmnfo [LIBRARY] [--film "Title (Year)"] [--dry-run] [--yes] [--language fr-FR] [--tmdb ID]`; `--tmdb`, only with `--film`,
  uses that TMDB id instead of searching, to settle an ambiguous film
  without a prompt; the library defaults to `$ORGANIZE_FILMS_LIBRARY`,
  then the current folder. Collection folders (`… (Collection)`) are
  entered like organize-films does.
- R6 It shall print one line per film (`write`, `skip: has nfo`,
  `skip: ambiguous`, `skip: no match`, `error: …`) and a summary.
- R7 Exit code: 0 when every film was written or already had an `.nfo`; 1
  when at least one film was skipped (ambiguous, unmatched, declined at the
  prompt, no single video) or failed; 2
  for usage errors, an unreadable library, or a missing `TMDB_API_KEY`
  (with the sentence telling where to create one and how to set it).
- R8 `--dry-run` shall make no network call that writes anything (there is
  none) and no file: it shall still query TMDB so the preview is real.

Network

- R9 Each request shall time out after 15 s; HTTP 401 shall be reported as
  an invalid key, 429 as a rate limit (one retry after the delay TMDB
  gives, at most 10 s), other statuses by code.

filmdash

- R10 In filmdash, `n` on a film with no `.nfo` shall run
  `$FILMDASH_NFO <library> --film "Title (Year)"` (default `filmnfo`) in the console like
  `g`, then rescan; on a film that has one it shall say so (spec 004 R15).

## Verification

- Unit tests: matching rules, XML output and escaping, JSON parsing from
  fixtures, scanner on a temporary library, each request/response through a
  local TCP server standing in for TMDB.
- `cargo clippy -D warnings`, nextest, llvm-cov at 80 % or more on the
  logic, cargo deny, tests on Linux (WSL).
- Not verifiable here: a live call, since no TMDB key is set. One manual run
  by the user with `--dry-run` closes it.

## Tasks

1. `nfo` (XML writer), `tmdb` (client and trait), `matching`, `scan`.
1. `cli` with preview, prompt and summary; binary.
1. filmdash key `n`; docs; gates; review; merge.
