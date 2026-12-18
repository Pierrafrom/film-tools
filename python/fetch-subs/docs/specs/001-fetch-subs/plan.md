# Plan — fetch-subs

Spec: `docs/specs/001-fetch-subs/spec.md`. Decisions: `docs/decisions/0001`-`0003`.

## Approach

A uv-managed Python 3.11+ CLI, `src/` layout, same plan/execute split as
`organize-films`: a read-only `Planner` scans the library, probes videos and
searches OpenSubtitles, producing an immutable `Plan`; after confirmation a
`FilmPipeline` processes each planned film (lock re-check → local or
downloaded subtitle → sync → record pre-mux hash → mux → write `.srt` →
record state). Domain rules (decision table, ranking, SDH ratio, sync
verdict, status → exit code) are pure functions/value objects, tested
without I/O; every external system sits behind a small adapter class with a
`Protocol`, so the pipeline is tested with fakes.

Rejected alternative: **subliminal** for search/download (ADR 0001): its
own scoring and provider framework, no confirmed 2026 opensubtitles.com
provider, while quota control (R10), ranking (R6), persisted downloads
(R8-R9) and later upload (R27-R28) are ours anyway.

## Components and interfaces

Package `src/fetch_subs/`:

| Module | Responsibility | Public interface |
|---|---|---|
| `config.py` | Env vars, binary discovery (`ffmpeg`, `ffprobe`, `alass`), state dir (R24) | `Settings.from_environment() -> Settings`; raises `ConfigurationError` → exit 2 |
| `library.py` | Canonical film folders incl. collections, `Extras/` excluded, video count, tmp leftovers, local `.fr.srt` (R1, R2, R20) | `scan_library(root, film_filter) -> list[FilmFolder]` |
| `media.py` | ffprobe JSON → streams, languages, dispositions, duration; first audio language (R4b) | `MediaProbe.probe(video) -> MediaInfo` |
| `decision.py` | Rules 1-5; rule 4 yields `LOCAL_THEN_SOURCE` (R3) | `decide(media_info, is_locked, has_local_srt) -> Decision` |
| `nfo.py` | IMDb id from `Title (Year).nfo` (R4) | `read_imdb_id(nfo) -> ImdbId \| None` |
| `moviehash.py` | OpenSubtitles 64-bit hash + byte size (R5, R19b) | `compute_moviehash(video) -> MovieHash` |
| `opensubtitles.py` | REST client: login, `infos/user`, `subtitles`, `features`, `download`; API-side R5 filters (R5, R10, R24) | `OpenSubtitlesClient` (context manager) → `Quota`, `list[Candidate]`, `bytes` |
| `candidate.py` | Candidate facts, R5 exclusions (incl. forced), film identity by IMDb id | `Candidate` (frozen dataclass) |
| `ranking.py` | Pool, dedupe, post-filter R5 exclusions, drop tried ids, rank (R5, R6, R8) | `rank_candidates(candidates, quality_tokens, tried_ids) -> list[Candidate]` |
| `subtitle_file.py` | Decode (charset detection), convert to UTF-8 SRT, SDH ratio (R7) | `load_as_srt(raw) -> SrtDocument`, `hearing_impaired_ratio(doc) -> float` |
| `sync_worker.py` | Child process: `ffsubsync.run()` (auditok retry on low quality), prints one JSON line (ADR 0002) | `python -m fetch_subs.sync_worker <video> <srt_in> <srt_out>` |
| `sync.py` | Steps (a)/(b)/(c) of R11, 300 s per call, verdict (R11-R13) | `SyncEngine.check(video, srt) -> SyncVerdict` |
| `mux.py` | Disk check, ffmpeg mux to `*.fetch-subs.tmp.<ext>`, ffprobe verify, `os.replace` (R16-R18) | `Muxer.embed(video, srt) -> MuxOutcome` |
| `state.py` | `state.json` (attempts, pre-mux hash/size), downloads, originals; atomic writes, never overwrite (R9, R14, R19, R19b) | `StateStore` |
| `plan.py` | `FilmStatus`, `Reason` with the R22 status mapping, `FilmOutcome`, `RunReport` | immutable dataclasses / enums |
| `planner.py` | Read-only: scan, probe, decide, IMDb id, search, rank, quota forecast (R3, R4, R21); defines `FilmPlan`, `Plan` | `Planner.plan(library, film_filter, forced_candidate) -> Plan` |
| `pipeline.py` | The only writer: per-film apply loop (R8-R21c) | `FilmPipeline.apply(film_plan, budget) -> FilmOutcome` |
| `report.py` | Console + `reports/<ts>.json` + `latest.json`; `RunReport.exit_code` (R22, exit codes) | `ReportWriter.write(report, library=, quota_remaining=) -> Path` |
| `upload.py` | Selection (R26) and export bundle (R29); API upload added only once Q2 is confirmed | `UploadExporter.export(library, film_filter) -> list[Path]` |
| `logging_config.py` | JSONL file + console handlers under `<state>/logs/` (R23) | `configure_logging(log_file, console_level)` |
| `app.py` | Composition root: real adapters behind one login | `open_session(...)`, `open_exporter(settings)` |
| `cli.py` | argparse: main and `upload`, `--dry-run/--yes/--film/--candidate`, exit codes (R21, R21b) | `main(argv) -> int` |

