import subprocess
from pathlib import Path

import pytest

from fetch_subs.media import MediaInfo, SubtitleTrack
from fetch_subs.mux import GIB, Muxer, MuxFailure, temporary_path

ENGLISH = SubtitleTrack(language="eng", forced=False, hearing_impaired=False)
FRENCH = SubtitleTrack(language="fre", forced=False, hearing_impaired=False)
BEFORE = MediaInfo(
    duration_s=100.0,
    audio_languages=("eng",),
    subtitle_tracks=(ENGLISH,),
    stream_count=3,
)
AFTER = MediaInfo(
    duration_s=100.4,
    audio_languages=("eng",),
    subtitle_tracks=(ENGLISH, FRENCH),
    stream_count=4,
)


ADDED = SubtitleTrack(
    language="fre", forced=False, hearing_impaired=False, title="Français"
)
WITH_ADDED = MediaInfo(
    duration_s=100.0,
    audio_languages=("eng",),
    subtitle_tracks=(ENGLISH, ADDED),
    stream_count=4,
)


class FakeProbe:
    def __init__(self, after: MediaInfo = AFTER, before: MediaInfo = BEFORE) -> None:
        self._after = after
        self._before = before

    def probe(self, video: Path) -> MediaInfo:
        return self._after if ".fetch-subs.tmp" in video.name else self._before


class FakeFfmpeg:
    def __init__(self, returncode: int = 0) -> None:
        self.returncode = returncode
        self.args: list[str] = []

    def __call__(
        self, args: list[str], timeout: float
    ) -> subprocess.CompletedProcess[str]:
        self.args = args
        Path(args[-1]).write_bytes(b"muxed")
        return subprocess.CompletedProcess(args, self.returncode, "", "boom")


@pytest.fixture
def video(tmp_path: Path) -> Path:
    path = tmp_path / "Film (2000) [1080p].mkv"
    path.write_bytes(b"original")
    return path


@pytest.fixture
def srt(tmp_path: Path) -> Path:
    path = tmp_path / "fr.srt"
    path.write_text("1\n00:00:01,000 --> 00:00:02,000\nSalut\n", encoding="utf-8")
    return path


def _muxer(
    ffmpeg: FakeFfmpeg, probe: FakeProbe | None = None, free: int = 10 * GIB
) -> Muxer:
    return Muxer(
        Path("ffmpeg"),
        probe or FakeProbe(),
        runner=ffmpeg,
        free_space=lambda _: free,
    )


def _value_after(args: list[str], flag: str) -> list[str]:
    return [args[i + 1] for i, arg in enumerate(args) if arg == flag]


def test_successful_mux_replaces_the_video(video: Path, srt: Path) -> None:
    outcome = _muxer(FakeFfmpeg()).embed(video, srt)

    assert outcome.ok is True
    assert video.read_bytes() == b"muxed"
    assert not temporary_path(video).exists()


def test_mkv_gets_a_srt_stream_tagged_french_default(video: Path, srt: Path) -> None:
    ffmpeg = FakeFfmpeg()

    _muxer(ffmpeg).embed(video, srt)

    args = ffmpeg.args
    assert args[args.index("-c:s:1") + 1] == "srt"
    assert "language=fre" in _value_after(args, "-metadata:s:s:1")
    assert "title=Français" in _value_after(args, "-metadata:s:s:1")
    assert args[args.index("-disposition:s:1") + 1] == "default"
    assert args[args.index("-disposition:s:0") + 1] == "-default"
    assert _value_after(args, "-c") == ["copy"]
    assert args[-1].endswith(".fetch-subs.tmp.mkv")


def test_mp4_gets_mov_text(tmp_path: Path, srt: Path) -> None:
    mp4 = tmp_path / "Film (2000).mp4"
    mp4.write_bytes(b"original")
    ffmpeg = FakeFfmpeg()

    _muxer(ffmpeg).embed(mp4, srt)

    assert ffmpeg.args[ffmpeg.args.index("-c:s:1") + 1] == "mov_text"


