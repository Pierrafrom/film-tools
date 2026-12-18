"""``show-films``: read-only listing of a library with sizes, sorted and filtered."""

import argparse
from collections.abc import Sequence
from pathlib import Path

from organize_films.cli_common import (
    LIBRARY_ENV_VAR,
    make_stdout_unicode_safe,
    resolve_library,
)
from organize_films.filetree import scan
from organize_films.tree_view import SizeColumn, SortKey, TreeView, ViewOptions

EXIT_OK = 0


def _positive_int(text: str) -> int:
    value = int(text)
    if value < 1:
        raise argparse.ArgumentTypeError("must be at least 1")
    return value


def _build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="show-films",
        description=(
            "Show a folder with its sizes, biggest first, and the total size of "
            "the whole directory. Read-only: nothing is ever modified. Default "
            "is a ranked list of the direct entries; --tree shows every level."
        ),
        epilog=(
            "examples:\n"
            "  show-films D:\\Films                      biggest entries first\n"
            "  show-films D:\\Films --tree               full tree, sorted by size\n"
            "  show-films D:\\Films -t -d                tree of folders only\n"
            "  show-films D:\\Films -t --sizes folders   sizes on folders, not files\n"
            "  show-films D:\\Films -L 2 -n 10           10 biggest entries, 2 levels\n"
            "  show-films D:\\Films -s date              newest first\n"
            f"  without LIBRARY: ${LIBRARY_ENV_VAR}, else the current folder"
        ),
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument(
        "library",
        nargs="?",
        type=Path,
        metavar="LIBRARY",
        help=f"folder to show (default: ${LIBRARY_ENV_VAR}, else current folder)",
    )
    parser.add_argument(
        "-t",
        "--tree",
        action="store_true",
        help="show the hierarchy instead of a ranked list",
    )
    parser.add_argument(
        "-s",
        "--sort",
        type=SortKey,
        choices=list(SortKey),
        default=SortKey.SIZE,
        help="size: biggest first, name: A-Z, date: newest first (default: size)",
    )
    parser.add_argument(
        "-r", "--reverse", action="store_true", help="reverse the sort direction"
    )
    parser.add_argument("-d", "--folders-only", action="store_true", help="hide files")
    parser.add_argument(
        "--sizes",
        type=SizeColumn,
        choices=list(SizeColumn),
        default=SizeColumn.ALL,
        help="which entries get a size: all, folders, files, none (default: all)",
    )
    parser.add_argument(
        "--no-date", action="store_true", help="hide the modification date"
    )
    parser.add_argument(
        "-b", "--bytes", action="store_true", help="exact sizes in bytes"
    )
    parser.add_argument(
        "-L",
        "--depth",
        type=_positive_int,
        metavar="N",
        help="levels to show (default: 1 for the list, unlimited for --tree)",
    )
    parser.add_argument(
        "-n",
        "--top",
        type=_positive_int,
        metavar="N",
        help="keep only the N first entries (per folder with --tree)",
    )
    return parser


def main(argv: Sequence[str] | None = None) -> int:
    """Run the ``show-films`` command line interface.

    Args:
        argv: Arguments without the program name; ``None`` reads ``sys.argv``.

    Returns:
        ``0`` on success. Usage errors exit with ``2`` through ``argparse``.
    """
    parser = _build_parser()
    args = parser.parse_args(argv)
    library = resolve_library(parser, args.library, fallback=Path.cwd())
    options = ViewOptions(
        sort=args.sort,
        reverse=args.reverse,
        folders_only=args.folders_only,
        sizes=args.sizes,
        show_date=not args.no_date,
        exact_bytes=args.bytes,
        max_depth=args.depth,
        top=args.top,
    )

    make_stdout_unicode_safe()
    root = scan(library)
    view = TreeView(options)
    lines = view.render_tree(root) if args.tree else view.render_list(root)
    print("\n".join(lines))
    print()
    print(view.summary(root))
    return EXIT_OK