Outside the package: `skills/subs/SKILL.md` (R25), linked into
`~/.claude/skills/subs`; `docs/architecture.md`, `docs/setup.md`, README.

Pinned interfaces:
- `SyncVerdict`: `passed: bool`; `kept: Literal["original","ffsubsync","alass"] | None`;
  `measurements: tuple[Measurement, ...]` (each: step, `offset_s: float | None`,
  `scale: float | None`, `error: str | None`); `output: Path | None` (the
  corrected file when `kept` is not `"original"`). `passed` iff the
  measurement of the kept file has `abs(offset_s) <= 0.150` and `scale == 1`
  (R12). If step (a) cannot measure at all, `passed=False` without calling
  alass (R12, no way to verify).
- Worker JSON line: `{"ok": bool, "offset_s": float, "scale": float, "error": str|null}`,
  from `run()`'s `offset_seconds`, `framerate_scale_factor`, `sync_was_successful`.
- `MuxOutcome`: `ok: bool`, `reason: MuxFailure | None` with
  `MuxFailure = DISK_SPACE | FFMPEG_ERROR | VERIFY_MISMATCH | REPLACE_ERROR`;
  `DISK_SPACE` maps to report reason `disk-space`, the others to `mux-failed`.
- `Candidate`: `file_id`, `moviehash_match`, `release`, `from_trusted`,
  `download_count`, `rating`, `uploader`, `hearing_impaired`,
  `machine_translated`, `ai_translated`.
- Ranking key: `(not moviehash_match, -matched_quality_tokens,
  not from_trusted, -download_count, -rating)`; quality tokens are those of
  the canonical video name (`FilmIdentity` naming, `organize_films.quality`).
- `RunReport.exit_code`: 2 is raised earlier (config/usage); 1 if any film
  is `failed`; else 0 (cancel, skips, `pending-*`, `locked`).

## Reuse

Editable path dependency `organize-films` (`[tool.uv.sources]`):
- `organize_films.naming.parse_media_name` + `ParsedMediaName.identity`,
  `FilmIdentity.folder_name()/subtitle_name()/nfo_name()` — R1, R4, R19.
- `organize_films.locks.is_locked_for_writing` — rule 1, R21c.
- `organize_films.constants`: `VIDEO_EXTENSIONS`, `SUBTITLES_DIRECTORY`,
  `EXTRAS_DIRECTORY_NAME`, `COLLECTION_SUFFIX` (compiled regex).
- `organize_films.cli_common.resolve_library(parser, given, fallback)`
  (reads `ORGANIZE_FILMS_LIBRARY`) and `make_stdout_unicode_safe`.
- `organize_films.logging_config.JsonlFormatter` — same JSONL schema;
  `configure_logging`/`default_log_path` are bound to the `organize_films`
  logger and app dir, so `fetch_subs.logging_config` re-implements those two
  small functions for its own logger and path.
- Tooling copied from `organize-films`: ruff/mypy/pytest blocks, pre-commit.

New runtime dependencies (installed 2026-12-14): `httpx` 0.29, `ffsubsync`
0.5.1 (heavy: numpy, webrtcvad — isolated in the worker), `pysubs2` 1.9,
`charset-normalizer` 3.5. External: `ffmpeg`/`ffprobe` 8.1, `alass` 2.0.0
(GPL-3.0, separate executable, installed in `~/.local/bin`).

## Data model

