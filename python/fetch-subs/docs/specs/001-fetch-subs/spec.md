# fetch-subs — French subtitles fetched, synced and embedded

- Status: draft (revised after pre-review)
- Tier: L
- Level: spec-first
- Date: 2026-12-14

## Problem and users

Single user with a French-speaking film library organized by the sibling
project `organize-films` (measured 2026-12-14: 47 top-level folders including
collections, 51 `.mkv` and 2 `.mp4` counting collection members, 12 film
folders with an external `.srt`). No subtitle is guaranteed in sync or
embedded. Finding a good French subtitle, checking its timing and muxing it
is done by hand, film by film.

## Goals

- Every non-French film of the organized library has one complete,
  non-hearing-impaired French subtitle track embedded in the video and in
  sync; for every film this tool processes, the `.srt` is also kept in `Subs/`.
- Work within the OpenSubtitles free quota and resume across days without
  re-downloading anything already tried.
- Every film that cannot be resolved is reported with a reason, for manual
  handling through the `/subs` Claude skill.
- Give resynced or missing subtitles back to OpenSubtitles: a
  ready-to-upload export now, direct API upload with per-file confirmation
  once Q2 is confirmed.

## Non-goals

- Any language other than French; existing non-French subtitle files and
  tracks are never touched.
- Translating subtitles (Claude, OpenSubtitles AI, any machine translation);
  machine/AI-translated subtitles are never accepted.
- TV series, video re-encoding, MP4 → MKV conversion.
- Judging the content of an existing embedded track (no cue-count or
  quality heuristic on tracks already in the video).
- Non-canonical library layouts (run `organize-films` first).
- `Extras/` contents.
- A web UI, a daemon, or a scheduled task: the CLI is run by hand.
- VIP account, multiple accounts or API keys, or using the consumer's
  `dev_mode` quota for the real import.
- The legacy opensubtitles.org XML-RPC API; only the opensubtitles.com REST
  API (`api.opensubtitles.com/api/v1`) is used.

## Decision rules (per video, first match wins)

| # | Condition | Action |
|---|---|---|
| 1 | Video locked by another process | skip, `locked` |
| 2 | Original language of the film is French | skip, `original-french` (a forced FR track, if any, is enough) |
| 3 | Video has an embedded French subtitle track that is neither forced nor hearing-impaired | skip, `already-embedded` |
| 4 | `Subs/Title (Year).fr.srt` exists | planned as `local-then-source`: at apply time, sync-check it; if it passes, embed it (no download), else continue with rule 5 |
| 5 | Otherwise | source from OpenSubtitles |

Rules 1-3 and the presence of the local file are decided by the read-only
plan; the sync check of rule 4 runs only at apply time (it reads the audio
and takes minutes).

An embedded French track flagged forced or hearing-impaired (disposition or
track title) does not count under rule 3; it is kept and the new track is
added next to it.

## Acceptance criteria

Selection
- R1: The system shall process only film folders whose name is canonical:
  `parse_media_name(folder)` is not None and its
  `.identity.folder_name()` equals the folder name exactly, including
  film folders inside `(Collection)` folders, and report every other folder
  as `not-organized`.
- R2: WHEN a film folder contains several videos outside `Extras/` (a
  `*.fetch-subs.tmp.*` file is not a video) the system shall process none
  and report `multiple-videos`.
- R3: The system shall apply the decision rules above in order and record
  the matching rule's reason for every skipped video.
- R4: The system shall determine a film's IMDb id from the `imdb`
  unique id of `Title (Year).nfo` next to the video if present, else from
  an OpenSubtitles feature search by title (a movie of the same year, else
  one with exactly the same title at most 2 years away, since release and
  festival years differ); IF none is found THEN the film is `failed`,
  reason `not-found`.
- R4b: The system shall take a film's original language from the language
  tag of the video's first audio stream (in this library the original
  version is conventionally track 1); IF that tag is missing or `und` THEN
  the film is treated as not French and a WARNING is logged.
