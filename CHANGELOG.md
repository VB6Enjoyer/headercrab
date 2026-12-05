# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- Dropping in the desktop app: while files or folders are dragged over the window it says what dropping them will open, and several folders (or folders and files) dropped at once open together in one list, each file labelled with its folder (`crates/app/src/scan.rs`).
- Better duplicate finding in the desktop app (`crates/app/src/names.rs`): the tag manager's **Possible duplicates** now ignores all punctuation, spaces and accents ("NieR:Automata" and "Nier Automata", "Kyōko" and "Kyoko") and also catches names a typo apart ("Konata Izumi" and "Konata Izmui"). Typing a tag or author you already have spelled differently adds the spelling you have, and suggestions include names a typo away.
- Renaming and moving files in the desktop app (new **File** menu and the file list's right-click menu, `crates/app/src/file_ops.rs`): rename one file or many by a pattern such as `konata_##` (Shift+F2), move files to a folder with recent folders one click away, and show a file in Explorer. Existing files are never replaced, unsaved edits follow the file, and renames and moves can be undone and redone like edits.
- Refresh in the desktop app (**Refresh** in the toolbar, F5): picks up files added, deleted or changed in the folder since it was opened, without losing unsaved edits. For a file changed on disk, the fields edited in HeaderCrab are kept and the rest are read from the file (`Metadata::copy_field` in `crates/core`).
- Sorting the desktop app's file list (**Sort by** above the list, `crates/app/src/sorting.rs`): by name, date modified, size, type, rating, title, subject, authors or number of tags, either way round, remembered between sessions. The value it sorts by shows beside each name, and numbers in names sort by value, so `konata_2` comes before `konata_10`.
- Tag sets in the desktop app (`crates/app/src/tag_sets.rs`, **Tag sets** in the toolbar or Ctrl+Shift+T): your own lists of tags in groups, one tab per set, shown under the preview. Click a tag to add it to the selected files or take it off. Sets can be tied to folders so the right one shows when a folder opens, built from a folder's tags, rearranged by dragging, and edited or backed up as plain text.
- Sort tags in the desktop app: puts the selected files' tags in the tag set's order, group by group, with tags not in the set where the set's **Other tags** row says (first, unless moved). **Keep sorted** does it every time tags are added. The ordering itself is `Metadata::sort_items` in `crates/core`.
- Colors for tags in the desktop app's tag sets (`crates/app/src/tag_sets.rs`): right-click a group or a tag to pick one of twelve colors, or write any color as a hex code in **Edit as text**. A group's color goes to all its tags unless a tag has its own, and colored tags show in their color in the tag sets panel and the editor.
- Downloads for every release (`.github/workflows/release.yml`, `packaging/`): a Windows installer (`.msi`, adds a Start menu shortcut and the `headercrab` command to PATH), a portable Windows `.zip`, a Linux AppImage and a Linux `.tar.gz` with a `.desktop` file and icon. Pushing a `v*` tag builds them and publishes the release, with notes from this changelog.
- Search all folders in the desktop app (**Tools → Search all folders…**, Ctrl+Shift+F): finds files in every folder opened before, using a small index (`crates/index`) kept in `library.sqlite` in the app's data folder and updated as folders are opened and files saved.
- Tag manager in the desktop app (**Tools → Manage tags…** / **Manage authors…**, `crates/app/src/tags.rs`): lists every tag or author in the open files with how many use it, to rename, merge or remove them in every file at once, as one undoable edit. It also groups likely duplicates (such as "White hair", "white hair" and "white_hair") with a one-click merge.
- Search terms in the desktop app's filter box (`crates/core/src/query.rs`): `tag:smug`, `tag:blue*`, `author:`, `title:`, `rating>=4`, `is:untagged`, `is:unrated`, `has:`/`no:` a field, `type:mp4`, quoted phrases, and `-` to leave matches out, such as `tag:smug -tag:pov rating>=4`.
- `headercrab rename` renames a tag in many files, merges several tags into one (repeat `--from`) or removes it (no `--to`); `--authors` does the same for authors. `headercrab find "<search>" <files>` lists the files that match, with the same terms as the filter box.
- Wildcards in file names given to `headercrab` (`crates/cli/src/wildcards.rs`), such as `*.jpg` or `konata_??.mp4`, now also work in PowerShell and cmd, which pass them on unexpanded. A wildcard that matches no JPG or MP4 file is reported as an error.
- Linux support for the desktop app and the `headercrab` CLI, through a new backend (`crates/backend-portable`) that edits JPG and MP4 files directly. It writes every field in the same place inside the file that Windows does (EXIF and XMP in JPGs; `moov/udta` in MP4s), so tags added on Linux show in Windows Explorer and the other way round. It saves the same safe way as on Windows: a temporary copy, checked, then swapped in. Fragmented MP4s are refused with a clear message.
- Video previews on Linux in the desktop app, using `ffmpegthumbnailer` or `ffmpeg` if installed.
- Linux build, lint and test job in CI (`.github/workflows/linux.yml`).
- Suggestions in the desktop app (`crates/app/src/suggest.rs`): typing a tag, author or subject offers matching names from the open folder and from what you've added before (remembered between sessions); an empty tag or author box shows the most used ones as one-click buttons.
- Undo and redo in the desktop app (Ctrl+Z, Ctrl+Y, and the new **Edit** menu): every edit is undoable, including edits to several files at once, discarding changes, and edits already saved.
- Copy and paste metadata between files in the desktop app: Ctrl+C copies every field of the file in the preview, Ctrl+V pastes them onto the selected files, Ctrl+Shift+V adds only the copied tags. Also on right-click in the file list.
- Keyboard shortcuts for tagging without the mouse: 0–5 set the rating (Alt+0–5 while typing), Alt+↑/↓ move to the previous/next file while keeping the cursor in the same field, F2 jumps to Title, Ctrl+T to the tag box.
- Desktop app `headercrab-gui` (`crates/app`): open a folder or drop files, browse them in a list with multi-select and a filter, preview images (zoom and pan) and video frames, and edit all six fields in a side panel. With several files selected it edits them together, showing values that differ as *(multiple values)* and tags only some files have as faded chips with + and ×. Changes are saved through the same safe save as the CLI, with a prompt before closing on unsaved changes. Japanese text displays using fonts already installed on the system.
- `headercrab` command-line tool (`crates/cli`) with `get`, `set` and `copy` commands for Title, Subject, Rating, Tags, Comments and Authors on JPG and MP4 files. On Windows it writes through the same property handlers as Explorer, so values show in Explorer's columns and search. `--backup` keeps a `<name>.headercrab-bak` copy of the original.
- Safe saving in the Windows backend (`crates/backend-windows`): changes are written to a temporary copy, checked field by field, then swapped in for the original. If saving fails (file open elsewhere, read-only, a field that doesn't save), the original is left untouched, and the temporary copy is always deleted.
- `--keep-date` option for `headercrab set` and `copy` keeps each file's "Date modified" unchanged.
- Commit, PR-title and changelog enforcement (commitlint, Husky, GitHub Actions).
- PR template organized by Keep a Changelog categories.

### Fixed
- Pasting text copied in other programs into the desktop app's text boxes, and copying text out of them (`crates/app/Cargo.toml`): the app used its own clipboard instead of the system one.

[Unreleased]: https://github.com/VB6Enjoyer/claude-project-template/commits/main
