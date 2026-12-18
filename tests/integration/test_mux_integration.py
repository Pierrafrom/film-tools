"""Real ffmpeg/ffprobe round trip on a generated clip (run with ``-m integration``)."""

import shutil
import subprocess
from pathlib import Path

import pytest

from fetch_subs.media import MediaProbe
from fetch_subs.mux import Muxer

pytestmark = pytest.mark.integration

FFMPEG = shutil.which("ffmpeg")
FFPROBE = shutil.which("ffprobe")
SRT = "1\n00:00:00,500 --> 00:00:01,500\nBonjour à tous\n"


def _clip(path: Path) -> None:
    assert FFMPEG is not None
    subprocess.run(
        [
            FFMPEG, "-v", "error", "-y",
            "-f", "lavfi", "-i", "color=c=black:s=160x90:d=3",
            "-f", "lavfi", "-i", "sine=frequency=440:duration=3",
            "-metadata:s:a:0", "language=eng",
            "-c:v", "libx264", "-c:a", "aac", "-shortest", str(path),
        ],
        check=True,
    )  # fmt: skip


@pytest.mark.skipif(FFMPEG is None or FFPROBE is None, reason="ffmpeg not on PATH")
@pytest.mark.parametrize("extension", [".mkv", ".mp4"])
def test_embed_adds_a_default_french_track(tmp_path: Path, extension: str) -> None:
    assert FFMPEG is not None
    assert FFPROBE is not None
    video = tmp_path / f"Clip (2000){extension}"
    _clip(video)
    subtitle = tmp_path / "fr.srt"
    subtitle.write_text(SRT, encoding="utf-8")
    probe = MediaProbe(Path(FFPROBE))

    outcome = Muxer(Path(FFMPEG), probe).embed(video, subtitle)

    assert outcome.ok, outcome.detail
    info = probe.probe(video)
    assert info.has_complete_french_subtitle
    assert info.stream_count == 3
    assert {p.name for p in tmp_path.iterdir()} == {"fr.srt", video.name}


@pytest.mark.skipif(FFMPEG is None or FFPROBE is None, reason="ffmpeg not on PATH")
@pytest.mark.parametrize("extension", [".mkv", ".mp4"])
def test_replace_swaps_the_added_track_for_the_new_one(
    tmp_path: Path, extension: str
) -> None:
    assert FFMPEG is not None
    assert FFPROBE is not None
    video = tmp_path / f"Clip (2000){extension}"
    _clip(video)
    first = tmp_path / "first.srt"
    first.write_text(SRT, encoding="utf-8")
    second = tmp_path / "second.srt"
    second.write_text(SRT.replace("Bonjour", "Salut"), encoding="utf-8")
    probe = MediaProbe(Path(FFPROBE))
    muxer = Muxer(Path(FFMPEG), probe)
    assert muxer.embed(video, first).ok

    outcome = muxer.replace(video, second)

    assert outcome.ok, outcome.detail
    info = probe.probe(video)
    assert info.stream_count == 3
    assert [track.title for track in info.subtitle_tracks] == ["Français"]
    extracted = subprocess.run(
        [FFMPEG, "-v", "error", "-i", str(video), "-map", "0:s:0", "-f", "srt", "-"],
        check=True,
        capture_output=True,
        text=True,
        encoding="utf-8",
    ).stdout
    assert "Salut à tous" in extracted
