"""Fail loudly if a name fetch-subs reuses from organize-films disappears or changes."""

import argparse
import inspect
import logging
import re
from pathlib import Path

from organize_films import cli_common, constants, locks, logging_config, naming


def test_parse_media_name_exposes_identity_for_canonical_folder() -> None:
    parsed = naming.parse_media_name("Collateral (2004)")

    assert parsed is not None
    assert parsed.identity.folder_name() == "Collateral (2004)"


def test_film_identity_builds_subtitle_and_nfo_names() -> None:
    identity = naming.FilmIdentity(title="Collateral", year="2004")

    assert identity.subtitle_name("fr", ".srt") == "Collateral (2004).fr.srt"
    assert identity.nfo_name() == "Collateral (2004).nfo"


def test_lock_probe_reports_free_file_as_unlocked(tmp_path: Path) -> None:
    video = tmp_path / "video.mkv"
    video.write_bytes(b"data")

    assert locks.is_locked_for_writing(video) is False


def test_constants_used_by_fetch_subs_exist() -> None:
    assert ".mkv" in constants.VIDEO_EXTENSIONS
    assert ".mp4" in constants.VIDEO_EXTENSIONS
    assert constants.SUBTITLES_DIRECTORY == "Subs"
    assert constants.EXTRAS_DIRECTORY_NAME == "Extras"
    assert isinstance(constants.COLLECTION_SUFFIX, re.Pattern)
    assert constants.COLLECTION_SUFFIX.search("Mad Max (Collection)")


def test_cli_helpers_keep_their_signatures() -> None:
    parameters = inspect.signature(cli_common.resolve_library).parameters

    assert list(parameters) == ["parser", "given", "fallback"]
    assert cli_common.LIBRARY_ENV_VAR == "ORGANIZE_FILMS_LIBRARY"
    assert callable(cli_common.make_stdout_unicode_safe)
    assert isinstance(argparse.ArgumentParser(), argparse.ArgumentParser)


def test_jsonl_formatter_is_a_logging_formatter() -> None:
    assert issubclass(logging_config.JsonlFormatter, logging.Formatter)
