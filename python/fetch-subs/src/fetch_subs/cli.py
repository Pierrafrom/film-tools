"""Command line: ``fetch-subs [LIBRARY] [options]`` and its subcommands.

Subcommands: `upload`, `set-original`, `doctor`, `refresh`.

Exit codes: 0 success, cancelled or skips only; 1 at least one film
``failed``; 2 usage or environment error (spec "Contracts").
"""

import argparse
import logging
import re
import sys
from collections import Counter
from collections.abc import Callable, Sequence
from contextlib import AbstractContextManager, nullcontext
from pathlib import Path
from typing import Protocol, TextIO

from organize_films.cli_common import make_stdout_unicode_safe, resolve_library

from fetch_subs.app import build_refresher, open_exporter, open_session
from fetch_subs.config import ConfigurationError, Settings
from fetch_subs.doctor import Check, run_doctor
from fetch_subs.library import resolve_folder
from fetch_subs.logging_config import configure_logging, log_path
from fetch_subs.opensubtitles import OpenSubtitlesError
from fetch_subs.plan import FilmStatus, RunReport
from fetch_subs.planner import FilmPlan, Plan
from fetch_subs.refresh import RefreshItem, RefreshResult
from fetch_subs.run_lock import RunLock, RunLockedError
from fetch_subs.state import StateStore

EXIT_USAGE = 2
UPLOAD_COMMAND = "upload"
SET_ORIGINAL_COMMAND = "set-original"
DOCTOR_COMMAND = "doctor"
REFRESH_COMMAND = "refresh"
EXIT_FAILED = 1
_LANGUAGE_CODE = re.compile(r"[A-Za-z]{2,3}")
_YES = frozenset({"y", "yes", "o", "oui"})


class RunSession(Protocol):
    """What the CLI needs from a logged-in run (`app.Session`)."""

    def plan(self, film: str | None, candidate: int | None) -> Plan:
        """Build the read-only plan."""
        ...

    def apply(self, plan: Plan) -> tuple[RunReport, int]:
        """Apply the plan; return the report and the quota left."""
        ...

    def report(self, report: RunReport, quota_remaining: int) -> Path:
        """Print and save the report."""
        ...


class Exporter(Protocol):
    """What ``fetch-subs upload`` needs (`upload.UploadExporter`)."""

    def export(self, library: Path, film_filter: str | None = None) -> list[Path]:
        """Write the upload bundles; return their folders."""
        ...


class Refresher(Protocol):
    """What ``fetch-subs refresh`` needs (`refresh.SubtitleRefresher`)."""

    def plan(self, library: Path, film: str | None = None) -> list[RefreshItem]:
        """List the films whose subtitle would change."""
        ...

    def apply(self, item: RefreshItem) -> RefreshResult:
        """Refresh one film."""
        ...


SessionFactory = Callable[[Settings, Path, TextIO], AbstractContextManager[RunSession]]
ExporterFactory = Callable[[Settings], AbstractContextManager[Exporter]]
RefresherFactory = Callable[[Settings], Refresher]


def build_parser() -> argparse.ArgumentParser:
    """Return the argument parser of the main command."""
    parser = argparse.ArgumentParser(
        prog="fetch-subs",
        description="Find, sync-check and embed French subtitles from OpenSubtitles.",
    )
    parser.add_argument(
        "library",
        nargs="?",
        type=Path,
        help="library root (default: $ORGANIZE_FILMS_LIBRARY)",
    )
    parser.add_argument(
        "--dry-run", action="store_true", help="plan only, change nothing"
    )
    parser.add_argument("--yes", action="store_true", help="apply without asking")
    parser.add_argument("--film", help='only this film folder, e.g. "Heat (1995)"')
    parser.add_argument(
        "--folder",
        type=Path,
        help="film folder or library picked in Explorer; replaces LIBRARY and --film",
    )
    parser.add_argument(
        "--candidate",
        type=int,
        metavar="ID",
        help="use this OpenSubtitles file id (needs --film)",
    )
    return parser


def build_upload_parser() -> argparse.ArgumentParser:
    """Return the argument parser of ``fetch-subs upload`` (R26, R29)."""
    parser = argparse.ArgumentParser(
        prog="fetch-subs upload",
        description="Export corrected and local subtitles for manual upload.",
    )
    parser.add_argument(
        "library",
        nargs="?",
        type=Path,
        help="library root (default: $ORGANIZE_FILMS_LIBRARY)",
    )
    parser.add_argument("--film", help='only this film folder, e.g. "Heat (1995)"')
    return parser


def _language_code(value: str) -> str:
    """Accept a two- or three-letter ISO 639 code, lower-cased."""
    if not _LANGUAGE_CODE.fullmatch(value):
        raise argparse.ArgumentTypeError(f"not an ISO 639 code: {value!r}")
    return value.lower()


