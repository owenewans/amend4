---
name: amend4-theme
description: Make, change, check or fix a theme that paints a program in the colors of the amend4 shell. Use it whenever somebody asks for an amend4 theme, wants a program to match their wallpaper or their shell, finds a themed program unreadable, or wants a theme switched off without traces.
---

# Themes for programs in the colors of amend4

amend4 is a Wayland shell. It makes one palette out of the wallpaper or a ready scheme and writes it into the programs of the user, again and again, each time the colors change. A theme is therefore never a list of fixed colors. It is a template with the names of roles, and amend4 fills them in.

Your result is a folder with a `look.json` and its templates:

```
~/.config/amend4/looks/<id>/look.json      a theme of the user, no build needed
~/.config/amend4/looks/<id>/<template>
assets/looks/<id>/                         a theme that comes with amend4, in this repository
```

A theme of the user with the same `<id>` replaces the one that comes with amend4. Work in the folder of the user unless you were asked to change amend4 itself.

## The way to work

1. Find out what the program is and where it keeps its settings. Look at the real files on the computer and at the documentation of the installed version. Do not guess names of keys from memory: programs drop unknown keys silently, and the theme then looks finished and does nothing.
2. Look whether a ready look does the same job. The table below says which method fits which kind of program.
3. Choose the least invasive method (see "How a look changes files").
4. Write the template with roles, never with hex values.
5. Check it with a copy of the settings, in dark and in light, with at least two schemes.
6. Look at the program with your own eyes, or ask the user for a screenshot. A file that was written is no proof.
7. Switch the look off and compare the files with the copy. Nothing may be left.

## Rules that are never broken

- Do not overwrite a settings file of the user. Add a file of your own and one line that includes it, or change single keys.
- Never print, copy or send what else is in a settings file. Tokens, histories and addresses live there.
- Do not write into a file while its program is running and saves the file on exit. Name the program in `busy`, and amend4 waits until it is closed.
- Do not patch, inject into or repack a program. If it only takes colors through a modified client, say that it cannot be themed. Discord, for example, forbids modified clients. Steam does too, and the look that comes with amend4 is the only exception, made in `src/services/steam.rs` at the wish of the project: it is off, and warns. Do not take it as an example.
- Do not switch off a check of a program, like signatures of extensions, for the sake of colors.
- Do not download themes or scripts from somewhere to put them into a look.
- `after` only tells a program to read its settings again. No installs, no root, no network.
- Colors never carry meaning alone. An error stays an error for somebody who cannot tell red from green, so leave icons and words where they are.
- Say honestly what you did not see working.

## The palette

Write a role between two `@`. These are all of them:

| Role | Use it for |
| --- | --- |
| `surface` | the background of the window and of the text area |
| `surface_dim`, `surface_bright` | the darkest and the lightest background, rarely needed |
| `surface_container_lowest` | a field that lies deeper than the window |
| `surface_container_low` | sidebars and panels |
| `surface_container` | cards, bars, tabs |
| `surface_container_high` | menus, popups, buttons at rest |
| `surface_container_highest` | what the pointer is over, tracks of sliders and scrollbars |
| `on_surface` | text and icons |
| `on_surface_variant` | quiet text, placeholders, icons at rest |
| `outline` | borders that must be seen, like the one of a field |
| `outline_variant` | lines between parts |
| `primary`, `on_primary` | the main button, a switch that is on, the cursor, and the text on them |
| `primary_container`, `on_primary_container` | a large area with the accent |
| `secondary`, `on_secondary` | an accent that is less loud |
| `secondary_container`, `on_secondary_container` | what is selected: rows, text, the current tab |
| `tertiary`, `on_tertiary`, `tertiary_container`, `on_tertiary_container` | a third accent, for charts and marks |
| `error`, `on_error`, `error_container`, `on_error_container` | errors and what cannot be undone |

The sixteen colors of a terminal are `@term0@` to `@term15@`, in the usual order: black, red, green, yellow, blue, magenta, cyan, white, then the bright ones. Take `@term2@` for success and `@term3@` for warnings, and the terminal colors for the syntax of code.

### Contrast

- Text on `X` is `on_X`. Never put `on_surface` on `primary`, and never `primary` on `primary_container`.
- On every `surface…` use `on_surface` or `on_surface_variant`.
- Selections use `secondary_container` with `on_secondary_container`. In a scheme without much color `primary_container` can be light in the dark mode, and light text on it disappears.
- `primary` may be text on `surface` and `surface_container…`, for links and headings.
- Text needs a contrast of 4.5 to 1, icons and borders 3 to 1. Calculate it for mixed colors.
- Steps between backgrounds are small on purpose. Do not add borders everywhere to make them louder.
- Disabled things are a mix with the background: `@on_surface+surface*60@`.
- Remember the states: hover, pressed, focused, selected, selected without focus, disabled. A theme without them has holes of a foreign color.

