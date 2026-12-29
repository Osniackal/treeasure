# Changelog

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

## [0.1.0] - 2026-12-29

### Added

- Scan volumes and folders with progress and cancellation.
- Treemap with zoom, breadcrumbs, and names in tooltips. Folders of tiny files are filled with a sample
  of them. Tiles touch and are separated by shading, and nested folders share a header where possible.
- About 50 types of files in 11 color groups, and a bar with the composition of the current folder
  that highlights types.
- Selecting several items with ⌘-click and ⇧-click.
- Folder list, largest files, and suggestions of what can be cleaned up.
- Scanning a folder again only reads what has changed since. ⇧⌘R reads
  everything.
- Windows support, with its own keys, protected folders, cleanup suggestions, and the Recycle Bin.
- Files inside of WSL are shown instead of its virtual disk, which can be turned off.
- Move to the Trash or delete permanently, with confirmation, progress, and protected folders.
