"""A French subtitle file offered by OpenSubtitles for one film.

Field names follow the API's subtitle attributes, as verified in
``docs/opensubtitles-api.md``.
"""

from dataclasses import dataclass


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

    @property
    def is_excluded_kind(self) -> bool:
        """Tell whether the spec excludes this file: SDH, machine or AI translated."""
        return self.hearing_impaired or self.machine_translated or self.ai_translated
