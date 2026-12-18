from dataclasses import dataclass, field
from pathlib import Path

import pytest

from conftest import BuildLibrary
from fetch_subs.mux import MuxFailure, MuxOutcome
from fetch_subs.refresh import RefreshResult, SubtitleRefresher
from fetch_subs.state import StateStore

FILM = "Heat (1995)"
BROKEN = "1\n00:00:01,000 --> 00:00:02,000\nmon c\x9cur\n\n"
DIALOGUE = "1\n00:00:01,000 --> 00:00:04,000\n- Tu viens ?\n- Non, merci beaucoup.\n\n"
CLEAN = "1\n00:00:01,000 --> 00:00:02,000\nmon cœur\n\n"


@dataclass
class FakeReplacer:
    failure: MuxFailure | None = None
    replaced: list[bytes] = field(default_factory=list)

    def replace(self, video: Path, subtitle: Path) -> MuxOutcome:
        if self.failure is not None:
            return MuxOutcome(False, self.failure, "nope")
        self.replaced.append(subtitle.read_bytes())
        return MuxOutcome(True)


@pytest.fixture
def state(tmp_path: Path) -> StateStore:
    store = StateStore(tmp_path / "state")
    store.record_embedded(FILM, source="1", corrected=False)
    return store


def _library(build_library: BuildLibrary, srt: str | None) -> Path:
    root = build_library([f"{FILM}/{FILM}.mkv"])
    if srt is not None:
        subs = root / FILM / "Subs"
        subs.mkdir()
        (subs / f"{FILM}.fr.srt").write_text(srt, encoding="utf-8")
    return root


def _refresher(
    state: StateStore,
    tmp_path: Path,
    replacer: FakeReplacer,
    *,
    locked: bool = False,
) -> SubtitleRefresher:
    return SubtitleRefresher(
        state, replacer, tmp_path / "work", is_locked=lambda _: locked
    )


def _srt(root: Path) -> Path:
    return root / FILM / "Subs" / f"{FILM}.fr.srt"


@pytest.mark.parametrize("srt", [BROKEN, DIALOGUE])
def test_damaged_or_dialogue_subtitle_is_planned(
    build_library: BuildLibrary, state: StateStore, tmp_path: Path, srt: str
) -> None:
    root = _library(build_library, srt)

    [item] = _refresher(state, tmp_path, FakeReplacer()).plan(root)

    assert item.film == FILM


def test_clean_subtitle_is_not_planned(
    build_library: BuildLibrary, state: StateStore, tmp_path: Path
) -> None:
    root = _library(build_library, CLEAN)

    assert _refresher(state, tmp_path, FakeReplacer()).plan(root) == []


def test_film_not_embedded_by_this_tool_is_not_planned(
    build_library: BuildLibrary, tmp_path: Path
) -> None:
    root = _library(build_library, BROKEN)
    refresher = _refresher(StateStore(tmp_path / "other"), tmp_path, FakeReplacer())

    assert refresher.plan(root) == []


def test_film_without_srt_is_not_planned(
    build_library: BuildLibrary, state: StateStore, tmp_path: Path
) -> None:
    root = _library(build_library, None)

    assert _refresher(state, tmp_path, FakeReplacer()).plan(root) == []


def test_apply_replaces_track_then_srt_and_keeps_the_old_one(
    build_library: BuildLibrary, state: StateStore, tmp_path: Path
) -> None:
    root = _library(build_library, BROKEN)
    replacer = FakeReplacer()
    refresher = _refresher(state, tmp_path, replacer)
    [item] = refresher.plan(root)

    result = refresher.apply(item)

    assert result is RefreshResult.REFRESHED
    assert replacer.replaced == [CLEAN.encode()]
    assert _srt(root).read_bytes() == CLEAN.encode()
    kept = tmp_path / "state" / "originals" / FILM / "pre-refresh.srt"
    assert kept.read_text(encoding="utf-8") == BROKEN


def test_failed_replace_leaves_the_srt(
    build_library: BuildLibrary, state: StateStore, tmp_path: Path
) -> None:
    root = _library(build_library, BROKEN)
    refresher = _refresher(state, tmp_path, FakeReplacer(MuxFailure.TRACK_NOT_FOUND))
    [item] = refresher.plan(root)

    result = refresher.apply(item)

    assert result is RefreshResult.TRACK_NOT_FOUND
    assert _srt(root).read_text(encoding="utf-8") == BROKEN


def test_locked_video_is_not_touched(
    build_library: BuildLibrary, state: StateStore, tmp_path: Path
) -> None:
    root = _library(build_library, BROKEN)
    replacer = FakeReplacer()
    refresher = _refresher(state, tmp_path, replacer, locked=True)
    [item] = refresher.plan(root)

    assert refresher.apply(item) is RefreshResult.LOCKED
    assert replacer.replaced == []


def test_item_describes_the_changes(
    build_library: BuildLibrary, state: StateStore, tmp_path: Path
) -> None:
    root = _library(build_library, BROKEN + DIALOGUE.replace("1\n", "2\n", 1))

    [item] = _refresher(state, tmp_path, FakeReplacer()).plan(root)

    assert (item.cues_before, item.cues_after) == (2, 3)
    assert item.characters_repaired is True
