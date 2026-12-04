# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- Desktop app `headercrab-gui` (`crates/app`): open a folder or drop files, browse them in a list with multi-select and a filter, preview images (zoom and pan) and video frames, and edit all six fields in a side panel. With several files selected it edits them together, showing values that differ as *(multiple values)* and tags only some files have as faded chips with + and ×. Changes are saved through the same safe save as the CLI, with a prompt before closing on unsaved changes. Japanese text displays using fonts already installed on the system.
- `headercrab` command-line tool (`crates/cli`) with `get`, `set` and `copy` commands for Title, Subject, Rating, Tags, Comments and Authors on JPG and MP4 files. On Windows it writes through the same property handlers as Explorer, so values show in Explorer's columns and search. `--backup` keeps a `<name>.headercrab-bak` copy of the original.
- Safe saving in the Windows backend (`crates/backend-windows`): changes are written to a temporary copy, checked field by field, then swapped in for the original. If saving fails (file open elsewhere, read-only, a field that doesn't save), the original is left untouched, and the temporary copy is always deleted.
- `--keep-date` option for `headercrab set` and `copy` keeps each file's "Date modified" unchanged.
- Commit, PR-title and changelog enforcement (commitlint, Husky, GitHub Actions).
- PR template organized by Keep a Changelog categories.

[Unreleased]: https://github.com/VB6Enjoyer/claude-project-template/commits/main
