from pathlib import Path

from conftest import BuildLibrary
from fetch_subs.library import FilmFolder, resolve_folder, scan_library
from fetch_subs.plan import Reason


def _by_name(folders: list[FilmFolder]) -> dict[str, FilmFolder]:
    return {folder.name: folder for folder in folders}


def test_canonical_film_is_found_with_its_files(build_library: BuildLibrary) -> None:
    root = build_library(
        [
            "Collateral (2004)/Collateral (2004) [1080p].mkv",
            "Collateral (2004)/Collateral (2004).nfo",
            "Collateral (2004)/Subs/Collateral (2004).fr.srt",
        ]
    )

    [film] = scan_library(root)

    assert film.problem is None
    assert film.video == root / "Collateral (2004)" / "Collateral (2004) [1080p].mkv"
    assert film.nfo == root / "Collateral (2004)" / "Collateral (2004).nfo"
    assert (
        film.local_srt
        == root / "Collateral (2004)" / "Subs" / "Collateral (2004).fr.srt"
    )
    assert film.identity is not None
    assert film.identity.title == "Collateral"


def test_missing_nfo_and_srt_are_none(build_library: BuildLibrary) -> None:
    [film] = scan_library(build_library(["Heat (1995)/Heat (1995).mp4"]))

    assert film.nfo is None
    assert film.local_srt is None


def test_non_canonical_folder_is_not_organized(build_library: BuildLibrary) -> None:
    root = build_library(["heat.1995.1080p/heat.mkv", "Heat (1995) extra/heat.mkv"])

    films = scan_library(root)

    assert {film.problem for film in films} == {Reason.NOT_ORGANIZED}


def test_collections_are_entered(build_library: BuildLibrary) -> None:
    root = build_library(
        [
            "Mad Max (Collection)/Mad Max (1979)/Mad Max (1979).mkv",
            "Mad Max (Collection)/Mad Max 2 (1981)/Mad Max 2 (1981).mkv",
        ]
    )

    films = _by_name(scan_library(root))

    assert set(films) == {"Mad Max (1979)", "Mad Max 2 (1981)"}
    assert all(film.problem is None for film in films.values())


def test_extras_and_temp_files_are_not_videos(build_library: BuildLibrary) -> None:
    root = build_library(
        [
            "Heat (1995)/Heat (1995).mkv",
            "Heat (1995)/Heat (1995).fetch-subs.tmp.mkv",
            "Heat (1995)/Extras/Making of.mkv",
        ]
    )

    [film] = scan_library(root)

    assert film.problem is None
    assert film.leftovers == (root / "Heat (1995)" / "Heat (1995).fetch-subs.tmp.mkv",)


def test_several_videos_is_reported(build_library: BuildLibrary) -> None:
    root = build_library(
        ["Heat (1995)/Heat (1995) CD1.mkv", "Heat (1995)/Heat (1995) CD2.mkv"]
    )

    [film] = scan_library(root)

    assert film.problem is Reason.MULTIPLE_VIDEOS
    assert film.video is None


def test_folder_without_video_is_ignored(build_library: BuildLibrary) -> None:
    root = build_library(["Heat (1995)/Heat (1995).nfo", "notes.txt"])

    assert scan_library(root) == []


def test_film_filter_keeps_one_film(build_library: BuildLibrary) -> None:
    root = build_library(
        [
            "Heat (1995)/Heat (1995).mkv",
            "Mad Max (Collection)/Mad Max (1979)/Mad Max (1979).mkv",
        ]
    )

    films = scan_library(root, film_filter="mad max (1979)")

    assert [film.name for film in films] == ["Mad Max (1979)"]


def test_results_are_sorted_by_name(build_library: BuildLibrary) -> None:
    root = build_library(["Zodiac (2007)/z.mkv", "Alien (1979)/a.mkv"])

    assert [film.name for film in scan_library(root)] == [
        "Alien (1979)",
        "Zodiac (2007)",
    ]


def test_quality_tokens_come_from_the_video_name(tmp_path: Path) -> None:
    folder = FilmFolder(
        name="Heat (1995)",
        path=tmp_path,
        identity=None,
        videos=(tmp_path / "Heat (1995) [1080p BluRay x265].mkv",),
    )

    assert folder.quality == "1080p BluRay x265"


def test_film_folder_resolves_to_its_library_and_name(
    build_library: BuildLibrary,
) -> None:
    root = build_library(["Heat (1995)/Heat (1995).mkv"])

    assert resolve_folder(root / "Heat (1995)") == (root, "Heat (1995)")


def test_film_in_a_collection_resolves_to_the_library_root(
    build_library: BuildLibrary,
) -> None:
    root = build_library(["Alien (Collection)/Alien (1979)/Alien (1979).mkv"])

    found = resolve_folder(root / "Alien (Collection)" / "Alien (1979)")

    assert found == (root, "Alien (1979)")


def test_subs_folder_resolves_to_its_film(build_library: BuildLibrary) -> None:
    root = build_library(
        ["Heat (1995)/Heat (1995).mkv", "Heat (1995)/Subs/Heat (1995).fr.srt"]
    )

    assert resolve_folder(root / "Heat (1995)" / "Subs") == (root, "Heat (1995)")


def test_folder_without_video_is_a_whole_library(build_library: BuildLibrary) -> None:
    root = build_library(["Heat (1995)/Heat (1995).mkv"])

    assert resolve_folder(root) == (root, None)
