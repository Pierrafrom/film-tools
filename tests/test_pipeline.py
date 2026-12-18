from dataclasses import dataclass, field, replace
from pathlib import Path

import pytest

from conftest import BuildLibrary
from fetch_subs.candidate import Candidate
from fetch_subs.decision import Action
from fetch_subs.library import FilmFolder, scan_library
from fetch_subs.moviehash import MovieHash
from fetch_subs.mux import MuxFailure, MuxOutcome
from fetch_subs.opensubtitles import Download, NetworkError, QuotaExceededError
from fetch_subs.pipeline import FilmPipeline, QuotaBudget
from fetch_subs.plan import Reason
from fetch_subs.planner import FilmPlan
from fetch_subs.state import Attempt, AttemptOutcome, StateStore
from fetch_subs.sync import Measurement, SyncVerdict

HASH = MovieHash("0123456789abcdef", 1000)
CLEAN = "1\n00:00:01,000 --> 00:00:02,000\nBonjour\n\n2\n00:00:03,000 --> 00:00:04,000\nSalut\n"
SDH = "1\n00:00:01,000 --> 00:00:02,000\n[Musique]\n\n2\n00:00:03,000 --> 00:00:04,000\n(Rires)\n"
BAD = CLEAN.replace("Bonjour", "Ailleurs")
LOST = CLEAN.replace("Bonjour", "Bonjo\ufffdr")
NORMALIZED = (CLEAN + "\n").encode()
CORRECTED = b"1\n00:00:01,500 --> 00:00:02,500\nBonjour\n\n"
DIALOGUE = "1\n00:00:01,000 --> 00:00:04,000\n- Bonjour ?\n- Salut, ça va bien.\n"


def _candidate(file_id: int) -> Candidate:
    return Candidate(
        file_id=file_id,
        release="rel",
        moviehash_match=False,
        from_trusted=False,
        download_count=0,
        rating=0.0,
        uploader=f"up{file_id}",
        hearing_impaired=False,
        machine_translated=False,
        ai_translated=False,
    )


@dataclass
class FakeDownloader:
    contents: dict[int, str] = field(default_factory=dict)
    error: Exception | None = None
    calls: list[int] = field(default_factory=list)

    def download(self, file_id: int) -> Download:
        self.calls.append(file_id)
        if self.error is not None:
            raise self.error
        text = self.contents.get(file_id, CLEAN)
        return Download(file_id, text.encode("utf-8"), remaining=10)


@dataclass
class FakeSync:
    """Pass subtitles containing ``passing_word``; ``corrected`` writes a new output."""

    passing_word: str | None = "Bonjour"
    corrected: bool = False
    checked: list[str] = field(default_factory=list)
    audio_indexes: list[int] = field(default_factory=list)

    def check(self, video: Path, subtitle: Path, audio_index: int = 0) -> SyncVerdict:
        text = subtitle.read_text(encoding="utf-8")
        self.checked.append(text)
        self.audio_indexes.append(audio_index)
        step = Measurement("a", 0.0, 1.0, None)
        if self.passing_word is None or self.passing_word not in text:
            return SyncVerdict(False, None, (step,), None)
        if not self.corrected:
            return SyncVerdict(True, "original", (step,), None)
        output = subtitle.with_name("fixed.srt")
        output.write_bytes(CORRECTED)
        return SyncVerdict(True, "alass", (step,), output)


@dataclass
class FakeMuxer:
    failure: MuxFailure | None = None
    embedded: list[bytes] = field(default_factory=list)

    def embed(self, video: Path, subtitle: Path) -> MuxOutcome:
        if self.failure is not None:
            return MuxOutcome(False, self.failure, "nope")
        self.embedded.append(subtitle.read_bytes())
        return MuxOutcome(True)


