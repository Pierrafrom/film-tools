from pathlib import Path

import pytest

from fetch_subs.config import ConfigurationError, Settings

FULL_ENV = {
    "OPENSUBTITLES_API_KEY": "key",
    "OPENSUBTITLES_USERNAME": "user",
    "OPENSUBTITLES_PASSWORD": "pa$$word",
    "LOCALAPPDATA": r"C:\Users\x\AppData\Local",
}


def _which_all(name: str) -> str | None:
    return f"/bin/{name}"


def test_reads_credentials_binaries_and_state_dir() -> None:
    settings = Settings.from_environment(FULL_ENV, which=_which_all, platform="win32")

    assert settings.credentials.api_key == "key"
    assert settings.credentials.username == "user"
    assert settings.credentials.password == "pa$$word"
    assert settings.binaries.alass == Path("/bin/alass")
    assert settings.state_dir == Path(r"C:\Users\x\AppData\Local") / "fetch-subs"


def test_state_dir_outside_windows_follows_xdg() -> None:
    env = {**FULL_ENV, "XDG_STATE_HOME": "/home/u/.state"}

    settings = Settings.from_environment(env, which=_which_all, platform="linux")

    assert settings.state_dir == Path("/home/u/.state/fetch-subs")


def test_every_missing_item_is_reported_at_once() -> None:
    env = {"OPENSUBTITLES_API_KEY": "key"}

    def which(name: str) -> str | None:
        return None if name == "alass" else f"/bin/{name}"

    with pytest.raises(ConfigurationError) as raised:
        Settings.from_environment(env, which=which, platform="win32")

    message = str(raised.value)
    assert "OPENSUBTITLES_USERNAME" in message
    assert "OPENSUBTITLES_PASSWORD" in message
    assert "alass" in message
    assert "ffmpeg" not in message


def test_blank_variable_counts_as_missing() -> None:
    env = {**FULL_ENV, "OPENSUBTITLES_API_KEY": "  "}

    with pytest.raises(ConfigurationError, match="OPENSUBTITLES_API_KEY"):
        Settings.from_environment(env, which=_which_all, platform="win32")


def test_password_never_appears_in_repr() -> None:
    settings = Settings.from_environment(FULL_ENV, which=_which_all, platform="win32")

    assert "pa$$word" not in repr(settings)
    assert settings.credentials.secrets() == ("pa$$word", "key")
