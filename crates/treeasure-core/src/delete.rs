//! Moving to the Trash and permanent deletion, with progress and guard rails.

use std::borrow::Cow;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rayon::prelude::*;

use crate::paths;
use crate::progress::DeleteProgress;
use crate::wsl;

/// What the system calls the place where deleted files go.
pub const TRASH: &str = if cfg!(windows) { "Recycle Bin" } else { "Trash" };

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// Recoverable, but frees no space until the Trash is emptied.
    Trash,
    Permanent,
}

/// Something to delete.
#[derive(Clone, Debug)]
pub struct Target {
    pub path: PathBuf,
    /// Number of files it holds, which determines its share of the progress.
    pub files: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Deleted,
    Cancelled,
    /// Some or all of it could not be deleted.
    Failed(String),
}

/// Folders that must survive, though their content may be deleted.
#[cfg(not(windows))]
const PROTECTED: [&str; 14] = [
    "/",
    "/Applications",
    "/Library",
    "/System",
    "/Users",
    "/Volumes",
    "/bin",
    "/cores",
    "/dev",
    "/etc",
    "/opt",
    "/private",
    "/sbin",
    "/usr",
];
/// Folders that must survive together with their content.
#[cfg(not(windows))]
const PROTECTED_CONTENT: [&str; 7] =
    ["/System", "/bin", "/sbin", "/dev", "/usr/bin", "/usr/lib", "/usr/sbin"];
#[cfg(not(windows))]
const PROTECTED_IN_HOME: [&str; 12] = [
    "",
    ".Trash",
    "Applications",
    "Desktop",
    "Documents",
    "Downloads",
    "Library",
    "Library/Application Support",
    "Library/Containers",
    "Movies",
    "Music",
    "Pictures",
];

/// The same for Windows, in lower case and relative to the root of any drive: Windows may be
/// installed on another one than `C:`, and there may be several installations.
#[cfg(windows)]
const PROTECTED: [&str; 11] = [
    "",
    "$recycle.bin",
    "documents and settings",
    "hiberfil.sys",
    "pagefile.sys",
    "program files",
    "program files (x86)",
    "programdata",
    "programdata/microsoft",
    "swapfile.sys",
    "users",
];
#[cfg(windows)]
const PROTECTED_CONTENT: [&str; 8] = [
    "boot",
    "bootmgr",
    "efi",
    "program files/windowsapps",
    "programdata/microsoft/windows",
    "recovery",
    "system volume information",
    "windows",
];
#[cfg(windows)]
const PROTECTED_IN_HOME: [&str; 21] = [
    "",
    "appdata",
    "appdata/local",
    "appdata/local/microsoft",
    "appdata/local/microsoft/windows",
    "appdata/local/packages",
    "appdata/local/programs",
    "appdata/locallow",
    "appdata/roaming",
    "appdata/roaming/microsoft",
    "desktop",
    "documents",
    "downloads",
    "music",
    "ntuser.dat",
    "onedrive",
    "onedrive/desktop",
    "onedrive/documents",
    "onedrive/pictures",
    "pictures",
    "videos",
];

/// Whether deleting `path` would break the system or the user's account.
pub fn is_protected(path: &Path, home: &Path) -> bool {
    // A lossy scan name could refer to a different file with a literal replacement character.
    if path.to_str().is_none_or(|name| name.contains(char::REPLACEMENT_CHARACTER)) {
        return true;
    }
    // Could lead anywhere. Scans never return such paths.
    if path.components().any(|part| part == std::path::Component::ParentDir) {
        return true;
    }
    if let Some((_, inside)) = wsl::locate(path) {
        return is_protected_in_linux(&inside);
    }
    let (path, home) = (comparable(path), comparable(home));
    !path.is_absolute()
        || PROTECTED.iter().any(|protected| within_volume(&path) == Path::new(protected))
        || PROTECTED_CONTENT.iter().any(|protected| within_volume(&path).starts_with(protected))
        || PROTECTED_IN_HOME.iter().any(|protected| *path == home.join(protected))
        // Anything that contains the home folder.
        || home.starts_with(&path)
}

