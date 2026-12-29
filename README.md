# Treeasure ![AI slop | 100%](https://img.shields.io/badge/AI%20slop-100%25-7653c6)

Treeasure is a **macOS and Windows app for finding large files and freeing up disk space**.

Scan a disk or folder to see a map of your files called a *treemap*. Files that use more disk
space appear as larger rectangles. Colors show file types.

*Another piece of AI slop to help you find all the other AI slop on your disk.*

## How to use it

1. Choose a disk or folder to scan.
2. Click a rectangle to select a file, or browse the folder list. Double-click a folder to zoom in.
3. Right-click a file to open it or show it in Finder or File Explorer.
4. To free up space, select the files you no longer need and press **⌘⌫** (**Del** on
   Windows). Review the selection before you confirm. You can move files to the Trash or Recycle Bin,
   or delete them permanently.

Files in the Trash or Recycle Bin still take up space until you empty it.

The bar below the map shows how much space each file type uses. Hover over a type to highlight
matching files. Click to keep them highlighted.

## Build and run

With Rust and Cargo installed, run the app from the project directory. On Windows, Rust needs the
“Desktop development with C++” workload of the
[Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/).

```sh
cargo run --release
```

The executable is `target/release/treeasure`. To scan a folder right away, pass its path as an argument.

```sh
target/release/treeasure ~/Downloads
```

On Windows, the executable is `target\release\treeasure.exe`. It needs no other files, so you can move
it anywhere.

```powershell
target\release\treeasure.exe $HOME\Downloads
```

### Mac app

To build the Mac app, run

```sh
scripts/bundle-macos.sh
```

The script signs Treeasure for local use and asks whether to move it to `/Applications`.
Type `y` to install it, or press Return to keep it in `target/Treeasure.app`. Double-click the
app in Finder to open it. If Treeasure is already installed or the build runs without a
terminal, the script leaves the new build in `target/` without prompting.

## Controls

| macOS | Windows | Action |
| --- | --- | --- |
| Click | Click | Select |
| ⌘-click | Ctrl-click | Add to the selection, or remove from it |
| ⇧-click | Shift-click | Select everything up to here |
| Double-click a folder or press ⌘↓ | Double-click a folder or press Ctrl+↓ | Zoom in |
| ⌘↑ | Ctrl+↑ | Zoom out |
| Right-click | Right-click | Open, show in Finder or File Explorer, copy path, delete |
| ⌘⌫ | Del | Delete the selection, after confirming |
| Arrow keys | Arrow keys | Move through the folder list |
| Esc | Esc | Close, deselect, zoom out |
| ⌘O, ⌘R | Ctrl+O, Ctrl+R | Scan another folder, rescan |
| ⇧⌘R | Ctrl+Shift+R | Rescan everything, without the cache |

## Scans and privacy

macOS may block access to some folders. To include them, give Treeasure **Full Disk Access**
in System Settings → Privacy & Security. On Windows, run Treeasure as administrator to include folders
of the system and of other users.

To speed up repeat scans, Treeasure saves the results of up to three long scans in
`~/Library/Caches/Treeasure`, or `%LOCALAPPDATA%\Treeasure` on Windows. Each can use a few hundred MB.
Press **⇧⌘R** (**Ctrl+Shift+R**) to scan everything again without using saved results. On Windows, this
works for drives with NTFS.

## WSL

The files of a Linux system in WSL are in one large virtual disk. Treeasure shows the files instead, in a
folder like `Ubuntu (WSL)` next to the virtual disk, whose own size is then what no file uses. This
starts WSL if it is not running. To see only the virtual disk, turn off **Show files inside WSL instead
of its virtual disk** on the start screen.

- WSL has no Recycle Bin, so files in it can only be deleted permanently. Deletion runs as the default Linux
  user, which can be `root`. Scans run as `root` to include system files.
- Virtual disks do not shrink by themselves. After deleting files, quit everything that uses WSL and
  compact the disk in a terminal that runs as administrator:

  ```powershell
  wsl --shutdown
  diskpart
  # Then, in diskpart, with the path that Treeasure shows for the virtual disk:
  select vdisk file="C:\Users\me\AppData\Local\wsl\{...}\ext4.vhdx"
  attach vdisk readonly
  compact vdisk
  detach vdisk
  exit
  ```

- The disks of Docker Desktop are still shown as files. Use `docker system prune` to clean them up.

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
