# Benchmarks

Measurements use a warm file system cache on macOS.

## Scanning

| Strategy | Threads | Generated folder (40,000 files) | Project folder | `/System/Library` (481,000 entries) |
| --- | ---: | ---: | ---: | ---: |
| Naive recursion with `std::fs` | 1 | 120.9 ms | 501.2 ms | 7.67 s |
| Standard library backend | 1 | 132.6 ms | – | – |
| Standard library backend | 4 | 42.1 ms | – | – |
| Standard library backend | 8 | 46.3 ms | – | – |
| `getattrlistbulk` backend | 1 | 79.3 ms | 348.0 ms | – |
| `getattrlistbulk` backend | 2 | 44.3 ms | 189.3 ms | – |
| `getattrlistbulk` backend | 4 | 27.2 ms | 109.0 ms | 1.24 s |
| `getattrlistbulk` backend | 6 | 30.4 ms | 112.7 ms | – |
| **`getattrlistbulk` backend (default)** | **8** | **30.0 ms** | **115.5 ms** | **1.28 s** |
| `getattrlistbulk` backend | 16 | 32.8 ms | 118.0 ms | – |

All rows but the first also build the complete tree. The default is one thread per core. Four
threads are slightly faster here, but with a warm cache threads never wait for the disk, which is
when additional ones should pay off.

## Working with the result

| Operation | Project folder | `/System/Library` (481,000 entries) |
| --- | ---: | ---: |
| Treemap layout, 1600 × 1000 | 0.13 ms | 0.20 ms |
| 500 largest files | 0.32 ms | 1.68 ms |
| Cleanup suggestions | 0.09 ms | 0.51 ms |
| Building a frame, median | 0.91 ms (6,554 tiles) | 0.92 ms (4,785 tiles) |
| Building a frame, 99th percentile | 1.09 ms | 1.19 ms |

A display with 120 Hz leaves 8.3 ms per frame. The layout is only computed when the zoom, the window
size or the files change, and is not part of the frame times.

## Running them

```sh
cargo bench -p freegui-core --bench scan
FREEGUI_BENCH_DIR=~/some/folder cargo bench -p freegui-core
FREEGUI_BENCH_DIR=~/some/folder cargo bench --bench frame
```