/// Folders of Linux that must survive, though their content may be deleted.
const PROTECTED_IN_LINUX: [&str; 17] = [
    "",
    "home",
    "opt",
    "root",
    "snap",
    "srv",
    "tmp",
    "usr",
    "usr/local",
    "usr/share",
    "usr/src",
    "var",
    "var/cache",
    "var/lib",
    "var/log",
    "var/snap",
    "var/tmp",
];
/// Folders of Linux that must survive together with their content. The drives of Windows are in `mnt`.
const PROTECTED_CONTENT_IN_LINUX: [&str; 22] = [
    "bin",
    "boot",
    "dev",
    "etc",
    "init",
    "lib",
    "lib32",
    "lib64",
    "libx32",
    "media",
    "mnt",
    "proc",
    "run",
    "sbin",
    "sys",
    "usr/bin",
    "usr/lib",
    "usr/lib32",
    "usr/lib64",
    "usr/libexec",
    "usr/sbin",
    "var/lib/dpkg",
];

fn is_protected_in_linux(path: &str) -> bool {
    let path = path.trim_start_matches('/');
    let is_home = path.strip_prefix("home/").is_some_and(|user| !user.contains('/'));
    let is_within = |folder: &str| {
        path.strip_prefix(folder).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    is_home
        || PROTECTED_IN_LINUX.contains(&path)
        || PROTECTED_CONTENT_IN_LINUX.iter().any(|protected| is_within(protected))
}

#[cfg(not(windows))]
fn comparable(path: &Path) -> Cow<'_, Path> {
    path.into()
}

/// Windows ignores case, and has two spellings for absolute paths.
#[cfg(windows)]
fn comparable(path: &Path) -> Cow<'_, Path> {
    PathBuf::from(paths::ordinary(path).to_string_lossy().to_lowercase()).into()
}

/// The form in which the lists of protected paths are written.
#[cfg(not(windows))]
fn within_volume(path: &Path) -> &Path {
    path
}

/// The form in which the lists of protected paths are written: without the drive.
#[cfg(windows)]
fn within_volume(path: &Path) -> &Path {
    let mut components = path.components();
    // The prefix, such as `C:`, and the separator after it.
    components.by_ref().take(2).for_each(drop);
    components.as_path()
}

/// Whether the item is in the user's Trash, and can therefore only be deleted permanently.
#[cfg(not(windows))]
pub fn is_in_trash(path: &Path, home: &Path) -> bool {
    path.starts_with(home.join(".Trash"))
}

/// Whether the item is in the Recycle Bin of its drive, and can therefore only be deleted permanently.
#[cfg(windows)]
pub fn is_in_trash(path: &Path, _home: &Path) -> bool {
    within_volume(&comparable(path)).starts_with("$recycle.bin")
}

/// Deletes the targets one after the other and reports what happened to each, in order.
///
/// Protected targets are refused.
pub fn delete(
    targets: &[Target],
    method: Method,
    home: &Path,
    progress: &DeleteProgress,
) -> Vec<Outcome> {
    let delete_one = |target: &Target| {
        if progress.cancel.is_cancelled() {
            return Outcome::Cancelled;
        }
        if is_protected(&target.path, home) {
            return Outcome::Failed("This item is protected".to_owned());
        }
        let in_wsl = wsl::locate(&target.path);
        match method {
            Method::Trash if in_wsl.is_some() => {
                progress.add(target.files);
                Outcome::Failed("WSL has no Recycle Bin".to_owned())
            }
            Method::Trash => {
                let outcome = match move_to_trash(&target.path) {
                    Ok(()) => Outcome::Deleted,
                    Err(error) => Outcome::Failed(error),
                };
                progress.add(target.files);
                outcome
            }
            Method::Permanent if let Some((distro, path)) = &in_wsl => {
                wsl::delete(distro, path, progress)
            }
            Method::Permanent => delete_permanently(&paths::verbatim(&target.path), progress),
        }
    };
    targets.iter().map(delete_one).collect()
}

fn move_to_trash(path: &Path) -> Result<(), String> {
    #[allow(unused_mut)]
    let mut context = trash::TrashContext::new();
    #[cfg(target_os = "macos")]
    {
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        // The default asks Finder through AppleScript, which is slow and needs a permission.
        context.set_delete_method(DeleteMethod::NsFileManager);
    }
    context.delete(paths::verbatim(path).as_ref()).map_err(|error| error.to_string())
}

