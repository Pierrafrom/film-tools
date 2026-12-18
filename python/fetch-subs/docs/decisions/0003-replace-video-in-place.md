# 0003 — Replace the video in place, without backup

- Status: accepted
- Date: 2026-12-14

## Context

Embedding a subtitle track rewrites the whole container. Keeping the
original video as a backup would double disk usage for the whole library
(multi-GB films). The sibling tool `organize-films` never overwrites
anything; this is a deliberate exception, decided by the user.

## Decision

- Mux into `<video stem>.fetch-subs.tmp.<ext>` in the same folder (same volume).
- Verify with ffprobe: duration within 1 s, every original stream present,
  plus the new `fre` subtitle stream.
- Replace with a single `os.replace` (atomic on one volume); never delete
  then rename.
- Free space is checked first (video size + 1 GiB).
- Leftover tmp files from a crash are listed in the next plan and deleted
  only on apply (R20).

## Consequences

- At every instant at least one complete, playable copy exists.
- A bad but verified mux (e.g. wrong subtitle chosen) is not undoable from
  a backup; the subtitle track can still be removed with a remux, and the
  `.srt` and originals remain available.
- This is the only code path in fetch-subs that overwrites a library file.
