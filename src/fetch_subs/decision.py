"""The per-video decision table of the spec, rules 1-5, first match wins.

Rule 4 cannot be settled here: whether the local ``.fr.srt`` is in sync is
only known after an audio check at apply time, so it yields
`Action.LOCAL_THEN_SOURCE` and the pipeline falls through to rule 5 if the
check fails.
"""

import logging
from dataclasses import dataclass
from enum import StrEnum

from fetch_subs.media import MediaInfo, is_french
from fetch_subs.plan import Reason

logger = logging.getLogger(__name__)


class Action(StrEnum):
    """What the pipeline should do with a video."""

    SKIP = "skip"
    LOCAL_THEN_SOURCE = "local-then-source"
    SOURCE = "source"


@dataclass(frozen=True, slots=True)
class Decision:
    """The action for one video; ``reason`` is set only when skipping."""

    action: Action
    reason: Reason | None = None


def decide(
    media: MediaInfo,
    *,
    is_locked: bool,
    has_local_srt: bool,
    film: str = "",
    original_language: str | None = None,
) -> Decision:
    """Apply the spec's decision rules to one video.

    Args:
        media: Streams of the video.
        is_locked: Whether another process still writes the file (rule 1).
        has_local_srt: Whether ``Subs/Title (Year).fr.srt`` exists (rule 4).
        film: Film folder name, only used to make the R4b warning readable.
        original_language: Recorded override (R4c); when set, it replaces
            the language of audio track 1.

    Returns:
        The first matching rule's action.
    """
    if is_locked:
        return Decision(Action.SKIP, Reason.LOCKED)
    original_language = original_language or media.original_language
    if original_language is None:
        logger.warning(
            "%s: original language unknown, treated as not French",
            film or "video",
            extra={
                "ctx": {"film": film, "audio_languages": list(media.audio_languages)}
            },
        )
    elif is_french(original_language):
        return Decision(Action.SKIP, Reason.ORIGINAL_FRENCH)
    if media.has_complete_french_subtitle:
        return Decision(Action.SKIP, Reason.ALREADY_EMBEDDED)
    if has_local_srt:
        return Decision(Action.LOCAL_THEN_SOURCE)
    return Decision(Action.SOURCE)
