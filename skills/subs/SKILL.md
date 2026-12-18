---
name: subs
description: Follow up on the last fetch-subs run — reads %LOCALAPPDATA%\fetch-subs\reports\latest.json, explains every failed or pending film with its tried candidates, proposes a fix, and runs the targeted fetch-subs command only after the user agrees. Use when the user invokes /subs, asks why a film got no French subtitle, or wants to retry films left pending by fetch-subs.
---

# /subs — follow-up of a fetch-subs run

Project: `C:\Users\pierr\Code\Scripts\Powershell\fetch-subs` (spec R25, see
`docs/specs/001-fetch-subs/spec.md`). Talk to the user in their language;
commands and file contents stay as they are.

## 1. Read the report

Read `%LOCALAPPDATA%\fetch-subs\reports\latest.json` (contract pinned by
`tests/test_report.py`):

```json
{"version": 1, "generated_at": "...", "library": "...", "quota_remaining": 3,
 "exit_code": 1, "counts": {"done": 0, "skipped": 0, "pending": 0, "failed": 0},
 "films": [{"film": "Title (Year)", "status": "failed", "reason": "sync-failed",
            "detail": "", "candidates": [{"file_id": 1, "uploader": "x",
            "rank": 1, "result": "sync-failed"}]}]}
```

If the file is missing, say no run happened yet and stop. Present only
`failed` and `pending` films, one short block each: reason, candidates tried
(file id, uploader, result), and the proposal below. Mention the report date.

## 2. Diagnose before proposing

For environment problems (login, missing tool, disk space, a run still in
progress), start with `uv run fetch-subs doctor`.

For a film that is not obvious, check, in this order:

1. The JSONL log, filtered: `Select-String '"film":"<Title (Year)>"' "$env:LOCALAPPDATA\fetch-subs\logs\fetch-subs.jsonl"`, then the `sync measurement` lines (offset and scale of each step).
1. The audio track order: `ffprobe -v error -select_streams a -show_entries stream=index:stream_tags=language,title -of csv=p=0 "<video>"`. The tool
   assumes track 1 is the original version; a dub in track 1 (seen:
   `Disco Boy (2023)`, Turkish dub first) makes the sync fail and can
   misjudge the original language. Fix: `uv run fetch-subs set-original --film "<film>" --language <code>`,
   then rerun the film (a French original is then skipped).

## 3. Proposals by reason

| Reason                      | Proposal                                                                                                                                                                                                                          |
| --------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `pending-quota`             | Retry after the daily reset (23:59:59 UTC): `fetch-subs --film "<film>"`                                                                                                                                                          |
| `pending-network`           | Retry now: `fetch-subs --film "<film>"`                                                                                                                                                                                           |
| `sync-failed`               | If track 1 is a dub, propose `fetch-subs set-original --film "<film>" --language <code>` with the film's real original language; otherwise show the remaining candidates with `fetch-subs --film "<film>" --dry-run` and offer `fetch-subs --film "<film>" --candidate <id>` |
| `no-usable-french`          | Only hearing-impaired, forced, machine-translated or badly encoded (`bad-encoding`) French exists: nothing automatic (translation is out of scope); say so                                                                                                        |
| `not-found`                 | No IMDb id: suggest an `.nfo` next to the video with `<uniqueid type="imdb">tt…</uniqueid>`, or checking the folder year                                                                                                          |
| `mux-failed` / `disk-space` | Check free space (video size + 1 GiB) and the ERROR lines of the log, then retry the film                                                                                                                                         |

## 4. Run only after agreement

Never run a command the user has not approved. Before running, make sure
the OpenSubtitles variables are in the process (they live at Windows User
scope):

```powershell
Set-Location C:\Users\pierr\Code\Scripts\Powershell\fetch-subs
foreach ($n in 'OPENSUBTITLES_API_KEY','OPENSUBTITLES_USERNAME','OPENSUBTITLES_PASSWORD') {
  Set-Item "Env:$n" ([Environment]::GetEnvironmentVariable($n, 'User')) }
uv run fetch-subs "C:\Users\pierr\Videos\Films" --film "<film>" --yes
```

Never print or log those values. A `--candidate` download counts toward the
daily quota (`quota_remaining`); say so before running it. After the run,
read `latest.json` again and report the new outcome of that film.
