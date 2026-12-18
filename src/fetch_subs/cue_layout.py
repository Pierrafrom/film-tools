"""Give each speaker of a dialogue cue its own cue (spec R34).

French subtitling puts a question and its answer in one two-line cue, each
line opened by a dash. The user prefers one cue per speaker, so such a cue
is split at the speaker changes. The text carries no timing for the change,
so each speaker gets `MIN_SPEAKER_CUE_MS` and the rest of the cue's duration
is shared in proportion to their characters (the reading-speed basis subtitle
editors use when splitting a cue); the floor keeps short answers readable.
"""

import re
from dataclasses import dataclass

import pysubs2

MIN_SPEAKER_CUE_MS = 600
LINE_BREAK = "\\N"
_LEADING_TAGS = r"((?:\{[^}]*\})*)"
_SPEAKER_DASH = re.compile(_LEADING_TAGS + r"\s*[-\u2013\u2014]\s*")
_OVERRIDE_TAG = re.compile(r"\{[^}]*\}")
_ITALIC_SWITCH = re.compile(r"\\i([01])")
_ITALIC_ON = "{\\i1}"


@dataclass(frozen=True, slots=True)
class _Turn:
    """The lines one speaker says in a cue, dash removed, tags kept."""

    text: str

    @property
    def length(self) -> int:
        """Return the number of displayed characters."""
        return len(_OVERRIDE_TAG.sub("", self.text).replace(LINE_BREAK, ""))


def _turns(text: str) -> list[_Turn]:
    """Group a cue's lines by speaker; a dash at a line start opens a turn."""
    groups: list[list[str]] = []
    for line in text.split(LINE_BREAK):
        speaker = _SPEAKER_DASH.match(line)
        if speaker is not None:
            groups.append([speaker.group(1) + line[speaker.end() :]])
        elif groups:
            groups[-1].append(line)
        else:
            groups.append([line])
    return [_Turn(LINE_BREAK.join(lines)) for lines in groups]


def _carry_italics(turns: list[_Turn]) -> list[_Turn]:
    """Reopen italics in a turn when they were left open by the previous one."""
    carried: list[_Turn] = []
    is_italic = False
    for turn in turns:
        text = _ITALIC_ON + turn.text if is_italic else turn.text
        carried.append(_Turn(text))
        switches = _ITALIC_SWITCH.findall(turn.text)
        if switches:
            is_italic = switches[-1] == "1"
    return carried


def _split(event: pysubs2.SSAEvent) -> list[pysubs2.SSAEvent]:
    turns = _turns(event.text)
    if len(turns) < 2:
        return [event]
    spare = event.end - event.start - MIN_SPEAKER_CUE_MS * len(turns)
    if spare < 0:
        return [event]
    total = sum(turn.length for turn in turns) or 1
    pieces: list[pysubs2.SSAEvent] = []
    start, spoken = event.start, 0
    for index, turn in enumerate(_carry_italics(turns), start=1):
        spoken += turn.length
        end = event.start + MIN_SPEAKER_CUE_MS * index + spare * spoken // total
        pieces.append(event.copy())
        pieces[-1].start, pieces[-1].end, pieces[-1].text = start, end, turn.text
        start = end
    pieces[-1].end = event.end
    return pieces


def split_dialogue_cues(srt_text: str) -> str:
    """Return the SRT with every multi-speaker cue split into one cue per speaker.

    A speaker turn starts at a line opened by a dash (``-``, en or em dash);
    lines before the first dash form the first turn, so a question line
    followed by an ``- answer`` line is split too. A cue too short to give
    every turn `MIN_SPEAKER_CUE_MS` is left whole, as its pieces could not be
    read.

    Args:
        srt_text: A normalized SRT document.

    Returns:
        The SRT document with the split cues, renumbered.
    """
    subs = pysubs2.SSAFile.from_string(srt_text, format_="srt")
    subs.events = [piece for event in subs.events for piece in _split(event)]
    result: str = subs.to_string("srt")
    return result
