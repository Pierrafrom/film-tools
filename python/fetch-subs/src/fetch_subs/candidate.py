"""A French subtitle file offered by OpenSubtitles for one film.

Field names follow the API's subtitle attributes, as verified in
``docs/opensubtitles-api.md``.
"""

import re
from dataclasses import dataclass

_FORCED_RELEASE = re.compile(r"\bforc(?:e|é|ed)s?\b", re.IGNORECASE)


@dataclass(frozen=True, slots=True)
class Candidate:
    """One downloadable subtitle file and the facts used to rank it (spec R6)."""

    file_id: int
    release: str
    moviehash_match: bool
    from_trusted: bool
    download_count: int
    rating: float
    uploader: str
    hearing_impaired: bool
    machine_translated: bool
    ai_translated: bool
    imdb_id: int | None = None
    foreign_parts_only: bool = False

    def matches_film(self, imdb_number: int) -> bool:
        """Tell whether the file is attached to this film's IMDb id.

        Title searches also return other films whose name shares words
        (``Days of Being Wild`` -> ``Wild at Heart``) and many files with no
        IMDb id at all; neither can be trusted to be this film.
        """
        return self.imdb_id == imdb_number

    @property
    def is_forced(self) -> bool:
        """Tell whether the file only covers foreign-language parts."""
        return self.foreign_parts_only or bool(_FORCED_RELEASE.search(self.release))

    @property
    def is_excluded_kind(self) -> bool:
        """Tell whether the spec excludes this file (R5).

        SDH, machine or AI translated, and forced (foreign parts only) files
        are excluded: a complete French track is wanted.
        """
        excluded = self.hearing_impaired or self.machine_translated
        return excluded or self.ai_translated or self.is_forced
