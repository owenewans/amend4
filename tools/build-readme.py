import math
import os
import re
import subprocess
import tempfile
from html import escape
from pathlib import Path

LISTS = {
    "": (
        "To do",
        ["Everything here in main"],
        "Done",
        [
            "Root password asked by the shell",
            "Passwords from KeePassXC",
            "Dolphin and Prism in theme colors",
            "Flat app icons",
            "Default apps in the settings",
            "Updates from any branch", "Builds uploaded to GitHub",
        ],
    ),
    "-ru": (
        "В планах",
        ["Всё это в main"],
        "Готово",
        [
            "Пароль root спрашивает shell",
            "Пароли из KeePassXC",
            "Dolphin и Prism в цветах темы",
            "Плоские иконки программ",
            "Программы по умолчанию",
            "Обновления из любой ветки", "Загрузка билдов на GitHub",
        ],
    ),
}

HEADS = {
    "colors": "Цвета из ваших обоев",
    "bar": "Панель в шести формах",
    "launcher": "Одно поле находит всё",
    "player": "Текст песни в такт",
    "clock": "Часы, которые тянутся",
    "wallpapers": "Обои без конца",
    "notifications": "Уведомления в порядке",
    "panels": "Весь день в панелях",
    "screenshots": "Снимки, на которых рисуют",
    "settings": "Настройки без перезапуска",
    "plugins": "Плагины на простом Lua",
    "install": "Установка",
    "keys": "Назначьте клавиши",
}
BUTTONS = {"install": "Установка", "keys": "Клавиши", "manual": "Справка", "plugins": "Плагины"}
KEYS = ["Лаунчер", "Буфер обмена", "Снимок экрана", "Управление", "Окна", "Настройки", "Блокировка", "Громкость"]

BACK = "#1d1728"
INK = "#f3edff"
QUIET = "#c9bedd"
LOOKS = [
    ("\ue6b1", "#ffb59c", "#5a1c00", "#eba48c", False),
    ("\ue877", "#9ad97c", "#12380a", "#8ac66d", True),
]
SHAPES = [
    (150, 250, 120, 9, "#ffb59c"),
    (640, 90, 88, 12, "#4f378a"),
    (700, 330, 130, 7, "#d0bcff"),
    (400, 180, 46, 12, "#8bd0f0"),
    (450, 370, 62, 5, "#f2b8d0"),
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


def card(x, y, number, title, items, whole):
    symbol, fill, ink, shade, is_done = LOOKS[number]
    clip = f"c{number}"
    rest = whole - tall(items) - LINE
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
        parts.append(box(x, top, WIDE, ROW, 16, 56 if index == len(items) - 1 and rest <= 0 else 16, BACK))
        if is_done:
            parts.append(f'<g transform="translate({x + 62} {middle})"><path d="{cookie(27, 9)}" fill="{fill}"/></g>')
            parts.append(
                f'<path d="M{x + 51} {middle + 1}l7.500 7.500l15-15.500" fill="none" stroke="{ink}" stroke-width="5.500" '
                'stroke-linecap="round" stroke-linejoin="round"/>'
            )
        else:
            parts.append(f'<circle cx="{x + 62}" cy="{middle}" r="21" fill="none" stroke="{fill}" stroke-width="5.500"/>')
        parts.append(outline(item, 38, "Amend4 Sans", 500, QUIET if is_done else INK, x + 112, middle + 13))
    if rest > 0:
        top = y + tall(items) + LINE
        tile = box(x, top, WIDE, rest, 16, 56, BACK)
        parts.append(f'<clipPath id="r{number}">{tile}</clipPath>{tile}<g clip-path="url(#r{number})">')
        for left, down, radius, bumps, color in SHAPES:
            parts.append(f'<g transform="translate({x + left} {top + down})"><path class="t" d="{cookie(radius, bumps)}" fill="{color}"/></g>')
        parts.append("</g>")
    return "".join(parts)


def tall(items):
    return HEAD + len(items) * (ROW + LINE)


def picture(name, title, width, height, cards):
    IMAGES.joinpath(name).write_text(
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}" role="img">'
        f"<title>{title}</title><style>"
        "@keyframes t{to{transform:rotate(360deg)}}.t{animation:t 60s linear infinite}"
        f"@media(prefers-reduced-motion:reduce){{.t{{animation:none}}}}</style>{cards}</svg>\n"
    )