def build_set_original_parser() -> argparse.ArgumentParser:
    """Return the argument parser of ``fetch-subs set-original`` (R4c)."""
    parser = argparse.ArgumentParser(
        prog="fetch-subs set-original",
        description="Record a film's original language when audio track 1 "
        "is not the original version (e.g. a dub placed first).",
    )
    parser.add_argument(
        "library",
        nargs="?",
        type=Path,
        help="library root (default: $ORGANIZE_FILMS_LIBRARY)",
    )
    parser.add_argument(
        "--film", required=True, help='film folder, e.g. "Disco Boy (2023)"'
    )
    parser.add_argument(
        "--language",
        required=True,
        type=_language_code,
        help="ISO 639 code of the original version, e.g. fre, jpn",
    )
    return parser


def build_doctor_parser() -> argparse.ArgumentParser:
    """Return the argument parser of ``fetch-subs doctor`` (R30)."""
    parser = argparse.ArgumentParser(
        prog="fetch-subs doctor",
        description="Check tools, credentials, library, disk space and quota.",
    )
    parser.add_argument(
        "library",
        nargs="?",
        type=Path,
        help="library root (default: $ORGANIZE_FILMS_LIBRARY)",
    )
    return parser


def build_refresh_parser() -> argparse.ArgumentParser:
    """Return the argument parser of ``fetch-subs refresh`` (R35)."""
    parser = argparse.ArgumentParser(
        prog="fetch-subs refresh",
        description="Re-clean the subtitles this tool already embedded "
        "(repaired characters, one cue per speaker) and replace their track.",
    )
    parser.add_argument(
        "library",
        nargs="?",
        type=Path,
        help="library root (default: $ORGANIZE_FILMS_LIBRARY)",
    )
    parser.add_argument("--film", help='only this film folder, e.g. "Heat (1995)"')
    parser.add_argument(
        "--dry-run", action="store_true", help="list the changes, change nothing"
    )
    parser.add_argument("--yes", action="store_true", help="apply without asking")
    return parser


_SUBCOMMAND_PARSERS: dict[str, Callable[[], argparse.ArgumentParser]] = {
    UPLOAD_COMMAND: build_upload_parser,
    SET_ORIGINAL_COMMAND: build_set_original_parser,
    DOCTOR_COMMAND: build_doctor_parser,
    REFRESH_COMMAND: build_refresh_parser,
}


def _plan_line(film: FilmPlan) -> str:
    if film.forced_candidate is not None:
        what = f"forced candidate {film.forced_candidate}"
    elif film.reusable is not None:
        what = f"kept download {film.reusable}"
    else:
        best = film.candidates[0] if film.candidates else None
        what = f"{len(film.candidates)} candidate(s)"
        what += f", best {best.file_id} ({best.release})" if best else ""
    pending = "  [pending-quota expected]" if film.expects_pending_quota else ""
    action = film.action.value if film.action else "?"
    return f"  {action:<17} {film.folder.name}: {what}{pending}"


def render_plan(plan: Plan, console: TextIO) -> None:
    """Print the plan: actionable films one per line, settled ones counted."""
    actionable = [film for film in plan.films if film.reason is None]
    settled = [film for film in plan.films if film.reason is not None]
    console.write(
        f"Plan: {len(plan.films)} film(s), {plan.quota.remaining}/"
        f"{plan.quota.allowed} download(s) left today\n"
    )
    console.writelines(_plan_line(film) + "\n" for film in actionable)
    for film in settled:
        if film.reason is not None and film.reason.status is not FilmStatus.SKIPPED:
            detail = f" — {film.detail}" if film.detail else ""
            console.write(f"  {film.reason.value:<17} {film.folder.name}{detail}\n")
    skipped = Counter(
        film.reason.value
        for film in settled
        if film.reason is not None and film.reason.status is FilmStatus.SKIPPED
    )
    if skipped:
        summary = ", ".join(
            f"{reason} {count}" for reason, count in sorted(skipped.items())
        )
        console.write(f"  skipped: {summary}\n")
    if plan.leftovers:
        console.write(f"  {len(plan.leftovers)} interrupted temp file(s) to delete\n")


def _confirm(console: TextIO) -> bool:
    console.write("Apply this plan? [y/N] ")
    console.flush()
    return input().strip().lower() in _YES


def _run(
    session: RunSession,
    args: argparse.Namespace,
    confirm: Callable[[TextIO], bool],
    out: TextIO,
) -> int:
    plan = session.plan(args.film, args.candidate)
    render_plan(plan, out)
    if args.dry_run or not plan.films:
        return 0
    if not args.yes and not confirm(out):
        out.write("Cancelled.\n")
        return 0
    report, remaining = session.apply(plan)
    session.report(report, remaining)
    return report.exit_code


def _upload(exporter: Exporter, library: Path, film: str | None, out: TextIO) -> int:
    bundles = exporter.export(library, film)
    out.writelines(f"  {bundle}\n" for bundle in bundles)
    out.write(
        f"{len(bundles)} subtitle(s) exported. Upload them with the official "
        "OpenSubtitles uploader; info.json holds the hash, size and IMDb id.\n"
    )
    return 0


