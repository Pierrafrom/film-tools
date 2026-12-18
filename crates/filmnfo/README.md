# filmnfo

Write a Kodi `.nfo` file for every film of the library that has none, from
[TMDB](https://www.themoviedb.org/). The file carries the TMDB and IMDb ids,
so Kodi stops guessing between two films with the same title, and it works
offline. Behavior is specified in
[docs/specs/005-filmnfo/spec.md](../../docs/specs/005-filmnfo/spec.md)
(requirement ids `R1`…`R10`).

## Install

From the repository root, with [rustup](https://rustup.rs/) installed:

```powershell
cargo install --path crates/filmnfo     # puts filmnfo.exe in ~/.cargo/bin
```

## One-time setup: a TMDB key

1. Create a free account on [themoviedb.org](https://www.themoviedb.org/).
1. In Settings → API, request an API key (personal use) and copy it.
1. Store it as a Windows **User** environment variable, then open a new
   terminal:

```powershell
[Environment]::SetEnvironmentVariable('TMDB_API_KEY', '<key>', 'User')
```

Either the short "API Key" or the long "API Read Access Token" works. The key
is never printed, logged or written to a file.

## Usage

```powershell
filmnfo --dry-run                    # look every film up, show what would be written
filmnfo                              # preview, then ask before writing
filmnfo --film "Drive (2011)"        # one film
filmnfo --yes                        # write the unambiguous ones without asking
filmnfo --film "Hard Boiled (1992)" --tmdb 11782   # settle an ambiguous film by its TMDB id
filmnfo D:\Films --language en-US    # another library, English metadata
```

The library is the first argument, else `$ORGANIZE_FILMS_LIBRARY`, else the
current folder.

How a film is handled:

| Situation                                      | Result                                     |
| ---------------------------------------------- | ------------------------------------------ |
| The folder already has any `.nfo`              | Skipped, never overwritten or edited       |
| The folder has no video, or more than one      | Skipped                                    |
| One TMDB film matches title and year (±1 year) | Written                                    |
| Several fit (two films called *Drive*)         | You pick from up to five; `--yes` skips it |
| Nothing found                                  | Skipped                                    |

The file is named after the video (`Drive (2011) [1080p].nfo`), which is
Kodi's first naming rule. Text is French with the plot and tagline completed
from English when TMDB has no French one. Nothing is written without a
preview and a yes, unless `--yes`; an existing file is never replaced, even
if it appears while you decide.

Exit codes: `0` everything written or already fine, `1` some films skipped
or failed, `2` usage problem (no key, unreadable library, unknown film).

From filmdash, `n` on a film with no `.nfo` runs `filmnfo --film "Title (Year)"`
for you (command overridable with `FILMDASH_NFO`, see the
[filmdash README](../filmdash/README.md)).

After a run, ask Kodi to refresh: Settings → Media → Videos → *Update
library*, or let it scan on start-up.

## Development

```powershell
cargo nextest run -p filmnfo            # unit and end-to-end tests
cargo llvm-cov nextest -p filmnfo       # coverage, above 90 %
```

Tests never reach TMDB: unit tests use a fake database and a local TCP
server, the end-to-end tests run the real binary against that server through
`FILMNFO_TMDB_URL`. No live call is part of the test suite, so the quota and
the key are never involved.
