# HeaderCrab

Edit the metadata of your JPG images and MP4 videos (Title, Subject, Rating, Tags, Comments and Authors) so Windows Explorer can sort, group and search on it, the way the old Explorer details pane let you.

On Windows, HeaderCrab writes through the Windows Property System, the same property handlers Explorer uses. What you write appears in Explorer's columns and search exactly as if Explorer had written it.

On Linux, HeaderCrab edits the files directly, writing each field in the same place inside the file that Windows does. Files tagged on Linux show their tags in Explorer, and the other way round.

> **Status:** early development. The desktop app and the command-line tool work on Windows and Linux.

## Install

Download the latest version from the [Releases](https://github.com/VB6Enjoyer/headercrab/releases) page:

| Download | What it is |
|---|---|
| `HeaderCrab-<version>-x64.msi` | Windows installer. Installs to Program Files, adds HeaderCrab to the Start menu and **Open with HeaderCrab** to Explorer's right-click menu, and puts the `headercrab` command on PATH. Uninstall from Settings → Apps. |
| `headercrab-<version>-windows-x64.zip` | Windows, nothing to install: unzip anywhere and run `headercrab-gui.exe`. To get **Open with HeaderCrab** in Explorer's right-click menu, tick it under **Settings** in the app (just for your account, no admin rights needed); untick it before deleting the folder. |
| `HeaderCrab-<version>-x86_64.AppImage` | Linux desktop app in one file: make it executable (`chmod +x`) and run it. |
| `headercrab-<version>-linux-x86_64.tar.gz` | Linux desktop app and command-line tool, plus a `.desktop` file and icon to add it to your menu. |

The Linux builds need a distribution from 2022 or later (glibc 2.35, as in Ubuntu 22.04 or Debian 12).

HeaderCrab isn't code-signed, so the first time you run the installer or `headercrab-gui.exe`, Windows may show **Windows protected your PC**. Click **More info**, then **Run anyway**. Your browser may also ask whether to keep the download.

## Build

Needs Rust (stable) and, on Windows, the Visual Studio C++ build tools. On Linux, building needs the Wayland client library headers (`libwayland-dev` on Debian and Ubuntu, `wayland-devel` on Fedora).

```powershell
cargo build --release
```

This builds two programs: the desktop app `target\release\headercrab-gui.exe` and the command-line tool `target\release\headercrab.exe`. On Linux they're `target/release/headercrab-gui` and `target/release/headercrab`.

On Linux, video previews use `ffmpegthumbnailer` or `ffmpeg` if one is installed; without them, videos show no still frame but can still be edited.

## Desktop app

Run `headercrab-gui`, then open a folder (**Open folder…**, Ctrl+O, or drag a folder or files onto the window; the window says what dropping will open). Dropping several folders, or folders and files, opens all their files together in one list, each labelled with its folder. You can also pass a folder or file when starting it: `headercrab-gui D:\Pictures\Fanart`. A single picture or video opens its folder with that file selected.

On Windows, **Open with HeaderCrab** in Explorer's right-click menu opens a folder (right-click it, or the empty space inside it) or a JPG or MP4 in its folder. On Windows 11 it's under **Show more options**. The installer adds it; with the portable zip, tick it under **Settings**.

- **File list** (left): click to select, Ctrl+click to add or remove, Shift+click for a range. Arrow keys, Page Up/Down and Home/End move through the list; Ctrl+A selects everything. Type in the filter box to search by name, tag, author, title or subject, or with the terms under [Searching](#searching). Tick **Include subfolders** to list files in subfolders too. **Sort by** above the list orders it by name, date modified, size, type, rating, title, subject, authors or number of tags, and the button beside it reverses the order; the value it sorts by shows faintly beside each name. Names sort the way Explorer sorts them, so `konata_2` comes before `konata_10`. The order updates when you choose it and when the folder finishes loading, not while you edit, so files don't jump away as you tag them. **Refresh** (F5) looks at the folder again after files were added, deleted or changed elsewhere, such as in Explorer: it keeps your unsaved edits, and for a file changed on disk keeps the fields you edited and takes the rest from the file.
- **Renaming and moving files** (**File** menu, or right-click in the list): **Rename…** (Shift+F2) renames one file, or several at once by a pattern: `#` is a number (`##` pads it to two digits, counting from **Start at**) and `*` is the file's current name, so `konata_##` gives `konata_01`, `konata_02`… in the list's order. **Move to** moves the selected files to a folder, with the last folders used one click away. Neither ever replaces an existing file, unsaved edits go with the file, and both can be undone with Ctrl+Z. **Show in Explorer** opens the file's folder with it selected.
- **Preview** (centre): fits the pane; scroll to zoom, drag to pan, double-click to switch between fit and 100%. Videos show a still frame; **Open in player** plays them in your default player.
- **Editor** (right): edit Title, Rating, Tags, Authors, Subject and Comments. Comments can hold several lines and any language, including Japanese. Type a tag or author and press Enter or a comma to add it (anything left typed in the box is added when you save or move to another file); drag tags to reorder them; click × to remove one.

With several files selected, the editor shows what they have in common. Fields that differ say *(multiple values)* and are left alone unless you change them. Tags that only some files have are drawn faded: click **+** to add one to every selected file, or **×** to remove it from all of them.

Changed files get a dot in the list. **Save** (Ctrl+S) writes them all; **Discard changes** throws away the edits for the selected files. If you close the app or open another folder with unsaved changes, it asks first. Under **Settings** you can put the preview on the other side and keep each file's "Date modified" when saving.

The version shows in the bottom-right corner; click it, or **Settings → About HeaderCrab…**, for the build date and author.

**Settings → Check for updates now** asks GitHub whether there's a newer version; tick **Check for updates at startup** to have it do that by itself, at most once a day. When there is one, **Update available** shows in the corner and opens the download page. It never downloads or installs anything itself. The check uses the `curl` program that comes with Windows 10 and 11 and most Linux systems, and GitHub sees your IP address, as when you visit its page; nothing is checked unless you ask or tick the box.

If HeaderCrab ever crashes, what went wrong is written to `crash.log` in its data folder (`%APPDATA%\HeaderCrab\data` on Windows), and the app says so, right away or the next time it starts, with buttons to open the log and to report the problem on GitHub.

### Suggestions

As you type a tag, author or subject, matching names already used in the folder (or added by you before) pop up below the box. Use ↓/↑ to pick one and Enter or Tab to add it; Enter without picking adds what you typed. If that's a name you already have spelled differently, such as "Nier Automata" for "NieR:Automata", the spelling you have is used, so the same name doesn't end up spelled two ways. Names a typo away from what you typed are offered too. With the box empty, a **Suggested** row offers the tags and authors you use most, one click each. HeaderCrab remembers the names you add between sessions, so they're offered in other folders too.

### Undo, copy and paste

Every edit can be undone with Ctrl+Z and redone with Ctrl+Y, including edits to several files at once and after saving (undoing then marks the file as changed again). The **Edit** menu, also on right-click in the file list, says what will be undone.

Ctrl+C copies every field of the file in the preview. Ctrl+V pastes them onto the selected files, replacing what they had; Ctrl+Shift+V only adds the copied tags, keeping each file's own.

### Searching

The filter box finds files with every term you type. Hover over it for a reminder.

| Term | Finds files that |
|---|---|
| `konata`, `"blue hair"` | have the word or phrase anywhere: name, title, subject, comments, tags or authors |
| `tag:smug`, `tag:"blue hair"` | have that exact tag (ignoring case) |
| `tag:blue*` | have a tag starting with "blue" |
| `author:drawing193` | have that author (`author:draw*` works too) |
| `title:text`, `subject:text`, `comment:text`, `name:text` | have the text in that field |
| `rating:4`, `rating>=4`, `rating<3` | have that rating (0 means unrated) |
| `is:untagged`, `is:unrated` | have no tags, no rating |
| `has:comment`, `no:authors` | have something in a field, or nothing (also title, subject, tags, rating) |
| `type:jpg`, `type:mp4` | are images, videos |
| `-term` | **don't** match the term: `tag:smug -tag:pov` |

### Searching every folder

**Tools → Search all folders…** (Ctrl+Shift+F) searches every folder you've opened in HeaderCrab, with the same terms, without opening each one. Plain words also match folder names. **Open N files** shows the results in the main window to view and edit them.

HeaderCrab keeps a list of the files it has read in a small database, updated whenever you open a folder or save. It lives in `%APPDATA%\HeaderCrab\data\library.sqlite` on Windows and `~/.local/share/headercrab/library.sqlite` on Linux; deleting it only empties the search until you open your folders again. Files you delete or move are dropped from it the next time you open their folder or search for them.

### Managing tags

**Tools → Manage tags…** lists every tag in the open files with how many files use it. Tick one to rename it in every file, tick several to merge them into one name, or remove them everywhere. **Possible duplicates** at the top groups names that are probably the same one spelled differently, such as "White hair", "white hair" and "white_hair", or "NieR:Automata" and "Nier Automata" (case, spaces, punctuation and accents don't count), and names a typo apart, such as "Konata Izumi" and "Konata Izmui", with a button to merge each group into the most used spelling. **Manage authors…** does the same for authors.

Changes count as normal edits: they show as unsaved until you press **Save**, and Ctrl+Z undoes the whole rename at once.

### Tag sets

Tag sets are your own lists of tags, arranged in groups, shown in a panel under the preview (**Tag sets** in the toolbar, or Ctrl+Shift+T). Make one set for each kind of picture: one for drawings with groups such as *Series*, *Characters*, *Hair* and *Clothes*, another for nature photos with *Landscape* and *Weather*. Each set is a tab.

- **Click a tag** to add it to every selected file; click it again to take it off. A filled tag is on every selected file, an outlined one only on some.
- **Build a set** with the **+** at the end of a group, by dragging tags to reorder them or into another group, and by right-clicking a group to rename, move or delete it. **Options → New set from this folder's tags** starts a set with every tag the open folder uses.
- **Other tags** shows the selected files' tags that aren't in the set. Drag one onto a group to add it to the set.
- **Colors:** right-click a group, or a tag, and pick a **Color**. A group's color goes to all its tags unless a tag has its own. Colored tags show in that color here and in the editor. **Edit as text** takes any other color as a hex code after the name, such as `White hair  #f0f0f0`.
- **Tie a set to folders** with **Options → Use for "<folder>"**: opening that folder, or one inside it, switches to that set.
- **Edit as text** (in **Options**) shows every set as plain text, to rearrange a lot at once, or to copy as a backup:

  ```text
  [Drawings]
  folder: D:\Pictures\Fanart
  == (other tags)
  == Hair
  White hair
  Blue hair
  == Accessories
  Blindfold
  == Clothes
  Black dress
  ```

**Sort tags** puts the selected files' tags in the set's order: group by group, top to bottom. Tags that aren't in the set (a character's name, say) keep their order and go where the **Other tags** row is. It starts at the top, so "Black dress; 2B; Blindfold; White hair" becomes "2B; White hair; Blindfold; Black dress". Right-click the row to move it down. Tick **Keep sorted** to sort a file's tags every time you add one. Sorting is an edit like any other: save to write it, Ctrl+Z to undo it.

### Keyboard shortcuts

| Keys | Action |
|---|---|
| Ctrl+O | Open a folder |
| Ctrl+Shift+F | Search all folders |
| Ctrl+Shift+T | Show or hide the tag sets panel |
| Ctrl+S | Save every changed file |
| Enter | In Title, Subject, or an empty tag or author box: save every changed file |
| F5 | Refresh the list: pick up files added, deleted or changed elsewhere |
| Ctrl+Z / Ctrl+Y | Undo / redo |
| Ctrl+C, Ctrl+V, Ctrl+Shift+V | Copy metadata, paste it, add the copied tags |
| ↑ ↓, Page Up/Down, Home/End | Move through the list (with Shift: extend the selection) |
| Alt+↑ / Alt+↓ | Previous / next file, also while typing (the cursor stays in the same field) |
| 0–5 | Set the rating (0 clears it); Alt+0–5 also works while typing |
| F2 | Jump to Title |
| Shift+F2 | Rename the selected files |
| Ctrl+T | Jump to the tag box |
| Esc | Leave the text box |

## Command-line usage

```powershell
# Show a file's metadata
headercrab get konata_01.jpg

# Set fields; anything you don't mention is left alone
headercrab set konata_01.jpg --title "Izumi Konata by drawing193" --subject "Lucky Star" --rating 5 --tags "Izumi Konata; Blue hair; Smug" --authors "drawing193"

# Add or remove single tags without retyping the rest
headercrab set *.jpg --add-tag POV --remove-tag Smug

# Comments can span lines with \n
headercrab set konata_01.jpg --comment 'Sign: "Closed"\nBubble: "Wait!"'

# Clear a field with an empty value; clear the rating with 0
headercrab set konata_01.jpg --title "" --rating 0

# Copy every field from one file onto others
headercrab copy konata_01.jpg konata_02.jpg konata_03.jpg

# Preview a change without writing
headercrab set konata_01.jpg --rating 3 --dry-run

# Rename a tag in every file; repeat --from to merge several into one
headercrab rename --from white_hair --from "white hair" --to "White hair" *.jpg

# Remove a tag (leave out --to); --authors works on authors instead
headercrab rename --from POV *.jpg *.mp4

# List the files that match a search (same terms as the desktop app's filter)
headercrab find "tag:smug -tag:pov rating>=4" *.jpg *.mp4
```

File names can use the wildcards `*` (any characters) and `?` (one character), also in PowerShell and cmd: `*.jpg`, `konata_??.mp4`, `D:\Pictures\*.jpg`. Wildcards only work in the file name, not in folder names, and only match JPG and MP4 files.

Tags and authors are separated with `;` and keep the order you give them. Duplicate tags are dropped, ignoring case.

### Saving safely

Every save goes to a temporary copy next to the file (`~headercrab-<name>`). HeaderCrab reads the copy back to check every field, and only then swaps it in for the original. If anything fails (the file is open in another program, a field doesn't save, the file is read-only), the original stays exactly as it was. The temporary copy is always deleted, so HeaderCrab leaves no extra files behind. On Linux the copy keeps the original's permissions.

Saving updates the file's "Date modified", like Explorer does. Pass `--keep-date` to keep it as it was, so files sorted by date don't move around.

Pass `--backup` if you also want a permanent copy of the original, saved next to it as `<name>.headercrab-bak` (made only the first time, so it's always the original).

## Field mapping

| HeaderCrab | Windows property |
|---|---|
| Title | `System.Title` |
| Subject ("Asunto" in Spanish Windows) | `System.Subject` |
| Rating | `System.Rating` (1/25/50/75/99 for 1–5 stars) |
| Tags | `System.Keywords` |
| Comments | `System.Comment` |
| Authors | `System.Author` |

All six fields work on both JPG and MP4. If a file ever rejects a field, HeaderCrab says which one and leaves the file unchanged.

On Linux, HeaderCrab writes the same data Windows writes, in the same places:

| HeaderCrab | In a JPG | In an MP4 |
|---|---|---|
| Title | XMP `dc:title`; EXIF `XPTitle` and `ImageDescription` | `©nam` |
| Subject | EXIF `XPSubject` | Microsoft `Xtra` box, `System.Subject` |
| Rating | XMP `xmp:Rating` and `MicrosoftPhoto:Rating`; EXIF `Rating` and `RatingPercent` | `Xtra` box, `WM/SharedUserRating` |
| Tags | XMP `dc:subject`; EXIF `XPKeywords` | `Xtra` box, `WM/Category` |
| Comments | EXIF `XPComment` | `©cmt` |
| Authors | XMP `dc:creator`; EXIF `XPAuthor` and `Artist` | `©ART` |

Everything else in the file (other metadata, the image and video data) is copied unchanged. Fragmented MP4s (common for streamed and some screen-recorded video) can't be edited yet; Windows can't edit them either.

## License

HeaderCrab is free and unencumbered software released into the public domain under [The Unlicense](LICENSE). Feel free to copy the code, change it, share it or sell it, for any purpose, with or without credit.
