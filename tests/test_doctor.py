"""Tests for ``fetch-subs doctor``."""

from collections.abc import Iterator
from contextlib import contextmanager
from pathlib import Path

import pytest

from conftest import BuildLibrary
from fetch_subs.config import Binaries, ConfigurationError, Credentials, Settings
from fetch_subs.doctor import Check, Doctor
from fetch_subs.mux import GIB
from fetch_subs.opensubtitles import AuthenticationError, Quota
from fetch_subs.run_lock import RunLock


class FakeAccount:
    def __init__(self, error: Exception | None = None) -> None:
        self.error = error

    def login(self) -> None:
        if self.error is not None:
            raise self.error

    def quota(self) -> Quota:
        return Quota(remaining=12, allowed=20)


def _settings(tmp_path: Path) -> Settings:
    return Settings(
        credentials=Credentials(api_key="k", username="u", password="p"),
        binaries=Binaries(Path("ffmpeg"), Path("ffprobe"), Path("alass")),
        state_dir=tmp_path / "state",
    )


def _doctor(
    library: Path,
    tmp_path: Path,
    *,
    config_error: str | None = None,
    account: FakeAccount | None = None,
    free: int = 100 * GIB,
    has_ffsubsync: bool = True,
) -> Doctor:
    def load() -> Settings:
        if config_error is not None:
            raise ConfigurationError(config_error)
        return _settings(tmp_path)

    @contextmanager
    def open_account(credentials: Credentials) -> Iterator[FakeAccount]:
        yield account or FakeAccount()

    return Doctor(
        library,
        load_settings=load,
        open_account=open_account,
        has_module=lambda name: has_ffsubsync,
        free_space=lambda path: free,
    )


def _by_name(checks: list[Check]) -> dict[str, Check]:
    return {check.name: check for check in checks}


@pytest.fixture
def library(build_library: BuildLibrary) -> Path:
    return build_library(
        ["Heat (1995)/Heat (1995).mkv", "Alien (1979)/Alien (1979).mkv"]
    )


def test_healthy_environment_passes_every_check(library: Path, tmp_path: Path) -> None:
    checks = _doctor(library, tmp_path).run()

    assert all(check.ok for check in checks), checks
    found = _by_name(checks)
    assert set(found) == {
        "configuration",
        "library",
        "disk space",
        "ffsubsync",
        "state",
        "run lock",
        "opensubtitles",
    }
    assert "2 film folder(s)" in found["library"].detail
    assert "12/20 download(s) left today" in found["opensubtitles"].detail


def test_missing_configuration_is_reported_and_dependent_checks_skipped(
    library: Path, tmp_path: Path
) -> None:
    checks = _by_name(
        _doctor(library, tmp_path, config_error="missing: alass (not on PATH)").run()
    )

    assert not checks["configuration"].ok
    assert "alass" in checks["configuration"].detail
    assert "opensubtitles" not in checks
    assert checks["library"].ok


def test_missing_library_fails_and_skips_disk_space(tmp_path: Path) -> None:
    checks = _by_name(_doctor(tmp_path / "nowhere", tmp_path).run())

    assert not checks["library"].ok
    assert "disk space" not in checks


def test_not_enough_room_for_the_largest_video_fails(
    library: Path, tmp_path: Path
) -> None:
    checks = _by_name(_doctor(library, tmp_path, free=GIB // 2).run())

    assert not checks["disk space"].ok


def test_login_failure_is_reported(library: Path, tmp_path: Path) -> None:
    account = FakeAccount(AuthenticationError("bad password"))

    checks = _by_name(_doctor(library, tmp_path, account=account).run())

    assert not checks["opensubtitles"].ok
    assert "bad password" in checks["opensubtitles"].detail


def test_running_fetch_subs_is_reported(library: Path, tmp_path: Path) -> None:
    with RunLock(tmp_path / "state"):
        checks = _by_name(_doctor(library, tmp_path).run())

    assert not checks["run lock"].ok


def test_corrupt_state_file_is_reported(library: Path, tmp_path: Path) -> None:
    (tmp_path / "state").mkdir()
    (tmp_path / "state" / "state.json").write_text("{oops", encoding="utf-8")

    checks = _by_name(_doctor(library, tmp_path).run())

    assert not checks["state"].ok


def test_missing_ffsubsync_is_reported(library: Path, tmp_path: Path) -> None:
    checks = _by_name(_doctor(library, tmp_path, has_ffsubsync=False).run())

    assert not checks["ffsubsync"].ok
