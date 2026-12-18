import io
from collections.abc import Iterator
from contextlib import contextmanager
from dataclasses import dataclass, field
from pathlib import Path
from typing import TextIO

import pytest

from fetch_subs.candidate import Candidate
from fetch_subs.cli import EXIT_USAGE, main
from fetch_subs.config import Binaries, ConfigurationError, Credentials, Settings
from fetch_subs.decision import Action
from fetch_subs.doctor import Check
from fetch_subs.library import FilmFolder
from fetch_subs.opensubtitles import AuthenticationError, Quota
from fetch_subs.plan import FilmOutcome, Reason, RunReport
from fetch_subs.planner import FilmPlan, Plan
from fetch_subs.refresh import RefreshItem, RefreshResult
from fetch_subs.run_lock import RunLock
from fetch_subs.state import StateStore


def _settings(tmp_path: Path) -> Settings:
    return Settings(
        credentials=Credentials(api_key="k", username="u", password="p"),
        binaries=Binaries(Path("ffmpeg"), Path("ffprobe"), Path("alass")),
        state_dir=tmp_path / "state",
    )


def _candidate() -> Candidate:
    return Candidate(
        4670586, "Heat.1995.1080p", False, False, 10, 0.0, "up", False, False, False
    )


def _plan(tmp_path: Path) -> Plan:
    def folder(name: str) -> FilmFolder:
        return FilmFolder(name, tmp_path / name, None)

    return Plan(
        films=(
            FilmPlan(
                folder("Heat (1995)"), action=Action.SOURCE, candidates=(_candidate(),)
            ),
            FilmPlan(
                folder("Alien (1979)"), action=Action.SOURCE, expects_pending_quota=True
            ),
            FilmPlan(folder("Climax (2018)"), reason=Reason.ORIGINAL_FRENCH),
            FilmPlan(
                folder("Zodiac (2007)"), reason=Reason.NOT_FOUND, detail="no IMDb id"
            ),
        ),
        quota=Quota(remaining=1, allowed=20),
        leftovers=(tmp_path / "x.fetch-subs.tmp.mkv",),
    )


@dataclass
class FakeSession:
    plan_result: Plan
    outcome: Reason = Reason.EMBEDDED
    plan_error: Exception | None = None
    planned: list[tuple[str | None, int | None]] = field(default_factory=list)
    applied: bool = False
    reported: bool = False

    def plan(self, film: str | None, candidate: int | None) -> Plan:
        if self.plan_error is not None:
            raise self.plan_error
        self.planned.append((film, candidate))
        return self.plan_result

    def apply(self, plan: Plan) -> tuple[RunReport, int]:
        self.applied = True
        return RunReport([FilmOutcome("Heat (1995)", self.outcome)]), 0

    def report(self, report: RunReport, quota_remaining: int) -> Path:
        self.reported = True
        return Path("report.json")


@pytest.fixture
def library(tmp_path: Path) -> Path:
    path = tmp_path / "Films"
    path.mkdir()
    return path


def _run(
    tmp_path: Path,
    session: FakeSession,
    *args: str,
    answer: bool = True,
    settings_error: bool = False,
) -> tuple[int, str]:
    console = io.StringIO()

    def load() -> Settings:
        if settings_error:
            raise ConfigurationError("missing: OPENSUBTITLES_API_KEY")
        return _settings(tmp_path)

    @contextmanager
    def factory(
        settings: Settings, library: Path, out: TextIO
    ) -> Iterator[FakeSession]:
        yield session

    code = main(
        list(args),
        load_settings=load,
        session_factory=factory,
        confirm=lambda _: answer,
        console=console,
    )
    return code, console.getvalue()


