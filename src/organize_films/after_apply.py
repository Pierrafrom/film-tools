"""Optional command run after organizing, e.g. to fetch subtitles.

``ORGANIZE_FILMS_AFTER_APPLY`` holds a command line; when set, it runs after
every run that may have changed the library (not ``--dry-run``, not
cancelled), with the library path appended as its last argument. Its exit
code is logged but never changes organize-films' own exit code.
"""

import logging
import os
import shlex
import subprocess
from collections.abc import Callable, Mapping
from pathlib import Path

AFTER_APPLY_ENV_VAR = "ORGANIZE_FILMS_AFTER_APPLY"

Runner = Callable[[list[str]], "subprocess.CompletedProcess[bytes]"]

logger = logging.getLogger(__name__)


def _run(command: list[str]) -> "subprocess.CompletedProcess[bytes]":
    # Argument list, no shell; the console is inherited so the hook can talk.
    return subprocess.run(command, check=False)


def split_command(value: str) -> list[str]:
    """Split a command line, keeping Windows backslashes and quoted spaces.

    POSIX splitting would eat the backslashes of Windows paths; non-POSIX
    splitting keeps them but also keeps the quotes, which are stripped here.
    """
    return [token.strip('"') for token in shlex.split(value, posix=False)]


def run_after_apply(
    library: Path,
    environ: Mapping[str, str] = os.environ,
    runner: Runner = _run,
) -> int | None:
    """Run the configured after-apply command on ``library``, if any.

    Args:
        library: Library root, passed as the command's last argument.
        environ: Environment to read the command from; injectable for tests.
        runner: Process runner; injectable for tests.

    Returns:
        The command's exit code, or ``None`` when no command is configured
        or it could not be started.
    """
    value = environ.get(AFTER_APPLY_ENV_VAR, "").strip()
    if not value:
        return None
    command = [*split_command(value), str(library)]
    logger.info(
        "After apply: %s", " ".join(command), extra={"ctx": {"command": command}}
    )
    try:
        completed = runner(command)
    except OSError as error:
        logger.error(
            "After-apply command could not start: %s",
            error,
            extra={"ctx": {"command": command}},
        )
        return None
    if completed.returncode != 0:
        logger.warning(
            "After-apply command exited with %d",
            completed.returncode,
            extra={"ctx": {"command": command, "exit_code": completed.returncode}},
        )
    return completed.returncode
