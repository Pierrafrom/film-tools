# film-tools — monorepo context

Tools for the Kodi film library at `C:\Users\pierr\Videos\Films` (Windows
first). Start with [README.md](README.md); each tool has its own CLAUDE.md
with its constraints, read it before touching that tool:

- [python/organize-films/CLAUDE.md](python/organize-films/CLAUDE.md)
- [python/fetch-subs/CLAUDE.md](python/fetch-subs/CLAUDE.md)
- `crates/<tool>/` for the Rust tools, specs in [docs/specs/](docs/specs/)

## Rules across tools

- The library is real data: tests never write into it. Copy samples to a
  temp dir; any tool that writes there does it through an explicit,
  previewed step (organize-films' `Plan`, fetch-subs' `FilmPipeline`).
- Tools talk to each other through their CLIs, exit codes and documented
  files (fetch-subs reports and state), never by importing each other
  across languages.
- Run Python commands from the package folder (`python/<tool>`); run cargo
  from the repo root (one workspace, shared `[workspace.lints]`).
- Commit scope = tool name (`feat(subkit): ...`, `fix(fetch-subs): ...`);
  one tool per commit unless a change is genuinely cross-tool.
- Secrets: see fetch-subs' CLAUDE.md (OpenSubtitles credentials are User
  env vars, never printed or stored).
