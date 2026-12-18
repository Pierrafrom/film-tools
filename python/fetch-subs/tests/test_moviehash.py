from pathlib import Path

import pytest

from fetch_subs.moviehash import MovieHash, compute_moviehash

CHUNK = 65536


def _write(tmp_path: Path, data: bytes) -> Path:
    video = tmp_path / "video.mkv"
    video.write_bytes(data)
    return video


def test_hash_of_zero_file_is_its_size(tmp_path: Path) -> None:
    video = _write(tmp_path, bytes(2 * CHUNK))

    assert compute_moviehash(video) == MovieHash(
        value="0000000000020000", size=2 * CHUNK
    )


def test_hash_adds_little_endian_words_of_head_and_tail(tmp_path: Path) -> None:
    data = bytearray(3 * CHUNK)
    data[0] = 1  # first word of the head
    data[-8] = 2  # first byte of the last word of the tail

    assert (
        compute_moviehash(_write(tmp_path, bytes(data))).value
        == f"{3 * CHUNK + 3:016x}"
    )


def test_middle_of_the_file_is_ignored(tmp_path: Path) -> None:
    data = bytearray(3 * CHUNK)
    data[CHUNK + 8] = 0xFF

    assert compute_moviehash(_write(tmp_path, bytes(data))).value == f"{3 * CHUNK:016x}"


def test_small_file_counts_its_words_in_head_and_tail(tmp_path: Path) -> None:
    data = bytes([1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0])

    assert compute_moviehash(_write(tmp_path, data)).value == f"{16 + 2 * 3:016x}"


def test_sum_wraps_at_64_bits(tmp_path: Path) -> None:
    data = b"\xff" * 8 + bytes(2 * CHUNK - 8)

    expected = (2 * CHUNK + 0xFFFFFFFFFFFFFFFF) % 2**64
    assert compute_moviehash(_write(tmp_path, data)).value == f"{expected:016x}"


def test_empty_file_is_rejected(tmp_path: Path) -> None:
    with pytest.raises(ValueError, match="empty"):
        compute_moviehash(_write(tmp_path, b""))
