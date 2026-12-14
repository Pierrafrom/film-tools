"""Child process measuring one subtitle against a video with ffsubsync (ADR 0002).

Usage: ``python -m fetch_subs.sync_worker <video> <srt_in> <srt_out>``.
Prints exactly one JSON line on stdout::

    {"ok": bool, "offset_s": float | null, "scale": float | null, "error": str | null}

``offset_s`` is the shift ffsubsync applied (how far off the input was),
``scale`` the framerate factor; ``srt_out`` holds the corrected subtitle when
``ok`` is true. Running in its own process lets the parent kill it on timeout
and keeps ffsubsync's heavy imports out of the CLI.
"""

import json
import sys
from collections.abc import Sequence
from typing import Any


def measure(video: str, srt_in: str, srt_out: str) -> dict[str, Any]:
    """Run ffsubsync once and return the JSON-ready result."""
    # Imported here: numpy and the VAD models are only needed in this process.
    from ffsubsync.ffsubsync import make_parser, run

    args = make_parser().parse_args([video, "-i", srt_in, "-o", srt_out])
    result: dict[str, Any] = run(args)
    ok = bool(result.get("sync_was_successful")) and result.get("retval") == 0
    offset = result.get("offset_seconds")
    scale = result.get("framerate_scale_factor")
    return {
        "ok": ok and offset is not None,
        "offset_s": float(offset) if offset is not None else None,
        "scale": float(scale) if scale is not None else None,
        "error": None if ok else "ffsubsync could not align the subtitle",
    }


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
