//! The Linux systems of WSL, whose files are in one virtual disk each.
//!
//! Windows offers their files as a network share, `\\wsl.localhost`, but going through it takes a
//! round trip per operation. Scanning and deleting are therefore done by programs inside of the
//! system, which get a script through their standard input: that avoids the rules for quoting on
//! the command line of Windows. The share still provides the paths by which files are known here.

use std::ffi::OsStr;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::num::NonZeroU64;
use std::path::{Component, Path, PathBuf, Prefix};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::delete::Outcome;
use crate::progress::{Cancel, DeleteProgress, ScanProgress, Weight};
use crate::tree::{Entry, EntryType, Listing};

const SERVER: &str = "wsl.localhost";
const OLD_SERVER: &str = "wsl$";

/// How often to check whether the user has cancelled.
const CANCEL_INTERVAL: Duration = Duration::from_millis(50);

/// An installed system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Distro {
    pub name: String,
    /// The file with the virtual disk.
    pub disk: PathBuf,
}

impl Distro {
    /// Where Windows shows its files.
    pub fn root(&self) -> PathBuf {
        PathBuf::from(format!(r"\\{SERVER}\{}\", self.name))
    }
}

/// The installed systems that have a virtual disk.
#[cfg(not(windows))]
pub fn distros() -> Vec<Distro> {
    Vec::new()
}

/// The installed systems that have a virtual disk. Leaves out those that programs like Docker keep for
/// themselves, which have no files of the user, and lack the tools to list any.
#[cfg(windows)]
pub fn distros() -> Vec<Distro> {
    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";
    registry::subkeys(KEY)
        .into_iter()
        .filter_map(|key| {
            let key = format!(r"{KEY}\{key}");
            let name = registry::string(&key, "DistributionName")?;
            // The first version of WSL keeps its files in ordinary folders.
            if registry::number(&key, "Version")? != 2
                || name.starts_with("docker-desktop")
                || name.starts_with("rancher-desktop")
            {
                return None;
            }
            let file = registry::string(&key, "VhdFileName").unwrap_or("ext4.vhdx".to_owned());
            let disk = Path::new(&registry::string(&key, "BasePath")?).join(file);
            Some(Distro { name, disk: crate::paths::canonicalize(&disk).ok()? })
        })
        .collect()
}

#[cfg(windows)]
mod registry {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW,
        RegGetValueW, RegOpenKeyExW,
    };

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    pub fn subkeys(path: &str) -> Vec<String> {
        let mut key = null_mut();
        let mut names = Vec::new();
        // SAFETY: strings are NUL terminated, lengths are those of the buffers, and the key is only
        // used while it is open.
        unsafe {
            if RegOpenKeyExW(HKEY_CURRENT_USER, wide(path).as_ptr(), 0, KEY_READ, &mut key)
                != ERROR_SUCCESS
            {
                return names;
            }
            loop {
                // The longest name possible.
                let mut name = [0u16; 256];
                let mut len = name.len() as u32;
                let result = RegEnumKeyExW(
                    key,
                    names.len() as u32,
                    name.as_mut_ptr(),
                    &mut len,
                    null(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                );
                if result != ERROR_SUCCESS {
                    break;
                }
                names.push(String::from_utf16_lossy(&name[..len as usize]));
            }
            RegCloseKey(key);
        }
        names
    }

    fn value(key: &str, name: &str, kind: u32, buffer: *mut c_void, mut len: u32) -> Option<u32> {
        // SAFETY: strings are NUL terminated, and callers pass the length of the buffer in bytes.
        let result = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                wide(key).as_ptr(),
                wide(name).as_ptr(),
                kind,
                null_mut(),
                buffer,
                &mut len,
            )
        };
        (result == ERROR_SUCCESS).then_some(len)
    }

