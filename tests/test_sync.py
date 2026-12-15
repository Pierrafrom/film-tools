import json
import subprocess
from collections.abc import Sequence
from pathlib import Path

import pytest

from fetch_subs.sync import CALL_TIMEOUT_S, Measurement, SyncEngine

VIDEO = Path("film.mkv")
# python -m module <video> <srt_in> <srt_out> [options]
SRT_OUT_ARG = 5


class FakeTools:
    """Play the worker and alass from scripted results, writing their outputs."""

    def __init__(
        self,
        measurements: Sequence[dict[str, object] | str],
        alass_ok: bool = True,
    ) -> None:
        self._measurements = list(measurements)
        self._alass_ok = alass_ok
        self.calls: list[list[str]] = []

    def __call__(
        self, args: list[str], timeout: float
    ) -> subprocess.CompletedProcess[str]:
        self.calls.append(args)
        if args[0] == "alass":
            if self._alass_ok:
                Path(args[3]).write_text("alass output", encoding="utf-8")
            return subprocess.CompletedProcess(args, 0 if self._alass_ok else 1, "", "")
        result = self._measurements.pop(0)
        if result == "timeout":
            raise subprocess.TimeoutExpired(args, timeout)
        assert isinstance(result, dict)
        if result.get("ok"):
            Path(args[SRT_OUT_ARG]).write_text("corrected", encoding="utf-8")
        return subprocess.CompletedProcess(args, 0, json.dumps(result) + "\n", "")

    @property
    def tools(self) -> list[str]:
        return ["alass" if call[0] == "alass" else "ffsubsync" for call in self.calls]


def _measure(offset: float, scale: float = 1.0) -> dict[str, object]:
    return {"ok": True, "offset_s": offset, "scale": scale, "error": None}


FAILED: dict[str, object] = {
    "ok": False,
    "offset_s": None,
    "scale": None,
    "error": "no speech",
}


def _engine(tmp_path: Path, fake: FakeTools) -> SyncEngine:
    return SyncEngine(Path("alass"), tmp_path / "work", runner=fake, python="python")


@pytest.fixture
def srt(tmp_path: Path) -> Path:
    path = tmp_path / "in.srt"
    path.write_text("original", encoding="utf-8")
    return path


def test_in_sync_subtitle_is_kept_unchanged(tmp_path: Path, srt: Path) -> None:
    fake = FakeTools([_measure(0.08)])

    verdict = _engine(tmp_path, fake).check(VIDEO, srt)

    assert verdict.passed is True
    assert verdict.kept == "original"
    assert verdict.output is None
    assert fake.tools == ["ffsubsync"]


def test_offset_subtitle_is_corrected_and_rechecked(tmp_path: Path, srt: Path) -> None:
    fake = FakeTools([_measure(2.5), _measure(0.02)])

    verdict = _engine(tmp_path, fake).check(VIDEO, srt)

    assert verdict.passed is True
    assert verdict.kept == "ffsubsync"
    assert verdict.output is not None
    assert verdict.output.read_text(encoding="utf-8") == "corrected"
    assert [m.step for m in verdict.measurements] == ["a", "b"]


def test_framerate_scaling_needs_correction(tmp_path: Path, srt: Path) -> None:
    fake = FakeTools([_measure(0.0, scale=1.0427), _measure(0.0)])

    verdict = _engine(tmp_path, fake).check(VIDEO, srt)

    assert verdict.kept == "ffsubsync"


def test_alass_is_tried_when_ffsubsync_correction_fails(
    tmp_path: Path, srt: Path
) -> None:
    fake = FakeTools([_measure(3.0), _measure(0.9), _measure(0.05)])

    verdict = _engine(tmp_path, fake).check(VIDEO, srt)

    assert verdict.passed is True
    assert verdict.kept == "alass"
    assert fake.tools == ["ffsubsync", "ffsubsync", "alass", "ffsubsync"]


def test_alass_output_failing_the_check_fails(tmp_path: Path, srt: Path) -> None:
    fake = FakeTools([_measure(3.0), "timeout", _measure(0.4)])

    verdict = _engine(tmp_path, fake).check(VIDEO, srt)

    assert verdict.passed is False
    assert verdict.kept is None
    assert verdict.measurements[1].error == "timeout"


