# Benchmarks

Measurements use a warm file system cache on macOS, except where Windows is mentioned.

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

Reading permissions, to recognise programs, was added later. It changed the default backend's time for
`/System/Library` from 1.30 s to 1.33 s, which is within the noise.

### Windows

The generated folder of 40,000 files on NTFS. These times cannot be compared with those above, which are
from another machine.

| Strategy | Threads | Time |
| --- | ---: | ---: |
| Naive recursion with `std::fs` | 1 | 71.2 ms |
| Standard library backend | 1 | 93.1 ms |
| Standard library backend | 2 | 58.6 ms |
| Standard library backend | 4 | 34.2 ms |
| Standard library backend | 6 | 24.3 ms |
| Standard library backend | 8 | 19.9 ms |
| Standard library backend | 16 | 28.0 ms |
| `GetFileInformationByHandleEx` backend | 1 | 75.0 ms |
| `GetFileInformationByHandleEx` backend | 2 | 42.2 ms |
| `GetFileInformationByHandleEx` backend | 4 | 24.9 ms |
| `GetFileInformationByHandleEx` backend | 6 | 22.5 ms |
| `GetFileInformationByHandleEx` backend | 8 | 21.3 ms |
| `GetFileInformationByHandleEx` backend | 16 | 25.6 ms |
| With the cache | – | 5.1 ms |

A second run with Criterion's quick mode on the same generated fixture measured 29.1 ms for
the bulk backend and 35.1 ms for the standard library at eight threads. Reusing the cache took
5.6 ms. Quick runs have few samples, so use the full benchmark for comparisons.

### Scanning again

| Folder | Entries | Full scan | With the cache | Size of the cache |
| --- | ---: | ---: | ---: | ---: |
| Generated folder | 42,000 | 28.9 ms | 87.2 ms (so not used below 1 s) | – |
| `/System/Library` | 481,000 | 1.32 s | 44 ms | – |

98% of a full scan is spent in the kernel, about half each in `open` and `getattrlistbulk`. Opening
folders relative to their parent, leaving out the last call per folder, smaller buffers and fewer
attributes were tried, and all made less than 5% of a difference.

Journal replay takes about 1 µs per event. The scanner skips the cache when replay would take
more than half the time of a full scan. It samples previously unreadable folders because repeated
permission checks can be slow.

## Working with the result

| Operation | Project folder | `/System/Library` (481,000 entries) |
| --- | ---: | ---: |
| Treemap layout, 1600 × 1000, without tiny files | 0.16 ms | 0.20 ms |
| Treemap layout with a sample of tiny files | 0.29 ms | 0.37 ms |
| **Treemap layout without gaps** | **0.39 ms** | **0.64 ms** |
| Composition of everything | 0.21 ms | 0.91 ms |
| Composition of the largest folder | 0.18 ms (18,000 files) | 0.16 ms (24,000 files) |
| 500 largest files | 0.36 ms | 1.67 ms |
| Cleanup suggestions | 0.11 ms | 0.56 ms |
| Building a frame with flat gradients, median | 0.87 ms (6,233 tiles) | 0.90 ms (4,780 tiles) |
| **Building a frame with cushions, median** | **2.35 ms (6,252 tiles)** | **1.60 ms (4,678 tiles)** |
| Building a frame with cushions, 99th percentile | 3.18 ms | 1.95 ms |
| Building a frame with a sample of tiny files, median | 2.72 ms (7,197 tiles) | 1.87 ms (5,237 tiles) |
| **Building a frame without gaps, with cushions for folders, median** | **4.49 ms (9,345 tiles)** | **3.66 ms (8,267 tiles)** |
| Building a frame without gaps, with cushions for folders, 99th percentile | 4.88 ms | 4.23 ms |

Without gaps there is space for more tiles, and even the smallest ones are shaded.

A display with 120 Hz leaves 8.3 ms per frame. The layout is only computed when the zoom, the window
size or the files change, and is not part of the frame times. The composition is
computed when the zoom or the files change.

## Running them

```sh
cargo bench -p treeasure-core --bench scan
TREEASURE_BENCH_DIR=~/some/folder cargo bench -p treeasure-core
TREEASURE_BENCH_DIR=~/some/folder cargo bench --bench frame
```
