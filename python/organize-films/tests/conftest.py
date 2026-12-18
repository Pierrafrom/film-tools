from collections.abc import Callable, Iterable, Mapping
from pathlib import Path

import pytest

BuildLibrary = Callable[[Iterable[str]], Path]


@pytest.fixture
def build_library(tmp_path: Path) -> BuildLibrary:
    """Build a fake library from relative paths; a trailing slash means a folder."""

    def _build(paths: Iterable[str]) -> Path:
        root = tmp_path / "Films"
        root.mkdir(exist_ok=True)
        for relative in paths:
            target = root / relative.rstrip("/")
            if relative.endswith("/"):
                target.mkdir(parents=True, exist_ok=True)
            else:
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_text(relative, encoding="utf-8")
        return root

    return _build


BuildSizedLibrary = Callable[[Mapping[str, int]], Path]


@pytest.fixture
def build_sized_library(tmp_path: Path) -> BuildSizedLibrary:
    """Build a fake library from ``{relative path: size in bytes}``."""

    def _build(sizes: Mapping[str, int]) -> Path:
        root = tmp_path / "Films"
        root.mkdir(exist_ok=True)
        for relative, size in sizes.items():
            target = root / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(b"x" * size)
        return root

    return _build


@pytest.fixture(autouse=True)
def no_after_apply_hook(monkeypatch: pytest.MonkeyPatch) -> None:
    """Keep a user-level ORGANIZE_FILMS_AFTER_APPLY from running during tests."""
    monkeypatch.delenv("ORGANIZE_FILMS_AFTER_APPLY", raising=False)
