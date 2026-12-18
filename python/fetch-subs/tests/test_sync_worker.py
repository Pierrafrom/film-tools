"""Tests for the ffsubsync worker: VAD fallback and JSON payload."""

import json
from pathlib import Path
from typing import Any

import pytest

from fetch_subs.sync_worker import FALLBACK_VAD, main, measure

SUCCESS = {
    "retval": 0,
    "offset_seconds": 0.27,
    "framerate_scale_factor": 1.0,
    "sync_was_successful": True,
}
LOW_QUALITY = {**SUCCESS, "offset_seconds": 0.18, "sync_was_successful": False}


class FakeFfsubsync:
    """Return canned ffsubsync results in order and record each argv."""

    def __init__(self, results: list[dict[str, Any]]) -> None:
        self.results = results
        self.calls: list[list[str]] = []

    def __call__(self, argv: list[str]) -> dict[str, Any]:
        self.calls.append(argv)
        return self.results[len(self.calls) - 1]


def test_default_vad_success_runs_once() -> None:
    fake = FakeFfsubsync([SUCCESS])

    payload = measure("v.mkv", "in.srt", "out.srt", fake)

    assert fake.calls == [["v.mkv", "-i", "in.srt", "-o", "out.srt"]]
    assert payload == {
        "ok": True,
        "offset_s": 0.27,
        "scale": 1.0,
        "error": None,
        "vad": "default",
    }


def test_low_quality_alignment_retries_with_auditok() -> None:
    fake = FakeFfsubsync([LOW_QUALITY, SUCCESS])

    payload = measure("v.mkv", "in.srt", "out.srt", fake)

    assert fake.calls[1] == [
        "v.mkv",
        "-i",
        "in.srt",
        "-o",
        "out.srt",
        "--vad",
        "auditok",
    ]
    assert payload["ok"] is True
    assert payload["offset_s"] == 0.27
    assert payload["vad"] == FALLBACK_VAD


def test_both_vads_failing_reports_error() -> None:
    fake = FakeFfsubsync([LOW_QUALITY, LOW_QUALITY])

    payload = measure("v.mkv", "in.srt", "out.srt", fake)

    assert payload["ok"] is False
    assert payload["error"] == "ffsubsync could not align the subtitle"
    assert payload["vad"] == FALLBACK_VAD


def test_main_prints_one_json_line_on_exception(
    monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    def boom(*_: object, **__: object) -> dict[str, Any]:
        raise RuntimeError("ffmpeg missing")

    monkeypatch.setattr("fetch_subs.sync_worker.measure", boom)

    assert main(["v.mkv", "in.srt", "out.srt"]) == 0
    payload = json.loads(capsys.readouterr().out)
    assert payload["ok"] is False
    assert "ffmpeg missing" in payload["error"]


class FakeExtractor:
    """Record speech extractions and create the cache file like the real one."""

    def __init__(self) -> None:
        self.calls: list[tuple[str, list[str], Path]] = []

    def __call__(self, video: str, vad_argv: list[str], target: Path) -> None:
        self.calls.append((video, vad_argv, target))
        target.write_bytes(b"npz")


def test_missing_speech_cache_is_extracted_then_used(tmp_path: Path) -> None:
    fake, extractor = FakeFfsubsync([SUCCESS]), FakeExtractor()
    base = tmp_path / "film-1-2"

    measure(
        "v.mkv", "in.srt", "out.srt", fake, speech_base=str(base), extractor=extractor
    )

    cache = tmp_path / "film-1-2.default.npz"
    assert extractor.calls == [("v.mkv", [], cache)]
    assert fake.calls == [[str(cache), "-i", "in.srt", "-o", "out.srt"]]


def test_existing_speech_cache_skips_extraction(tmp_path: Path) -> None:
    fake, extractor = FakeFfsubsync([SUCCESS]), FakeExtractor()
    (tmp_path / "film-1-2.default.npz").write_bytes(b"npz")

    measure(
        "v.mkv",
        "in.srt",
        "out.srt",
        fake,
        speech_base=str(tmp_path / "film-1-2"),
        extractor=extractor,
    )

    assert extractor.calls == []


def test_auditok_fallback_uses_its_own_speech_cache(tmp_path: Path) -> None:
    fake, extractor = FakeFfsubsync([LOW_QUALITY, SUCCESS]), FakeExtractor()

    payload = measure(
        "v.mkv",
        "in.srt",
        "out.srt",
        fake,
        speech_base=str(tmp_path / "film-1-2"),
        extractor=extractor,
    )

    auditok_cache = tmp_path / "film-1-2.auditok.npz"
    assert extractor.calls[1] == ("v.mkv", ["--vad", "auditok"], auditok_cache)
    assert fake.calls[1] == [str(auditok_cache), "-i", "in.srt", "-o", "out.srt"]
    assert payload["vad"] == FALLBACK_VAD


def test_main_passes_audio_stream_and_speech_base(
    monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    seen: dict[str, object] = {}

    def spy(video: str, srt_in: str, srt_out: str, **kwargs: object) -> dict[str, Any]:
        seen.update(kwargs)
        return {"ok": True}

    monkeypatch.setattr("fetch_subs.sync_worker.measure", spy)

    main(["v.mkv", "in.srt", "out.srt", "--audio-stream", "1", "--speech-base", "C:/k"])

    assert seen == {"audio_stream": 1, "speech_base": "C:/k"}
    capsys.readouterr()


def test_audio_stream_is_passed_to_ffsubsync_and_the_extractor(tmp_path: Path) -> None:
    fake, extractor = FakeFfsubsync([SUCCESS, SUCCESS]), FakeExtractor()

    measure("v.mkv", "in.srt", "out.srt", fake, audio_stream=1)
    measure(
        "v.mkv",
        "in.srt",
        "out.srt",
        fake,
        audio_stream=1,
        speech_base=str(tmp_path / "k"),
        extractor=extractor,
    )

    assert fake.calls[0] == [
        "v.mkv",
        "-i",
        "in.srt",
        "-o",
        "out.srt",
        "--reference-stream",
        "a:1",
    ]
    assert extractor.calls[0][1] == ["--reference-stream", "a:1"]
