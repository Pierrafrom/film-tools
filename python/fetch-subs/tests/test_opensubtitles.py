import json
from collections.abc import Callable
from pathlib import Path

import httpx
import pytest

from fetch_subs.config import Credentials
from fetch_subs.moviehash import MovieHash
from fetch_subs.nfo import ImdbId
from fetch_subs.opensubtitles import (
    AuthenticationError,
    NetworkError,
    OpenSubtitlesClient,
    QuotaExceededError,
)

FIXTURES = Path(__file__).parent / "fixtures" / "opensubtitles"
CREDENTIALS = Credentials(api_key="KEY", username="user", password="secret")
SRT = b"1\n00:00:01,000 --> 00:00:02,000\nSalut\n"

Handler = Callable[[httpx.Request], httpx.Response]


def _fixture(name: str) -> dict[str, object]:
    data: dict[str, object] = json.loads(
        (FIXTURES / f"{name}.json").read_text(encoding="utf-8")
    )
    return data


class FakeApi:
    """Route requests to recorded fixtures and remember what was sent."""

    def __init__(self) -> None:
        self.requests: list[httpx.Request] = []
        self.overrides: dict[str, list[httpx.Response]] = {}

    def __call__(self, request: httpx.Request) -> httpx.Response:
        self.requests.append(request)
        key = f"{request.method} {request.url.path}"
        if self.overrides.get(key):
            return self.overrides[key].pop(0)
        routes: dict[str, Handler] = {
            "POST /api/v1/login": lambda _: httpx.Response(200, json=_fixture("login")),
            "GET /api/v1/infos/user": lambda _: httpx.Response(
                200, json=_fixture("infos_user")
            ),
            "GET /api/v1/features": lambda _: httpx.Response(
                200, json=_fixture("features")
            ),
            "GET /api/v1/subtitles": self._subtitles,
            "POST /api/v1/download": lambda _: httpx.Response(
                200, json=_fixture("download")
            ),
            "GET /download/TEST/subfile/example.srt": lambda _: httpx.Response(
                200, content=SRT
            ),
        }
        return routes[key](request)

    @staticmethod
    def _subtitles(request: httpx.Request) -> httpx.Response:
        if "moviehash" in request.url.params:
            return httpx.Response(200, json=_fixture("search_moviehash_empty"))
        return httpx.Response(200, json=_fixture("search_imdb"))


@pytest.fixture
def api() -> FakeApi:
    return FakeApi()


@pytest.fixture
def sleeps() -> list[float]:
    return []


@pytest.fixture
def client(api: FakeApi, sleeps: list[float]) -> OpenSubtitlesClient:
    return OpenSubtitlesClient(
        CREDENTIALS,
        transport=httpx.MockTransport(api),
        sleep=sleeps.append,
        clock=lambda: 0.0,
    )


def test_login_sends_key_user_agent_and_credentials(
    client: OpenSubtitlesClient, api: FakeApi
) -> None:
    client.login()

    request = api.requests[0]
    assert request.headers["Api-Key"] == "KEY"
    assert request.headers["User-Agent"].startswith("FilmSubs v")
    assert "fetch" not in request.headers["User-Agent"].lower()
    assert json.loads(request.content) == {"username": "user", "password": "secret"}


def test_calls_after_login_carry_the_bearer_token(
    client: OpenSubtitlesClient, api: FakeApi
) -> None:
    client.login()
    client.quota()

    assert api.requests[1].headers["Authorization"] == "Bearer TEST-TOKEN"


def test_quota_reads_remaining_and_allowed(client: OpenSubtitlesClient) -> None:
    client.login()

    quota = client.quota()

    assert (quota.remaining, quota.allowed) == (20, 20)


def test_bad_credentials_raise_authentication_error(
    client: OpenSubtitlesClient, api: FakeApi
) -> None:
    api.overrides["POST /api/v1/login"] = [httpx.Response(401, json={"message": "x"})]

    with pytest.raises(AuthenticationError):
        client.login()


def test_search_by_imdb_sends_sorted_normalized_params(
    client: OpenSubtitlesClient, api: FakeApi
) -> None:
    client.login()

    candidates = client.search(imdb_id=ImdbId(369339))

    query = api.requests[-1].url.query.decode()
    assert query == (
        "ai_translated=exclude&hearing_impaired=exclude&imdb_id=369339&languages=fr"
    )
    assert len(candidates) == 4


def test_search_by_title_and_year_sends_lowercase_query(
    client: OpenSubtitlesClient, api: FakeApi
) -> None:
    client.login()

    client.search(title="Collateral", year="2004")

    params = api.requests[-1].url.params
    assert (params["query"], params["year"]) == ("collateral", "2004")
    assert list(params) == sorted(params)