def edges(drawn):
    shift = float(re.search(r"translate\(([\d.-]+)", drawn)[1])
    numbers = re.findall(r"-?[\d.]+", re.search(r' d="([^"]*)"', drawn)[1])
    return shift + max(float(number) for number in numbers[::2])


def button(name, words, symbol):
    text = outline(words, 22, "Amend4 Sans", 600, "#381e72", 56, 33.8)
    width = round(edges(text) + 24)
    IMAGES.joinpath(name).write_text(
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="52" viewBox="0 0 {width} 52" role="img"><title>{words}</title>'
        f'<rect width="{width}" height="52" rx="26" fill="#d0bcff"/>'
        f'{outline(symbol, 24, "Amend4 Symbols Fill", 400, "#381e72", 22, 38)}{text}</svg>\n'
    )


def translate(name, words, size, x, baseline):
    drawn = IMAGES.joinpath(f"{name}.svg").read_text()
    start = drawn.rindex("<path")
    fill = re.search(r'fill="([^"]+)"', drawn[start:])[1]
    if name.startswith("head-") and min(float(left) for left in re.findall(r"M(-?[\d.]+)", drawn[start:])) > 220:
        x += 220
    text = outline(words, size, "Amend4 Sans", 600, fill, x, baseline)
    drawn = re.sub(r"<title>.*?</title>", f"<title>{words}</title>", drawn[:start] + text + "</svg>\n")
    if name.startswith("nav-"):
        old = re.search(r'width="(\d+)"', drawn)[1]
        new = round(edges(text) + 24)
        exact = float(re.search(r"A(?:9|26) (?:9|26) 0 0 1 (\d+\.\d) ", drawn)[1])
        drawn = drawn.replace(f'width="{old}"', f'width="{new}"', 1).replace(f"0 0 {old} 52", f"0 0 {new} 52", 1)
        shape = re.search(r'<path d="([^"]*)"', drawn)[1]
        moved = re.sub(r"\d+\.\d", lambda number: f"{float(number[0]) + new - exact:.1f}" if float(number[0]) > 60 else number[0], shape)
        drawn = drawn.replace(shape, moved, 1)
    IMAGES.joinpath(f"{name}-ru.svg").write_text(drawn)


def translate_keys(name):
    drawn = IMAGES.joinpath(f"{name}.svg").read_text().replace("<title>Keys</title>", "<title>Клавиши</title>")
    words = iter(KEYS)

    def label(found):
        numbers = [float(number) for number in re.findall(r"-?\d+(?:\.\d+)?", found[1])]
        row = 0 if numbers[1] < 250 else round((numbers[1] - 190) / 280)
        card_left = max(edge for edge in STARTS[name] if edge <= numbers[0])
        return outline(next(words), 36, "Amend4 Sans", 600, INK, card_left + 32, 190 + row * 280) + found[2]

    drawn = re.sub(r'<path d="([^"]*)" fill="#f3edff"/>(<path d="[^"]*" fill="#c9bedd"/>)', label, drawn)
    IMAGES.joinpath(f"{name}-ru.svg").write_text(drawn)


STARTS = {"keys": [0, 403, 806, 1209], "keys-narrow": [0, 406]}

for ending, (left, todo, right, done) in LISTS.items():
    first, second = tall(todo), tall(done)
    whole = max(first, second)
    title = f"{left}, {right.lower()}"
    picture(f"todo{ending}.svg", title, 1600, whole, card(0, 0, 0, left, todo, whole) + card(WIDE + GAP, 0, 1, right, done, whole))
    picture(
        f"todo-narrow{ending}.svg",
        title,
        WIDE,
        first + GAP + second,
        card(0, 0, 0, left, todo, first) + card(0, first + GAP, 1, right, done, second),
    )
    print(f"{left}: {', '.join(todo)}. {right}: {', '.join(done)}")

for name, words in HEADS.items():
    translate(f"head-{name}", words, 70, 57, 113)
for name, words in BUTTONS.items():
    translate(f"nav-{name}", words, 22, 56, 33.8)
for name in STARTS:
    translate_keys(name)
button("nav-russian.svg", "На русском", "\ue8e2")
button("nav-english.svg", "In English", "\ue8e2")
