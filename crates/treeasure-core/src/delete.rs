//! Moving to the Trash and permanent deletion, with progress and guard rails.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rayon::prelude::*;

use crate::progress::DeleteProgress;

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
const PROTECTED_CONTENT: [&str; 7] =
    ["/System", "/bin", "/sbin", "/dev", "/usr/bin", "/usr/lib", "/usr/sbin"];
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

/// Whether deleting `path` would break the system or the user's account.
pub fn is_protected(path: &Path, home: &Path) -> bool {
    !path.is_absolute()
        || PROTECTED.iter().any(|protected| path == Path::new(protected))
        || PROTECTED_CONTENT.iter().any(|protected| path.starts_with(protected))
        || PROTECTED_IN_HOME.iter().any(|protected| path == home.join(protected))
        // Anything that contains the home folder.
        || home.starts_with(path)
}

/// Whether the item is in the user's Trash, and can therefore only be deleted permanently.
pub fn is_in_trash(path: &Path, home: &Path) -> bool {
    path.starts_with(home.join(".Trash"))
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
        match method {
            Method::Trash => {
                let outcome = match move_to_trash(&target.path) {
                    Ok(()) => Outcome::Deleted,
                    Err(error) => Outcome::Failed(error),
                };
                progress.add(target.files);
                outcome
            }
            Method::Permanent => delete_permanently(&target.path, progress),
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
    context.delete(path).map_err(|error| error.to_string())
}

/// Deletes a file or folder, never following symlinks.
///
/// `fs::remove_dir_all` would neither report progress nor allow cancelling. This goes down level by
/// level, deleting files in parallel, and then removes the emptied folders from the bottom up.
fn delete_permanently(path: &Path, progress: &DeleteProgress) -> Outcome {
    let is_dir = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata.is_dir(),
        Err(error) => return Outcome::Failed(error.to_string()),
    };
    if !is_dir {
        progress.add(1);
        return match fs::remove_file(path) {
            Ok(()) => Outcome::Deleted,
            Err(error) => Outcome::Failed(error.to_string()),
        };
    }

    let first_error = Mutex::new(None);
    let report = |path: &Path, error: io::Error| {
        if error.kind() != io::ErrorKind::NotFound {
            let mut first_error = first_error.lock().unwrap();
            first_error.get_or_insert_with(|| format!("{}: {error}", path.display()));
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
            if let Err(error) = fs::remove_dir(dir) {
                report(dir, error);
            }
        });
    }
    match first_error.into_inner().unwrap() {
        None => Outcome::Deleted,
        Some(error) => Outcome::Failed(error),
    }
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
        if entry.file_type()?.is_dir() {
            subdirs.push(entry.path());
            continue;
        }
        if let Err(error) = fs::remove_file(entry.path()) {
            report(&entry.path(), error);
        }
        progress.add(1);
    }
    Ok(subdirs)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "/Users/me";

    fn target(path: PathBuf, files: u64) -> Target {
        Target { path, files }
    }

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
