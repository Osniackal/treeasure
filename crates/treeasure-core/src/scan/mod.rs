//! Parallel folder scanning.
//!
//! With a [`Cache`], a scan starts from the result of the previous one and only reads folders that
//! the file system's journal lists as changed since.

#[cfg(target_os = "macos")]
mod bulk;
mod cache;
mod journal;
mod portable;
mod update;

use std::collections::{HashMap, HashSet};
use std::io;
use std::num::NonZeroU64;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub use cache::Snapshot;

use crate::progress::{ScanProgress, Weight};
use crate::tree::{Entry, EntryType, Listing, Tree};

/// How folders are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    /// `getattrlistbulk`: names and metadata of many entries per system call.
    #[cfg(target_os = "macos")]
    Bulk,
    /// The standard library: one additional system call per entry.
    Portable,
}

#[derive(Clone, Debug)]
pub struct ScanOptions {
    pub backend: Backend,
    pub threads: usize,
    pub cache: Option<Cache>,
}

/// Where results are kept to speed up later scans of the same folder.
#[derive(Clone, Debug)]
pub struct Cache {
    pub folder: PathBuf,
    /// Whether to start from a kept result, rather than only replace it.
    pub reuse: bool,
    /// Results of scans that were faster than this are not kept.
    pub worthwhile: Duration,
}

impl Cache {
    pub fn of_user(home: &Path) -> Self {
        Self {
            folder: home.join("Library/Caches/Treeasure"),
            reuse: true,
            worthwhile: Duration::from_secs(1),
        }
    }
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            #[cfg(target_os = "macos")]
            backend: Backend::Bulk,
            #[cfg(not(target_os = "macos"))]
            backend: Backend::Portable,
            threads: std::thread::available_parallelism().map_or(4, |threads| threads.get()),
            cache: None,
        }
    }
}

pub struct Scan {
    pub tree: Tree,
    /// Folders that could not be read, usually for lack of permission.
    pub unreadable: Vec<PathBuf>,
    /// To be saved for the next scan, if there is a cache and this scan is worth keeping.
    pub snapshot: Option<Snapshot>,
    /// Whether this scan started from a kept result.
    pub from_cache: bool,
}

/// Raw content of a folder, as produced by a backend.
#[derive(Default)]
struct RawListing {
    volume: u8,
    names: String,
    entries: Vec<RawEntry>,
}

struct RawEntry {
    name: Range<u32>,
    size: u64,
    modified: u32,
    entry_type: EntryType,
    executable: bool,
    inode: Option<NonZeroU64>,
    hard_linked: bool,
}

impl RawListing {
    fn push_name(&mut self, name: &str) -> Range<u32> {
        let start = self.names.len() as u32;
        self.names.push_str(name);
        start..self.names.len() as u32
    }
}

/// A folder to read.
struct Folder {
    /// Of its listing.
    id: u32,
    path: PathBuf,
    /// Whether its subfolders keep their listings from the cache, unless they are new.
    keep_subfolders: bool,
}

/// State owned by one worker thread, merged once the scan is over.
#[derive(Default)]
struct Worker {
    buffer: Vec<u64>,
    listings: Vec<Listing>,
    unreadable: Vec<PathBuf>,
}

struct Scanner {
    backend: Backend,
    devices: Vec<u64>,
    skip: Option<PathBuf>,
    /// Listings from the cache, by id.
    known: Vec<Listing>,
    next_id: AtomicU32,
    workers: Vec<Mutex<Worker>>,
    progress: Arc<ScanProgress>,
}

