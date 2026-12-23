//! State of looking through a finished scan: zoom, selection, expanded folders and findings.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use crate::cleanup::{self, Suggestion};
use crate::delete::{Outcome, Target, is_in_trash, is_protected};
use crate::kind::Kind;
use crate::scan::Scan;
use crate::tree::{NodeId, Tree};

const LARGEST_FILES: usize = 500;

/// A visible line of the folder outline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub node: NodeId,
    pub depth: u16,
}

/// What a deletion of the current selection would involve.
#[derive(Clone, Debug)]
pub struct DeletePlan {
    pub nodes: Vec<NodeId>,
    pub targets: Vec<Target>,
    pub size: u64,
    /// Selected items that are left out because deleting them would do damage.
    pub protected: Vec<PathBuf>,
    /// Whether an item is in the Trash already, leaving permanent deletion as the only option.
    pub in_trash: bool,
}

pub struct Browse {
    tree: Tree,
    home: PathBuf,
    unreadable: Vec<PathBuf>,
    zoom: NodeId,
    selection: BTreeSet<NodeId>,
    /// The node that keyboard navigation starts from.
    cursor: Option<NodeId>,
    expanded: HashSet<NodeId>,
    rows: Vec<Row>,
    kinds: Vec<(Kind, u64)>,
    largest: Vec<NodeId>,
    suggestions: Vec<Suggestion>,
    revision: u64,
}

impl Browse {
    /// Analyses the scan, which takes a moment for large trees.
    pub fn new(scan: Scan, home: PathBuf) -> Self {
        let mut browse = Self {
            tree: scan.tree,
            home,
            unreadable: scan.unreadable,
            zoom: NodeId::ROOT,
            selection: BTreeSet::new(),
            cursor: None,
            expanded: HashSet::from([NodeId::ROOT]),
            rows: Vec::new(),
            kinds: Vec::new(),
            largest: Vec::new(),
            suggestions: Vec::new(),
            revision: 0,
        };
        browse.analyse();
        browse
    }

    fn analyse(&mut self) {
        self.kinds = self.tree.size_by_kind();
        self.largest = self.tree.largest_files(LARGEST_FILES);
        self.suggestions = cleanup::suggest(&self.tree, &self.home);
        self.update_rows();
        self.revision += 1;
    }

    fn update_rows(&mut self) {
        self.rows.clear();
        let mut pending = vec![Row { node: NodeId::ROOT, depth: 0 }];
        while let Some(row) = pending.pop() {
            self.rows.push(row);
            if self.expanded.contains(&row.node) {
                let children = self.tree.children(row.node).iter().rev();
                pending.extend(children.map(|node| Row { node: *node, depth: row.depth + 1 }));
            }
        }
    }

    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn unreadable(&self) -> &[PathBuf] {
        &self.unreadable
    }

    pub fn kinds(&self) -> &[(Kind, u64)] {
        &self.kinds
    }

    pub fn largest(&self) -> &[NodeId] {
        &self.largest
    }

