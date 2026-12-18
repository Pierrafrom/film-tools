import json
from datetime import UTC, datetime
from pathlib import Path

import pytest

from fetch_subs.moviehash import MovieHash
from fetch_subs.state import Attempt, AttemptOutcome, StateStore

FILM = "Collateral (2004)"
NOW = datetime(2026, 12, 14, 20, 0, tzinfo=UTC)


@pytest.fixture
def store(tmp_path: Path) -> StateStore:
    return StateStore(tmp_path / "state", clock=lambda: NOW)


def _attempt(file_id: int, outcome: AttemptOutcome, reason: str = "") -> Attempt:
    return Attempt(
        file_id=file_id,
        uploader="someone",
        release="Collateral.2004",
        outcome=outcome,
        reason=reason,
    )


def test_unknown_film_has_empty_state(store: StateStore) -> None:
    state = store.film(FILM)

    assert state.attempts == ()
    assert state.pre_mux is None
    assert store.tried_ids(FILM) == set()


def test_attempts_persist_across_instances(tmp_path: Path, store: StateStore) -> None:
    store.record_attempt(FILM, _attempt(1, AttemptOutcome.REJECTED, "sync-failed"))
    store.record_attempt(FILM, _attempt(2, AttemptOutcome.ACCEPTED))

    reloaded = StateStore(tmp_path / "state", clock=lambda: NOW)

    assert reloaded.tried_ids(FILM) == {1, 2}
    assert reloaded.film(FILM).attempts[0].reason == "sync-failed"
    assert reloaded.film(FILM).attempts[0].at == NOW.isoformat()


def test_state_file_is_versioned_json(tmp_path: Path, store: StateStore) -> None:
    store.record_attempt(FILM, _attempt(1, AttemptOutcome.REJECTED))

    document = json.loads((tmp_path / "state" / "state.json").read_text("utf-8"))

    assert document["version"] == 1
    assert document["films"][FILM]["attempts"][0]["file_id"] == 1


def test_no_temporary_file_is_left_behind(tmp_path: Path, store: StateStore) -> None:
    store.record_attempt(FILM, _attempt(1, AttemptOutcome.REJECTED))

    assert sorted(p.name for p in (tmp_path / "state").iterdir()) == ["state.json"]


def test_downloads_are_kept_and_found_again(store: StateStore) -> None:
    path = store.save_download(FILM, 42, b"srt bytes")

    assert path.read_bytes() == b"srt bytes"
    assert store.downloaded(FILM, 42) == path
    assert store.downloaded(FILM, 43) is None


def test_accepted_but_not_embedded_download_is_reusable(store: StateStore) -> None:
    store.save_download(FILM, 7, b"x")
    store.record_attempt(FILM, _attempt(7, AttemptOutcome.ACCEPTED))

    assert store.reusable_download(FILM) == 7

    store.record_embedded(FILM, source="7", corrected=False)

    assert store.reusable_download(FILM) is None


def test_pre_mux_hash_is_recorded(store: StateStore) -> None:
    store.record_pre_mux(FILM, MovieHash("16f4c2f39b807b96", 8000498052))

    assert store.film(FILM).pre_mux == MovieHash("16f4c2f39b807b96", 8000498052)


def test_embedded_source_is_recorded(store: StateStore) -> None:
    store.record_embedded(FILM, source="local", corrected=True)

    embedded = store.film(FILM).embedded
    assert embedded is not None
    assert (embedded.source, embedded.corrected) == ("local", True)


def test_original_is_preserved_once(store: StateStore) -> None:
    first = store.preserve_original(FILM, "local", b"v1")
    again = store.preserve_original(FILM, "local", b"v1")

    assert first == again
    assert first.name == "local.srt"


def test_different_original_never_overwrites(store: StateStore) -> None:
    first = store.preserve_original(FILM, "local", b"v1")
    second = store.preserve_original(FILM, "local", b"v2")

    assert first.read_bytes() == b"v1"
    assert second.read_bytes() == b"v2"
    assert second.name == "local-20261214T200000Z.srt"


def test_films_listed_with_state(store: StateStore) -> None:
    store.record_embedded(FILM, source="3", corrected=True)

    assert store.films() == (FILM,)


def test_corrupted_state_file_raises(tmp_path: Path) -> None:
    (tmp_path / "state").mkdir()
    (tmp_path / "state" / "state.json").write_text("{oops", encoding="utf-8")

    with pytest.raises(ValueError, match="state.json"):
        StateStore(tmp_path / "state")


def test_original_language_override_persists(tmp_path: Path, store: StateStore) -> None:
    store.record_original_language("Disco Boy (2023)", "FRE")

    reloaded = StateStore(tmp_path / "state")

    assert reloaded.film("Disco Boy (2023)").original_language == "fre"


def test_override_keeps_existing_attempts(store: StateStore) -> None:
    store.record_attempt("Heat (1995)", _attempt(1, AttemptOutcome.REJECTED))

    store.record_original_language("Heat (1995)", "eng")

    assert len(store.film("Heat (1995)").attempts) == 1
