"""Apply one film's plan: the only writer of the library (R7-R10, R13-R21c).

Sources are tried in order: the local ``Subs/`` file (rule 4), a kept
download, a forced candidate, then ranked candidates (at most 3 downloads).
The first one that is usable and passes the sync check is embedded, with its
dialogue cues split per speaker (R34); the ``.srt`` next to the video is
written only after the mux succeeded.
"""

import logging
from collections.abc import Callable, Iterator
from dataclasses import dataclass
from pathlib import Path
from typing import Protocol

from organize_films.locks import is_locked_for_writing

from fetch_subs.cue_layout import split_dialogue_cues
from fetch_subs.decision import Action
from fetch_subs.moviehash import MovieHash, compute_moviehash
from fetch_subs.mux import MuxFailure, MuxOutcome
from fetch_subs.opensubtitles import Download, NetworkError, QuotaExceededError
from fetch_subs.plan import CandidateTrial, FilmOutcome, Reason
from fetch_subs.planner import FilmPlan
from fetch_subs.state import Attempt, AttemptOutcome, StateStore
from fetch_subs.subtitle_file import (
    SrtDocument,
    UnparsableSubtitleError,
    corrupted_ratio,
    hearing_impaired_ratio,
    load_as_srt,
)
from fetch_subs.sync import SyncVerdict

logger = logging.getLogger(__name__)

MAX_DOWNLOADS_PER_FILM = 3
MAX_HEARING_IMPAIRED_RATIO = 0.10
MAX_CORRUPTED_RATIO = 0.01
LOCAL_LABEL = "local"
SYNC_FAILED = "sync-failed"
FINAL_SUFFIX = ".final.srt"
_UNUSABLE = frozenset({"unparsable", "hearing-impaired", "bad-encoding"})


class Downloader(Protocol):
    """The download part of `OpenSubtitlesClient`."""

    def download(self, file_id: int) -> Download:
        """Download one file; raises on quota or network errors."""
        ...


class SyncChecker(Protocol):
    """`SyncEngine` as the pipeline sees it."""

    def check(self, video: Path, subtitle: Path, audio_index: int = 0) -> SyncVerdict:
        """Check and possibly correct ``subtitle`` against ``video``'s audio stream."""
        ...


class Embedder(Protocol):
    """`Muxer` as the pipeline sees it."""

    def embed(self, video: Path, subtitle: Path) -> MuxOutcome:
        """Embed ``subtitle`` into ``video`` in place."""
        ...


class QuotaBudget:
    """Downloads left today, as last reported by the API (R10)."""

    def __init__(self, remaining: int) -> None:
        """Start from the quota read at plan time."""
        self.remaining = remaining

    @property
    def can_download(self) -> bool:
        """Tell whether one more download is allowed."""
        return self.remaining > 0

    def update(self, remaining: int) -> None:
        """Take the value the API returned with a download."""
        self.remaining = remaining

    def exhaust(self) -> None:
        """Record that the API refused a download (HTTP 406)."""
        self.remaining = 0


@dataclass(frozen=True, slots=True)
class _Source:
    """One subtitle to try: a label (file id or ``local``) and its bytes."""

    label: str
    content: bytes
    uploader: str
    release: str
    is_download: bool


class _Stop(Exception):  # noqa: N818 — control flow, not an error
    """End the source loop with a pending reason."""

    def __init__(self, reason: Reason, detail: str) -> None:
        super().__init__(detail)
        self.reason = reason