- R4c: WHERE an original language was recorded for a film with
  `fetch-subs set-original`, the system shall use it instead of R4b's audio
  track 1 (for files whose track 1 is a dub). The override is kept in the
  state directory and never written into the library.

Sourcing
- R5: The system shall search OpenSubtitles by moviehash, by IMDb id and by
  title and year, French only, excluding results flagged hearing-impaired,
  machine-translated, AI-translated or forced (`foreign_parts_only`, or a
  release name marked forced/forcé), keep only results attached to the
  film's IMDb id (title search returns other films and unattached files),
  and pool all results into one deduplicated candidate list per film.
- R6: The system shall rank candidates in strict lexicographic order:
  moviehash match, number of quality tokens of the local video name
  (`[1080p BluRay x264]`, the original release name being gone after
  `organize-films`) found in the candidate's release name, uploader flagged
  trusted by the API, download count, rating. The R5 exclusions are applied
  both as API filters and again on the results.
- R7: IF more than 10 % of a downloaded subtitle's cues contain a
  hearing-impaired marker (bracketed or parenthesized sound description,
  music note, leading `NAME:` speaker label) THEN the system shall reject it.
- R32: The system shall repair, in every subtitle it reads (local, kept or
  downloaded), the character damage seen on OpenSubtitles files: C1 control
  characters (U+0080-U+009F, a cp1252 file converted as Latin-1, so `œ`
  became U+009C) are mapped to their Windows-1252 character, and `æ`/`Æ`
  before `u` or in `æil` is replaced by `œ`/`Œ`. Spelled-out `oe` is
  valid French and left alone.
- R33: IF more than 1 % of a subtitle's cues still carry unrepairable
  damage (U+FFFD, an unassigned C1 control, UTF-8 read as cp1252 such as
  `Ã©`) THEN the system shall reject it as `bad-encoding`, which counts
  toward R8 and, like R7, toward `no-usable-french`.
- R34: The system shall embed (and write to `Subs/`) every multi-speaker
  cue as one cue per speaker: a line opened by `-`, `–` or `—` starts a
  turn, lines before the first dash form the first turn, the dash is
  removed and italics are carried over. Each turn gets 600 ms plus a share
  of the remaining duration proportional to its characters; a cue shorter
  than 600 ms per turn stays whole. The sync check (R11-R12) runs on the
  unsplit file. This departs from the French dash convention on purpose
  (user preference).
- R35: `fetch-subs refresh [LIBRARY] [--film] [--dry-run] [--yes]` shall,
  for every film whose embedding this tool recorded, clean its `Subs/`
  file again (R32, R34) and, when that changes it, replace the French track
  this tool added (French, titled `Français`; `title` tag in MKV, `name` in
  MP4) by the cleaned file, then rewrite `Subs/` and keep the previous file
  as `<state>/originals/<film>/pre-refresh.srt`. Nothing is written for a
  film with zero or several such tracks (`track-not-found`) or a locked
  video (`locked`); a failed replace leaves video and `Subs/` untouched.
  The list is shown and confirmed first, like a run; the run lock applies.
- R8: The system shall download at most 3 candidates per film per run and
  never a candidate id already rejected for that film in a previous run.
- R9: The system shall persist per film, in the state directory, every
  downloaded candidate id with its outcome (accepted / rejected + reason)
  and the downloaded bytes at `<state>/downloads/<Title (Year)>/<file id>.srt`;
  a downloaded file is never downloaded again, and an accepted but not yet
  embedded file is reused by the next run before any search.
- R10: The system shall treat the remaining-downloads value returned by the
  API as the only source of truth, check it before every download, and
  never exceed it; WHEN it reaches 0 the system shall stop downloading,
  still finish embedding films whose subtitle is already downloaded, and
  report the remaining films as `pending-quota`.

