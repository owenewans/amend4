# amane

[Amane](https://github.com/MystiaFin/amane) by MystiaFin, version 0.1.2 at `0f4092a`, under the [MIT license](LICENSE). Only the library is here, without the command, the examples and the docs

What amend4 changed

- keys repeat while they are held
- text inputs know a selection, the clipboard, Delete, whole words and a click between two letters, long text goes along with the cursor, and an empty input leaves the arrows and Backspace to its window
- the scale of the whole shell can be set while it runs, with `set_scale_factor`
- a monitor tells its exact size at every scale, not a rounded one
- `on_held` tells a layer window which of Shift, Ctrl, Alt and Super are down and whether Caps Lock is on, and `Key::BackTab` is Tab with Shift
- `on_shortcut` tells a layer window which letter was pressed with Ctrl, on every keyboard layout
- `on_release` tells when a drag is over
- a rectangle can have a name, so that the pointer stays with it when the list around it moves
- `is_open` tells whether a window is there
- a small image can be drawn at exactly the pixels it takes on the screen, with `sharp`, and `after` another one, which stays until it is ready
- an image can be drawn mirrored, with `flipped`
- a small image starts on a whole pixel, as text does, so icons are not blurred
- all windows share one painter, with its shaders, letters and pictures, and a frame that looks like the last one is not drawn at all
- a shader can take away what is under it in the same rectangle instead of drawing over it, with `shader_erases`
- the lock screen can stay for a moment after the right password to show how it opens, with `linger` and `leave`, and tells since when it is there
- something else than a password can end the lock it was asked about, with `accept`
- the windows of the lock are made as soon as it is asked for, so niri does not wait a second for them
- vello only works out the part of a window that its shapes cover, and the result is kept for as long as the shapes stay the same
- pictures are read on a few threads, go to the graphics card from there, and are not kept in memory twice
- a picture that is shown small is made small while it is read, so a photo of a hundred megapixels does not fill the memory
- a picture is never larger than a graphics card takes, however long it is, and one that is refused is left out instead of taking its window with it
- a window that is out of sight for a while gives its memory back
- a service says with `follows` and `next` what it waits for, and a thread can wait for services with a `Watch`, instead of looking again and again
- large fonts of the system stay on disk, and only what is drawn of them is read
- a program tells the id of its file and the app id of its windows, `Apps::find` also finds one that is in no menu, and `Apps::find_icon` any icon by its name
- icons are also found in themes without an index.theme, like the ones in `~/.local/share/icons`
- an icon theme can name in `Before=` the one it stands for, and icons of programs are looked for in that one
- a word that is wider than its text is parted instead of running over the edge
- a program that was just installed is there at once, and it tells the words it can be found by, also the Russian ones
