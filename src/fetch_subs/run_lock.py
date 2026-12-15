"""One run at a time per state directory.

Two concurrent runs would each keep their own copy of ``state.json`` in
memory and overwrite the other's writes. The lock is an operating-system
lock on ``<state>/run.lock``: the OS drops it when the holding process
ends, even when it is killed, so a crashed run never blocks the next one.
Windows releases the lock of a killed process asynchronously, so taking
the lock retries for a short while before giving up.
"""

import sys
import time
from pathlib import Path
from types import TracebackType
from typing import IO, Self

LOCK_FILE_NAME = "run.lock"
ACQUIRE_TIMEOUT_S = 2.0
_RETRY_INTERVAL_S = 0.1


class RunLockedError(RuntimeError):
    """Another fetch-subs run holds the lock."""


def _try_lock(handle: IO[bytes]) -> bool:
    """Take a non-blocking exclusive lock on ``handle``; tell whether it worked."""
    try:
        if sys.platform == "win32":
            import msvcrt

            msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
        else:
            import fcntl

            fcntl.flock(handle.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError:
        return False
    return True


def _unlock(handle: IO[bytes]) -> None:
    if sys.platform == "win32":
        import msvcrt

        handle.seek(0)
        msvcrt.locking(handle.fileno(), msvcrt.LK_UNLCK, 1)
    else:
        import fcntl

        fcntl.flock(handle.fileno(), fcntl.LOCK_UN)


class RunLock:
    """Context manager holding the run lock of one state directory."""

    def __init__(self, state_dir: Path, timeout_s: float = ACQUIRE_TIMEOUT_S) -> None:
        """Prepare the lock of ``state_dir`` (taken on ``__enter__``).

        Args:
            state_dir: State directory to protect.
            timeout_s: How long to retry before deciding another run holds it.
        """
        self._path = state_dir / LOCK_FILE_NAME
        self._timeout = timeout_s
        self._handle: IO[bytes] | None = None

    def __enter__(self) -> Self:
        """Take the lock.

        Raises:
            RunLockedError: If another process holds it.
        """
        self._path.parent.mkdir(parents=True, exist_ok=True)
        handle = self._path.open("a+b")
        handle.seek(0)
        deadline = time.monotonic() + self._timeout
        while not (locked := _try_lock(handle)) and time.monotonic() < deadline:
            time.sleep(_RETRY_INTERVAL_S)
        if not locked:
            handle.close()
            raise RunLockedError(
                f"another fetch-subs run is in progress ({self._path})"
            )
        self._handle = handle
        return self

    def __exit__(
        self,
        exc_type: type[BaseException] | None,
        exc: BaseException | None,
        traceback: TracebackType | None,
    ) -> None:
        """Release the lock."""
        if self._handle is not None:
            _unlock(self._handle)
            self._handle.close()
            self._handle = None


def is_run_in_progress(state_dir: Path) -> bool:
    """Tell whether a run currently holds the lock of ``state_dir``."""
    if not (state_dir / LOCK_FILE_NAME).exists():
        return False
    try:
        with RunLock(state_dir, timeout_s=0):
            return False
    except RunLockedError:
        return True
