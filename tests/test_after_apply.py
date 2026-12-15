"""Tests for the after-apply hook (``ORGANIZE_FILMS_AFTER_APPLY``)."""

import subprocess
from pathlib import Path

import pytest

from organize_films.after_apply import (
    AFTER_APPLY_ENV_VAR,
    run_after_apply,
    split_command,
)


class FakeRunner:
    def __init__(self, returncode: int = 0, error: OSError | None = None) -> None:
        self.returncode = returncode
        self.error = error
        self.commands: list[list[str]] = []

    def __call__(self, command: list[str]) -> "subprocess.CompletedProcess[bytes]":
        self.commands.append(command)
        if self.error is not None:
            raise self.error
        return subprocess.CompletedProcess(command, self.returncode)


@pytest.mark.parametrize(
    ("value", "expected"),
    [
        ("fetch-subs --yes", ["fetch-subs", "--yes"]),
        (
            r'"C:\Program Files\uv\uv.exe" run --project C:\Code\fetch-subs fetch-subs',
            [
                r"C:\Program Files\uv\uv.exe",
                "run",
                "--project",
                r"C:\Code\fetch-subs",
                "fetch-subs",
            ],
        ),
        ("  spaced   out  ", ["spaced", "out"]),
    ],
)
def test_command_is_split_keeping_windows_paths(
    value: str, expected: list[str]
) -> None:
    assert split_command(value) == expected


def test_no_hook_configured_runs_nothing(tmp_path: Path) -> None:
    runner = FakeRunner()

    assert run_after_apply(tmp_path, environ={}, runner=runner) is None
    assert runner.commands == []


def test_hook_gets_the_library_as_last_argument(tmp_path: Path) -> None:
    runner = FakeRunner(returncode=1)

    code = run_after_apply(
        tmp_path, environ={AFTER_APPLY_ENV_VAR: "fetch-subs --yes"}, runner=runner
    )

    assert runner.commands == [["fetch-subs", "--yes", str(tmp_path)]]
    assert code == 1


def test_missing_hook_program_is_reported_not_raised(tmp_path: Path) -> None:
    runner = FakeRunner(error=FileNotFoundError("nope"))

    code = run_after_apply(
        tmp_path, environ={AFTER_APPLY_ENV_VAR: "nope"}, runner=runner
    )

    assert code is None
