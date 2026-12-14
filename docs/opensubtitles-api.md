# OpenSubtitles REST API — verified behavior

Facts checked against the live API on 2026-12-14 (spike, task T1), with a
free account. The official docs pages were unreachable that day, so this
file is the reference for `src/fetch_subs/opensubtitles.py`. Recorded,
scrubbed responses live in `tests/fixtures/opensubtitles/`.

## Connection

- Base URL: `https://api.opensubtitles.com/api/v1`; login also returns a
  `base_url` (`api.opensubtitles.com` for a free account) — use it for the
  calls that follow.
- Headers: `Api-Key: <key>`, `User-Agent: FilmSubs v<version>`,
  `Accept: application/json`; after login `Authorization: Bearer <token>`.
- **The gateway rejects any User-Agent containing "fetch"** with
  `403 {"error": "Blocked (kong-user-agent-block)"}` on `/login`. Hence the
  product name `FilmSubs` in the User-Agent.
- Rate limit: 5 requests/s, reported in `ratelimit-remaining` /
  `x-ratelimit-remaining-second` headers.
- Query parameters must be sorted alphabetically, lower-case, and must not
  repeat a default value (`machine_translated=exclude` is the default): any
  other form gets a `301` to the normalized URL. The client sends
  normalized parameters and still follows redirects.

## Endpoints used

| Call                                                                                                               | Notes                                                                                            |
| ------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------ |
| `POST /login` `{username, password}`                                                                               | → `token`, `base_url`, `user.allowed_downloads`                                                  |
| `GET /infos/user`                                                                                                  | → `data.remaining_downloads`, `data.allowed_downloads` (20 for a free account)                   |
| `GET /features?query=`                                                                                             | → `data[].attributes.imdb_id` (int), `feature_type` (`Movie`), `year` (string), `original_title` |
| `GET /subtitles?languages=fr&moviehash=`                                                                           | moviehash search; empty `data` when unknown                                                      |
| `GET /subtitles?ai_translated=exclude&hearing_impaired=exclude&imdb_id=<int>&languages=fr&order_by=download_count` | IMDb id as an integer, no `tt` prefix                                                            |
| `POST /download {file_id}`                                                                                         | → `link` (temporary), `file_name`, `remaining`, `reset_time_utc`; counts one download            |

Subtitle attributes used by `Candidate`: `files[0].file_id`, `release`,
`from_trusted`, `download_count`, `ratings`, `hearing_impaired`,
`machine_translated`, `ai_translated`, `fps`, `uploader.name`,
`feature_details.imdb_id`, `foreign_parts_only`; `moviehash_match` is
present only on moviehash searches (absent = false).

Observed on the real library (2026-12-14):

- A `query=` title search on `/subtitles` returns files of other films
  sharing words with the title, and many files with no
  `feature_details.imdb_id` at all (44 of 50 for one film): only files whose
  IMDb id equals the film's are kept.
- `/features` years can differ from the library's year by 1-2 years
  (`Kwaidan` 1964 vs 1965, `Hundreds of Beavers` 2022 vs 2024): the client
  queries by title only and accepts an exact-title movie within 2 years.
- Forced (partial) French files appear both flagged `foreign_parts_only`
  and only marked in the release name (`[Forcés]`); both are excluded.

## Quota

20 downloads per day for a free logged-in account, reset at
**23:59:59 UTC** (fixed daily reset, `reset_time_utc` in the download
response), not a rolling 24 h window.
