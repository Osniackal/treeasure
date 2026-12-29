//! The journal of changes that the system keeps for every volume: FSEvents on macOS, and the change
//! journal of NTFS on Windows, also known as USN journal.
//!
//! It survives restarts, and covers changes made while Treeasure was not running.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::progress::Cancel;

/// Reading the journal takes about this long per event of the whole system, see
/// `docs/benchmarks.md`. On Windows, positions count bytes instead, about 100 per event.
const TIME_PER_EVENT: Duration = Duration::from_nanos(if cfg!(windows) { 10 } else { 1000 });

/// How far before a position to start reading. The journal merges changes to a folder that follow each
/// other closely, and counts them as the first one. A change after the position can therefore be
/// recorded before it. The one of Windows has neither this problem nor entries at any position.
const OVERLAP: u64 = if cfg!(windows) { 0 } else { 10_000 };

/// A point in the history of a file system.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    /// Changes whenever the history is incomplete.
    journal: String,
    event: u64,
}

impl Position {
    /// The present, or `None` if any of the devices, which are those of a scan of `root`, has no
    /// journal.
    pub fn now(root: &Path, devices: &[u64]) -> Option<Self> {
        platform::now(root, devices).map(|(journal, event)| Self { journal, event })
    }

    /// Estimates how long it takes to replay what happened from here until `now`. Returns `None` if
    /// they do not belong to the same history.
    pub fn time_to_replay(&self, now: &Position) -> Option<Duration> {
        let events = now.event.checked_sub(self.event)?;
        let events = u32::try_from(events).unwrap_or(u32::MAX);
        (self.journal == now.journal).then(|| TIME_PER_EVENT * events)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Change {
    pub path: PathBuf,
    /// Whether subfolders may have changed too, without being mentioned.
    pub everything_below: bool,
}

impl Change {
    /// A change to the entries of a folder.
    pub fn content(path: PathBuf) -> Self {
        Self { path, everything_below: false }
    }
}

/// Lists changes below `root`. Returns `None` if the history is incomplete or takes longer than
/// `budget` to read.
///
/// The journal of macOS lags behind the file system by some milliseconds. To not miss what happened just now,
/// this writes a file below `scratch` and waits until the journal mentions it.
pub fn changes_since(
    root: &Path,
    since: &Position,
    scratch: &Path,
    budget: Duration,
    cancel: &Cancel,
) -> Option<Vec<Change>> {
    platform::changes_since(
        root,
        since.event.saturating_sub(OVERLAP).max(1),
        scratch,
        budget,
        cancel,
    )
}

#[cfg(target_os = "macos")]
mod platform {
    use std::ffi::{CStr, OsStr, c_char, c_void};
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr::{self, NonNull};
    use std::sync::mpsc::{self, RecvTimeoutError, Sender};
    use std::time::{Duration, Instant};

    use dispatch2::{DispatchQueue, DispatchRetained};
    use objc2_core_foundation::{CFArray, CFString, CFUUID};
    use objc2_core_services as fs;

    use super::Change;
    use crate::progress::Cancel;

    /// Name of the file that is written to find out how far the journal is, and of the folder it is
    /// in. Nothing else may be written there, as it would be mistaken for the marker.
    const MARKER: &str = "marker";

    /// How often to check whether the scan was cancelled.
    const CANCEL_INTERVAL: Duration = Duration::from_millis(50);

    pub fn now(_root: &Path, devices: &[u64]) -> Option<(String, u64)> {
        // Updates of macOS replace the system volume as a whole.
        let mut journal = os_build()?;
        for device in devices {
            // SAFETY: takes a plain integer.
            let uuid = unsafe { fs::FSEventsCopyUUIDForDevice(*device as libc::dev_t) }?;
            journal.push(' ');
            journal.push_str(&CFUUID::new_string(None, Some(&uuid))?.to_string());
        }
        // SAFETY: has no preconditions.
        Some((journal, unsafe { fs::FSEventsGetCurrentEventId() }))
    }

    fn os_build() -> Option<String> {
        let mut buffer = [0u8; 64];
        let mut len = buffer.len();
        // SAFETY: the kernel writes at most `len` bytes to the buffer.
        let result = unsafe {
            libc::sysctlbyname(
                c"kern.osversion".as_ptr(),
                buffer.as_mut_ptr().cast(),
                &mut len,
                ptr::null_mut(),
                0,
            )
        };
        let build = CStr::from_bytes_until_nul(&buffer).ok()?;
        (result == 0).then(|| build.to_string_lossy().into_owned())
    }

    enum Message {
        Change {
            change: Change,
            event: u64,
        },
        /// Everything up to the start of the stream was sent.
        HistoryDone,
        Incomplete,
    }

    pub fn changes_since(
        root: &Path,
        since: u64,
        scratch: &Path,
        budget: Duration,
        cancel: &Cancel,
    ) -> Option<Vec<Change>> {
        let deadline = Instant::now() + budget;
        let marker_folder = scratch.join(MARKER);
        std::fs::create_dir_all(&marker_folder).ok()?;
        let marker_folder = marker_folder.canonicalize().ok()?;
        // SAFETY: has no preconditions.
        let before_marker = unsafe { fs::FSEventsGetCurrentEventId() };
        let write_marker = || std::fs::write(marker_folder.join(MARKER), "").ok();
        write_marker()?;

        let (sender, receiver) = mpsc::channel();
        let stream = Stream::start(&[root, &marker_folder], since, sender)?;
        let mut changes = Vec::new();
        let (mut history_done, mut marker_seen) = (false, false);
        while !(history_done && marker_seen) {
            if cancel.is_cancelled() || Instant::now() > deadline {
                return None;
            }
            match receiver.recv_timeout(CANCEL_INTERVAL) {
                Ok(Message::Change { change, event }) => {
                    marker_seen |= event > before_marker && change.path == marker_folder;
                    changes.push(change);
                }
                Ok(Message::HistoryDone) => history_done = true,
                Ok(Message::Incomplete) => return None,
                // The marker may have been merged with the one of an earlier scan.
                Err(RecvTimeoutError::Timeout) => write_marker()?,
                Err(RecvTimeoutError::Disconnected) => return None,
            }
        }
        // Events are not necessarily in order, so also take those that came with the marker.
        // SAFETY: the stream was started.
        unsafe { fs::FSEventStreamFlushSync(stream.stream) };
        drop(stream);
        for message in receiver {
            match message {
                Message::Change { change, .. } => changes.push(change),
                Message::HistoryDone => {}
                Message::Incomplete => return None,
            }
        }
        Some(changes)
    }

    /// A running stream of events, which are sent to a channel.
    struct Stream {
        stream: fs::FSEventStreamRef,
        queue: DispatchRetained<DispatchQueue>,
        /// Used by the callback, so it has to outlive the stream.
        sender: *mut Sender<Message>,
    }

    impl Stream {
        fn start(folders: &[&Path], since: u64, sender: Sender<Message>) -> Option<Self> {
            let folders: Vec<_> = folders
                .iter()
                .map(|folder| folder.to_str().map(CFString::from_str))
                .collect::<Option<_>>()?;
            let paths = CFArray::from_retained_objects(&folders);
            let queue = DispatchQueue::new("treeasure.journal", None);
            let sender = Box::into_raw(Box::new(sender));
            let mut context = fs::FSEventStreamContext {
                version: 0,
                info: sender.cast(),
                retain: None,
                release: None,
                copyDescription: None,
            };
            // SAFETY: the context is copied, `paths` holds strings, and `sender` is only freed
            // after the last callback.
            let stream = unsafe {
                fs::FSEventStreamCreate(
                    None,
                    Some(on_events),
                    &mut context,
                    paths.as_opaque(),
                    since,
                    0.0,
                    fs::kFSEventStreamCreateFlagNoDefer,
                )
            };
            if stream.is_null() {
                // SAFETY: nothing else refers to it.
                drop(unsafe { Box::from_raw(sender) });
                return None;
            }
            let stream = Self { stream, queue, sender };
            // SAFETY: the stream is valid and not started yet.
            unsafe {
                fs::FSEventStreamSetDispatchQueue(stream.stream, Some(&stream.queue));
                fs::FSEventStreamStart(stream.stream).then_some(stream)
            }
        }
    }

    impl Drop for Stream {
        fn drop(&mut self) {
            // SAFETY: the stream is valid. After it is invalidated no callback starts, and passing
            // through the serial queue waits for one that is still running.
            unsafe {
                fs::FSEventStreamStop(self.stream);
                fs::FSEventStreamInvalidate(self.stream);
                fs::FSEventStreamRelease(self.stream);
                self.queue.exec_sync(|| {});
                drop(Box::from_raw(self.sender));
            }
        }
    }

    unsafe extern "C-unwind" fn on_events(
        _stream: fs::ConstFSEventStreamRef,
        sender: *mut c_void,
        count: usize,
        paths: NonNull<c_void>,
        flags: NonNull<fs::FSEventStreamEventFlags>,
        ids: NonNull<fs::FSEventStreamEventId>,
    ) {
        // SAFETY: `sender` is the one passed to the stream, and without
        // `kFSEventStreamCreateFlagUseCFTypes`, `paths` is an array of C strings. All arrays have
        // `count` elements.
        let (sender, paths, flags, ids) = unsafe {
            (
                &*sender.cast::<Sender<Message>>(),
                std::slice::from_raw_parts(paths.cast::<*const c_char>().as_ptr(), count),
                std::slice::from_raw_parts(flags.as_ptr(), count),
                std::slice::from_raw_parts(ids.as_ptr(), count),
            )
        };
        for ((path, flags), id) in paths.iter().zip(flags).zip(ids) {
            // SAFETY: see above.
            let path = unsafe { CStr::from_ptr(*path) };
            // The receiver is gone if the scan was cancelled.
            let _ = sender.send(message(path, *flags, *id));
        }
    }

    fn message(path: &CStr, flags: u32, event: u64) -> Message {
        if flags & fs::kFSEventStreamEventFlagHistoryDone != 0 {
            return Message::HistoryDone;
        }
        if flags & fs::kFSEventStreamEventFlagEventIdsWrapped != 0 {
            return Message::Incomplete;
        }
        let recursive = fs::kFSEventStreamEventFlagMustScanSubDirs
            | fs::kFSEventStreamEventFlagMount
            | fs::kFSEventStreamEventFlagUnmount;
        let path = Path::new(OsStr::from_bytes(path.to_bytes())).to_owned();
        Message::Change { change: Change { path, everything_below: flags & recursive != 0 }, event }
    }
}

#[cfg(windows)]
#[path = "journal_windows.rs"]
mod platform;

#[cfg(not(any(target_os = "macos", windows)))]
mod platform {
    use std::path::Path;
    use std::time::Duration;

    use super::Change;
    use crate::progress::Cancel;

    pub fn now(_root: &Path, _devices: &[u64]) -> Option<(String, u64)> {
        None
    }

    pub fn changes_since(
        _root: &Path,
        _since: u64,
        _scratch: &Path,
        _budget: Duration,
        _cancel: &Cancel,
    ) -> Option<Vec<Change>> {
        None
    }
}
