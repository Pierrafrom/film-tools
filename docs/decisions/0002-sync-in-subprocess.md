# 0002 — ffsubsync in a worker subprocess, alass as an external binary

- Status: accepted
- Date: 2026-12-14

## Context

The sync check (spec R11-R13) must time out after 5 minutes per tool run (raised from 2 on 2026-12-14),
read the measured offset and framerate scale factor reliably, and fall
back to alass. ffsubsync reports its numbers through logging, not stdout,
and pulls heavy dependencies (numpy, VAD libraries). alass is GPL-3.0.

## Decision

- ffsubsync runs through its documented library entry point
  (`ffsubsync.run()`, whose return dict carries `offset_seconds`,
  `framerate_scale_factor`, `sync_was_successful`) inside
  `python -m fetch_subs.sync_worker`, a child process that prints one JSON
  line. The parent enforces the timeout by killing the child.
- Inside the worker, a low-quality result from ffsubsync's default voice
  detector (webrtc) is retried once with `--vad auditok` (added 2026-12-15:
  webrtc scored the documentary Dear Zachary negative, auditok aligned it).
  The JSON line names the detector used (`vad`). silero was rejected: it
  needs torch.
- ffsubsync is told the original version's audio stream (`--reference-stream`
  `a:N`; added 2026-12-15) instead of ffmpeg's default pick, which favours
  the stream with most channels, often a 5.1 dub. alass has no such option;
  its output is re-measured on the right stream anyway.
- The worker caches a video's speech track as `.npz` (ffsubsync's own
  serialized-speech format, accepted as a reference) under `work/speech/`,
  keyed by file name, size, mtime and audio stream; measurements a, b and c of every
  candidate then skip the audio decoding (added 2026-12-15: same offsets,
  61 s -> 35 s for two steps on a warm disk).
- alass is invoked as a separate executable (Windows release binary) with
  an argument list; it is never linked or vendored.
- Whatever tool corrected the file, the pass/fail verdict comes from a
  second ffsubsync measurement (R12), so alass's own output is not parsed.

## Consequences

- Hard timeouts and crash isolation without threads.
- No log scraping; a breaking change in `run()`'s return dict fails one
  adapter test.
- The GPL binary stays a separate program; fetch-subs keeps its own license.
- `alass` must be installed and on `PATH` (checked at startup, R24).
