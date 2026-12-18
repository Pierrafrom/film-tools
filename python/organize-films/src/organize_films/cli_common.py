"""Command-line helpers apart from argument parsing: library lookup, console setup."""

import argparse
import io
import os
import sys
from pathlib import Path

LIBRARY_ENV_VAR = "ORGANIZE_FILMS_LIBRARY"


def resolve_library(
    parser: argparse.ArgumentParser,
    given: Path | None,
    fallback: Path | None = None,
) -> Path:
    """Resolve the library folder from the argument, the environment, or a fallback.

    Args:
        parser: Parser used to report a usage error (exit code ``2``).
        given: Path passed on the command line, if any.
        fallback: Used when neither ``given`` nor ``$ORGANIZE_FILMS_LIBRARY``
            is set; ``None`` makes that situation a usage error.

    Returns:
        The absolute path of an existing directory.
    """
    from_env = os.environ.get(LIBRARY_ENV_VAR)
    candidate = given or (Path(from_env) if from_env else fallback)
    if candidate is None:
        parser.error(f"no library given and ${LIBRARY_ENV_VAR} is not set")
    library = candidate.expanduser().resolve()
    if not library.is_dir():
        parser.error(f"library folder not found: {library}")
    return library


def make_stdout_unicode_safe() -> None:
    """Make the console tolerate characters a cp1252 terminal cannot encode.

    Film titles contain characters (`’`, accents) a cp1252 console cannot
    encode; replacing them beats crashing the logging handler or a listing.
    """
    if isinstance(sys.stdout, io.TextIOWrapper):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
