"""What a video contains, as far as subtitle decisions are concerned.

The value objects here are pure; `MediaProbe` (added with task T13) fills
them from ``ffprobe`` output.
"""

from dataclasses import dataclass

FRENCH_CODES = frozenset({"fr", "fre", "fra"})
UNDETERMINED_CODE = "und"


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

    @property
    def original_language(self) -> str | None:
        """Return the first audio stream's language: the original version (spec R4b)."""
        if not self.audio_languages:
            return None
        return normalize_language(self.audio_languages[0])

    @property
    def has_complete_french_subtitle(self) -> bool:
        """Tell whether a complete French track is already embedded (rule 3)."""
        return any(track.is_complete_french for track in self.subtitle_tracks)
