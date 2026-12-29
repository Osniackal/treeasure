//! What users of each platform expect: keys, and the names of things.

/// A key binding with the main modifier of the platform. GPUI's `secondary-` does the same, but
/// only for bindings that are loaded at runtime.
macro_rules! shortcut {
    ($keys:literal) => {
        if cfg!(target_os = "macos") { concat!("cmd-", $keys) } else { concat!("ctrl-", $keys) }
    };
}
pub(crate) use shortcut;

const fn choose(macos: &'static str, windows: &'static str, other: &'static str) -> &'static str {
    if cfg!(target_os = "macos") {
        macos
    } else if cfg!(windows) {
        windows
    } else {
        other
    }
}

/// ⇧⌘R is `FullRescan` as well, which is why the others get a key of their own.
pub const REVEAL_KEY: &str = choose("cmd-shift-r", "ctrl-shift-e", "ctrl-shift-e");
pub const DELETE_KEY: &str = choose("cmd-backspace", "delete", "delete");

pub const REVEAL: &str =
    choose("Reveal in Finder", "Show in File Explorer", "Show in file manager");

pub const RESCAN_HINT: &str = choose("⌘R", "Ctrl+R", "Ctrl+R");
pub const ZOOM_OUT_HINT: &str = choose("⌘↑", "Ctrl+↑", "Ctrl+↑");
pub const ZOOM_IN_HINT: &str =
    choose("⌘↓ or double-click", "Ctrl+↓ or double-click", "Ctrl+↓ or double-click");
pub const REVEAL_HINT: &str = choose(
    "Show in Finder  ⇧⌘R",
    "Show in File Explorer  Ctrl+Shift+E",
    "Show in file manager  Ctrl+Shift+E",
);
pub const DELETE_HINT: &str = choose("⌘⌫", "Del", "Del");