`<state>` = `%LOCALAPPDATA%\fetch-subs\`:
- `state.json`: `{"version": 1, "films": {"<Title (Year)>": {"attempts":
  [{"file_id", "uploader", "release", "outcome", "reason", "at"}],
  "pre_mux": {"moviehash", "size"} | null, "embedded": {"source":
  "<file_id>|local", "corrected": bool} | null, "original_language": str |
  null}}}` — temp file + `os.replace`.
- `downloads/<Title (Year)>/<file_id>.srt` — raw downloaded bytes (R9).
- `originals/<Title (Year)>/<file_id|local>[-<ts>].srt` (R14, R19).
- `reports/<ts>.json`, `reports/latest.json`; `logs/fetch-subs.jsonl`;
  `upload/<Title (Year)>/` (`.srt` + `info.json`); `run.lock` (R21d).
- `work/sync/` — one subtitle's intermediate files; `work/speech/<video stem>-<size>-<mtime_ns>-a<stream>.<vad>.npz` — the current film's speech track, decoded once and reused by every measurement (pruned when the next film starts).

## Risks and mitigations

- REST field names only seen through an unofficial wrapper (official docs
  unreachable on 2026-12-14) -> first task is a live spike (`-m live`)
  saving one real login/user/search/download exchange as fixtures; parsing
  is defensive, unknown shapes logged at WARNING.
- Auth header form (`Authorization: Bearer <token>` vs raw token) -> settled by the spike.
- ffsubsync numbers only in logs -> use `run()`'s return dict (ADR 0002).
- Hangs -> 300 s kill per call; at most 4 calls per subtitle.
- Multi-GB remux -> disk check, verification, single `os.replace` (ADR 0003).
- Coupling to `organize-films` -> only the names above; `tests/test_organize_films_contract.py`.
- Quota burn -> downloads persisted and never repeated (R9); `dev_mode` unused.

## Rule check

- Clean code / OOP: value objects (`MovieHash`, `ImdbId`, `Candidate`,
  `SyncVerdict`, `MuxOutcome`), adapters behind `Protocol`s, orchestration
  only in `FilmPipeline`; files under 300 lines, functions under 40.
- TDD; coverage ≥ 80 % (pytest-cov gate); adapters tested with
  `httpx.MockTransport` and recorded ffprobe/worker JSON; `-m integration`
  on a generated clip (ffmpeg `lavfi` tone + SRT, no copyrighted media);
  `-m live` for the API spike, never in the default run.
- `mypy --strict`, ruff zero warnings (with `S` bandit rules for subprocess).
- Secrets: env only; a test asserts password and token never reach the log.
- Subprocess: argument lists, no shell; downloaded files parsed as data.
- Docs in the same change: README, `docs/architecture.md`, `docs/setup.md`, project `CLAUDE.md`.
- Git: `main`/`develop`, `feature/*`, Conventional Commits.

## Requirement coverage

| Requirement | Covered by |
|---|---|
| R1 | `library.scan_library` / `test_library.py` |
| R2 | `library` video count (tmp excluded) / `test_library.py` |
| R3 | `decision.decide` + `pipeline` fall-through of rule 4 / `test_decision.py`, `test_pipeline.py` |
| R4 | `nfo.read_imdb_id`, `opensubtitles` features / `test_nfo.py`, `test_planner.py` |
| R4b | `media.MediaInfo.original_language` / `test_media.py` |
| R31 | `library.resolve_folder`, `cli --folder`, `scripts/explorer/*.ps1` / `test_library.py`, `test_cli.py` |
| R30 | `doctor.Doctor`, `cli` `doctor` / `test_doctor.py`, `test_cli.py` |
| R4c | `media.MediaInfo.original_audio_index` (sync reference), `state.StateStore.record_original_language`, `decision.decide(original_language=)`, `cli` `set-original` / `test_state.py`, `test_decision.py`, `test_planner.py`, `test_cli.py` |
| R5 | `opensubtitles` filters + `ranking` pooling and post-filter / `test_opensubtitles.py`, `test_ranking.py` |
| R6 | `ranking.rank_candidates` / `test_ranking.py` |
| R7 | `subtitle_file.hearing_impaired_ratio` / `test_subtitle_file.py` |
| R8 | `ranking` tried ids + `pipeline` cap of 3 / `test_pipeline.py` |
| R9 | `state.StateStore` downloads + reuse in `pipeline` / `test_state.py`, `test_pipeline.py` |
| R10 | `pipeline` quota gate, 406 handling / `test_pipeline.py` |
| R11 | `sync.SyncEngine` steps and timeouts / `test_sync.py` |
| R12 | `SyncVerdict.passed` / `test_sync.py` |
| R13 | `SyncVerdict.kept`/`output` / `test_sync.py` |
| R14 | `state` originals, no overwrite / `test_state.py` |
| R15 | `pipeline` sync-failed path / `test_pipeline.py` |
| R16 | `mux` ffmpeg arguments / `test_mux.py` |
| R17 | `mux` tmp, verify, `os.replace` / `test_mux.py`, integration |
| R18 | `mux` cleanup, `MuxFailure` / `test_mux.py` |
| R19 | `pipeline` write-after-mux, preserve differing local / `test_pipeline.py` |
| R19b | `pipeline` + `state.pre_mux` / `test_pipeline.py` |
| R20 | `library` lists tmp, `pipeline` deletes on apply / `test_pipeline.py` |
| R21 | `planner` read-only, quota display; `cli` flags / `test_planner.py`, `test_cli.py` |
| R21b | `planner`/`pipeline` `film_filter`, `forced_candidate` / `test_planner.py`, `test_pipeline.py` |
| R21c | `pipeline` lock re-check / `test_pipeline.py` |
| R22 | `plan` status mapping + `report` / `test_report.py` (incl. `latest.json` schema contract for R25) |
| R23 | `logging_config` / `test_logging.py` |
| R24 | `config.Settings`, secret redaction / `test_config.py`, `test_logging.py` |
| R25 | `skills/subs/SKILL.md` / manual check + `latest.json` contract test |
| R26 | `upload` selection from `state.json` / `test_upload.py` |
| R27 | Deferred (Q2): not implemented, no stub |
| R28 | Deferred (Q2): not implemented, no stub |
| R29 | `upload.UploadExporter` / `test_upload.py` |
| Exit codes | `RunReport.exit_code` / `test_report.py`, `test_cli.py` |
