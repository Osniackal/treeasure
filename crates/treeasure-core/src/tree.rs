//! The scanned file system, stored as one flat arena.

use std::num::NonZeroU64;
use std::ops::Range;
use std::path::{Path, PathBuf};

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::kind::Kind;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(u32);

impl NodeId {
    pub const ROOT: NodeId = NodeId(0);

    fn index(self) -> usize {
        self.0 as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum EntryType {
    File,
    Dir,
}

/// One entry of a folder as reported by a scan backend.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Entry {
    /// Range of the name in the listing's `names`.
    pub name: Range<u32>,
    pub size: u64,
    pub modified: u32,
    pub entry_type: EntryType,
    pub executable: bool,
    pub inode: Option<NonZeroU64>,
    /// Whether it is a file with more hard links than this one.
    pub hard_linked: bool,
    /// For a folder that was descended into: the id of its [`Listing`].
    pub listing: Option<u32>,
}

/// The content of one folder. Ids are handed out by the scanner so that a folder's id is always
/// greater than its parent's, which lets [`Tree::build`] work in linear passes.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Listing {
    pub id: u32,
    /// Which of the volumes in the scan it is on. Inodes are only unique within one.
    pub volume: u8,
    pub names: String,
    pub entries: Vec<Entry>,
}

struct Node {
    size: u64,
    name_start: u32,
    parent: u32,
    children_start: u32,
    children_len: u32,
    files: u32,
    modified: u32,
    name_len: u16,
    kind: Kind,
    is_dir: bool,
    removed: bool,
}

/// A scanned folder and everything below it.
///
/// Scans reach millions of files, so nodes are small, names share one string, and the children of
/// a folder are a slice of `order`, always sorted by descending size. A node's index is always
/// greater than its parent's.
pub struct Tree {
    root_path: PathBuf,
    names: String,
    nodes: Vec<Node>,
    order: Vec<NodeId>,
    mounts: Vec<Mount>,
}

/// A folder whose content is shown here, but belongs to a file system with paths of its own.
struct Mount {
    node: NodeId,
    path: PathBuf,
    /// The file that holds this file system.
    disk: NodeId,
}

impl Listing {
    /// The name of one of its entries, or `None` if the range is invalid.
    pub fn name(&self, entry: &Entry) -> Option<&str> {
        self.names.get(entry.name.start as usize..entry.name.end as usize)
    }
}

impl Tree {
    /// Assembles the listings of a finished scan. `listings` may be in any order but must contain
    /// every id from 0 (the root) upwards exactly once.
    pub(crate) fn build(root_path: PathBuf, mut listings: Vec<Listing>) -> Tree {
        listings.par_sort_unstable_by_key(|listing| listing.id);

        let entry_count: usize = listings.iter().map(|listing| listing.entries.len()).sum();
        let name_bytes: usize = listings.iter().map(|listing| listing.names.len()).sum();
        assert!(
            entry_count < u32::MAX as usize && name_bytes < u32::MAX as usize,
            "scan is too large for 32 bit ids"
        );

        let mut names = String::with_capacity(name_bytes);
        let mut nodes = Vec::with_capacity(entry_count + 1);
        nodes.push(Node {
            size: 0,
            name_start: 0,
            parent: 0,
            children_start: 1,
            children_len: 0,
            files: 0,
            modified: 0,
            name_len: 0,
            kind: Kind::Unknown,
            is_dir: true,
            removed: false,
        });

        // Node of each folder, filled in by the parent before the folder itself is visited.
        let mut dir_nodes = vec![0u32; listings.len()];
        for listing in listings {
            let parent = dir_nodes[listing.id as usize];
            nodes[parent as usize].children_start = nodes.len() as u32;
            nodes[parent as usize].children_len = listing.entries.len() as u32;
            let name_base = names.len() as u32;
            for entry in &listing.entries {
                if let Some(id) = entry.listing {
                    dir_nodes[id as usize] = nodes.len() as u32;
                }
                let is_dir = entry.entry_type == EntryType::Dir;
                let name = &listing.names[entry.name.start as usize..entry.name.end as usize];
                nodes.push(Node {
                    size: entry.size,
                    name_start: name_base + entry.name.start,
                    parent,
                    children_start: 0,
                    children_len: 0,
                    files: u32::from(!is_dir),
                    modified: entry.modified,
                    name_len: name.len() as u16,
                    kind: if is_dir {
                        Kind::Unknown
                    } else {
                        Kind::of_file(name, entry.executable)
                    },
                    is_dir,
                    removed: false,
                });
            }
            names.push_str(&listing.names);
        }

        // Children come after their parents, so one backwards pass totals everything.
        for index in (1..nodes.len()).rev() {
            let Node { size, files, parent, .. } = nodes[index];
            let parent = &mut nodes[parent as usize];
            parent.size += size;
            parent.files += files;
        }

        let mut tree = Tree { root_path, names, order: Vec::new(), nodes, mounts: Vec::new() };
        tree.sort_all_children();
        tree
    }

