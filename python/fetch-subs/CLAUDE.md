# fetch-subs — project context

French subtitles for an organize-films library: OpenSubtitles REST search,
sync check (ffsubsync + alass), ffmpeg embed. Start with
[README](README.md), then [architecture](docs/architecture.md) and the
[spec](docs/specs/001-fetch-subs/spec.md) (requirement ids `R1`…`R35`).

## Rules specific to this project

- Windows first: run commands in PowerShell; the library is
  `C:\Users\pierr\Videos\Films`.
- Credentials are Windows User env vars `OPENSUBTITLES_API_KEY`,
  `OPENSUBTITLES_USERNAME`, `OPENSUBTITLES_PASSWORD`. Never print, log or
  store their values; load them into a process with
  `[Environment]::GetEnvironmentVariable($n, 'User')`.
- Downloads are a scarce daily quota (20/day): tests use recorded fixtures
  (`tests/fixtures/opensubtitles/`); `-m live` tests never download.
- The User-Agent must not contain "fetch" (gateway block): product name is
  `FilmSubs`. Query params are sent sorted, without default values.
- Only `FilmPipeline`, `SubtitleRefresher` and `Muxer` write in the
  library; the planners are read-only (tested).
- Debugging: `%LOCALAPPDATA%\fetch-subs\logs\fetch-subs.jsonl`, filter
  `"level":"ERROR"` and `sync measurement` lines first.
- Reuse organize-films (`naming`, `locks`, `constants`, `cli_common`,
  `logging_config`) as a dependency; `tests/test_organize_films_contract.py`
  pins what is used.
- Gates: `uv run ruff check . && uv run ruff format --check . && uv run mypy && uv run pytest`.
