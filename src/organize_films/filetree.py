"""Read-only scan of a directory tree into an immutable, size-aware model."""

import os
import stat
from dataclasses import dataclass
from datetime import UTC, datetime
from pathlib import Path


@dataclass(frozen=True, slots=True)
class Node:
    """A file or a folder with its cumulative size.

    Attributes:
        path: Absolute path of the entry.
        is_dir: Whether the entry is a folder (a node) rather than a file (a leaf).
        size: Size in bytes; for a folder, the sum of everything below it.
        modified: Last modification time.
        file_count: Number of files at or below this entry (``1`` for a file).
        dir_count: Number of folders strictly below this entry.
        children: Direct entries of a folder, in no particular order.
    """

    path: Path
    is_dir: bool
    size: int
    modified: datetime
    file_count: int
    dir_count: int
    children: tuple["Node", ...] = ()

    @property
    def name(self) -> str:
        """Final path component, or the whole path for a drive root."""
        return self.path.name or str(self.path)


def scan(root: Path) -> Node:
    """Measure ``root`` and everything below it without modifying anything.

    Symlinks and Windows junctions are listed but never followed, so a loop
    or a link to another volume cannot inflate the totals. Entries that
    cannot be read (permissions, a file vanishing mid-scan) are skipped.

    Args:
        root: Existing directory to measure.

    Returns:
        The root node, with the full tree attached.
    """
    return _scan_directory(root, _local_time(root.stat().st_mtime))


def _scan_directory(path: Path, modified: datetime, *, descend: bool = True) -> Node:
    children = tuple(_scan_children(path)) if descend else ()
    return Node(
        path=path,
        is_dir=True,
        size=sum(child.size for child in children),
        modified=modified,
        file_count=sum(child.file_count for child in children),
        dir_count=sum(child.dir_count + child.is_dir for child in children),
        children=children,
    )


def _scan_children(directory: Path) -> list[Node]:
    try:
        entries = list(os.scandir(directory))
    except OSError:
        return []
    nodes: list[Node] = []
    for entry in entries:
        try:
            nodes.append(_scan_entry(entry))
        except OSError:
            continue
    return nodes


def _scan_entry(entry: os.DirEntry[str]) -> Node:
    info = entry.stat(follow_symlinks=False)
    path = Path(entry.path)
    modified = _local_time(info.st_mtime)
    if entry.is_dir(follow_symlinks=False):
        return _scan_directory(path, modified, descend=not _is_reparse_point(info))
    return Node(
        path=path,
        is_dir=False,
        size=info.st_size,
        modified=modified,
        file_count=1,
        dir_count=0,
    )


def _local_time(timestamp: float) -> datetime:
    return datetime.fromtimestamp(timestamp, tz=UTC).astimezone()


def _is_reparse_point(info: os.stat_result) -> bool:
    # Windows junctions are directories that `is_dir(follow_symlinks=False)`
    # still reports as real folders; only the reparse-point attribute gives
    # them away. The attribute does not exist on POSIX, hence the default.
    attributes = getattr(info, "st_file_attributes", 0)
    return bool(attributes & stat.FILE_ATTRIBUTE_REPARSE_POINT)
