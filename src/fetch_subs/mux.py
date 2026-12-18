"""Embed or replace a French subtitle track without re-encoding (R16-R18, R35).

The new container is written to ``<stem>.fetch-subs.tmp<ext>`` next to the
video, verified with ffprobe, then swapped in with one atomic
``Path.replace``: at every instant a complete copy of the film exists. This
is the only code path that overwrites a library video (ADR 0003).
"""

import logging
import shutil
from collections.abc import Callable
from dataclasses import dataclass
from enum import StrEnum
from pathlib import Path

from fetch_subs.media import MediaInfo, Probe, ProbeError, is_french
from fetch_subs.sync import ProcessRunner, run_process

logger = logging.getLogger(__name__)

GIB = 1024**3
FREE_SPACE_MARGIN = GIB
DURATION_TOLERANCE_S = 1.0
MUX_TIMEOUT_S = 1800.0
TEMP_MARKER = ".fetch-subs.tmp"
TRACK_TITLE = "Français"
LANGUAGE_TAG = "fre"
_SUBTITLE_CODEC_BY_EXTENSION = {
    ".mp4": "mov_text",
    ".m4v": "mov_text",
    ".mov": "mov_text",
}
_DEFAULT_SUBTITLE_CODEC = "srt"


class MuxFailure(StrEnum):
    """Why an embedding did not happen; the original video is untouched."""

    DISK_SPACE = "disk-space"
    FFMPEG_ERROR = "ffmpeg-error"
    VERIFY_MISMATCH = "verify-mismatch"
    REPLACE_ERROR = "replace-error"
    TRACK_NOT_FOUND = "track-not-found"


@dataclass(frozen=True, slots=True)
class MuxOutcome:
    """Result of one embedding."""

    ok: bool
    failure: MuxFailure | None = None
    detail: str = ""


def temporary_path(video: Path) -> Path:
    """Return the temporary mux target, recognizable for crash cleanup (R20)."""
    return video.with_name(f"{video.stem}{TEMP_MARKER}{video.suffix}")


def added_track_index(media: MediaInfo) -> int | None:
    """Return the subtitle index of the track this tool added, if exactly one.

    The track is recognized by what `Muxer` writes: French, titled
    `TRACK_TITLE`. Zero or several such tracks give ``None``: replacing one
    of several could drop a track the user added.
    """
    added = [
        index
        for index, track in enumerate(media.subtitle_tracks)
        if track.title == TRACK_TITLE and is_french(track.language)
    ]
    return added[0] if len(added) == 1 else None


def _free_bytes(path: Path) -> int:
    return shutil.disk_usage(path).free


class Muxer:
    """Add one French subtitle stream to a video with ffmpeg."""

    def __init__(
        self,
        ffmpeg: Path,
        probe: Probe,
        *,
        runner: ProcessRunner = run_process,
        free_space: Callable[[Path], int] = _free_bytes,
    ) -> None:
        """Configure the muxer.

        Args:
            ffmpeg: Path of the ffmpeg executable.
            probe: Stream reader used before and after muxing.
            runner: Process runner, injectable for tests.
            free_space: Free bytes on a folder's volume, injectable for tests.
        """
        self._ffmpeg = ffmpeg
        self._probe = probe
        self._runner = runner
        self._free_space = free_space

    def embed(self, video: Path, subtitle: Path) -> MuxOutcome:
        """Embed ``subtitle`` as the default French track of ``video``."""
        return self._mux(video, subtitle, self._probe.probe(video), None)

    def replace(self, video: Path, subtitle: Path) -> MuxOutcome:
        """Replace the French track this tool added to ``video`` by ``subtitle``.

        Nothing is written unless exactly one such track exists (see
        `added_track_index`); the new track becomes the last and default one.
        """
        before = self._probe.probe(video)
        dropped = added_track_index(before)
        if dropped is None:
            detail = f"no single {TRACK_TITLE!r} track"
            return MuxOutcome(False, MuxFailure.TRACK_NOT_FOUND, detail)
        return self._mux(video, subtitle, before, dropped)

    def _mux(
        self, video: Path, subtitle: Path, before: MediaInfo, dropped: int | None
    ) -> MuxOutcome:
        """Write ``video`` plus ``subtitle``, minus subtitle ``dropped``, in place."""
        needed = video.stat().st_size + FREE_SPACE_MARGIN
        if self._free_space(video.parent) < needed:
            return MuxOutcome(False, MuxFailure.DISK_SPACE, f"needs {needed} bytes")
        target = temporary_path(video)
        kept = len(before.subtitle_tracks) - (dropped is not None)
        args = self._arguments(video, subtitle, target, kept, dropped)
        completed = self._runner(args, MUX_TIMEOUT_S)
        if completed.returncode != 0:
            return self._abort(target, MuxFailure.FFMPEG_ERROR, completed.stderr[-500:])
        expected = before.stream_count + (dropped is None)
        mismatch = self._verify(before, target, expected)
        if mismatch:
            return self._abort(target, MuxFailure.VERIFY_MISMATCH, mismatch)
        try:
            target.replace(video)
        except OSError as error:
            return self._abort(target, MuxFailure.REPLACE_ERROR, str(error))
        logger.info("subtitle embedded", extra={"ctx": {"video": video.name}})
        return MuxOutcome(True)

    def _arguments(
        self,
        video: Path,
        subtitle: Path,
        target: Path,
        existing_subtitles: int,
        dropped: int | None,
    ) -> list[str]:
        new = existing_subtitles
        codec = _SUBTITLE_CODEC_BY_EXTENSION.get(
            video.suffix.lower(), _DEFAULT_SUBTITLE_CODEC
        )
        args = [str(self._ffmpeg), "-nostdin", "-v", "error", "-y"]
        args += ["-i", str(video), "-sub_charenc", "UTF-8", "-i", str(subtitle)]
        args += ["-map", "0"]
        if dropped is not None:
            args += ["-map", f"-0:s:{dropped}"]
        args += ["-map", "1", "-c", "copy", f"-c:s:{new}", codec]
        args += [f"-metadata:s:s:{new}", f"language={LANGUAGE_TAG}"]
        args += [f"-metadata:s:s:{new}", f"title={TRACK_TITLE}"]
        for index in range(existing_subtitles):
            args += [f"-disposition:s:{index}", "-default"]
        args += [f"-disposition:s:{new}", "default", str(target)]
        return args

    def _verify(self, before: MediaInfo, target: Path, expected_streams: int) -> str:
        """Return why the muxed file is wrong, or an empty string if it is fine."""
        try:
            after = self._probe.probe(target)
        except ProbeError as error:
            return f"cannot probe result: {error}"
        if after.stream_count != expected_streams:
            return f"{after.stream_count} streams, expected {expected_streams}"
        if abs(after.duration_s - before.duration_s) > DURATION_TOLERANCE_S:
            return f"duration {after.duration_s}s, expected {before.duration_s}s"
        if (
            not after.subtitle_tracks
            or not after.subtitle_tracks[-1].is_complete_french
        ):
            return "new French track not found"
        return ""

    @staticmethod
    def _abort(target: Path, failure: MuxFailure, detail: str) -> MuxOutcome:
        target.unlink(missing_ok=True)
        logger.error("mux failed", extra={"ctx": {"reason": failure, "detail": detail}})
        return MuxOutcome(False, failure, detail)
