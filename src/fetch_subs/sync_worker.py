"""Child process measuring one subtitle against a video with ffsubsync (ADR 0002).

Usage::

    python -m fetch_subs.sync_worker <video> <srt_in> <srt_out>
        [--audio-stream N] [--speech-base PATH]

``--audio-stream`` picks the audio stream to align against (the original
version; ffmpeg's own choice otherwise). With ``--speech-base``, the video's
speech track is cached in ``<speech_base>.<vad>.npz`` and reused by later
measurements.
Prints exactly one JSON line on stdout::

    {"ok": bool, "offset_s": float | null, "scale": float | null,
     "error": str | null, "vad": "default" | "auditok"}

``offset_s`` is the shift ffsubsync applied (how far off the input was),
``scale`` the framerate factor; ``srt_out`` holds the corrected subtitle when
``ok`` is true. Running in its own process lets the parent kill it on timeout
and keeps ffsubsync's heavy imports out of the CLI.
"""

import argparse
import json
import sys
from collections.abc import Callable, Sequence
from pathlib import Path
from typing import Any

# webrtc (ffsubsync's default) rejects some documentaries with voice-over and
# music as low quality; auditok aligned them (Dear Zachary, 2026-12-14 run).
# silero would need torch, too heavy for this tool.
FALLBACK_VAD = "auditok"
DEFAULT_VAD_LABEL = "default"

FfsubsyncRunner = Callable[[list[str]], dict[str, Any]]
SpeechExtractor = Callable[[str, list[str], Path], None]


def run_ffsubsync(argv: list[str]) -> dict[str, Any]:
    """Run ffsubsync with command-line style ``argv`` and return its result dict."""
    # Imported here: numpy and the VAD models are only needed in this process.
    from ffsubsync.ffsubsync import make_parser, run

    result: dict[str, Any] = run(make_parser().parse_args(argv))
    return result


def extract_speech(video: str, vad_argv: list[str], target: Path) -> None:
    """Decode ``video``'s audio once and save its speech track to ``target`` (.npz).

    ffsubsync accepts the saved file as a reference, so later measurements of
    the same video skip the audio decoding that dominates their run time.
    """
    import numpy as np
    from ffsubsync.ffsubsync import make_parser, make_reference_pipe

    pipe = make_reference_pipe(make_parser().parse_args([video, *vad_argv]))
    pipe.fit(video)
    # numpy appends ".npz" to names without it, so the partial name keeps it.
    partial = target.with_name(f"{target.stem}.partial.npz")
    np.savez_compressed(partial, speech=pipe.transform(video))
    partial.replace(target)


def measure(
    video: str,
    srt_in: str,
    srt_out: str,
    runner: FfsubsyncRunner = run_ffsubsync,
    *,
    audio_stream: int | None = None,
    speech_base: str | None = None,
    extractor: SpeechExtractor = extract_speech,
) -> dict[str, Any]:
    """Align ``srt_in`` to ``video``, retrying with auditok if the default VAD fails.

    Args:
        video: Video whose audio is the timing reference.
        srt_in: Subtitle to measure.
        srt_out: Where ffsubsync writes the corrected subtitle.
        runner: ffsubsync entry point, injectable for tests.
        audio_stream: Position of the reference audio stream, or ``None``
            for ffmpeg's default choice.
        speech_base: Path prefix of this video's speech cache; each voice
            detector gets ``<speech_base>.<vad>.npz``. ``None`` disables it.
        extractor: Speech extraction, injectable for tests.

    Returns:
        The JSON-ready payload described in the module docstring.
    """
    stream_argv = (
        [] if audio_stream is None else ["--reference-stream", f"a:{audio_stream}"]
    )

    def align(vad: str, vad_argv: list[str]) -> dict[str, Any]:
        reference_argv = [*stream_argv, *vad_argv]
        reference, extra = video, reference_argv
        if speech_base is not None:
            cache = Path(f"{speech_base}.{vad}.npz")
            if not cache.is_file():
                extractor(video, reference_argv, cache)
            # The cached speech already encodes stream and detector.
            reference, extra = str(cache), []
        return runner([reference, "-i", srt_in, "-o", srt_out, *extra])

    result, vad = align(DEFAULT_VAD_LABEL, []), DEFAULT_VAD_LABEL
    if not _succeeded(result):
        result, vad = align(FALLBACK_VAD, ["--vad", FALLBACK_VAD]), FALLBACK_VAD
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
    parser = argparse.ArgumentParser(prog="fetch_subs.sync_worker")
    parser.add_argument("video")
    parser.add_argument("srt_in")
    parser.add_argument("srt_out")
    parser.add_argument("--audio-stream", type=int)
    parser.add_argument("--speech-base")
    args = parser.parse_args(argv)
    try:
        payload = measure(
            args.video,
            args.srt_in,
            args.srt_out,
            audio_stream=args.audio_stream,
            speech_base=args.speech_base,
        )
    except Exception as error:  # noqa: BLE001 — any failure must reach the parent as JSON
        payload = {"ok": False, "offset_s": None, "scale": None, "error": repr(error)}
    sys.stdout.write(json.dumps(payload) + "\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
