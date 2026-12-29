//! Differences between how paths are displayed and compared, and how the file system wants them.
//!
//! On Windows, `fs::canonicalize` returns verbatim paths such as `\\?\C:\Users`. Those neither
//! compare equal to `C:\Users` nor work in Explorer, so trees and settings hold ordinary ones. The
//! file system gets verbatim ones: it would otherwise drop trailing dots and spaces, and thereby
//! read or even delete `name` instead of `name.`. Everywhere else, paths are left as they are.

use std::borrow::Cow;
use std::io;
use std::path::{Path, PathBuf};

/// Like `fs::canonicalize`, but returns an ordinary path.
pub fn canonicalize(path: &Path) -> io::Result<PathBuf> {
    Ok(ordinary(&path.canonicalize()?).into_owned())
}

/// The user's home folder, spelled like in the results of a scan.
pub fn home() -> PathBuf {
    // Resolved at startup, before opening the window. UI callbacks only clone the result.
    static HOME: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    HOME.get_or_init(|| {
        let home = std::env::home_dir().unwrap_or_default();
        // Its environment variable may differ in case or contain a short name like `LONGNA~1`.
        if cfg!(windows) { canonicalize(&home).unwrap_or(home) } else { home }
    })
    .clone()
}

#[cfg(not(windows))]
pub(crate) fn ordinary(path: &Path) -> Cow<'_, Path> {
    path.into()
}

#[cfg(not(windows))]
pub(crate) fn verbatim(path: &Path) -> Cow<'_, Path> {
    path.into()
}

/// For display and comparison.
#[cfg(windows)]
pub(crate) fn ordinary(path: &Path) -> Cow<'_, Path> {
    use std::ffi::OsString;
    use std::path::{Component, Prefix};

    let mut components = path.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return path.into();
    };
    let mut start = OsString::new();
    match prefix.kind() {
        Prefix::VerbatimDisk(letter) => start.push(format!("{}:", letter as char)),
        Prefix::VerbatimUNC(server, share) => {
            start.push(r"\\");
            start.push(server);
            start.push(r"\");
            start.push(share);
        }
        _ => return path.into(),
    }
    start.push(r"\");
    let mut ordinary = PathBuf::from(start);
    ordinary.extend(components.filter(|part| *part != Component::RootDir));
    ordinary.into()
}

/// For access to the file system.
#[cfg(windows)]
pub(crate) fn verbatim(path: &Path) -> Cow<'_, Path> {
    use std::ffi::OsString;
    use std::path::{Component, Prefix};

    // Nothing resolves `..` in a verbatim path.
    if !path.is_absolute() || path.components().any(|part| part == Component::ParentDir) {
        return path.into();
    }
    let mut components = path.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return path.into();
    };
    let mut start = OsString::new();
    match prefix.kind() {
        Prefix::Disk(letter) => start.push(format!(r"\\?\{}:", letter as char)),
        Prefix::UNC(server, share) => {
            start.push(r"\\?\UNC\");
            start.push(server);
            start.push(r"\");
            start.push(share);
        }
        _ => return path.into(),
    }
    start.push(r"\");
    let mut verbatim = PathBuf::from(start);
    verbatim.extend(components.filter(|part| *part != Component::RootDir));
    verbatim.into()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn converts_between_ordinary_and_verbatim() {
        for (plain, long) in [
            (r"C:\", r"\\?\C:\"),
            (r"C:\Users\me", r"\\?\C:\Users\me"),
            (r"C:\odd. \name.", r"\\?\C:\odd. \name."),
            (r"\\server\share\x", r"\\?\UNC\server\share\x"),
        ] {
            assert_eq!(ordinary(Path::new(long)).as_os_str(), plain);
            assert_eq!(verbatim(Path::new(plain)).as_os_str(), long);
            assert_eq!(ordinary(Path::new(plain)).as_os_str(), plain);
            assert_eq!(verbatim(Path::new(long)).as_os_str(), long);
        }
        assert_eq!(verbatim(Path::new(r"C:\a/b")).as_os_str(), r"\\?\C:\a\b");
        assert_eq!(verbatim(Path::new(r"C:\a\..\b")).as_os_str(), r"C:\a\..\b");
        assert_eq!(verbatim(Path::new("relative")).as_os_str(), "relative");
    }
}