### Forms of a color

| Word | Result |
| --- | --- |
| `@primary@` | `#a1c9ff` |
| `@primary:bare@` | `a1c9ff` |
| `@primary:rgb@` | `161, 201, 255`, for `rgba(@primary:rgb@, 0.3)` |
| `@primary:short@` | `#acf`, for programs that know three digits only |
| `@surface+primary*12@` | `surface` with 12 percent of `primary` in it, also with a form: `@surface+primary*12:bare@` |
| `@on_surface\|on_primary@` | the first one in the dark mode, the second one in the light mode |
| `@mode@` | `dark` or `light` |
| `@is_dark@` | `true` or `false` |
| `@home@` | the folder of `homes` the file is written to |
| `@state@` | the folder of amend4 with the exported palette |

An unknown word stays in the text as it is. Look for a leftover `@` in the written file, it is the sign of a typing error. In JSON put colors into strings.

If the program knows light and dark themes, say which one this is with `@mode@` or `@is_dark@`. Otherwise it draws its own icons black on black.

## look.json

```json
{
  "name": "Example",
  "icon": "org.example.App",
  "about": { "en": "Seen after a restart", "ru": "Видно после перезапуска" },
  "programs": ["example", "org.example.App"],
  "homes": ["$CONFIG/example"],
  "files": { "themes/amend4.css": "example.css" },
  "lines": [{ "file": "style.css", "line": "@import \"themes/amend4.css\";", "first": true }],
  "values": [{ "file": "example.ini", "section": "General", "key": "theme", "value": "amend4" }],
  "busy": ["example"],
  "after": "pkill -USR1 -x example"
}
```

| Field | Meaning |
| --- | --- |
| `name` | what the settings show, the id if it is missing |
| `icon` | the name of an icon, usually the id of the desktop file |
| `about` | one short sentence in `en` and `ru`, only if the user has to know or do something |
| `hidden` | `true` for a look that is not reliable: only the search of the settings finds it, and it warns twice |
| `warns` | `title`, `text` and `change`, each in `en` and `ru`: the look stays off until the user has read them in two windows |
| `programs` | commands, paths or Flatpak ids. The look is offered if one of them is there. An empty list means always |
| `homes` | folders the paths of the look start from. `$CONFIG`, `$DATA`, `$DOCUMENTS`, `$THEME` (the exported palette of amend4) or `~`, and `*` for each folder there, like the profiles of a browser |
| `has` | a home only counts if this file is in it |
| `files` | a file that belongs to amend4 alone: where it goes, and the template it is made from |
| `packs` | a zip file that belongs to amend4 alone: where it goes, and for each file in it the template, or for a `.png` the one color it is filled with, like `{ "amend4.tdesktop-theme": { "colors.tdesktop-theme": "x", "tiled.png": "@surface@" } }` |
| `new` | the same as `files`, but only if there is no such file yet |
| `lines` | one line that is added to a file, at its start with `first` |
| `blocks` | a template between two marks inside a file of the user. `sign` is how a comment begins there, `from` the template |
| `values` | a key in an ini file. Without `section` it is one before the first section |
| `json` | a key in a JSON file, also one with comments. `value` can be an object with roles in it |
| `busy` | names of processes that have to be closed before `values` and `json` are written |
| `after` | a command that runs when something has really changed |

- `file` can name two places, `.nanorc|.config/nano/nanorc`: the one that exists is taken, or else the first.
- Templates are text in UTF-8 and lie next to `look.json`.
- An unknown field in `lines`, `blocks`, `values` or `json` breaks the look, and the settings say so.
- What was in `values` and `json` before is remembered and comes back when the look is switched off. Files, lines and blocks are taken out.

### How a look changes files

Take the first that works:

1. `files` alone: the program reads every theme in a folder, or finds it by its name.
2. `files` and one of `lines`: the settings can include another file.
3. `files` and one of `values` or `json`: the theme is chosen by a key.
4. `blocks`: the format has no include.
5. `new`: the program needs a file that most people do not have.

## What fits which kind of program

