import io
import json
from datetime import UTC, datetime
from pathlib import Path

from fetch_subs.plan import CandidateTrial, FilmOutcome, Reason, RunReport
from fetch_subs.report import REPORT_VERSION, ReportWriter

NOW = datetime(2026, 12, 14, 21, 5, 9, tzinfo=UTC)
REPORT = RunReport(
    [
        FilmOutcome(
            "Heat (1995)",
            Reason.EMBEDDED,
            candidates=(CandidateTrial(1, "up", 1, "embedded"),),
        ),
        FilmOutcome("Climax (2018)", Reason.ORIGINAL_FRENCH),
        FilmOutcome(
            "Zodiac (2007)",
            Reason.SYNC_FAILED,
            "",
            (
                CandidateTrial(5, "a", 1, "sync-failed"),
                CandidateTrial(6, "b", 2, "hearing-impaired"),
            ),
        ),
        FilmOutcome("Alien (1979)", Reason.PENDING_QUOTA, "no download left today"),
    ]
)


def _write(tmp_path: Path) -> tuple[Path, str]:
    console = io.StringIO()
    writer = ReportWriter(tmp_path / "reports", console, clock=lambda: NOW)
    path = writer.write(REPORT, library=Path("D:/Films"), quota_remaining=3)
    return path, console.getvalue()


def test_report_is_written_with_timestamp_and_latest(tmp_path: Path) -> None:
    path, _ = _write(tmp_path)

    assert path.name == "20261214T210509Z.json"
    latest = tmp_path / "reports" / "latest.json"
    assert latest.read_text("utf-8") == path.read_text("utf-8")


def test_latest_json_contract_used_by_subs_skill(tmp_path: Path) -> None:
    _write(tmp_path)

    document = json.loads((tmp_path / "reports" / "latest.json").read_text("utf-8"))

    assert document["version"] == REPORT_VERSION
    assert document["generated_at"] == "2026-12-14T21:05:09+00:00"
    assert document["library"] == str(Path("D:/Films"))
    assert document["quota_remaining"] == 3
    assert document["exit_code"] == 1
    assert document["counts"] == {"done": 1, "skipped": 1, "pending": 1, "failed": 1}
    zodiac = next(f for f in document["films"] if f["film"] == "Zodiac (2007)")
    assert zodiac == {
        "film": "Zodiac (2007)",
        "status": "failed",
        "reason": "sync-failed",
        "detail": "",
        "candidates": [
            {"file_id": 5, "uploader": "a", "rank": 1, "result": "sync-failed"},
            {"file_id": 6, "uploader": "b", "rank": 2, "result": "hearing-impaired"},
        ],
    }


def test_console_lists_actionable_films_and_counts(tmp_path: Path) -> None:
    _, console = _write(tmp_path)

    assert "Zodiac (2007)" in console
    assert "sync-failed" in console
    assert "Alien (1979)" in console
    assert "Climax (2018)" not in console
    assert "done 1 · skipped 1 · pending 1 · failed 1" in console
    assert "3 download(s) left" in console
