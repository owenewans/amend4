#!/bin/sh
# Rebuilds assets/fonts from the upstream variable fonts. Needs fonttools.
#   build-fonts.sh MaterialSymbolsRounded.ttf MaterialSymbolsRounded.codepoints GoogleSans.ttf GoogleSansFlex.ttf
set -eu
symbols=$1 codepoints=$2 sans=$3
root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -r "$work"' EXIT

# plugins may ask for any glyph, so the filled font keeps all of them, and the names to find them by.
# Of the outlined one only what is named in src/ui/icons.rs is kept
sort "$codepoints" >"$root/assets/symbols.txt"
points=$(sed -n 's/.*"\(\\u{\([0-9a-f]*\)}\)".*/\2/p' "$root/src/ui/icons.rs" | sort -u | paste -sd,)

# most icons are drawn at 18 to 24 pixels, so they are cut for that size: opsz 20, and heavy enough to
# stand next to medium text. Filled is the usual style, the outline marks what is not chosen
for style in Outline:0:500 Fill:1:600; do
    name=${style%%:*} weight=${style##*:} fill=${style#*:}
    fill=${fill%:*}
    [ "$name" = Outline ] && kept=$points || kept=U+E000-F8FF,U+F0000-FFFFD
    pyftsubset "$symbols" --unicodes="$kept" --layout-features='' --output-file="$work/$name.ttf"
    fonttools varLib.instancer -q "$work/$name.ttf" FILL="$fill" GRAD=0 opsz=20 wght="$weight" -o "$work/$name-static.ttf"
    python3 -I "$root/tools/rename-font.py" "$work/$name-static.ttf" "Amend4 Symbols $name" "$root/assets/fonts/Amend4Symbols-$name.ttf"
done

# weight stays variable, the axes the shell never moves are pinned
pyftsubset "$sans" --unicodes=U+0020-024F,U+02C6-02DD,U+0370-052F,U+1E00-1EFF,U+2000-206F,U+20A0-20BF,U+2100-2122,U+2190-2193,U+2212 \
    --layout-features='tnum,kern' --output-file="$work/sans.ttf"
fonttools varLib.instancer -q "$work/sans.ttf" GRAD=0 opsz=18 -o "$work/sans-pinned.ttf"
python3 -I "$root/tools/rename-font.py" "$work/sans-pinned.ttf" "Amend4 Sans" "$root/assets/fonts/Amend4Sans.ttf" --tabular

# the desktop clock is set in the heaviest weight there is, digits only
if [ $# -gt 3 ]; then
    pyftsubset "$4" --unicodes=U+0030-003A --layout-features='tnum' --output-file="$work/clock.ttf"
    fonttools varLib.instancer -q "$work/clock.ttf" GRAD=0 ROND=0 opsz=144 slnt=0 wdth=100 wght=1000 -o "$work/clock-static.ttf"
    python3 -I "$root/tools/rename-font.py" "$work/clock-static.ttf" "Amend4 Clock" "$root/assets/fonts/Amend4Clock.ttf"
fi
