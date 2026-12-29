//! Results of scans, kept in files.
//!
//! A file holds the length of its header, the header, and then the listings in chunks that can be
//! decoded in parallel.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use super::journal::Position;
use crate::tree::Listing;

/// To be increased whenever the content of the files changes, including that of [`Listing`].
const FORMAT: u32 = 1;

/// How many results are kept. New ones overwrite the oldest, so nothing ever has to be deleted.
const SLOTS: usize = 3;

const LISTINGS_PER_CHUNK: usize = 16 * 1024;

#[derive(Serialize, Deserialize)]
pub(super) struct Header {
    format: u32,
    root: PathBuf,
    /// Everything up to here is part of the result.
    pub position: Position,
    /// How long it takes to scan without the cache.
    pub full_scan: Duration,
    pub unreadable: Vec<PathBuf>,
    chunks: Vec<u64>,
}

/// A kept result whose listings are still to be read.
pub(super) struct Kept {
    pub header: Header,
    file: File,
}

impl Kept {
    pub fn find(folder: &Path, root: &Path) -> Option<Kept> {
        (0..SLOTS)
            .filter_map(|slot| open(&slot_path(folder, slot)))
            .find(|kept| kept.header.root == root)
    }

    /// The listings, whose content has yet to be validated.
    pub fn listings(mut self) -> Option<Vec<Listing>> {
        let mut bytes = Vec::new();
        self.file.read_to_end(&mut bytes).ok()?;
        let mut rest = bytes.as_slice();
        let mut chunks = Vec::with_capacity(self.header.chunks.len());
        for len in self.header.chunks {
            let (chunk, tail) = rest.split_at_checked(usize::try_from(len).ok()?)?;
            chunks.push(chunk);
            rest = tail;
        }
        let decoded: Vec<Vec<Listing>> = chunks
            .into_par_iter()
            .map(|chunk| postcard::from_bytes(chunk).ok())
            .collect::<Option<_>>()?;
        Some(decoded.into_iter().flatten().collect())
    }
}

/// The encoded result of a scan.
pub struct Snapshot {
    folder: PathBuf,
    root: PathBuf,
    header: Vec<u8>,
    chunks: Vec<Vec<u8>>,
}

impl Snapshot {
    pub(super) fn new(
        folder: &Path,
        root: &Path,
        position: Position,
        full_scan: Duration,
        unreadable: &[PathBuf],
        listings: &[Listing],
    ) -> Option<Self> {
        let chunks: Vec<_> = listings
            .par_chunks(LISTINGS_PER_CHUNK)
            .map(|chunk| postcard::to_stdvec(chunk).ok())
            .collect::<Option<_>>()?;
        let header = Header {
            format: FORMAT,
            root: root.to_owned(),
            position,
            full_scan,
            unreadable: unreadable.to_vec(),
            chunks: chunks.iter().map(|chunk| chunk.len() as u64).collect(),
        };
        let header = postcard::to_stdvec(&header).ok()?;
        Some(Self { folder: folder.to_owned(), root: root.to_owned(), header, chunks })
    }

    /// Writes the file. It takes the place of an older one only once it is complete.
    pub fn save(&self) -> io::Result<()> {
        std::fs::create_dir_all(&self.folder)?;
        let mut file = tempfile::NamedTempFile::new_in(&self.folder)?;
        file.write_all(&(self.header.len() as u32).to_le_bytes())?;
        file.write_all(&self.header)?;
        for chunk in &self.chunks {
            file.write_all(chunk)?;
        }
        file.as_file().sync_all()?;
        file.persist(self.slot())?;
        Ok(())
    }

    /// The slot that already belongs to this root, or else an empty or the oldest one.
    fn slot(&self) -> PathBuf {
        let slots = (0..SLOTS).map(|slot| slot_path(&self.folder, slot));
        slots
            .min_by_key(|path| match open(path) {
                Some(kept) if kept.header.root == self.root => (0, SystemTime::UNIX_EPOCH),
                Some(kept) => {
                    let modified = kept.file.metadata().and_then(|metadata| metadata.modified());
                    (2, modified.unwrap_or(SystemTime::UNIX_EPOCH))
                }
                None => (1, SystemTime::UNIX_EPOCH),
            })
            .expect("there are slots")
    }
}

fn slot_path(folder: &Path, slot: usize) -> PathBuf {
    folder.join(format!("{slot}.scan"))
}

/// Reads the header of a file, which leaves the position at the first chunk.
fn open(path: &Path) -> Option<Kept> {
    let mut file = File::open(path).ok()?;
    let mut len = [0; 4];
    file.read_exact(&mut len).ok()?;
    let len = u64::from(u32::from_le_bytes(len));
    let mut header = Vec::new();
    (&mut file).take(len).read_to_end(&mut header).ok()?;
    // The format is the first field, and has to be checked before reading those after it.
    let (format, _) = postcard::take_from_bytes::<u32>(&header).ok()?;
    if format != FORMAT {
        return None;
    }
    Some(Kept { header: postcard::from_bytes(&header).ok()?, file })
}