    pub fn string(key: &str, name: &str) -> Option<String> {
        let mut buffer = vec![0u16; 4096];
        let size = size_of_val(&buffer[..]) as u32;
        let len = value(key, name, RRF_RT_REG_SZ, buffer.as_mut_ptr().cast(), size)?;
        // Without the NUL.
        let text = String::from_utf16_lossy(&buffer[..(len as usize / 2).saturating_sub(1)]);
        (!text.is_empty()).then_some(text)
    }

    pub fn number(key: &str, name: &str) -> Option<u32> {
        let mut number = 0u32;
        value(key, name, RRF_RT_REG_DWORD, (&raw mut number).cast(), 4)?;
        Some(number)
    }
}

/// Finds the system that a path belongs to, and the path within it. Case is significant there.
pub(crate) fn locate(path: &Path) -> Option<(String, String)> {
    let mut components = path.components();
    let Component::Prefix(prefix) = components.next()? else {
        return None;
    };
    let (Prefix::UNC(server, distro) | Prefix::VerbatimUNC(server, distro)) = prefix.kind() else {
        return None;
    };
    let is = |name: &str| server.eq_ignore_ascii_case(OsStr::new(name));
    if !is(SERVER) && !is(OLD_SERVER) {
        return None;
    }
    let mut inside = String::new();
    for component in components {
        match component {
            Component::RootDir => {}
            Component::Normal(name) => {
                inside.push('/');
                inside.extend(name.to_str()?.chars().map(to_linux));
            }
            _ => return None,
        }
    }
    if inside.is_empty() {
        inside.push('/');
    }
    Some((distro.to_str()?.to_owned(), inside))
}

/// Characters that Windows does not allow in names are moved to this range by the share.
const MOVED: u32 = 0xf000;

fn is_forbidden(char: char) -> bool {
    matches!(char, '\u{1}'..='\u{1f}' | '"' | '*' | ':' | '<' | '>' | '?' | '\\' | '|')
}

fn to_linux(char: char) -> char {
    let original = (char as u32).checked_sub(MOVED).and_then(char::from_u32);
    original.filter(|original| is_forbidden(*original)).unwrap_or(char)
}

fn to_windows(char: char) -> char {
    if is_forbidden(char) {
        char::from_u32(MOVED + char as u32).expect("the range is valid")
    } else if to_linux(char) != char {
        // Would be mistaken for the character that is moved here. Like names that are not valid
        // UTF-8, it can be displayed, but not deleted.
        char::REPLACEMENT_CHARACTER
    } else {
        char
    }
}

/// Runs a script in a system. The caller has to read all output.
fn start(distro: &str, user: Option<&str>, script: &str) -> io::Result<Child> {
    let mut command = Command::new("wsl.exe");
    command.args(["--distribution", distro]);
    if let Some(user) = user {
        command.args(["--user", user]);
    }
    command.args(["--exec", "sh"]).env("WSL_UTF8", "1");
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
    }
    let mut child = command.spawn()?;
    // Dropping it afterwards ends the input.
    child.stdin.take().expect("it is piped").write_all(script.as_bytes())?;
    Ok(child)
}

/// Runs a script and passes on its output until it ends or `cancel` is raised. Returns whether it
/// succeeded, and what it wrote about errors.
fn run(
    distro: &str,
    user: Option<&str>,
    script: &str,
    cancel: &Cancel,
    read: impl FnOnce(&mut dyn BufRead) -> io::Result<()>,
) -> io::Result<(bool, String)> {
    let mut child = start(distro, user, script)?;
    let stdout = child.stdout.take().expect("it is piped");
    let mut stderr = child.stderr.take().expect("it is piped");
    let child = Mutex::new(child);
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        // Reading waits for output, so it takes another thread to stop it.
        scope.spawn(|| {
            while !done.load(Relaxed) {
                if cancel.is_cancelled() {
                    child.lock().unwrap().kill().ok();
                    return;
                }
                std::thread::sleep(CANCEL_INTERVAL);
            }
        });
        let errors = scope.spawn(move || {
            let mut errors = Vec::new();
            stderr.read_to_end(&mut errors).ok();
            String::from_utf8_lossy(&errors).into_owned()
        });
        let mut stdout = BufReader::with_capacity(1 << 18, stdout);
        let result = read(&mut stdout);
        // Whatever was not read keeps the program from ending.
        drop(stdout);
        let errors = errors.join().expect("reading does not panic");
        let status = loop {
            // Not `wait`, which would keep the other thread from stopping it.
            let status = child.lock().unwrap().try_wait();
            match status {
                Ok(None) => std::thread::sleep(Duration::from_millis(5)),
                Ok(Some(status)) => break Ok(status),
                Err(error) => break Err(error),
            }
        };
        done.store(true, Relaxed);
        result?;
        Ok((status?.success(), errors))
    })
}

