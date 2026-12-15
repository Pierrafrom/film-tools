"""Sync check of one subtitle against a video's audio (spec R11-R13, ADR 0002).

Steps, stopping at the first pass:

(a) ffsubsync measures the subtitle as is; within tolerance -> keep it unchanged.
(b) if (a) produced a correction, ffsubsync measures the corrected file.
(c) otherwise, or if (b) fails, alass corrects the subtitle and ffsubsync
    measures alass's output.

If ffsubsync cannot measure the film at all in (a), nothing could verify an
alass result, so the subtitle fails.
"""

import json
import logging
import shutil
import subprocess
import sys
from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path
from typing import Literal

logger = logging.getLogger(__name__)

TOLERANCE_S = 0.150
SCALE_TOLERANCE = 1e-6
# 8 GB DTS-HD videos need ~90 s idle and more under load (2026-12-14 run).
CALL_TIMEOUT_S = 300.0
WORKER_MODULE = "fetch_subs.sync_worker"

Kept = Literal["original", "ffsubsync", "alass"]
ProcessRunner = Callable[[list[str], float], "subprocess.CompletedProcess[str]"]


def run_process(args: list[str], timeout: float) -> "subprocess.CompletedProcess[str]":
    """Run a tool with an argument list (never a shell); raise on timeout."""
    return subprocess.run(  # noqa: S603 — fixed executables, argument list, no shell
        args,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=timeout,
        check=False,
    )


@dataclass(frozen=True, slots=True)
class Measurement:
    """One ffsubsync measurement; ``error`` set when it could not measure."""

    step: Literal["a", "b", "c"]
    offset_s: float | None
    scale: float | None
    error: str | None

    @property
    def passes(self) -> bool:
        """Tell whether the measured file is in sync (spec R12)."""
        if self.offset_s is None or self.error is not None:
            return False
        scale_ok = self.scale is None or abs(self.scale - 1.0) <= SCALE_TOLERANCE
        return abs(self.offset_s) <= TOLERANCE_S and scale_ok


@dataclass(frozen=True, slots=True)
class SyncVerdict:
    """Outcome of the sync check of one subtitle."""

    passed: bool
    kept: Kept | None
    measurements: tuple[Measurement, ...]
    output: Path | None


@dataclass(frozen=True, slots=True)
class _Reference:
    """What every measurement of one check is aligned against."""

    video: Path
    audio_index: int
    speech: Path | None


class SyncEngine:
    """Run the three-step sync check with ffsubsync (worker) and alass."""

    def __init__(
        self,
        alass: Path,
        work_dir: Path,
        *,
        runner: ProcessRunner = run_process,
        python: str = sys.executable,
        timeout_s: float = CALL_TIMEOUT_S,
        speech_dir: Path | None = None,
    ) -> None:
        """Configure the engine.

        Args:
            alass: Path of the alass executable.
            work_dir: Scratch folder for intermediate subtitles.
            runner: Process runner, injectable for tests.
            python: Interpreter running the ffsubsync worker.
            timeout_s: Cap of each tool call (spec R11).
            speech_dir: Where the worker caches a video's speech track, so
                the audio is decoded once per video instead of once per
                measurement; ``None`` disables the cache.
        """
        self._alass = alass
        self._work = work_dir
        self._runner = runner
        self._python = python
        self._timeout = timeout_s
        self._speech_dir = speech_dir

    def check(self, video: Path, subtitle: Path, audio_index: int = 0) -> SyncVerdict:
        """Check ``subtitle`` against ``video`` and correct it if possible.

        Args:
            video: Video whose audio is the timing reference.
            subtitle: Subtitle to check.
            audio_index: Position, among the audio streams, of the track to
                measure against: the original version (R4b/R4c).
        """
        if self._work.exists():
            shutil.rmtree(self._work)
        self._work.mkdir(parents=True)
        reference = _Reference(
            video, audio_index, self._prepare_speech_cache(video, audio_index)
        )
        ffs_output = self._work / "ffsubsync.srt"
        first = self._measure("a", reference, subtitle, ffs_output)
        measurements = [first]
        if first.passes:
            return SyncVerdict(True, "original", tuple(measurements), None)
        if first.error is not None:
            return SyncVerdict(False, None, tuple(measurements), None)
        if ffs_output.exists():
            second = self._measure(
                "b", reference, ffs_output, self._work / "check-b.srt"
            )
            measurements.append(second)
            if second.passes:
                return SyncVerdict(True, "ffsubsync", tuple(measurements), ffs_output)
        alass_output = self._work / "alass.srt"
        if self._run_alass(video, subtitle, alass_output):
            third = self._measure(
                "c", reference, alass_output, self._work / "check-c.srt"
            )
            measurements.append(third)
            if third.passes:
                return SyncVerdict(True, "alass", tuple(measurements), alass_output)
        return SyncVerdict(False, None, tuple(measurements), None)

    def _measure(
        self,
        step: Literal["a", "b", "c"],
        reference: "_Reference",
        srt_in: Path,
        srt_out: Path,
    ) -> Measurement:
        video = reference.video
        args = [
            self._python,
            "-m",
            WORKER_MODULE,
            str(video),
            str(srt_in),
            str(srt_out),
            "--audio-stream",
            str(reference.audio_index),
        ]
        if reference.speech is not None:
            args += ["--speech-base", str(reference.speech)]
        try:
            completed = self._runner(args, self._timeout)
            lines = [line for line in completed.stdout.splitlines() if line.strip()]
            payload = json.loads(lines[-1])
        except subprocess.TimeoutExpired:
            return self._failed(step, video, "timeout")
        except (IndexError, ValueError) as error:
            return self._failed(step, video, f"worker output unreadable: {error}")
        measurement = Measurement(
            step, payload.get("offset_s"), payload.get("scale"), payload.get("error")
        )
        logger.info("sync measurement", extra={"ctx": {"step": step, **payload}})
        return measurement

    def _prepare_speech_cache(self, video: Path, audio_index: int) -> Path | None:
        """Return ``video``'s cache prefix, deleting every other video's cache.

        The key holds the size, modification time and audio stream, so a
        muxed (changed) video never reuses a stale speech track; the pipeline
        checks one film at a time, so only its files are worth keeping.
        """
        if self._speech_dir is None:
            return None
        stat = video.stat()
        key = f"{video.stem}-{stat.st_size}-{stat.st_mtime_ns}-a{audio_index}"
        self._speech_dir.mkdir(parents=True, exist_ok=True)
        for cached in list(self._speech_dir.iterdir()):
            if not cached.name.startswith(f"{key}."):
                cached.unlink()
        return self._speech_dir / key

    @staticmethod
    def _failed(step: Literal["a", "b", "c"], video: Path, error: str) -> Measurement:
        logger.warning(
            "sync measurement failed: %s",
            error,
            extra={"ctx": {"step": step, "video": video.name, "error": error}},
        )
        return Measurement(step, None, None, error)

    def _run_alass(self, video: Path, subtitle: Path, output: Path) -> bool:
        args = [str(self._alass), str(video), str(subtitle), str(output)]
        try:
            completed = self._runner(args, self._timeout)
        except subprocess.TimeoutExpired:
            logger.warning("alass timed out", extra={"ctx": {"video": video.name}})
            return False
        if completed.returncode != 0 or not output.exists():
            logger.warning(
                "alass failed",
                extra={"ctx": {"video": video.name, "stderr": completed.stderr[-500:]}},
            )
            return False
        return True
