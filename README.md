# freegui

A macOS app that shows what is filling your disk, as a treemap in the spirit of Disk Inventory X,
and helps you delete it.

## Usage

```sh
cargo run --release                  # pick a volume or folder
cargo run --release -- ~/Downloads   # scan a folder right away
scripts/bundle-macos.sh              # build target/freegui.app
```

macOS keeps some folders from being read. To include them, allow the app Full Disk Access in
System Settings › Privacy & Security.

| Input | Action |
| --- | --- |
| Click | Select |
| ⌘-click | Add to the selection, or remove from it |
| ⇧-click | Select everything up to here |
| Double-click, ⌘↓ / ⌘↑ | Zoom in / out |
| Right-click | Open, reveal in Finder, copy path, delete |
| ⌘⌫ | Delete the selection, after confirming |
| Arrow keys | Move through the folder list |
| Esc | Close, deselect, zoom out |
| ⌘O, ⌘R | Scan another folder, rescan |
| ⇧⌘R | Rescan everything, without the cache |

The results of the last three slow scans are kept in `~/Library/Caches/freegui`, up to a few hundred MB
each. Scanning the same folder again then only reads what has changed.

The bar below the treemap shows what the current folder consists of. Point at a type to highlight it,
or click it to keep it highlighted. If there are many types, they are grouped, and pointing at a group
opens a second bar with its types.

## Development

```sh
cargo test --workspace
cargo test -p freegui-core browse                # tests matching a name
FREEGUI_SCREENSHOTS=/tmp cargo test --test ui    # save an image of each step of the UI test
cargo clippy --workspace --all-targets
cargo fmt --all
```

See [docs/overview.md](docs/overview.md) for the scope, [docs/decisions.md](docs/decisions.md) for
the reasoning, and [docs/benchmarks.md](docs/benchmarks.md) for measurements.

## License

freegui is available under the [MIT License](LICENSE).