/// Lists all files, and before that the number of files that exist. As root, because the user may not
/// see everything that takes up space. `-xdev` leaves out the drives of Windows, among others.
///
/// WSL often forgets what it has read, and then one `find` mostly waits for the disk. Others therefore
/// run ahead in parallel, starting from two levels of folders. They only look for files that are
/// impossibly large, which makes Linux read, and remember, what the first one needs.
const LIST: &str = r#"export LC_ALL=C
stat -f -c '%c %d' /
for depth in 7 4; do
    find / -xdev -mindepth $depth -maxdepth $depth -type d -print0 |
        xargs -0 -P 12 -n 16 sh -c 'exec find "$@" -xdev -size +99999G' sh
done < /dev/null > /dev/null 2>&1 &
exec find / -xdev -printf '%y\t%b\t%T@\t%i\t%n\t%m\t%P\0'
"#;

/// Lists the content of a system, with ids starting at 0. Returns `None` if that is not possible.
pub(crate) fn scan(
    distro: &Distro,
    progress: &Arc<ScanProgress>,
    share: Weight,
) -> Option<Vec<Listing>> {
    let mut builder = Builder::default();
    let mut left = share;
    // Files that vanish in the meantime are reported as errors, so only the output matters.
    let result = run(&distro.name, Some("root"), LIST, &progress.cancel, |output| {
        let mut line = String::new();
        output.read_line(&mut line)?;
        let mut numbers = line.split_whitespace().filter_map(|number| number.parse::<u64>().ok());
        let used = match (numbers.next(), numbers.next()) {
            (Some(total), Some(free)) => total.saturating_sub(free),
            _ => 0,
        };
        let step = used / 100 + 1;
        let (_, step_weight) = share.split(100);
        let mut record = Vec::new();
        let (mut count, mut files) = (0, 0);
        loop {
            record.clear();
            output.read_until(0, &mut record)?;
            // Without the end, the output was cut off.
            let Some(record) = record.strip_suffix(&[0]) else {
                break;
            };
            files += u64::from(builder.add(record));
            count += 1;
            if count % step == 0 {
                let weight = left.take(step_weight);
                // The size was already counted with the virtual disk.
                progress.add_folder(files, 0, weight);
                files = 0;
            }
        }
        progress.add_folder(files, 0, Weight::default());
        Ok(())
    });
    progress.add_folder(0, 0, left);
    result.ok()?;
    builder.finish()
}

/// Turns the output of `find`, which lists each folder before its content, into listings.
#[derive(Default)]
struct Builder {
    done: Vec<Listing>,
    /// The current folder and those around it, with the length of their paths.
    open: Vec<(usize, Listing)>,
    path: Vec<u8>,
    next_id: u32,
    folders: std::collections::HashSet<NonZeroU64>,
}

impl Builder {
    /// Returns whether it was a file.
    fn add(&mut self, record: &[u8]) -> bool {
        self.try_add(record).unwrap_or(false)
    }

