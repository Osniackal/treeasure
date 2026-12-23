use std::fs;

use super::*;
use crate::kind::Kind;
use crate::tree::NodeId;

fn backends() -> Vec<Backend> {
    vec![
        #[cfg(target_os = "macos")]
        Backend::Bulk,
        Backend::Portable,
    ]
}

fn run(root: &Path, backend: Backend) -> (Scan, Arc<ScanProgress>) {
    let progress = Arc::default();
    let options = ScanOptions { backend, threads: 4 };
    let scan = scan(root, &options, &progress).unwrap().unwrap();
    (scan, progress)
}

fn file_count(tree: &Tree, name: &str) -> u64 {
    tree.files(tree.child_named(NodeId::ROOT, name).unwrap())
}

#[test]
fn measures_nested_folders() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    fs::create_dir_all(root.join("a/b/c")).unwrap();
    fs::create_dir(root.join("empty")).unwrap();
    fs::write(root.join("a/b/c/deep ü.bin"), vec![1; 100_000]).unwrap();
    // Enough entries that a single getattrlistbulk call cannot return them all.
    fs::create_dir(root.join("many")).unwrap();
    for index in 0..3000 {
        fs::write(root.join(format!("many/file-{index}.txt")), "x").unwrap();
    }

    for backend in backends() {
        let (scan, progress) = run(&root, backend);
        let tree = &scan.tree;
        let deep = tree.find(&root.join("a/b/c/deep ü.bin")).unwrap();
        assert!(tree.size(deep) >= 100_000, "{backend:?}");
        assert!(tree.modified(deep) > 1_600_000_000);
        assert_eq!(file_count(tree, "many"), 3000);
        assert_eq!(file_count(tree, "empty"), 0);
        assert_eq!(tree.files(NodeId::ROOT), 3001);
        assert_eq!(progress.files(), 3001);
        assert_eq!(progress.fraction(), 1.0);
        assert_eq!(progress.bytes(), tree.size(NodeId::ROOT));
        assert!(scan.unreadable.is_empty());
    }
}

#[cfg(unix)]
#[test]
fn counts_hard_links_once_and_ignores_symlink_targets() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir(root.join("dir")).unwrap();
    fs::write(root.join("dir/original"), vec![1; 1_000_000]).unwrap();
    fs::hard_link(root.join("dir/original"), root.join("copy")).unwrap();
    std::os::unix::fs::symlink("dir", root.join("link")).unwrap();

    for backend in backends() {
        let (scan, _) = run(root, backend);
        assert_eq!(scan.tree.files(NodeId::ROOT), 3);
        let size = scan.tree.size(NodeId::ROOT);
        assert!((1_000_000..1_100_000).contains(&size), "{backend:?}: {size}");
    }
}

#[cfg(unix)]
#[test]
fn recognises_programs_by_their_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    for (name, mode) in [("program", 0o755), ("notes", 0o644)] {
        fs::write(root.join(name), "x").unwrap();
        fs::set_permissions(root.join(name), fs::Permissions::from_mode(mode)).unwrap();
    }

    for backend in backends() {
        let tree = run(root, backend).0.tree;
        let kind = |name| tree.kind(tree.child_named(NodeId::ROOT, name).unwrap());
        assert_eq!(kind("program"), Kind::Executable, "{backend:?}");
        assert_eq!(kind("notes"), Kind::NoExtension, "{backend:?}");
    }
}

#[cfg(unix)]
#[test]
fn reports_unreadable_folders() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let locked = root.join("locked");
    fs::create_dir(&locked).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();

    let results: Vec<_> =
        backends().into_iter().map(|backend| run(&root, backend).0.unreadable).collect();
    let direct = scan(&locked, &ScanOptions::default(), &Arc::default());
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();

    for unreadable in results {
        assert_eq!(unreadable, std::slice::from_ref(&locked));
    }
    assert!(direct.is_err());
}

#[test]
fn cancelling_yields_no_result() {
    let temp = tempfile::tempdir().unwrap();
    let progress = Arc::new(ScanProgress::default());
    progress.cancel.cancel();
    let result = scan(temp.path(), &ScanOptions::default(), &progress).unwrap();
    assert!(result.is_none());
}
