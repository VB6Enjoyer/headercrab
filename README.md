# HeaderCrab

Edit the metadata of your JPG images and MP4 videos (Title, Subject, Rating, Tags, Comments and Authors) so Windows Explorer can sort, group and search on it, the way the old Explorer details pane let you.

On Windows, HeaderCrab writes through the Windows Property System, the same property handlers Explorer uses. What you write appears in Explorer's columns and search exactly as if Explorer had written it.

> **Status:** early development. The desktop app and the command-line tool work on Windows; Linux support is planned.

## Build

Needs Rust (stable) and, on Windows, the Visual Studio C++ build tools.

```powershell
cargo build --release
```

This builds two programs: the desktop app `target\release\headercrab-gui.exe` and the command-line tool `target\release\headercrab.exe`.

## Desktop app

Run `headercrab-gui`, then open a folder (**Open folder…**, Ctrl+O, or drag a folder or files onto the window). You can also pass a folder or file when starting it: `headercrab-gui D:\Pictures\Fanart`.

- **File list** (left): click to select, Ctrl+click to add or remove, Shift+click for a range. Arrow keys, Page Up/Down and Home/End move through the list; Ctrl+A selects everything. Type in the filter box to search by name, tag, author, title or subject. Tick **Include subfolders** to list files in subfolders too.
- **Preview** (centre): fits the pane; scroll to zoom, drag to pan, double-click to switch between fit and 100%. Videos show a still frame; **Open in player** plays them in your default player.
- **Editor** (right): edit Title, Rating, Tags, Authors, Subject and Comments. Comments can hold several lines and any language, including Japanese. Type a tag or author and press Enter or a comma to add it; drag tags to reorder them; click × to remove one.

With several files selected, the editor shows what they have in common. Fields that differ say *(multiple values)* and are left alone unless you change them. Tags that only some files have are drawn faded: click **+** to add one to every selected file, or **×** to remove it from all of them.

Changed files get a dot in the list. **Save** (Ctrl+S) writes them all; **Discard changes** throws away the edits for the selected files. If you close the app or open another folder with unsaved changes, it asks first. Under **Settings** you can put the preview on the other side and keep each file's "Date modified" when saving.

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
```

Tags and authors are separated with `;` and keep the order you give them. Duplicate tags are dropped, ignoring case.

### Saving safely

Every save goes to a temporary copy next to the file (`~headercrab-<name>`). HeaderCrab reads the copy back to check every field, and only then swaps it in for the original. If anything fails (the file is open in another program, a field doesn't save, the file is read-only), the original stays exactly as it was. The temporary copy is always deleted, so HeaderCrab leaves no extra files behind.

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
