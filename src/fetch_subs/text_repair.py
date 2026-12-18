"""Repair the character damage French subtitles commonly carry (spec R32, R33).

Observed on OpenSubtitles downloads: a Windows-1252 file converted to UTF-8
as if it were Latin-1 keeps its cp1252-only characters as C1 control
characters (``œ`` -> U+009C), which players render as nothing ("c ur").
Some uploaders also type ``æ`` for ``œ``. Both are repaired; damage that
cannot be undone (U+FFFD, mojibake) is only detected, so the candidate can
be rejected.
"""

import re

_C1_CONTROL = re.compile(r"[\x80-\x9f]")
# "\r\r\n" (a CRLF file saved again as CRLF) leaves "\r" inside cue lines.
_CARRIAGE_RETURNS = re.compile(r"\r+\n?")
# "æ" before "u" or in "æil" is never French: it stands for "œ".
_AE_FOR_OE = re.compile(r"[æÆ](?=[uU])|\b[æÆ](?=[iI][lL])")
_OE_FOR_AE = {"æ": "œ", "Æ": "Œ"}
# Lost characters, C1 controls with no cp1252 meaning, and UTF-8 bytes read
# as cp1252 ("Ã©" for "é", "Å“" for "œ", "â€" for typographic punctuation).
_CORRUPTION = re.compile(
    "\ufffd|[\x80-\x9f]|\u00c3[\u0080-\u00bf]|\u00c5[\u201c\u2019]|\u00e2\u20ac"
)


def _cp1252_character(match: re.Match[str]) -> str:
    control = match.group(0)
    try:
        return control.encode("latin-1").decode("cp1252")
    except UnicodeDecodeError:  # 0x81, 0x8D, 0x8F, 0x90, 0x9D are unassigned
        return control


def repair_text(text: str) -> str:
    """Undo the repairable character damage of a decoded subtitle.

    Args:
        text: Subtitle text, already decoded.

    Returns:
        The text with carriage returns turned into plain line feeds, C1
        control characters mapped to their Windows-1252 meaning (the HTML5
        rule, as ftfy's ``fix_c1_controls``) and ``æ`` standing for ``œ``
        replaced.
    """
    text = _CARRIAGE_RETURNS.sub("\n", text)
    text = _C1_CONTROL.sub(_cp1252_character, text)
    return _AE_FOR_OE.sub(lambda match: _OE_FOR_AE[match.group(0)], text)


def is_corrupted(text: str) -> bool:
    """Tell whether a text still carries damage that `repair_text` cannot undo."""
    return _CORRUPTION.search(text) is not None
