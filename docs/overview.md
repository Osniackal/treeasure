# Overview

Treeasure answers "where did my disk space go?" and frees some of it. It is inspired by
Disk Inventory X, and has to be fast enough that scanning a whole disk is no reason to hesitate.

## Constraints

- Deleting is dangerous. Every deletion is confirmed, the Trash is the default, and folders the
  system or account depends on are refused in `treeasure_core::delete`, not merely hidden in the UI.
- Drawing must not wait for the disk. Scanning, analysis and deletion run in the background and
  report progress through atomics that the UI polls.
- Developed for and tested on macOS. The core has a portable scan backend, but other platforms are
  untested.

## Known limits

- Sizes are the space allocated to each file. APFS clones and snapshots share space between files,
  so deleting can free less than shown.
- A file with several hard links counts once, at the first place it is found. Deleting only that
  one frees nothing.
- A scan of `/` leaves out other volumes of the startup disk (swap, Preboot, Recovery) and the
  service folders at the root of the data volume, so its total is below the used space.
- The tree is a snapshot. Changes made elsewhere show up after a rescan.
- Scanning again relies on the journal of macOS. It misses the growth of files below 64 MB for as long
  as they stay open. ⇧⌘R scans without it.
- File names that are not valid UTF-8 are displayed, but cannot be deleted.
