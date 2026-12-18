"""Outcome vocabulary shared by the planner, the pipeline and the report.

Every film ends a run with exactly one `Reason`; the reason alone decides the
film's `FilmStatus` (spec R22), and the statuses decide the exit code.
"""

from collections.abc import Sequence
from dataclasses import dataclass, field
from enum import StrEnum


class FilmStatus(StrEnum):
    """Coarse result of a film in one run, as shown in the report."""

    DONE = "done"
    SKIPPED = "skipped"
    PENDING = "pending"
    FAILED = "failed"


class Reason(StrEnum):
    """Why a film ended where it did; the value is the string used in reports."""

    EMBEDDED = "embedded"
    LOCKED = "locked"
    ORIGINAL_FRENCH = "original-french"
    ALREADY_EMBEDDED = "already-embedded"
    NOT_ORGANIZED = "not-organized"
    MULTIPLE_VIDEOS = "multiple-videos"
    PENDING_QUOTA = "pending-quota"
    PENDING_NETWORK = "pending-network"
    NOT_FOUND = "not-found"
    NO_USABLE_FRENCH = "no-usable-french"
    SYNC_FAILED = "sync-failed"
    MUX_FAILED = "mux-failed"
    DISK_SPACE = "disk-space"

    @property
    def status(self) -> FilmStatus:
        """Return the report status this reason belongs to (spec R22)."""
        return _STATUS_BY_REASON[self]


_STATUS_BY_REASON: dict[Reason, FilmStatus] = {
    Reason.EMBEDDED: FilmStatus.DONE,
    Reason.LOCKED: FilmStatus.SKIPPED,
    Reason.ORIGINAL_FRENCH: FilmStatus.SKIPPED,
    Reason.ALREADY_EMBEDDED: FilmStatus.SKIPPED,
    Reason.NOT_ORGANIZED: FilmStatus.SKIPPED,
    Reason.MULTIPLE_VIDEOS: FilmStatus.SKIPPED,
    Reason.PENDING_QUOTA: FilmStatus.PENDING,
    Reason.PENDING_NETWORK: FilmStatus.PENDING,
    Reason.NOT_FOUND: FilmStatus.FAILED,
    Reason.NO_USABLE_FRENCH: FilmStatus.FAILED,
    Reason.SYNC_FAILED: FilmStatus.FAILED,
    Reason.MUX_FAILED: FilmStatus.FAILED,
    Reason.DISK_SPACE: FilmStatus.FAILED,
}


@dataclass(frozen=True, slots=True)
class CandidateTrial:
    """One subtitle tried for a film, as reported to the user and to `/subs`."""

    file_id: int
    uploader: str
    rank: int
    result: str


@dataclass(frozen=True, slots=True)
class FilmOutcome:
    """Final state of one film after a run."""

    film: str
    reason: Reason
    detail: str = ""
    candidates: tuple[CandidateTrial, ...] = field(default_factory=tuple)

    @property
    def status(self) -> FilmStatus:
        """Return the status derived from the reason."""
        return self.reason.status


@dataclass(frozen=True, slots=True)
class RunReport:
    """Every film outcome of one run."""

    outcomes: Sequence[FilmOutcome]

    @property
    def exit_code(self) -> int:
        """Return ``1`` if any film failed, else ``0`` (usage errors exit with 2)."""
        failed = any(outcome.status is FilmStatus.FAILED for outcome in self.outcomes)
        return 1 if failed else 0

    def count(self, status: FilmStatus) -> int:
        """Return how many films ended with ``status``."""
        return sum(1 for outcome in self.outcomes if outcome.status is status)
