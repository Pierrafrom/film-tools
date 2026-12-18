"""Persistent per-film memory between runs (spec R9, R14, R19, R19b).

Layout under the state directory::

    state.json                         attempts, pre-mux hash, embedded source,
                                       original-language override
    downloads/<Title (Year)>/<id>.srt  raw downloaded bytes, never fetched twice
    originals/<Title (Year)>/<label>[-<timestamp>].srt

Every write of ``state.json`` goes through a temporary file and an atomic
``Path.replace``, so a crash never leaves a half-written file.
"""

import json
from collections.abc import Callable
from dataclasses import asdict, dataclass, field, replace
from datetime import UTC, datetime
from enum import StrEnum
from pathlib import Path
from typing import Any

from fetch_subs.moviehash import MovieHash

STATE_FILE_NAME = "state.json"
SCHEMA_VERSION = 1


class AttemptOutcome(StrEnum):
    """Whether a downloaded subtitle was kept."""

    ACCEPTED = "accepted"
    REJECTED = "rejected"


@dataclass(frozen=True, slots=True)
class Attempt:
    """One downloaded candidate and what became of it."""

    file_id: int
    uploader: str
    release: str
    outcome: AttemptOutcome
    reason: str = ""
    at: str = ""


@dataclass(frozen=True, slots=True)
class Embedded:
    """Which subtitle ended up in the video: a file id or ``local``."""

    source: str
    corrected: bool


@dataclass(frozen=True, slots=True)
class FilmState:
    """Everything remembered about one film."""

    attempts: tuple[Attempt, ...] = field(default_factory=tuple)
    pre_mux: MovieHash | None = None
    embedded: Embedded | None = None
    original_language: str | None = None


def _film_from_json(data: dict[str, Any]) -> FilmState:
    attempts = tuple(
        Attempt(**{**item, "outcome": AttemptOutcome(item["outcome"])})
        for item in data.get("attempts", [])
    )
    pre_mux = data.get("pre_mux")
    embedded = data.get("embedded")
    return FilmState(
        attempts=attempts,
        pre_mux=MovieHash(**pre_mux) if pre_mux else None,
        embedded=Embedded(**embedded) if embedded else None,
        original_language=data.get("original_language"),
    )


def _film_to_json(state: FilmState) -> dict[str, Any]:
    return {
        "attempts": [asdict(attempt) for attempt in state.attempts],
        "pre_mux": asdict(state.pre_mux) if state.pre_mux else None,
        "embedded": asdict(state.embedded) if state.embedded else None,
        "original_language": state.original_language,
    }


class StateStore:
    """Read and update the state directory; the only owner of its files."""

    def __init__(
        self,
        state_dir: Path,
        clock: Callable[[], datetime] = lambda: datetime.now(UTC),
    ) -> None:
        """Load ``state.json`` if present.

        Args:
            state_dir: Root of the state directory.
            clock: Current UTC time, injectable for tests.

        Raises:
            ValueError: If ``state.json`` exists but is not valid.
        """
        self._dir = state_dir
        self._clock = clock
        self._films: dict[str, FilmState] = self._load()

    def films(self) -> tuple[str, ...]:
        """Return the names of every film with recorded state."""
        return tuple(self._films)

    def film(self, name: str) -> FilmState:
        """Return the state of film ``name`` (empty if unknown)."""
        return self._films.get(name, FilmState())

    def tried_ids(self, name: str) -> set[int]:
        """Return every file id already downloaded for film ``name``."""
        return {attempt.file_id for attempt in self.film(name).attempts}

    def record_attempt(self, name: str, attempt: Attempt) -> None:
        """Append a downloaded candidate's outcome, stamped with the current time."""
        stamped = Attempt(**{**asdict(attempt), "at": self._clock().isoformat()})
        state = self.film(name)
        self._update(name, replace(state, attempts=(*state.attempts, stamped)))

    def record_pre_mux(self, name: str, moviehash: MovieHash) -> None:
        """Remember the video's hash and size before muxing changes them."""
        self._update(name, replace(self.film(name), pre_mux=moviehash))

    def record_embedded(self, name: str, *, source: str, corrected: bool) -> None:
        """Remember which subtitle was embedded and whether it was corrected."""
        embedded = Embedded(source, corrected)
        self._update(name, replace(self.film(name), embedded=embedded))

    def record_original_language(self, name: str, language: str) -> None:
        """Override the original language read from audio track 1 (spec R4c).

        Args:
            name: Film folder name.
            language: ISO 639 code of the original version, e.g. ``fre``.
        """
        override = language.strip().lower()
        self._update(name, replace(self.film(name), original_language=override))

    def save_download(self, name: str, file_id: int, content: bytes) -> Path:
        """Keep the raw bytes of a download so it is never fetched again."""
        path = self._dir / "downloads" / name / f"{file_id}.srt"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(content)
        return path

    def downloaded(self, name: str, file_id: int) -> Path | None:
        """Return the kept download of ``file_id``, if any."""
        path = self._dir / "downloads" / name / f"{file_id}.srt"
        return path if path.is_file() else None

    def reusable_download(self, name: str) -> int | None:
        """Return an accepted, kept, not yet embedded file id (after a crash)."""
        state = self.film(name)
        if state.embedded is not None:
            return None
        for attempt in reversed(state.attempts):
            accepted = attempt.outcome is AttemptOutcome.ACCEPTED
            if accepted and self.downloaded(name, attempt.file_id):
                return attempt.file_id
        return None

    def preserve_original(self, name: str, label: str, content: bytes) -> Path:
        """Keep an uncorrected subtitle outside the library, never overwriting.

        Args:
            name: Film folder name.
            label: A file id or ``local``.
            content: Bytes to keep.

        Returns:
            The path holding ``content``: the existing one if identical,
            else a new name with a timestamp suffix.
        """
        folder = self._dir / "originals" / name
        folder.mkdir(parents=True, exist_ok=True)
        path = folder / f"{label}.srt"
        if path.exists():
            if path.read_bytes() == content:
                return path
            stamp = self._clock().strftime("%Y%m%dT%H%M%SZ")
            path = folder / f"{label}-{stamp}.srt"
        path.write_bytes(content)
        return path

    def _update(self, name: str, state: FilmState) -> None:
        self._films[name] = state
        self._save()

    def _load(self) -> dict[str, FilmState]:
        path = self._dir / STATE_FILE_NAME
        if not path.exists():
            return {}
        try:
            document = json.loads(path.read_text(encoding="utf-8"))
            films: dict[str, Any] = document["films"]
            return {name: _film_from_json(data) for name, data in films.items()}
        except (ValueError, KeyError, TypeError) as error:
            raise ValueError(f"invalid {path}: {error}") from error

    def _save(self) -> None:
        self._dir.mkdir(parents=True, exist_ok=True)
        document = {
            "version": SCHEMA_VERSION,
            "films": {
                name: _film_to_json(state) for name, state in self._films.items()
            },
        }
        target = self._dir / STATE_FILE_NAME
        temporary = target.with_suffix(".json.tmp")
        temporary.write_text(
            json.dumps(document, indent=2, ensure_ascii=False), encoding="utf-8"
        )
        temporary.replace(target)
