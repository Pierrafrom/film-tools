import pytest

from fetch_subs.text_repair import is_corrupted, repair_text


@pytest.mark.parametrize(
    ("broken", "fixed"),
    [
        ("mon c\x9cur", "mon cœur"),
        ("\x8cDIPE", "ŒDIPE"),
        ("l\x92amour", "l’amour"),
        ("Attends\x85", "Attends…"),
        ("10 \x80", "10 €"),
    ],
)
def test_c1_controls_become_their_cp1252_characters(broken: str, fixed: str) -> None:
    assert repair_text(broken) == fixed


@pytest.mark.parametrize(
    ("broken", "fixed"),
    [
        ("ma sæur", "ma sœur"),
        ("SÆUR", "SŒUR"),
        ("un æil", "un œil"),
        ("Æil pour æil", "Œil pour œil"),
        ("les væux", "les vœux"),
    ],
)
def test_ae_standing_for_oe_is_repaired(broken: str, fixed: str) -> None:
    assert repair_text(broken) == fixed


@pytest.mark.parametrize("text", ["curriculum vitæ", "ex æquo", "Lætitia", "cœur"])
def test_legitimate_text_is_unchanged(text: str) -> None:
    assert repair_text(text) == text


@pytest.mark.parametrize("text", ["c\ufffdur", "c\x9cur", "Ã©tÃ©", "cÅ“ur", "l\x81a"])
def test_lost_or_mojibake_characters_are_corrupted(text: str) -> None:
    assert is_corrupted(text)


@pytest.mark.parametrize("text", ["Été à Paris", "cœur", "Ça va ?", "« Oui »"])
def test_clean_french_is_not_corrupted(text: str) -> None:
    assert not is_corrupted(text)


def test_unassigned_c1_control_is_left_for_detection() -> None:
    assert repair_text("l\x81a") == "l\x81a"


@pytest.mark.parametrize(
    ("broken", "fixed"),
    [("a\r\r\nb", "a\nb"), ("a\r\nb", "a\nb"), ("a\rb", "a\nb")],
)
def test_carriage_returns_become_plain_line_breaks(broken: str, fixed: str) -> None:
    assert repair_text(broken) == fixed
