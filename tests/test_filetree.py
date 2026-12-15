from pathlib import Path

import pytest

from conftest import BuildSizedLibrary
from organize_films.filetree import scan

LIBRARY = {
    "Alpha (2000)/Alpha (2000).mkv": 3000,
    "Alpha (2000)/Subs/Alpha (2000).fr.srt": 100,
    "Beta (2001)/Beta (2001).mkv": 1000,
    "loose.mkv": 2000,
}


def test_folder_size_is_the_sum_of_everything_below(
    build_sized_library: BuildSizedLibrary,
) -> None:
    root = scan(build_sized_library(LIBRARY))

    sizes = {child.name: child.size for child in root.children}
    assert root.size == 6100
    assert sizes == {"Alpha (2000)": 3100, "Beta (2001)": 1000, "loose.mkv": 2000}


def test_counts_cover_every_level(build_sized_library: BuildSizedLibrary) -> None:
    root = scan(build_sized_library(LIBRARY))

    assert root.file_count == 4
    assert root.dir_count == 3  # Alpha, Subs, Beta — the root itself is not counted


def test_empty_folder_has_zero_size(tmp_path: Path) -> None:
    root = scan(tmp_path)

    assert (root.size, root.file_count, root.dir_count, root.children) == (0, 0, 0, ())


def test_scan_does_not_follow_a_symlinked_folder(
    build_sized_library: BuildSizedLibrary, tmp_path: Path
) -> None:
    root_path = build_sized_library({"film.mkv": 500})
    outside = tmp_path / "outside"
    outside.mkdir()
    (outside / "huge.bin").write_bytes(b"x" * 10_000)
    try:
        (root_path / "link").symlink_to(outside, target_is_directory=True)
    except OSError:
        pytest.skip("symlinks need privileges on this machine")

    root = scan(root_path)

    assert root.size < 10_000
