from dataclasses import dataclass, field, replace
from pathlib import Path

import pytest

from conftest import BuildLibrary
from fetch_subs.candidate import Candidate
from fetch_subs.decision import Action
from fetch_subs.media import MediaInfo, ProbeError, SubtitleTrack
from fetch_subs.moviehash import MovieHash
from fetch_subs.nfo import ImdbId
from fetch_subs.opensubtitles import NetworkError, Quota
from fetch_subs.plan import Reason
from fetch_subs.planner import Planner
from fetch_subs.state import Attempt, AttemptOutcome, StateStore

ENGLISH = MediaInfo(60.0, ("eng",), (), stream_count=2)
FRENCH_AUDIO = MediaInfo(60.0, ("fre",), (), stream_count=2)
WITH_FRENCH = MediaInfo(
    60.0, ("eng",), (SubtitleTrack("fre", forced=False, hearing_impaired=False),), 3
)
HASH = MovieHash("0123456789abcdef", 1000)


def _candidate(file_id: int, release: str = "x", downloads: int = 0) -> Candidate:
    return Candidate(
        file_id=file_id,
        release=release,
        moviehash_match=False,
        from_trusted=False,
        download_count=downloads,
        rating=0.0,
        uploader="someone",
        hearing_impaired=False,
        machine_translated=False,
        ai_translated=False,
        imdb_id=369339,
    )


@dataclass
class FakeSource:
    remaining: int = 20
    results: list[Candidate] = field(default_factory=lambda: [_candidate(1)])
    imdb: ImdbId | None = field(default_factory=lambda: ImdbId(369339))
    fail: bool = False
    searches: list[dict[str, object]] = field(default_factory=list)
    downloads: int = 0

    def quota(self) -> Quota:
        return Quota(remaining=self.remaining, allowed=20)

    def find_imdb_id(self, title: str, year: str) -> ImdbId | None:
        return self.imdb

    def search(self, **criteria: object) -> list[Candidate]:
        if self.fail:
            raise NetworkError("down")
        self.searches.append(criteria)
        return list(self.results)

    def download(self, file_id: int) -> object:
        self.downloads += 1
        raise AssertionError("the planner must never download")


@dataclass
class FakeProbe:
    media: dict[str, MediaInfo] = field(default_factory=dict)

    def probe(self, video: Path) -> MediaInfo:
        info = self.media.get(video.parent.name, ENGLISH)
        if info is None:
            raise ProbeError("broken")
        return info


@pytest.fixture
def state(tmp_path: Path) -> StateStore:
    return StateStore(tmp_path / "state")


def _planner(
    source: FakeSource,
    state: StateStore,
    probe: FakeProbe | None = None,
    locked: frozenset[str] = frozenset(),
) -> Planner:
    return Planner(
        source,
        probe or FakeProbe(),
        state,
        is_locked=lambda video: video.parent.name in locked,
        hasher=lambda _: HASH,
    )


def _snapshot(root: Path) -> dict[Path, bytes]:
    return {p: p.read_bytes() for p in root.rglob("*") if p.is_file()}


def test_plan_is_read_only(
    build_library: BuildLibrary, state: StateStore, tmp_path: Path
) -> None:
    root = build_library(
        ["Heat (1995)/Heat (1995).mkv", "Heat (1995)/x.fetch-subs.tmp.mkv"]
    )
    before = _snapshot(root)
    source = FakeSource()

    plan = _planner(source, state).plan(root)

    assert _snapshot(root) == before
    assert not (tmp_path / "state").exists()
    assert source.downloads == 0
    assert plan.leftovers == (root / "Heat (1995)" / "x.fetch-subs.tmp.mkv",)


