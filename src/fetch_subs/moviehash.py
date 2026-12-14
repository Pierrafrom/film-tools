"""OpenSubtitles movie hash: identifies one exact video file (spec R5, R19b).

The hash is the file size plus the sum, as unsigned little-endian 64-bit
words modulo 2**64, of the first and last 64 KiB. A file shorter than
64 KiB has its words counted in both the head and the tail, like the
reference implementations do.
"""

import struct
from dataclasses import dataclass
from pathlib import Path

CHUNK_SIZE = 65536
_WORD = struct.Struct("<Q")
_MASK = 0xFFFFFFFFFFFFFFFF


@dataclass(frozen=True, slots=True)
class MovieHash:
    """A video's OpenSubtitles hash (16 hex digits) and byte size."""

    value: str
    size: int


def _sum_words(data: bytes) -> int:
    padded = data + bytes(-len(data) % _WORD.size)
    return sum(word for (word,) in _WORD.iter_unpack(padded))


def compute_moviehash(video: Path) -> MovieHash:
    """Compute the OpenSubtitles hash of ``video``.

    Args:
        video: Path of the video file.

    Returns:
        The hash and the file size.

    Raises:
        ValueError: If the file is empty (the hash is undefined).
        OSError: If the file cannot be read.
    """
    size = video.stat().st_size
    if size == 0:
        raise ValueError(f"cannot hash an empty file: {video}")
    with video.open("rb") as stream:
        head = stream.read(CHUNK_SIZE)
        stream.seek(max(0, size - CHUNK_SIZE))
        tail = stream.read(CHUNK_SIZE)
    total = (size + _sum_words(head) + _sum_words(tail)) & _MASK
    return MovieHash(value=f"{total:016x}", size=size)