| Kind | Method | Ready example |
| --- | --- | --- |
| GTK 3 and 4 | `amend4.css` with `@define-color`, imported from `gtk.css` | `gtk` |
| Qt with its own style sheet | a `.qss`, given by a key or by `-stylesheet` | `qt`, `qbittorrent` |
| Qt without one | nothing to do, the switch for Qt 6 apps brings the colors, at most a key that chooses the plain style | `keepassxc` |
| KDE | a color scheme `.colors`, chosen in the settings of the program | `krita` |
| Firefox and its relatives | `userChrome.css`, `userContent.css` and a line in `user.js` | `firefox` |
| Flutter | a key that chooses the system color, which it takes from GTK as `theme_selected_bg_color` | `localsend` |
| Electron and Tauri | only if it has themes of its own: a key in its JSON | `donut`, `zed` |
| Terminals | sixteen colors, an include or a color scheme by name | `foot`, `wezterm` |
| Programs in a terminal | names of the sixteen colors first, their own theme only if that is not enough | `btop`, `vim`, `nano` |
| Launchers with CSS | a transparent window and rounded corners on the box inside | `wofi` |
| Programs with Python or Lua | a small script that sets colors when it starts and does not save the settings | `blender`, `wezterm` |
| Chats | a theme file the user applies once by hand | `telegram` |

Already painted in another way, do not add a look for them: Dolphin, Gwenview, Haruna, Prism Launcher, Thunderbird, kitty, fish and Starship. Programs like `htop` take the colors of the terminal.

If a program is no part of this table, search its documentation for: theme, color scheme, palette, custom CSS, style sheet, `include`, and for a folder `themes` next to its settings.

### Traps that were found the hard way

- GTK names: LibreOffice and older programs read `theme_bg_color`, `theme_fg_color`, `theme_selected_bg_color` and the `_unfocused_` ones, newer ones `window_bg_color`, `accent_bg_color` and so on. Define both.
- `userChrome.css` is only read with `toolkit.legacyUserProfileCustomizations.stylesheets`, and only after a restart. Pages of Firefox itself need `userContent.css` with `@-moz-document`.
- Qt reads the colors of KDE only as `r,g,b`, `#rrggbb` and a fourth number are skipped without a word. See `src/services/qt.rs`.
- Icons of buttons, folders and files are one theme for all programs, drawn from `assets/icons.txt` by `src/services/iconset.rs`. A line there is a Material symbol and the freedesktop names it stands for, so a missing icon is a word more and not a theme of its own.
- A `.qss` that sets a background for `QWidget` also paints icons, previews and videos. Name the widgets.
- KeePassXC and Throne ignore `-stylesheet`.
- OBS wants an `id` in the theme, and `user.ini` holds the id and not the name of the file.
- In Blender not every group of colors has every field. Ask with `hasattr` before you set one.
- `foot` has renamed its sections of colors. Look at the manual of the installed version.
- A window with rounded corners needs a transparent background, or black corners stay behind it.
- A program inside Flatpak has its settings in `~/.var/app/<id>/config`, and cannot read files outside of it. Write the theme into its own folder.

## Trying it without risk

Never try on the real settings first. Make a home of its own:

```sh
home=$(mktemp -d)
mkdir -p "$home/.config/amend4/looks"
cp -r ~/.config/amend4/looks/<id> "$home/.config/amend4/looks/"
```

Copy only the settings the look touches, start the program with `HOME="$home" XDG_CONFIG_HOME="$home/.config" XDG_DATA_HOME="$home/.local/share"`, and fill the template by hand for the first look: the colors that are in use now are in `~/.local/state/amend4/theme/colors.json`.

Then on the real computer, with the consent of the user:

1. Keep a copy of every file the look will touch.
2. Settings, App themes, "Color other programs too". It is off until the user turns it on, and each program has its own switch below it. If the look is missing there, its `programs` were not found. If it is marked as broken, the reason stands next to it.
3. A new look is found, and everything is written again, when the wallpaper or a scheme in Colors changes, or after `amend4 restart`.
4. Check `dark` and `light`, a colorful scheme and one that is almost grey.
5. Look at: text on every background, a selection, a menu, a tooltip, a disabled button, a field with the cursor in it, links, scrollbars, an error.
6. Turn the switch off, and compare with the copies.

In this repository also run `cargo test looks`. It reads every ready look, fills its templates and looks for words that were left over. A new ready look needs its folder in `assets/looks` and one line with its id and its templates in the list `READY` in `src/services/looks.rs`.

## What to tell the user at the end

- which files were added and which keys were changed
- whether the program has to be started again, or something pressed in it once
- what you have seen working, and what you have not
- what stays in the colors of the program, and why
- how to switch it off