Sync
- R11: The sync check of one subtitle shall run, in order, stopping at the
  first pass: (a) an ffsubsync measurement of the subtitle as is; (b) IF (a)
  produced a correction, an ffsubsync measurement of that corrected file;
  (c) otherwise, or IF (b) fails, an alass correction followed by an
  ffsubsync measurement of alass's output. Each tool call is capped at
  5 min (2 min was too short for 8 GB DTS-HD files); a call that times out
  or errors counts as a failed step and is logged as a WARNING. Every
  ffsubsync measurement uses the original version's audio stream as its
  reference (audio track 1, or the first track in the R4c language). Each
  ffsubsync measurement uses its default voice detector first and, IF that
  one reports a low-quality alignment, retries once with `auditok`.
- R12: A subtitle passes WHEN one of the measurements above reports an
  absolute offset of at most 150 ms and no framerate scaling on the file
  that will be kept. IF ffsubsync cannot measure the film at all THEN the
  subtitle does not pass.
- R13: WHEN step (a) passes, the system shall keep the subtitle
  byte-for-byte unchanged; otherwise it shall keep the corrected file whose
  measurement passed.
- R14: WHEN a subtitle is corrected the system shall keep the uncorrected
  file at `<state>/originals/<Title (Year)>/<file id or "local">.srt`;
  IF a different file already exists at that path THEN the new one gets a
  timestamp suffix (nothing is ever overwritten); nothing is written inside
  the library.
- R15: IF no source passes the sync check THEN the system shall embed
  nothing, write no `.srt`, and report `sync-failed` with every candidate
  tried.

Embedding
- R16: The system shall add the subtitle as a new stream without
  re-encoding (`srt` in MKV, `mov_text` in MP4), language `fre`, title
  `Français`, default disposition on, and clear the default disposition of
  every other subtitle stream; all other streams and metadata are kept.
- R17: The system shall mux into `<video stem>.fetch-subs.tmp.<ext>` in the
  same folder, verify it with ffprobe (duration within 1 s of the original,
  every original stream present, plus the new `fre` stream), then replace
  the original with one atomic same-volume rename (`os.replace`); the
  original video is not kept. At no point may neither file exist.
- R18: IF muxing or verification fails THEN the system shall delete the
  temporary file, leave the original untouched, and report `mux-failed`.
- R19: The system shall write `Subs/Title (Year).fr.srt` only after R17
  succeeded, with exactly the bytes that were embedded; IF a file with
  different content already exists at that path THEN it is first preserved
  under `originals/` by the same rule as R14 (as `local`).
- R19b: Before muxing, the system shall record in the state file the
  moviehash and byte size of the video as it was before muxing (used by
  R26/R29, since muxing changes both).
- R20: The plan shall list every `*.fetch-subs.tmp.*` file left in a film
  folder by an interrupted run; the system shall delete them only on
  apply, never in `--dry-run`.

Run
- R21: The system shall build and display a plan before any download or
  write; `--dry-run` stops after the plan, `--yes` skips the confirmation.
  Before confirmation only login, quota and search calls may hit the
  network. The plan shows the remaining quota and marks the films beyond it
  as expected `pending-quota`.
- R21b: WHEN `--film "Title (Year)"` is given the system shall plan and
  apply that film only; WHEN `--candidate ID` is also given it shall skip
  search and ranking and download that file id even if previously
  rejected (it still counts toward the quota and still goes through the
  sync check, R11-R15).
- R21c: The system shall re-check the lock (rule 1) for each video
  immediately before processing it at apply time.
- R21d: IF another run already holds the state directory's run lock THEN a
  run that may write (not `--dry-run`) and `set-original` shall exit 2 with
  a message, changing nothing. The lock is released by the OS when its
  process ends, even when killed.
- R30: `fetch-subs doctor [LIBRARY]` shall check, each on one line:
  configuration (R24), library folder, free space for the largest video
  plus the mux margin, ffsubsync, `state.json`, the run lock (R21d) and
  the OpenSubtitles login with today's quota; it shall exit 0 when all
  pass, 2 otherwise, and change nothing.
