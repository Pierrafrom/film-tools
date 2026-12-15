# Setup

Windows first (the library lives on Windows); also runs on Linux.

## Prerequisites

| Tool             | Version checked                  | Install                                                                               |
| ---------------- | -------------------------------- | ------------------------------------------------------------------------------------- |
| Python           | 3.11+ (managed by uv)            | `winget install astral-sh.uv`                                                         |
| ffmpeg / ffprobe | 8.1                              | `winget install Gyan.FFmpeg`                                                          |
| alass            | 2.0.0 (GPL, external executable) | `alass-windows64.zip` from github.com/kaegi/alass releases, put `alass.exe` on `PATH` |
| organize-films   | sibling checkout                 | `../organize-films` (path dependency in `pyproject.toml`)                             |

## OpenSubtitles account

1. Create a free account on opensubtitles.com.
1. Create an API consumer (Profile → API consumers); do not enable
   `dev_mode` for real use.
1. Store the credentials as Windows **User** environment variables:

```powershell
[Environment]::SetEnvironmentVariable('OPENSUBTITLES_API_KEY', '<key>', 'User')
[Environment]::SetEnvironmentVariable('OPENSUBTITLES_USERNAME', '<user>', 'User')
[Environment]::SetEnvironmentVariable('OPENSUBTITLES_PASSWORD', '<password>', 'User')
```

Open a new terminal afterwards (an existing one does not see them). A free
logged-in account gets 20 downloads per day, reset at 23:59:59 UTC; a
consumer unused for 60 days is purged. See
[opensubtitles-api.md](opensubtitles-api.md).

## Install and check

```powershell
uv sync
uv run fetch-subs --help
uv run pytest                     # unit tests, coverage gate 80 %
uv run pytest -m integration tests/integration --no-cov   # real ffmpeg
uv run pytest -m live tests/live --no-cov                 # real API, no download
```

## Explorer menu (optional)

```powershell
pwsh -File scripts\explorer\Install-ExplorerMenu.ps1              # add
pwsh -File scripts\explorer\Install-ExplorerMenu.ps1 -Uninstall   # remove
```

Per-user registry keys only (`HKCU\Software\Classes\Directory\shell\FetchSubs`
and `Directory\Background\shell\FetchSubs`), no administrator rights. The
entry runs `scripts\explorer\Invoke-FetchSubs.ps1`, which reloads the
`OPENSUBTITLES_*` user variables and calls `uv run fetch-subs --folder`; it
needs `pwsh` and `uv` on `PATH`. Re-run the installer after moving the
repository.

## State directory

`%LOCALAPPDATA%\fetch-subs\` (`$XDG_STATE_HOME/fetch-subs` elsewhere):
`state.json`, `downloads/`, `originals/`, `reports/`, `logs/fetch-subs.jsonl`,
`upload/`, `run.lock`, `work/` (scratch files and the current film's cached speech track). Deleting it forgets attempts and kept downloads; the
library is unaffected.
