# Tasks — fetch-subs

Spec: `docs/specs/001-fetch-subs/spec.md` · Plan: `docs/specs/001-fetch-subs/plan.md`

Order matters. `[P]` marks tasks that can run in parallel with the previous
one. Every task is test-first: write the listed tests, see them fail for
the expected reason, implement the minimum, refactor, then run the
verification command. One task = one commit (Conventional Commits) on a
`feature/*` branch off `develop`. Docs touched by a task are updated in the
same commit. Common gate after every task:
`uv run ruff check . && uv run ruff format --check . && uv run mypy`.

## Foundation

- [x] T0: Scaffold — pyproject (deps via `uv add`), ruff/mypy/pytest config, pre-commit, `.gitignore`, LICENSE, ADRs, `alass` installed
  - Verify: `uv sync && uv run python -c "import fetch_subs, organize_films, ffsubsync, httpx, pysubs2"` exits 0
- [x] T1: Live API spike — real login, `infos/user`, `subtitles` (moviehash + imdb_id), `features` and `download` recorded as scrubbed fixtures; findings in `docs/opensubtitles-api.md` (User-Agent without "fetch", Bearer token, sorted params, 20/day reset 23:59:59 UTC) (R5, R10, R24)
  - Files: `tests/fixtures/opensubtitles/*.json`, `docs/opensubtitles-api.md`
  - Verify: `rg -i "pedroafrom|eyJ" tests/fixtures` finds nothing; quota spent = 1. A `-m live` smoke test of the real client is added with T12.
- [x] T2: Project docs skeleton — project `CLAUDE.md`, `docs/architecture.md` (pipeline diagram, validated Mermaid), `docs/setup.md` (API key, env vars, alass), README quickstart
  - Verify: `uv run mdformat --check README.md CLAUDE.md docs/architecture.md docs/setup.md docs/decisions` passes
- [x] T3 [P]: Contract test on reused `organize-films` names (`parse_media_name`, `FilmIdentity.*`, `is_locked_for_writing`, constants, `resolve_library`, `make_stdout_unicode_safe`, `JsonlFormatter`)
  - Files: `tests/test_organize_films_contract.py`
  - Verify: `uv run pytest tests/test_organize_films_contract.py` passes

## Domain (pure, no I/O)

- [x] T4: `plan.py` — `FilmStatus`, `Reason` with the R22 mapping, `FilmPlan`, `Plan`; `RunReport.exit_code` rule (R22, exit codes)
  - Files: `src/fetch_subs/plan.py`, `tests/test_plan.py`
  - Verify: `uv run pytest tests/test_plan.py` passes
- [x] T5 [P]: `decision.decide` — rules 1-5 in order, forced/SDH tracks not counting, `LOCAL_THEN_SOURCE` (R3, R4b inputs)
  - Files: `src/fetch_subs/decision.py`, `tests/test_decision.py`
  - Depends on: T4
  - Verify: `uv run pytest tests/test_decision.py` passes (one test per rule + precedence)
- [x] T6 [P]: `moviehash.compute_moviehash` — OpenSubtitles algorithm, files smaller than 64 KiB, size returned (R5, R19b)
  - Files: `src/fetch_subs/moviehash.py`, `tests/test_moviehash.py`
  - Verify: `uv run pytest tests/test_moviehash.py` passes (generated files with hashes computed by an independent reference implementation in the test)
- [x] T7 [P]: `nfo.read_imdb_id` — `<uniqueid type="imdb">`, `<imdbid>`, bare `tt\d{7,}`; missing/garbage → None (R4)
  - Files: `src/fetch_subs/nfo.py`, `tests/test_nfo.py`
  - Verify: `uv run pytest tests/test_nfo.py` passes
- [x] T8 [P]: `subtitle_file` — charset detection, ASS/SSA/SRT → UTF-8 SRT, unparsable → error; `hearing_impaired_ratio` with the R7 markers (R7, edge case encodings)
  - Files: `src/fetch_subs/subtitle_file.py`, `tests/test_subtitle_file.py`, `tests/fixtures/subtitles/*`
  - Verify: `uv run pytest tests/test_subtitle_file.py` passes (cp1252, UTF-8 BOM, SDH 9 % kept / 11 % rejected)
- [x] T9: `ranking.rank_candidates` — pooling, dedupe by file id, post-filter of R5 exclusions, tried ids dropped, lexicographic key with quality tokens (R5, R6, R8)
  - Files: `src/fetch_subs/ranking.py`, `tests/test_ranking.py`
  - Depends on: T1 (Candidate fields)
  - Verify: `uv run pytest tests/test_ranking.py` passes

## Adapters

