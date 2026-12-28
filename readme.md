<p align="center">
  <img src="docs/images/banner.svg" alt="amend4" width="100%">
</p>

<p align="center">
  A Material 3 Expressive desktop shell for Wayland, drawn on the GPU from one Rust binary.<br>
  Bar, launcher, widgets, notifications, wallpapers, screenshots, lock screen and the settings for all of it.
</p>

<p align="center">
  <img src="https://ziadoua.github.io/m3-Markdown-Badges/badges/Rust/rust2.svg" alt="Rust">
  <a href="docs/amend4-plugins.5"><img src="https://ziadoua.github.io/m3-Markdown-Badges/badges/Lua/lua2.svg" alt="Lua plugins"></a>
  <img src="https://ziadoua.github.io/m3-Markdown-Badges/badges/Linux/linux2.svg" alt="Linux">
  <a href="LICENSE"><img src="https://ziadoua.github.io/m3-Markdown-Badges/badges/LicenceGPLv3/licencegplv32.svg" alt="GPL-3.0-or-later"></a>
</p>

<p align="center">
  <a href="https://github.com/niri-wm/niri"><img src="docs/images/niri.svg" alt="niri"></a>
  <a href="https://github.com/hyprwm/Hyprland"><img src="docs/images/hyprland.svg" alt="Hyprland"></a>
  <a href="https://swaywm.org"><img src="docs/images/sway.svg" alt="Sway"></a>
  <a href="https://github.com/mangowm/mango"><img src="docs/images/mango.svg" alt="Mango"></a>
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#keys">Keys</a> ·
  <a href="docs/amend4.1">Manual</a> ·
  <a href="docs/amend4-plugins.5">Plugins</a>
</p>

<br>

<p align="center"><img src="docs/images/head-colors.svg" alt="Colors"></p>

<p align="center">
  The palette comes from the wallpaper, dark or light. There are nine ways to mix it, eight ready-made schemes,<br>
  and app icons can be tinted to match. kitty, foot and GTK get the same colors.
</p>

<p align="center">
  <img src="docs/images/hero.webp" alt="One desktop with three wallpapers and the three palettes made from them" width="100%">
</p>

<br>

<p align="center"><img src="docs/images/head-bar.svg" alt="Bar"></p>

<p align="center">
  Six shapes, at the top or at the bottom. Drag the buttons where you want them, set every margin to the pixel,<br>
  and fold the tray into one button.
</p>

<p align="center">
  <img src="docs/images/bars.webp" alt="The six shapes of the bar: hug, panel, float, islands, notch and corners" width="100%">
</p>

<br>

<p align="center"><img src="docs/images/head-launcher.svg" alt="Launcher"></p>

<p align="center">
  Programs, sums, units, files, emoji, commands and the web in one field. It comes as a card, a line, a sheet or a drawer.
</p>

<p align="center">
  <img src="docs/images/launcher.webp" alt="The four looks of the launcher" width="100%">
</p>

<br>

<p align="center"><img src="docs/images/head-player.svg" alt="Player"></p>

<p align="center">
  Synced lyrics fill as they are sung, and the card takes its colors from the cover.<br>
  It is on the bar, in a panel and on the desktop.
</p>

<p align="center">
  <img src="docs/images/player.webp" alt="The player with three covers" width="100%">
</p>

<br>

<p align="center"><img src="docs/images/head-clock.svg" alt="Clock"></p>

<p align="center">
  Four faces. Pull a corner to stretch the drawn digits, they keep their thickness.<br>
  Weather, load, calendar, to-do and the player are widgets too.
</p>

<p align="center">
  <img src="docs/images/clock.webp" alt="The four faces of the clock" width="100%">
</p>

<br>

<p align="center"><img src="docs/images/head-wallpapers.svg" alt="Wallpapers"></p>

<p align="center">
  A picture can go along with the workspaces and never end.
</p>

<p align="center">
  <img src="docs/images/endless.webp" alt="The wallpaper scrolling while the workspace changes" width="100%">
</p>

<p align="center">
  Videos and GIFs play, and three scenes are drawn in the colors of the theme. They stop while windows cover them.
</p>

<p align="center">
  <img src="docs/images/scenes.webp" alt="The scenes: waves, contours and shapes" width="100%">
</p>

<p align="center">
  On niri a blurred copy lies behind the workspaces of the overview.<br>
  The settings copy the lines that niri needs for it.
</p>

<p align="center">
  <img src="docs/images/overview.webp" alt="The overview of niri with the blurred wallpaper" width="100%">
</p>

<br>

<p align="center"><img src="docs/images/head-panels.svg" alt="Panels"></p>

