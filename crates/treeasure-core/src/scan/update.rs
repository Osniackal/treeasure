//! Brings the result of an earlier scan up to date.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::io;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rayon::prelude::*;

use super::Folder;
use super::cache::Kept;
use super::journal::{self, Change, Position};
use crate::progress::Cancel;
use crate::tree::{Entry, EntryType, Listing};

/// The journal does not mention writes to a file until it is closed, which virtual machines and
/// databases may not do for days. Folders with files of at least this size are always read again,
/// because their growth is what matters. There are few of them, so this takes next to no time.
const LARGE_FILE: u64 = 64 << 20;

/// The least time to spend on the journal before giving up on it.
const MIN_BUDGET: Duration = Duration::from_millis(500);

/// Of folders next to each other that could not be read, only this many are tried before giving up on
/// the others. macOS takes 10 ms to refuse access to the data of an app, and there are hundreds.
const UNREADABLE_SAMPLE: usize = 4;

/// Groups of unreadable folders up to this size are tried completely, because access to some folders,
/// like those in the home folder, is granted one by one.
const SMALL_GROUP: usize = 16;

/// An earlier result, and what has to be read to bring it up to date.
pub struct Base {
    pub listings: Vec<Listing>,
    pub outdated: Vec<Folder>,
    /// Folders to assume are still unreadable.
    pub unreadable: Vec<PathBuf>,
    pub full_scan: Duration,
}

/// Loads the kept result for `root`. Returns `None` if there is none or if starting over is likely
/// to be faster.
pub fn prepare(folder: &Path, root: &Path, now: &Position, cancel: &Cancel) -> Option<Base> {
    let kept = Kept::find(folder, root)?;
    let full_scan = kept.header.full_scan;
    let since = kept.header.position.clone();
    let unreadable = kept.header.unreadable.clone();
    let budget = (full_scan / 2).max(MIN_BUDGET);
    if since.time_to_replay(now)? > budget {
        return None;
    }
    let (listings, changes) = rayon::join(
        || kept.listings(),
        || journal::changes_since(root, &since, folder, budget, cancel),
    );
    let (listings, mut changes) = (listings?, changes?);
    let parents = parents(&listings)?;
    // Being allowed to read a folder, by the settings of macOS, is not a change to the folder.
    let changed: HashSet<_> = changes.iter().map(|change| change.path.as_path()).collect();
    // Changed permissions are reported as a change to the parent.
    let (retry, unchanged) = unreadable
        .into_iter()
        .partition::<Vec<_>, _>(|path| path.ancestors().take(2).any(|path| changed.contains(path)));
    let (retry_too, unreadable) = split_unreadable(unchanged);
    changes.extend(retry.into_iter().chain(retry_too).map(Change::content));
    changes.extend(folders_with_large_files(root, &listings, &parents).map(Change::content));
    let outdated = outdated(root, &listings, &changes)?;
    Some(Base { listings, outdated, unreadable, full_scan })
}

/// Splits folders that could not be read into those to try again, and those that are most likely still
/// unreadable.
pub(super) fn split_unreadable(folders: Vec<PathBuf>) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut groups: HashMap<Option<PathBuf>, Vec<PathBuf>> = HashMap::new();
    for folder in folders {
        groups.entry(folder.parent().map(Path::to_owned)).or_default().push(folder);
    }
    let refused = |folder: &PathBuf| {
        let error = std::fs::read_dir(folder).err();
        error.is_some_and(|error| error.kind() == io::ErrorKind::PermissionDenied)
    };
    let (skip, retry): (Vec<_>, Vec<_>) = groups.into_par_iter().partition(|(_, group)| {
        // Spread out, as neighbours by name may belong to the same app.
        let sample = group.iter().step_by(group.len().div_ceil(UNREADABLE_SAMPLE));
        group.len() > SMALL_GROUP && sample.collect::<Vec<_>>().into_par_iter().all(refused)
    });
    let folders = |groups: Vec<(_, Vec<PathBuf>)>| groups.into_iter().flat_map(|(_, group)| group);
    let still_there = folders(skip).filter(|folder| folder.symlink_metadata().is_ok());
    (folders(retry).collect(), still_there.collect())
}

pub(super) fn folders_with_large_files(
    root: &Path,
    listings: &[Listing],
    parents: &[(u32, u32)],
) -> impl Iterator<Item = PathBuf> {
    let is_large = |entry: &Entry| entry.entry_type == EntryType::File && entry.size >= LARGE_FILE;
    listings
        .iter()
        .filter(move |listing| listing.entries.iter().any(is_large))
        .map(move |listing| path_of(root, listings, parents, listing.id))
}

