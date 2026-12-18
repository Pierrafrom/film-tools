"""Turn the frames printed by `cargo run --example demo_frames` into a GIF.

Usage (from the repository root):

    cargo run -q -p filmdash --example demo_frames > frames.jsonl
    uv run --with pillow docs/demo/render.py frames.jsonl docs/assets/filmdash.gif

Each line of the input is one terminal frame (cells with colors and
modifiers) and how long to show it; the output is an animated GIF.
"""

import json
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

BACKGROUND = (30, 30, 46)
FOREGROUND = (205, 214, 244)
SELECTION = (69, 71, 90)
FONT_SIZE = 18
PADDING = 14
BOLD = 1
DIM = 2
REVERSED = 64
NAMED = {
    "Black": (69, 71, 90),
    "Red": (243, 139, 168),
    "Green": (166, 227, 161),
    "Yellow": (249, 226, 175),
    "Blue": (137, 180, 250),
    "Magenta": (203, 166, 247),
    "Cyan": (148, 226, 213),
    "Gray": (166, 173, 200),
    "DarkGray": (108, 112, 134),
    "LightRed": (243, 139, 168),
    "LightGreen": (166, 227, 161),
    "LightYellow": (249, 226, 175),
    "LightBlue": (137, 180, 250),
    "LightMagenta": (245, 194, 231),
    "LightCyan": (148, 226, 213),
    "White": (255, 255, 255),
}
FONT_CANDIDATES = [
    ("C:/Windows/Fonts/CascadiaMono.ttf", "C:/Windows/Fonts/Cascadia Mono Bold.otf"),
    (
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf",
    ),
]


def load_fonts() -> tuple[ImageFont.FreeTypeFont, ImageFont.FreeTypeFont]:
    for regular, bold in FONT_CANDIDATES:
        if Path(regular).exists() and Path(bold).exists():
            return ImageFont.truetype(regular, FONT_SIZE), ImageFont.truetype(
                bold, FONT_SIZE
            )
    sys.exit("no monospace font found: edit FONT_CANDIDATES")


def color(name: str, default: tuple[int, int, int]) -> tuple[int, int, int]:
    if name.startswith("#"):
        return tuple(int(name[index : index + 2], 16) for index in (1, 3, 5))  # type: ignore[return-value]
    return NAMED.get(name, default)


def draw_frame(rows: list[list[list]], fonts, cell: tuple[int, int]) -> Image.Image:
    regular, bold = fonts
    width, height = cell
    columns, lines = len(rows[0]), len(rows)
    image = Image.new(
        "RGB", (columns * width + 2 * PADDING, lines * height + 2 * PADDING), BACKGROUND
    )
    pen = ImageDraw.Draw(image)
    for y, row in enumerate(rows):
        for x, (symbol, fg, bg, modifiers) in enumerate(row):
            foreground, background = color(fg, FOREGROUND), color(bg, BACKGROUND)
            if modifiers & REVERSED:
                # A terminal swaps the two colors; a soft highlight keeps the
                # colored cells readable in a GIF.
                background = SELECTION
                foreground = foreground if fg != "Reset" else FOREGROUND
            left, top = PADDING + x * width, PADDING + y * height
            if background != BACKGROUND:
                pen.rectangle([left, top, left + width, top + height], fill=background)
            if symbol.strip():
                if modifiers & DIM:
                    foreground = tuple(
                        (a + b) // 2
                        for a, b in zip(foreground, background, strict=True)
                    )
                pen.text(
                    (left, top),
                    symbol,
                    font=bold if modifiers & BOLD else regular,
                    fill=foreground,
                )
    return image


def main(source: str, target: str) -> None:
    fonts = load_fonts()
    cell = (round(fonts[0].getlength("M")), FONT_SIZE + 6)
    frames, durations = [], []
    for line in Path(source).read_text(encoding="utf-8").splitlines():
        data = json.loads(line)
        frames.append(
            draw_frame(data["rows"], fonts, cell).quantize(
                colors=48, method=Image.Quantize.MEDIANCUT
            )
        )
        durations.append(data["hold_ms"])
    frames[0].save(
        target,
        save_all=True,
        append_images=frames[1:],
        duration=durations,
        loop=0,
        optimize=True,
        disposal=1,
    )
    print(f"{len(frames)} frames -> {target}")


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