/// Deletes a file or folder, never following symlinks.
///
/// `fs::remove_dir_all` would neither report progress nor allow cancelling. This goes down level by
/// level, deleting files in parallel, and then removes the emptied folders from the bottom up.
fn delete_permanently(path: &Path, progress: &DeleteProgress) -> Outcome {
    let file_type = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata.file_type(),
        Err(error) => return Outcome::Failed(error.to_string()),
    };
    if !file_type.is_dir() {
        progress.add(1);
        return match remove_file(path, file_type) {
            Ok(()) => Outcome::Deleted,
            Err(error) => Outcome::Failed(error.to_string()),
        };
    }

    let first_error = Mutex::new(None);
    let report = |path: &Path, error: io::Error| {
        if error.kind() != io::ErrorKind::NotFound {
            let mut first_error = first_error.lock().unwrap();
            first_error
                .get_or_insert_with(|| format!("{}: {error}", paths::ordinary(path).display()));
        }
    };

    let mut levels = vec![vec![path.to_owned()]];
    while let Some(level) = levels.last().filter(|level| !level.is_empty()) {
        let next = level
            .par_iter()
            .flat_map_iter(|dir| {
                delete_files(dir, progress, &report).unwrap_or_else(|error| {
                    report(dir, error);
                    Vec::new()
                })
            })
            .collect();
        levels.push(next);
    }
    if progress.cancel.is_cancelled() {
        return Outcome::Cancelled;
    }
    // Folders that still hold something are the consequence of an error reported above.
    for level in levels.iter().rev() {
        level.par_iter().for_each(|dir| {
            if let Err(error) = remove_empty_folder(dir) {
                report(dir, error);
            }
        });
    }
    match first_error.into_inner().unwrap() {
        None => Outcome::Deleted,
        Some(error) => Outcome::Failed(error),
    }
}

/// Deletes anything but a real folder.
fn remove_file(path: &Path, file_type: fs::FileType) -> io::Result<()> {
    // On Windows, links to folders and junctions have to be deleted like folders. This does not
    // affect what they point to.
    #[cfg(windows)]
    if std::os::windows::fs::FileTypeExt::is_symlink_dir(&file_type) {
        return fs::remove_dir(path);
    }
    let _ = file_type;
    fs::remove_file(path)
}

fn remove_empty_folder(path: &Path) -> io::Result<()> {
    let result = fs::remove_dir(path);
    // Windows refuses to delete read-only folders, though not read-only files.
    #[cfg(windows)]
    if matches!(&result, Err(error) if error.kind() == io::ErrorKind::PermissionDenied) {
        let mut permissions = fs::symlink_metadata(path)?.permissions();
        if permissions.readonly() {
            #[expect(clippy::permissions_set_readonly_false, reason = "only a concern on Unix")]
            permissions.set_readonly(false);
            fs::set_permissions(path, permissions)?;
            return fs::remove_dir(path);
        }
    }
    result
}