/// Finds the listing and entry that each listing belongs to. Returns `None` if the listings do not
/// form a tree, so that a damaged file cannot do any harm.
pub(super) fn parents(listings: &[Listing]) -> Option<Vec<(u32, u32)>> {
    const NONE: (u32, u32) = (u32::MAX, u32::MAX);
    let mut parents = vec![NONE; listings.len()];
    for (index, listing) in listings.iter().enumerate() {
        if listing.id as usize != index || (index > 0 && parents[index] == NONE) {
            return None;
        }
        for (position, entry) in listing.entries.iter().enumerate() {
            listing.name(entry)?;
            if let Some(child) = entry.listing {
                let parent = parents.get_mut(child as usize)?;
                if child <= listing.id || *parent != NONE {
                    return None;
                }
                *parent = (listing.id, position as u32);
            }
        }
    }
    (!listings.is_empty()).then_some(parents)
}

fn path_of(root: &Path, listings: &[Listing], parents: &[(u32, u32)], mut id: u32) -> PathBuf {
    let mut names = Vec::new();
    while id != 0 {
        let (parent, entry) = parents[id as usize];
        let parent_listing = &listings[parent as usize];
        names.extend(parent_listing.name(&parent_listing.entries[entry as usize]));
        id = parent;
    }
    let mut path = root.to_owned();
    path.extend(names.into_iter().rev());
    path
}

/// Changed folders by the parts of their paths.
#[derive(Default)]
struct Changed<'a> {
    content: bool,
    everything_below: bool,
    children: HashMap<&'a OsStr, Changed<'a>>,
}

/// Looks up the changed folders. Those that are not found are new, in which case their parents have
/// changed too, or gone. Returns `None` if everything has to be read.
fn outdated(root: &Path, listings: &[Listing], changes: &[Change]) -> Option<Vec<Folder>> {
    let mut changed = Changed::default();
    for change in changes {
        let Ok(path) = change.path.strip_prefix(root) else {
            if change.everything_below && root.starts_with(&change.path) {
                return None;
            }
            continue;
        };
        let node =
            path.iter().fold(&mut changed, |node, name| node.children.entry(name).or_default());
        node.content = true;
        node.everything_below |= change.everything_below;
    }
    if changed.everything_below {
        return None;
    }

    let mut folders = Vec::new();
    let mut pending = vec![(0, root.to_owned(), &changed)];
    while let Some((id, path, changed)) = pending.pop() {
        if !changed.everything_below && !changed.children.is_empty() {
            let listing = &listings[id as usize];
            for entry in &listing.entries {
                if let Some(child) = entry.listing
                    && let Some(name) = listing.name(entry)
                    && let Some(changed) = changed.children.get(OsStr::new(name))
                {
                    pending.push((child, path.join(name), changed));
                }
            }
        }
        if changed.content {
            folders.push(Folder { id, path, keep_subfolders: !changed.everything_below });
        }
    }
    Some(folders)
}

/// Puts listings that were just read in place of known ones, and drops those of folders that are
/// gone. The result is sorted by id, without gaps.
pub fn merge(known: Vec<Listing>, mut read: Vec<Listing>) -> Vec<Listing> {
    read.par_sort_unstable_by_key(|listing| listing.id);
    if known.is_empty() {
        return read;
    }
    let mut listings = known;
    refresh_hard_links(&mut listings, &read);
    let known_len = listings.len();
    for listing in read {
        let id = listing.id as usize;
        if id < known_len {
            listings[id] = listing;
        } else {
            listings.push(listing);
        }
    }

    // Parents have smaller ids, so one pass finds everything that still belongs to the root.
    let mut present = vec![false; listings.len()];
    present[0] = true;
    for (index, listing) in listings.iter().enumerate() {
        if present[index] {
            let children = listing.entries.iter().filter_map(|entry| entry.listing);
            children.for_each(|child| present[child as usize] = true);
        }
    }
    let mut next = 0;
    let new_ids: Vec<u32> = present
        .iter()
        .map(|present| {
            let id = next;
            next += u32::from(*present);
            id
        })
        .collect();
    if next as usize == listings.len() {
        return listings;
    }
    listings.retain(|listing| present[listing.id as usize]);
    listings.par_iter_mut().for_each(|listing| {
        listing.id = new_ids[listing.id as usize];
        for child in listing.entries.iter_mut().filter_map(|entry| entry.listing.as_mut()) {
            *child = new_ids[*child as usize];
        }
    });
    listings
}

/// Applies what was read about files to their other names. The journal only mentions the folder that
/// a hard link was created or written through.
fn refresh_hard_links(known: &mut [Listing], read: &[Listing]) {
    let files: HashMap<(u8, NonZeroU64), u64> = read
        .iter()
        .flat_map(|listing| listing.entries.iter().map(|entry| (listing.volume, entry)))
        .filter(|(_, entry)| entry.hard_linked)
        .filter_map(|(volume, entry)| Some(((volume, entry.inode?), entry.size)))
        .collect();
    if files.is_empty() {
        return;
    }
    known.par_iter_mut().for_each(|listing| {
        for entry in &mut listing.entries {
            if let Some(inode) = entry.inode
                && let Some(size) = files.get(&(listing.volume, inode))
            {
                entry.hard_linked = true;
                entry.size = *size;
            }
        }
    });
}
