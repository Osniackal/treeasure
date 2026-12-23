//! Reads folders with `getattrlistbulk(2)`, which returns names and metadata together.

use std::fs::{File, OpenOptions};
use std::io;
use std::num::NonZeroU64;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

use super::{RawEntry, RawListing};
use crate::tree::EntryType;

/// In `u64`s, to give the buffer the alignment the kernel asks for.
const BUFFER_LEN: usize = 128 * 1024 / 8;

// From <sys/attr.h>.
const ATTR_CMN_ERROR: u32 = 0x2000_0000;
const ATTR_FILE_ALLOCSIZE: u32 = 0x0000_0004;
const VDIR: u32 = 2;

pub fn read(path: &Path, devices: &[u64], buffer: &mut Vec<u64>) -> io::Result<RawListing> {
    let dir = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)?;
    let mut listing = RawListing::default();
    let Some(volume) = super::volume(devices, dir.metadata()?.dev()) else {
        return Ok(listing);
    };
    listing.volume = volume;
    buffer.resize(BUFFER_LEN, 0);
    loop {
        let count = fill(&dir, buffer)?;
        if count == 0 {
            return Ok(listing);
        }
        // SAFETY: any initialised u64 is also eight initialised bytes.
        let bytes = unsafe {
            std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), size_of_val(&buffer[..]))
        };
        parse(bytes, count, &mut listing).ok_or(io::ErrorKind::InvalidData)?;
    }
}

/// Has the kernel write the next batch of entries, and returns how many there are.
fn fill(dir: &File, buffer: &mut [u64]) -> io::Result<usize> {
    let mut attributes = libc::attrlist {
        bitmapcount: libc::ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: libc::ATTR_CMN_RETURNED_ATTRS
            | libc::ATTR_CMN_NAME
            | ATTR_CMN_ERROR
            | libc::ATTR_CMN_OBJTYPE
            | libc::ATTR_CMN_MODTIME
            | libc::ATTR_CMN_ACCESSMASK
            | libc::ATTR_CMN_FILEID,
        volattr: 0,
        dirattr: 0,
        fileattr: libc::ATTR_FILE_LINKCOUNT | ATTR_FILE_ALLOCSIZE,
        forkattr: 0,
    };
    loop {
        // SAFETY: both pointers are valid for the duration of the call, and the size passed is
        // that of the buffer.
        let count = unsafe {
            libc::getattrlistbulk(
                dir.as_raw_fd(),
                (&raw mut attributes).cast(),
                buffer.as_mut_ptr().cast(),
                size_of_val(buffer),
                0,
            )
        };
        if count >= 0 {
            return Ok(count as usize);
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

/// Reads consecutive fields of one packed record.
struct Fields<'a> {
    record: &'a [u8],
    position: usize,
}

impl Fields<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let bytes = self.record.get(self.position..self.position + N)?;
        self.position += N;
        bytes.try_into().ok()
    }

    fn u32(&mut self) -> Option<u32> {
        self.take().map(u32::from_ne_bytes)
    }

    fn u64(&mut self) -> Option<u64> {
        self.take().map(u64::from_ne_bytes)
    }
}

/// Appends `count` packed records to `listing`. Returns `None` if they are malformed.
///
/// A record holds its length, the set of attributes that are present, and then those attributes:
/// first the error, then the others by ascending bit value.
fn parse(mut bytes: &[u8], count: usize, listing: &mut RawListing) -> Option<()> {
    for _ in 0..count {
        let length = u32::from_ne_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
        let mut fields = Fields { record: bytes.get(..length)?, position: 4 };
        bytes = &bytes[length..];

        let common = fields.u32()?;
        let _volume = fields.u32()?;
        let _dir = fields.u32()?;
        let file = fields.u32()?;
        let _fork = fields.u32()?;

        if common & ATTR_CMN_ERROR != 0 && fields.u32()? != 0 {
            continue;
        }
        if common & libc::ATTR_CMN_NAME == 0 {
            continue;
        }
        let name_base = fields.position;
        let name_start = name_base.checked_add_signed(fields.u32()? as i32 as isize)?;
        let name_len = fields.u32()? as usize;
        // The length includes the terminating NUL.
        let name = fields.record.get(name_start..(name_start + name_len).checked_sub(1)?)?;

        let has = |set: u32, attribute: u32| set & attribute != 0;
        let object_type = if has(common, libc::ATTR_CMN_OBJTYPE) { fields.u32()? } else { 0 };
        let modified = if has(common, libc::ATTR_CMN_MODTIME) {
            let seconds = fields.u64()? as i64;
            let _nanoseconds = fields.u64()?;
            u32::try_from(seconds).unwrap_or(0)
        } else {
            0
        };
        let mode = if has(common, libc::ATTR_CMN_ACCESSMASK) { fields.u32()? } else { 0 };
        let inode = if has(common, libc::ATTR_CMN_FILEID) { fields.u64()? } else { 0 };
        let links = if has(file, libc::ATTR_FILE_LINKCOUNT) { fields.u32()? } else { 1 };
        let size = if has(file, ATTR_FILE_ALLOCSIZE) { fields.u64()? } else { 0 };

        let name = listing.push_name(&String::from_utf8_lossy(name));
        let is_dir = object_type == VDIR;
        listing.entries.push(RawEntry {
            name,
            size,
            modified,
            entry_type: if is_dir { EntryType::Dir } else { EntryType::File },
            executable: mode & 0o111 != 0,
            inode: NonZeroU64::new(inode),
            hard_linked: !is_dir && links > 1,
        });
    }
    Some(())
}
