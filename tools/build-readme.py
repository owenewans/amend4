# Draws the Russian pictures of the readme after the English ones, and the buttons that lead from one to
# the other. It takes rsvg-convert, and writes into docs/images.

import os
import re
import subprocess
import tempfile
from html import escape
from pathlib import Path

HEADS = {
    "colors": "Цвета из ваших обоев",
    "bar": "Панель в шести формах",
    "launcher": "Одно поле находит всё",
    "player": "Текст песни в такт",
    "clock": "Часы, которые тянутся",
    "wallpapers": "Обои без конца",
    "notifications": "Уведомления в порядке",
    "panels": "Весь день в панелях",
    "lock": "Замок, который цветёт",
    "screenshots": "Снимки, на которых рисуют",
    "settings": "Настройки без перезапуска",
    "plugins": "Плагины на простом Lua",
    "install": "Установка",
    "keys": "Назначьте клавиши",
}
BUTTONS = {"install": "Установка", "keys": "Клавиши", "manual": "Справка", "plugins": "Плагины"}
KEYS = ["Лаунчер", "Буфер обмена", "Снимок экрана", "Управление", "Окна", "Настройки", "Блокировка", "Громкость"]

INK = "#f3edff"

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

for name, words in HEADS.items():
    translate(f"head-{name}", words, 70, 57, 113)
for name, words in BUTTONS.items():
    translate(f"nav-{name}", words, 22, 56, 33.8)
for name in STARTS:
    translate_keys(name)
button("nav-russian.svg", "На русском", "\ue8e2")
button("nav-english.svg", "In English", "\ue8e2")