/// Measures everything below `root`, without following symlinks or entering other volumes.
///
/// Sizes are the space allocated on disk, and files with several hard links count once. Returns
/// `Ok(None)` if the scan was cancelled through `progress`.
pub fn scan(
    root: &Path,
    options: &ScanOptions,
    progress: &Arc<ScanProgress>,
) -> io::Result<Option<Scan>> {
    let root = root.canonicalize()?;
    // Report an unreadable root as an error instead of as an empty result.
    std::fs::read_dir(&root)?;

    let threads = options.threads.max(1);
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .thread_name(|index| format!("scan-{index}"))
        .start_handler(|_| prevent_downloads())
        .build()
        .map_err(io::Error::other)?;

    let (devices, skip) = volume_scope(&root)?;
    // Taken before reading anything, so that the next scan sees all changes made during this one.
    let position = options.cache.as_ref().and_then(|_| journal::Position::now(&devices));
    let base = match (&options.cache, &position) {
        (Some(cache), Some(position)) if cache.reuse => {
            pool.install(|| update::prepare(&cache.folder, &root, position, &progress.cancel))
        }
        _ => None,
    };
    let from_cache = base.is_some();
    let (known, folders, mut unreadable, full_scan) = match base {
        Some(base) => (base.listings, base.outdated, base.unreadable, Some(base.full_scan)),
        None => {
            let folder = Folder { id: 0, path: root.clone(), keep_subfolders: false };
            (Vec::new(), vec![folder], Vec::new(), None)
        }
    };

    let scanner = Scanner {
        backend: options.backend,
        devices,
        skip,
        next_id: AtomicU32::new(known.len().max(1) as u32),
        known,
        workers: (0..threads).map(|_| Mutex::default()).collect(),
        progress: progress.clone(),
    };
    let started = Instant::now();
    let (rest, weight) = Weight::WHOLE.divide(folders.len());
    progress.add_folder(0, 0, rest);
    pool.scope(|scope| {
        for folder in folders {
            let scanner = &scanner;
            scope.spawn(move |scope| scanner.visit(scope, folder, weight));
        }
    });
    if progress.cancel.is_cancelled() {
        return Ok(None);
    }
    let full_scan = full_scan.unwrap_or_else(|| started.elapsed());

    let mut read = Vec::new();
    for worker in scanner.workers {
        let worker = worker.into_inner().expect("no scan worker panicked");
        read.extend(worker.listings);
        unreadable.extend(worker.unreadable);
    }
    unreadable.sort_unstable();
    unreadable.dedup();
    let (snapshot, tree) = pool.install(|| {
        let mut listings = update::merge(scanner.known, read);
        let snapshot = match (&options.cache, position) {
            (Some(cache), Some(position)) if full_scan >= cache.worthwhile => {
                Snapshot::new(&cache.folder, &root, position, full_scan, &unreadable, &listings)
            }
            _ => None,
        };
        count_hard_links_once(&mut listings);
        (snapshot, Tree::build(root, listings))
    });
    Ok(Some(Scan { tree, unreadable, snapshot, from_cache }))
}

impl Scanner {
    fn visit<'scope>(&'scope self, scope: &rayon::Scope<'scope>, folder: Folder, weight: Weight) {
        let Folder { id, path, keep_subfolders } = folder;
        if self.progress.cancel.is_cancelled() {
            return;
        }
        let index = rayon::current_thread_index().expect("visits run inside the scan pool");
        // Each worker only locks its own slot, so this never waits.
        let mut worker = self.workers[index].lock().expect("no scan worker panicked");

