"""Run settings: credentials, external binaries and the state directory (spec R24).

Everything is read once, up front, and every missing item is reported in
one error, so the CLI exits with code 2 before any network call.
"""

import os
import shutil
import sys
from collections.abc import Callable, Mapping
from dataclasses import dataclass, field
from pathlib import Path

APP_DIRECTORY_NAME = "fetch-subs"
API_KEY_VAR = "OPENSUBTITLES_API_KEY"
USERNAME_VAR = "OPENSUBTITLES_USERNAME"
PASSWORD_VAR = "OPENSUBTITLES_PASSWORD"  # noqa: S105 — a variable *name*, not a secret
REQUIRED_BINARIES = ("ffmpeg", "ffprobe", "alass")

Which = Callable[[str], str | None]


class ConfigurationError(RuntimeError):
    """A required environment variable or executable is missing."""


@dataclass(frozen=True, slots=True)
class Credentials:
    """OpenSubtitles account and consumer key; never shown in ``repr``."""

    api_key: str = field(repr=False)
    username: str
    password: str = field(repr=False)

    def secrets(self) -> tuple[str, ...]:
        """Return the values that must never reach a log."""
        return (self.password, self.api_key)


@dataclass(frozen=True, slots=True)
class Binaries:
    """Resolved paths of the external tools."""

    ffmpeg: Path
    ffprobe: Path
    alass: Path


@dataclass(frozen=True, slots=True)
class Settings:
    """Everything a run needs from its environment."""

    credentials: Credentials
    binaries: Binaries
    state_dir: Path

    @classmethod
    def from_environment(
        cls,
        environ: Mapping[str, str] = os.environ,
        which: Which = shutil.which,
        platform: str = sys.platform,
    ) -> "Settings":
        """Read the settings, failing with every missing item listed.

        Args:
            environ: Environment mapping; injectable for tests.
            which: Executable lookup (``shutil.which``); injectable for tests.
            platform: ``sys.platform`` value; injectable for tests.

        Raises:
            ConfigurationError: If a variable is unset or blank, or a binary
                is not on ``PATH``.
        """
        values = {
            name: environ.get(name, "").strip()
            for name in (API_KEY_VAR, USERNAME_VAR, PASSWORD_VAR)
        }
        tools = {name: which(name) for name in REQUIRED_BINARIES}
        missing = [name for name, value in values.items() if not value]
        missing += [f"{name} (not on PATH)" for name, path in tools.items() if not path]
        if missing:
            raise ConfigurationError("missing: " + ", ".join(missing))
        return cls(
            credentials=Credentials(
                api_key=values[API_KEY_VAR],
                username=values[USERNAME_VAR],
                password=values[PASSWORD_VAR],
            ),
            binaries=Binaries(
                **{name: Path(str(path)) for name, path in tools.items()}
            ),
            state_dir=_state_dir(environ, platform),
        )


def _state_dir(environ: Mapping[str, str], platform: str) -> Path:
    """Return ``%LOCALAPPDATA%/fetch-subs`` on Windows, the XDG state dir elsewhere."""
    if platform.startswith("win"):
        local = environ.get("LOCALAPPDATA")
        base = Path(local) if local else Path.home() / "AppData" / "Local"
        return base / APP_DIRECTORY_NAME
    state_home = environ.get("XDG_STATE_HOME")
    base = Path(state_home) if state_home else Path.home() / ".local" / "state"
    return base / APP_DIRECTORY_NAME
