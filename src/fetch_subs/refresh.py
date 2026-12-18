"""Bring already embedded subtitles up to the current cleaning rules (spec R35).

Films embedded before character repair (R32) and dialogue splitting (R34)
existed keep their old track. For every film this tool embedded, the
``Subs/`` file is cleaned again; when that changes it, the French track this
tool added is replaced and the ``Subs/`` file rewritten, the previous one
being kept in ``<state>/originals/``.
"""

import logging
from collections.abc import Callable
from dataclasses import dataclass
from enum import StrEnum
from pathlib import Path
from typing import Protocol

import pysubs2
from organize_films.locks import is_locked_for_writing

from fetch_subs.cue_layout import split_dialogue_cues
from fetch_subs.library import FilmFolder, scan_library
from fetch_subs.mux import MuxFailure, MuxOutcome
from fetch_subs.state import StateStore
from fetch_subs.subtitle_file import UnparsableSubtitleError, load_as_srt
from fetch_subs.text_repair import repair_text

logger = logging.getLogger(__name__)

PRESERVED_LABEL = "pre-refresh"


class TrackReplacer(Protocol):
    """`Muxer.replace` as the refresher sees it."""

    def replace(self, video: Path, subtitle: Path) -> MuxOutcome:
        """Replace the French track this tool added by ``subtitle``."""
        ...


class RefreshResult(StrEnum):
    """What happened to one planned film."""

    REFRESHED = "refreshed"
    LOCKED = "locked"
    TRACK_NOT_FOUND = "track-not-found"
    DISK_SPACE = "disk-space"
    MUX_FAILED = "mux-failed"

    @property
    def is_failure(self) -> bool:
        """Tell whether the film still carries its old track because of an error."""
        return self not in {RefreshResult.REFRESHED, RefreshResult.LOCKED}


@dataclass(frozen=True, slots=True)
class RefreshItem:
    """A film whose ``Subs/`` file changes under the current cleaning rules."""

    folder: FilmFolder
    srt: Path
    current: bytes
    cleaned: bytes
    cues_before: int
    cues_after: int
    characters_repaired: bool

    @property
    def film(self) -> str:
        """Return the film folder name."""
        return self.folder.name


def _cue_count(srt_text: str) -> int:
    return len(pysubs2.SSAFile.from_string(srt_text, format_="srt"))


def _item(folder: FilmFolder, srt: Path) -> RefreshItem | None:
    """Clean ``srt`` again; return the change, or None if there is none."""
    current = srt.read_bytes()
    text = current.decode("utf-8", errors="replace")
    try:
        cleaned = split_dialogue_cues(load_as_srt(current).srt_text)
        baseline = pysubs2.SSAFile.from_string(text, format_="srt").to_string("srt")
    except (UnparsableSubtitleError, pysubs2.exceptions.Pysubs2Error):
        logger.warning("subs file unreadable", extra={"ctx": {"film": folder.name}})
        return None
    if cleaned == baseline:
        return None
    return RefreshItem(
        folder=folder,
        srt=srt,
        current=current,
        cleaned=cleaned.encode("utf-8"),
        cues_before=_cue_count(baseline),
        cues_after=_cue_count(cleaned),
        characters_repaired=repair_text(text) != text.replace("\r", ""),
    )


_RESULT_BY_FAILURE = {
    MuxFailure.TRACK_NOT_FOUND: RefreshResult.TRACK_NOT_FOUND,
    MuxFailure.DISK_SPACE: RefreshResult.DISK_SPACE,
}


def _failure(item: RefreshItem, mux: MuxOutcome) -> RefreshResult:
    """Log a failed track replacement and map it to its result."""
    result = RefreshResult.MUX_FAILED
    if mux.failure is not None:
        result = _RESULT_BY_FAILURE.get(mux.failure, RefreshResult.MUX_FAILED)
    context = {"film": item.film, "result": result, "detail": mux.detail}
    logger.error("refresh failed", extra={"ctx": context})
    return result


class SubtitleRefresher:
    """Plan and apply the refresh of already embedded subtitles."""

    def __init__(
        self,
        state: StateStore,
        replacer: TrackReplacer,
        work_dir: Path,
        *,
        is_locked: Callable[[Path], bool] = is_locked_for_writing,
    ) -> None:
        """Wire the refresher.

        Args:
            state: Memory of previous runs: which films this tool embedded.
            replacer: Muxer replacing the track this tool added.
            work_dir: Scratch folder for the cleaned subtitles.
            is_locked: Whether another process still writes a video.
        """
        self._state = state
        self._replacer = replacer
        self._work = work_dir
        self._is_locked = is_locked

    def plan(self, library: Path, film: str | None = None) -> list[RefreshItem]:
        """List the films embedded by this tool whose subtitle would change.

        Read-only: nothing is written.
        """
        items: list[RefreshItem] = []
        for folder in scan_library(library, film):
            srt = folder.subtitle_target
            embedded = self._state.film(folder.name).embedded
            if embedded is None or srt is None or not srt.is_file():
                continue
            item = _item(folder, srt)
            if item is not None:
                items.append(item)
        return items

    def apply(self, item: RefreshItem) -> RefreshResult:
        """Replace the embedded track, then the ``Subs/`` file, of one film."""
        video = item.folder.video
        if video is None or self._is_locked(video):
            return RefreshResult.LOCKED
        self._work.mkdir(parents=True, exist_ok=True)
        cleaned = self._work / f"{item.film}.srt"
        cleaned.write_bytes(item.cleaned)
        mux = self._replacer.replace(video, cleaned)
        if not mux.ok:
            return _failure(item, mux)
        self._state.preserve_original(item.film, PRESERVED_LABEL, item.current)
        item.srt.write_bytes(item.cleaned)
        logger.info("subtitle refreshed", extra={"ctx": {"film": item.film}})
        return RefreshResult.REFRESHED
