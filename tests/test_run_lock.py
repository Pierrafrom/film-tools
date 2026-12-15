"""Tests for the single-run lock."""

import subprocess
import sys
from pathlib import Path

import pytest

from fetch_subs.run_lock import RunLock, RunLockedError, is_run_in_progress

HOLD_LOCK = """
import sys, time
from pathlib import Path
from fetch_subs.run_lock import RunLock
with RunLock(Path(sys.argv[1])):
    print("locked", flush=True)
    time.sleep(30)
"""


def test_lock_is_taken_and_released(tmp_path: Path) -> None:
    with RunLock(tmp_path):
        assert is_run_in_progress(tmp_path)

    assert not is_run_in_progress(tmp_path)


def test_second_lock_in_the_same_state_dir_is_refused(tmp_path: Path) -> None:
    with RunLock(tmp_path), pytest.raises(RunLockedError), RunLock(tmp_path, 0):
        pass


def test_lock_creates_the_state_dir(tmp_path: Path) -> None:
    state = tmp_path / "state"

    with RunLock(state):
        assert state.is_dir()


def test_lock_of_a_killed_process_is_free_again(tmp_path: Path) -> None:
    holder = subprocess.Popen(
        [sys.executable, "-c", HOLD_LOCK, str(tmp_path)],
        stdout=subprocess.PIPE,
        text=True,
    )
    try:
        assert holder.stdout is not None
        assert holder.stdout.readline().strip() == "locked"
        assert is_run_in_progress(tmp_path)
    finally:
        holder.kill()
        holder.wait()

    with RunLock(tmp_path):  # the default timeout covers Windows' late release
        pass