def test_dry_run_prints_plan_and_applies_nothing(tmp_path: Path, library: Path) -> None:
    session = FakeSession(_plan(tmp_path))

    code, out = _run(tmp_path, session, str(library), "--dry-run")

    assert code == 0
    assert not session.applied
    assert "1/20 download(s) left today" in out
    assert "Heat (1995): 1 candidate(s), best 4670586 (Heat.1995.1080p)" in out
    assert "Alien (1979): 0 candidate(s)  [pending-quota expected]" in out
    assert "not-found         Zodiac (2007) — no IMDb id" in out
    assert "skipped: original-french 1" in out
    assert "1 interrupted temp file(s) to delete" in out


def test_yes_applies_and_reports(tmp_path: Path, library: Path) -> None:
    session = FakeSession(_plan(tmp_path))

    code, _ = _run(tmp_path, session, str(library), "--yes")

    assert code == 0
    assert session.applied
    assert session.reported


def test_refused_confirmation_cancels(tmp_path: Path, library: Path) -> None:
    session = FakeSession(_plan(tmp_path))

    code, out = _run(tmp_path, session, str(library), answer=False)

    assert code == 0
    assert "Cancelled." in out
    assert not session.applied


def test_failed_film_exits_1(tmp_path: Path, library: Path) -> None:
    session = FakeSession(_plan(tmp_path), outcome=Reason.SYNC_FAILED)

    code, _ = _run(tmp_path, session, str(library), "--yes")

    assert code == 1


def test_missing_configuration_exits_2(tmp_path: Path, library: Path) -> None:
    code, out = _run(
        tmp_path, FakeSession(_plan(tmp_path)), str(library), settings_error=True
    )

    assert code == EXIT_USAGE
    assert "OPENSUBTITLES_API_KEY" in out


def test_api_error_exits_2(tmp_path: Path, library: Path) -> None:
    session = FakeSession(_plan(tmp_path), plan_error=AuthenticationError("401"))

    code, out = _run(tmp_path, session, str(library))

    assert code == EXIT_USAGE
    assert "OpenSubtitles" in out


def test_film_and_candidate_reach_the_planner(tmp_path: Path, library: Path) -> None:
    session = FakeSession(_plan(tmp_path))

    _run(
        tmp_path,
        session,
        str(library),
        "--film",
        "Heat (1995)",
        "--candidate",
        "42",
        "--dry-run",
    )

    assert session.planned == [("Heat (1995)", 42)]


def test_candidate_without_film_is_a_usage_error(tmp_path: Path, library: Path) -> None:
    with pytest.raises(SystemExit) as exit_info:
        _run(tmp_path, FakeSession(_plan(tmp_path)), str(library), "--candidate", "42")

    assert exit_info.value.code == EXIT_USAGE


def test_empty_plan_stops_after_display(tmp_path: Path, library: Path) -> None:
    empty = Plan(films=(), quota=Quota(20, 20), leftovers=())
    session = FakeSession(empty)

    code, _ = _run(tmp_path, session, str(library), "--yes")

    assert code == 0
    assert not session.applied


@dataclass
class FakeExporter:
    exported: list[tuple[Path, str | None]] = field(default_factory=list)

    def export(self, library: Path, film_filter: str | None = None) -> list[Path]:
        self.exported.append((library, film_filter))
        return [library / "bundle"]


def test_upload_exports_and_lists_bundles(tmp_path: Path, library: Path) -> None:
    exporter = FakeExporter()
    console = io.StringIO()

    @contextmanager
    def factory(settings: Settings) -> Iterator[FakeExporter]:
        yield exporter

    code = main(
        ["upload", str(library), "--film", "Heat (1995)"],
        load_settings=lambda: _settings(tmp_path),
        exporter_factory=factory,
        console=console,
    )

    assert code == 0
    assert exporter.exported == [(library, "Heat (1995)")]
    assert "1 subtitle(s) exported" in console.getvalue()


