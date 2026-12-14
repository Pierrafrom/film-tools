"""Export subtitles worth sharing back to OpenSubtitles (spec R26, R29).

Two kinds qualify: a downloaded subtitle this tool corrected for the local
video, and a local ``Subs/`` file that was embedded. Until the REST API
accepts uploads (spec Q2), each one is exported to ``<state>/upload/<film>/``
with an ``info.json`` holding what the official web uploader asks for. The
export is unfiltered: the web uploader runs its own duplicate check.
"""

import json
import logging
from collections.abc import Callable
from pathlib import Path
from typing import Any

from fetch_subs.library import FilmFolder, scan_library
from fetch_subs.nfo import ImdbId
from fetch_subs.pipeline import LOCAL_LABEL
from fetch_subs.state import FilmState, StateStore

logger = logging.getLogger(__name__)

UNKNOWN_AUTHOR = "original author unknown"
INFO_NAME = "info.json"
LANGUAGE = "fr"

ImdbResolver = Callable[[FilmFolder], ImdbId | None]


def _kind(state: FilmState) -> str | None:
    """Return ``corrected`` or ``local`` if the film qualifies (R26), else None."""
    embedded = state.embedded
    if embedded is None:
        return None
    if embedded.source == LOCAL_LABEL:
        return "local"
    return "corrected" if embedded.corrected else None


class UploadExporter:
    """Write the upload bundle of every qualifying film."""

    def __init__(
        self, state: StateStore, upload_dir: Path, resolve_imdb: ImdbResolver
    ) -> None:
        """Configure the exporter.

        Args:
            state: Memory of previous runs (embedded source, pre-mux hash).
            upload_dir: ``<state>/upload``.
            resolve_imdb: IMDb id of a film folder (nfo, then the API).
        """
        self._state = state
        self._dir = upload_dir
        self._resolve_imdb = resolve_imdb

    def export(self, library: Path, film_filter: str | None = None) -> list[Path]:
        """Export the qualifying films of ``library``; return their bundle folders."""
        bundles: list[Path] = []
        for folder in scan_library(library, film_filter):
            info = self._info(folder)
            srt = folder.subtitle_target
            if info is None or srt is None or not srt.is_file():
                continue
            bundle = self._dir / folder.name
            bundle.mkdir(parents=True, exist_ok=True)
            (bundle / srt.name).write_bytes(srt.read_bytes())
            text = json.dumps(info, indent=2, ensure_ascii=False)
            (bundle / INFO_NAME).write_text(text, encoding="utf-8")
            logger.info("upload bundle written", extra={"ctx": {"film": folder.name}})
            bundles.append(bundle)
        return bundles

    def _info(self, folder: FilmFolder) -> dict[str, Any] | None:
        state = self._state.film(folder.name)
        kind = _kind(state)
        if kind is None or state.pre_mux is None or state.embedded is None:
            return None
        source_id = None if kind == "local" else int(state.embedded.source)
        attempt = next((a for a in state.attempts if a.file_id == source_id), None)
        uploader = attempt.uploader if attempt else UNKNOWN_AUTHOR
        imdb = self._resolve_imdb(folder)
        comment = (
            f"Resynced to this release. Original subtitle by {uploader}."
            if kind == "corrected"
            else f"Synced to this release. {UNKNOWN_AUTHOR.capitalize()}."
        )
        return {
            "film": folder.name,
            "kind": kind,
            "language": LANGUAGE,
            "imdb_id": str(imdb) if imdb else None,
            "moviehash": state.pre_mux.value,
            "moviebytesize": state.pre_mux.size,
            "release": folder.videos[0].stem if folder.videos else "",
            "source_file_id": source_id,
            "source_release": attempt.release if attempt else None,
            "original_uploader": uploader,
            "comment": comment,
        }
