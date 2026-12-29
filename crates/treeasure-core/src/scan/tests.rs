use std::fs;

use super::*;
use crate::kind::Kind;
use crate::tree::NodeId;

fn backends() -> Vec<Backend> {
    vec![
        #[cfg(any(target_os = "macos", windows))]
        Backend::Bulk,
        Backend::Portable,
    ]
}

fn run(root: &Path, backend: Backend) -> (Scan, Arc<ScanProgress>) {
    let progress = Arc::default();
    let options = ScanOptions { backend, threads: 4, ..Default::default() };
    let scan = scan(root, &options, &progress).unwrap().unwrap();
    (scan, progress)
}

fn file_count(tree: &Tree, name: &str) -> u64 {
    tree.files(tree.child_named(NodeId::ROOT, name).unwrap())
}

#[test]
fn measures_nested_folders() {
    let temp = tempfile::tempdir().unwrap();
    let root = paths::canonicalize(temp.path()).unwrap();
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

/// Sparse files are common on Windows, for example as disks of virtual machines.
#[cfg(windows)]
#[test]
fn understands_windows() {
    let temp = tempfile::tempdir().unwrap();
    let root = paths::canonicalize(temp.path()).unwrap();
    let sparse = root.join("sparse");
    let file = fs::File::create(&sparse).unwrap();
    let mut command = std::process::Command::new("fsutil");
    let output = command.args(["sparse", "setflag"]).arg(&sparse).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    file.set_len(50_000_000).unwrap();
    drop(file);
    // Names that only exist in verbatim paths.
    fs::create_dir(paths::verbatim(&root.join("dot."))).unwrap();
    fs::write(paths::verbatim(&root.join("dot./file")), "content").unwrap();

    fs::create_dir(root.join("target")).unwrap();
    fs::write(root.join("target/file"), "content").unwrap();
    let mut command = std::process::Command::new("cmd");
    let command =
        command.args(["/C", "mklink", "/J"]).args([root.join("link"), root.join("target")]);
    assert!(command.output().unwrap().status.success());

    for backend in backends() {
        let (scan, _) = run(temp.path(), backend);
        let tree = &scan.tree;
        assert_eq!(tree.root_path(), root);
        assert!(scan.unreadable.is_empty());
        assert!(tree.size(tree.find(&sparse).unwrap()) < 1_000_000, "{backend:?}");
        assert!((7..=4096).contains(&tree.size(tree.find(&root.join("dot./file")).unwrap())));
        // The junction counts as a file.
        assert_eq!(tree.files(NodeId::ROOT), 4, "{backend:?}");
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
fn shows_wsl_next_to_its_disk() {
    let temp = tempfile::tempdir().unwrap();
    let root = paths::canonicalize(temp.path()).unwrap();
    fs::create_dir_all(root.join("wsl/id")).unwrap();
    fs::write(root.join("wsl/id/ext4.vhdx"), vec![1; 1_000_000]).unwrap();
    let options = ScanOptions { wsl_files: false, ..Default::default() };
    let entry = |name: Range<u32>, size, entry_type, listing| Entry {
        name,
        size,
        modified: 0,
        entry_type,
        executable: false,
        inode: NonZeroU64::new(7),
        hard_linked: entry_type == EntryType::File,
        listing,
    };
    let content = || {
        let home = entry(0..4, 0, EntryType::Dir, Some(1));
        // Two links to the same file.
        let files = [0..1, 1..2].map(|name| entry(name, 400_000, EntryType::File, None));
        vec![
            Listing { id: 0, volume: 0, names: "home".into(), entries: vec![home] },
            Listing { id: 1, volume: 0, names: "ab".into(), entries: files.into() },
        ]
    };
    let distro = Distro { name: "Test".into(), disk: root.join("wsl/id/ext4.vhdx") };

    let scanned = scan(&root, &options, &Arc::default()).unwrap().unwrap().tree;
    let before = scanned.size(NodeId::ROOT);
    // The listings as a scan would leave them.
    let list = |names: &str, size, entry_type, child| Listing {
        id: child - 1,
        volume: 0,
        names: names.into(),
        entries: vec![Entry {
            hard_linked: false,
            ..entry(
                0..names.len() as u32,
                size,
                entry_type,
                (entry_type == EntryType::Dir).then_some(child),
            )
        }],
    };
    let mut listings = vec![
        list("wsl", 0, EntryType::Dir, 1),
        list("id", 0, EntryType::Dir, 2),
        list("ext4.vhdx", before, EntryType::File, 3),
    ];
    assert!(show_in_place(&mut listings, &root, &distro, content()));
    // The name is taken. A second mount would be ambiguous.
    assert!(!show_in_place(&mut listings, &root, &distro, content()));
    let elsewhere = Distro { name: "Other".into(), disk: root.join("other/ext4.vhdx") };
    assert!(!show_in_place(&mut listings, &root, &elsewhere, content()));
    let mut tree = Tree::build(root, listings);
    mount(&mut tree, &distro);

    assert_eq!(tree.size(NodeId::ROOT), before);
    assert_eq!(tree.size(tree.find(&distro.disk).unwrap()), before - 400_000);
    let system = tree.mounts().next().unwrap();
    assert_eq!(tree.name(system), "Test (WSL)");
    let file = tree.find(&distro.root().join("home").join("a")).unwrap();
    assert_eq!(tree.path(file), distro.root().join("home").join("a"));
}

#[test]
fn cancelling_yields_no_result() {
    let temp = tempfile::tempdir().unwrap();
    let progress = Arc::new(ScanProgress::default());
    progress.cancel.cancel();
    let result = scan(temp.path(), &ScanOptions::default(), &progress).unwrap();
    assert!(result.is_none());
}

/// The journal, and with it the cache, only exists on these.
#[cfg(any(target_os = "macos", windows))]
mod cached {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    struct Fixture {
        _temp: tempfile::TempDir,
        root: PathBuf,
        cache: Cache,
    }

    impl Fixture {
        /// Scans a folder and keeps the result.
        fn new(prepare: impl FnOnce(&Path)) -> Self {
            let temp = tempfile::tempdir().unwrap();
            let base = paths::canonicalize(temp.path()).unwrap();
            let root = base.join("root");
            fs::create_dir(&root).unwrap();
            prepare(&root);
            let cache =
                Cache { folder: base.join("cache"), reuse: true, worthwhile: Duration::ZERO };
            let fixture = Self { _temp: temp, root, cache };
            let first = fixture.scan();
            assert!(!first.from_cache);
            first.snapshot.unwrap().save().unwrap();
            fixture
        }

        fn scan(&self) -> Scan {
            let options = ScanOptions { cache: Some(self.cache.clone()), ..Default::default() };
            let progress = Arc::default();
            let result = scan(&self.root, &options, &progress).unwrap().unwrap();
            assert_eq!(progress.fraction(), 1.0);
            result
        }

        /// Checks that a scan with the cache sees the same as one without, and keeps the result.
        fn check(&self) -> Scan {
            let cached = self.scan();
            assert!(cached.from_cache);
            let fresh = scan(&self.root, &ScanOptions::default(), &Arc::default());
            let fresh = fresh.unwrap().unwrap();
            assert_eq!(describe(&cached.tree), describe(&fresh.tree));
            assert_eq!(cached.unreadable, fresh.unreadable);
            cached.snapshot.as_ref().unwrap().save().unwrap();
            cached
        }
    }

    fn describe(tree: &Tree) -> Vec<(PathBuf, u64, u64, Kind)> {
        let mut nodes: Vec<_> = tree
            .iter()
            // Which of several hard links counts depends on the order of the scan.
            .filter(|id| !tree.name(*id).starts_with("link"))
            .map(|id| (tree.path(id), tree.size(id), tree.files(id), tree.kind(id)))
            .collect();
        nodes.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        nodes
    }

    fn write(path: PathBuf, size: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![1; size]).unwrap();
    }

    /// Forbids or allows to list a folder.
    #[cfg(unix)]
    fn lock(path: &Path, locked: bool) {
        let mode = if locked { 0o000 } else { 0o755 };
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[cfg(windows)]
    fn lock(path: &Path, locked: bool) {
        let mut command = std::process::Command::new("icacls");
        command.arg(path);
        // The number stands for everyone.
        if locked {
            command.args(["/deny", "*S-1-1-0:(RD)"]);
        } else {
            command.args(["/remove:d", "*S-1-1-0"]);
        }
        assert!(command.output().unwrap().status.success());
    }

    /// Another folder may have taken the place of the scanned one without any change inside of it.
    #[cfg(windows)]
    #[test]
    fn notices_that_the_root_was_replaced() {
        let fixture = Fixture::new(|root| write(root.join("a/file"), 10_000));
        let other = fixture.root.with_file_name("other");
        fs::rename(&fixture.root, &other).unwrap();
        fs::create_dir(&fixture.root).unwrap();
        let scan = fixture.scan();
        assert!(!scan.from_cache);
        assert_eq!(scan.tree.files(NodeId::ROOT), 0);
        scan.snapshot.unwrap().save().unwrap();

        fs::remove_dir(&fixture.root).unwrap();
        fs::rename(&other, &fixture.root).unwrap();
        assert_eq!(fixture.scan().tree.files(NodeId::ROOT), 1);
    }

    #[test]
    fn follows_changes() {
        let fixture = Fixture::new(|root| {
            for name in ["same/a/b", "grow", "gone/deep/er", "moved/in/side", "Ünï/cödé"] {
                write(root.join(name).join("file"), 10_000);
            }
            // Decomposed, unlike the names above.
            write(root.join("u\u{308}/x/file"), 10_000);
        });
        let root = &fixture.root;
        fixture.check();

        write(root.join("grow/file"), 500_000);
        write(root.join("new/deep/er/file"), 20_000);
        write(root.join("Ünï/cödé/file"), 300_000);
        write(root.join("u\u{308}/x/file"), 400_000);
        fs::remove_dir_all(root.join("gone")).unwrap();
        fs::rename(root.join("moved"), root.join("same/a/renamed")).unwrap();
        fixture.check();

        // Ids have changed because of the removed folders.
        write(root.join("same/a/renamed/in/side/file"), 700_000);
        write(root.join("same/a/b/file"), 1);
        #[cfg(unix)]
        fs::set_permissions(root.join("grow/file"), fs::Permissions::from_mode(0o755)).unwrap();
        fixture.check();
    }

    #[test]
    fn notices_folders_that_trade_places() {
        let fixture = Fixture::new(|root| {
            write(root.join("a/sub/one"), 10_000);
            write(root.join("b/sub/two"), 200_000);
        });
        let root = &fixture.root;
        fs::rename(root.join("a"), root.join("c")).unwrap();
        fs::rename(root.join("b"), root.join("a")).unwrap();
        fs::rename(root.join("c"), root.join("b")).unwrap();
        write(root.join("a/sub/two"), 300_000);
        fixture.check();
    }

    /// On Windows, every link counts.
    #[cfg(unix)]
    #[test]
    fn counts_new_hard_links_to_known_files_once() {
        let fixture = Fixture::new(|root| {
            write(root.join("a/link"), 1_000_000);
            fs::create_dir(root.join("b")).unwrap();
        });
        let root = &fixture.root;
        fs::hard_link(root.join("a/link"), root.join("b/link")).unwrap();
        let tree = fixture.scan().tree;
        assert_eq!(tree.files(NodeId::ROOT), 2);
        assert!((1_000_000..1_100_000).contains(&tree.size(NodeId::ROOT)));
        write(root.join("b/link"), 2_000_000);
        assert!((2_000_000..2_100_000).contains(&fixture.scan().tree.size(NodeId::ROOT)));
        fs::remove_file(root.join("a/link")).unwrap();
        let tree = fixture.scan().tree;
        assert_eq!(tree.files(NodeId::ROOT), 1);
        assert!((2_000_000..2_100_000).contains(&tree.size(NodeId::ROOT)));
    }

    #[test]
    fn notices_large_files_growing_while_open() {
        use std::io::Write;
        let fixture = Fixture::new(|root| write(root.join("disk/image"), 70 << 20));
        let image = fixture.root.join("disk/image");
        let mut file = fs::OpenOptions::new().append(true).open(image).unwrap();
        file.write_all(&vec![1; 10 << 20]).unwrap();
        file.sync_all().unwrap();
        assert!(fixture.scan().tree.size(NodeId::ROOT) >= 80 << 20);

        // The journal still mentions the folder because it is new, so also check without it.
        let kept = cache::Kept::find(&fixture.cache.folder, &fixture.root).unwrap();
        let listings = kept.listings().unwrap();
        let parents = update::parents(&listings).unwrap();
        let folders = update::folders_with_large_files(&fixture.root, &listings, &parents);
        assert_eq!(folders.collect::<Vec<_>>(), [fixture.root.join("disk")]);
    }

    #[test]
    fn tries_unreadable_folders_again() {
        let fixture = Fixture::new(|root| {
            write(root.join("locked/file"), 10_000);
            lock(&root.join("locked"), true);
        });
        let locked = fixture.root.join("locked");
        assert_eq!(fixture.check().unreadable, std::slice::from_ref(&locked));
        lock(&locked, false);
        assert!(fixture.check().unreadable.is_empty());
    }

    #[test]
    fn samples_large_groups_of_unreadable_folders() {
        let fixture = Fixture::new(|root| {
            for index in 0..30 {
                write(root.join(format!("{index}/file")), 10_000);
                lock(&root.join(index.to_string()), true);
            }
        });
        let root = &fixture.root;
        assert_eq!(fixture.check().unreadable.len(), 30);
        let (retry, skipped) = update::split_unreadable(fixture.scan().unreadable);
        assert_eq!((retry.len(), skipped.len()), (0, 30));

        lock(&root.join("7"), false);
        lock(&root.join("9"), false);
        fs::remove_dir_all(root.join("9")).unwrap();
        assert_eq!(fixture.check().unreadable.len(), 28);

        let folders: Vec<_> = (0..30).map(|index| root.join(index.to_string())).collect();
        for folder in folders.iter().filter(|folder| folder.exists()) {
            lock(folder, false);
        }
        let (retry, skipped) = update::split_unreadable(folders);
        assert_eq!((retry.len(), skipped.len()), (30, 0));
    }

    #[test]
    fn ignores_damaged_files() {
        let fixture = Fixture::new(|root| {
            for index in 0..50 {
                write(root.join(format!("{index}/file")), 10);
            }
        });
        let file = fixture.cache.folder.join("0.scan");
        let intact = fs::read(&file).unwrap();
        for cut in [0, 3, 50, intact.len() - 1] {
            fs::write(&file, &intact[..cut]).unwrap();
            assert!(!fixture.scan().from_cache);
        }
        for position in (4..intact.len()).step_by(7) {
            let mut damaged = intact.clone();
            damaged[position] ^= 0x55;
            fs::write(&file, damaged).unwrap();
            // May or may not be noticed, but must not panic.
            let kept = cache::Kept::find(&fixture.cache.folder, &fixture.root);
            if let Some(listings) = kept.and_then(cache::Kept::listings)
                && update::parents(&listings).is_some()
            {
                Tree::build(fixture.root.clone(), update::merge(listings, Vec::new()));
            }
        }
    }

    #[test]
    fn keeps_a_limited_number_of_results() {
        let fixture = Fixture::new(|root| {
            for index in 0..5 {
                write(root.join(format!("{index}/file")), 10);
            }
        });
        let options = ScanOptions { cache: Some(fixture.cache.clone()), ..Default::default() };
        let run = |index: u32| {
            let root = fixture.root.join(index.to_string());
            scan(&root, &options, &Arc::default()).unwrap().unwrap()
        };
        for index in 0..5 {
            run(index).snapshot.unwrap().save().unwrap();
        }
        let files = fs::read_dir(&fixture.cache.folder).unwrap();
        let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
        assert_eq!(names.filter(|name| name.ends_with(".scan")).count(), 3);
        assert!(run(4).from_cache);
        assert!(!run(0).from_cache);
    }

    #[test]
    fn full_scans_and_quick_ones_leave_the_cache_alone() {
        let mut fixture = Fixture::new(|root| write(root.join("a/file"), 10));
        fixture.cache.reuse = false;
        let scan = fixture.scan();
        assert!(!scan.from_cache && scan.snapshot.is_some());
        fixture.cache.worthwhile = Duration::from_secs(3600);
        assert!(fixture.scan().snapshot.is_none());
    }
}