    fn sort_all_children(&mut self) {
        let mut order: Vec<NodeId> = (0..self.nodes.len() as u32).map(NodeId).collect();

        // Children ranges are disjoint and ascending, so the order can be cut into one mutable
        // slice per folder and sorted in parallel.
        let mut ranges: Vec<Range<usize>> =
            self.nodes.iter().filter(|node| node.children_len > 1).map(Node::children).collect();
        ranges.par_sort_unstable_by_key(|range| range.start);
        let mut slices = Vec::with_capacity(ranges.len());
        let mut rest = order.as_mut_slice();
        let mut consumed = 0;
        for range in ranges {
            let (_, tail) = rest.split_at_mut(range.start - consumed);
            let (slice, tail) = tail.split_at_mut(range.len());
            slices.push(slice);
            rest = tail;
            consumed = range.end;
        }
        let nodes = &self.nodes;
        slices.into_par_iter().with_min_len(256).for_each(|slice| sort_by_size(nodes, slice));

        self.order = order;
    }

    fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.index()]
    }

    pub fn root_path(&self) -> &Path {
        &self.root_path
    }

    pub fn name(&self, id: NodeId) -> &str {
        if id == NodeId::ROOT {
            // The root of a volume has no name, only a path like `/` or `C:\`.
            let name = self.root_path.file_name().unwrap_or(self.root_path.as_os_str());
            return name.to_str().unwrap_or("/");
        }
        let node = self.node(id);
        let start = node.name_start as usize;
        &self.names[start..start + node.name_len as usize]
    }

    /// Space the node takes up on disk, including everything below it.
    pub fn size(&self, id: NodeId) -> u64 {
        self.node(id).size
    }

    /// Number of files at or below the node.
    pub fn files(&self, id: NodeId) -> u64 {
        u64::from(self.node(id).files)
    }

    /// Modification time in seconds since the Unix epoch, or 0 if unknown.
    pub fn modified(&self, id: NodeId) -> u64 {
        u64::from(self.node(id).modified)
    }

    pub fn kind(&self, id: NodeId) -> Kind {
        self.node(id).kind
    }

    pub fn is_dir(&self, id: NodeId) -> bool {
        self.node(id).is_dir
    }

    pub fn is_removed(&self, id: NodeId) -> bool {
        self.node(id).removed
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        (id != NodeId::ROOT).then(|| NodeId(self.node(id).parent))
    }

    /// The remaining children, largest first.
    pub fn children(&self, id: NodeId) -> &[NodeId] {
        &self.order[self.node(id).children()]
    }

    /// The node and its ancestors, from the root down.
    pub fn lineage(&self, id: NodeId) -> Vec<NodeId> {
        let mut lineage: Vec<_> = std::iter::successors(Some(id), |id| self.parent(*id)).collect();
        lineage.reverse();
        lineage
    }

    pub fn is_ancestor(&self, ancestor: NodeId, id: NodeId) -> bool {
        // Ancestors always have smaller ids, so the walk can stop early.
        std::iter::successors(self.parent(id), |id| self.parent(*id))
            .take_while(|id| *id >= ancestor)
            .any(|id| id == ancestor)
    }

    pub fn path(&self, id: NodeId) -> PathBuf {
        let lineage = self.lineage(id);
        let mount = lineage.iter().enumerate().rev().find_map(|(position, node)| {
            Some((position, self.mounts.iter().find(|mount| mount.node == *node)?))
        });
        let (position, base) = mount.map_or((0, &self.root_path), |(at, mount)| (at, &mount.path));
        let mut path = base.clone();
        path.extend(lineage[position + 1..].iter().map(|id| self.name(*id)));
        path
    }

    /// Declares that the content of a folder is found below `path`, and is held by the file `disk`.
    pub(crate) fn mount(&mut self, node: NodeId, path: PathBuf, disk: NodeId) {
        self.mounts.push(Mount { node, path, disk });
    }

    /// The folders that belong to another file system.
    pub fn mounts(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.mounts.iter().map(|mount| mount.node)
    }

    /// Whether deleting the node would delete a whole file system that is shown in this tree.
    pub fn holds_mount(&self, id: NodeId) -> bool {
        let mut nodes = self.mounts.iter().flat_map(|mount| [mount.node, mount.disk]);
        nodes.any(|node| node == id || self.is_ancestor(id, node))
    }

    /// Every remaining node in the arena, parents before their children.
    pub fn iter(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| !node.removed)
            .map(|(index, _)| NodeId(index as u32))
    }

    pub fn child_named(&self, id: NodeId, name: &str) -> Option<NodeId> {
        let mut children = self.children(id).iter().copied();
        children.find(|child| self.name(*child) == name)
    }

    pub fn find(&self, path: &Path) -> Option<NodeId> {
        let mounts = self.mounts.iter().map(|mount| (mount.node, &mount.path));
        let (start, path) = std::iter::once((NodeId::ROOT, &self.root_path))
            .chain(mounts)
            .find_map(|(node, base)| Some((node, path.strip_prefix(base).ok()?)))?;
        path.components()
            .try_fold(start, |id, part| self.child_named(id, part.as_os_str().to_str()?))
    }

    /// Drops nodes that are already covered by another node of the set, so that sizes add up and
    /// nothing is deleted twice.
    pub fn outermost(&self, ids: impl IntoIterator<Item = NodeId>) -> Vec<NodeId> {
        let ids: std::collections::BTreeSet<_> = ids.into_iter().collect();
        ids.iter()
            .copied()
            .filter(|id| {
                let mut ancestors = std::iter::successors(self.parent(*id), |id| self.parent(*id));
                !self.is_removed(*id) && !ancestors.any(|ancestor| ids.contains(&ancestor))
            })
            .collect()
    }

    /// The `limit` largest files, largest first.
    pub fn largest_files(&self, limit: usize) -> Vec<NodeId> {
        let mut files: Vec<_> = self.iter().filter(|id| !self.is_dir(*id)).collect();
        let largest_first = |id: &NodeId| (std::cmp::Reverse(self.size(*id)), *id);
        if files.len() > limit {
            files.select_nth_unstable_by_key(limit, largest_first);
            files.truncate(limit);
        }
        files.sort_unstable_by_key(largest_first);
        files
    }

    /// Bytes used at or below `id` by each kind of file, leaving out kinds that do not occur.
    pub fn size_by_kind(&self, id: NodeId) -> Vec<(Kind, u64)> {
        let mut totals = [0u64; Kind::COUNT];
        let mut add = |node: &Node| {
            if !node.is_dir {
                totals[node.kind as usize] += node.size;
            }
        };
        if id == NodeId::ROOT {
            // Going through the arena in order is a lot faster than following the hierarchy.
            self.nodes.iter().filter(|node| !node.removed).for_each(add);
        } else {
            let mut pending = vec![id];
            while let Some(id) = pending.pop() {
                add(self.node(id));
                pending.extend_from_slice(self.children(id));
            }
        }
        Kind::ALL.iter().copied().zip(totals).filter(|(_, size)| *size > 0).collect()
    }

    /// Takes a deleted node out of the tree and corrects the totals above it.
    ///
    /// The root cannot be removed.
    pub fn remove(&mut self, id: NodeId) {
        if id == NodeId::ROOT || self.is_removed(id) {
            return;
        }
        let parent = self.node(id).parent as usize;
        let range = self.nodes[parent].children();
        let position = self.order[range.clone()]
            .iter()
            .position(|child| *child == id)
            .expect("a node is listed by its parent");
        self.order[range.start + position..range.end].rotate_left(1);
        self.nodes[parent].children_len -= 1;

        let (size, files) = (self.node(id).size, self.node(id).files);
        let lineage = self.lineage(id);
        for ancestor in &lineage[..lineage.len() - 1] {
            let node = &mut self.nodes[ancestor.index()];
            node.size -= size;
            node.files -= files;
        }
        // Shrinking a folder may have moved it down among its siblings.
        for ancestor in &lineage[..lineage.len() - 1] {
            let range = self.nodes[ancestor.index()].children();
            sort_by_size(&self.nodes, &mut self.order[range]);
        }

        let mut pending = vec![id];
        while let Some(id) = pending.pop() {
            pending.extend_from_slice(self.children(id));
            self.nodes[id.index()].removed = true;
        }
    }
}