@dataclass
class Rig:
    downloader: FakeDownloader = field(default_factory=FakeDownloader)
    sync: FakeSync = field(default_factory=FakeSync)
    muxer: FakeMuxer = field(default_factory=FakeMuxer)
    locked: bool = False
    budget: QuotaBudget = field(default_factory=lambda: QuotaBudget(5))

    def pipeline(self, state: StateStore, work: Path) -> FilmPipeline:
        return FilmPipeline(
            self.downloader,
            self.sync,
            self.muxer,
            state,
            work,
            is_locked=lambda _: self.locked,
            hasher=lambda _: HASH,
        )


@pytest.fixture
def state(tmp_path: Path) -> StateStore:
    return StateStore(tmp_path / "state")


@pytest.fixture
def folder(build_library: BuildLibrary) -> FilmFolder:
    root = build_library(["Heat (1995)/Heat (1995).mkv"])
    [film] = scan_library(root)
    return film


def _with_local_srt(folder: FilmFolder, text: str) -> FilmFolder:
    _srt(folder).parent.mkdir()
    _srt(folder).write_text(text, encoding="utf-8")
    [rescanned] = scan_library(folder.path.parent)
    return rescanned


def _source_plan(folder: FilmFolder, *ids: int) -> FilmPlan:
    return FilmPlan(
        folder,
        action=Action.SOURCE,
        moviehash=HASH,
        candidates=tuple(_candidate(i) for i in ids),
    )


def _srt(folder: FilmFolder) -> Path:
    target = folder.subtitle_target
    assert target is not None
    return target


def test_first_passing_candidate_is_embedded_and_written(
    folder: FilmFolder, state: StateStore, tmp_path: Path
) -> None:
    rig = Rig()

    outcome = rig.pipeline(state, tmp_path / "w").apply(
        _source_plan(folder, 1, 2), rig.budget
    )

    assert outcome.reason is Reason.EMBEDDED
    assert rig.downloader.calls == [1]
    assert rig.muxer.embedded == [NORMALIZED]
    assert _srt(folder).read_bytes() == NORMALIZED
    embedded = state.film(folder.name).embedded
    assert embedded is not None
    assert (embedded.source, embedded.corrected) == ("1", False)
    assert state.film(folder.name).pre_mux == HASH
    assert rig.budget.remaining == 10


def test_corrected_subtitle_keeps_original_aside(
    folder: FilmFolder, state: StateStore, tmp_path: Path
) -> None:
    rig = Rig(sync=FakeSync(corrected=True))

    outcome = rig.pipeline(state, tmp_path / "w").apply(
        _source_plan(folder, 1), rig.budget
    )

    assert outcome.reason is Reason.EMBEDDED
    assert _srt(folder).read_bytes() == CORRECTED
    original = tmp_path / "state" / "originals" / folder.name / "1.srt"
    assert original.read_bytes() == NORMALIZED


def test_dialogue_cue_is_embedded_one_cue_per_speaker(
    folder: FilmFolder, state: StateStore, tmp_path: Path
) -> None:
    rig = Rig(downloader=FakeDownloader({1: DIALOGUE}))

    outcome = rig.pipeline(state, tmp_path / "w").apply(
        _source_plan(folder, 1), rig.budget
    )

    assert outcome.reason is Reason.EMBEDDED
    assert "- Bonjour ?" in rig.sync.checked[0]
    embedded = rig.muxer.embedded[0].decode("utf-8")
    assert "\nBonjour ?\n\n2\n" in embedded
    assert _srt(folder).read_bytes() == rig.muxer.embedded[0]


def test_rejected_candidates_then_next_one(
    folder: FilmFolder, state: StateStore, tmp_path: Path
) -> None:
    rig = Rig(downloader=FakeDownloader({1: SDH, 2: "garbage", 3: BAD}))

    outcome = rig.pipeline(state, tmp_path / "w").apply(
        _source_plan(folder, 1, 2, 3, 4), rig.budget
    )

    assert outcome.reason is Reason.SYNC_FAILED
    assert rig.downloader.calls == [1, 2, 3]
    reasons = [a.reason for a in state.film(folder.name).attempts]
    assert reasons == ["hearing-impaired", "unparsable", "sync-failed"]
    assert [t.result for t in outcome.candidates] == reasons
    assert not _srt(folder).exists()