def test_source_film_gets_ranked_candidates_from_three_searches(
    build_library: BuildLibrary, state: StateStore
) -> None:
    root = build_library(["Heat (1995)/Heat (1995) [1080p BluRay].mkv"])
    source = FakeSource(
        results=[_candidate(1, "Heat.DVDRip"), _candidate(2, "Heat.1080p.BluRay")]
    )

    [film] = _planner(source, state).plan(root).films

    assert film.action is Action.SOURCE
    assert film.reason is None
    assert [c.file_id for c in film.candidates] == [2, 1]
    assert film.moviehash == HASH
    assert film.imdb_id == ImdbId(369339)
    assert source.searches == [
        {"moviehash": HASH},
        {"imdb_id": ImdbId(369339)},
        {"title": "Heat", "year": "1995"},
    ]


def test_candidates_of_another_film_are_dropped(
    build_library: BuildLibrary, state: StateStore
) -> None:
    root = build_library(["Heat (1995)/Heat (1995).mkv"])
    other = replace(_candidate(1), imdb_id=99)
    same = replace(_candidate(2), imdb_id=369339)
    unknown = replace(_candidate(3), imdb_id=None)

    [film] = (
        _planner(FakeSource(results=[other, same, unknown]), state).plan(root).films
    )

    assert [c.file_id for c in film.candidates] == [2]


def test_imdb_id_is_read_from_nfo_first(
    build_library: BuildLibrary, state: StateStore
) -> None:
    root = build_library(["Heat (1995)/Heat (1995).mkv"])
    (root / "Heat (1995)" / "Heat (1995).nfo").write_text(
        '<movie><uniqueid type="imdb">tt0113277</uniqueid></movie>', encoding="utf-8"
    )

    [film] = _planner(FakeSource(imdb=None), state).plan(root).films

    assert film.imdb_id == ImdbId(113277)


def test_unknown_imdb_id_is_not_found(
    build_library: BuildLibrary, state: StateStore
) -> None:
    root = build_library(["Heat (1995)/Heat (1995).mkv"])

    [film] = _planner(FakeSource(imdb=None), state).plan(root).films

    assert film.reason is Reason.NOT_FOUND


def test_no_candidate_is_no_usable_french(
    build_library: BuildLibrary, state: StateStore
) -> None:
    root = build_library(["Heat (1995)/Heat (1995).mkv"])

    [film] = _planner(FakeSource(results=[]), state).plan(root).films

    assert film.reason is Reason.NO_USABLE_FRENCH


def test_decision_rules_skip_without_network(
    build_library: BuildLibrary, state: StateStore
) -> None:
    root = build_library(
        [
            "Climax (2018)/Climax (2018).mkv",
            "Collateral (2004)/Collateral (2004).mkv",
            "Heat (1995)/Heat (1995).mkv",
        ]
    )
    probe = FakeProbe({"Climax (2018)": FRENCH_AUDIO, "Collateral (2004)": WITH_FRENCH})
    source = FakeSource()

    films = (
        _planner(source, state, probe, locked=frozenset({"Heat (1995)"}))
        .plan(root)
        .films
    )

    assert [f.reason for f in films] == [
        Reason.ORIGINAL_FRENCH,
        Reason.ALREADY_EMBEDDED,
        Reason.LOCKED,
    ]
    assert source.searches == []


def test_folder_problems_are_reported(
    build_library: BuildLibrary, state: StateStore
) -> None:
    root = build_library(
        ["heat.1995/heat.mkv", "Heat (1995)/a.mkv", "Heat (1995)/b.mkv"]
    )

    films = _planner(FakeSource(), state).plan(root).films

    assert {f.reason for f in films} == {Reason.NOT_ORGANIZED, Reason.MULTIPLE_VIDEOS}


def test_unreadable_video_is_skipped(
    build_library: BuildLibrary, state: StateStore
) -> None:
    root = build_library(["Heat (1995)/Heat (1995).mkv"])
    probe = FakeProbe({"Heat (1995)": None})  # type: ignore[dict-item]  # None = broken

    [film] = _planner(FakeSource(), state, probe).plan(root).films

    assert film.reason is Reason.NOT_ORGANIZED
    assert "broken" in film.detail


