# fetch-subs

Fetch the best French subtitle for each film of an
[organize-films](https://github.com/Pierrafrom/organize-films) library from OpenSubtitles.com, check and
fix its sync, embed it in the video, and keep the `.srt` in `Subs/`.

## Quickstart

```powershell
uv sync
uv run fetch-subs "C:\Users\pierr\Videos\Films" --dry-run   # plan only
uv run fetch-subs "C:\Users\pierr\Videos\Films"             # plan, confirm, apply
```

Requires `ffmpeg`, `ffprobe`, `alass` on `PATH` and the three
`OPENSUBTITLES_*` variables: see [setup](docs/setup.md).

## Usage

```text
fetch-subs [LIBRARY] [--dry-run] [--yes] [--film "Title (Year)"] [--candidate ID]
fetch-subs --folder FOLDER [--dry-run] [--yes]
fetch-subs upload [LIBRARY] [--film "Title (Year)"]
fetch-subs doctor [LIBRARY]
fetch-subs set-original [LIBRARY] --film "Title (Year)" --language CODE
fetch-subs refresh [LIBRARY] [--dry-run] [--yes] [--film "Title (Year)"]
```

- `LIBRARY` defaults to `$ORGANIZE_FILMS_LIBRARY`.
- Films are skipped when their original audio is French or a complete French
  track is already embedded; a local `Subs/Title (Year).fr.srt` is tried first.
- When audio track 1 is a dub, `set-original` records the real original
  language (e.g. `--language fre`); later runs use it instead of track 1,
  for the decision and as the audio the sync check listens to.
- `doctor` checks tools, credentials, library, disk space, lock and quota
  without changing anything; run it first when something looks wrong.
- One writing run at a time: a second one exits with code 2 (`--dry-run`
  is always allowed).
- At most 3 downloads per film per run, within the daily quota; the rest is
  reported `pending-quota` for the next day.
- Nothing is embedded unless the sync check passes; the video is replaced
  only by a verified copy.
- Subtitles are cleaned before use: `œ` lost by a bad charset conversion
  (players show "c ur") is restored, files with unrepairable characters are
  rejected (`bad-encoding`), and a two-speaker dialogue cue is split into
  one cue per speaker.
- `refresh` applies that cleaning to films embedded earlier: it replaces the
  `Français` track this tool added and rewrites `Subs/`, keeping the old
  file in `%LOCALAPPDATA%\fetch-subs\originals\`.
- Exit codes: 0 success or skips, 1 at least one film failed, 2 usage or
  environment error.
- `upload` exports subtitles this tool corrected (and embedded local ones) to
  `%LOCALAPPDATA%\fetch-subs\upload\` for manual upload.
- `--folder` takes any folder of the library: a film folder (or its `Subs/`)
  plans that film, the library or a collection plans all of it.
- Explorer: `scripts/explorer/Install-ExplorerMenu.ps1` adds *Search French
  subtitles (fetch-subs)* to the folder menu (Windows 11: *Show more options*);
  it shows the plan, asks before applying and keeps the window open.
  `-Uninstall` removes it.
- organize-films can start fetch-subs after each run through its
  `ORGANIZE_FILMS_AFTER_APPLY` variable: see [setup](docs/setup.md).
- After a run, the `/subs` Claude skill ([skills/subs](skills/subs/SKILL.md))
  explains failed and pending films and retries them on request.

## Docs

- [Setup](docs/setup.md) — prerequisites, API account, tests, state directory
- [Architecture](docs/architecture.md) — modules, pipeline, safety properties
- [Spec 001 — fetch, sync, embed, upload](docs/specs/001-fetch-subs/spec.md),
  its [plan](docs/specs/001-fetch-subs/plan.md) and
  [tasks](docs/specs/001-fetch-subs/tasks.md)
- [OpenSubtitles REST API — verified behavior](docs/opensubtitles-api.md)
- [Decisions (ADRs)](docs/decisions/)