impl Node {
    fn children(&self) -> Range<usize> {
        let start = self.children_start as usize;
        start..start + self.children_len as usize
    }
}

fn sort_by_size(nodes: &[Node], ids: &mut [NodeId]) {
    ids.sort_unstable_by_key(|id| (std::cmp::Reverse(nodes[id.index()].size), *id));
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// Builds a tree from `(path, size)` pairs without touching the disk.
    pub fn tree(root: &str, files: &[(&str, u64)]) -> Tree {
        #[derive(Default)]
        struct Dir {
            files: Vec<(String, u64)>,
            dirs: std::collections::BTreeMap<String, Dir>,
        }
        fn list(dir: Dir, id: u32, next: &mut u32, out: &mut Vec<Listing>) {
            let mut names = String::new();
            let mut entries = Vec::new();
            let mut push = |name: &str, size, entry_type, listing| {
                let start = names.len() as u32;
                names.push_str(name);
                entries.push(Entry {
                    name: start..names.len() as u32,
                    size,
                    modified: 0,
                    entry_type,
                    executable: false,
                    inode: None,
                    hard_linked: false,
                    listing,
                });
            };
            for (name, size) in dir.files {
                push(&name, size, EntryType::File, None);
            }
            let mut subdirs = Vec::new();
            for (name, subdir) in dir.dirs {
                push(&name, 0, EntryType::Dir, Some(*next));
                subdirs.push((*next, subdir));
                *next += 1;
            }
            out.push(Listing { id, volume: 0, names, entries });
            for (id, subdir) in subdirs {
                list(subdir, id, next, out);
            }
        }

        let mut top = Dir::default();
        for (path, size) in files {
            let mut parts: Vec<_> = path.split('/').collect();
            let file = parts.pop().unwrap();
            let dir = parts
                .into_iter()
                .fold(&mut top, |dir, part| dir.dirs.entry(part.into()).or_default());
            dir.files.push((file.into(), *size));
        }
        let mut listings = Vec::new();
        list(top, 0, &mut 1, &mut listings);
        Tree::build(PathBuf::from(root), listings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Tree {
        testing::tree(
            "/data",
            &[
                ("small.txt", 10),
                ("media/film.mov", 500),
                ("media/raw/a.png", 200),
                ("media/raw/b.png", 300),
                ("src/main.rs", 600),
            ],
        )
    }

    fn names(tree: &Tree, id: NodeId) -> Vec<&str> {
        tree.children(id).iter().map(|id| tree.name(*id)).collect()
    }

    #[test]
    fn totals_and_order_follow_size() {
        let tree = sample();
        assert_eq!(tree.size(NodeId::ROOT), 1610);
        assert_eq!(tree.files(NodeId::ROOT), 5);
        assert_eq!(names(&tree, NodeId::ROOT), ["media", "src", "small.txt"]);
    }

    #[test]
    fn paths_round_trip() {
        let tree = sample();
        let path = Path::new("/data/media/raw/b.png");
        let id = tree.find(path).unwrap();
        assert_eq!(tree.path(id), path);
        assert_eq!(tree.find(Path::new("/elsewhere")), None);
        assert_eq!(tree.find(Path::new("/data")), Some(NodeId::ROOT));
    }

    #[test]
    fn mounts_have_their_own_paths() {
        let mut tree = sample();
        let find = |tree: &Tree, path: &str| tree.find(Path::new(path)).unwrap();
        let raw = find(&tree, "/data/media/raw");
        let (disk, image) = (find(&tree, "/data/small.txt"), find(&tree, "/data/media/raw/a.png"));
        tree.mount(raw, PathBuf::from("/other"), disk);
        assert_eq!(tree.path(raw), Path::new("/other"));
        assert_eq!(tree.path(image), Path::new("/other/a.png"));
        assert_eq!(tree.find(Path::new("/other/a.png")), Some(image));
        assert_eq!(tree.path(disk), Path::new("/data/small.txt"));
        for (path, holds) in
            [("/data/media", true), ("/data/small.txt", true), ("/data/src", false)]
        {
            assert_eq!(tree.holds_mount(find(&tree, path)), holds, "{path}");
        }
        assert!(tree.holds_mount(raw) && !tree.holds_mount(image));
    }

    #[test]
    fn removing_updates_ancestors_and_reorders() {
        let mut tree = sample();
        let raw = tree.find(Path::new("/data/media/raw")).unwrap();
        let image = tree.find(Path::new("/data/media/raw/a.png")).unwrap();
        tree.remove(raw);
        tree.remove(raw);
        assert_eq!(tree.size(NodeId::ROOT), 1110);
        assert_eq!(tree.files(NodeId::ROOT), 3);
        assert_eq!(names(&tree, NodeId::ROOT), ["src", "media", "small.txt"]);
        assert!(tree.is_removed(image));
        assert_eq!(tree.find(Path::new("/data/media/raw")), None);
        assert_eq!(tree.iter().count(), 6);
    }

    #[test]
    fn outermost_ignores_nested_selections() {
        let tree = sample();
        let find = |path: &str| tree.find(Path::new(path)).unwrap();
        let (media, nested) = (find("/data/media"), find("/data/media/raw/a.png"));
        let small = find("/data/small.txt");
        let mut expected = vec![media, small];
        expected.sort();
        assert_eq!(tree.outermost([nested, small, media]), expected);
        assert!(tree.is_ancestor(media, nested));
        assert!(!tree.is_ancestor(media, small));
        assert!(!tree.is_ancestor(media, media));
    }

    #[test]
    fn finds_largest_files_and_kinds() {
        let tree = sample();
        let largest: Vec<_> = tree.largest_files(2).iter().map(|id| tree.name(*id)).collect();
        assert_eq!(largest, ["main.rs", "film.mov"]);
        let all = [
            (Kind::PlainText, 10),
            (Kind::Graphic, 500),
            (Kind::QuickTime, 500),
            (Kind::NativeCode, 600),
        ];
        assert_eq!(tree.size_by_kind(NodeId::ROOT), all);
        let media = tree.find(Path::new("/data/media")).unwrap();
        assert_eq!(tree.size_by_kind(media), all[1..3]);
    }
}