    pub fn suggestions(&self) -> &[Suggestion] {
        &self.suggestions
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Changes whenever the tree does.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn zoom(&self) -> NodeId {
        self.zoom
    }

    /// Zooms to a folder, or to the folder holding a file.
    pub fn zoom_to(&mut self, node: NodeId) {
        let is_dir = self.tree.is_dir(node);
        self.zoom = if is_dir { node } else { self.tree.parent(node).unwrap_or(NodeId::ROOT) };
    }

    /// Zooms one level closer to `node`, which lies somewhere below the current folder.
    pub fn zoom_towards(&mut self, node: NodeId) {
        let lineage = self.tree.lineage(node);
        let current = lineage.iter().position(|id| *id == self.zoom);
        if let Some(next) = current.and_then(|current| lineage.get(current + 1))
            && self.tree.is_dir(*next)
        {
            self.zoom = *next;
        }
    }

    pub fn zoom_out(&mut self) {
        self.zoom = self.tree.parent(self.zoom).unwrap_or(NodeId::ROOT);
    }

    pub fn cursor(&self) -> Option<NodeId> {
        self.cursor
    }

    pub fn is_selected(&self, node: NodeId) -> bool {
        self.selection.contains(&node)
    }

    pub fn selection(&self) -> &BTreeSet<NodeId> {
        &self.selection
    }

    pub fn selected_size(&self) -> u64 {
        let outermost = self.tree.outermost(self.selection.iter().copied());
        outermost.iter().map(|id| self.tree.size(*id)).sum()
    }

    pub fn clear_selection(&mut self) {
        self.selection.clear();
        self.cursor = None;
    }

    pub fn select(&mut self, node: NodeId) {
        self.selection = BTreeSet::from([node]);
        self.cursor = Some(node);
    }

    pub fn toggle_selected(&mut self, node: NodeId) {
        if !self.selection.remove(&node) {
            self.selection.insert(node);
        }
        self.cursor = Some(node);
    }

    /// Selects all nodes, or deselects them if they all are selected already.
    pub fn toggle_all(&mut self, nodes: &[NodeId]) {
        if nodes.iter().all(|node| self.selection.contains(node)) {
            for node in nodes {
                self.selection.remove(node);
            }
        } else {
            self.selection.extend(nodes);
        }
    }

    pub fn is_expanded(&self, node: NodeId) -> bool {
        self.expanded.contains(&node)
    }

    pub fn set_expanded(&mut self, node: NodeId, expanded: bool) {
        let changed = if expanded && self.tree.is_dir(node) {
            self.expanded.insert(node)
        } else {
            self.expanded.remove(&node)
        };
        if changed {
            self.update_rows();
        }
    }

    /// Makes the node visible in the outline and returns its row.
    pub fn reveal(&mut self, node: NodeId) -> Option<usize> {
        let lineage = self.tree.lineage(node);
        let before = self.expanded.len();
        self.expanded.extend(&lineage[..lineage.len() - 1]);
        if self.expanded.len() != before {
            self.update_rows();
        }
        self.row_of(node)
    }

    fn row_of(&self, node: NodeId) -> Option<usize> {
        self.rows.iter().position(|row| row.node == node)
    }

    /// Moves the cursor through the outline and returns its new row.
    pub fn move_cursor(&mut self, by: isize) -> usize {
        let current = self.cursor.and_then(|node| self.row_of(node));
        let row = match current {
            Some(row) => row.saturating_add_signed(by).min(self.rows.len() - 1),
            None => 0,
        };
        self.select(self.rows[row].node);
        row
    }

    /// Expands the folder under the cursor.
    pub fn expand_cursor(&mut self) {
        if let Some(node) = self.cursor {
            self.set_expanded(node, true);
        }
    }

    /// Collapses the folder under the cursor, or moves to its parent if there is nothing to
    /// collapse. Returns the row of the cursor.
    pub fn collapse_cursor(&mut self) -> Option<usize> {
        let node = self.cursor?;
        if self.is_expanded(node) {
            self.set_expanded(node, false);
        } else {
            self.select(self.tree.parent(node)?);
        }
        self.row_of(self.cursor?)
    }

    pub fn plan_delete(&self) -> DeletePlan {
        let mut plan = DeletePlan {
            nodes: Vec::new(),
            targets: Vec::new(),
            size: 0,
            protected: Vec::new(),
            in_trash: false,
        };
        let mut nodes = self.tree.outermost(self.selection.iter().copied());
        nodes.sort_by_key(|id| std::cmp::Reverse(self.tree.size(*id)));
        for node in nodes {
            let path = self.tree.path(node);
            if node == NodeId::ROOT || is_protected(&path, &self.home) {
                plan.protected.push(path);
                continue;
            }
            plan.in_trash |= is_in_trash(&path, &self.home);
            plan.size += self.tree.size(node);
            plan.targets.push(Target { path, files: self.tree.files(node) });
            plan.nodes.push(node);
        }
        plan
    }

    /// Takes everything that was deleted out of the tree. Returns the size of it.
    pub fn apply_outcomes(&mut self, nodes: &[NodeId], outcomes: &[Outcome]) -> u64 {
        let mut removed = 0;
        for (node, outcome) in nodes.iter().zip(outcomes) {
            if *outcome == Outcome::Deleted && !self.tree.is_removed(*node) {
                removed += self.tree.size(*node);
                self.tree.remove(*node);
            }
        }
        while self.tree.is_removed(self.zoom) {
            self.zoom_out();
        }
        let tree = &self.tree;
        self.selection.retain(|node| !tree.is_removed(*node));
        self.expanded.retain(|node| !tree.is_removed(*node));
        self.cursor = self.cursor.filter(|node| !tree.is_removed(*node));
        self.analyse();
        removed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::testing::tree;

    fn browse() -> Browse {
        let files = [
            ("Documents/old/a.pdf", 300),
            ("Documents/b.pdf", 100),
            ("film.mov", 900),
            (".Trash/junk", 50),
        ];
        let scan = Scan { tree: tree("/Users/me", &files), unreadable: Vec::new() };
        Browse::new(scan, PathBuf::from("/Users/me"))
    }

    fn find(browse: &Browse, path: &str) -> NodeId {
        browse.tree().find(&Path::new("/Users/me").join(path)).unwrap()
    }

    fn row_names(browse: &Browse) -> Vec<&str> {
        browse.rows().iter().map(|row| browse.tree().name(row.node)).collect()
    }

    #[test]
    fn zooms_step_by_step_and_back() {
        let mut browse = browse();
        let file = find(&browse, "Documents/old/a.pdf");
        browse.zoom_towards(file);
        assert_eq!(browse.zoom(), find(&browse, "Documents"));
        browse.zoom_towards(file);
        assert_eq!(browse.zoom(), find(&browse, "Documents/old"));
        browse.zoom_towards(file);
        assert_eq!(browse.zoom(), find(&browse, "Documents/old"));
        browse.zoom_out();
        browse.zoom_out();
        browse.zoom_out();
        assert_eq!(browse.zoom(), NodeId::ROOT);
        browse.zoom_to(file);
        assert_eq!(browse.zoom(), find(&browse, "Documents/old"));
    }

    #[test]
    fn outline_expands_and_reveals() {
        let mut browse = browse();
        assert_eq!(row_names(&browse), ["me", "film.mov", "Documents", ".Trash"]);
        let file = find(&browse, "Documents/old/a.pdf");
        assert_eq!(browse.reveal(file), Some(4));
        assert_eq!(
            row_names(&browse),
            ["me", "film.mov", "Documents", "old", "a.pdf", "b.pdf", ".Trash"]
        );
        browse.set_expanded(find(&browse, "Documents"), false);
        assert_eq!(browse.rows().len(), 4);
    }

    #[test]
    fn keyboard_moves_through_the_outline() {
        let mut browse = browse();
        browse.move_cursor(1);
        assert_eq!(browse.cursor(), Some(NodeId::ROOT));
        assert_eq!(browse.move_cursor(2), 2);
        browse.expand_cursor();
        assert_eq!(browse.move_cursor(1), 3);
        assert_eq!(browse.collapse_cursor(), Some(2));
        assert_eq!(browse.collapse_cursor(), Some(2));
        assert_eq!(browse.rows().len(), 4);
        assert_eq!(browse.move_cursor(100), 3);
        assert_eq!(browse.move_cursor(-100), 0);
    }

    #[test]
    fn plan_leaves_out_protected_and_nested_items() {
        let mut browse = browse();
        for path in ["Documents", "film.mov"] {
            browse.toggle_selected(find(&browse, path));
        }
        let plan = browse.plan_delete();
        assert_eq!(plan.protected, [PathBuf::from("/Users/me/Documents")]);
        assert_eq!(plan.nodes, [find(&browse, "film.mov")]);
        assert_eq!(plan.size, 900);
        assert!(!plan.in_trash);

        browse.clear_selection();
        browse.toggle_selected(find(&browse, "Documents/old/a.pdf"));
        browse.toggle_selected(find(&browse, "Documents/old"));
        assert_eq!(browse.selected_size(), 300);
        assert_eq!(browse.plan_delete().targets.len(), 1);

        browse.select(find(&browse, ".Trash/junk"));
        assert!(browse.plan_delete().in_trash);
    }

    #[test]
    fn deleting_updates_everything_that_refers_to_the_nodes() {
        let mut browse = browse();
        let (old, film) = (find(&browse, "Documents/old"), find(&browse, "film.mov"));
        browse.zoom_to(old);
        browse.reveal(old);
        browse.toggle_all(&[old, film]);
        let revision = browse.revision();

        let outcomes = [Outcome::Deleted, Outcome::Failed("busy".into())];
        assert_eq!(browse.apply_outcomes(&[old, film], &outcomes), 300);
        assert_eq!(browse.zoom(), find(&browse, "Documents"));
        assert_eq!(browse.selection().iter().collect::<Vec<_>>(), [&film]);
        assert_ne!(browse.revision(), revision);
        assert!(!row_names(&browse).contains(&"old"));
        assert_eq!(browse.tree().size(NodeId::ROOT), 1050);
    }

    #[test]
    fn toggling_a_group_selects_then_deselects() {
        let mut browse = browse();
        let nodes = [find(&browse, "film.mov"), find(&browse, "Documents")];
        browse.select(nodes[0]);
        browse.toggle_all(&nodes);
        assert_eq!(browse.selection().len(), 2);
        browse.toggle_all(&nodes);
        assert!(browse.selection().is_empty());
    }
}