    fn try_add(&mut self, record: &[u8]) -> Option<bool> {
        let mut fields = record.splitn(7, |byte| *byte == b'\t');
        let is_dir = fields.next()? == b"d";
        let mut number = || -> Option<u64> {
            let text = std::str::from_utf8(fields.next()?).ok()?;
            // Times have a fraction.
            Some(text.split('.').next()?.parse().unwrap_or(0))
        };
        let (blocks, modified) = (number()?, number()?);
        let (inode, links, mode) = (NonZeroU64::new(number()?), number()?, fields.next()?);
        let mode = u32::from_str_radix(std::str::from_utf8(mode).ok()?, 8).ok()?;
        let path = fields.next()?;

        // The same folder in another place is a mount of it, and must not count twice.
        let is_new = !is_dir || self.folders.insert(inode?);
        if path.is_empty() {
            self.enter(0);
            return Some(false);
        }
        let name_start = path.iter().rposition(|byte| *byte == b'/').map_or(0, |slash| slash + 1);
        let parent = &path[..name_start.saturating_sub(1)];
        while self.open.last().is_some_and(|(len, _)| self.path[..*len] != *parent) {
            self.close();
        }
        let (_, listing) = self.open.last_mut()?;

        let start = listing.names.len() as u32;
        let name = String::from_utf8_lossy(&path[name_start..]);
        listing.names.extend(name.chars().map(to_windows));
        let descend = is_dir && is_new;
        listing.entries.push(Entry {
            name: start..listing.names.len() as u32,
            size: if is_dir { 0 } else { blocks * 512 },
            modified: modified.min(u32::MAX.into()) as u32,
            entry_type: if is_dir { EntryType::Dir } else { EntryType::File },
            executable: !is_dir && mode & 0o111 != 0,
            inode,
            hard_linked: !is_dir && links > 1,
            listing: descend.then_some(self.next_id),
        });
        if descend {
            self.path.clear();
            self.path.extend_from_slice(path);
            self.enter(path.len());
        }
        Some(!is_dir)
    }

    fn enter(&mut self, path_len: usize) {
        let listing =
            Listing { id: self.next_id, volume: 0, names: String::new(), entries: Vec::new() };
        self.next_id += 1;
        self.open.push((path_len, listing));
    }

    fn close(&mut self) {
        self.done.extend(self.open.pop().map(|(_, listing)| listing));
    }

    fn finish(mut self) -> Option<Vec<Listing>> {
        while !self.open.is_empty() {
            self.close();
        }
        self.done.sort_unstable_by_key(|listing| listing.id);
        // Even an empty system has some files.
        self.done.first().is_some_and(|root| !root.entries.is_empty()).then_some(self.done)
    }
}

