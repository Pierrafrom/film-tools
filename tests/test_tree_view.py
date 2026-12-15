import os
import re

import pytest

from conftest import BuildSizedLibrary
from organize_films.filetree import Node, scan
from organize_films.tree_view import (
    SizeColumn,
    SortKey,
    TreeView,
    ViewOptions,
    format_size,
)

LIBRARY = {
    "Alpha (2000)/Alpha (2000).mkv": 3000,
    "Alpha (2000)/Subs/Alpha (2000).fr.srt": 100,
    "Beta (2001)/Beta (2001).mkv": 1000,
    "loose.mkv": 2000,
}


@pytest.fixture
def root(build_sized_library: BuildSizedLibrary) -> Node:
    return scan(build_sized_library(LIBRARY))


def names(lines: list[str]) -> list[str]:
    """Last whitespace-separated label of each line, tree glyphs stripped."""
    return [re.sub(r"^[│├└─ ]+", "", line.split("  ")[-1]) for line in lines]


@pytest.mark.parametrize(
    ("size", "expected"),
    [
        (0, "0 B"),
        (1023, "1023 B"),
        (1024, "1.00 KB"),
        (1536, "1.50 KB"),
        (1024**3, "1.00 GB"),
        (5 * 1024**4, "5.00 TB"),
        (5000 * 1024**4, "5000.00 TB"),
    ],
)
def test_format_size_uses_binary_units(size: int, expected: str) -> None:
    assert format_size(size) == expected


def test_format_size_exact_prints_grouped_bytes() -> None:
    assert format_size(1_610_612_736, exact=True) == "1 610 612 736 B"


def test_list_ranks_direct_entries_biggest_first(root: Node) -> None:
    lines = TreeView(ViewOptions(show_date=False)).render_list(root)

    assert names(lines)[1:] == [
        "Alpha (2000)" + os.sep,
        "loose.mkv",
        "Beta (2001)" + os.sep,
    ]


def test_list_depth_ranks_across_levels(root: Node) -> None:
    lines = TreeView(ViewOptions(max_depth=2, show_date=False)).render_list(root)

    labels = [line.split("  ")[-1] for line in lines[1:]]
    assert labels[0] == "Alpha (2000)" + os.sep
    assert "Alpha (2000)" + os.sep + "Alpha (2000).mkv" in labels
    assert "Alpha (2000)" + os.sep + "Subs" + os.sep in labels
    assert (
        "Alpha (2000)" + os.sep + "Subs" + os.sep + "Alpha (2000).fr.srt" not in labels
    )


def test_tree_sorts_every_level_by_size(root: Node) -> None:
    lines = TreeView(ViewOptions(show_date=False)).render_tree(root)

    assert names(lines)[1:] == [
        "Alpha (2000)" + os.sep,
        "Alpha (2000).mkv",
        "Subs" + os.sep,
        "Alpha (2000).fr.srt",
        "loose.mkv",
        "Beta (2001)" + os.sep,
        "Beta (2001).mkv",
    ]


def test_tree_draws_connectors_and_indentation(root: Node) -> None:
    lines = TreeView(ViewOptions(sizes=SizeColumn.NONE, show_date=False)).render_tree(
        root
    )

    assert lines[1] == "├── Alpha (2000)" + os.sep
    assert lines[2] == "│   ├── Alpha (2000).mkv"
    assert lines[3] == "│   └── Subs" + os.sep
    assert lines[-1] == "    └── Beta (2001).mkv"


def test_folders_only_hides_files(root: Node) -> None:
    lines = TreeView(ViewOptions(folders_only=True, show_date=False)).render_tree(root)

    assert names(lines)[1:] == [
        "Alpha (2000)" + os.sep,
        "Subs" + os.sep,
        "Beta (2001)" + os.sep,
    ]


def test_sort_by_name_is_alphabetical_and_reverse_flips_it(root: Node) -> None:
    options = ViewOptions(sort=SortKey.NAME, max_depth=1, show_date=False)
    reversed_options = ViewOptions(
        sort=SortKey.NAME, reverse=True, max_depth=1, show_date=False
    )

    ascending = names(TreeView(options).render_tree(root))[1:]
    descending = names(TreeView(reversed_options).render_tree(root))[1:]

    assert ascending == ["Alpha (2000)" + os.sep, "Beta (2001)" + os.sep, "loose.mkv"]
    assert descending == ascending[::-1]


def test_reverse_size_puts_the_smallest_first(root: Node) -> None:
    options = ViewOptions(reverse=True, show_date=False)

    lines = TreeView(options).render_list(root)

    assert names(lines)[1] == "Beta (2001)" + os.sep


def test_depth_limits_tree_levels(root: Node) -> None:
    lines = TreeView(ViewOptions(max_depth=1, show_date=False)).render_tree(root)

    assert names(lines)[1:] == [
        "Alpha (2000)" + os.sep,
        "loose.mkv",
        "Beta (2001)" + os.sep,
    ]


def test_top_keeps_the_biggest_and_reports_the_rest(root: Node) -> None:
    lines = TreeView(ViewOptions(top=1, max_depth=1, show_date=False)).render_tree(root)

    assert names(lines)[1:] == ["Alpha (2000)" + os.sep, "… 2 more"]


@pytest.mark.parametrize(
    ("sizes", "folder_has_size", "file_has_size"),
    [
        (SizeColumn.ALL, True, True),
        (SizeColumn.FOLDERS, True, False),
        (SizeColumn.FILES, False, True),
        (SizeColumn.NONE, False, False),
    ],
)
def test_size_column_selects_folders_and_files(
    root: Node, sizes: SizeColumn, folder_has_size: bool, file_has_size: bool
) -> None:
    options = ViewOptions(sizes=sizes, max_depth=1, show_date=False)

    lines = TreeView(options).render_tree(root)

    folder_line = next(line for line in lines if "Beta (2001)" in line)
    file_line = next(line for line in lines if "loose.mkv" in line)
    assert bool(re.search(r"\d+ B|KB", folder_line)) is folder_has_size
    assert bool(re.search(r"\d+ B|KB", file_line)) is file_has_size


def test_dates_are_shown_by_default_and_hideable(root: Node) -> None:
    with_date = TreeView(ViewOptions(max_depth=1)).render_list(root)
    without_date = TreeView(ViewOptions(max_depth=1, show_date=False)).render_list(root)

    assert re.search(r"\d{4}-\d{2}-\d{2} \d{2}:\d{2}", with_date[1])
    assert not re.search(r"\d{4}-\d{2}-\d{2}", without_date[1])


def test_summary_reports_total_size_and_counts(root: Node) -> None:
    summary = TreeView(ViewOptions()).summary(root)

    assert summary == "Total: 5.96 KB — 4 file(s), 3 folder(s)"


def test_summary_can_print_exact_bytes(root: Node) -> None:
    summary = TreeView(ViewOptions(exact_bytes=True)).summary(root)

    assert summary == "Total: 6 100 B — 4 file(s), 3 folder(s)"
