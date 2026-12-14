"""End-of-run report: console summary and JSON files (spec R22, R25).

``reports/latest.json`` is the contract read by the ``/subs`` Claude skill;
its shape is pinned by ``tests/test_report.py``.
"""

import json
from collections.abc import Callable
from dataclasses import asdict
from datetime import UTC, datetime
from pathlib import Path
from typing import Any, TextIO

from fetch_subs.plan import FilmOutcome, FilmStatus, RunReport

REPORT_VERSION = 1
LATEST_NAME = "latest.json"
_QUIET_STATUSES = frozenset({FilmStatus.SKIPPED})


def _film_json(outcome: FilmOutcome) -> dict[str, Any]:
    return {
        "film": outcome.film,
        "status": outcome.status.value,
        "reason": outcome.reason.value,
        "detail": outcome.detail,
        "candidates": [asdict(trial) for trial in outcome.candidates],
    }


def _counts(report: RunReport) -> dict[str, int]:
    return {status.value: report.count(status) for status in FilmStatus}


class ReportWriter:
    """Print the run summary and save it as JSON."""

    def __init__(
        self,
        reports_dir: Path,
        console: TextIO,
        clock: Callable[[], datetime] = lambda: datetime.now(UTC),
    ) -> None:
        """Configure where the report goes.

        Args:
            reports_dir: ``<state>/reports``.
            console: Stream for the human summary.
            clock: Current UTC time, injectable for tests.
        """
        self._dir = reports_dir
        self._console = console
        self._clock = clock

    def write(self, report: RunReport, *, library: Path, quota_remaining: int) -> Path:
        """Print the summary and write ``<timestamp>.json`` and ``latest.json``.

        Returns:
            The path of the timestamped report.
        """
        now = self._clock()
        document = {
            "version": REPORT_VERSION,
            "generated_at": now.isoformat(),
            "library": str(library),
            "quota_remaining": quota_remaining,
            "exit_code": report.exit_code,
            "counts": _counts(report),
            "films": [_film_json(outcome) for outcome in report.outcomes],
        }
        text = json.dumps(document, indent=2, ensure_ascii=False)
        self._dir.mkdir(parents=True, exist_ok=True)
        path = self._dir / f"{now.strftime('%Y%m%dT%H%M%SZ')}.json"
        path.write_text(text, encoding="utf-8")
        (self._dir / LATEST_NAME).write_text(text, encoding="utf-8")
        self._print(report, quota_remaining, path)
        return path

    def _print(self, report: RunReport, quota_remaining: int, path: Path) -> None:
        for outcome in report.outcomes:
            if outcome.status in _QUIET_STATUSES:
                continue
            detail = f" — {outcome.detail}" if outcome.detail else ""
            status = f"{outcome.status.value:<8}"
            self._console.write(
                f"{status} {outcome.film}: {outcome.reason.value}{detail}\n"
            )
        counts = " · ".join(
            f"{name} {count}" for name, count in _counts(report).items()
        )
        self._console.write(f"\n{counts}\n")
        self._console.write(
            f"{quota_remaining} download(s) left today · report: {path}\n"
        )