- R31: `--folder FOLDER` shall replace `LIBRARY` and `--film`: a folder
  holding a video (or its `Subs/`) targets that film in the library above
  it (above its collection if any); any other folder is a library. A
  missing folder, or `--folder` with `LIBRARY` or `--film`, is a usage
  error (exit 2). An Explorer folder-menu entry (per-user, removable) runs
  it on the right-clicked folder with the usual plan and confirmation.
- R22: At the end of each run the system shall print a report (each film:
  `done`, `skipped`, `pending-*` or `failed`, with its reason; mapping:
  `skipped` = `locked`, `original-french`, `already-embedded`,
  `not-organized`, `multiple-videos`; `pending-*` = `pending-quota`,
  `pending-network`; `failed` = `not-found`, `no-usable-french`,
  `sync-failed`, `mux-failed`, `disk-space`) and write it
  as JSON to `<state>/reports/<timestamp>.json` and `<state>/reports/latest.json`.
- R23: The system shall log every decision as JSONL in the `organize-films`
  format (`ts, level, module, msg, ctx`) under `<state>/logs/`.
- R24: The system shall read credentials only from `OPENSUBTITLES_API_KEY`,
  `OPENSUBTITLES_USERNAME`, `OPENSUBTITLES_PASSWORD`, always log in (the
  free quota without login is 5/day), and never log the password or the
  token; IF a variable, `ffmpeg`, `ffprobe` or `alass` is missing THEN it
  shall exit with code 2 before any network call.
- R25: A `/subs` Claude skill shall read `latest.json`, present `failed`
  and `pending-*` films with their candidates and reasons, propose an
  action, and run the targeted CLI command only after the user agrees.

