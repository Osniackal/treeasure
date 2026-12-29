# Decisions

## 2026-12-23: GPUI

Requested by the user, together with Rust. We use the `runtime_shaders` feature of
`gpui_platform`, because compiling shaders at build time needs the Metal toolchain, which is a
separate download even with Xcode installed.

## 2026-12-23: Separate core crate

`treeasure-core` holds all logic, including the zoom and selection state, and does not depend on
GPUI. Its tests build and run in seconds.

## 2026-12-23: `getattrlistbulk` for scanning

It returns names and sizes of many files per system call, where the standard library needs a call
per file. See [benchmarks.md](benchmarks.md) for the difference. The standard library backend
remains for other platforms and to test against.

## 2026-12-23: Flat tree with 32 bit ids

One allocation per file would dominate the memory use and time of large scans. Nodes are in one
vector instead, parents before children, so that totals take a single backwards pass.

## 2026-12-23: Progress by dividing shares

The number of folders is unknown until the scan is over. Each folder passes equal shares of its
part of the progress bar on to its subfolders. The bar is not proportional to time, but never moves
backwards and always ends at 100%, unlike an estimate from the used space of the volume, which
also does not work for folders.

## 2026-12-23: Trash through NSFileManager

The `trash` crate asks Finder through AppleScript by default, which is slower and needs the user to
allow controlling Finder. The downside is that Finder may not offer "Put Back" for such items.

## 2026-12-23: Own implementation of recursive deletion

`std::fs::remove_dir_all` neither reports progress nor can be cancelled.

## 2026-12-23: UI test without the test harness

AppKit only works on the main thread, but the default harness runs tests on others. `tests/ui.rs`
therefore has its own `main`. It renders off-screen and needs no screen recording permission.

## 2026-12-23: Ranges in the treemap leave out enclosing folders

⇧-click in a list selects everything between two rows, including folders, as Finder does. In the
treemap, a range goes by layout order, which keeps neighbours together, and only includes files (and
folders too small to show their content). Otherwise, picking two files on both sides of a folder's
edge would select the whole folder, one keystroke away from deleting it.

## 2026-12-23: Own tooltip in the treemap

GPUI's tooltips belong to elements, but the treemap is a single one, and an element per tile would be
slow. Its tooltip is drawn by the browser and follows the pointer.

## 2026-12-23: Cushion shading with one stretched image

Tiles of the same color need visible edges. Linear gradients, which are all that GPUI offers for
backgrounds, do not achieve that. Computing cushion shading per pixel would be redone on each
highlight or zoom. Instead, one small translucent image of the shine and shadow is stretched over
every tile by the GPU. Trap: its outermost pixels must not be drawn, as the GPU blends them with
whatever is next to the image in the texture atlas.

## 2026-12-23: Types of files in groups

Kinds are fine-grained, and each belongs to a group with a color of its own; kinds are shades of it.
Both come from one table in `kind.rs`. Most programs on macOS have no extension, so the scan also
reads whether a file is executable. Volumes without permissions, like exFAT, may report that for
every file, which then makes files without an extension count as programs.

## 2026-12-23: Details of a group on top of the treemap

The bar of a group appears while pointing at the group. It covers the bottom of the treemap instead
of taking space from it, because that would lay out the treemap again and move everything on each
hover. It touches the bar below so that the pointer can get there without leaving both.

## 2026-12-23: Cache based on the FSEvents journal

Scans start from the previous result and read the folders that FSEvents lists as changed. Modification
times of folders would not do: they ignore files that grow, and checking them means visiting every
folder. Traps, each of which led to wrong sizes in tests or would have:

- The journal lags behind by some milliseconds. We write a marker file and wait until it is mentioned.
  It has a folder of its own, because events only name folders.
- Changes to a folder in quick succession are merged into the first one, which may be before the
  position that was saved. We start reading a little earlier.
- Changes are found by path, but a path may belong to another folder by now. A folder only keeps its
  listing if both its name and inode are the same; renamed ones are read completely.
- Files that are still open are not mentioned. Folders with files of 64 MB or more are always read.
- Being granted access by the privacy settings is no change. Unreadable folders are tried again, but
  only a sample of large groups, as each refusal takes 10 ms.
- New hard links only mention the folder of the new name, so all files are kept with their inode.
- Modification times of folders themselves may be outdated. Nothing uses them so far.

## 2026-12-23: Fixed number of cache files

There are three, and new results overwrite the oldest. That bounds the space used without a second way
to delete files.

## 2026-12-23: Tiny files are shown by a sample

Files that would cover less than 12 square pixels used to be left out, so a folder with thousands of
photos looked empty. Now some of them, picked at equal steps of the total size, are enlarged to fill
the space of all. Each tile is still a real file that can be selected, and the mix of colors is right,
but the tiles are larger than their files deserve. A ⇧-click range in the treemap only selects the files
that are shown, not those they stand for; selecting the folder selects everything.

## 2026-12-23: No gaps in the treemap, shading separates

Padding around folders and gaps between tiles add up with each level, so deeply nested folders were
mostly gray and looked emptier than they are. Now content covers its folder completely, except for
headers, and three things separate it:

- Cushions of files are steep enough to show the edge between two files of the same color.
- Folders without headers in them get a flat cushion on top of their content. It only darkens, because
  adding shine as well washed out colors. Shading folders with nested headers made those hard to read.
- Headers. A folder that takes up 90% or more of the enclosing one is named in the header of that one
  (`Steam › steamapps`). With a header each, chains of folders used most of the space for names.

Tiny files that do not even fill one tile together leave their space to their larger siblings.

## Composition bar in the UI test

The legend can wrap differently depending on font metrics. The hover test uses the bottom edge
of the rendered treemap to locate both bars, since fixed window coordinates can land in a gap.

## Building the Mac icon

The bundle script generates standard and Retina icons from one 1024 × 1024 PNG before signing.
If `iconutil` reports “Invalid Iconset” in a sandbox even with all ten images present, run the
script from a normal macOS terminal. The same icon set compiled successfully there.
