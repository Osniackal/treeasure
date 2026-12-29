//! Mounted volumes and how full they are.

use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Volume {
    pub name: String,
    pub path: PathBuf,
    pub total: u64,
    pub free: u64,
}

impl Volume {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free)
    }

    pub fn used_fraction(&self) -> f32 {
        self.used() as f32 / self.total.max(1) as f32
    }
}

/// The startup disk followed by the other mounted volumes that could be cleaned up.
#[cfg(not(windows))]
pub fn list() -> Vec<Volume> {
    let mut volumes = Vec::new();
    let mut startup_name = "Startup disk".to_owned();
    for entry in std::fs::read_dir("/Volumes").into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        // The startup disk is listed as a symlink to `/`.
        if std::fs::read_link(entry.path()).is_ok_and(|target| target == Path::new("/")) {
            startup_name = name;
        } else if is_cleanable(&entry.path())
            && let Some((total, free)) = space(&entry.path())
        {
            volumes.push(Volume { name, path: entry.path(), total, free });
        }
    }
    volumes.sort_by(|a, b| a.name.cmp(&b.name));
    if let Some((total, free)) = space(Path::new("/")) {
        let path = PathBuf::from("/");
        volumes.insert(0, Volume { name: startup_name, path, total, free });
    }
    volumes
}

/// The drive with Windows followed by the other local ones that could be cleaned up.
///
/// Leaves out network drives, as asking for their size can take many seconds if they are offline.
#[cfg(windows)]
pub fn list() -> Vec<Volume> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    use windows_sys::Win32::System::WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOVABLE};

    // SAFETY: takes no arguments.
    let drives = unsafe { GetLogicalDrives() };
    let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_owned());
    let mut volumes = Vec::new();
    for letter in (0..26u8).filter(|index| drives & (1 << index) != 0).map(|index| b'A' + index) {
        let drive = format!("{}:", letter as char);
        let path = PathBuf::from(format!("{drive}\\"));
        // SAFETY: the path is NUL terminated.
        let drive_type = unsafe { GetDriveTypeW(wide(&path).as_ptr()) };
        if matches!(drive_type, DRIVE_FIXED | DRIVE_REMOVABLE)
            && let Some(label) = writable_label(&path)
            && let Some((total, free)) = space(&path)
        {
            let label = if label.is_empty() { "Local disk" } else { &label };
            volumes.push(Volume { name: format!("{label} ({drive})"), path, total, free });
        }
    }
    volumes.sort_by_key(|volume| !volume.path.starts_with(format!("{system}\\")));
    volumes
}

/// The name of a volume, or `None` if it is read-only or there is no medium in the drive.
#[cfg(windows)]
fn writable_label(root: &Path) -> Option<String> {
    use std::ptr::null_mut;
    use windows_sys::Win32::Storage::FileSystem::GetVolumeInformationW;
    use windows_sys::Win32::System::SystemServices::FILE_READ_ONLY_VOLUME;

    let mut label = [0u16; 261];
    let mut flags = 0;
    // SAFETY: the path is NUL terminated, the length is that of the buffer, and the pointers that are
    // null are optional.
    let found = unsafe {
        GetVolumeInformationW(
            wide(root).as_ptr(),
            label.as_mut_ptr(),
            label.len() as u32,
            null_mut(),
            null_mut(),
            &mut flags,
            null_mut(),
            0,
        )
    };
    let len = label.iter().position(|unit| *unit == 0).unwrap_or(label.len());
    (found != 0 && flags & FILE_READ_ONLY_VOLUME == 0)
        .then(|| String::from_utf16_lossy(&label[..len]))
}

#[cfg(windows)]
fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// Rules out read-only volumes, such as mounted installers, and those that macOS hides from the
/// user, such as Recovery and Time Machine snapshots.
#[cfg(target_os = "macos")]
fn is_cleanable(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    let mut stats = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: the path is NUL terminated, and `stats` is only read if the call filled it.
    let stats = unsafe {
        if libc::statfs(path.as_ptr(), stats.as_mut_ptr()) != 0 {
            return false;
        }
        stats.assume_init()
    };
    stats.f_flags & (libc::MNT_RDONLY | libc::MNT_DONTBROWSE) as u32 == 0
}

#[cfg(not(any(target_os = "macos", windows)))]
fn is_cleanable(_path: &Path) -> bool {
    true
}

/// Total and available bytes of the volume holding `path`.
#[cfg(unix)]
pub fn space(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stats = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: the path is NUL terminated, and `stats` is only read if the call filled it.
    let stats = unsafe {
        if libc::statvfs(path.as_ptr(), stats.as_mut_ptr()) != 0 {
            return None;
        }
        stats.assume_init()
    };
    #[allow(clippy::unnecessary_cast, reason = "field widths differ between platforms")]
    let bytes = |blocks| blocks as u64 * stats.f_frsize as u64;
    Some((bytes(stats.f_blocks), bytes(stats.f_bavail)))
}

/// Total and available bytes of the volume holding `path`, which has to be a folder.
#[cfg(windows)]
pub fn space(path: &Path) -> Option<(u64, u64)> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let (mut available, mut total) = (0, 0);
    // SAFETY: the path is NUL terminated, the results outlive the call, and the last is optional.
    let found = unsafe {
        GetDiskFreeSpaceExW(wide(path).as_ptr(), &mut available, &mut total, std::ptr::null_mut())
    };
    (found != 0).then_some((total, available))
}

#[cfg(not(any(unix, windows)))]
pub fn space(_path: &Path) -> Option<(u64, u64)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn drive_of_windows_comes_first() {
        let volumes = list();
        assert!(volumes[0].path.join("Windows").exists(), "{volumes:?}");
        assert!(volumes[0].total > volumes[0].free);
        assert!((0.0..=1.0).contains(&volumes[0].used_fraction()));
    }

    #[cfg(unix)]
    #[test]
    fn startup_disk_comes_first() {
        let volumes = list();
        assert_eq!(volumes[0].path, Path::new("/"));
        assert!(volumes[0].total > volumes[0].free);
        // Mounted at `/` itself, where the startup disk is read-only.
        #[cfg(target_os = "macos")]
        assert!(!is_cleanable(Path::new("/")));
        assert!((0.0..=1.0).contains(&volumes[0].used_fraction()));
    }
}
