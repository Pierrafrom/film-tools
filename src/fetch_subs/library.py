"""Find the film folders of an `organize-films` library (spec R1, R2, R20).

Reads the file system only. A film folder is canonical when its name is
exactly ``FilmIdentity.folder_name()`` of what `parse_media_name` reads from
it; folders ending in ``(Collection)`` hold film folders one level down.
"""

import logging
import re
from dataclasses import dataclass, field
from pathlib import Path

from organize_films.constants import (
    COLLECTION_SUFFIX,
    NFO_EXTENSION,
    SUBTITLES_DIRECTORY,
    VIDEO_EXTENSIONS,
)
from organize_films.naming import FilmIdentity, parse_media_name

from fetch_subs.mux import TEMP_MARKER
from fetch_subs.plan import Reason

logger = logging.getLogger(__name__)

SUBTITLE_LANGUAGE = "fr"
_QUALITY = re.compile(r"\[([^\]]+)\]\s*$")


@dataclass(frozen=True, slots=True)
class FilmFolder:
    """One film folder and the files that matter to subtitles."""

    name: str
    path: Path
    identity: FilmIdentity | None
    videos: tuple[Path, ...] = field(default_factory=tuple)
    leftovers: tuple[Path, ...] = field(default_factory=tuple)
    local_srt: Path | None = None
    nfo: Path | None = None

    @property
    def problem(self) -> Reason | None:
        """Return why the folder cannot be processed, or None."""
        if self.identity is None:
            return Reason.NOT_ORGANIZED
        if len(self.videos) > 1:
            return Reason.MULTIPLE_VIDEOS
        return None

    @property
    def video(self) -> Path | None:
        """Return the single video, or None if there are several."""
        return self.videos[0] if len(self.videos) == 1 else None

    @property
    def quality(self) -> str:
        """Return the bracketed quality tag of the video name (R6), or ``""``."""
        if not self.videos:
            return ""
        match = _QUALITY.search(self.videos[0].stem)
        return match.group(1) if match else ""

    @property
    def subtitle_target(self) -> Path | None:
        """Return ``Subs/Title (Year).fr.srt`` (whether or not it exists)."""
        if self.identity is None:
            return None
        name = self.identity.subtitle_name(SUBTITLE_LANGUAGE, ".srt")
        return self.path / SUBTITLES_DIRECTORY / name


def _canonical_identity(name: str) -> FilmIdentity | None:
    parsed = parse_media_name(name)
    if parsed is None or parsed.identity.folder_name() != name:
        return None
    return parsed.identity


def _read_folder(folder: Path) -> FilmFolder | None:
    files = sorted(entry for entry in folder.iterdir() if entry.is_file())
    leftovers = tuple(f for f in files if TEMP_MARKER in f.name)
    videos = tuple(
        f
        for f in files
        if f.suffix.lower() in VIDEO_EXTENSIONS and TEMP_MARKER not in f.name
    )
    if not videos:
        logger.debug(
            "folder without video ignored", extra={"ctx": {"folder": folder.name}}
        )
        return None
    identity = _canonical_identity(folder.name)
    if identity is None:
        return FilmFolder(folder.name, folder, None, videos, leftovers)
    srt = (
        folder / SUBTITLES_DIRECTORY / identity.subtitle_name(SUBTITLE_LANGUAGE, ".srt")
    )
    nfo = folder / f"{identity.folder_name()}{NFO_EXTENSION}"
    return FilmFolder(
        folder.name,
        folder,
        identity,
        videos,
        leftovers,
        local_srt=srt if srt.is_file() else None,
        nfo=nfo if nfo.is_file() else None,
    )


def _film_directories(root: Path) -> list[Path]:
    directories: list[Path] = []
    for entry in sorted(root.iterdir()):
        if not entry.is_dir():
            continue
        if COLLECTION_SUFFIX.search(entry.name):
            directories.extend(sorted(d for d in entry.iterdir() if d.is_dir()))
        else:
            directories.append(entry)
    return directories


def scan_library(root: Path, film_filter: str | None = None) -> list[FilmFolder]:
    """List the film folders of ``root``, sorted by folder name.

    Args:
        root: Library root.
        film_filter: Keep only the folder with this name (case-insensitive).

    Returns:
        One entry per folder holding at least one video; check
        `FilmFolder.problem` before processing it.
    """
    wanted = film_filter.casefold() if film_filter else None
    films = [
        film
        for directory in _film_directories(root)
        if wanted is None or directory.name.casefold() == wanted
        for film in [_read_folder(directory)]
        if film is not None
    ]
    return sorted(films, key=lambda film: film.name.casefold())


def _has_video(directory: Path) -> bool:
    return any(
        entry.is_file() and entry.suffix.lower() in VIDEO_EXTENSIONS
        for entry in directory.iterdir()
    )


def resolve_folder(folder: Path) -> tuple[Path, str | None]:
    """Turn any folder of a library into a library root and an optional film.

    Used by the Explorer menu (R31): a film folder (or its ``Subs/``) gives
    the library that holds it, above a collection if any, and the film's
    name; any other folder (library root, collection) is a library itself.

    Args:
        folder: Folder chosen by the user.

    Returns:
        ``(library, film)``; ``film`` is ``None`` for a whole library.
    """
    if folder.name.casefold() == SUBTITLES_DIRECTORY.casefold():
        folder = folder.parent
    if not _has_video(folder):
        return folder, None
    library = folder.parent
    if COLLECTION_SUFFIX.search(library.name):
        library = library.parent
    return library, folder.name
