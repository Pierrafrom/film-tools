"""Downloaded subtitle files: decoding, character repair, SDH detection (R7, R32, R33).

Downloads are untrusted data: they are only decoded and parsed, never
executed, and anything that does not parse into at least one cue is
rejected.
"""

import re
from collections.abc import Callable
from dataclasses import dataclass

import charset_normalizer
import pysubs2

from fetch_subs.text_repair import is_corrupted, repair_text

UTF16_BOMS = (b"\xff\xfe", b"\xfe\xff")

_SDH_MARKERS = (
    re.compile(r"\[[^\]]+\]"),  # [door slams]
    re.compile(r"\([^)]+\)"),  # (sighs)
    re.compile(r"[♪♫]"),  # music
    re.compile(r"^\s*-?\s*[A-ZÀ-ÖØ-Þ][A-ZÀ-ÖØ-Þ' .-]+\s?:", re.MULTILINE),  # JOHN: …
)


class UnparsableSubtitleError(ValueError):
    """The bytes are not a subtitle file this tool can read."""


@dataclass(frozen=True, slots=True)
class SrtDocument:
    """A subtitle normalized to SRT, with its cue texts in order."""

    srt_text: str
    cue_texts: tuple[str, ...]

    def to_bytes(self) -> bytes:
        """Return the SRT encoded as UTF-8 without BOM."""
        return self.srt_text.encode("utf-8")


def _decode(raw: bytes) -> str:
    """Decode with the encodings French subtitles actually use, most likely first.

    UTF-16 is only trusted with its BOM; cp1252 comes before statistical
    detection because detectors confuse it with other Windows code pages on
    short French texts (cp1257 was observed), and only French files are
    ever fetched.
    """
    if raw.startswith(UTF16_BOMS):
        return raw.decode("utf-16")
    for encoding in ("utf-8-sig", "cp1252"):
        try:
            return raw.decode(encoding)
        except UnicodeDecodeError:
            continue
    best = charset_normalizer.from_bytes(raw).best()
    if best is None:
        raise UnparsableSubtitleError("unknown text encoding")
    return str(best)


def load_as_srt(raw: bytes) -> SrtDocument:
    """Decode a subtitle file of any supported format into an SRT document.

    Args:
        raw: File content as downloaded (SRT, ASS/SSA or MicroDVD, any encoding).

    Repairable character damage (``œ`` stored as a C1 control, ``æ`` typed
    for ``œ``) is undone before parsing.

    Returns:
        The SRT text and its cue texts (formatting tags removed).

    Raises:
        UnparsableSubtitleError: If the content has no readable cue.
    """
    text = repair_text(_decode(raw))
    try:
        subs = pysubs2.SSAFile.from_string(text)
    except (pysubs2.exceptions.Pysubs2Error, ValueError) as error:
        raise UnparsableSubtitleError(str(error)) from error
    events = [
        event for event in subs if not event.is_comment and event.plaintext.strip()
    ]
    if not events:
        raise UnparsableSubtitleError("no subtitle cue found")
    subs.events = events
    srt_text: str = subs.to_string("srt")
    return SrtDocument(
        srt_text=srt_text,
        cue_texts=tuple(event.plaintext.strip() for event in events),
    )


def _ratio(document: SrtDocument, is_marked: Callable[[str], bool]) -> float:
    if not document.cue_texts:
        return 0.0
    marked = sum(1 for text in document.cue_texts if is_marked(text))
    return marked / len(document.cue_texts)


def corrupted_ratio(document: SrtDocument) -> float:
    """Return the share of cues still carrying unrepairable character damage (R33)."""
    return _ratio(document, is_corrupted)


def hearing_impaired_ratio(document: SrtDocument) -> float:
    """Return the share of cues carrying a hearing-impaired marker.

    Markers: bracketed or parenthesized sound descriptions, music notes, and
    an upper-case speaker label at the start of a line.
    """
    return _ratio(
        document,
        lambda text: any(marker.search(text) for marker in _SDH_MARKERS),
    )
