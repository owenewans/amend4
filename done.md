<p><img src="docs/images/done.svg" alt="Everything done so far" width="100%"></p>

<p align="center">
  <a href="readme.md"><img src="docs/images/nav-back.svg" alt="Back to the readme"></a>
  <a href="done.ru.md"><img src="docs/images/nav-russian.svg" alt="На русском"></a>
</p>

What the branch `tv.gif` adds to amend4

<h3><a name="passwords"></a><img src="docs/images/done-passwords.svg" alt="Passwords without typing" width="100%"></h3>

- **Root password asked by the shell**<br>Its own polkit agent, so no other one has to run
- **Another user in one click**<br>A click on the name takes the next one who may allow it
- **Passwords from KeePassXC, Bitwarden and pass**<br>The root password is put into the field and never sent by itself. The KeePassXC database locks with the screen and opens again with a finger, your password or by itself
- **Password picker**<br>`amend4 passwords` types any entry into the window in front: the name, the password or both
- **Guard against the wrong window**<br>Nothing is typed when another window has come to the front
- **Your user in the settings**<br>Name, picture and password are changed there, and the lock screen shows the name and the picture
- **A keyring for Discord and others**<br>Programs no longer forget the login. gnome-keyring opens together with the login to the system, or KeePassXC keeps everything in a separate database that the shell makes and opens by itself
- **A finger instead of the password**<br>It opens the lock screen and, if you like, confirms instead of the root password. Fingers are added in the settings, the reader works through fprintd
- **The same screen when the computer starts**<br>It is turned on in the settings of the lock screen, and if it does not start, an ordinary text login takes its place

<h3><a name="programs"></a><img src="docs/images/done-programs.svg" alt="Programs in your colors" width="100%"></h3>

- **Dolphin in theme colors**<br>`amend4 files` opens it, and KDE settings stay as they are
- **Gwenview and Haruna in theme colors**<br>Pictures and video look the same as the files
- **Qt 6 and GTK apps in theme colors**<br>KeePassXC, Throne, LibreOffice and others, nothing has to be installed. Open Qt windows change at once
- **Theme for Prism Launcher**<br>It is in the settings of Prism under the name Amend4
- **Theme for Thunderbird**<br>Mail, letters, the calendar and its settings, new colors show after a restart of Thunderbird
- **Themes for 18 more programs**<br>Firefox, OBS, Krita, Blender, Zed, LocalSend, Steam, qBittorrent, the terminals and others. Off until you turn it on, and everything is put back when you turn it off
- **Themes of your own**<br>A folder in `~/.config/amend4/looks` with a template, and the shell fills in the colors
- **Rules for other AIs**<br>[One file](.agents/skills/amend4-theme/SKILL.md) that explains to any assistant how to make a theme for a program
- **A page for app themes**<br>All of these switches are in one place in the settings
- **Light or dark widgets**<br>Each widget on the desktop can be light or dark on its own, whatever the system is
- **Flat app icons**<br>Without gradients, like on Android
- **Sharp icons at any scale**<br>The shell turns the pictures of programs into vectors by itself and draws them on whole pixels, even from 24×24. And Discord shows messages, a call and a muted microphone with its own sign
- **Modes of the launcher by name**<br>`@shell`, `@emoji`, `@files`, `@browser` and others, and a lone `@` lists them. They work in Russian and in the wrong keyboard layout too
- **Ctrl+C in a screenshot**<br>Copies what is selected, there is no button to press
- **Material icons in programs**<br>Folders, files and buttons of Dolphin, KeePassXC, GTK and other apps in the colors of the palette. Off until you turn it on
- **One style for every window**<br>The authorization window, the password picker, the welcome and the memory report look like the panels
- **Colors for fish and Starship**<br>The shell keeps a theme for both next to the one for kitty
- **Tabs and borders of kitty**<br>They take the colors of the theme too
- **A window of its own for choosing files**<br>Telegram, OBS and other Qt 6 apps opened from the shell, and everything that asks the system. Search, typed paths, thumbnails, several files at once and new folders
- **Default apps in the settings**<br>What opens links, mail, folders, pictures, video, music, text, PDF, archives and torrents

<h3><a name="memory"></a><img src="docs/images/done-memory.svg" alt="Memory without freezes" width="100%"></h3>

- **A guard for the memory**<br>When it is full, the shell closes all programs and starts again, or as set only tells you or closes the largest one
- **A report on the memory**<br>What filled it, what grew and started before that, and the system log of that time
- **A report after a freeze**<br>If the computer froze all the same, the report shows after the next start
- **`amend4 memory`**<br>Opens the last report, and `amend4 memory text` prints it

<h3><a name="usage"></a><img src="docs/images/done-usage.svg" alt="What programs take" width="100%"></h3>

- **Time, internet and battery of every program**<br>A page in the settings like on Android, with every day and week, and a tab in the task manager. The battery on laptops
- **Today, 7 days or 30**<br>With a graph by hours or by days, sorted by a press on a card
- **Only on this computer**<br>The numbers are sent nowhere, and the settings turn the counting off or clear it

<h3><a name="updates"></a><img src="docs/images/done-updates.svg" alt="Updates that come ready" width="100%"></h3>

- **Updates from any branch**<br>The branch is chosen in the settings, or `amend4 update` does it right away
- **Updates by themselves**<br>Right after the start and every half an hour: nothing, a notification or the update, as you like
- **Builds uploaded to GitHub**<br>Every release is built there, and an ordinary push starts nothing
- **Releases in base64**<br>Version 0.2.0 is called `djAuMi4w`, and `tools/release.sh 0.2.0` publishes it
- **What's new in the settings**<br>A button next to the version lists the last five releases
- **Download instead of building**<br>The shell takes the ready program and builds only when there is none
- **Tests before every release**<br>A build that fails them is not uploaded
- **A welcome**<br>After the first start and after every new release, with a button for what is new
- **A count of installations**<br>The welcome asks once, and only who agrees downloads one tiny file from GitHub, whose downloads are the count. Every branch has its own
- **The version before is kept**<br>It lies in `~/.local/state/amend4/previous`
- **Branch and commit in the version**<br>`amend4 --version` says what it was built from

<h3><a name="readme"></a><img src="docs/images/done-readme.svg" alt="A readme in two languages" width="100%"></h3>

- **To do and done**<br>A picture at the top of the readme
- **The readme in Russian**<br>The text, the headings, the buttons and the keys
- **Language buttons**<br>One press from English to Russian and back
- **This list**<br>A press on the picture in the readme opens it
