//! Recognises files that can usually be deleted without losing anything.

use std::path::Path;

use crate::delete::TRASH;
use crate::tree::{NodeId, Tree};

/// Smaller findings are not worth the attention.
const MIN_SIZE: u64 = 1_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Trash,
    AppCaches,
    DeveloperCaches,
    Xcode,
    BuildOutput,
    NodeModules,
    Installers,
    Logs,
}

impl Category {
    pub const ALL: [Category; 8] = [
        Category::Trash,
        Category::AppCaches,
        Category::DeveloperCaches,
        Category::Xcode,
        Category::BuildOutput,
        Category::NodeModules,
        Category::Installers,
        Category::Logs,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::Trash => TRASH,
            Category::AppCaches => "App caches",
            Category::DeveloperCaches => "Package manager caches",
            Category::Xcode => "Xcode support files",
            Category::BuildOutput => "Build output",
            Category::NodeModules => "node_modules",
            Category::Installers => "Old installers",
            Category::Logs => "Logs",
        }
    }

    /// What deleting the files means for the user.
    pub fn consequence(self) -> &'static str {
        match self {
            Category::Trash => "Already thrown away. Deleting is final.",
            Category::AppCaches => "Recreated by apps. Quit them first.",
            Category::DeveloperCaches => "Downloaded again when needed.",
            Category::Xcode => "Rebuilt or copied again by Xcode.",
            Category::BuildOutput => "Recreated by the next build.",
            Category::NodeModules => "Restored by your package manager.",
            Category::Installers => "Check you no longer need them.",
            Category::Logs => "Only useful for troubleshooting.",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub category: Category,
    /// Largest first.
    pub nodes: Vec<NodeId>,
}

/// Folders below the home folder whose every child is a finding of its own.
#[cfg(not(windows))]
const HOME_FOLDERS: [(&str, Category); 10] = [
    (".Trash", Category::Trash),
    ("Library/Caches", Category::AppCaches),
    ("Library/Logs", Category::Logs),
    ("Library/Developer/Xcode/DerivedData", Category::Xcode),
    ("Library/Developer/Xcode/iOS DeviceSupport", Category::Xcode),
    ("Library/Developer/CoreSimulator/Caches", Category::Xcode),
    (".npm/_cacache", Category::DeveloperCaches),
    (".cargo/registry", Category::DeveloperCaches),
    (".gradle/caches", Category::DeveloperCaches),
    (".cache", Category::DeveloperCaches),
];

/// Folders below the home folder whose every child is a finding of its own.
#[cfg(windows)]
const HOME_FOLDERS: [(&str, Category); 14] = [
    ("AppData/Local/Temp", Category::AppCaches),
    ("AppData/Local/D3DSCache", Category::AppCaches),
    ("AppData/Local/NVIDIA/DXCache", Category::AppCaches),
    ("AppData/Local/Google/Chrome/User Data/Default/Cache", Category::AppCaches),
    ("AppData/Local/Microsoft/Edge/User Data/Default/Cache", Category::AppCaches),
    ("AppData/Local/CrashDumps", Category::Logs),
    ("AppData/Local/npm-cache", Category::DeveloperCaches),
    ("AppData/Local/Yarn/Cache", Category::DeveloperCaches),
    ("AppData/Local/pip/cache", Category::DeveloperCaches),
    ("AppData/Local/go-build", Category::DeveloperCaches),
    (".nuget/packages", Category::DeveloperCaches),
    (".cargo/registry", Category::DeveloperCaches),
    (".gradle/caches", Category::DeveloperCaches),
    (".cache", Category::DeveloperCaches),
];

#[cfg(windows)]
const INSTALLERS: &[&str] = &[".exe", ".msi", ".msix", ".iso"];
#[cfg(not(windows))]
const INSTALLERS: &[&str] = &[".dmg", ".pkg", ".xip", ".iso"];

/// Searches the tree for files that can be cleaned up, grouped in the order of [`Category::ALL`].
pub fn suggest(tree: &Tree, home: &Path) -> Vec<Suggestion> {
    let mut found: Vec<(Category, NodeId)> = Vec::new();
    for (path, category) in HOME_FOLDERS {
        if let Some(folder) = tree.find(&home.join(path)) {
            found.extend(tree.children(folder).iter().map(|child| (category, *child)));
        }
    }
    // Windows has a Recycle Bin on every drive, with a folder for each user.
    #[cfg(windows)]
    if let Some(root) = tree.root_path().ancestors().last()
        && let Some(bin) = tree.find(&root.join("$Recycle.Bin"))
    {
        let users = tree.children(bin).iter().filter(|user| tree.is_dir(**user));
        found.extend(
            users.flat_map(|user| tree.children(*user)).map(|child| (Category::Trash, *child)),
        );
    }
    for folder in homes_in_wsl(tree).iter().flat_map(|home| {
        CACHES_IN_LINUX.iter().filter_map(|path| {
            path.split('/').try_fold(*home, |folder, name| tree.child_named(folder, name))
        })
    }) {
        found.extend(tree.children(folder).iter().map(|child| (Category::DeveloperCaches, *child)));
    }
    if let Some(downloads) = tree.find(&home.join("Downloads")) {
        let children = tree.children(downloads).iter().copied();
        let installers = children.filter(|child| is_installer(tree, *child));
        found.extend(installers.map(|child| (Category::Installers, child)));
    }
    found.extend(
        tree.iter()
            .filter(|id| tree.size(*id) >= MIN_SIZE && tree.is_dir(*id))
            .filter_map(|id| Some((project_category(tree, id)?, id))),
    );

    found.retain(|(_, id)| tree.size(*id) >= MIN_SIZE);
    let outermost = tree.outermost(found.iter().map(|(_, id)| *id));
    // `outermost` is sorted, which makes the lookup below cheap.
    found.retain(|(_, id)| outermost.binary_search(id).is_ok());

    let groups = Category::ALL.into_iter().map(|category| {
        let of_category = found.iter().filter(|(other, _)| *other == category);
        let mut nodes: Vec<_> = of_category.map(|(_, id)| *id).collect();
        nodes.sort_unstable_by_key(|id| (std::cmp::Reverse(tree.size(*id)), *id));
        nodes.dedup();
        Suggestion { category, nodes }
    });
    groups.filter(|group| !group.nodes.is_empty()).collect()
}

