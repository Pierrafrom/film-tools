"""Tests for the ffsubsync worker: VAD fallback and JSON payload."""

import json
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
    def boom(*_: object) -> dict[str, Any]:
        raise RuntimeError("ffmpeg missing")

    monkeypatch.setattr("fetch_subs.sync_worker.measure", boom)

    assert main(["v.mkv", "in.srt", "out.srt"]) == 0
    payload = json.loads(capsys.readouterr().out)
    assert payload["ok"] is False
    assert "ffmpeg missing" in payload["error"]
