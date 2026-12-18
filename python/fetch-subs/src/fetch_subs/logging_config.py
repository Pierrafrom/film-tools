"""Logging setup: readable console plus a JSONL file, secrets redacted (R23, R24).

The JSONL schema (``ts, level, module, msg, ctx``) is the one of
``organize-films``, whose formatter is reused; filter a run with
``jq 'select(.level == "ERROR")'``.
"""

import json
import logging
import sys
from collections.abc import Sequence
from pathlib import Path

from organize_films.logging_config import JsonlFormatter

PACKAGE_LOGGER_NAME = "fetch_subs"
LOG_FILE_NAME = "fetch-subs.jsonl"
REDACTED = "***"


def log_path(state_dir: Path) -> Path:
    """Return the JSONL log file inside the state directory."""
    return state_dir / "logs" / LOG_FILE_NAME


class _Redactor:
    """Replace every secret, raw or JSON-escaped, in formatted text."""

    def __init__(self, secrets: Sequence[str]) -> None:
        forms = {form for secret in secrets if secret for form in _forms(secret)}
        self._forms = sorted(forms, key=len, reverse=True)

    def __call__(self, text: str) -> str:
        for form in self._forms:
            text = text.replace(form, REDACTED)
        return text


def _forms(secret: str) -> tuple[str, str]:
    return secret, json.dumps(secret, ensure_ascii=False)[1:-1]


class _RedactingJsonlFormatter(JsonlFormatter):
    def __init__(self, redact: _Redactor) -> None:
        super().__init__()
        self._redact = redact

    def format(self, record: logging.LogRecord) -> str:
        """Return the JSON line with secrets replaced."""
        return self._redact(super().format(record))


class _RedactingConsoleFormatter(logging.Formatter):
    def __init__(self, redact: _Redactor) -> None:
        super().__init__("%(message)s")
        self._redact = redact

    def format(self, record: logging.LogRecord) -> str:
        """Return the message with secrets replaced."""
        return self._redact(super().format(record))


def configure_logging(
    log_file: Path, console_level: int, secrets: Sequence[str] = ()
) -> None:
    """Install the console and JSONL handlers on the package logger.

    Safe to call repeatedly: previous handlers are closed and replaced.

    Args:
        log_file: JSONL destination; parent folders are created.
        console_level: Minimum level echoed to stdout (the file gets DEBUG).
        secrets: Values replaced by ``***`` wherever they would be written.
    """
    redact = _Redactor(secrets)
    logger = logging.getLogger(PACKAGE_LOGGER_NAME)
    for handler in list(logger.handlers):
        handler.close()
        logger.removeHandler(handler)
    logger.setLevel(logging.DEBUG)
    logger.propagate = False

    console = logging.StreamHandler(sys.stdout)
    console.setLevel(console_level)
    console.setFormatter(_RedactingConsoleFormatter(redact))
    logger.addHandler(console)

    log_file.parent.mkdir(parents=True, exist_ok=True)
    file = logging.FileHandler(log_file, encoding="utf-8")
    file.setLevel(logging.DEBUG)
    file.setFormatter(_RedactingJsonlFormatter(redact))
    logger.addHandler(file)