/// Below the home folders of Linux.
const CACHES_IN_LINUX: [&str; 4] = [".cache", ".npm/_cacache", ".cargo/registry", ".gradle/caches"];

fn homes_in_wsl(tree: &Tree) -> Vec<NodeId> {
    let mut homes = Vec::new();
    for system in tree.mounts() {
        homes.extend(tree.child_named(system, "root"));
        let users = tree.child_named(system, "home").map(|home| tree.children(home));
        homes.extend(users.into_iter().flatten());
    }
    homes
}

fn is_installer(tree: &Tree, id: NodeId) -> bool {
    let name = tree.name(id).to_ascii_lowercase();
    INSTALLERS.iter().any(|extension| name.ends_with(extension))
}

/// Recognises generated folders of software projects. Names like `target` and `build` are common,
/// so they only count next to the build file that explains them.
fn project_category(tree: &Tree, id: NodeId) -> Option<Category> {
    let has_sibling = |names: &[&str]| {
        let parent = tree.parent(id);
        parent
            .is_some_and(|parent| names.iter().any(|name| tree.child_named(parent, name).is_some()))
    };
    match tree.name(id) {
        "node_modules" if has_sibling(&["package.json"]) => Some(Category::NodeModules),
        "target" if has_sibling(&["Cargo.toml", "pom.xml"]) => Some(Category::BuildOutput),
        "build" | ".gradle" if has_sibling(&["build.gradle", "build.gradle.kts"]) => {
            Some(Category::BuildOutput)
        }
        ".build" if has_sibling(&["Package.swift"]) => Some(Category::BuildOutput),
        ".next" if has_sibling(&["package.json"]) => Some(Category::BuildOutput),
        "__pycache__" => Some(Category::BuildOutput),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::testing::tree;

    const MB: u64 = 1_000_000;

    const HOME: &str = if cfg!(windows) { r"C:\Users\me" } else { "/Users/me" };

    fn suggestions(files: &[(&str, u64)]) -> Vec<(Category, Vec<String>)> {
        let tree = tree(HOME, files);
        let named = |id: &NodeId| {
            let path = tree.path(*id);
            path.strip_prefix(HOME).unwrap().to_str().unwrap().replace('\\', "/")
        };
        suggest(&tree, Path::new(HOME))
            .into_iter()
            .map(|group| (group.category, group.nodes.iter().map(named).collect()))
            .collect()
    }

    #[cfg(windows)]
    #[test]
    fn finds_known_locations_of_windows() {
        let found = suggestions(&[
            ("AppData/Local/Temp/big/x", 9 * MB),
            ("AppData/Local/Temp/tiny/x", 10),
            ("Downloads/Setup.EXE", 3 * MB),
            ("Downloads/thesis.pdf", 3 * MB),
        ]);
        let expected = [
            (Category::AppCaches, vec!["AppData/Local/Temp/big".to_owned()]),
            (Category::Installers, vec!["Downloads/Setup.EXE".to_owned()]),
        ];
        assert_eq!(found, expected);

        let tree = tree(r"C:\", &[("$Recycle.Bin/S-1-5-21/$R1/x", 2 * MB), ("other", 2 * MB)]);
        let found = suggest(&tree, Path::new(HOME));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].category, Category::Trash);
        assert_eq!(tree.path(found[0].nodes[0]), Path::new(r"C:\$Recycle.Bin\S-1-5-21\$R1"));
    }

    #[cfg(not(windows))]
    #[test]
    fn finds_known_locations_largest_first() {
        let found = suggestions(&[
            ("Library/Caches/small.app/x", 2 * MB),
            ("Library/Caches/big.app/x", 9 * MB),
            ("Library/Caches/tiny.app/x", 10),
            (".Trash/old.mov", 5 * MB),
            ("Downloads/Tool.DMG", 3 * MB),
            ("Downloads/thesis.pdf", 3 * MB),
        ]);
        assert_eq!(
            found,
            [
                (Category::Trash, vec![".Trash/old.mov".to_owned()]),
                (
                    Category::AppCaches,
                    vec![
                        "Library/Caches/big.app".to_owned(),
                        "Library/Caches/small.app".to_owned()
                    ]
                ),
                (Category::Installers, vec!["Downloads/Tool.DMG".to_owned()]),
            ]
        );
    }

    #[test]
    fn generated_folders_need_their_build_file() {
        let found = suggestions(&[
            ("rust/Cargo.toml", 1),
            ("rust/target/debug/app", 4 * MB),
            ("photos/target/portrait.png", 4 * MB),
            ("photos/build/house.png", 4 * MB),
        ]);
        assert_eq!(found, [(Category::BuildOutput, vec!["rust/target".to_owned()])]);
    }

    #[test]
    fn nested_findings_are_reported_once() {
        let found = suggestions(&[
            ("web/package.json", 1),
            ("web/node_modules/a/package.json", 1),
            ("web/node_modules/a/node_modules/b.js", 4 * MB),
        ]);
        assert_eq!(found, [(Category::NodeModules, vec!["web/node_modules".to_owned()])]);
    }
}
