# Instructions for coding agents

## Architecture and safety

- Everything that is not drawing belongs in `crates/treeasure-core`, which must not depend on GPUI.
- Never block the UI thread: file system work goes through `cx.background_spawn`.
- Every way to delete files must go through `treeasure_core::delete`, which refuses protected paths.
- Tests may only delete inside a `tempfile::tempdir()`.

## Verification and documentation

- After changing the UI, run `TREEASURE_SCREENSHOTS=<folder> cargo test --test ui` and look at the
  images. On Windows this test is skipped, so start the app and look at it instead.
- After changing the scanner, layout or treemap drawing, run the benchmarks and update
  `docs/benchmarks.md`.
- Keep benchmark reports anonymous. Omit machine identifiers, personal paths, home folder
  statistics and system activity logs. Use generated fixtures for reproducible measurements.
- Read `docs/decisions.md` before replacing an approach, and `docs/overview.md` before changing what
  sizes mean.
- When you make a non-obvious decision or hit a trap, record it in `docs/` in the same change.
- At the end of every task, run `scripts/bundle-macos.sh` so that `target/Treeasure.app` is up to date.
  On Windows, run `cargo build --release` for `target/release/treeasure.exe` instead.
- Code behind `cfg` for the other platform is not compiled here. Say so if you changed any.
