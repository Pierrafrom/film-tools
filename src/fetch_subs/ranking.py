"""Pool, filter and order the subtitle candidates of one film (spec R5, R6, R8)."""

import re
from collections.abc import Collection, Iterable, Sequence

from fetch_subs.candidate import Candidate

_SEPARATORS = re.compile(r"[\s._\-\[\]()]+")


def _normalized(text: str) -> str:
    return f" {_SEPARATORS.sub(' ', text.lower()).strip()} "


def _matched_tokens(release: str, quality_tokens: Sequence[str]) -> int:
    haystack = _normalized(release)
    return sum(1 for token in quality_tokens if _normalized(token) in haystack)


def _merge_duplicates(candidates: Iterable[Candidate]) -> list[Candidate]:
    """Keep one entry per file id, preferring the one found by moviehash."""
    by_id: dict[int, Candidate] = {}
    for candidate in candidates:
        known = by_id.get(candidate.file_id)
        if known is None or (candidate.moviehash_match and not known.moviehash_match):
            by_id[candidate.file_id] = candidate
    return list(by_id.values())


def rank_candidates(
    candidates: Iterable[Candidate],
    quality_tokens: Sequence[str],
    tried_ids: Collection[int],
) -> list[Candidate]:
    """Return the usable candidates, best first.

    Excluded kinds (SDH, machine/AI translated) and already tried file ids
    are dropped, duplicates from the pooled searches are merged, then the
    order is strictly lexicographic: moviehash match, quality tokens of the
    local video found in the release name, trusted uploader, download
    count, rating.

    Args:
        candidates: Results of every search mode for the film, pooled.
        quality_tokens: Tokens of the local video's quality string
            (``1080p``, ``BluRay``...), the original release name being
            gone after ``organize-films``.
        tried_ids: File ids already downloaded for this film.
    """
    usable = [
        candidate
        for candidate in _merge_duplicates(candidates)
        if not candidate.is_excluded_kind and candidate.file_id not in tried_ids
    ]
    return sorted(
        usable,
        key=lambda candidate: (
            not candidate.moviehash_match,
            -_matched_tokens(candidate.release, quality_tokens),
            not candidate.from_trusted,
            -candidate.download_count,
            -candidate.rating,
        ),
    )
