//! What the user can choose, kept in a text file with a `name=value` per line.

use std::io;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Whether to show the files inside of WSL instead of the virtual disk that holds them.
    pub wsl_files: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { wsl_files: true }
    }
}

impl Settings {
    /// Uses the defaults for whatever is missing or damaged.
    pub fn load(home: &Path) -> Self {
        Self::parse(&std::fs::read_to_string(file(home)).unwrap_or_default())
    }

    pub fn save(&self, home: &Path) -> io::Result<()> {
        let file = file(home);
        std::fs::create_dir_all(file.parent().expect("the file is in a folder"))?;
        std::fs::write(file, self.format())
    }

    fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        for (name, value) in text.lines().filter_map(|line| line.split_once('=')) {
            if name.trim() == "wsl_files"
                && let Ok(value) = value.trim().parse()
            {
                settings.wsl_files = value;
            }
        }
        settings
    }

    fn format(&self) -> String {
        format!("wsl_files={}\n", self.wsl_files)
    }
}

fn file(home: &Path) -> PathBuf {
    let folder = if cfg!(windows) { "AppData/Roaming" } else { "Library/Application Support" };
    home.join(folder).join("Treeasure/settings.txt")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_saving_and_damage() {
        let home = tempfile::tempdir().unwrap();
        assert!(Settings::load(home.path()).wsl_files);
        let changed = Settings { wsl_files: false };
        changed.save(home.path()).unwrap();
        assert_eq!(Settings::load(home.path()), changed);
        assert_eq!(Settings::parse("nonsense\nwsl_files=perhaps\n=\n"), Settings::default());
    }
}
