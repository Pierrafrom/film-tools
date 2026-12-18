# Architecture

fetch-subs follows the plan/apply split of `organize-films`: a read-only
`Planner` decides what every film needs, the user sees the plan, then a
single writer, `FilmPipeline`, applies it film by film. Pure logic (decision
rules, ranking, sync verdict, status to exit code) lives in value objects
and functions tested without I/O; adapters wrap ffprobe, ffmpeg, ffsubsync,
alass and the OpenSubtitles REST API.

```mermaid
flowchart TD
    CLI["cli.main"] --> APP["app.open_session (login)"]
    APP --> PL["Planner.plan (read-only)"]
    PL --> LIB["library.scan_library"]
    PL --> PROBE["media.MediaProbe (ffprobe)"]
    PL --> DEC["decision.decide (rules 1-5)"]
    PL --> OS["OpenSubtitlesClient: quota, features, search"]
    PL --> RANK["ranking.rank_candidates"]
    PL --> PLAN[("Plan")]
    PLAN --> CONFIRM{"--dry-run / confirm"}
    CONFIRM -->|apply| PIPE["FilmPipeline.apply (per film)"]
    PIPE --> DL["OpenSubtitlesClient.download"]
    PIPE --> SUB["subtitle_file: decode, SDH ratio"]
    PIPE --> SYNC["SyncEngine: ffsubsync worker + alass"]
    PIPE --> MUX["Muxer: ffmpeg tmp + ffprobe verify + replace"]
    PIPE --> STATE[("StateStore: state.json, downloads, originals")]
    PIPE --> SRT["Subs/Title (Year).fr.srt"]
    PIPE --> REP["ReportWriter: console + latest.json"]
    REP --> SKILL["/subs skill"]
```

## Modules (`src/fetch_subs/`)

| Module                       | Role                                                                  |
| ---------------------------- | --------------------------------------------------------------------- |
| `cli.py`                     | argparse, plan display, confirmation, exit codes; `upload` subcommand |
| `app.py`                     | Composition root: wires the real adapters behind one login            |
| `config.py`                  | Env vars, `ffmpeg`/`ffprobe`/`alass` on `PATH`, state directory       |
| `logging_config.py`          | JSONL log (organize-films format) with secret redaction               |
| `library.py`                 | Canonical film folders, collections, leftovers, local `.fr.srt`       |
| `media.py`                   | `MediaProbe` (ffprobe) and the `MediaInfo` value objects              |
| `decision.py`                | Decision rules 1-5 of the spec                                        |
| `moviehash.py`, `nfo.py`     | OpenSubtitles hash; IMDb id from the `.nfo`                           |
| `opensubtitles.py`           | REST client: login, quota, features, search, download, retries        |
| `candidate.py`, `ranking.py` | Candidate facts, exclusions, film identity, ranking key               |
| `planner.py`                 | Read-only `Plan` (no download, no write)                              |
| `subtitle_file.py`           | Charset detection, SRT normalization, SDH and corruption ratios       |
| `text_repair.py`             | Repair `œ` stored as a C1 control or typed `æ`; detect lost text      |
| `cue_layout.py`              | Split a multi-speaker dialogue cue into one cue per speaker           |
| `sync.py`, `sync_worker.py`  | Three-step sync check; ffsubsync runs in a child process              |
| `mux.py`                     | ffmpeg stream copy into a temp file, ffprobe check, atomic replace    |
| `state.py`                   | `state.json`, kept downloads, preserved originals                     |
| `doctor.py`                  | `fetch-subs doctor`: one line per environment check                   |
| `run_lock.py`                | One writing run per state directory (OS lock on `run.lock`)           |
| `pipeline.py`                | Applies one film: sources in order, quota budget, embed, `.srt`       |
| `report.py`                  | Console summary, `reports/<ts>.json`, `latest.json`                   |
| `upload.py`                  | Export bundle for manual upload (REST upload unconfirmed)             |
| `refresh.py`                 | `fetch-subs refresh`: re-clean embedded subtitles, replace the track  |

`scripts/explorer/`: `Install-ExplorerMenu.ps1` (HKCU folder-menu entry)
and `Invoke-FetchSubs.ps1` (the entry's launcher, `fetch-subs --folder`).

## Safety properties

- The planner never downloads or writes; only login, quota and search calls
  happen before confirmation.
- A video is replaced only by a verified copy, with one same-volume
  `Path.replace` ([ADR 0003](decisions/0003-replace-video-in-place.md)).
- Nothing is embedded unless a sync measurement passed (|offset| ≤ 150 ms,
  no framerate scaling); a failure leaves the film untouched.
- Downloads are kept in the state directory and never fetched twice.
- `refresh` only replaces the single track this tool added (French,
  `Français`) and keeps the previous `Subs/` file in `originals/`.

## Known limit

The original language is read from audio track 1 (spec R4b). A file whose
track 1 is a dub (seen: `Disco Boy (2023)`, Turkish dub first) is judged on
that dub. `fetch-subs set-original --film "<film>" --language <code>` records the real original language in `state.json` (R4c); later runs use it.

Details: [spec](specs/001-fetch-subs/spec.md),
[plan](specs/001-fetch-subs/plan.md), [ADRs](decisions/).
