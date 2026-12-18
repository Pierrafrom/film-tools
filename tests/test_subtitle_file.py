import pytest

from fetch_subs.subtitle_file import (
    SrtDocument,
    UnparsableSubtitleError,
    corrupted_ratio,
    hearing_impaired_ratio,
    load_as_srt,
)


def _srt(lines: list[str]) -> str:
    blocks = [
        f"{i}\n00:00:{i:02d},000 --> 00:00:{i:02d},900\n{text}\n"
        for i, text in enumerate(lines, start=1)
    ]
    return "\n".join(blocks)


def test_utf8_srt_round_trips() -> None:
    doc = load_as_srt(_srt(["Bonjour", "Ça va ?"]).encode("utf-8"))

    assert doc.cue_texts == ("Bonjour", "Ça va ?")
    assert (
        doc.to_bytes()
        .decode("utf-8")
        .startswith("1\n00:00:01,000 --> 00:00:01,900\nBonjour")
    )


def test_utf8_bom_is_removed() -> None:
    doc = load_as_srt(b"\xef\xbb\xbf" + _srt(["Été"]).encode("utf-8"))

    assert doc.cue_texts == ("Été",)
    assert not doc.to_bytes().startswith(b"\xef\xbb\xbf")


def test_cp1252_is_detected() -> None:
    text = _srt(
        ["Il était une fois à Paris, déjà l'été, où l'on mangeait des crêpes"] * 5
    )

    doc = load_as_srt(text.encode("cp1252"))

    assert doc.cue_texts[0].startswith("Il était une fois à Paris")


def test_utf16_with_bom_is_decoded() -> None:
    doc = load_as_srt(_srt(["Déjà"]).encode("utf-16"))

    assert doc.cue_texts == ("Déjà",)


def test_ass_is_converted_to_srt() -> None:
    ass = (
        "[Script Info]\nScriptType: v4.00+\n\n[V4+ Styles]\n"
        "Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour,"
        " BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle,"
        " BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n"
        "Style: Default,Arial,20,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,"
        "100,100,0,0,1,2,2,2,10,10,10,1\n\n[Events]\n"
        "Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n"
        "Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,{\\i1}Salut{\\i0}\n"
    )

    doc = load_as_srt(ass.encode("utf-8"))

    assert (
        doc.to_bytes().decode("utf-8").startswith("1\n00:00:01,000 --> 00:00:02,000\n")
    )


def test_garbage_is_unparsable() -> None:
    with pytest.raises(UnparsableSubtitleError):
        load_as_srt(b"\x00\x01 not a subtitle at all")


def test_empty_subtitle_is_unparsable() -> None:
    with pytest.raises(UnparsableSubtitleError):
        load_as_srt(b"")


@pytest.mark.parametrize(
    "marked",
    [
        "[porte qui claque]",
        "(soupir)",
        "♪ La la la ♪",
        "JOHN: Viens ici",
        "- MAX : Attends",
    ],
)
def test_hearing_impaired_markers_are_detected(marked: str) -> None:
    doc = load_as_srt(_srt([marked, "Phrase normale"]).encode("utf-8"))

    assert hearing_impaired_ratio(doc) == pytest.approx(0.5)


def test_ratio_counts_cues_not_markers() -> None:
    lines = ["[bruit] (cri) ♪"] + ["Réplique"] * 9

    doc = load_as_srt(_srt(lines).encode("utf-8"))

    assert hearing_impaired_ratio(doc) == pytest.approx(0.1)


def test_bytes_invalid_in_cp1252_fall_back_to_detection() -> None:
    raw = _srt(["Bonjour à tous"]).encode("latin-1") + b"\x81"

    doc = load_as_srt(raw)

    assert doc.cue_texts[0].startswith("Bonjour")


def test_cues_without_text_are_unparsable() -> None:
    with pytest.raises(UnparsableSubtitleError, match="no subtitle cue"):
        load_as_srt(_srt(["   "]).encode("utf-8"))


def test_document_without_cues_has_zero_ratio() -> None:
    assert hearing_impaired_ratio(SrtDocument(srt_text="", cue_texts=())) == 0.0


def test_plain_dialogue_has_zero_ratio() -> None:
    doc = load_as_srt(_srt(["Il est 10:30.", "Oui, monsieur."]).encode("utf-8"))

    assert hearing_impaired_ratio(doc) == 0.0


def test_oe_stored_as_c1_control_is_repaired() -> None:
    doc = load_as_srt(_srt(["mon c\x9cur"]).encode("utf-8"))

    assert doc.cue_texts == ("mon cœur",)
    assert "cœur" in doc.to_bytes().decode("utf-8")


def test_corrupted_ratio_counts_cues_with_lost_characters() -> None:
    doc = load_as_srt(_srt(["c\ufffdur", "Bonjour", "Oui", "Non"]).encode("utf-8"))

    assert corrupted_ratio(doc) == pytest.approx(0.25)