- [x] T10: `config.Settings.from_environment` — 3 env vars, `ffmpeg`/`ffprobe`/`alass` on PATH, state dir; missing → `ConfigurationError` (R24)
  - Files: `src/fetch_subs/config.py`, `tests/test_config.py`
  - Verify: `uv run pytest tests/test_config.py` passes
- [x] T11 [P]: `logging_config` — JSONL via reused `JsonlFormatter` under `<state>/logs/`; redaction test: password and token never in the file (R23, R24)
  - Files: `src/fetch_subs/logging_config.py`, `tests/test_logging.py`
  - Verify: `uv run pytest tests/test_logging.py` passes
- [x] T12: `opensubtitles.OpenSubtitlesClient` — login, quota, search with API filters, features, download; 401/406/429/5xx (3 retries, backoff), ≤ 5 req/s, `User-Agent` from package version (R4, R5, R10, R24, NFR)
  - Files: `src/fetch_subs/opensubtitles.py`, `tests/test_opensubtitles.py`, `tests/live/test_opensubtitles_live.py` (`-m live`, no download)
  - Depends on: T1, T10
  - Verify: `uv run pytest tests/test_opensubtitles.py` passes (httpx `MockTransport` on T1 fixtures)
- [x] T13 [P]: `media.MediaProbe` — parse ffprobe JSON: subtitle tracks (language, forced, hearing-impaired by disposition or title), first audio language, duration (R3, R4b)
  - Files: `src/fetch_subs/media.py`, `tests/test_media.py`, `tests/fixtures/ffprobe/*.json` (recorded from library videos, paths anonymized)
  - Verify: `uv run pytest tests/test_media.py` passes
- [x] T14: `state.StateStore` — attempts, downloads, originals with timestamp suffix (never overwrite), pre-mux hash/size, atomic JSON write (R9, R14, R19, R19b)
  - Files: `src/fetch_subs/state.py`, `tests/test_state.py`
  - Verify: `uv run pytest tests/test_state.py` passes
- [x] T15: `sync_worker` + `sync.SyncEngine` — steps (a)/(b)/(c), 120 s timeout per call, verdict rules (R11-R13)
  - Files: `src/fetch_subs/sync_worker.py`, `src/fetch_subs/sync.py`, `tests/test_sync.py`
  - Depends on: T10
  - Verify: `uv run pytest tests/test_sync.py` passes (fake runner: pass at a, pass at b, alass pass at c, ffsubsync unable → fail without alass, timeout)
