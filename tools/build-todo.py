import math
import os
import re
import subprocess
import tempfile
from html import escape
from pathlib import Path

TODO = [
    "Updates without compiling",
    "A default terminal",
    "Terminal editors for text files",
    "Clearer signs for complex icons",
    "Own symbols for mail and archives",
    "Everything here in main",
]
DONE = [
    "Root password asked by the shell",
    "Passwords from KeePassXC",
    "Dolphin and Prism in theme colors",
    "Flat app icons",
    "Default apps in the settings",
    "Updates from any branch",
]

BACK = "#1d1728"
INK = "#f3edff"
QUIET = "#c9bedd"
CARDS = [
    ("To do", TODO, "\ue6b1", "#ffb59c", "#5a1c00", "#eba48c", False),
    ("Done", DONE, "\ue877", "#9ad97c", "#12380a", "#8ac66d", True),
]

WIDE = 794
GAP = 12
HEAD = 150
ROW = 88
LINE = 6

ROOT = Path(__file__).resolve().parent.parent
IMAGES = ROOT / "docs" / "images"
WORK = tempfile.TemporaryDirectory()
FONTS = Path(WORK.name) / "fonts.conf"
FONTS.write_text(
    f'<?xml version="1.0"?><fontconfig><dir>{escape(str(ROOT / "assets" / "fonts"))}</dir>'
    f"<cachedir>{escape(WORK.name)}</cachedir></fontconfig>"
)


def outline(words, size, font, weight, fill, x, middle):
    page = (
        f'<svg xmlns="http://www.w3.org/2000/svg" width="2000" height="300"><text x="0" y="200" '
        f'font-family="{font}" font-weight="{weight}" font-size="{size}">{escape(words)}</text></svg>'
    )
    own = os.environ | {"FONTCONFIG_FILE": str(FONTS)}
    drawn = subprocess.run(["rsvg-convert", "-f", "svg"], input=page.encode(), capture_output=True, check=True, env=own).stdout.decode()
    paths = re.findall(r' d="([^"]*)"', drawn)
    if not paths:
        raise SystemExit(f"nothing drawn for {words!r}")
    path = re.sub(r"\s*([MLCZ])\s*", r"\1", re.sub(r"-?\d+\.\d+", lambda number: f"{float(number[0]):.1f}", "".join(paths)))
    return f'<path transform="translate({x:g} {middle - 200:g})" d="{path}" fill="{fill}"/>'


def cookie(radius, bumps):
    points = []
    for step in range(120):
        turn = math.tau * step / 120
        far = radius * (0.92 + 0.08 * math.cos(bumps * turn))
        points.append(f"{far * math.cos(turn):.1f} {far * math.sin(turn):.1f}")
    return f"M{'L'.join(points)}Z"


def box(x, y, width, height, top, bottom, fill):
    return (
        f'<path d="M{x + top} {y}H{x + width - top}A{top} {top} 0 0 1 {x + width} {y + top}V{y + height - bottom}'
        f"A{bottom} {bottom} 0 0 1 {x + width - bottom} {y + height}H{x + bottom}A{bottom} {bottom} 0 0 1 {x} {y + height - bottom}"
        f'V{y + top}A{top} {top} 0 0 1 {x + top} {y}Z" fill="{fill}"/>'
    )


def card(x, y, number):
    title, items, symbol, fill, ink, shade, is_done = CARDS[number]
    clip = f"c{number}"
    parts = [
        f'<clipPath id="{clip}">{box(x, y, WIDE, HEAD, 56, 16, fill)}</clipPath>',
        box(x, y, WIDE, HEAD, 56, 16, fill),
        f'<g clip-path="url(#{clip})"><g transform="translate({x + 470} {y + 150})"><path d="{cookie(118, 9)}" fill="{shade}"/></g></g>',
        outline(title, 68, "Amend4 Sans", 600, ink, x + 48, y + 98),
        f'<g transform="translate({x + WIDE - 90} {y + 75})"><path class="t" d="{cookie(56, 12 if is_done else 8)}" fill="{ink}"/></g>',
        outline(symbol, 56, "Amend4 Symbols Fill", 400, fill, x + WIDE - 118, y + 103),
    ]
    for index, item in enumerate(items):
        top = y + HEAD + LINE + index * (ROW + LINE)
        middle = top + ROW / 2
        parts.append(box(x, top, WIDE, ROW, 16, 56 if index == len(items) - 1 else 16, BACK))
        if is_done:
            parts.append(f'<g transform="translate({x + 62} {middle})"><path d="{cookie(27, 9)}" fill="{fill}"/></g>')
            parts.append(
                f'<path d="M{x + 51} {middle + 1}l7.500 7.500l15-15.500" fill="none" stroke="{ink}" stroke-width="5.500" '
                'stroke-linecap="round" stroke-linejoin="round"/>'
            )
        else:
            parts.append(f'<circle cx="{x + 62}" cy="{middle}" r="21" fill="none" stroke="{fill}" stroke-width="5.500"/>')
        parts.append(outline(item, 38, "Amend4 Sans", 500, QUIET if is_done else INK, x + 112, middle + 13))
    return "".join(parts)


def tall(number):
    return HEAD + len(CARDS[number][1]) * (ROW + LINE)


def picture(name, width, height, cards):
    IMAGES.joinpath(name).write_text(
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}" role="img">'
        "<title>To do and done</title><style>@keyframes t{to{transform:rotate(360deg)}}.t{animation:t 60s linear infinite}"
        f"@media(prefers-reduced-motion:reduce){{.t{{animation:none}}}}</style>{cards}</svg>\n"
    )


picture("todo.svg", 1600, max(tall(0), tall(1)), card(0, 0, 0) + card(WIDE + GAP, 0, 1))
picture("todo-narrow.svg", WIDE, tall(0) + GAP + tall(1), card(0, 0, 0) + card(0, tall(0) + GAP, 1))

print("To do: " + ", ".join(TODO) + ". Done: " + ", ".join(DONE))
