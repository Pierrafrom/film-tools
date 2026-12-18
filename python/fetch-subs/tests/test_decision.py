import logging

import pytest

from fetch_subs.decision import Action, decide
from fetch_subs.media import MediaInfo, SubtitleTrack
from fetch_subs.plan import Reason


def _media(
    audio: tuple[str | None, ...] = ("eng",),
    subtitles: tuple[SubtitleTrack, ...] = (),
) -> MediaInfo:
    return MediaInfo(
        duration_s=6000.0,
        audio_languages=audio,
        subtitle_tracks=subtitles,
        stream_count=2,
    )


FULL_FRENCH = SubtitleTrack(language="fre", forced=False, hearing_impaired=False)
FORCED_FRENCH = SubtitleTrack(language="fre", forced=True, hearing_impaired=False)
SDH_FRENCH = SubtitleTrack(language="fra", forced=False, hearing_impaired=True)
ENGLISH = SubtitleTrack(language="eng", forced=False, hearing_impaired=False)


def test_locked_video_is_skipped_before_anything_else() -> None:
    decision = decide(_media(audio=("fre",)), is_locked=True, has_local_srt=True)

    assert decision.action is Action.SKIP
    assert decision.reason is Reason.LOCKED


@pytest.mark.parametrize("code", ["fre", "fra", "fr", "FRE"])
def test_french_original_audio_is_skipped(code: str) -> None:
    decision = decide(_media(audio=(code, "eng")), is_locked=False, has_local_srt=False)

    assert decision.reason is Reason.ORIGINAL_FRENCH


def test_french_original_with_forced_track_is_skipped() -> None:
    media = _media(audio=("fre",), subtitles=(FORCED_FRENCH,))

    assert (
        decide(media, is_locked=False, has_local_srt=False).reason
        is Reason.ORIGINAL_FRENCH
    )


def test_original_language_is_first_audio_track_only() -> None:
    media = _media(audio=("eng", "fre"))

    assert decide(media, is_locked=False, has_local_srt=False).action is Action.SOURCE


def test_complete_french_track_means_already_embedded() -> None:
    media = _media(subtitles=(ENGLISH, FULL_FRENCH))

    assert (
        decide(media, is_locked=False, has_local_srt=True).reason
        is Reason.ALREADY_EMBEDDED
    )


@pytest.mark.parametrize("track", [FORCED_FRENCH, SDH_FRENCH, ENGLISH])
def test_forced_sdh_or_other_language_tracks_do_not_count(track: SubtitleTrack) -> None:
    decision = decide(_media(subtitles=(track,)), is_locked=False, has_local_srt=False)

    assert decision.action is Action.SOURCE
    assert decision.reason is None


def test_local_srt_is_tried_before_sourcing() -> None:
    decision = decide(_media(), is_locked=False, has_local_srt=True)

    assert decision.action is Action.LOCAL_THEN_SOURCE


def test_untagged_first_audio_is_not_french_and_warns(
    caplog: pytest.LogCaptureFixture,
) -> None:
    with caplog.at_level(logging.WARNING, logger="fetch_subs"):
        decision = decide(
            _media(audio=(None,)),
            is_locked=False,
            has_local_srt=False,
            film="Heat (1995)",
        )

    assert decision.action is Action.SOURCE
    assert "Heat (1995): original language unknown" in caplog.text


@pytest.mark.parametrize("audio", [(), ("und",)])
def test_missing_or_undetermined_audio_counts_as_unknown(
    audio: tuple[str | None, ...],
) -> None:
    assert _media(audio=audio).original_language is None


def test_override_wins_over_audio_track_one() -> None:
    decision = decide(
        _media(audio=("tur", "fre")),
        is_locked=False,
        has_local_srt=False,
        original_language="fre",
    )

    assert decision.reason is Reason.ORIGINAL_FRENCH


def test_override_to_foreign_language_sources_french_audio_file() -> None:
    decision = decide(
        _media(audio=("fre", "jpn")),
        is_locked=False,
        has_local_srt=False,
        original_language="jpn",
    )

    assert decision.action is Action.SOURCE
