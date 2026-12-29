//! The change journal of NTFS. Entries appear in it immediately, and hold the id of the folder.
//!
//! Reading it normally takes an administrator. There is a variant for everyone, which leaves out names,
//! but those are not needed.

use std::collections::HashSet;
use std::ffi::{OsString, c_void};
use std::fs::{File, OpenOptions};
use std::io;
use std::mem::offset_of;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use rayon::prelude::*;
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_DESCRIPTOR,
    FILE_ID_DESCRIPTOR_0, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FileIdType, GetFileInformationByHandle, GetFinalPathNameByHandleW,
    OpenFileById,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    FSCTL_QUERY_USN_JOURNAL, FSCTL_READ_UNPRIVILEGED_USN_JOURNAL, READ_USN_JOURNAL_DATA_V1,
    USN_JOURNAL_DATA_V0, USN_REASON_FILE_CREATE, USN_REASON_RENAME_NEW_NAME, USN_RECORD_V2,
};

use super::Change;
use crate::paths;
use crate::progress::Cancel;

/// In 64 bit units, which gives the entries their alignment.
const BUFFER_LEN: usize = (1 << 20) / 8;

pub fn now(root: &Path, _devices: &[u64]) -> Option<(String, u64)> {
    let journal = query(&open(root).ok()?).ok()?;
    Some((format!("{:x}", journal.UsnJournalID), u64::try_from(journal.NextUsn).ok()?))
}

pub fn changes_since(
    root: &Path,
    since: u64,
    _scratch: &Path,
    budget: Duration,
    cancel: &Cancel,
) -> Option<Vec<Change>> {
    let deadline = Instant::now() + budget;
    let given_up = || cancel.is_cancelled() || Instant::now() > deadline;
    let volume = open(root).ok()?;
    // Whatever happens from here on is up to the next scan.
    let journal = query(&volume).ok()?;
    let mut next = i64::try_from(since).ok()?;
    // Old entries make room for new ones.
    if next < journal.FirstUsn {
        return None;
    }

    // If one of these is new at its place, the kept result belongs to a folder that was there before.
    let above: HashSet<u64> = root.ancestors().map(|path| id(path).ok()).collect::<Option<_>>()?;
    let mut folders = HashSet::new();
    let mut buffer = vec![0u64; BUFFER_LEN];
    while next < journal.NextUsn {
        if given_up() {
            return None;
        }
        let request = READ_USN_JOURNAL_DATA_V1 {
            StartUsn: next,
            ReasonMask: u32::MAX,
            UsnJournalID: journal.UsnJournalID,
            // Later versions have ids of 128 bits, which only ReFS needs.
            MinMajorVersion: 2,
            MaxMajorVersion: 2,
            ..Default::default()
        };
        let len =
            control(&volume, FSCTL_READ_UNPRIVILEGED_USN_JOURNAL, Some(&request), &mut buffer);
        // Fails if the entries were overwritten in the meantime.
        let len = len.ok()?;
        let following = *buffer.first().filter(|_| len >= 8)? as i64;
        for record in records(&buffer, len) {
            let moved = record.Reason & (USN_REASON_FILE_CREATE | USN_REASON_RENAME_NEW_NAME) != 0;
            if moved && above.contains(&record.FileReferenceNumber) {
                return None;
            }
            folders.insert(record.ParentFileReferenceNumber);
        }
        if following <= next {
            break;
        }
        next = following;
    }

    // Those that cannot be found are gone, which is a change to the folder they were in, or not
    // accessible, so the scan could not read them either.
    let folders: Vec<_> = folders.into_iter().collect();
    let paths: Vec<_> = folders
        .into_par_iter()
        .filter(|_| !given_up())
        .filter_map(|id| path_of(&volume, id).ok())
        .map(Change::content)
        .collect();
    (!given_up()).then_some(paths)
}

/// Any file or folder also gives access to the journal of its volume.
fn open(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(paths::verbatim(path))
}

fn query(volume: &File) -> io::Result<USN_JOURNAL_DATA_V0> {
    let mut buffer = [0u64; 16];
    let len = control::<()>(volume, FSCTL_QUERY_USN_JOURNAL, None, &mut buffer)?;
    if len < size_of::<USN_JOURNAL_DATA_V0>() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    // SAFETY: the buffer is aligned, holds as much, and any bits are valid.
    Ok(unsafe { buffer.as_ptr().cast::<USN_JOURNAL_DATA_V0>().read() })
}

/// Returns how many bytes of the buffer were filled.
fn control<T>(
    volume: &File,
    code: u32,
    input: Option<&T>,
    output: &mut [u64],
) -> io::Result<usize> {
    let mut len = 0;
    // SAFETY: the handle is open, and the sizes are those of the buffers, which outlive the call.
    let done = unsafe {
        DeviceIoControl(
            volume.as_raw_handle(),
            code,
            input.map_or(null(), |input| std::ptr::from_ref(input).cast::<c_void>()),
            input.map_or(0, |_| size_of::<T>() as u32),
            output.as_mut_ptr().cast(),
            size_of_val(output) as u32,
            &mut len,
            null_mut(),
        )
    };
    if done == 0 { Err(io::Error::last_os_error()) } else { Ok(len as usize) }
}

/// The entries in a buffer, which come after the position to continue at.
fn records(buffer: &[u64], len: usize) -> impl Iterator<Item = &USN_RECORD_V2> {
    // Without the name, which is not part of the size of entries that have none.
    const FIXED: usize = offset_of!(USN_RECORD_V2, FileName);
    assert!(len <= size_of_val(buffer));
    let mut offset = 8;
    std::iter::from_fn(move || {
        if offset + FIXED.next_multiple_of(8) > len {
            return None;
        }
        assert!(offset % 8 == 0);
        // SAFETY: checked to be aligned and inside of the buffer, and any bits are valid.
        let record = unsafe { &*buffer.as_ptr().cast::<u8>().add(offset).cast::<USN_RECORD_V2>() };
        // A length of 0 would never end.
        offset += (record.RecordLength as usize).max(FIXED.next_multiple_of(8));
        Some(record)
    })
}

fn id(path: &Path) -> io::Result<u64> {
    let file = open(path)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open, and `info` outlives the call.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow))
}

/// Where the folder with an id is by now.
fn path_of(volume: &File, id: u64) -> io::Result<PathBuf> {
    let descriptor = FILE_ID_DESCRIPTOR {
        dwSize: size_of::<FILE_ID_DESCRIPTOR>() as u32,
        Type: FileIdType,
        Anonymous: FILE_ID_DESCRIPTOR_0 { FileId: id as i64 },
    };
    // SAFETY: the handle is open, and the descriptor outlives the call.
    let handle = unsafe {
        OpenFileById(
            volume.as_raw_handle(),
            &descriptor,
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null(),
            FILE_FLAG_BACKUP_SEMANTICS,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: it was just opened, and nothing else closes it.
    let folder = unsafe { File::from_raw_handle(handle) };
    let mut buffer = vec![0u16; 512];
    loop {
        // SAFETY: the handle is open, and the length is that of the buffer.
        let len = unsafe {
            GetFinalPathNameByHandleW(
                folder.as_raw_handle(),
                buffer.as_mut_ptr(),
                buffer.len() as u32,
                0,
            )
        } as usize;
        if len == 0 {
            return Err(io::Error::last_os_error());
        }
        if len < buffer.len() {
            let path = PathBuf::from(OsString::from_wide(&buffer[..len]));
            return Ok(paths::ordinary(&path).into_owned());
        }
        // It is the length that is needed.
        buffer.resize(len + 1, 0);
    }
}
