import pysubs2
import pytest

from fetch_subs.cue_layout import split_dialogue_cues


def _srt(*cues: tuple[int, int, str]) -> str:
    subs = pysubs2.SSAFile()
    subs.events = [pysubs2.SSAEvent(start=s, end=e, text=t) for s, e, t in cues]
    text: str = subs.to_string("srt")
    return text


def _events(srt: str) -> list[tuple[int, int, str]]:
    return [(e.start, e.end, e.text) for e in pysubs2.SSAFile.from_string(srt)]


def test_two_speaker_cue_is_timed_by_floor_then_length() -> None:
    srt = _srt((1000, 4000, "- Tu viens ?\\N- Non, merci beaucoup."))

    assert _events(split_dialogue_cues(srt)) == [
        (1000, 2200, "Tu viens ?"),
        (2200, 4000, "Non, merci beaucoup."),
    ]


def test_answer_dash_only_on_second_line_is_split() -> None:
    srt = _srt((0, 3000, "Tu viens ?\\N- Non."))

    assert [t for _, _, t in _events(split_dialogue_cues(srt))] == [
        "Tu viens ?",
        "Non.",
    ]


def test_continuation_line_stays_with_its_speaker() -> None:
    srt = _srt((0, 3000, "- Je croyais que tu\\Nne venais pas.\\N- Si, je viens."))

    assert [t for _, _, t in _events(split_dialogue_cues(srt))] == [
        "Je croyais que tu\\Nne venais pas.",
        "Si, je viens.",
    ]


@pytest.mark.parametrize(
    "text",
    [
        "Je ne sais pas\\Nsi je viendrai.",
        "- Une seule réplique.",
        "C'est le 12 - 15 mai.\\NTu viens ?",
    ],
)
def test_single_speaker_cue_is_unchanged(text: str) -> None:
    srt = _srt((0, 3000, text))

    assert _events(split_dialogue_cues(srt)) == [(0, 3000, text)]


def test_short_answer_still_gets_a_readable_cue() -> None:
    srt = _srt((0, 1900, "- Plus que tu ne le crois.\\N- Vraiment?"))

    assert [(s, e) for s, e, _ in _events(split_dialogue_cues(srt))] == [
        (0, 1109),
        (1109, 1900),
    ]


def test_too_short_cue_is_not_split() -> None:
    srt = _srt((0, 1100, "- Oui ?\\N- Non."))

    assert _events(split_dialogue_cues(srt)) == [(0, 1100, "- Oui ?\\N- Non.")]


def test_italics_spanning_both_speakers_stay_on_each() -> None:
    srt = _srt((0, 4000, "{\\i1}- Tu viens ?\\N- Non.{\\i0}"))

    texts = [t for _, _, t in _events(split_dialogue_cues(srt))]

    assert texts == ["{\\i1}Tu viens ?{\\i0}", "{\\i1}Non.{\\i0}"]


def test_en_dash_marks_a_speaker_too() -> None:
    srt = _srt((0, 3000, "– Tu viens ?\\N– Non, merci."))

    assert len(_events(split_dialogue_cues(srt))) == 2


def test_other_cues_and_order_are_kept() -> None:
    srt = _srt(
        (0, 1000, "Bonjour."),
        (2000, 5000, "- Ça va ?\\N- Oui ! Et toi ?"),
        (6000, 7000, "Au revoir."),
    )

    starts = [s for s, _, _ in _events(split_dialogue_cues(srt))]

    assert starts == [0, 2000, 3200, 6000]
