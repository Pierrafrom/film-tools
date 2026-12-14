# 0001 — Own OpenSubtitles REST client instead of subliminal

- Status: accepted
- Date: 2026-12-14

## Context

fetch-subs needs search, download and (later) upload against the
opensubtitles.com REST API, with exact control of the daily download quota
(spec R10), its own ranking (R6) and a persistent list of rejected
candidates (R8-R9). The legacy opensubtitles.org XML-RPC API is closed to
third-party apps in 2026.

## Options

1. **subliminal** — mature multi-provider library with its own scoring,
   caching and provider framework. No 2026 release found confirming its
   opensubtitles.com provider; ranking and quota handling are its own.
1. **Own thin client over `httpx`** — the five or six calls needed
   (login, `infos/user`, `subtitles`, `features`, `download`, later upload).

## Decision

Option 2. The API surface is small, the rules that matter (quota, ranking,
rejected ids) are ours anyway, and the same client will carry the upload
endpoints once they open (spec Q2).

## Consequences

- We own response parsing: field names are pinned by recorded fixtures from
  a live spike, and unknown shapes are logged at WARNING.
- No transitive provider framework to keep up to date.
- Switching to subliminal later stays possible behind the same adapter.
