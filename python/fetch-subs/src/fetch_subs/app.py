"""Composition root: wires the real adapters for one run of the CLI."""

import logging
from collections.abc import Iterator
from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path
from typing import TextIO

from fetch_subs.config import Settings
from fetch_subs.library import FilmFolder
from fetch_subs.media import MediaProbe
from fetch_subs.mux import Muxer
from fetch_subs.nfo import ImdbId, read_imdb_id
from fetch_subs.opensubtitles import OpenSubtitlesClient
from fetch_subs.pipeline import FilmPipeline, QuotaBudget
from fetch_subs.plan import RunReport
from fetch_subs.planner import Plan, Planner
from fetch_subs.refresh import SubtitleRefresher
from fetch_subs.report import ReportWriter
from fetch_subs.state import StateStore
from fetch_subs.sync import SyncEngine
from fetch_subs.upload import UploadExporter

logger = logging.getLogger(__name__)


@dataclass(frozen=True, slots=True)
class Session:
    """A logged-in run over one library: plan, then apply."""

    library: Path
    planner: Planner
    pipeline: FilmPipeline
    reports: ReportWriter

    def plan(self, film: str | None, candidate: int | None) -> Plan:
        """Build the read-only plan (R21)."""
        return self.planner.plan(self.library, film, candidate)

    def apply(self, plan: Plan) -> tuple[RunReport, int]:
        """Apply every film of ``plan``; return the report and the quota left."""
        budget = QuotaBudget(plan.quota.remaining)
        outcomes = []
        for film in plan.films:
            outcome = self.pipeline.apply(film, budget)
            logger.info(
                "film done",
                extra={"ctx": {"film": outcome.film, "reason": outcome.reason}},
            )
            outcomes.append(outcome)
        return RunReport(outcomes), budget.remaining

    def report(self, report: RunReport, quota_remaining: int) -> Path:
        """Print and save the end-of-run report (R22)."""
        return self.reports.write(
            report, library=self.library, quota_remaining=quota_remaining
        )


def build_refresher(settings: Settings) -> SubtitleRefresher:
    """Return a `SubtitleRefresher` wired to ffmpeg; no login is needed."""
    state_dir = settings.state_dir
    muxer = Muxer(settings.binaries.ffmpeg, MediaProbe(settings.binaries.ffprobe))
    return SubtitleRefresher(
        StateStore(state_dir), muxer, state_dir / "work" / "refresh"
    )


@contextmanager
def open_exporter(settings: Settings) -> Iterator[UploadExporter]:
    """Yield an `UploadExporter` resolving IMDb ids from the nfo, then the API."""
    with OpenSubtitlesClient(settings.credentials) as client:
        client.login()

        def resolve(folder: FilmFolder) -> ImdbId | None:
            from_nfo = read_imdb_id(folder.nfo) if folder.nfo else None
            if from_nfo is not None or folder.identity is None:
                return from_nfo
            return client.find_imdb_id(folder.identity.title, folder.identity.year)

        state_dir = settings.state_dir
        yield UploadExporter(StateStore(state_dir), state_dir / "upload", resolve)


@contextmanager
def open_session(
    settings: Settings, library: Path, console: TextIO
) -> Iterator[Session]:
    """Log in to OpenSubtitles and yield a `Session` wired to real tools."""
    state_dir = settings.state_dir
    probe = MediaProbe(settings.binaries.ffprobe)
    state = StateStore(state_dir)
    sync = SyncEngine(
        settings.binaries.alass,
        state_dir / "work" / "sync",
        speech_dir=state_dir / "work" / "speech",
    )
    muxer = Muxer(settings.binaries.ffmpeg, probe)
    with OpenSubtitlesClient(settings.credentials) as client:
        client.login()
        yield Session(
            library=library,
            planner=Planner(client, probe, state),
            pipeline=FilmPipeline(client, sync, muxer, state, state_dir / "work"),
            reports=ReportWriter(state_dir / "reports", console),
        )