def test_set_original_records_override_without_login(
    tmp_path: Path, library: Path
) -> None:
    (library / "Disco Boy (2023)").mkdir()
    console = io.StringIO()

    code = main(
        [
            "set-original",
            str(library),
            "--film",
            "Disco Boy (2023)",
            "--language",
            "fre",
        ],
        load_settings=lambda: _settings(tmp_path),
        console=console,
    )

    assert code == 0
    state = StateStore(tmp_path / "state")
    assert state.film("Disco Boy (2023)").original_language == "fre"
    assert "Disco Boy (2023): original language fre" in console.getvalue()


def test_set_original_rejects_unknown_film(tmp_path: Path, library: Path) -> None:
    console = io.StringIO()

    code = main(
        ["set-original", str(library), "--film", "Nope (2020)", "--language", "fre"],
        load_settings=lambda: _settings(tmp_path),
        console=console,
    )

    assert code == 2
    assert not (tmp_path / "state" / "state.json").exists()


@pytest.mark.parametrize("language", ["french", "f", "fr3"])
def test_set_original_rejects_malformed_language(
    tmp_path: Path, library: Path, language: str
) -> None:
    (library / "Disco Boy (2023)").mkdir()

    with pytest.raises(SystemExit) as raised:
        main(
            [
                "set-original",
                str(library),
                "--film",
                "Disco Boy (2023)",
                "--language",
                language,
            ],
            load_settings=lambda: _settings(tmp_path),
        )

    assert raised.value.code == 2


def test_run_is_refused_while_another_holds_the_lock(
    tmp_path: Path, library: Path
) -> None:
    session = FakeSession(_plan(tmp_path))

    with RunLock(tmp_path / "state"):
        code, out = _run(tmp_path, session, str(library), "--yes")

    assert code == EXIT_USAGE
    assert "another fetch-subs run is in progress" in out
    assert not session.applied


def test_dry_run_works_while_a_run_holds_the_lock(
    tmp_path: Path, library: Path
) -> None:
    session = FakeSession(_plan(tmp_path))

    with RunLock(tmp_path / "state"):
        code, _ = _run(tmp_path, session, str(library), "--dry-run")

    assert code == 0


def test_set_original_is_refused_while_a_run_holds_the_lock(
    tmp_path: Path, library: Path
) -> None:
    (library / "Disco Boy (2023)").mkdir()
    console = io.StringIO()

    with RunLock(tmp_path / "state"):
        code = main(
            [
                "set-original",
                str(library),
                "--film",
                "Disco Boy (2023)",
                "--language",
                "fre",
            ],
            load_settings=lambda: _settings(tmp_path),
            console=console,
        )

    assert code == EXIT_USAGE
    assert (
        StateStore(tmp_path / "state").film("Disco Boy (2023)").original_language
        is None
    )


def test_doctor_prints_each_check_and_needs_no_settings(
    tmp_path: Path, library: Path
) -> None:
    console = io.StringIO()

    def broken_settings() -> Settings:
        raise ConfigurationError("missing: OPENSUBTITLES_API_KEY")

    code = main(
        ["doctor", str(library)],
        load_settings=broken_settings,
        diagnose=lambda root: [
            Check("library", True, f"0 film folder(s) in {root}"),
            Check("configuration", False, "missing: OPENSUBTITLES_API_KEY"),
        ],
        console=console,
    )

    out = console.getvalue()
    assert code == EXIT_USAGE
    assert "OK    library: 0 film folder(s)" in out
    assert "FAIL  configuration: missing: OPENSUBTITLES_API_KEY" in out
    assert "1 problem(s) found" in out


def test_doctor_exits_zero_when_everything_is_fine(
    tmp_path: Path, library: Path
) -> None:
    console = io.StringIO()

    code = main(
        ["doctor", str(library)],
        diagnose=lambda root: [Check("library", True, "fine")],
        console=console,
    )

    assert code == 0
    assert "All checks passed." in console.getvalue()


