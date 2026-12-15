from pathlib import Path

import pytest

from conftest import BuildSizedLibrary
from organize_films import show_cli
from organize_films.cli_common import LIBRARY_ENV_VAR

LIBRARY = {
    "Alpha (2000)/Alpha (2000).mkv": 3000,
    "Beta (2001)/Beta (2001).mkv": 1000,
}


def test_default_output_lists_entries_and_total(
    build_sized_library: BuildSizedLibrary, capsys: pytest.CaptureFixture[str]
) -> None:
    root = build_sized_library(LIBRARY)

    code = show_cli.main([str(root)])

    out = capsys.readouterr().out
    assert code == 0
    assert out.index("Alpha (2000)") < out.index("Beta (2001)")
    assert "Total: 3.91 KB — 2 file(s), 2 folder(s)" in out


def test_tree_flag_shows_files(
    build_sized_library: BuildSizedLibrary, capsys: pytest.CaptureFixture[str]
) -> None:
    root = build_sized_library(LIBRARY)

    show_cli.main([str(root), "--tree"])

    assert "└── Beta (2001).mkv" in capsys.readouterr().out


def test_folders_only_hides_files(
    build_sized_library: BuildSizedLibrary, capsys: pytest.CaptureFixture[str]
) -> None:
    root = build_sized_library(LIBRARY)

    show_cli.main([str(root), "--tree", "--folders-only"])

    assert ".mkv" not in capsys.readouterr().out


def test_library_falls_back_to_environment_variable(
    build_sized_library: BuildSizedLibrary,
    capsys: pytest.CaptureFixture[str],
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    root = build_sized_library(LIBRARY)
    monkeypatch.setenv(LIBRARY_ENV_VAR, str(root))

    show_cli.main([])

    assert "Alpha (2000)" in capsys.readouterr().out


def test_without_library_or_variable_the_current_folder_is_shown(
    build_sized_library: BuildSizedLibrary,
    capsys: pytest.CaptureFixture[str],
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    root = build_sized_library(LIBRARY)
    monkeypatch.delenv(LIBRARY_ENV_VAR, raising=False)
    monkeypatch.chdir(root)

    show_cli.main([])

    assert "Alpha (2000)" in capsys.readouterr().out


def test_nonexistent_library_is_a_usage_error(tmp_path: Path) -> None:
    with pytest.raises(SystemExit) as exit_info:
        show_cli.main([str(tmp_path / "nope")])

    assert exit_info.value.code == 2


@pytest.mark.parametrize("flag", ["--depth", "--top"])
def test_non_positive_number_is_a_usage_error(flag: str) -> None:
    with pytest.raises(SystemExit) as exit_info:
        show_cli.main([flag, "0"])

    assert exit_info.value.code == 2