def test_local_srt_is_planned_local_then_source(
    build_library: BuildLibrary, state: StateStore
) -> None:
    root = build_library(
        ["Heat (1995)/Heat (1995).mkv", "Heat (1995)/Subs/Heat (1995).fr.srt"]
    )

    [film] = _planner(FakeSource(results=[]), state).plan(root).films

    assert film.action is Action.LOCAL_THEN_SOURCE
    assert film.reason is None


def test_network_failure_is_pending(
    build_library: BuildLibrary, state: StateStore
) -> None:
    root = build_library(["Heat (1995)/Heat (1995).mkv"])

    [film] = _planner(FakeSource(fail=True), state).plan(root).films

    assert film.reason is Reason.PENDING_NETWORK


def test_tried_candidates_are_dropped(
    build_library: BuildLibrary, state: StateStore
) -> None:
    root = build_library(["Heat (1995)/Heat (1995).mkv"])
    state.record_attempt(
        "Heat (1995)",
        Attempt(1, "someone", "x", AttemptOutcome.REJECTED, "sync-failed"),
    )

    [film] = (
        _planner(FakeSource(results=[_candidate(1), _candidate(2)]), state)
        .plan(root)
        .films
    )

    assert [c.file_id for c in film.candidates] == [2]


def test_reusable_download_skips_search(
    build_library: BuildLibrary, state: StateStore
) -> None:
    root = build_library(["Heat (1995)/Heat (1995).mkv"])
    state.save_download("Heat (1995)", 9, b"srt")
    state.record_attempt(
        "Heat (1995)", Attempt(9, "someone", "x", AttemptOutcome.ACCEPTED)
    )
    source = FakeSource()

    [film] = _planner(source, state).plan(root).films

    assert film.reusable == 9
    assert source.searches == []
    assert film.expects_pending_quota is False


def test_films_beyond_quota_expect_pending(
    build_library: BuildLibrary, state: StateStore
) -> None:
    root = build_library(["A (2001)/A (2001).mkv", "B (2002)/B (2002).mkv"])

    plan = _planner(FakeSource(remaining=1), state).plan(root)

    assert [f.expects_pending_quota for f in plan.films] == [False, True]
    assert plan.quota == Quota(remaining=1, allowed=20)


def test_forced_candidate_skips_search(
    build_library: BuildLibrary, state: StateStore
) -> None:
    root = build_library(["Heat (1995)/Heat (1995).mkv", "A (2001)/A (2001).mkv"])
    source = FakeSource()

    plan = _planner(source, state).plan(
        root, film_filter="Heat (1995)", forced_candidate=77
    )

    [film] = plan.films
    assert film.forced_candidate == 77
    assert source.searches == []


def test_forced_candidate_needs_a_film(
    build_library: BuildLibrary, state: StateStore
) -> None:
    with pytest.raises(ValueError, match="--film"):
        _planner(FakeSource(), state).plan(build_library([]), forced_candidate=77)


def test_recorded_original_language_overrides_audio_track_one(
    build_library: BuildLibrary, state: StateStore
) -> None:
    root = build_library(["Climax (2018)/Climax (2018).mkv"])
    probe = FakeProbe({"Climax (2018)": ENGLISH})
    state.record_original_language("Climax (2018)", "fre")

    plan = _planner(FakeSource(), state, probe).plan(root)

    assert plan.films[0].reason is Reason.ORIGINAL_FRENCH


def test_plan_points_the_sync_check_at_the_original_audio_track(
    build_library: BuildLibrary, state: StateStore
) -> None:
    root = build_library(["Ran (1985)/Ran (1985).mkv"])
    probe = FakeProbe(
        {"Ran (1985)": MediaInfo(60.0, ("eng", "jpn"), (), stream_count=3)}
    )
    state.record_original_language("Ran (1985)", "jpn")

    plan = _planner(FakeSource(), state, probe).plan(root)

    assert plan.films[0].audio_index == 1
