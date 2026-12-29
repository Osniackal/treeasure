//! Reads folders with `GetFileInformationByHandleEx`, which returns many entries per system call.
//!
//! Unlike the standard library, it also tells the allocated size and the id of each file.

use std::fs::{File, OpenOptions};
use std::io;
use std::mem::offset_of;
use std::num::NonZeroU64;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;

use windows_sys::Win32::Foundation::{
    ERROR_CALL_NOT_IMPLEMENTED, ERROR_INVALID_FUNCTION, ERROR_INVALID_LEVEL,
    ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES, ERROR_NOT_SUPPORTED,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_ID_BOTH_DIR_INFO, FILE_LIST_DIRECTORY, FileIdBothDirectoryInfo,
    GetFileInformationByHandleEx,
};

use super::{RawEntry, RawListing, portable};
use crate::paths;
use crate::tree::EntryType;

/// In 64 bit units, which gives the entries their alignment.
const BUFFER_LEN: usize = 64 * 1024 / 8;

/// Set in the tags of reparse points that stand for another file or folder, like symlinks and
/// junctions. Others, such as those of OneDrive, are the actual file.
const NAME_SURROGATE: u32 = 0x2000_0000;

/// Seconds between 1601, when Windows starts to count, and 1970.
const EPOCH_OFFSET: i64 = 11_644_473_600;

pub fn read(path: &Path, devices: &[u64], buffer: &mut Vec<u64>) -> io::Result<RawListing> {
    let folder = OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(paths::verbatim(path))?;
    let mut listing = RawListing::default();
    buffer.resize(BUFFER_LEN, 0);
    loop {
        match fill(&folder, buffer) {
            Ok(()) => parse(buffer, &mut listing),
            Err(error) => {
                return match error.raw_os_error().unwrap_or_default() as u32 {
                    ERROR_NO_MORE_FILES => Ok(listing),
                    // Some file systems and servers do not have ids.
                    ERROR_CALL_NOT_IMPLEMENTED
                    | ERROR_INVALID_FUNCTION
                    | ERROR_INVALID_LEVEL
                    | ERROR_INVALID_PARAMETER
                    | ERROR_NOT_SUPPORTED => portable::read(path, devices),
                    _ => Err(error),
                };
            }
        }
    }
}

/// Gets the next entries of the folder.
fn fill(folder: &File, buffer: &mut [u64]) -> io::Result<()> {
    // SAFETY: the handle is open, and the size is that of the buffer.
    let filled = unsafe {
        GetFileInformationByHandleEx(
            folder.as_raw_handle(),
            FileIdBothDirectoryInfo,
            buffer.as_mut_ptr().cast(),
            size_of_val(buffer) as u32,
        )
    };
    if filled == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

fn parse(buffer: &[u64], listing: &mut RawListing) {
    const NAME: usize = offset_of!(FILE_ID_BOTH_DIR_INFO, FileName);
    let len = size_of_val(buffer);
    let mut offset = 0;
    loop {
        assert!(offset % 8 == 0 && offset + size_of::<FILE_ID_BOTH_DIR_INFO>() <= len);
        // SAFETY: checked to be aligned and inside of the buffer, and any bits are valid.
        let info =
            unsafe { &*buffer.as_ptr().cast::<u8>().add(offset).cast::<FILE_ID_BOTH_DIR_INFO>() };
        let name_len = info.FileNameLength as usize;
        assert!(offset + NAME + name_len <= len);
        // SAFETY: checked to be inside of the buffer. Names are aligned to 2 bytes.
        let name = unsafe {
            let start = buffer.as_ptr().cast::<u8>().add(offset + NAME);
            std::slice::from_raw_parts(start.cast::<u16>(), name_len / 2)
        };
        const DOT: u16 = b'.' as u16;
        if !matches!(name, [DOT] | [DOT, DOT]) {
            let name = listing.push_name(&String::from_utf16_lossy(name));
            listing.entries.push(entry(info, name));
        }
        if info.NextEntryOffset == 0 {
            return;
        }
        offset += info.NextEntryOffset as usize;
    }
}

fn entry(info: &FILE_ID_BOTH_DIR_INFO, name: std::ops::Range<u32>) -> RawEntry {
    let has = |attribute| info.FileAttributes & attribute != 0;
    // The field for extended attributes holds the tag of reparse points.
    let is_link = has(FILE_ATTRIBUTE_REPARSE_POINT) && info.EaSize & NAME_SURROGATE != 0;
    let is_dir = has(FILE_ATTRIBUTE_DIRECTORY) && !is_link;
    let modified = info.LastWriteTime / 10_000_000 - EPOCH_OFFSET;
    RawEntry {
        name,
        size: if is_dir || is_link { 0 } else { info.AllocationSize.max(0) as u64 },
        modified: modified.clamp(0, u32::MAX.into()) as u32,
        entry_type: if is_dir { EntryType::Dir } else { EntryType::File },
        executable: false,
        inode: NonZeroU64::new(info.FileId as u64),
        // Finding out would take opening the file.
        hard_linked: false,
    }
}