def test_timeout_is_logged_as_warning(
    tmp_path: Path, srt: Path, caplog: pytest.LogCaptureFixture
) -> None:
    fake = FakeTools(["timeout"])

    with caplog.at_level("WARNING", logger="fetch_subs"):
        _engine(tmp_path, fake).check(VIDEO, srt)

    assert "sync measurement failed" in caplog.text
    assert "timeout" in caplog.text


def test_default_timeout_allows_large_files() -> None:
    assert CALL_TIMEOUT_S >= 300


def test_alass_crash_fails(tmp_path: Path, srt: Path) -> None:
    fake = FakeTools([_measure(3.0), _measure(0.9)], alass_ok=False)

    verdict = _engine(tmp_path, fake).check(VIDEO, srt)

    assert verdict.passed is False
    assert fake.tools == ["ffsubsync", "ffsubsync", "alass"]


def test_film_ffsubsync_cannot_measure_fails_without_alass(
    tmp_path: Path, srt: Path
) -> None:
    fake = FakeTools([FAILED])

    verdict = _engine(tmp_path, fake).check(VIDEO, srt)

    assert verdict.passed is False
    assert fake.tools == ["ffsubsync"]


def test_worker_is_called_with_the_python_module(tmp_path: Path, srt: Path) -> None:
    fake = FakeTools([_measure(0.0)])

    _engine(tmp_path, fake).check(VIDEO, srt)

    assert fake.calls[0][:3] == ["python", "-m", "fetch_subs.sync_worker"]
    assert fake.calls[0][3:5] == [str(VIDEO), str(srt)]


@pytest.mark.parametrize(
    ("offset", "scale", "passes"),
    [(0.15, 1.0, True), (-0.15, 1.0, True), (0.151, 1.0, False), (0.0, 1.001, False)],
)
def test_measurement_threshold(offset: float, scale: float, passes: bool) -> None:
    measurement = Measurement(step="a", offset_s=offset, scale=scale, error=None)

    assert measurement.passes is passes


def test_failed_measurement_never_passes() -> None:
    assert Measurement(step="a", offset_s=None, scale=None, error="x").passes is False


def _cached_engine(tmp_path: Path, fake: FakeTools) -> SyncEngine:
    return SyncEngine(
        Path("alass"),
        tmp_path / "work",
        runner=fake,
        python="python",
        speech_dir=tmp_path / "speech",
    )


def test_worker_gets_a_speech_cache_keyed_by_video_size_and_mtime(
    tmp_path: Path, srt: Path
) -> None:
    video = tmp_path / "Heat (1995).mkv"
    video.write_bytes(b"video")
    fake = FakeTools([_measure(0.08)])

    _cached_engine(tmp_path, fake).check(video, srt)

    stat = video.stat()
    expected = tmp_path / "speech" / f"Heat (1995)-5-{stat.st_mtime_ns}-a0"
    args = fake.calls[0]
    assert args[args.index("--speech-base") + 1] == str(expected)


def test_speech_caches_of_other_videos_are_pruned(tmp_path: Path, srt: Path) -> None:
    video = tmp_path / "Heat (1995).mkv"
    video.write_bytes(b"video")
    speech = tmp_path / "speech"
    speech.mkdir()
    key = f"Heat (1995)-5-{video.stat().st_mtime_ns}-a0"
    own = speech / f"{key}.default.npz"
    own.write_bytes(b"npz")
    stale = speech / "Heat (1995)-4-1.default.npz"
    stale.write_bytes(b"npz")

    _cached_engine(tmp_path, FakeTools([_measure(0.08)])).check(video, srt)

    assert own.exists()
    assert not stale.exists()


def test_without_speech_dir_no_cache_argument_is_passed(
    tmp_path: Path, srt: Path
) -> None:
    fake = FakeTools([_measure(0.08)])

    _engine(tmp_path, fake).check(VIDEO, srt)

    assert "--speech-base" not in fake.calls[0]


def test_worker_is_told_the_audio_track_and_cache_key_holds_it(
    tmp_path: Path, srt: Path
) -> None:
    video = tmp_path / "Ran (1985).mkv"
    video.write_bytes(b"video")
    fake = FakeTools([_measure(0.08)])

    _cached_engine(tmp_path, fake).check(video, srt, audio_index=1)

    args = fake.calls[0]
    assert args[args.index("--audio-stream") + 1] == "1"
    assert args[args.index("--speech-base") + 1].endswith("-a1")