fn deletion_script(path: &str) -> String {
    let quoted = path.replace('\'', r"'\''");
    // Neither starts on nor continues to other file systems, such as the drives of Windows.
    format!(
        r#"export LC_ALL=C
path='{quoted}'
# Refuse parents replaced by symlinks after the scan. Preserve trailing newlines.
parent=${{path%/*}}
[ -n "$parent" ] || parent=/
[ "$(realpath -e -- "$parent" && printf .)" = "$parent
." ] || exit 1
device=$(stat -c %d -- "$path") || exit 1
if [ "$device" != "$(stat -c %d /)" ]; then
    echo 'This is on another file system' >&2
    exit 1
fi
exec rm -rfv --one-file-system -- "$path"
"#
    )
}

/// Deletes a file or folder of a system permanently, with the rights of its default user.
pub(crate) fn delete(distro: &str, path: &str, progress: &DeleteProgress) -> Outcome {
    let script = deletion_script(path);
    let result = run(distro, None, &script, &progress.cancel, |output| {
        let mut line = Vec::new();
        while output.read_until(b'\n', &mut line)? > 0 {
            if line.starts_with(b"removed ") && !line.starts_with(b"removed directory ") {
                progress.add(1);
            }
            line.clear();
        }
        Ok(())
    });
    match result {
        Ok((true, _)) => Outcome::Deleted,
        _ if progress.cancel.is_cancelled() => Outcome::Cancelled,
        Ok((false, errors)) => {
            let first = errors.lines().find(|line| !line.trim().is_empty());
            Outcome::Failed(first.unwrap_or("WSL could not delete it").trim().to_owned())
        }
        Err(error) => Outcome::Failed(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_listings_from_find() {
        let mut builder = Builder::default();
        let mut files = 0;
        for (kind, blocks, inode, links, mode, path) in [
            ("d", 8, 2, 4, "755", ""),
            ("d", 8, 3, 3, "755", "home"),
            ("d", 8, 4, 2, "755", "home/a"),
            ("f", 16, 5, 2, "644", "home/a/x:y"),
            // Shares the beginning of its name with its neighbour.
            ("d", 8, 6, 2, "755", "home/ab"),
            ("f", 8, 7, 1, "755", "home/ab/tab\tnew\nline"),
            ("f", 24, 8, 1, "644", "home/last"),
            // The first folder again, mounted elsewhere.
            ("d", 8, 3, 3, "755", "mount"),
            ("f", 24, 8, 1, "644", "mount/last"),
        ] {
            let record =
                format!("{kind}\t{blocks}\t1700000000.5\t{inode}\t{links}\t{mode}\t{path}");
            files += u32::from(builder.add(record.as_bytes()));
        }
        assert!(!builder.add(b"garbage"));
        let listings = builder.finish().unwrap();
        assert_eq!(files, 3);
        let names = |id: usize| -> Vec<_> {
            let listing: &Listing = &listings[id];
            listing.entries.iter().map(|entry| listing.name(entry).unwrap()).collect()
        };
        assert_eq!(listings.len(), 4);
        assert_eq!(names(0), ["home", "mount"]);
        assert_eq!(names(1), ["a", "ab", "last"]);
        assert_eq!(names(2), ["x\u{f03a}y"]);
        assert_eq!(names(3), ["tab\u{f009}new\u{f00a}line"]);
        assert_eq!(listings[0].entries[1].listing, None);
        let entry = &listings[2].entries[0];
        assert_eq!((entry.size, entry.modified, entry.hard_linked), (8192, 1_700_000_000, true));
        assert!(listings[3].entries[0].executable && !entry.executable);
        assert!(Builder::default().finish().is_none());
    }

    #[test]
    fn names_are_translated_without_ambiguity() {
        for name in ["plain", "a\\b", "c:d", "q?*", "new\nline", "ü"] {
            let moved: String = name.chars().map(to_windows).collect();
            assert_eq!(moved.chars().map(to_linux).collect::<String>(), name);
        }
        assert_eq!(to_windows('\u{f03a}'), char::REPLACEMENT_CHARACTER);
        // Used by icon fonts, but not by the share.
        assert_eq!(to_windows('\u{f0a0}'), '\u{f0a0}');
    }

    #[cfg(windows)]
    #[test]
    fn locates_paths() {
        let located = |path: &str| locate(Path::new(path));
        let some = |path: &str| Some(("Ubuntu".to_owned(), path.to_owned()));
        assert_eq!(located(r"\\wsl.localhost\Ubuntu\"), some("/"));
        assert_eq!(located(r"\\wsl$\Ubuntu\home\Me"), some("/home/Me"));
        assert_eq!(
            located("\\\\?\\UNC\\WSL.localhost\\Ubuntu\\a\u{f05c}b\\dot."),
            some("/a\\b/dot.")
        );
        assert_eq!(located(r"\\server\share\x"), None);
        assert_eq!(located(r"C:\x"), None);
    }

    #[test]
    fn quotes_linux_names_as_data() {
        let script = deletion_script("/tmp/it's $(HOME) ");
        assert!(script.contains(r"path='/tmp/it'\''s $(HOME) '"));
    }
}
