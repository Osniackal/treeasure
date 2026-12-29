//! State of looking through a finished scan: zoom, selection, expanded folders and findings.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use crate::cleanup::{self, Suggestion};
use crate::composition::Composition;
use crate::delete::{Outcome, Target, is_in_trash, is_protected};
use crate::scan::Scan;
use crate::tree::{NodeId, Tree};
use crate::wsl;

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
    /// Whether an item is in WSL, which has no Recycle Bin.
    pub in_wsl: bool,
}

impl DeletePlan {
    /// Whether the items can be moved to the Trash instead of deleting them permanently.
    pub fn can_use_trash(&self) -> bool {
        !self.targets.is_empty() && !self.in_trash && !self.in_wsl
    }
}

pub struct Browse {
    tree: Tree,
    home: PathBuf,
    unreadable: Vec<PathBuf>,
    zoom: NodeId,
    selection: BTreeSet<NodeId>,
    selected_size: u64,
    /// The node that keyboard navigation starts from.
    cursor: Option<NodeId>,
    /// Where ranges start.
    anchor: Option<NodeId>,
    /// The nodes added by the last range, which the next one from the same anchor replaces.
    range: Vec<NodeId>,
    expanded: HashSet<NodeId>,
    rows: Vec<Row>,
    composition: Composition,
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
            selected_size: 0,
            cursor: None,
            anchor: None,
            range: Vec::new(),
            expanded: HashSet::from([NodeId::ROOT]),
            rows: Vec::new(),
            composition: Composition::default(),
            largest: Vec::new(),
            suggestions: Vec::new(),
            revision: 0,
        };
        browse.analyse();
        browse
    }

    fn analyse(&mut self) {
        self.update_composition();
        self.largest = self.tree.largest_files(LARGEST_FILES);
        self.suggestions = cleanup::suggest(&self.tree, &self.home);
        self.update_rows();
        self.revision += 1;
    }

    fn update_composition(&mut self) {
        self.composition = Composition::new(self.tree.size_by_kind(self.zoom));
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

    /// What the current folder consists of.
    pub fn composition(&self) -> &Composition {
        &self.composition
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
        self.set_zoom(if is_dir { node } else { self.tree.parent(node).unwrap_or(NodeId::ROOT) });
    }

    /// Zooms one level closer to `node`, which lies somewhere below the current folder.
    pub fn zoom_towards(&mut self, node: NodeId) {
        let lineage = self.tree.lineage(node);
        let current = lineage.iter().position(|id| *id == self.zoom);
        if let Some(next) = current.and_then(|current| lineage.get(current + 1))
            && self.tree.is_dir(*next)
        {
            self.set_zoom(*next);
        }
    }

    pub fn zoom_out(&mut self) {
        self.set_zoom(self.tree.parent(self.zoom).unwrap_or(NodeId::ROOT));
    }

    fn set_zoom(&mut self, folder: NodeId) {
        if self.zoom != folder {
            self.zoom = folder;
            self.update_composition();
        }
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
        self.selected_size
    }

    /// To be called after every change to the selection. The size is kept because adding it up
    /// for every frame would be noticeable with many selected items.
    fn update_selected_size(&mut self) {
        let outermost = self.tree.outermost(self.selection.iter().copied());
        self.selected_size = outermost.iter().map(|id| self.tree.size(*id)).sum();
    }

    pub fn clear_selection(&mut self) {
        self.selection.clear();
        self.cursor = None;
        self.start_range(None);
        self.update_selected_size();
    }

    pub fn select(&mut self, node: NodeId) {
        self.selection = BTreeSet::from([node]);
        self.cursor = Some(node);
        self.start_range(Some(node));
        self.update_selected_size();
    }

    pub fn toggle_selected(&mut self, node: NodeId) {
        if !self.selection.remove(&node) {
            self.selection.insert(node);
        }
        self.cursor = Some(node);
        self.start_range(Some(node));
        self.update_selected_size();
    }

    fn start_range(&mut self, anchor: Option<NodeId>) {
        self.anchor = anchor;
        self.range.clear();
    }

    pub fn anchor(&self) -> Option<NodeId> {
        self.anchor
    }

    /// Selects everything from the last individually selected node to `node`, going by the order
    /// in which `nodes` are displayed. As in Finder, this replaces the previous range from there,
    /// but keeps other selected nodes. Without a displayed node to start from, only `node` is
    /// selected.
    pub fn select_range(&mut self, node: NodeId, nodes: &[NodeId]) {
        let position = |wanted| nodes.iter().position(|node| *node == wanted);
        let (Some(from), Some(to)) = (self.anchor.and_then(position), position(node)) else {
            self.select(node);
            return;
        };
        for previous in self.range.drain(..) {
            self.selection.remove(&previous);
        }
        self.range.extend_from_slice(&nodes[from.min(to)..=from.max(to)]);
        self.selection.extend(&self.range);
        self.cursor = Some(node);
        self.update_selected_size();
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
        self.range.clear();
        self.update_selected_size();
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
            in_wsl: false,
        };
        let mut nodes = self.tree.outermost(self.selection.iter().copied());
        nodes.sort_by_key(|id| std::cmp::Reverse(self.tree.size(*id)));
        for node in nodes {
            let path = self.tree.path(node);
            if node == NodeId::ROOT
                || self.tree.holds_mount(node)
                || is_protected(&path, &self.home)
            {
                plan.protected.push(path);
                continue;
            }
            plan.in_trash |= is_in_trash(&path, &self.home);
            plan.in_wsl |= wsl::locate(&path).is_some();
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
        // The composition is updated by the analysis below.
        while self.tree.is_removed(self.zoom) {
            self.zoom = self.tree.parent(self.zoom).unwrap_or(NodeId::ROOT);
        }
        let tree = &self.tree;
        self.selection.retain(|node| !tree.is_removed(*node));
        self.expanded.retain(|node| !tree.is_removed(*node));
        self.cursor = self.cursor.filter(|node| !tree.is_removed(*node));
        let anchor = self.anchor.filter(|node| !tree.is_removed(*node));
        self.start_range(anchor);
        self.update_selected_size();
        self.analyse();
        removed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::testing::tree;

    const HOME: &str = if cfg!(windows) { r"C:\Users\me" } else { "/Users/me" };

    fn browse() -> Browse {
        let files = [
            ("Documents/old/a.pdf", 300),
            ("Documents/b.pdf", 100),
            ("film.mov", 900),
            (".Trash/junk", 50),
        ];
        let scan = Scan {
            tree: tree(HOME, &files),
            unreadable: Vec::new(),
            snapshot: None,
            from_cache: false,
        };
        Browse::new(scan, PathBuf::from(HOME))
    }

    fn find(browse: &Browse, path: &str) -> NodeId {
        browse.tree().find(&Path::new(HOME).join(path)).unwrap()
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
        assert_eq!(plan.protected, [Path::new(HOME).join("Documents")]);
        assert_eq!(plan.nodes, [find(&browse, "film.mov")]);
        assert_eq!(plan.size, 900);
        assert!(!plan.in_trash);

        browse.clear_selection();
        browse.toggle_selected(find(&browse, "Documents/old/a.pdf"));
        browse.toggle_selected(find(&browse, "Documents/old"));
        assert_eq!(browse.selected_size(), 300);
        assert_eq!(browse.plan_delete().targets.len(), 1);

        // Windows has its Recycle Bin elsewhere.
        browse.select(find(&browse, ".Trash/junk"));
        assert_eq!(browse.plan_delete().in_trash, !cfg!(windows));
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
    fn ranges_start_at_the_last_individual_click() {
        let mut browse = browse();
        let documents = find(&browse, "Documents");
        browse.set_expanded(documents, true);
        let rows: Vec<_> = browse.rows().iter().map(|row| row.node).collect();
        let selected =
            |browse: &Browse| rows.iter().map(|node| browse.is_selected(*node)).collect::<Vec<_>>();
        let [_, film, _, old, pdf, trash] = rows[..] else { panic!("{:?}", row_names(&browse)) };

        browse.select(film);
        browse.toggle_selected(old);
        browse.select_range(trash, &rows);
        assert_eq!(selected(&browse), [false, true, false, true, true, true]);
        assert_eq!(browse.selected_size(), 900 + 300 + 100 + 50);
        // The other direction replaces the range, but not what was selected before.
        browse.select_range(documents, &rows);
        assert_eq!(selected(&browse), [false, true, true, true, false, false]);
        // What is inside of a selected folder does not count twice.
        assert_eq!(browse.selected_size(), 900 + 400);

        // The start is not displayed.
        browse.select_range(pdf, &[pdf, trash]);
        assert_eq!(selected(&browse), [false, false, false, false, true, false]);
    }

    #[test]
    fn composition_follows_the_zoom_and_deletions() {
        let mut browse = browse();
        assert_eq!(browse.composition().total(), 1350);
        let documents = find(&browse, "Documents");
        browse.zoom_to(documents);
        assert_eq!(browse.composition().total(), 400);
        let old = find(&browse, "Documents/old");
        browse.apply_outcomes(&[old], &[Outcome::Deleted]);
        assert_eq!(browse.composition().total(), 100);
        browse.zoom_out();
        assert_eq!(browse.composition().total(), 1050);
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
