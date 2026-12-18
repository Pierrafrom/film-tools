"""What a video contains, as far as subtitle decisions are concerned.

The value objects are pure; `parse_ffprobe` builds them from ``ffprobe``
JSON and `MediaProbe` runs ``ffprobe`` (spec R3, R4b).
"""

import json
import re
import subprocess
from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Protocol

FRENCH_CODES = frozenset({"fr", "fre", "fra"})
UNDETERMINED_CODE = "und"
PROBE_TIMEOUT_S = 60
_SHOW_ENTRIES = (
    "stream=index,codec_type,codec_name"
    ":stream_tags=language,title,name"
    ":stream_disposition=default,forced,hearing_impaired"
    ":format=duration"
)
_FORCED_TITLE = re.compile(r"\bforc", re.IGNORECASE)
_SDH_TITLE = re.compile(r"\b(sdh|sme|cc|hi)\b|malentendant", re.IGNORECASE)

Runner = Callable[[list[str]], "subprocess.CompletedProcess[str]"]


class Probe(Protocol):
    """Anything that reads a video's streams (MediaProbe in production)."""

    def probe(self, video: Path) -> "MediaInfo":
        """Return the streams of `video`."""
        ...


class ProbeError(RuntimeError):
    """``ffprobe`` failed or produced unreadable output."""


def normalize_language(code: str | None) -> str | None:
    """Return a lower-cased language tag, or ``None`` for a missing/undetermined one."""
    if code is None:
        return None
    normalized = code.strip().lower()
    if not normalized or normalized == UNDETERMINED_CODE:
        return None
    return normalized


def is_french(code: str | None) -> bool:
    """Tell whether a language tag (ISO 639-1 or 639-2) means French."""
    return normalize_language(code) in FRENCH_CODES


@dataclass(frozen=True, slots=True)
class SubtitleTrack:
    """One subtitle stream already embedded in the video."""

    language: str | None
    forced: bool
    hearing_impaired: bool
    title: str = ""

    @property
    def is_complete_french(self) -> bool:
        """Tell whether this track satisfies rule 3: French, not forced, not SDH."""
        return (
            is_french(self.language) and not self.forced and not self.hearing_impaired
        )


@dataclass(frozen=True, slots=True)
class MediaInfo:
    """Streams of a video relevant to the subtitle decision."""

    duration_s: float
    audio_languages: tuple[str | None, ...]
    subtitle_tracks: tuple[SubtitleTrack, ...]
    stream_count: int  # data streams excluded: the mov muxer adds one for chapters

    @property
    def original_language(self) -> str | None:
        """Return the first audio stream's language: the original version (spec R4b)."""
        if not self.audio_languages:
            return None
        return normalize_language(self.audio_languages[0])

    def original_audio_index(self, original_language: str | None) -> int:
        """Return the original version's position among the audio streams.

        Args:
            original_language: Recorded override (R4c), or ``None``.

        Returns:
            The first audio stream in ``original_language``; audio track 1
            (index 0) when no language is given or none matches (R4b).
        """
        wanted = normalize_language(original_language)
        if wanted is None:
            return 0
        for index, language in enumerate(self.audio_languages):
            found = normalize_language(language)
            if found == wanted or (is_french(found) and is_french(wanted)):
                return index
        return 0

    @property
    def has_complete_french_subtitle(self) -> bool:
        """Tell whether a complete French track is already embedded (rule 3)."""
        return any(track.is_complete_french for track in self.subtitle_tracks)


def _track(stream: dict[str, Any]) -> SubtitleTrack:
    tags: dict[str, str] = stream.get("tags") or {}
    disposition: dict[str, int] = stream.get("disposition") or {}
    # MP4 gives the track title back as "name".
    title = tags.get("title") or tags.get("name", "")
    return SubtitleTrack(
        language=normalize_language(tags.get("language")),
        forced=bool(disposition.get("forced")) or bool(_FORCED_TITLE.search(title)),
        hearing_impaired=bool(disposition.get("hearing_impaired"))
        or bool(_SDH_TITLE.search(title)),
        title=title,
    )


def parse_ffprobe(output: str) -> MediaInfo:
    """Build a `MediaInfo` from ``ffprobe -of json`` output.

    Forced and hearing-impaired flags come from the stream disposition or,
    as many releases only say it there, from the track title.

    Raises:
        ProbeError: If the output is not the expected JSON.
    """
    try:
        document = json.loads(output)
        streams: list[dict[str, Any]] = document["streams"]
        duration = float(document.get("format", {}).get("duration") or 0.0)
    except (ValueError, KeyError, TypeError) as error:
        raise ProbeError(f"unreadable ffprobe output: {error}") from error
    audio = tuple(
        (stream.get("tags") or {}).get("language")
        for stream in streams
        if stream.get("codec_type") == "audio"
    )
    subtitles = tuple(
        _track(stream) for stream in streams if stream.get("codec_type") == "subtitle"
    )
    return MediaInfo(
        duration_s=duration,
        audio_languages=audio,
        subtitle_tracks=subtitles,
        stream_count=sum(1 for stream in streams if stream.get("codec_type") != "data"),
    )


def _run(args: list[str]) -> "subprocess.CompletedProcess[str]":
    return subprocess.run(  # noqa: S603 — fixed binary, argument list, no shell
        args,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=PROBE_TIMEOUT_S,
        check=False,
    )


class MediaProbe:
    """Read a video's streams with ``ffprobe``."""

    def __init__(self, ffprobe: Path, runner: Runner = _run) -> None:
        """Bind the probe to an ``ffprobe`` executable.

        Args:
            ffprobe: Path of the executable.
            runner: Process runner, injectable for tests.
        """
        self._ffprobe = ffprobe
        self._runner = runner

    def probe(self, video: Path) -> MediaInfo:
        """Return the streams of ``video``.

        Raises:
            ProbeError: If ``ffprobe`` fails or its output is unreadable.
        """
        args = [
            str(self._ffprobe),
            "-v",
            "error",
            "-show_entries",
            _SHOW_ENTRIES,
            "-of",
            "json",
            str(video),
        ]
        completed = self._runner(args)
        if completed.returncode != 0:
            raise ProbeError(f"ffprobe failed on {video.name}: {completed.stderr}")
        return parse_ffprobe(completed.stdout)