def test_corrupted_characters_reject_the_candidate(
    folder: FilmFolder, state: StateStore, tmp_path: Path
) -> None:
    rig = Rig(downloader=FakeDownloader({1: LOST}))

    outcome = rig.pipeline(state, tmp_path / "w").apply(
        _source_plan(folder, 1), rig.budget
    )

    assert outcome.reason is Reason.NO_USABLE_FRENCH
    reasons = [a.reason for a in state.film(folder.name).attempts]
    assert reasons == ["bad-encoding"]
    assert [t.result for t in outcome.candidates] == reasons
    assert not _srt(folder).exists()


def test_only_unusable_files_is_no_usable_french(
    folder: FilmFolder, state: StateStore, tmp_path: Path
) -> None:
    rig = Rig(downloader=FakeDownloader({1: SDH}))

    outcome = rig.pipeline(state, tmp_path / "w").apply(
        _source_plan(folder, 1), rig.budget
    )

    assert outcome.reason is Reason.NO_USABLE_FRENCH


def test_empty_budget_is_pending_quota(
    folder: FilmFolder, state: StateStore, tmp_path: Path
) -> None:
    rig = Rig(budget=QuotaBudget(0))

    outcome = rig.pipeline(state, tmp_path / "w").apply(
        _source_plan(folder, 1), rig.budget
    )

    assert outcome.reason is Reason.PENDING_QUOTA
    assert rig.downloader.calls == []


def test_quota_error_empties_budget(
    folder: FilmFolder, state: StateStore, tmp_path: Path
) -> None:
    rig = Rig(downloader=FakeDownloader(error=QuotaExceededError("406")))

    outcome = rig.pipeline(state, tmp_path / "w").apply(
        _source_plan(folder, 1), rig.budget
    )

    assert outcome.reason is Reason.PENDING_QUOTA
    assert rig.budget.remaining == 0


def test_network_error_is_pending_network(
    folder: FilmFolder, state: StateStore, tmp_path: Path
) -> None:
    rig = Rig(downloader=FakeDownloader(error=NetworkError("down")))

    outcome = rig.pipeline(state, tmp_path / "w").apply(
        _source_plan(folder, 1), rig.budget
    )

    assert outcome.reason is Reason.PENDING_NETWORK


def test_local_srt_passing_needs_no_download(
    folder: FilmFolder, state: StateStore, tmp_path: Path
) -> None:
    folder = _with_local_srt(folder, CLEAN)
    rig = Rig()
    plan = FilmPlan(
        folder, action=Action.LOCAL_THEN_SOURCE, candidates=(_candidate(1),)
    )

    outcome = rig.pipeline(state, tmp_path / "w").apply(plan, rig.budget)

    assert outcome.reason is Reason.EMBEDDED
    assert rig.downloader.calls == []
    embedded = state.film(folder.name).embedded
    assert embedded is not None
    assert embedded.source == "local"


def test_failing_local_srt_falls_through_and_is_preserved(
    folder: FilmFolder, state: StateStore, tmp_path: Path
) -> None:
    folder = _with_local_srt(folder, BAD)
    rig = Rig()
    plan = FilmPlan(
        folder, action=Action.LOCAL_THEN_SOURCE, candidates=(_candidate(1),)
    )

    outcome = rig.pipeline(state, tmp_path / "w").apply(plan, rig.budget)

    assert outcome.reason is Reason.EMBEDDED
    assert [t.result for t in outcome.candidates] == ["sync-failed", "embedded"]
    assert _srt(folder).read_bytes() == NORMALIZED
    kept = tmp_path / "state" / "originals" / folder.name / "local.srt"
    assert kept.read_text(encoding="utf-8") == BAD


def test_cap_of_three_downloads(
    folder: FilmFolder, state: StateStore, tmp_path: Path
) -> None:
    rig = Rig(sync=FakeSync(passing_word=None))

    rig.pipeline(state, tmp_path / "w").apply(
        _source_plan(folder, 1, 2, 3, 4, 5), rig.budget
    )

    assert rig.downloader.calls == [1, 2, 3]