- [x] T16: `mux.Muxer` — free space, ffmpeg args (`srt`/`mov_text`, `fre`, `Français`, default on, others' default cleared), ffprobe verification, `os.replace`, `MuxFailure` reasons, tmp cleanup (R16-R18)
  - Files: `src/fetch_subs/mux.py`, `tests/test_mux.py`
  - Depends on: T13
  - Verify: `uv run pytest tests/test_mux.py` passes
- [x] T17: Integration test on a generated clip — `ffmpeg -f lavfi` 60 s tone/voice-like signal MKV and MP4 + SRT shifted by 2 s: sync corrects, mux embeds, ffprobe shows `fre` default (R11-R17)
  - Files: `tests/integration/test_mux_integration.py` (mux round trip, MKV and MP4). A tone clip gives ffsubsync no speech, so the sync half was verified on real films: Collateral (-2.66 s corrected, re-measured 0.0 s) and a full apply on a copy of Dial M for Murder (embedded track re-measured 0.0 s, re-run idempotent)
  - Depends on: T15, T16
  - Verify: `uv run pytest -m integration tests/integration --no-cov` passes

## Application

- [x] T18: `library.scan_library` — canonical folders, collections, `Extras/` excluded, `multiple-videos`, tmp leftovers listed, local `.fr.srt`, `film_filter` (R1, R2, R20, R21b)
  - Files: `src/fetch_subs/library.py`, `tests/test_library.py`, `tests/conftest.py` (`build_library` like organize-films)
  - Depends on: T3
  - Verify: `uv run pytest tests/test_library.py` passes
- [x] T19: `planner.Planner.plan` — read-only (test asserts no write, no download call), probe + decide + IMDb id + search + rank, quota display and expected `pending-quota`, `--film`/`--candidate` (R3, R4, R21, R21b)
  - Files: `src/fetch_subs/planner.py`, `tests/test_planner.py`
  - Depends on: T5, T7, T9, T12, T13, T18
  - Verify: `uv run pytest tests/test_planner.py` passes
- [x] T20: `pipeline.FilmPipeline.apply` — lock re-check, rule 4 fall-through, downloads reused, cap 3, quota gate, SDH reject, sync, pre-mux record, mux, `.srt` written after mux, differing local preserved, tmp deletion, statuses (R3, R7-R10, R13-R15, R19-R21c)
  - Files: `src/fetch_subs/pipeline.py`, `tests/test_pipeline.py`
  - Depends on: T8, T14, T15, T16, T19
  - Verify: `uv run pytest tests/test_pipeline.py` passes (fakes for client, sync, muxer)
- [x] T21: `report.ReportWriter` — console summary, `reports/<ts>.json`, `latest.json`, schema contract test for `/subs` (R22, R25)
  - Files: `src/fetch_subs/report.py`, `tests/test_report.py`
  - Depends on: T4
  - Verify: `uv run pytest tests/test_report.py` passes
- [x] T22: `cli.main` — main command and `upload`, `--dry-run/--yes/--film/--candidate`, confirmation prompt, exit codes 0/1/2 (R21, R21b, R24, exit codes)
  - Files: `src/fetch_subs/cli.py`, `src/fetch_subs/__main__.py`, `tests/test_cli.py`
  - Depends on: T19, T20, T21
  - Verify: `uv run pytest tests/test_cli.py` passes; `uv run fetch-subs --help` exits 0
- [x] T23: `upload.UploadExporter` — selection of corrected and local files from `state.json`, unfiltered export with pre-mux hash/size, IMDb id, release, uploader or "original author unknown" (R26, R29)
  - Files: `src/fetch_subs/upload.py`, `tests/test_upload.py`
  - Depends on: T14, T22
  - Verify: `uv run pytest tests/test_upload.py` passes
- [x] T24: `/subs` skill — `skills/subs/SKILL.md` reading `latest.json`, proposing, running `fetch-subs --film … [--candidate …]` after approval; link into `~/.claude/skills/subs` (R25)
  - Verify: `Test-Path ~/.claude/skills/subs/SKILL.md` is True; frontmatter `name: subs` parses; manual dry run of the skill on a `latest.json` fixture
- [x] T25: Docs and coverage pass — README usage, `docs/architecture.md` final, `audit-docs` clean, coverage ≥ 80 %
  - Verify: `uv run pytest` passes with the coverage gate; `uv run pre-commit run --all-files` passes

## Follow-ups after the first real run (2026-12-14)

- [x] T26: Sync timeout 120 s → 300 s, failed measurements logged as WARNING (R11)
  - Verify: `uv run pytest tests/test_sync.py` passes
- [x] T27: auditok retry when ffsubsync's default VAD reports a low-quality alignment (R11)
  - Verify: `uv run pytest tests/test_sync_worker.py` passes
- [x] T28: `fetch-subs set-original` override of the original language (R4c)
  - Verify: `uv run pytest tests/test_state.py tests/test_decision.py tests/test_planner.py tests/test_cli.py` passes
- [x] T29: Speech-track cache (`work/speech/*.npz`) shared by all measurements of a film (run time)
  - Verify: `uv run pytest tests/test_sync.py tests/test_sync_worker.py` passes; real check on Santa Sangre gave the same offsets, 61 s -> 35 s
- [x] T33: `--folder` and the Explorer menu (R31)
  - Verify: `uv run pytest tests/test_library.py tests/test_cli.py` passes; `Invoke-FetchSubs.ps1 -DryRun -NoPause` on a film folder, a `Subs/` folder and the library plans 1, 1 and 46 films
- [x] T32: Sync measured on the original audio stream (`--reference-stream`, R11, R4c)
  - Verify: `uv run pytest tests/test_media.py tests/test_planner.py tests/test_pipeline.py tests/test_sync.py tests/test_sync_worker.py` passes
- [x] T31: `fetch-subs doctor` (R30)
  - Verify: `uv run pytest tests/test_doctor.py tests/test_cli.py` passes; `uv run fetch-subs doctor` on the real library: 7 OK
- [x] T30: Run lock (R21d)
  - Verify: `uv run pytest tests/test_run_lock.py tests/test_cli.py` passes

## Final verification

1. `uv run fetch-subs "C:\Users\pierr\Videos\Films" --dry-run` — every film listed with an action or reason; no file modified (compare `Get-ChildItem -Recurse | Get-FileHash` before/after on the test films); quota unchanged.
2. `uv run fetch-subs --film "<moviehash film>" --yes`, then the local-`.srt` film, then the `.mp4` film — `ffprobe` shows a `fre` subtitle stream with default disposition (`subrip` / `mov_text`); `Subs/Title (Year).fr.srt` exists; `latest.json` shows `done`.
3. `uv run python -m fetch_subs.sync_worker <video> <extracted fre track> <out>` on each — `abs(offset_s) <= 0.150`.
4. Re-run step 2 — all `already-embedded`, zero downloads.
5. Spot check in VLC at start, middle, end.
6. Not covered by a task: R27, R28 (deferred, Q2).
