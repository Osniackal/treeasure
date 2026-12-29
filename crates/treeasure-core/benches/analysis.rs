//! Work done on the finished tree. The layout runs on the UI thread, so it has to fit in a frame.
//!
//! Uses the folder named by `TREEASURE_BENCH_DIR`, or the current one.

use std::path::Path;
use std::sync::Arc;

use criterion::{Criterion, criterion_group, criterion_main};
use treeasure_core::scan::{ScanOptions, scan};
use treeasure_core::{NodeId, cleanup, treemap};

fn bench(criterion: &mut Criterion) {
    let root = std::env::var_os("TREEASURE_BENCH_DIR").unwrap_or_else(|| ".".into());
    let root = Path::new(&root);
    let scan = scan(root, &ScanOptions::default(), &Arc::default()).unwrap().unwrap();
    let tree = scan.tree;
    println!("{} nodes", tree.iter().count());

    let mut group = criterion.benchmark_group("analysis");
    group.sample_size(20);
    group.bench_function("treemap 1600x1000", |bencher| {
        bencher.iter(|| treemap::layout(&tree, NodeId::ROOT, 1600.0, 1000.0));
    });
    let folder = tree.children(NodeId::ROOT)[0];
    println!("{} of the files are in the largest folder", tree.files(folder));
    group.bench_function("composition of everything", |bencher| {
        bencher.iter(|| tree.size_by_kind(NodeId::ROOT));
    });
    group.bench_function("composition of the largest folder", |bencher| {
        bencher.iter(|| tree.size_by_kind(folder));
    });
    group.bench_function("largest files", |bencher| bencher.iter(|| tree.largest_files(500)));
    group.bench_function("cleanup suggestions", |bencher| {
        bencher.iter(|| cleanup::suggest(&tree, root));
    });
}

criterion_group!(benches, bench);
criterion_main!(benches);
