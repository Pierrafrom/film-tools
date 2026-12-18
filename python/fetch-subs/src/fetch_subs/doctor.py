"""``fetch-subs doctor``: check the environment before a run (spec R30).

Every check runs on its own and reports one line, so a single call lists
everything that would make a run fail. Checks that need the configuration
(state, lock, account) are left out when the configuration itself fails.
"""

import shutil
from collections.abc import Callable
from contextlib import AbstractContextManager
from dataclasses import dataclass
from importlib.util import find_spec
from pathlib import Path
from typing import Protocol

from fetch_subs.config import ConfigurationError, Credentials, Settings
from fetch_subs.library import scan_library
from fetch_subs.mux import FREE_SPACE_MARGIN, GIB
from fetch_subs.opensubtitles import OpenSubtitlesClient, OpenSubtitlesError, Quota
from fetch_subs.run_lock import is_run_in_progress
from fetch_subs.state import StateStore


@dataclass(frozen=True, slots=True)
class Check:
    """One diagnostic: what was checked, whether it is fine, and why."""

    name: str
    ok: bool
    detail: str


class Account(Protocol):
    """The part of `OpenSubtitlesClient` the doctor uses."""

    def login(self) -> None:
        """Log in with the configured credentials."""
        ...

    def quota(self) -> Quota:
        """Return today's downloads."""
        ...


AccountFactory = Callable[[Credentials], AbstractContextManager[Account]]


def _free_bytes(path: Path) -> int:
    return shutil.disk_usage(path).free


class Doctor:
    """Run every environment check for one library."""

    def __init__(
        self,
        library: Path,
        *,
        load_settings: Callable[[], Settings] = Settings.from_environment,
        open_account: AccountFactory = OpenSubtitlesClient,
        has_module: Callable[[str], bool] = lambda name: find_spec(name) is not None,
        free_space: Callable[[Path], int] = _free_bytes,
    ) -> None:
        """Configure the checks; every collaborator is injectable for tests.

        Args:
            library: Library root to check.
            load_settings: Reads env vars and binaries (R24).
            open_account: Opens an OpenSubtitles client for the credentials.
            has_module: Tells whether a Python module is importable.
            free_space: Free bytes on a folder's volume.
        """
        self._library = library
        self._load_settings = load_settings
        self._open_account = open_account
        self._has_module = has_module
        self._free_space = free_space

    def run(self) -> list[Check]:
        """Return every check, configuration first."""
        local = [*self._library_checks(), self._ffsubsync()]
        try:
            settings = self._load_settings()
        except ConfigurationError as error:
            return [Check("configuration", False, str(error)), *local]
        configured = Check(
            "configuration", True, "ffmpeg, ffprobe, alass and OPENSUBTITLES_* found"
        )
        return [
            configured,
            *local,
            self._state(settings.state_dir),
            self._lock(settings.state_dir),
            self._account(settings.credentials),
        ]

    def _library_checks(self) -> list[Check]:
        if not self._library.is_dir():
            return [Check("library", False, f"{self._library} is not a folder")]
        folders = scan_library(self._library)
        library = Check(
            "library", True, f"{len(folders)} film folder(s) in {self._library}"
        )
        sizes = [video.stat().st_size for f in folders for video in f.videos]
        needed = max(sizes, default=0) + FREE_SPACE_MARGIN
        free = self._free_space(self._library)
        detail = (
            f"{free / GIB:.1f} GiB free, the largest video needs {needed / GIB:.1f} GiB"
        )
        return [library, Check("disk space", free >= needed, detail)]

    def _ffsubsync(self) -> Check:
        if self._has_module("ffsubsync"):
            return Check("ffsubsync", True, "importable")
        return Check("ffsubsync", False, "not installed: run `uv sync`")

    @staticmethod
    def _state(state_dir: Path) -> Check:
        try:
            films = StateStore(state_dir).films()
        except ValueError as error:
            return Check("state", False, str(error))
        return Check("state", True, f"{len(films)} film(s) remembered in {state_dir}")

    @staticmethod
    def _lock(state_dir: Path) -> Check:
        if is_run_in_progress(state_dir):
            return Check("run lock", False, "another fetch-subs run is in progress")
        return Check("run lock", True, "no run in progress")

    def _account(self, credentials: Credentials) -> Check:
        try:
            with self._open_account(credentials) as account:
                account.login()
                quota = account.quota()
        except OpenSubtitlesError as error:
            return Check("opensubtitles", False, str(error))
        detail = f"logged in, {quota.remaining}/{quota.allowed} download(s) left today"
        return Check("opensubtitles", True, detail)


def run_doctor(library: Path) -> list[Check]:
    """Run the doctor with the real environment."""
    return Doctor(library).run()
