"""Thin client for the opensubtitles.com REST API (ADR 0001).

Verified behavior it relies on is documented in ``docs/opensubtitles-api.md``:
a User-Agent without "fetch", a Bearer token after login, sorted query
parameters without default values, 5 requests per second.
"""

import logging
import time
from collections.abc import Callable, Mapping
from dataclasses import dataclass
from importlib.metadata import version
from types import TracebackType
from typing import Any, Self

import httpx

from fetch_subs.candidate import Candidate
from fetch_subs.config import Credentials
from fetch_subs.moviehash import MovieHash
from fetch_subs.nfo import ImdbId

logger = logging.getLogger(__name__)

DEFAULT_BASE_URL = "https://api.opensubtitles.com/api/v1"
PRODUCT_NAME = "FilmSubs"
LANGUAGE = "fr"
MIN_REQUEST_INTERVAL_S = 0.2
RETRY_DELAYS_S = (1.0, 2.0, 4.0)
TIMEOUT_S = 30.0
YEAR_TOLERANCE = 2
_TRANSIENT_STATUSES = frozenset({429, 500, 502, 503, 504})

Json = dict[str, Any]


class OpenSubtitlesError(RuntimeError):
    """Base class for API failures."""


class AuthenticationError(OpenSubtitlesError):
    """Login refused, or a call made before logging in."""


class QuotaExceededError(OpenSubtitlesError):
    """No download left today (HTTP 406)."""


class NetworkError(OpenSubtitlesError):
    """The API stayed unreachable or overloaded after every retry."""


@dataclass(frozen=True, slots=True)
class Quota:
    """Downloads left today and the daily allowance."""

    remaining: int
    allowed: int


@dataclass(frozen=True, slots=True)
class Download:
    """A downloaded subtitle file and the quota left after it."""

    file_id: int
    content: bytes
    remaining: int


def user_agent() -> str:
    """Return the identifying User-Agent, ``FilmSubs v<package version>``."""
    return f"{PRODUCT_NAME} v{version('fetch-subs')}"


def _same_title(movie: Json, title: str) -> bool:
    wanted = title.casefold()
    names = (movie.get("title"), movie.get("original_title"))
    return any(str(name).casefold() == wanted for name in names if name)


def _years_apart(movie: Json, year: str) -> bool:
    """Tell whether ``movie`` is within `YEAR_TOLERANCE` years of ``year``."""
    try:
        return abs(int(movie.get("year") or 0) - int(year)) <= YEAR_TOLERANCE
    except ValueError:
        return False


def _candidate(item: Json) -> Candidate | None:
    attributes: Json = item.get("attributes", {})
    files = attributes.get("files") or []
    if not files:
        return None
    uploader: Json = attributes.get("uploader") or {}
    feature: Json = attributes.get("feature_details") or {}
    imdb = feature.get("imdb_id")
    return Candidate(
        file_id=int(files[0]["file_id"]),
        release=str(attributes.get("release") or ""),
        moviehash_match=bool(attributes.get("moviehash_match", False)),
        from_trusted=bool(attributes.get("from_trusted", False)),
        download_count=int(attributes.get("download_count") or 0),
        rating=float(attributes.get("ratings") or 0.0),
        uploader=str(uploader.get("name") or "unknown"),
        hearing_impaired=bool(attributes.get("hearing_impaired", False)),
        machine_translated=bool(attributes.get("machine_translated", False)),
        ai_translated=bool(attributes.get("ai_translated", False)),
        imdb_id=int(imdb) if imdb else None,
        foreign_parts_only=bool(attributes.get("foreign_parts_only", False)),
    )