Upload (API upload gated on Q2; until then only R26 and R29 apply)
- R29: WHILE upload through the REST API is not available, the `upload`
  command shall export the files selected by R26, unfiltered (the official
  web uploader runs its own duplicate check), to
  `<state>/upload/<Title (Year)>/` with the pre-mux moviehash and byte size (R19b),
  IMDb id, release name and the original uploader (or "original author
  unknown"), ready for manual upload through the official web uploader.
- R26: The `upload` command shall offer two kinds of file: subtitles this
  tool corrected for the local video's moviehash, and local `.srt` files
  that OpenSubtitles does not have.
- R27: Before offering a file the system shall call the upload pre-check
  endpoint and drop the file if reported as already in the database.
- R28: The system shall upload each file only after an explicit per-file
  confirmation; the comment credits the uploader name of the source
  candidate (from R9's record) or states "original author unknown" for
  local files.

## Edge cases and failure modes

- Film found by hash but with no French result -> other search modes still pooled (R5).
- Only hearing-impaired or machine-translated French exists -> `failed`, reason `no-usable-french`.
- Downloaded file not SRT, or not UTF-8 -> converted to UTF-8 SRT; unparsable -> rejected, counts toward R8.
- HTTP 406 mid-run -> handled as R10; 429/5xx -> up to 3 retries with exponential backoff, then `pending-network`.
- Free disk below video size + 1 GiB -> `failed`, reason `disk-space`, checked before muxing.
- Video becomes locked between plan and apply -> skip, `locked`.
- Non-ASCII titles and paths -> passed to ffmpeg/ffprobe as argument lists, never through a shell.

## Non-functional requirements

- Quota: whatever the API reports (20 downloads per 24 h expected for a free logged-in account).
- API politeness: at most 5 requests/s; `User-Agent` = `FilmSubs v<package version>` (the API gateway blocks any User-Agent containing "fetch", verified 2026-12-14); query parameters sent sorted and lower-cased (unsorted ones are redirected).
- Sync: each tool call capped at 5 min (R11), at most 4 calls per subtitle.
- Mux: no re-encode; transient disk need = one extra copy of the video.
- Windows first (paths, cp1252 console, case-insensitive filesystem), like `organize-films`.
- Python 3.11+, uv-managed; runtime dependencies allowed.
- State directory `<state>` = `%LOCALAPPDATA%\fetch-subs\`.

## Contracts

- CLI:
  - `fetch-subs [LIBRARY] [--dry-run] [--yes] [--film "Title (Year)"] [--candidate ID]`
  - `fetch-subs upload [LIBRARY] [--film "Title (Year)"]`
  - `fetch-subs --folder FOLDER [--dry-run] [--yes]` (R31).
  - `fetch-subs doctor [LIBRARY]` (R30): read-only; exit 0 all checks pass, 2 otherwise.
  - `fetch-subs refresh [LIBRARY] [--film "Title (Year)"] [--dry-run] [--yes]` (R35): no login; exit 1 if a film failed (`track-not-found`, `disk-space`, `mux-failed`).
  - `fetch-subs set-original [LIBRARY] --film "Title (Year)" --language CODE` (R4c): no login; exit 2 if the film folder does not exist or CODE is not a 2-3 letter ISO 639 code.
  - `LIBRARY` defaults to `ORGANIZE_FILMS_LIBRARY`.
  - `--candidate` forces one OpenSubtitles file id for one `--film` (used by `/subs`).
  - Exit codes: 0 success, cancelled or skips only; 1 at least one `failed`; 2 usage or environment error. `locked` and `pending-*` never cause 1.
- Reused from `organize-films` (as a package dependency, not copied):
  `parse_media_name()` (returns `ParsedMediaName | None`) and
  `FilmIdentity.folder_name()` in `src/organize_films/naming.py`,
  `is_locked_for_writing()` in `src/organize_films/locks.py`; plan/execute
  split as in `docs/architecture.md`.
- OpenSubtitles REST: login, user info (remaining downloads), subtitle
  search, download link; upload guess / pre-check / commit. Errors: 401,
  406 quota, 409 duplicate, 429 rate limit.
- External binaries: `ffmpeg`/`ffprobe`, `alass`; Python dependency `ffsubsync`.
- `latest.json`: per film — identity, status, reason, candidates tried
  (file id, uploader, rank position, sync result).

## Open questions

- External dependency (tracked, not a spec ambiguity) Q2: Upload through the REST API in production.
  State checked 2026-12-14, re-checked 2026-12-15 (Uploader-PRO v1.13.3;
  REST uploader still v2.0.1, rb-dev test server only): the official REST
  docs page was unreachable;
  the official web uploader (`opensubtitles/OpenSubtitles-Uploader-PRO`,
  v1.13.0, 2026-12-12) still uploads through the first-party XML-RPC
  endpoint; the REST-based uploader (`opensubtitles-dev/opensubtitles-com-uploader`
  v2.0.1, 2026-11) targets a test server only. R27-R28 stay unimplemented
  until OpenSubtitles confirms REST upload for third parties; R29 covers
  the meantime.

Resolved: Q1 — R12's residual-offset rule alone and R7's 10 % are the
values to implement; the first real run on 5 films may adjust them, in
which case this spec is updated. Q3 — original language from audio track 1
(R4b), user decision.

## Verification

1. `uv run fetch-subs "C:\Users\pierr\Videos\Films" --dry-run`: every film
   listed with an action or a reason; no file modified, quota unchanged.
2. Real run with `--film` on 3 test films (one moviehash match, one with a
   local `.srt`, the `.mp4`): `ffprobe` shows a `fre` subtitle stream with
   default disposition (`subrip` in MKV, `mov_text` in MP4);
   `Subs/Title (Year).fr.srt` exists; `latest.json` lists the three as `done`.
3. Automated sync check: ffsubsync measurement of each embedded `fre`
   track against its video reports an absolute offset of at most 150 ms.
4. Second run on the same 3 films: all `already-embedded`, zero downloads.
5. Manual spot check in VLC at start, middle and end of each test film.
