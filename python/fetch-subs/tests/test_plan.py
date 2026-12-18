import pytest

from fetch_subs.plan import FilmOutcome, FilmStatus, Reason, RunReport


@pytest.mark.parametrize(
    ("reason", "status"),
    [
        (Reason.EMBEDDED, FilmStatus.DONE),
        (Reason.LOCKED, FilmStatus.SKIPPED),
        (Reason.ORIGINAL_FRENCH, FilmStatus.SKIPPED),
        (Reason.ALREADY_EMBEDDED, FilmStatus.SKIPPED),
        (Reason.NOT_ORGANIZED, FilmStatus.SKIPPED),
        (Reason.MULTIPLE_VIDEOS, FilmStatus.SKIPPED),
        (Reason.PENDING_QUOTA, FilmStatus.PENDING),
        (Reason.PENDING_NETWORK, FilmStatus.PENDING),
        (Reason.NOT_FOUND, FilmStatus.FAILED),
        (Reason.NO_USABLE_FRENCH, FilmStatus.FAILED),
        (Reason.SYNC_FAILED, FilmStatus.FAILED),
        (Reason.MUX_FAILED, FilmStatus.FAILED),
        (Reason.DISK_SPACE, FilmStatus.FAILED),
    ],
)
def test_reason_maps_to_report_status(reason: Reason, status: FilmStatus) -> None:
    assert reason.status is status


def test_every_reason_has_a_status() -> None:
    assert all(isinstance(reason.status, FilmStatus) for reason in Reason)


def test_reason_values_are_the_report_strings() -> None:
    assert Reason.PENDING_QUOTA.value == "pending-quota"
    assert Reason.ORIGINAL_FRENCH.value == "original-french"


def _report(*reasons: Reason) -> RunReport:
    return RunReport(
        outcomes=tuple(
            FilmOutcome(film=f"Film {i} (2000)", reason=r)
            for i, r in enumerate(reasons)
        )
    )


def test_exit_code_is_zero_for_done_skipped_and_pending() -> None:
    report = _report(Reason.EMBEDDED, Reason.LOCKED, Reason.PENDING_QUOTA)

    assert report.exit_code == 0


def test_exit_code_is_one_when_any_film_failed() -> None:
    report = _report(Reason.EMBEDDED, Reason.SYNC_FAILED)

    assert report.exit_code == 1


def test_exit_code_is_zero_for_empty_report() -> None:
    assert RunReport(outcomes=()).exit_code == 0


def test_report_counts_outcomes_by_status() -> None:
    report = _report(Reason.EMBEDDED, Reason.LOCKED, Reason.LOCKED, Reason.NOT_FOUND)

    assert report.count(FilmStatus.SKIPPED) == 2
    assert report.count(FilmStatus.DONE) == 1
    assert report.count(FilmStatus.PENDING) == 0