/// Deletes the files directly in `dir` and returns its subfolders.
fn delete_files(
    dir: &Path,
    progress: &DeleteProgress,
    report: &(impl Fn(&Path, io::Error) + Sync),
) -> io::Result<Vec<PathBuf>> {
    let mut subdirs = Vec::new();
    for entry in fs::read_dir(dir)? {
        if progress.cancel.is_cancelled() {
            return Ok(Vec::new());
        }
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            subdirs.push(entry.path());
            continue;
        }
        if let Err(error) = remove_file(&entry.path(), file_type) {
            report(&entry.path(), error);
        }
        progress.add(1);
    }
    Ok(subdirs)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = if cfg!(windows) { r"C:\Users\me" } else { "/Users/me" };

    fn target(path: PathBuf, files: u64) -> Target {
        Target { path, files }
    }

    #[test]
    fn refuses_ambiguous_names_in_any_component() {
        let home = Path::new(HOME);
        assert!(is_protected(&home.join("a\u{fffd}/child"), home));
        assert!(is_protected(&home.join("a\u{fffd}"), home));
    }

    #[cfg(not(windows))]
    #[test]
    fn protects_important_folders_but_not_their_disposable_content() {
        let protected = |path: &str| is_protected(Path::new(path), Path::new(HOME));
        for path in [
            "/",
            "/Users",
            "/Users/me",
            "/Users/me/Library",
            "/Users/me/Documents",
            "/System/x",
            "/usr/bin/env",
            "relative/path",
            "",
        ] {
            assert!(protected(path), "{path} should be protected");
        }
        for path in [
            "/Users/me/Library/Caches/app",
            "/Users/me/Documents/old",
            "/Users/me/.Trash/x",
            "/Applications/Old.app",
            "/usr/local/Cellar",
            "/Users/melanie/file",
        ] {
            assert!(!protected(path), "{path} should not be protected");
        }
    }

    #[cfg(windows)]
    #[test]
    fn protects_important_folders_of_windows() {
        let protected = |path: &str| is_protected(Path::new(path), Path::new(HOME));
        for path in [
            r"C:\",
            r"D:\",
            r"\\server\share\",
            r"C:\Users",
            r"c:\users\ME",
            r"\\?\C:\Users\me",
            r"\\?\C:\Users\me\Documents",
            r"C:/Users/me/AppData/Local",
            r"C:\Users\me\OneDrive\Desktop",
            r"C:\Windows\System32\drivers",
            r"\\?\D:\WINDOWS\x",
            r"C:\Program Files",
            r"C:\pagefile.sys",
            r"C:\$Recycle.Bin",
            r"C:relative",
            r"\Users\me\file",
            r"relative\path",
            "",
        ] {
            assert!(protected(path), "{path} should be protected");
        }
        for path in [
            r"C:\Users\me\AppData\Local\Temp",
            r"C:\Users\me\Documents\old",
            r"C:\Users\melanie\file",
            r"C:\Program Files\Old",
            r"C:\Windows.old",
            r"C:\$Recycle.Bin\S-1-5-21\$R123",
            r"D:\Games",
        ] {
            assert!(!protected(path), "{path} should not be protected");
        }
        let in_trash = |path: &str| is_in_trash(Path::new(path), Path::new(HOME));
        assert!(in_trash(r"D:\$RECYCLE.BIN\S-1-5-21\$R123"));
        assert!(!in_trash(r"D:\folder\$RECYCLE.BIN"));
    }

    #[cfg(windows)]
    #[test]
    fn protects_important_folders_of_wsl() {
        let protected = |path: &str| {
            let path = format!(r"\\wsl.localhost\Ubuntu\{}", path.replace('/', "\\"));
            is_protected(Path::new(&path), Path::new(HOME))
        };
        for path in
            ["", "home", "home/me", "usr", "usr/bin/env", "etc/fstab", "mnt/c/Users", "root"]
        {
            assert!(protected(path), "{path} should be protected");
        }
        for path in ["home/me/x", "tmp/x", "var/cache/apt", "usr/local/x", "usr/library", "root/x"]
        {
            assert!(!protected(path), "{path} should not be protected");
        }
        assert!(is_protected(Path::new(r"\\wsl$\Ubuntu\etc"), Path::new(HOME)));
    }

    /// Junctions rather than symlinks, as creating those needs a privilege.
    #[cfg(windows)]
    #[test]
    fn deletes_what_is_special_on_windows() {
        let temp = tempfile::tempdir().unwrap();
        let (kept, doomed) = (temp.path().join("kept"), temp.path().join("doomed"));
        fs::create_dir(&kept).unwrap();
        fs::write(kept.join("file"), "x").unwrap();
        fs::create_dir(&doomed).unwrap();
        for link in [doomed.join("link"), temp.path().join("top")] {
            let output = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .args([&link, &kept])
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
        }
        // Read-only files and folders.
        for path in [doomed.join("file"), doomed.join("folder")] {
            if path.ends_with("file") {
                fs::write(&path, "x").unwrap();
            } else {
                fs::create_dir(&path).unwrap();
            }
            let mut permissions = fs::metadata(&path).unwrap().permissions();
            permissions.set_readonly(true);
            fs::set_permissions(&path, permissions).unwrap();
        }
        // Without a verbatim path, this would delete its neighbour.
        fs::write(temp.path().join("name"), "x").unwrap();
        fs::write(paths::verbatim(&temp.path().join("name.")).as_ref(), "x").unwrap();

        let targets = [
            target(doomed.clone(), 2),
            target(temp.path().join("top"), 1),
            target(temp.path().join("name."), 1),
        ];
        let progress = DeleteProgress::new(4);
        let outcomes = delete(&targets, Method::Permanent, Path::new(HOME), &progress);
        assert_eq!(outcomes, [Outcome::Deleted, Outcome::Deleted, Outcome::Deleted]);
        assert!(!doomed.exists());
        assert!(kept.join("file").exists());
        let mut rest: Vec<_> =
            fs::read_dir(temp.path()).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        rest.sort();
        assert_eq!(rest, ["kept", "name"]);
    }

    #[test]
    fn deletes_folders_permanently_with_full_progress() {
        let temp = tempfile::tempdir().unwrap();
        let doomed = temp.path().join("doomed");
        fs::create_dir_all(doomed.join("a/b/c")).unwrap();
        for index in 0..50 {
            fs::write(doomed.join(format!("a/b/{index}")), "x").unwrap();
        }
        fs::write(temp.path().join("file"), "x").unwrap();
        fs::write(temp.path().join("kept"), "x").unwrap();

        let targets = [target(doomed.clone(), 50), target(temp.path().join("file"), 1)];
        let progress = DeleteProgress::new(51);
        let outcomes = delete(&targets, Method::Permanent, Path::new(HOME), &progress);
        assert_eq!(outcomes, [Outcome::Deleted, Outcome::Deleted]);
        assert_eq!(progress.fraction(), 1.0);
        assert!(!doomed.exists());
        assert!(temp.path().join("kept").exists());
    }

    #[cfg(unix)]
    #[test]
    fn does_not_follow_symlinks() {
        let temp = tempfile::tempdir().unwrap();
        let (kept, doomed) = (temp.path().join("kept"), temp.path().join("doomed"));
        fs::create_dir(&kept).unwrap();
        fs::write(kept.join("file"), "x").unwrap();
        fs::create_dir(&doomed).unwrap();
        std::os::unix::fs::symlink(&kept, doomed.join("link")).unwrap();
        std::os::unix::fs::symlink(&kept, temp.path().join("top")).unwrap();

        let targets = [target(doomed, 1), target(temp.path().join("top"), 1)];
        let progress = DeleteProgress::new(2);
        let outcomes = delete(&targets, Method::Permanent, Path::new(HOME), &progress);
        assert_eq!(outcomes, [Outcome::Deleted, Outcome::Deleted]);
        assert!(kept.join("file").exists());
    }

    #[test]
    fn refuses_protected_missing_and_cancelled_targets() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        fs::create_dir(&home).unwrap();
        let targets = [target(home.clone(), 0), target(temp.path().join("missing"), 1)];
        let progress = DeleteProgress::new(1);
        let outcomes = delete(&targets, Method::Permanent, &home, &progress);
        assert!(outcomes.iter().all(|outcome| matches!(outcome, Outcome::Failed(_))));
        assert!(home.exists());

        let file = temp.path().join("file");
        fs::write(&file, "x").unwrap();
        progress.cancel.cancel();
        let outcomes = delete(&[target(file.clone(), 1)], Method::Permanent, &home, &progress);
        assert_eq!(outcomes, [Outcome::Cancelled]);
        assert!(file.exists());
    }

    /// Run with `cargo test -p treeasure-core -- --ignored`.
    #[test]
    #[ignore = "leaves a file in the Trash"]
    fn moves_to_the_trash() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("treeasure-test.txt");
        fs::write(&file, "Created by a test of Treeasure. Safe to delete.").unwrap();
        let progress = DeleteProgress::new(1);
        let outcomes =
            delete(&[target(file.clone(), 1)], Method::Trash, Path::new(HOME), &progress);
        assert_eq!(outcomes, [Outcome::Deleted]);
        assert_eq!(progress.fraction(), 1.0);
        assert!(!file.exists());
    }
}
