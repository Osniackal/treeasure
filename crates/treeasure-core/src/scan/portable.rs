//! Reads folders with the standard library.

use std::io;
use std::num::NonZeroU64;
use std::path::Path;

use super::{RawEntry, RawListing};
use crate::tree::EntryType;

#[cfg(unix)]
pub fn device(path: &Path) -> io::Result<u64> {
    use std::os::unix::fs::MetadataExt;
    Ok(std::fs::symlink_metadata(path)?.dev())
}

#[cfg(not(unix))]
pub fn device(_path: &Path) -> io::Result<u64> {
    Ok(0)
}

pub fn read(path: &Path, devices: &[u64]) -> io::Result<RawListing> {
    let mut listing = RawListing::default();
    let Some(volume) = super::volume(devices, device(path)?) else {
        return Ok(listing);
    };
    listing.volume = volume;
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        // The entry may be gone by now, which is no reason to give up on the folder.
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let is_dir = metadata.is_dir();
        let name = listing.push_name(&entry.file_name().to_string_lossy());
        listing.entries.push(RawEntry {
            name,
            size: if is_dir { 0 } else { allocated(&metadata) },
            modified: modified(&metadata),
            entry_type: if is_dir { EntryType::Dir } else { EntryType::File },
            executable: !is_dir && executable(&metadata),
            inode: inode(&metadata),
            hard_linked: !is_dir && hard_linked(&metadata),
        });
    }
    Ok(listing)
}

fn modified(metadata: &std::fs::Metadata) -> u32 {
    let modified = metadata.modified().ok();
    modified
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |age| age.as_secs() as u32)
}

#[cfg(unix)]
fn allocated(metadata: &std::fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::blocks(metadata) * 512
}

#[cfg(not(unix))]
fn allocated(metadata: &std::fs::Metadata) -> u64 {
    metadata.len()
}

#[cfg(unix)]
fn executable(metadata: &std::fs::Metadata) -> bool {
    std::os::unix::fs::MetadataExt::mode(metadata) & 0o111 != 0
}

#[cfg(not(unix))]
fn executable(_metadata: &std::fs::Metadata) -> bool {
    false
}

#[cfg(unix)]
fn inode(metadata: &std::fs::Metadata) -> Option<NonZeroU64> {
    NonZeroU64::new(std::os::unix::fs::MetadataExt::ino(metadata))
}

#[cfg(unix)]
fn hard_linked(metadata: &std::fs::Metadata) -> bool {
    std::os::unix::fs::MetadataExt::nlink(metadata) > 1
}

#[cfg(not(unix))]
fn hard_linked(_metadata: &std::fs::Metadata) -> bool {
    false
}

#[cfg(not(unix))]
fn inode(_metadata: &std::fs::Metadata) -> Option<NonZeroU64> {
    None
}