        let raw = self.read(&path, &mut worker.buffer).unwrap_or_else(|error| {
            // A deadlock error stands for a folder whose content is only in the cloud.
            if !matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::Deadlock) {
                worker.unreadable.push(path.clone());
            }
            RawListing::default()
        });

        // Only the same folder at the same path can keep its listing: changes are found by path, so
        // those to a folder that was renamed may have been read from the one that took its place.
        let known: HashMap<_, _> = if keep_subfolders {
            let listing = &self.known[id as usize];
            let entries = listing.entries.iter();
            entries
                .filter_map(|entry| Some(((listing.name(entry)?, entry.inode?), entry.listing?)))
                .collect()
        } else {
            HashMap::new()
        };

        let mut files = 0;
        let mut bytes = 0;
        let mut subdirs = Vec::new();
        let mut entries = Vec::with_capacity(raw.entries.len());
        for entry in raw.entries {
            let mut listing = None;
            if entry.entry_type == EntryType::Dir {
                let name = &raw.names[entry.name.start as usize..entry.name.end as usize];
                let child = path.join(name);
                let known = entry.inode.and_then(|inode| known.get(&(name, inode)));
                if known.is_some() {
                    listing = known.copied();
                } else if self.skip.as_ref() != Some(&child) {
                    // Allocated here, after this folder got its own id: parents have smaller ids.
                    let child_id = self.next_id.fetch_add(1, Relaxed);
                    listing = Some(child_id);
                    subdirs.push((child_id, child));
                }
            } else {
                files += 1;
                bytes += entry.size;
            }
            entries.push(Entry {
                name: entry.name,
                size: entry.size,
                modified: entry.modified,
                entry_type: entry.entry_type,
                executable: entry.executable,
                inode: entry.inode,
                hard_linked: entry.hard_linked,
                listing,
            });
        }
        worker.listings.push(Listing { id, volume: raw.volume, names: raw.names, entries });
        drop(worker);

        let (own_weight, child_weight) = weight.split(subdirs.len());
        self.progress.add_folder(files, bytes, own_weight);
        for (id, path) in subdirs {
            let folder = Folder { id, path, keep_subfolders: false };
            scope.spawn(move |scope| self.visit(scope, folder, child_weight));
        }
    }

    fn read(&self, path: &Path, buffer: &mut Vec<u64>) -> io::Result<RawListing> {
        match self.backend {
            #[cfg(target_os = "macos")]
            Backend::Bulk => bulk::read(path, &self.devices, buffer),
            Backend::Portable => {
                let _ = buffer;
                portable::read(path, &self.devices)
            }
        }
    }
}

/// Decides which devices belong to the scan and which folder to leave out.
///
/// The macOS startup disk is two volumes: a read-only system volume at `/`, and a data volume at
/// `/System/Volumes/Data` whose folders also appear below `/` (`/Users`, `/Applications`, ...). A
/// scan of `/` has to cover both but must not count the data volume a second time.
fn volume_scope(root: &Path) -> io::Result<(Vec<u64>, Option<PathBuf>)> {
    let mut devices = vec![portable::device(root)?];
    let mut skip = None;
    let data = Path::new("/System/Volumes/Data");
    if cfg!(target_os = "macos")
        && root == Path::new("/")
        && let Ok(device) = portable::device(data)
    {
        devices.push(device);
        skip = Some(data.to_owned());
    }
    Ok((devices, skip))
}

/// Position of a device among those of the scan, or `None` if it is not part of it.
fn volume(devices: &[u64], device: u64) -> Option<u8> {
    devices.iter().position(|other| *other == device).map(|index| index as u8)
}

/// Keeps the size of only one name per file: the first by listing id.
fn count_hard_links_once(listings: &mut [Listing]) {
    let mut seen = HashSet::new();
    for listing in listings {
        for entry in &mut listing.entries {
            if entry.hard_linked
                && let Some(inode) = entry.inode
                && !seen.insert((listing.volume, inode))
            {
                entry.size = 0;
            }
        }
    }
}

/// Stops the calling thread from downloading cloud files (iCloud Drive, Dropbox, ...) merely by
/// listing the folders they are in.
fn prevent_downloads() {
    #[cfg(target_os = "macos")]
    {
        // From <sys/resource.h>; not exposed by the libc crate.
        const IOPOL_TYPE_VFS_MATERIALIZE_DATALESS_FILES: libc::c_int = 3;
        const IOPOL_SCOPE_THREAD: libc::c_int = 1;
        const IOPOL_MATERIALIZE_DATALESS_FILES_OFF: libc::c_int = 1;
        unsafe extern "C" {
            fn setiopolicy_np(
                iotype: libc::c_int,
                scope: libc::c_int,
                policy: libc::c_int,
            ) -> libc::c_int;
        }
        // SAFETY: takes plain integers and only affects the calling thread.
        unsafe {
            setiopolicy_np(
                IOPOL_TYPE_VFS_MATERIALIZE_DATALESS_FILES,
                IOPOL_SCOPE_THREAD,
                IOPOL_MATERIALIZE_DATALESS_FILES_OFF,
            );
        }
    }
}

#[cfg(test)]
mod tests;