class FilmPipeline:
    """Turn a `FilmPlan` into an embedded subtitle, or a reason why not."""

    def __init__(
        self,
        downloader: Downloader,
        sync: SyncChecker,
        muxer: Embedder,
        state: StateStore,
        work_dir: Path,
        *,
        is_locked: Callable[[Path], bool] = is_locked_for_writing,
        hasher: Callable[[Path], MovieHash] = compute_moviehash,
    ) -> None:
        """Wire the pipeline.

        Args:
            downloader: OpenSubtitles downloads.
            sync: Sync checker.
            muxer: Embedder writing the video in place.
            state: Memory between runs, updated here.
            work_dir: Scratch folder for normalized subtitles.
            is_locked: Lock check of rule 1, re-run before writing (R21c).
            hasher: Moviehash computation (R19b).
        """
        self._downloader = downloader
        self._sync = sync
        self._muxer = muxer
        self._state = state
        self._work = work_dir
        self._is_locked = is_locked
        self._hasher = hasher

    def apply(self, plan: FilmPlan, budget: QuotaBudget) -> FilmOutcome:
        """Process one film and return its outcome."""
        name = plan.folder.name
        video = plan.folder.video
        if plan.reason is not None or video is None:
            return FilmOutcome(name, plan.reason or Reason.NOT_ORGANIZED, plan.detail)
        for leftover in plan.folder.leftovers:
            leftover.unlink(missing_ok=True)
        if self._is_locked(video):
            return FilmOutcome(name, Reason.LOCKED)
        trials: list[CandidateTrial] = []
        try:
            for rank, source in enumerate(self._sources(plan, budget), start=1):
                outcome = self._try(plan, video, source, rank, trials)
                if outcome is not None:
                    return outcome
        except _Stop as stop:
            return FilmOutcome(name, stop.reason, str(stop), tuple(trials))
        return FilmOutcome(name, _failure_reason(trials), "", tuple(trials))

    def _sources(self, plan: FilmPlan, budget: QuotaBudget) -> Iterator[_Source]:
        name = plan.folder.name
        local = plan.folder.local_srt
        if plan.action is Action.LOCAL_THEN_SOURCE and local is not None:
            yield _Source(LOCAL_LABEL, local.read_bytes(), LOCAL_LABEL, "", False)
        if plan.reusable is not None:
            kept = self._state.downloaded(name, plan.reusable)
            if kept is not None:
                yield _Source(str(plan.reusable), kept.read_bytes(), "", "", False)
        if plan.forced_candidate is not None:
            content = self._download(name, plan.forced_candidate, budget)
            yield _Source(str(plan.forced_candidate), content, "", "", True)
        for candidate in plan.candidates[:MAX_DOWNLOADS_PER_FILM]:
            content = self._download(name, candidate.file_id, budget)
            label = str(candidate.file_id)
            yield _Source(label, content, candidate.uploader, candidate.release, True)

    def _download(self, name: str, file_id: int, budget: QuotaBudget) -> bytes:
        kept = self._state.downloaded(name, file_id)
        if kept is not None:
            return kept.read_bytes()
        if not budget.can_download:
            raise _Stop(Reason.PENDING_QUOTA, "no download left today")
        try:
            download = self._downloader.download(file_id)
        except QuotaExceededError as error:
            budget.exhaust()
            raise _Stop(Reason.PENDING_QUOTA, str(error)) from error
        except NetworkError as error:
            raise _Stop(Reason.PENDING_NETWORK, str(error)) from error
        budget.update(download.remaining)
        self._state.save_download(name, file_id, download.content)
        return download.content

    def _try(
        self,
        plan: FilmPlan,
        video: Path,
        source: _Source,
        rank: int,
        trials: list[CandidateTrial],
    ) -> FilmOutcome | None:
        """Check one source; embed it if it passes, else record why not."""
        document, problem = _usable(source.content)
        verdict: SyncVerdict | None = None
        if document is not None:
            checked = self._work / f"{source.label}.srt"
            self._work.mkdir(parents=True, exist_ok=True)
            checked.write_bytes(document.to_bytes())
            verdict = self._sync.check(video, checked, plan.audio_index)
            problem = "" if verdict.passed else SYNC_FAILED
        if problem or verdict is None or document is None:
            self._record(plan, source, AttemptOutcome.REJECTED, problem)
            trials.append(
                CandidateTrial(_file_id(source), source.uploader, rank, problem)
            )
            return None
        self._record(plan, source, AttemptOutcome.ACCEPTED, "")
        mux = self._embed(plan, video, source, document, verdict)
        result = Reason.EMBEDDED if mux.ok else _mux_reason(mux)
        trials.append(CandidateTrial(_file_id(source), source.uploader, rank, result))
        return FilmOutcome(plan.folder.name, result, mux.detail, tuple(trials))

    def _embed(
        self,
        plan: FilmPlan,
        video: Path,
        source: _Source,
        document: SrtDocument,
        verdict: SyncVerdict,
    ) -> MuxOutcome:
        name = plan.folder.name
        corrected = verdict.output is not None
        checked = verdict.output or (self._work / f"{source.label}.srt")
        final = self._work / f"{source.label}{FINAL_SUFFIX}"
        laid_out = split_dialogue_cues(checked.read_bytes().decode("utf-8"))
        final.write_bytes(laid_out.encode("utf-8"))
        if corrected:
            self._state.preserve_original(name, source.label, document.to_bytes())
        self._state.record_pre_mux(name, plan.moviehash or self._hasher(video))
        mux = self._muxer.embed(video, final)
        if not mux.ok:
            return mux
        self._write_srt(plan, final.read_bytes())
        self._state.record_embedded(name, source=source.label, corrected=corrected)
        return mux

    def _write_srt(self, plan: FilmPlan, content: bytes) -> None:
        """Write ``Subs/Title (Year).fr.srt``, preserving a different one (R19)."""
        target = plan.folder.subtitle_target
        if target is None:
            return
        if target.exists() and target.read_bytes() != content:
            self._state.preserve_original(
                plan.folder.name, LOCAL_LABEL, target.read_bytes()
            )
        target.parent.mkdir(exist_ok=True)
        target.write_bytes(content)

    def _record(
        self, plan: FilmPlan, source: _Source, outcome: AttemptOutcome, reason: str
    ) -> None:
        if not source.is_download:
            return
        attempt = Attempt(
            int(source.label), source.uploader, source.release, outcome, reason
        )
        self._state.record_attempt(plan.folder.name, attempt)


def _usable(content: bytes) -> tuple[SrtDocument | None, str]:
    """Parse a subtitle; return it, or None and why it is unusable (R7, R33)."""
    try:
        document = load_as_srt(content)
    except UnparsableSubtitleError:
        return None, "unparsable"
    if not document.cue_texts:
        return None, "unparsable"
    if hearing_impaired_ratio(document) > MAX_HEARING_IMPAIRED_RATIO:
        return None, "hearing-impaired"
    if corrupted_ratio(document) > MAX_CORRUPTED_RATIO:
        return None, "bad-encoding"
    return document, ""


def _file_id(source: _Source) -> int:
    return 0 if source.label == LOCAL_LABEL else int(source.label)


def _mux_reason(mux: MuxOutcome) -> Reason:
    return (
        Reason.DISK_SPACE if mux.failure is MuxFailure.DISK_SPACE else Reason.MUX_FAILED
    )


def _failure_reason(trials: list[CandidateTrial]) -> Reason:
    """Return why nothing was embedded once every source was tried (R15)."""
    if trials and all(trial.result in _UNUSABLE for trial in trials):
        return Reason.NO_USABLE_FRENCH
    return Reason.SYNC_FAILED
