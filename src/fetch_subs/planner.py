"""Read-only planning: what each film needs before anything is written (R3, R4, R21).

The planner probes videos, applies the decision rules, finds IMDb ids and
searches OpenSubtitles; it never downloads, never writes in the library and
never writes the state directory. Its `Plan` is shown to the user before the
pipeline applies it.
"""

import logging
from collections.abc import Callable
from dataclasses import dataclass, field, replace
from pathlib import Path
from typing import Protocol

from organize_films.locks import is_locked_for_writing
from organize_films.naming import FilmIdentity

from fetch_subs.candidate import Candidate
from fetch_subs.decision import Action, decide
from fetch_subs.library import FilmFolder, scan_library
from fetch_subs.media import Probe, ProbeError
from fetch_subs.moviehash import MovieHash, compute_moviehash
from fetch_subs.nfo import ImdbId, read_imdb_id
from fetch_subs.opensubtitles import NetworkError, Quota
from fetch_subs.plan import Reason
from fetch_subs.ranking import rank_candidates
from fetch_subs.state import StateStore

logger = logging.getLogger(__name__)


class SubtitleSearch(Protocol):
    """The read-only part of `OpenSubtitlesClient` the planner uses."""

    def quota(self) -> Quota:
        """Return the remaining downloads."""
        ...

    def find_imdb_id(self, title: str, year: str) -> ImdbId | None:
        """Return the IMDb id of a movie, if found."""
        ...

    def search(
        self,
        *,
        moviehash: MovieHash | None = None,
        imdb_id: ImdbId | None = None,
        title: str | None = None,
        year: str | None = None,
    ) -> list[Candidate]:
        """Return French candidates for one search mode."""
        ...


@dataclass(frozen=True, slots=True)
class FilmPlan:
    """What the pipeline should do for one film folder.

    ``reason`` is set when the film is already settled at plan time
    (skipped or failed); otherwise ``action`` says what to do.
    ``audio_index`` is the original version's audio stream, the reference
    of the sync check.
    """

    folder: FilmFolder
    action: Action | None = None
    reason: Reason | None = None
    detail: str = ""
    moviehash: MovieHash | None = None
    imdb_id: ImdbId | None = None
    candidates: tuple[Candidate, ...] = field(default_factory=tuple)
    reusable: int | None = None
    forced_candidate: int | None = None
    expects_pending_quota: bool = False
    audio_index: int = 0

    @property
    def needs_download(self) -> bool:
        """Tell whether applying this plan should spend a download."""
        if self.reason is not None or self.reusable is not None:
            return False
        return self.action is Action.SOURCE or self.forced_candidate is not None


@dataclass(frozen=True, slots=True)
class Plan:
    """Every film of one run, in folder order, plus the quota seen."""

    films: tuple[FilmPlan, ...]
    quota: Quota
    leftovers: tuple[Path, ...]


class Planner:
    """Build a `Plan` without side effects."""

    def __init__(
        self,
        source: SubtitleSearch,
        probe: Probe,
        state: StateStore,
        *,
        is_locked: Callable[[Path], bool] = is_locked_for_writing,
        hasher: Callable[[Path], MovieHash] = compute_moviehash,
    ) -> None:
        """Wire the planner to its read-only collaborators.

        Args:
            source: OpenSubtitles search (no download).
            probe: Video stream reader.
            state: Previous runs' memory, only read here.
            is_locked: Lock check of rule 1.
            hasher: Moviehash computation, injectable for tests.
        """
        self._source = source
        self._probe = probe
        self._state = state
        self._is_locked = is_locked
        self._hasher = hasher

    def plan(
        self,
        library: Path,
        film_filter: str | None = None,
        forced_candidate: int | None = None,
    ) -> Plan:
        """Plan every film of ``library`` (or the one named by ``film_filter``).

        Args:
            library: Library root.
            film_filter: Only this film folder (R21b).
            forced_candidate: File id to use instead of searching (R21b).

        Raises:
            ValueError: If ``forced_candidate`` is given without ``film_filter``.
        """
        if forced_candidate is not None and film_filter is None:
            raise ValueError("--candidate needs --film")
        folders = scan_library(library, film_filter)
        quota = self._source.quota()
        films = [self._plan_film(folder, forced_candidate) for folder in folders]
        leftovers = tuple(path for folder in folders for path in folder.leftovers)
        return Plan(_mark_quota_shortage(films, quota.remaining), quota, leftovers)

    def _plan_film(self, folder: FilmFolder, forced_candidate: int | None) -> FilmPlan:
        settled = self._settle_locally(folder)
        identity, video = folder.identity, folder.video
        # A skip always carries a reason; identity/video are set once settled.
        if settled.reason is not None or identity is None or video is None:
            return settled
        if forced_candidate is not None:
            return replace(settled, forced_candidate=forced_candidate)
        reusable = self._state.reusable_download(folder.name)
        if reusable is not None:
            return replace(settled, reusable=reusable)
        try:
            return self._search(settled, video, identity)
        except NetworkError as error:
            return replace(settled, reason=Reason.PENDING_NETWORK, detail=str(error))

    def _settle_locally(self, folder: FilmFolder) -> FilmPlan:
        """Apply folder checks and rules 1-4, which need no network."""
        if folder.problem is not None or folder.video is None:
            return FilmPlan(folder, reason=folder.problem or Reason.NOT_ORGANIZED)
        try:
            media = self._probe.probe(folder.video)
        except ProbeError as error:
            return FilmPlan(folder, reason=Reason.NOT_ORGANIZED, detail=str(error))
        original_language = self._state.film(folder.name).original_language
        decision = decide(
            media,
            is_locked=self._is_locked(folder.video),
            has_local_srt=folder.local_srt is not None,
            film=folder.name,
            original_language=original_language,
        )
        logger.info(
            "decision",
            extra={
                "ctx": {
                    "film": folder.name,
                    "action": decision.action,
                    "reason": decision.reason,
                }
            },
        )
        return FilmPlan(
            folder,
            action=decision.action,
            reason=decision.reason,
            audio_index=media.original_audio_index(original_language),
        )

    def _search(
        self, settled: FilmPlan, video: Path, identity: FilmIdentity
    ) -> FilmPlan:
        folder = settled.folder
        title, year = identity.title, identity.year
        imdb_id = read_imdb_id(folder.nfo) if folder.nfo else None
        imdb_id = imdb_id or self._source.find_imdb_id(title, year)
        if imdb_id is None:
            return replace(settled, reason=Reason.NOT_FOUND, detail="no IMDb id")
        moviehash = self._hasher(video)
        found = [
            *self._source.search(moviehash=moviehash),
            *self._source.search(imdb_id=imdb_id),
            *self._source.search(title=title, year=year),
        ]
        ranked = rank_candidates(
            [c for c in found if c.matches_film(imdb_id.number)],
            folder.quality.split(),
            self._state.tried_ids(folder.name),
        )
        planned = replace(
            settled, moviehash=moviehash, imdb_id=imdb_id, candidates=tuple(ranked)
        )
        if not ranked and settled.action is Action.SOURCE:
            return replace(planned, reason=Reason.NO_USABLE_FRENCH)
        return planned


def _mark_quota_shortage(films: list[FilmPlan], remaining: int) -> tuple[FilmPlan, ...]:
    """Flag, in folder order, the films whose download the quota cannot cover."""
    marked: list[FilmPlan] = []
    for film in films:
        if film.needs_download:
            film = replace(film, expects_pending_quota=remaining <= 0)
            remaining -= 1
        marked.append(film)
    return tuple(marked)
