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
| Click, ⌘-click | Select, extend the selection |
| Double-click, ⌘↓ / ⌘↑ | Zoom in / out |
| Right-click | Open, reveal in Finder, copy path, delete |
| ⌘⌫ | Delete the selection, after confirming |
| Arrow keys | Move through the folder list |
| Esc | Close, deselect, zoom out |
| ⌘O, ⌘R | Scan another folder, rescan |

Clicking a kind of file below the treemap highlights it.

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
