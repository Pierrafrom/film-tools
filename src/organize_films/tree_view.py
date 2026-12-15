"""Text rendering of a scanned tree: sorted tree view and ranked flat list."""

import os
from collections.abc import Iterator, Sequence
from dataclasses import dataclass
from enum import StrEnum

from organize_films.filetree import Node

BYTES_PER_UNIT = 1024
SIZE_UNITS = ("B", "KB", "MB", "GB", "TB")
DATE_FORMAT = "%Y-%m-%d %H:%M"
DATE_WIDTH = 16  # len("2026-10-19 14:05")
DEFAULT_LIST_DEPTH = 1
BRANCH, LAST_BRANCH = "├── ", "└── "
PIPE, BLANK = "│   ", "    "


class SortKey(StrEnum):
    """Ordering of siblings; each key has its natural direction (see below)."""

    SIZE = "size"  # biggest first
    NAME = "name"  # A to Z, case-insensitive
    DATE = "date"  # newest first


class SizeColumn(StrEnum):
    """Which kinds of entry get a size printed."""

    ALL = "all"
    FOLDERS = "folders"
    FILES = "files"
    NONE = "none"

    def shows(self, node: Node) -> bool:
        """Tell whether ``node`` gets a size under this setting."""
        match self:
            case SizeColumn.ALL:
                return True
            case SizeColumn.FOLDERS:
                return node.is_dir
            case SizeColumn.FILES:
                return not node.is_dir
            case SizeColumn.NONE:
                return False


@dataclass(frozen=True, slots=True)
class ViewOptions:
    """Everything that shapes a listing.

    Attributes:
        sort: Sibling ordering.
        reverse: Flip the natural direction of ``sort``.
        folders_only: Hide files.
        sizes: Which entries get a size.
        show_date: Print the last modification time.
        exact_bytes: Print raw byte counts instead of KB/MB/GB.
        max_depth: Levels shown below the root; ``None`` means the view's default.
        top: Keep only this many entries (per folder in a tree, overall in a list).
    """

    sort: SortKey = SortKey.SIZE
    reverse: bool = False
    folders_only: bool = False
    sizes: SizeColumn = SizeColumn.ALL
    show_date: bool = True
    exact_bytes: bool = False
    max_depth: int | None = None
    top: int | None = None


@dataclass(frozen=True, slots=True)
class _Row:
    size: str
    date: str
    label: str


def format_size(size: int, *, exact: bool = False) -> str:
    """Format a byte count for humans (``1.50 GB``) or exactly (``1 610 612 736 B``)."""
    if exact:
        return f"{size:,}".replace(",", " ") + " B"
    value, unit_index = float(size), 0
    while value >= BYTES_PER_UNIT and unit_index < len(SIZE_UNITS) - 1:
        value /= BYTES_PER_UNIT
        unit_index += 1
    if unit_index == 0:
        return f"{size} B"
    return f"{value:.2f} {SIZE_UNITS[unit_index]}"


class TreeView:
    """Render a scanned tree according to a set of :class:`ViewOptions`."""

    def __init__(self, options: ViewOptions) -> None:
        """Store the options; rendering itself is stateless."""
        self._options = options

    def render_tree(self, root: Node) -> list[str]:
        """Render ``root`` as a tree, siblings sorted at every level."""
        rows = [self._row(root, str(root.path) + os.sep)]
        rows.extend(self._tree_rows(root, "", 1))
        return self._align(rows)

    def render_list(self, root: Node) -> list[str]:
        """Render the entries below ``root`` as one ranked list of relative paths.

        Unlike the tree, ordering is global: with ``--sort size`` the biggest
        entries of the whole scanned depth come first, wherever they live.
        """
        depth = self._options.max_depth or DEFAULT_LIST_DEPTH
        entries = self._ordered(list(self._descendants(root, depth)))
        shown, hidden = self._split_top(entries)
        rows = [self._row(root, str(root.path) + os.sep)]
        rows.extend(self._row(node, self._relative(root, node)) for node in shown)
        if hidden:
            rows.append(_Row("", "", f"… {hidden} more"))
        return self._align(rows)

    def summary(self, root: Node) -> str:
        """One line with the total size and the file and folder counts."""
        size = format_size(root.size, exact=self._options.exact_bytes)
        return f"Total: {size} — {root.file_count} file(s), {root.dir_count} folder(s)"

    def _tree_rows(self, node: Node, indent: str, depth: int) -> Iterator[_Row]:
        limit = self._options.max_depth
        if limit is not None and depth > limit:
            return
        shown, hidden = self._split_top(self._ordered(node.children))
        for index, child in enumerate(shown):
            is_last = index == len(shown) - 1 and not hidden
            branch = LAST_BRANCH if is_last else BRANCH
            yield self._row(child, indent + branch + self._display_name(child))
            if child.is_dir:
                yield from self._tree_rows(
                    child, indent + (BLANK if is_last else PIPE), depth + 1
                )
        if hidden:
            yield _Row("", "", f"{indent}{LAST_BRANCH}… {hidden} more")

    def _descendants(self, node: Node, depth: int) -> Iterator[Node]:
        if depth == 0:
            return
        for child in node.children:
            yield child
            yield from self._descendants(child, depth - 1)

    def _ordered(self, nodes: Sequence[Node]) -> list[Node]:
        visible = [n for n in nodes if n.is_dir or not self._options.folders_only]
        reverse = self._options.reverse
        match self._options.sort:
            case SortKey.SIZE:
                return sorted(visible, key=lambda n: n.size, reverse=not reverse)
            case SortKey.DATE:
                return sorted(visible, key=lambda n: n.modified, reverse=not reverse)
            case SortKey.NAME:
                return sorted(visible, key=lambda n: n.name.casefold(), reverse=reverse)

    def _split_top(self, ordered: list[Node]) -> tuple[list[Node], int]:
        top = self._options.top
        if top is None or len(ordered) <= top:
            return ordered, 0
        return ordered[:top], len(ordered) - top

    def _row(self, node: Node, label: str) -> _Row:
        size = ""
        if self._options.sizes.shows(node):
            size = format_size(node.size, exact=self._options.exact_bytes)
        date = node.modified.strftime(DATE_FORMAT) if self._options.show_date else ""
        return _Row(size, date, label)

    @staticmethod
    def _display_name(node: Node) -> str:
        return node.name + os.sep if node.is_dir else node.name

    @staticmethod
    def _relative(root: Node, node: Node) -> str:
        relative = str(node.path.relative_to(root.path))
        return relative + os.sep if node.is_dir else relative

    def _align(self, rows: list[_Row]) -> list[str]:
        size_width = max((len(row.size) for row in rows), default=0)
        lines = []
        for row in rows:
            columns = []
            if self._options.sizes is not SizeColumn.NONE:
                columns.append(row.size.rjust(size_width))
            if self._options.show_date:
                columns.append(row.date.ljust(DATE_WIDTH))
            columns.append(row.label)
            lines.append("  ".join(columns).rstrip())
        return lines
