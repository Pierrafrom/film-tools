import json
import subprocess
from pathlib import Path

import pytest

from fetch_subs.media import MediaInfo, MediaProbe, ProbeError, parse_ffprobe

FIXTURES = Path(__file__).parent / "fixtures" / "ffprobe"


def _stream(
    index: int, kind: str, tags: dict[str, str], **disposition: int
) -> dict[str, object]:
    flags = {"default": 0, "forced": 0, "hearing_impaired": 0, **disposition}
    return {"index": index, "codec_type": kind, "disposition": flags, "tags": tags}


def _doc(*streams: dict[str, object], duration: str = "60.0") -> str:
    return json.dumps({"streams": list(streams), "format": {"duration": duration}})


def test_parses_recorded_ffprobe_output() -> None:
    info = parse_ffprobe((FIXTURES / "collateral_trimmed.json").read_text("utf-8"))

    assert info.duration_s == pytest.approx(7193.186)
    assert info.stream_count == 5
    assert info.original_language == "eng"
    assert info.has_complete_french_subtitle is True
    assert info.subtitle_tracks[0].hearing_impaired is True


def test_audio_languages_keep_stream_order() -> None:
    doc = _doc(
        _stream(0, "video", {}),
        _stream(1, "audio", {"language": "jpn"}),
        _stream(2, "audio", {"language": "fre"}, default=1),
    )

    assert parse_ffprobe(doc).audio_languages == ("jpn", "fre")


def test_missing_language_tag_is_none() -> None:
    info = parse_ffprobe(_doc(_stream(0, "audio", {})))

    assert info.audio_languages == (None,)


@pytest.mark.parametrize("title", ["Français (Forced)", "French forcé", "FORCED"])
def test_forced_is_also_read_from_track_title(title: str) -> None:
    info = parse_ffprobe(
        _doc(_stream(0, "subtitle", {"language": "fre", "title": title}))
    )

    assert info.subtitle_tracks[0].forced is True


@pytest.mark.parametrize("title", ["French (SDH)", "Français SME", "French [CC]"])
def test_hearing_impaired_is_also_read_from_track_title(title: str) -> None:
    info = parse_ffprobe(
        _doc(_stream(0, "subtitle", {"language": "fre", "title": title}))
    )

    assert info.subtitle_tracks[0].hearing_impaired is True


def test_disposition_flags_are_read() -> None:
    info = parse_ffprobe(_doc(_stream(0, "subtitle", {"language": "fre"}, forced=1)))

    assert info.subtitle_tracks[0].forced is True


@pytest.mark.parametrize("key", ["title", "name"])
def test_track_title_is_kept_from_mkv_or_mp4_tag(key: str) -> None:
    tags = {"language": "fre", key: "Français"}
    info = parse_ffprobe(_doc(_stream(0, "subtitle", tags)))

    assert info.subtitle_tracks[0].title == "Français"


def test_invalid_output_raises_probe_error() -> None:
    with pytest.raises(ProbeError):
        parse_ffprobe("not json")


def test_probe_runs_ffprobe_with_an_argument_list(tmp_path: Path) -> None:
    calls: list[list[str]] = []
    video = tmp_path / "Film (2000).mkv"

    def runner(args: list[str]) -> subprocess.CompletedProcess[str]:
        calls.append(args)
        return subprocess.CompletedProcess(args, 0, _doc(_stream(0, "audio", {})), "")

    info = MediaProbe(Path("ffprobe"), runner=runner).probe(video)

    assert calls[0][0] == "ffprobe"
    assert calls[0][-1] == str(video)
    assert info.audio_languages == (None,)


def test_probe_failure_raises_probe_error(tmp_path: Path) -> None:
    def runner(args: list[str]) -> subprocess.CompletedProcess[str]:
        return subprocess.CompletedProcess(args, 1, "", "Invalid data found")

    with pytest.raises(ProbeError, match="Invalid data"):
        MediaProbe(Path("ffprobe"), runner=runner).probe(tmp_path / "x.mkv")


@pytest.mark.parametrize(
    ("audio", "language", "expected"),
    [
        (("jpn", "fre"), None, 0),
        (("tur", "fre"), "fre", 1),
        (("tur", "fra"), "fre", 1),
        (("eng", "ita"), "ita", 1),
        (("eng", "ita"), "jpn", 0),
        ((), "fre", 0),
    ],
)
def test_original_audio_index_follows_the_original_language(
    audio: tuple[str | None, ...], language: str | None, expected: int
) -> None:
    media = MediaInfo(60.0, audio, (), stream_count=len(audio))

    assert media.original_audio_index(language) == expected


def test_stream_count_ignores_data_streams() -> None:
    # ffmpeg's mov muxer rewrites chapters as a data track (seen on
    # "Marquis (1989)"); it must not count as a stream added by the muxing.
    document = _doc(
        _stream(0, "video", {}),
        _stream(1, "audio", {"language": "fre"}),
        _stream(2, "data", {"language": "eng"}),
    )

    assert parse_ffprobe(document).stream_count == 2
