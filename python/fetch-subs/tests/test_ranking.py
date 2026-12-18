from dataclasses import replace

from fetch_subs.candidate import Candidate
from fetch_subs.ranking import rank_candidates

BASE = Candidate(
    file_id=1,
    release="Collateral",
    moviehash_match=False,
    from_trusted=False,
    download_count=0,
    rating=0.0,
    uploader="someone",
    hearing_impaired=False,
    machine_translated=False,
    ai_translated=False,
)


def _ids(candidates: list[Candidate]) -> list[int]:
    return [candidate.file_id for candidate in candidates]


def test_moviehash_match_wins_over_everything() -> None:
    popular = replace(BASE, file_id=1, download_count=10_000, from_trusted=True)
    matched = replace(BASE, file_id=2, moviehash_match=True)

    assert _ids(rank_candidates([popular, matched], (), set())) == [2, 1]


def test_more_quality_tokens_rank_higher() -> None:
    web = replace(
        BASE, file_id=1, release="Collateral.2004.WEB-DL.x264", download_count=900
    )
    bluray = replace(BASE, file_id=2, release="Collateral 2004 1080p BluRay x265")

    ranked = rank_candidates([web, bluray], ("1080p", "BluRay", "x265"), set())

    assert _ids(ranked) == [2, 1]


def test_quality_tokens_match_across_separators_and_case() -> None:
    dotted = replace(BASE, file_id=1, release="collateral.2004.dd5.1.bluray")
    plain = replace(BASE, file_id=2, release="Collateral", download_count=50)

    assert _ids(rank_candidates([plain, dotted], ("BluRay", "DD5.1"), set())) == [1, 2]


def test_then_trusted_then_downloads_then_rating() -> None:
    rated = replace(BASE, file_id=1, rating=9.0)
    downloaded = replace(BASE, file_id=2, download_count=5)
    trusted = replace(BASE, file_id=3, from_trusted=True)

    assert _ids(rank_candidates([rated, downloaded, trusted], (), set())) == [3, 2, 1]


def test_excluded_kinds_are_filtered_out() -> None:
    kept = replace(BASE, file_id=1)
    sdh = replace(BASE, file_id=2, hearing_impaired=True)
    machine = replace(BASE, file_id=3, machine_translated=True)
    ai = replace(BASE, file_id=4, ai_translated=True)

    assert _ids(rank_candidates([kept, sdh, machine, ai], (), set())) == [1]


def test_forced_files_are_filtered_out() -> None:
    kept = replace(BASE, file_id=1, release="Mandy.2018.1080p.WEBRip")
    flagged = replace(BASE, file_id=2, foreign_parts_only=True)
    named = replace(BASE, file_id=3, release="Mandy.2018.WEB-DL.x264 [Forcés]")
    english = replace(BASE, file_id=4, release="Mandy.2018.FORCED.fr")

    assert _ids(rank_candidates([kept, flagged, named, english], (), set())) == [1]


def test_film_identity_requires_the_same_imdb_id() -> None:
    assert replace(BASE, imdb_id=6998518).matches_film(6998518)
    assert not replace(BASE, imdb_id=99).matches_film(6998518)
    assert not BASE.matches_film(6998518)


def test_already_tried_ids_are_dropped() -> None:
    first = replace(BASE, file_id=1)
    second = replace(BASE, file_id=2)

    assert _ids(rank_candidates([first, second], (), {1})) == [2]


def test_duplicates_are_merged_keeping_the_hash_match() -> None:
    from_imdb = replace(BASE, file_id=7)
    from_hash = replace(BASE, file_id=7, moviehash_match=True)
    other = replace(BASE, file_id=8, download_count=99)

    ranked = rank_candidates([from_imdb, other, from_hash], (), set())

    assert _ids(ranked) == [7, 8]
    assert ranked[0].moviehash_match is True