def test_kept_download_is_not_downloaded_again(
    folder: FilmFolder, state: StateStore, tmp_path: Path
) -> None:
    state.save_download(folder.name, 7, CLEAN.encode())
    state.record_attempt(folder.name, _accepted(7))
    rig = Rig()

    outcome = rig.pipeline(state, tmp_path / "w").apply(
        FilmPlan(folder, action=Action.SOURCE, reusable=7), rig.budget
    )

    assert outcome.reason is Reason.EMBEDDED
    assert rig.downloader.calls == []


def test_forced_candidate_is_downloaded(
    folder: FilmFolder, state: StateStore, tmp_path: Path
) -> None:
    rig = Rig()

    outcome = rig.pipeline(state, tmp_path / "w").apply(
        FilmPlan(folder, action=Action.SOURCE, forced_candidate=42), rig.budget
    )

    assert outcome.reason is Reason.EMBEDDED
    assert rig.downloader.calls == [42]


@pytest.mark.parametrize(
    ("failure", "reason"),
    [
        (MuxFailure.DISK_SPACE, Reason.DISK_SPACE),
        (MuxFailure.VERIFY_MISMATCH, Reason.MUX_FAILED),
    ],
)
def test_mux_failure_keeps_accepted_download_for_next_run(
    folder: FilmFolder,
    state: StateStore,
    tmp_path: Path,
    failure: MuxFailure,
    reason: Reason,
) -> None:
    rig = Rig(muxer=FakeMuxer(failure=failure))

    outcome = rig.pipeline(state, tmp_path / "w").apply(
        _source_plan(folder, 1, 2), rig.budget
    )

    assert outcome.reason is reason
    assert rig.downloader.calls == [1]
    assert not _srt(folder).exists()
    assert state.reusable_download(folder.name) == 1


def test_lock_is_rechecked(
    folder: FilmFolder, state: StateStore, tmp_path: Path
) -> None:
    rig = Rig(locked=True)

    outcome = rig.pipeline(state, tmp_path / "w").apply(
        _source_plan(folder, 1), rig.budget
    )

    assert outcome.reason is Reason.LOCKED
    assert rig.downloader.calls == []


def test_settled_plan_is_reported_as_is(
    folder: FilmFolder, state: StateStore, tmp_path: Path
) -> None:
    rig = Rig()
    plan = FilmPlan(folder, reason=Reason.ALREADY_EMBEDDED)

    outcome = rig.pipeline(state, tmp_path / "w").apply(plan, rig.budget)

    assert outcome.reason is Reason.ALREADY_EMBEDDED
    assert outcome.film == folder.name


def test_leftover_temp_files_are_deleted(
    build_library: BuildLibrary, state: StateStore, tmp_path: Path
) -> None:
    root = build_library(
        ["Heat (1995)/Heat (1995).mkv", "Heat (1995)/Heat (1995).fetch-subs.tmp.mkv"]
    )
    [folder] = scan_library(root)
    rig = Rig()

    rig.pipeline(state, tmp_path / "w").apply(_source_plan(folder, 1), rig.budget)

    assert not folder.leftovers[0].exists()


def test_attempt_outcomes_are_recorded(
    folder: FilmFolder, state: StateStore, tmp_path: Path
) -> None:
    rig = Rig()

    rig.pipeline(state, tmp_path / "w").apply(_source_plan(folder, 1), rig.budget)

    [attempt] = state.film(folder.name).attempts
    assert (attempt.file_id, attempt.uploader, attempt.outcome) == (
        1,
        "up1",
        AttemptOutcome.ACCEPTED,
    )


def _accepted(file_id: int) -> Attempt:
    return Attempt(file_id, "up", "rel", AttemptOutcome.ACCEPTED)


def test_sync_check_uses_the_plan_audio_track(
    folder: FilmFolder, state: StateStore, tmp_path: Path
) -> None:
    rig = Rig()
    plan = replace(_source_plan(folder, 1), audio_index=2)

    rig.pipeline(state, tmp_path / "w").apply(plan, rig.budget)

    assert rig.sync.audio_indexes == [2]