def test_not_enough_disk_space_fails_before_ffmpeg(video: Path, srt: Path) -> None:
    ffmpeg = FakeFfmpeg()

    outcome = _muxer(ffmpeg, free=GIB).embed(video, srt)

    assert outcome.failure is MuxFailure.DISK_SPACE
    assert ffmpeg.args == []


def test_ffmpeg_error_leaves_original_and_no_temp(video: Path, srt: Path) -> None:
    outcome = _muxer(FakeFfmpeg(returncode=1)).embed(video, srt)

    assert outcome.failure is MuxFailure.FFMPEG_ERROR
    assert video.read_bytes() == b"original"
    assert not temporary_path(video).exists()


@pytest.mark.parametrize(
    "after",
    [
        MediaInfo(100.0, ("eng",), (ENGLISH, FRENCH), stream_count=3),
        MediaInfo(98.0, ("eng",), (ENGLISH, FRENCH), stream_count=4),
        MediaInfo(100.0, ("eng",), (ENGLISH, ENGLISH), stream_count=4),
    ],
)
def test_verification_mismatch_keeps_original(
    video: Path, srt: Path, after: MediaInfo
) -> None:
    outcome = _muxer(FakeFfmpeg(), FakeProbe(after)).embed(video, srt)

    assert outcome.failure is MuxFailure.VERIFY_MISMATCH
    assert video.read_bytes() == b"original"
    assert not temporary_path(video).exists()


def test_replace_error_is_reported(
    video: Path, srt: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    def refuse(self: Path, target: Path) -> Path:
        raise PermissionError("locked")

    monkeypatch.setattr(Path, "replace", refuse)

    outcome = _muxer(FakeFfmpeg()).embed(video, srt)

    assert outcome.failure is MuxFailure.REPLACE_ERROR
    assert video.read_bytes() == b"original"


def test_temporary_path_keeps_extension(video: Path) -> None:
    assert temporary_path(video).name == "Film (2000) [1080p].fetch-subs.tmp.mkv"


def test_replace_drops_the_added_track_and_adds_the_new_one(
    video: Path, srt: Path
) -> None:
    ffmpeg = FakeFfmpeg()
    probe = FakeProbe(after=WITH_ADDED, before=WITH_ADDED)

    outcome = _muxer(ffmpeg, probe).replace(video, srt)

    assert outcome.ok is True
    args = ffmpeg.args
    assert _value_after(args, "-map") == ["0", "-0:s:1", "1"]
    assert args[args.index("-c:s:1") + 1] == "srt"
    assert "title=Français" in _value_after(args, "-metadata:s:s:1")
    assert args[args.index("-disposition:s:1") + 1] == "default"
    assert video.read_bytes() == b"muxed"


@pytest.mark.parametrize(
    "tracks",
    [(ENGLISH, FRENCH), (ENGLISH, ADDED, ADDED)],
    ids=["no-added-track", "two-added-tracks"],
)
def test_replace_without_one_added_track_changes_nothing(
    video: Path, srt: Path, tracks: tuple[SubtitleTrack, ...]
) -> None:
    ffmpeg = FakeFfmpeg()
    before = MediaInfo(100.0, ("eng",), tracks, stream_count=2 + len(tracks))

    outcome = _muxer(ffmpeg, FakeProbe(before=before)).replace(video, srt)

    assert outcome.failure is MuxFailure.TRACK_NOT_FOUND
    assert ffmpeg.args == []
    assert video.read_bytes() == b"original"


def test_replace_verifies_the_stream_count_is_unchanged(video: Path, srt: Path) -> None:
    probe = FakeProbe(
        after=MediaInfo(100.0, ("eng",), (ENGLISH, ADDED), stream_count=5),
        before=WITH_ADDED,
    )

    outcome = _muxer(FakeFfmpeg(), probe).replace(video, srt)

    assert outcome.failure is MuxFailure.VERIFY_MISMATCH
