# freegui

freegui shows what takes up space on your disk in an interactive treemap inspired by Disk Inventory X.
You can move selected files to the Trash or delete them permanently after confirmation.

**Supported platform** — macOS only.

## Build and run

With Rust and Cargo installed, run these commands from the project directory.

```sh
cargo run --release                  # pick a volume or folder
cargo run --release -- ~/Downloads   # scan a folder right away
scripts/bundle-macos.sh              # build target/freegui.app
```

## Usage

macOS restricts access to some folders. To include them, allow the app Full Disk Access in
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
cargo test -p freegui-core browse                # run the browsing tests
cargo clippy --workspace --all-targets
cargo fmt --all
```

See [docs/overview.md](docs/overview.md) for the scope, [docs/decisions.md](docs/decisions.md) for
the reasoning, and [docs/benchmarks.md](docs/benchmarks.md) for measurements.

## License

freegui is available under the [MIT License](LICENSE).