def test_folder_option_targets_the_film_of_a_film_folder(
    tmp_path: Path, library: Path
) -> None:
    film = library / "Heat (1995)"
    film.mkdir()
    (film / "Heat (1995).mkv").write_bytes(b"video")
    session = FakeSession(_plan(tmp_path))
    libraries: list[Path] = []
    console = io.StringIO()

    @contextmanager
    def factory(settings: Settings, root: Path, out: TextIO) -> Iterator[FakeSession]:
        libraries.append(root)
        yield session

    main(
        ["--folder", str(film), "--dry-run"],
        load_settings=lambda: _settings(tmp_path),
        session_factory=factory,
        console=console,
    )

    assert libraries == [library]
    assert session.planned == [("Heat (1995)", None)]


@pytest.mark.parametrize("extra", [["--film", "Heat (1995)"], ["SOMEWHERE"]])
def test_folder_option_excludes_library_and_film(
    tmp_path: Path, library: Path, extra: list[str]
) -> None:
    with pytest.raises(SystemExit) as raised:
        main(
            ["--folder", str(library), *extra],
            load_settings=lambda: _settings(tmp_path),
        )

    assert raised.value.code == 2


def test_folder_option_rejects_a_missing_folder(tmp_path: Path) -> None:
    with pytest.raises(SystemExit) as raised:
        main(
            ["--folder", str(tmp_path / "gone")],
            load_settings=lambda: _settings(tmp_path),
        )

    assert raised.value.code == 2


@dataclass
class FakeRefresher:
    items: list[RefreshItem]
    result: RefreshResult = RefreshResult.REFRESHED
    planned: list[str | None] = field(default_factory=list)
    applied: list[str] = field(default_factory=list)

    def plan(self, library: Path, film: str | None = None) -> list[RefreshItem]:
        self.planned.append(film)
        return self.items

    def apply(self, item: RefreshItem) -> RefreshResult:
        self.applied.append(item.film)
        return self.result


def _refresh_item(tmp_path: Path) -> RefreshItem:
    folder = FilmFolder("Vertigo (1958)", tmp_path / "Vertigo (1958)", None)
    return RefreshItem(folder, tmp_path / "x.srt", b"", b"", 1129, 1303, True)


def _refresh(
    tmp_path: Path, library: Path, refresher: FakeRefresher, *flags: str
) -> tuple[int, str]:
    console = io.StringIO()
    code = main(
        ["refresh", str(library), *flags],
        load_settings=lambda: _settings(tmp_path),
        refresher_factory=lambda _: refresher,
        confirm=lambda _: True,
        console=console,
    )
    return code, console.getvalue()


def test_refresh_dry_run_lists_films_and_changes_nothing(
    tmp_path: Path, library: Path
) -> None:
    refresher = FakeRefresher([_refresh_item(tmp_path)])

    code, output = _refresh(tmp_path, library, refresher, "--dry-run")

    assert code == 0
    assert "Vertigo (1958): 1129 -> 1303 cues, characters repaired" in output
    assert refresher.applied == []


def test_refresh_applies_after_confirmation(tmp_path: Path, library: Path) -> None:
    refresher = FakeRefresher([_refresh_item(tmp_path)])

    code, output = _refresh(tmp_path, library, refresher, "--film", "Vertigo (1958)")

    assert code == 0
    assert refresher.planned == ["Vertigo (1958)"]
    assert refresher.applied == ["Vertigo (1958)"]
    assert "refreshed" in output


def test_refresh_failure_exits_1(tmp_path: Path, library: Path) -> None:
    refresher = FakeRefresher([_refresh_item(tmp_path)], RefreshResult.MUX_FAILED)

    code, output = _refresh(tmp_path, library, refresher, "--yes")

    assert code == 1
    assert "mux-failed" in output


def test_refresh_is_refused_while_a_run_holds_the_lock(
    tmp_path: Path, library: Path
) -> None:
    refresher = FakeRefresher([_refresh_item(tmp_path)])

    with RunLock(tmp_path / "state"):
        code, _ = _refresh(tmp_path, library, refresher, "--yes")

    assert code == EXIT_USAGE
    assert refresher.applied == []
