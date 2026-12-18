import json
from pathlib import Path

from conftest import BuildLibrary
from fetch_subs.library import FilmFolder
from fetch_subs.moviehash import MovieHash
from fetch_subs.nfo import ImdbId
from fetch_subs.state import Attempt, AttemptOutcome, StateStore
from fetch_subs.upload import UNKNOWN_AUTHOR, UploadExporter

HASH = MovieHash("0123456789abcdef", 4158566663)
SRT = b"1\n00:00:01,000 --> 00:00:02,000\nBonjour\n"


def _library(build_library: BuildLibrary) -> Path:
    root = build_library(
        [
            "Heat (1995)/Heat (1995) [1080p BluRay].mkv",
            "Alien (1979)/Alien (1979).mkv",
            "Zodiac (2007)/Zodiac (2007).mkv",
            "Mandy (2018)/Mandy (2018).mkv",
        ]
    )
    for film in ("Heat (1995)", "Alien (1979)", "Zodiac (2007)"):
        subs = root / film / "Subs"
        subs.mkdir()
        (subs / f"{film}.fr.srt").write_bytes(SRT)
    return root


def _state(tmp_path: Path) -> StateStore:
    state = StateStore(tmp_path / "state")
    state.record_attempt(
        "Heat (1995)",
        Attempt(11, "Robotmensch", "Heat.1995.BluRay", AttemptOutcome.ACCEPTED),
    )
    state.record_pre_mux("Heat (1995)", HASH)
    state.record_embedded("Heat (1995)", source="11", corrected=True)
    state.record_pre_mux("Alien (1979)", HASH)
    state.record_embedded("Alien (1979)", source="local", corrected=False)
    state.record_pre_mux("Zodiac (2007)", HASH)
    state.record_embedded("Zodiac (2007)", source="12", corrected=False)
    return state


def _exporter(tmp_path: Path) -> UploadExporter:
    def resolve(folder: FilmFolder) -> ImdbId | None:
        return ImdbId(113277)

    return UploadExporter(_state(tmp_path), tmp_path / "state" / "upload", resolve)


def test_exports_corrected_and_local_subtitles_only(
    build_library: BuildLibrary, tmp_path: Path
) -> None:
    exported = _exporter(tmp_path).export(_library(build_library))

    assert [path.name for path in exported] == ["Alien (1979)", "Heat (1995)"]


def test_corrected_export_credits_the_original_uploader(
    build_library: BuildLibrary, tmp_path: Path
) -> None:
    _exporter(tmp_path).export(_library(build_library))

    folder = tmp_path / "state" / "upload" / "Heat (1995)"
    info = json.loads((folder / "info.json").read_text("utf-8"))
    assert (folder / "Heat (1995).fr.srt").read_bytes() == SRT
    assert info == {
        "film": "Heat (1995)",
        "kind": "corrected",
        "language": "fr",
        "imdb_id": "tt0113277",
        "moviehash": "0123456789abcdef",
        "moviebytesize": 4158566663,
        "release": "Heat (1995) [1080p BluRay]",
        "source_file_id": 11,
        "source_release": "Heat.1995.BluRay",
        "original_uploader": "Robotmensch",
        "comment": "Resynced to this release. Original subtitle by Robotmensch.",
    }


def test_local_export_has_unknown_author(
    build_library: BuildLibrary, tmp_path: Path
) -> None:
    _exporter(tmp_path).export(_library(build_library))

    info = json.loads(
        (tmp_path / "state" / "upload" / "Alien (1979)" / "info.json").read_text(
            "utf-8"
        )
    )
    assert info["kind"] == "local"
    assert info["original_uploader"] == UNKNOWN_AUTHOR
    assert info["source_file_id"] is None


def test_film_filter_limits_the_export(
    build_library: BuildLibrary, tmp_path: Path
) -> None:
    exported = _exporter(tmp_path).export(
        _library(build_library), film_filter="Alien (1979)"
    )

    assert [path.name for path in exported] == ["Alien (1979)"]


def test_missing_srt_or_hash_is_not_exported(
    build_library: BuildLibrary, tmp_path: Path
) -> None:
    root = _library(build_library)
    (root / "Heat (1995)" / "Subs" / "Heat (1995).fr.srt").unlink()

    exported = _exporter(tmp_path).export(root)

    assert [path.name for path in exported] == ["Alien (1979)"]
