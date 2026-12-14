"""IMDb id of a film, read from the Kodi ``.nfo`` next to its video (spec R4)."""

import re
from dataclasses import dataclass
from pathlib import Path

_IMDB_TOKEN = re.compile(r"\btt(\d{7,})\b")
_OTHER_UNIQUEID = re.compile(
    r"<uniqueid[^>]*type=\"(?!imdb\")[^\"]*\"[^>]*>.*?</uniqueid>", re.IGNORECASE
)


@dataclass(frozen=True, slots=True, order=True)
class ImdbId:
    """An IMDb title id, stored as the integer the OpenSubtitles API expects."""

    number: int

    def __post_init__(self) -> None:
        """Reject non-positive ids."""
        if self.number <= 0:
            raise ValueError(f"IMDb id must be positive, got {self.number}")

    def __str__(self) -> str:
        """Return the canonical ``tt`` form, zero-padded to 7 digits."""
        return f"tt{self.number:07d}"


def read_imdb_id(nfo: Path) -> ImdbId | None:
    """Return the first IMDb id found in ``nfo``, or ``None``.

    Covers ``<uniqueid type="imdb">``, ``<imdbid>`` and a bare IMDb URL; ids
    of other databases (``<uniqueid type="tmdb">``) are ignored.

    Args:
        nfo: Path of the ``.nfo`` file; a missing file gives ``None``.
    """
    try:
        text = nfo.read_bytes().decode("utf-8", errors="replace")
    except FileNotFoundError:
        return None
    match = _IMDB_TOKEN.search(_OTHER_UNIQUEID.sub("", text))
    return ImdbId(int(match.group(1))) if match else None
