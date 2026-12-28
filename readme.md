<div align="center">

# AMEND4

material desktop shell for wayland, a rewrite of end4pC without Quickshell.

<a href="https://count.owenewans.org/owenewans/amend4?theme=moebooru-h&notitle"><img src="https://count.owenewans.org/owenewans/amend4?theme=moebooru-h&notitle" alt="repository views"></a>

`rust` `amane` `niri` `hyprland` `sway` `mango`

<img src="docs/desktop.jpg" alt="The desktop with the bar, clock, player, weather and system widgets">

</div>

## features

- a bar in six shapes with workspaces, tray, player, load, capture tools and status; drag its buttons where you want them
- a border around the screen that grows out of the bar
- plugins in Lua: bar items, panels, launcher results, settings and commands
- screenshots with a window picker, drawing, text and QR code reading, and a colour picker with a loupe
- desktop widgets for the clock, player with lyrics, weather, calendar, load and to-do: right-click the desktop and choose Widgets to drag, resize or hide them
- load as wavy rings or as cards that fill with liquid
- Material 3 Expressive throughout: wavy progress, shapes that change when pressed or chosen, connected button groups
- optional gradients, transparency, blur and shadows; the blur is drawn by the shell and needs nothing from the compositor
- a launcher for programs, sums, units, clipboard history, emoji, files, commands and the web
- a control center with Wi-Fi, Bluetooth and per-program volume
- notifications that swipe away, volume and brightness popups, a window switcher with previews, power menu, dock and lock screen
- wallpapers from a folder or Wallhaven, with the palette taken from the picture or one of eight schemes
- a task manager that groups processes by program, timers, unit converter and QR codes
- light and dark, app icons tinted to the palette, English and Russian

## install

Rust 1.97 or newer and the headers of `libxkbcommon`, `fontconfig`, `libpulse` and `pam` are needed to build. The GPU driver needs Vulkan, or OpenGL 4.3 or OpenGL ES 3.1: the renderer uses compute shaders.

```sh
# Arch
sudo pacman -S --needed rust pkgconf wayland libxkbcommon fontconfig libpulse pam vulkan-icd-loader
# Void
sudo xbps-install -S rust cargo pkg-config wayland-devel libxkbcommon-devel fontconfig-devel pulseaudio-devel pam-devel vulkan-loader

git clone https://github.com/owenewans/amend4
cargo install --locked --path amend4
```

These are optional, and each one switches on what is next to it:

| package | for |
|---|---|
| `grim` `wl-clipboard` | screenshots, window previews, the colour picker, copying from the launcher |
| `tesseract` `zbar` `wf-recorder` | text from the screen, QR codes, recording |
| `nvidia-smi` | load of an NVIDIA card in the task manager |
| `libpulse` tools (`pactl`, `parec`) | choosing the sound device, visualizer |
| `fd` | file search |
| `noto-fonts-cjk` `noto-fonts-emoji` | kanji workspace numbers, emoji pictures |

## usage

```sh
amend4                    # start the shell
amend4 toggle launcher    # talk to the running one
amend4 help
```

Start it from the compositor and bind keys to its commands. Ready files are in [contrib](contrib): [niri](contrib/niri.kdl), [Hyprland](contrib/hyprland.lua) ([before 0.56](contrib/hyprland.conf)), [Sway](contrib/sway.conf), [Mango](contrib/mango.conf). Turn off other bars, notification daemons and wallpaper programs first.

Settings are in the window behind `amend4 settings`. Commands, the config file and the palette files are described in [amend4(1)](docs/amend4.1), plugins in [amend4-plugins(5)](docs/amend4-plugins.5) with three [examples](plugins).

## license

[GPL-3.0-or-later](LICENSE), [third-party material](THIRD_PARTY.md)
