# Treeasure ![AI slop | artisanal](https://img.shields.io/badge/AI%20slop-artisanal-7653c6)

Treeasure is a **macOS-only app for finding large files and freeing up disk space**.

Scan a disk or folder to see a map of your files called a *treemap*. Files that use more disk
space appear as larger rectangles. Colors show file types.

*Another piece of AI slop to help you find all the other AI slop on your disk.*

## How to use it

1. Choose a disk or folder to scan.
2. Click a rectangle to select a file, or browse the folder list. Double-click a folder to zoom in.
3. Right-click a file to open it or show it in Finder.
4. To free up space, select the files you no longer need and press **⌘⌫**. Review the selection
   before you confirm. You can move files to the Trash or delete them permanently.

Files in the Trash still take up space until you empty it.

The bar below the map shows how much space each file type uses. Hover over a type to highlight
matching files. Click to keep them highlighted.

## Build and run

With Rust and Cargo installed, run the app from the project directory.

```sh
cargo run --release
```

The executable is `target/release/treeasure`. To scan a folder right away, pass its path as an argument.

```sh
target/release/treeasure ~/Downloads
```

To build the Mac app, run

```sh
scripts/bundle-macos.sh
```

The script signs Treeasure for local use and asks whether to move it to `/Applications`.
Type `y` to install it, or press Return to keep it in `target/Treeasure.app`. Double-click the
app in Finder to open it. If Treeasure is already installed or the build runs without a
terminal, the script leaves the new build in `target/` without prompting.

## Controls

| Input | Action |
| --- | --- |
| Click | Select |
| ⌘-click | Add to the selection, or remove from it |
| ⇧-click | Select everything up to here |
| Double-click a folder or press ⌘↓ | Zoom in |
| ⌘↑ | Zoom out |
| Right-click | Open, reveal in Finder, copy path, delete |
| ⌘⌫ | Delete the selection, after confirming |
| Arrow keys | Move through the folder list |
| Esc | Close, deselect, zoom out |
| ⌘O, ⌘R | Scan another folder, rescan |
| ⇧⌘R | Rescan everything, without the cache |

## Scans and privacy

macOS may block access to some folders. To include them, give Treeasure **Full Disk Access**
in System Settings → Privacy & Security.

To speed up repeat scans, Treeasure saves the results of up to three long scans in
`~/Library/Caches/Treeasure`. Each can use a few hundred MB. Press **⇧⌘R** to scan everything
again without using saved results.

## Inspiration

Treeasure was inspired by Tjark Derlien’s [Disk Inventory X](https://www.derlien.com/) for Mac
and Bernhard Seifert’s [WinDirStat](https://windirstat.net/) for Windows.
The idea of showing a folder list alongside a treemap goes back to
[KDirStat](https://kdirstat.sourceforge.net/), which [inspired WinDirStat](https://windirstat.net/background.html).

## Development

```sh
cargo test --workspace
cargo test -p treeasure-core browse                # run the browsing tests
cargo clippy --workspace --all-targets
cargo fmt --all
```

See [docs/overview.md](docs/overview.md) for the scope, [docs/decisions.md](docs/decisions.md) for
the reasoning, and [docs/benchmarks.md](docs/benchmarks.md) for measurements.

## License

Treeasure is available under the [MIT License](LICENSE).