def test_search_parses_candidates(client: OpenSubtitlesClient) -> None:
    client.login()

    first = client.search(imdb_id=ImdbId(369339))[0]

    assert first.file_id == 4670586
    assert first.download_count == 7892
    assert first.uploader == "Robotmensch (a)"
    assert first.moviehash_match is False
    assert first.hearing_impaired is False
    assert first.imdb_id == 369339


def test_search_by_moviehash_marks_matches(
    client: OpenSubtitlesClient, api: FakeApi
) -> None:
    hit = _fixture("search_imdb")
    data = hit["data"]
    assert isinstance(data, list)
    data[0]["attributes"]["moviehash_match"] = True
    api.overrides["GET /api/v1/subtitles"] = [httpx.Response(200, json=hit)]
    client.login()

    candidates = client.search(moviehash=MovieHash("16f4c2f39b807b96", 8000498052))

    assert candidates[0].moviehash_match is True
    assert "moviehash=16f4c2f39b807b96" in api.requests[-1].url.query.decode()


def test_find_imdb_id_picks_the_movie_of_that_year(client: OpenSubtitlesClient) -> None:
    client.login()

    assert client.find_imdb_id("Collateral", "2004") == ImdbId(369339)


def test_find_imdb_id_returns_none_when_no_movie_matches(
    client: OpenSubtitlesClient,
) -> None:
    client.login()

    assert client.find_imdb_id("Collateral", "1950") is None


def _features(*movies: tuple[str, str, str, int]) -> httpx.Response:
    data = [
        {
            "attributes": {
                "feature_type": kind,
                "title": title,
                "original_title": title,
                "year": year,
                "imdb_id": imdb,
            }
        }
        for kind, title, year, imdb in movies
    ]
    return httpx.Response(200, json={"data": data})


def test_find_imdb_id_tolerates_a_release_year_gap_for_the_same_title(
    client: OpenSubtitlesClient, api: FakeApi
) -> None:
    api.overrides["GET /api/v1/features"] = [
        _features(
            ("Episode", "kwaidan: hoichi", "1986", 1),
            ("Movie", "kwaidan", "1964", 58279),
        )
    ]
    client.login()

    assert client.find_imdb_id("Kwaidan", "1965") == ImdbId(58279)


def test_find_imdb_id_prefers_the_exact_year(
    client: OpenSubtitlesClient, api: FakeApi
) -> None:
    api.overrides["GET /api/v1/features"] = [
        _features(
            ("Movie", "dune", "1984", 87182), ("Movie", "other dune", "2021", 1160419)
        )
    ]
    client.login()

    assert client.find_imdb_id("Dune", "2021") == ImdbId(1160419)


def test_find_imdb_id_rejects_a_different_title_in_a_nearby_year(
    client: OpenSubtitlesClient, api: FakeApi
) -> None:
    api.overrides["GET /api/v1/features"] = [
        _features(("Movie", "wild at heart", "1990", 9))
    ]
    client.login()

    assert client.find_imdb_id("Days of Being Wild", "1991") is None


def test_download_returns_bytes_and_remaining_quota(
    client: OpenSubtitlesClient, api: FakeApi
) -> None:
    client.login()

    downloaded = client.download(4670586)

    assert downloaded.content == SRT
    assert downloaded.remaining == 19
    assert json.loads(api.requests[-2].content) == {"file_id": 4670586}
    assert "Authorization" not in api.requests[-1].headers
    assert "Api-Key" not in api.requests[-1].headers


def test_download_over_quota_raises(client: OpenSubtitlesClient, api: FakeApi) -> None:
    api.overrides["POST /api/v1/download"] = [
        httpx.Response(406, json={"message": "q"})
    ]
    client.login()

    with pytest.raises(QuotaExceededError):
        client.download(1)


def test_transient_errors_are_retried_with_backoff(
    client: OpenSubtitlesClient, api: FakeApi, sleeps: list[float]
) -> None:
    api.overrides["GET /api/v1/infos/user"] = [
        httpx.Response(503),
        httpx.Response(429),
    ]
    client.login()

    assert client.quota().remaining == 20
    assert [s for s in sleeps if s >= 1] == [1.0, 2.0]


def test_persistent_errors_become_network_error(
    client: OpenSubtitlesClient, api: FakeApi
) -> None:
    api.overrides["GET /api/v1/infos/user"] = [httpx.Response(502)] * 4
    client.login()

    with pytest.raises(NetworkError):
        client.quota()


def test_requests_are_spaced_to_respect_the_rate_limit(
    api: FakeApi, sleeps: list[float]
) -> None:
    client = OpenSubtitlesClient(
        CREDENTIALS,
        transport=httpx.MockTransport(api),
        sleep=sleeps.append,
        clock=lambda: 10.0,
    )
    client.login()
    client.quota()

    assert sleeps == [pytest.approx(0.2)]


def test_calls_before_login_are_refused(client: OpenSubtitlesClient) -> None:
    with pytest.raises(AuthenticationError, match="login"):
        client.quota()
