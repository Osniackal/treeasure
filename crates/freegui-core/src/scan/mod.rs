//! Parallel folder scanning.

#[cfg(target_os = "macos")]
mod bulk;
mod portable;

use std::collections::HashSet;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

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
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            #[cfg(target_os = "macos")]
            backend: Backend::Bulk,
            #[cfg(not(target_os = "macos"))]
            backend: Backend::Portable,
            threads: std::thread::available_parallelism().map_or(4, |threads| threads.get()),
        }
    }
}

pub struct Scan {
    pub tree: Tree,
    /// Folders that could not be read, usually for lack of permission.
    pub unreadable: Vec<PathBuf>,
}

/// Raw content of a folder, as produced by a backend.
#[derive(Default)]
struct RawListing {
    device: u64,
    names: String,
    entries: Vec<RawEntry>,
}

struct RawEntry {
    name: Range<u32>,
    size: u64,
    modified: u32,
    entry_type: EntryType,
    executable: bool,
    /// The inode, for files that have several names.
    hard_link: Option<u64>,
}

impl RawListing {
    fn push_name(&mut self, name: &str) -> Range<u32> {
        let start = self.names.len() as u32;
        self.names.push_str(name);
        start..self.names.len() as u32
    }
}

/// A hard linked file found during the scan, by position of its entry.
struct HardLink {
    listing: u32,
    entry: u32,
    file: (u64, u64),
}

/// State owned by one worker thread, merged once the scan is over.
#[derive(Default)]
struct Worker {
    buffer: Vec<u64>,
    listings: Vec<Listing>,
    hard_links: Vec<HardLink>,
    unreadable: Vec<PathBuf>,
}

struct Scanner {
    backend: Backend,
    devices: Vec<u64>,
    skip: Option<PathBuf>,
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
    let scanner = Scanner {
        backend: options.backend,
        devices,
        skip,
        next_id: AtomicU32::new(1),
        workers: (0..threads).map(|_| Mutex::default()).collect(),
        progress: progress.clone(),
    };
    pool.scope(|scope| scanner.visit(scope, 0, root.clone(), Weight::WHOLE));
    if progress.cancel.is_cancelled() {
        return Ok(None);
    }

    let mut listings = Vec::with_capacity(scanner.next_id.load(Relaxed) as usize);
    let mut hard_links = Vec::new();
    let mut unreadable = Vec::new();
    for worker in scanner.workers {
        let worker = worker.into_inner().expect("no scan worker panicked");
        listings.extend(worker.listings);
        hard_links.extend(worker.hard_links);
        unreadable.extend(worker.unreadable);
    }
    unreadable.sort_unstable();
    listings.sort_unstable_by_key(|listing| listing.id);
    count_hard_links_once(&mut listings, hard_links);

    let tree = pool.install(|| Tree::build(root, listings));
    Ok(Some(Scan { tree, unreadable }))
}

impl Scanner {
    fn visit<'scope>(
        &'scope self,
        scope: &rayon::Scope<'scope>,
        id: u32,
        path: PathBuf,
        weight: Weight,
    ) {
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

        let mut files = 0;
        let mut bytes = 0;
        let mut subdirs = Vec::new();
        let mut entries = Vec::with_capacity(raw.entries.len());
        for (position, entry) in raw.entries.into_iter().enumerate() {
            let mut listing = None;
            if entry.entry_type == EntryType::Dir {
                let child =
                    path.join(&raw.names[entry.name.start as usize..entry.name.end as usize]);
                if self.skip.as_ref() != Some(&child) {
                    // Allocated here, after this folder got its own id: parents have smaller ids.
                    let child_id = self.next_id.fetch_add(1, Relaxed);
                    listing = Some(child_id);
                    subdirs.push((child_id, child));
                }
            } else {
                files += 1;
                bytes += entry.size;
            }
            if let Some(inode) = entry.hard_link {
                worker.hard_links.push(HardLink {
                    listing: id,
                    entry: position as u32,
                    file: (raw.device, inode),
                });
            }
            entries.push(Entry {
                name: entry.name,
                size: entry.size,
                modified: entry.modified,
                entry_type: entry.entry_type,
                executable: entry.executable,
                listing,
            });
        }
        worker.listings.push(Listing { id, names: raw.names, entries });
        drop(worker);

        let (own_weight, child_weight) = weight.split(subdirs.len());
        self.progress.add_folder(files, bytes, own_weight);
        for (child_id, child) in subdirs {
            scope.spawn(move |scope| self.visit(scope, child_id, child, child_weight));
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

/// Keeps the size of only one name per file. `listings` must be sorted by id, without gaps.
fn count_hard_links_once(listings: &mut [Listing], mut hard_links: Vec<HardLink>) {
    hard_links.sort_unstable_by_key(|link| (link.listing, link.entry));
    let mut seen = HashSet::new();
    for link in hard_links {
        if !seen.insert(link.file) {
            listings[link.listing as usize].entries[link.entry as usize].size = 0;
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
