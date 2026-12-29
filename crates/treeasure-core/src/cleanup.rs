//! Recognises files that can usually be deleted without losing anything.

use std::path::Path;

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
            Category::Trash => "Trash",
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

/// Searches the tree for files that can be cleaned up, grouped in the order of [`Category::ALL`].
pub fn suggest(tree: &Tree, home: &Path) -> Vec<Suggestion> {
    let mut found: Vec<(Category, NodeId)> = Vec::new();
    for (path, category) in HOME_FOLDERS {
        if let Some(folder) = tree.find(&home.join(path)) {
            found.extend(tree.children(folder).iter().map(|child| (category, *child)));
        }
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

fn is_installer(tree: &Tree, id: NodeId) -> bool {
    let name = tree.name(id).to_ascii_lowercase();
    [".dmg", ".pkg", ".xip", ".iso"].iter().any(|extension| name.ends_with(extension))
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

    fn suggestions(files: &[(&str, u64)]) -> Vec<(Category, Vec<String>)> {
        let tree = tree("/Users/me", files);
        let named = |id: &NodeId| tree.path(*id).to_str().unwrap().replace("/Users/me/", "");
        suggest(&tree, Path::new("/Users/me"))
            .into_iter()
            .map(|group| (group.category, group.nodes.iter().map(named).collect()))
            .collect()
    }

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
