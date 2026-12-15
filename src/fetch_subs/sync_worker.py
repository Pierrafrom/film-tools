"""Child process measuring one subtitle against a video with ffsubsync (ADR 0002).

Usage: ``python -m fetch_subs.sync_worker <video> <srt_in> <srt_out>``.
Prints exactly one JSON line on stdout::

    {"ok": bool, "offset_s": float | null, "scale": float | null,
     "error": str | null, "vad": "default" | "auditok"}

``offset_s`` is the shift ffsubsync applied (how far off the input was),
``scale`` the framerate factor; ``srt_out`` holds the corrected subtitle when
``ok`` is true. Running in its own process lets the parent kill it on timeout
and keeps ffsubsync's heavy imports out of the CLI.
"""

import json
import sys
from collections.abc import Callable, Sequence
from typing import Any

# webrtc (ffsubsync's default) rejects some documentaries with voice-over and
# music as low quality; auditok aligned them (Dear Zachary, 2026-12-14 run).
# silero would need torch, too heavy for this tool.
FALLBACK_VAD = "auditok"
DEFAULT_VAD_LABEL = "default"

FfsubsyncRunner = Callable[[list[str]], dict[str, Any]]


def run_ffsubsync(argv: list[str]) -> dict[str, Any]:
    """Run ffsubsync with command-line style ``argv`` and return its result dict."""
    # Imported here: numpy and the VAD models are only needed in this process.
    from ffsubsync.ffsubsync import make_parser, run

    result: dict[str, Any] = run(make_parser().parse_args(argv))
    return result


def measure(
    video: str, srt_in: str, srt_out: str, runner: FfsubsyncRunner = run_ffsubsync
) -> dict[str, Any]:
    """Align ``srt_in`` to ``video``, retrying with auditok if the default VAD fails.

    Args:
        video: Video whose audio is the timing reference.
        srt_in: Subtitle to measure.
        srt_out: Where ffsubsync writes the corrected subtitle.
        runner: ffsubsync entry point, injectable for tests.

    Returns:
        The JSON-ready payload described in the module docstring.
    """
    base_argv = [video, "-i", srt_in, "-o", srt_out]
    result, vad = runner(base_argv), DEFAULT_VAD_LABEL
    if not _succeeded(result):
        result, vad = runner([*base_argv, "--vad", FALLBACK_VAD]), FALLBACK_VAD
    ok = _succeeded(result)
    offset = result.get("offset_seconds")
    scale = result.get("framerate_scale_factor")
    return {
        "ok": ok,
        "offset_s": float(offset) if offset is not None else None,
        "scale": float(scale) if scale is not None else None,
        "error": None if ok else "ffsubsync could not align the subtitle",
        "vad": vad,
    }


def _succeeded(result: dict[str, Any]) -> bool:
    return (
        bool(result.get("sync_was_successful"))
        and result.get("retval") == 0
        and result.get("offset_seconds") is not None
    )


def main(argv: Sequence[str] | None = None) -> int:
    """Measure, print the JSON line, and exit 0 (errors are reported in JSON)."""
    video, srt_in, srt_out = argv if argv is not None else sys.argv[1:]
    try:
        payload = measure(video, srt_in, srt_out)
    except Exception as error:  # noqa: BLE001 — any failure must reach the parent as JSON
        payload = {"ok": False, "offset_s": None, "scale": None, "error": repr(error)}
    sys.stdout.write(json.dumps(payload) + "\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
