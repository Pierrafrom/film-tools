"""Smoke test of the real API. Opt-in: ``uv run pytest -m live --no-cov``.

Needs the three OPENSUBTITLES_* variables; never downloads, so it costs no
quota.
"""

import pytest

from fetch_subs.config import Settings
from fetch_subs.nfo import ImdbId
from fetch_subs.opensubtitles import OpenSubtitlesClient

pytestmark = pytest.mark.live


def test_login_quota_and_search_against_the_real_api() -> None:
    settings = Settings.from_environment()

    with OpenSubtitlesClient(settings.credentials) as client:
        client.login()
        quota = client.quota()
        imdb_id = client.find_imdb_id("Collateral", "2004")
        candidates = client.search(imdb_id=ImdbId(369339))

    assert quota.allowed >= quota.remaining >= 0
    assert imdb_id == ImdbId(369339)
    assert candidates
