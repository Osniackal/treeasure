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

#[cfg(not(target_os = "macos"))]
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

#[cfg(not(unix))]
pub fn space(_path: &Path) -> Option<(u64, u64)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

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
