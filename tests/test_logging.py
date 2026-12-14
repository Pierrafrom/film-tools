import json
import logging
from pathlib import Path

import pytest

from fetch_subs.logging_config import PACKAGE_LOGGER_NAME, configure_logging, log_path


@pytest.fixture
def log_file(tmp_path: Path) -> Path:
    return tmp_path / "logs" / "fetch-subs.jsonl"


def _lines(path: Path) -> list[dict[str, object]]:
    for handler in logging.getLogger(PACKAGE_LOGGER_NAME).handlers:
        handler.flush()
    return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines()]


def test_records_are_written_as_jsonl_with_context(log_file: Path) -> None:
    configure_logging(log_file, logging.WARNING)

    logging.getLogger("fetch_subs.planner").info("planned", extra={"ctx": {"films": 3}})

    (record,) = _lines(log_file)
    assert record["msg"] == "planned"
    assert record["module"] == "fetch_subs.planner"
    assert record["ctx"] == {"films": 3}


def test_secrets_are_redacted_in_file_and_console(
    log_file: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    configure_logging(log_file, logging.INFO, secrets=('pa$$"word', "TOKEN123"))

    logging.getLogger("fetch_subs.x").warning(
        'login with pa$$"word', extra={"ctx": {"token": "TOKEN123"}}
    )

    text = log_file.read_text(encoding="utf-8")
    assert "pa$$" not in text
    assert "TOKEN123" not in text
    assert "***" in text
    assert "TOKEN123" not in capsys.readouterr().out


def test_reconfiguring_replaces_handlers(log_file: Path) -> None:
    configure_logging(log_file, logging.INFO)
    configure_logging(log_file, logging.INFO)

    assert len(logging.getLogger(PACKAGE_LOGGER_NAME).handlers) == 2


def test_log_path_lives_in_state_dir(tmp_path: Path) -> None:
    assert log_path(tmp_path) == tmp_path / "logs" / "fetch-subs.jsonl"