class OpenSubtitlesClient:
    """Login, quota, search and download against the REST API.

    Use as a context manager so both HTTP connections are closed.
    """

    def __init__(
        self,
        credentials: Credentials,
        *,
        transport: httpx.BaseTransport | None = None,
        sleep: Callable[[float], None] = time.sleep,
        clock: Callable[[], float] = time.monotonic,
    ) -> None:
        """Prepare the client; nothing is sent before `login`.

        Args:
            credentials: API key and account.
            transport: HTTP transport; a ``MockTransport`` in tests.
            sleep: Pause function, injectable for tests.
            clock: Monotonic clock, injectable for tests.
        """
        self._credentials = credentials
        self._sleep = sleep
        self._clock = clock
        self._last_request_at: float | None = None
        self._token: str | None = None
        agent = {"User-Agent": user_agent()}
        self._api = httpx.Client(
            base_url=DEFAULT_BASE_URL,
            headers={
                **agent,
                "Api-Key": credentials.api_key,
                "Accept": "application/json",
            },
            transport=transport,
            timeout=TIMEOUT_S,
            follow_redirects=True,
        )
        self._files = httpx.Client(
            headers=agent, transport=transport, timeout=TIMEOUT_S, follow_redirects=True
        )

    def __enter__(self) -> Self:
        """Return the client itself."""
        return self

    def __exit__(
        self,
        exc_type: type[BaseException] | None,
        exc: BaseException | None,
        traceback: TracebackType | None,
    ) -> None:
        """Close both HTTP connections."""
        self._api.close()
        self._files.close()

    def login(self) -> None:
        """Exchange the account credentials for a token.

        Raises:
            AuthenticationError: If the API refuses the credentials.
        """
        body = {
            "username": self._credentials.username,
            "password": self._credentials.password,
        }
        data = self._send("POST", "/login", json=body, authenticated=False)
        self._token = str(data["token"])
        base_url = data.get("base_url")
        if base_url:
            self._api.base_url = httpx.URL(f"https://{base_url}/api/v1")
        logger.info("logged in to OpenSubtitles", extra={"ctx": {"base_url": base_url}})

    def quota(self) -> Quota:
        """Return today's remaining and allowed downloads."""
        data = self._send("GET", "/infos/user")["data"]
        return Quota(
            remaining=int(data["remaining_downloads"]),
            allowed=int(data["allowed_downloads"]),
        )

    def find_imdb_id(self, title: str, year: str) -> ImdbId | None:
        """Return the IMDb id of the movie ``title`` from ``year``, if found.

        A movie of exactly that year wins. Otherwise a movie with exactly the
        same title up to `YEAR_TOLERANCE` years away is accepted: festival
        and release years differ (``Kwaidan`` 1964 vs 1965). The year is not
        sent as a filter for that reason.
        """
        movies = [
            item.get("attributes", {})
            for item in self._send(
                "GET", "/features", params={"query": title.lower()}
            ).get("data", [])
            if item.get("attributes", {}).get("feature_type") == "Movie"
        ]
        exact = [m for m in movies if str(m.get("year")) == year]
        near = [m for m in movies if _same_title(m, title) and _years_apart(m, year)]
        for movie in exact or near:
            imdb = movie.get("imdb_id")
            if imdb:
                return ImdbId(int(imdb))
        return None

    def search(
        self,
        *,
        moviehash: MovieHash | None = None,
        imdb_id: ImdbId | None = None,
        title: str | None = None,
        year: str | None = None,
    ) -> list[Candidate]:
        """Return French subtitles found by moviehash, IMDb id or title (page 1).

        Hearing-impaired and AI-translated results are excluded by the API;
        machine-translated ones are excluded by default (sending the default
        value would trigger a redirect). `rank_candidates` filters again.
        """
        params: dict[str, str | int] = {
            "ai_translated": "exclude",
            "hearing_impaired": "exclude",
            "languages": LANGUAGE,
        }
        if moviehash is not None:
            params["moviehash"] = moviehash.value
        if imdb_id is not None:
            params["imdb_id"] = imdb_id.number
        if title is not None:
            params["query"] = title.lower()
        if year is not None:
            params["year"] = year
        data = self._send("GET", "/subtitles", params=params)
        candidates = [_candidate(item) for item in data.get("data", [])]
        return [candidate for candidate in candidates if candidate is not None]

    def download(self, file_id: int) -> Download:
        """Download one subtitle file; costs one download of the daily quota.

        Raises:
            QuotaExceededError: If no download is left today.
        """
        data = self._send("POST", "/download", json={"file_id": file_id})
        response = self._request(self._files, "GET", str(data["link"]), {})
        return Download(
            file_id=file_id,
            content=response.content,
            remaining=int(data.get("remaining", 0)),
        )

    def _send(
        self,
        method: str,
        path: str,
        *,
        params: Mapping[str, str | int] | None = None,
        json: Json | None = None,
        authenticated: bool = True,
    ) -> Json:
        headers: dict[str, str] = {}
        if authenticated:
            if self._token is None:
                raise AuthenticationError("call login() before using the API")
            headers["Authorization"] = f"Bearer {self._token}"
        sorted_params = dict(sorted((params or {}).items()))
        options: Json = {"headers": headers, "params": sorted_params, "json": json}
        response = self._request(self._api, method, path, options)
        result: Json = response.json()
        return result

    def _request(
        self, http: httpx.Client, method: str, url: str, options: Json
    ) -> httpx.Response:
        for delay in (*RETRY_DELAYS_S, None):
            self._respect_rate_limit()
            try:
                response = http.request(method, url, **options)
            except httpx.TransportError as error:
                logger.warning("network error", extra={"ctx": {"error": str(error)}})
            else:
                if response.status_code not in _TRANSIENT_STATUSES:
                    return self._checked(response)
                logger.warning(
                    "transient API error",
                    extra={"ctx": {"status": response.status_code, "url": url}},
                )
            if delay is not None:
                self._sleep(delay)
        raise NetworkError(f"{method} {url} failed after {len(RETRY_DELAYS_S)} retries")

    @staticmethod
    def _checked(response: httpx.Response) -> httpx.Response:
        if response.status_code == httpx.codes.UNAUTHORIZED:
            raise AuthenticationError("OpenSubtitles refused the credentials")
        if response.status_code == httpx.codes.NOT_ACCEPTABLE:
            raise QuotaExceededError("daily download quota exhausted")
        if response.is_error:
            raise OpenSubtitlesError(
                f"HTTP {response.status_code} on {response.request.url.path}"
            )
        return response

    def _respect_rate_limit(self) -> None:
        now = self._clock()
        if self._last_request_at is not None:
            wait = MIN_REQUEST_INTERVAL_S - (now - self._last_request_at)
            if wait > 0:
                self._sleep(wait)
        self._last_request_at = self._clock()
