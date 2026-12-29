//! Compares scan strategies.
//!
//! Scans a generated folder, or the folder named by `TREEASURE_BENCH_DIR`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use treeasure_core::scan::{Backend, Cache, ScanOptions, scan};

/// 40,000 files in 2,000 folders, three levels deep.
fn generate(root: &Path) {
    for dir in 0..2000 {
        let dir = root.join(format!("{}/{}/{dir}", dir % 10, dir % 100));
        std::fs::create_dir_all(&dir).unwrap();
        for file in 0..20 {
            std::fs::write(dir.join(format!("file-{file}.txt")), "content").unwrap();
        }
    }
}

#[cfg(unix)]
fn allocated(metadata: &std::fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::blocks(metadata) * 512
}

#[cfg(not(unix))]
fn allocated(metadata: &std::fs::Metadata) -> u64 {
    metadata.len()
}

/// The obvious implementation, as a baseline.
fn naive(path: &Path) -> u64 {
    let mut size = 0;
    for entry in std::fs::read_dir(path).into_iter().flatten().flatten() {
        let Ok(metadata) = entry.metadata() else { continue };
        size += if metadata.is_dir() { naive(&entry.path()) } else { allocated(&metadata) };
    }
    size
}

fn bench(criterion: &mut Criterion) {
    let temp = tempfile::tempdir().unwrap();
    let root = std::env::var_os("TREEASURE_BENCH_DIR").map(PathBuf::from).unwrap_or_else(|| {
        generate(temp.path());
        temp.path().to_owned()
    });

    let mut group = criterion.benchmark_group("scan");
    group.sample_size(10);
    group.bench_function("naive", |bencher| bencher.iter(|| naive(&root)));
    let backends = [
        #[cfg(any(target_os = "macos", windows))]
        Backend::Bulk,
        Backend::Portable,
    ];
    for backend in backends {
        for threads in [1, 2, 4, 6, 8, 16] {
            let options = ScanOptions { backend, threads, ..ScanOptions::default() };
            group.bench_function(BenchmarkId::new(format!("{backend:?}"), threads), |bencher| {
                bencher.iter(|| scan(&root, &options, &Arc::default()).unwrap());
            });
        }
    }

    // Only these have the journal that this needs.
    if cfg!(any(target_os = "macos", windows)) {
        let folder = tempfile::tempdir().unwrap();
        let cache = Cache { folder: folder.path().into(), reuse: true, worthwhile: Duration::ZERO };
        let options = ScanOptions { cache: Some(cache), ..ScanOptions::default() };
        let first = scan(&root, &options, &Arc::default()).unwrap().unwrap();
        first.snapshot.unwrap().save().unwrap();
        group.bench_function("cached", |bencher| {
            bencher.iter(|| {
                let scan = scan(&root, &options, &Arc::default()).unwrap().unwrap();
                assert!(scan.from_cache);
                scan
            });
        });
    }
}

criterion_group!(benches, bench);
criterion_main!(benches);