<p align="center">
  Calendar with timers, a to-do list that understands "tomorrow 9:30", clipboard history that survives a restart,<br>
  Wi-Fi, Bluetooth and the volume of every program.
</p>

<p align="center">
  <img src="docs/images/panels.webp" alt="The calendar, the to-do list, the clipboard and the control center" width="100%">
</p>

<br>

<p align="center"><img src="docs/images/head-screenshots.svg" alt="Screenshots"></p>

<p align="center">
  Pull an area or click a window. Draw on it, hide a part, read its text or a QR code, or record it.
</p>

<p align="center">
  <img src="docs/images/capture.webp" alt="Choosing a part of the screen" width="100%">
</p>

<br>

<p align="center"><img src="docs/images/head-settings.svg" alt="Settings"></p>

<p align="center">
  Every change shows at once and is kept in one JSON file.
</p>

<p align="center">
  <img src="docs/images/settings.webp" alt="The settings window" width="82%">
</p>

<br>

<p align="center"><img src="docs/images/head-plugins.svg" alt="Plugins"></p>

<p align="center">
  A Lua file in <code>~/.config/amend4/plugins</code> adds bar items, panels, launcher results and commands.<br>
  <a href="plugins/pomodoro.lua">Pomodoro</a>, <a href="plugins/ssh.lua">SSH</a> and <a href="plugins/updates.lua">Updates</a> come along, <a href="docs/amend4-plugins.5">amend4-plugins(5)</a> has the rest.
</p>

<br>

<a name="install"></a>
<p align="center"><img src="docs/images/head-install.svg" alt="Install"></p>

It needs a GPU driver with Vulkan, OpenGL 4.3 or OpenGL ES 3.1, and Rust 1.97 or newer to build.

On Arch:

```sh
sudo pacman -S --needed rust pkgconf wayland libxkbcommon fontconfig libpulse pam vulkan-icd-loader
```

On Void:

```sh
sudo xbps-install -S rust cargo pkg-config wayland-devel libxkbcommon-devel fontconfig-devel pulseaudio-devel pam-devel vulkan-loader
```

Then:

```sh
git clone https://github.com/owenewans/amend4
cargo install --locked --path amend4
sudo install -Dm755 ~/.cargo/bin/amend4 /usr/local/bin/amend4
```

Run the last two lines again after every `git pull`.

<details>
<summary>Optional programs</summary>
<br>

| package | for |
|---|---|
| `grim` `wl-clipboard` | screenshots, window previews, the color picker, the clipboard |
| `ffmpeg` | video wallpapers |
| `tesseract` `zbar` `wf-recorder` | text from the screen, QR codes, recording |
| `pactl` `parec` | choosing the sound device, visualizer |
| `fd` | file search |
| `nvidia-smi` | load of an NVIDIA card in the task manager |
| `noto-fonts-cjk` `noto-fonts-emoji` | kanji workspace numbers, emoji pictures |

</details>

<br>

<a name="keys"></a>
<p align="center"><img src="docs/images/head-keys.svg" alt="Keys"></p>

The shell supports niri, Hyprland, Sway and Mango. It binds no keys of its own: let the compositor start `amend4` and put its commands on the keys you like, for example these.

| key | command |
|---|---|
| <kbd>Win</kbd> <kbd>Space</kbd> | `amend4 toggle launcher` |
| <kbd>Win</kbd> <kbd>V</kbd> | `amend4 toggle clipboard` |
| <kbd>PrtScr</kbd> or <kbd>Win</kbd> <kbd>S</kbd> | `amend4 screenshot` |
| <kbd>Win</kbd> <kbd>A</kbd> | `amend4 toggle control` |
| <kbd>Win</kbd> <kbd>Tab</kbd> | `amend4 windows next` |
| <kbd>Win</kbd> <kbd>I</kbd> | `amend4 settings` |
| <kbd>Win</kbd> <kbd>L</kbd> | `amend4 lock` |
| volume keys | `amend4 volume +5`, `-5`, `mute` |

Turn off other bars, notification daemons and wallpaper programs first. `amend4 help` lists every command, [amend4(1)](docs/amend4.1) explains them.

<br>

<p align="center">
  <a href="LICENSE">GPL-3.0-or-later</a> ·
  <a href="THIRD_PARTY.md">third-party material</a> ·
  badges in the style of <a href="https://github.com/ziadOUA/m3-Markdown-Badges">m3-Markdown-Badges</a>
</p>

<p align="center">
  <a href="https://count.owenewans.org/owenewans/amend4?theme=moebooru-h&notitle"><img src="https://count.owenewans.org/owenewans/amend4?theme=moebooru-h&notitle" alt="repository views"></a>
</p>
