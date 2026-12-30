import json
import os

import bpy

COLORS = "@state@/colors.json"
STEP = 3.0

seen = None


def parsed(text):
    return [int(text[place:place + 2], 16) / 255 for place in (1, 3, 5)]


def mixed(first, second, part):
    return [one + (two - one) * part for one, two in zip(first, second)]


def changed(color, scheme):
    high, low = max(color), min(color)

    if high - low < 0.02:
        steps = scheme["steps"]
        place = high * (len(steps) - 1)
        index = min(int(place), len(steps) - 2)

        return mixed(steps[index], steps[index + 1], place - index)

    red, green, blue = color

    if blue == high and blue - red > 0.15 and green < blue and green > red:
        return scheme["accent"]

    return None


def walk(item, scheme, depth=0):
    for name, prop in item.bl_rna.properties.items():
        if name == "rna_type":
            continue

        if prop.type == "POINTER" and depth < 6:
            inside = getattr(item, name, None)

            if inside is not None:
                walk(inside, scheme, depth + 1)
        elif prop.type == "FLOAT" and prop.subtype in {"COLOR", "COLOR_GAMMA"} and prop.array_length in (3, 4) and not prop.is_readonly:
            color = list(getattr(item, name))
            fresh = changed(color[:3], scheme)

            if fresh is not None:
                setattr(item, name, fresh + color[3:])


def paint():
    with open(COLORS, encoding="utf-8") as file:
        colors = {name: parsed(value) for name, value in json.load(file).items() if isinstance(value, str) and value.startswith("#") and len(value) == 7}

    names = ["surface_container_lowest", "surface", "surface_container_low", "surface_container_highest", "outline_variant", "outline", "on_surface_variant", "on_surface", "on_surface"]
    accent = mixed(colors["secondary_container"], colors["primary"], 0.12)

    preferences = bpy.context.preferences
    was_dirty = preferences.is_dirty

    bpy.ops.preferences.reset_default_theme()

    theme = preferences.themes[0]
    walk(theme, {"steps": [colors[name] for name in names], "accent": accent})

    for name in theme.user_interface.bl_rna.properties.keys():
        if name.startswith("wcol_"):
            part = getattr(theme.user_interface, name)

            if hasattr(part, "text_sel"):
                part.text = colors["on_surface"]
                part.text_sel = colors["on_secondary_container"]

    preferences.is_dirty = was_dirty


def watch():
    global seen

    if not os.path.exists(__file__):
        bpy.ops.preferences.reset_default_theme()

        return None

    try:
        now = os.stat(COLORS).st_mtime_ns

        if now != seen:
            seen = now
            paint()
    except (OSError, KeyError, ValueError, RuntimeError) as error:
        print("amend4:", error)

    return STEP


def register():
    bpy.app.timers.register(watch, first_interval=0.1, persistent=True)


def unregister():
    if bpy.app.timers.is_registered(watch):
        bpy.app.timers.unregister(watch)
