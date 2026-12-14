from pathlib import Path

import pytest

from fetch_subs.nfo import ImdbId, read_imdb_id


def _nfo(tmp_path: Path, content: str) -> Path:
    nfo = tmp_path / "Collateral (2004).nfo"
    nfo.write_text(content, encoding="utf-8")
    return nfo


@pytest.mark.parametrize(
    "content",
    [
        '<movie><uniqueid type="imdb" default="true">tt0369339</uniqueid></movie>',
        "<movie><imdbid>tt0369339</imdbid></movie>",
        "https://www.imdb.com/title/tt0369339/",
    ],
)
def test_reads_imdb_id_from_known_forms(tmp_path: Path, content: str) -> None:
    assert read_imdb_id(_nfo(tmp_path, content)) == ImdbId(369339)


def test_uniqueid_of_another_type_is_ignored(tmp_path: Path) -> None:
    content = '<movie><uniqueid type="tmdb">1538</uniqueid></movie>'

    assert read_imdb_id(_nfo(tmp_path, content)) is None


def test_missing_file_gives_none(tmp_path: Path) -> None:
    assert read_imdb_id(tmp_path / "absent.nfo") is None


def test_unreadable_bytes_do_not_crash(tmp_path: Path) -> None:
    nfo = tmp_path / "x.nfo"
    nfo.write_bytes(b"\xff\xfe garbage tt12 tt0369339")

    assert read_imdb_id(nfo) == ImdbId(369339)


def test_imdb_id_formats_with_tt_prefix() -> None:
    assert str(ImdbId(369339)) == "tt0369339"


def test_imdb_id_must_be_positive() -> None:
    with pytest.raises(ValueError, match="positive"):
        ImdbId(0)