def _refresh_line(item: RefreshItem) -> str:
    repaired = ", characters repaired" if item.characters_repaired else ""
    return f"  {item.film}: {item.cues_before} -> {item.cues_after} cues{repaired}"


def _refresh(
    refresher: Refresher,
    args: argparse.Namespace,
    library: Path,
    confirm: Callable[[TextIO], bool],
    out: TextIO,
) -> int:
    items = refresher.plan(library, args.film)
    out.write(f"Refresh: {len(items)} film(s) to update\n")
    out.writelines(_refresh_line(item) + "\n" for item in items)
    if args.dry_run or not items:
        return 0
    if not args.yes and not confirm(out):
        out.write("Cancelled.\n")
        return 0
    results = []
    for item in items:
        result = refresher.apply(item)
        out.write(f"  {result.value:<16} {item.film}\n")
        results.append(result)
    return EXIT_FAILED if any(result.is_failure for result in results) else 0


def _set_original(
    state: StateStore, library: Path, film: str, language: str, out: TextIO
) -> int:
    if not (library / film).is_dir():
        out.write(f"fetch-subs: no film folder {film!r} in {library}\n")
        return EXIT_USAGE
    state.record_original_language(film, language)
    out.write(f"{film}: original language {language}\n")
    return 0


def _target_folder(parser: argparse.ArgumentParser, args: argparse.Namespace) -> None:
    """Replace ``--folder`` by the library and film it designates (R31)."""
    if args.library is not None or args.film is not None:
        parser.error("--folder replaces LIBRARY and --film")
    if not args.folder.is_dir():
        parser.error(f"--folder: {args.folder} is not a folder")
    args.library, args.film = resolve_folder(args.folder.resolve())


def _print_checks(checks: Sequence[Check], out: TextIO) -> int:
    for check in checks:
        status = "OK" if check.ok else "FAIL"
        out.write(f"{status:<5} {check.name}: {check.detail}\n")
    problems = sum(not check.ok for check in checks)
    out.write(f"{problems} problem(s) found.\n" if problems else "All checks passed.\n")
    return EXIT_USAGE if problems else 0


def main(
    argv: Sequence[str] | None = None,
    *,
    load_settings: Callable[[], Settings] = Settings.from_environment,
    session_factory: SessionFactory = open_session,
    exporter_factory: ExporterFactory = open_exporter,
    confirm: Callable[[TextIO], bool] = _confirm,
    diagnose: Callable[[Path], Sequence[Check]] = run_doctor,
    refresher_factory: RefresherFactory = build_refresher,
    console: TextIO | None = None,
) -> int:
    """Run ``fetch-subs`` or one of its subcommands; return the exit code."""
    out = console or sys.stdout
    arguments = list(sys.argv[1:] if argv is None else argv)
    command = (
        arguments[0] if arguments[:1] and arguments[0] in _SUBCOMMAND_PARSERS else None
    )
    parser = _SUBCOMMAND_PARSERS[command]() if command else build_parser()
    args = parser.parse_args(arguments[1:] if command else arguments)
    if command is None and args.folder is not None:
        _target_folder(parser, args)
    if command is None and args.candidate is not None and args.film is None:
        parser.error("--candidate needs --film")
    library = resolve_library(parser, args.library)
    if command == DOCTOR_COMMAND:
        return _print_checks(diagnose(library), out)
    try:
        settings = load_settings()
    except ConfigurationError as error:
        out.write(f"fetch-subs: {error}\n")
        return EXIT_USAGE
    configure_logging(
        log_path(settings.state_dir), logging.WARNING, settings.credentials.secrets()
    )
    writes_state = command == SET_ORIGINAL_COMMAND or (
        command in {None, REFRESH_COMMAND} and not args.dry_run
    )
    lock = RunLock(settings.state_dir) if writes_state else nullcontext()
    try:
        with lock:
            if command == SET_ORIGINAL_COMMAND:
                state = StateStore(settings.state_dir)
                return _set_original(state, library, args.film, args.language, out)
            if command == REFRESH_COMMAND:
                refresher = refresher_factory(settings)
                return _refresh(refresher, args, library, confirm, out)
            if command == UPLOAD_COMMAND:
                with exporter_factory(settings) as exporter:
                    return _upload(exporter, library, args.film, out)
            with session_factory(settings, library, out) as session:
                return _run(session, args, confirm, out)
    except RunLockedError as error:
        out.write(f"fetch-subs: {error}\n")
        return EXIT_USAGE
    except OpenSubtitlesError as error:
        out.write(f"fetch-subs: OpenSubtitles: {error}\n")
        return EXIT_USAGE


def entry_point() -> int:
    """Console-script entry: make the console Unicode-safe, then run `main`."""
    make_stdout_unicode_safe()
    return main()
