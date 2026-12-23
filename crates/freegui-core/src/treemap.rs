//! Squarified treemap layout.
//!
//! See Bruls, Huizing and van Wijk, "Squarified Treemaps" (2000).

use crate::kind::Kind;
use crate::tree::{NodeId, Tree};

/// Nodes that would cover less than this many square pixels are not all shown, see [`sample`]. This
/// bounds the layout by the size of the window instead of by the number of files.
const MIN_AREA: f32 = 12.0;
/// The area that the nodes picked by [`sample`] get, unless that would be too many of them.
const SAMPLE_AREA: f32 = 48.0;
const MAX_SAMPLES: f32 = 4000.0;
/// Folders thinner than this are drawn as one tile.
const MIN_FOLDER_SIDE: f32 = 8.0;
const PADDING: f32 = 1.0;

pub const HEADER_HEIGHT: f32 = 16.0;
const MIN_HEADER_FOLDER: (f32, f32) = (56.0, 44.0);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self { x, y, width, height }
    }

    pub fn area(&self) -> f32 {
        self.width * self.height
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        (self.x..self.x + self.width).contains(&x) && (self.y..self.y + self.height).contains(&y)
    }

    fn inset(&self, by: f32) -> Rect {
        Rect::new(
            self.x + by,
            self.y + by,
            (self.width - 2.0 * by).max(0.0),
            (self.height - 2.0 * by).max(0.0),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileStyle {
    /// Drawn behind the tiles of its content.
    Folder { header: bool },
    /// A file, or a folder too small to show its content. Such a folder gets the kind of its
    /// largest file.
    Leaf(Kind),
}

#[derive(Clone, Copy, Debug)]
pub struct Tile {
    pub node: NodeId,
    pub rect: Rect,
    pub depth: u16,
    pub style: TileStyle,
}

/// Lays out `root` in a `width` by `height` area. Folders come before their content, so drawing
/// the tiles in order gives the right result.
///
/// Files too small to be visible are represented by some of them, enlarged to fill the space of all.
pub fn layout(tree: &Tree, root: NodeId, width: f32, height: f32) -> Vec<Tile> {
    let mut tiles = Vec::new();
    let mut pending = vec![(root, Rect::new(0.0, 0.0, width, height), 0u16)];
    let mut rects = Vec::new();
    let mut samples = Vec::new();
    while let Some((node, rect, depth)) = pending.pop() {
        let splits = tree.is_dir(node)
            && !tree.children(node).is_empty()
            && rect.width.min(rect.height) >= MIN_FOLDER_SIDE;
        if !splits {
            tiles.push(Tile { node, rect, depth, style: TileStyle::Leaf(main_kind(tree, node)) });
            continue;
        }

        let header =
            depth > 0 && rect.width >= MIN_HEADER_FOLDER.0 && rect.height >= MIN_HEADER_FOLDER.1;
        tiles.push(Tile { node, rect, depth, style: TileStyle::Folder { header } });

        let mut inner = rect.inset(PADDING);
        if header {
            inner.y += HEADER_HEIGHT;
            inner.height -= HEADER_HEIGHT;
        }
        let children = tree.children(node);
        let scale = f64::from(inner.area()) / tree.size(node).max(1) as f64;
        let area = |child: &NodeId| (tree.size(*child) as f64 * scale) as f32;
        let (visible, tiny) =
            children.split_at(children.partition_point(|child| area(child) >= MIN_AREA));
        rects.clear();
        let mut space = inner;
        squarify(visible.iter().map(area), &mut space, &mut rects);

        samples.clear();
        let sample_area = sample(tree, tiny, scale, &mut samples);
        squarify(samples.iter().map(|_| sample_area), &mut space, &mut rects);

        let placed = visible.iter().chain(&samples).zip(&rects);
        pending.extend(placed.map(|(child, rect)| (*child, *rect, depth + 1)));
    }
    tiles
}

/// Picks some of the nodes that are too small to be shown, and returns the area that each needs to
/// fill the space of all of them. Picking at equal steps of the total size keeps the mix of types.
fn sample(tree: &Tree, tiny: &[NodeId], scale: f64, picked: &mut Vec<NodeId>) -> f32 {
    let total: u64 = tiny.iter().map(|node| tree.size(*node)).sum();
    let area = (total as f64 * scale) as f32;
    if area < MIN_AREA {
        return 0.0;
    }
    let count = (area / SAMPLE_AREA).floor().clamp(1.0, MAX_SAMPLES);
    // Every node is smaller than a step, so none is picked twice.
    let step = total as f64 / f64::from(count);
    let mut next = step / 2.0;
    let mut passed = 0;
    for node in tiny {
        passed += tree.size(*node);
        if passed as f64 > next {
            picked.push(*node);
            next += step;
        }
    }
    area / picked.len() as f32
}

/// The topmost tile at a position.
pub fn hit(tiles: &[Tile], x: f32, y: f32) -> Option<&Tile> {
    tiles.iter().rev().find(|tile| tile.rect.contains(x, y))
}

/// The nodes of a selection in the treemap, in the order they are laid out in, which keeps
/// neighbours together. Folders that show their content are left out unless they are in `picked`:
/// selecting the files on both sides of a folder's edge must not select all of the folder.
pub fn selectable(tiles: &[Tile], picked: &[NodeId]) -> Vec<NodeId> {
    let is_leaf = |tile: &&Tile| matches!(tile.style, TileStyle::Leaf(_));
    let selectable = tiles.iter().filter(|tile| is_leaf(tile) || picked.contains(&tile.node));
    selectable.map(|tile| tile.node).collect()
}

fn main_kind(tree: &Tree, mut node: NodeId) -> Kind {
    while let Some(largest) = tree.children(node).first() {
        node = *largest;
    }
    tree.kind(node)
}

/// Places `areas`, sorted in descending order, into `space`, and reduces it to what remains if they
/// add up to less.
fn squarify(areas: impl Iterator<Item = f32>, space: &mut Rect, rects: &mut Vec<Rect>) {
    let mut row: Vec<f32> = Vec::new();
    let mut row_sum = 0.0;
    for area in areas {
        let side = space.width.min(space.height);
        if !row.is_empty()
            && worst_ratio(&row, row_sum, side) < worst_ratio_with(&row, row_sum, area, side)
        {
            place_row(&row, row_sum, space, rects);
            row.clear();
            row_sum = 0.0;
        }
        row.push(area);
        row_sum += area;
    }
    if !row.is_empty() {
        place_row(&row, row_sum, space, rects);
    }
}

fn worst_ratio(row: &[f32], sum: f32, side: f32) -> f32 {
    ratio(row[0], row[row.len() - 1], sum, side)
}

fn worst_ratio_with(row: &[f32], sum: f32, area: f32, side: f32) -> f32 {
    ratio(row[0], area, sum + area, side)
}

/// Worst aspect ratio in a row whose largest and smallest areas are given.
fn ratio(largest: f32, smallest: f32, sum: f32, side: f32) -> f32 {
    let (sum2, side2) = (sum * sum, side * side);
    (side2 * largest / sum2).max(sum2 / (side2 * smallest))
}

fn place_row(row: &[f32], sum: f32, space: &mut Rect, rects: &mut Vec<Rect>) {
    let horizontal = space.width < space.height;
    let side = space.width.min(space.height);
    if side <= 0.0 {
        rects.extend(row.iter().map(|_| Rect::new(space.x, space.y, 0.0, 0.0)));
        return;
    }
    let thickness = (sum / side).min(space.width.max(space.height));
    let mut offset = 0.0;
    for area in row {
        let length = side * area / sum;
        rects.push(if horizontal {
            Rect::new(space.x + offset, space.y, length, thickness)
        } else {
            Rect::new(space.x, space.y + offset, thickness, length)
        });
        offset += length;
    }
    if horizontal {
        space.y += thickness;
        space.height -= thickness;
    } else {
        space.x += thickness;
        space.width -= thickness;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::testing::tree;

    fn overlap(a: &Rect, b: &Rect) -> f32 {
        let width = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
        let height = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
        width.max(0.0) * height.max(0.0)
    }

    #[test]
    fn squarify_matches_the_example_of_the_paper() {
        let mut rects = Vec::new();
        let areas = [6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0];
        squarify(areas.into_iter(), &mut Rect::new(0.0, 0.0, 6.0, 4.0), &mut rects);
        assert_eq!(rects[0], Rect::new(0.0, 0.0, 3.0, 2.0));
        assert_eq!(rects[1], Rect::new(0.0, 2.0, 3.0, 2.0));
        for (rect, area) in rects.iter().zip(areas) {
            assert!((rect.area() - area).abs() < 1e-3);
        }
    }

    #[test]
    fn siblings_are_proportional_and_do_not_overlap() {
        let tree = tree("/r", &[("a", 400), ("b", 200), ("c", 200), ("d", 100), ("e", 100)]);
        let tiles = layout(&tree, NodeId::ROOT, 1000.0, 600.0);
        let leaves = &tiles[1..];
        assert_eq!(leaves.len(), 5);
        for (index, tile) in leaves.iter().enumerate() {
            let expected = tree.size(tile.node) as f32 / 1000.0;
            assert!((tile.rect.area() / 600_000.0 - expected).abs() < 0.01);
            for other in &leaves[index + 1..] {
                assert!(overlap(&tile.rect, &other.rect) < 1.0);
            }
        }
    }

    #[test]
    fn content_stays_inside_its_folder_and_wins_hits() {
        let tree = tree("/r", &[("dir/film.mov", 900), ("dir/song.mp3", 50), ("x", 50)]);
        let tiles = layout(&tree, NodeId::ROOT, 800.0, 600.0);
        let folder = tiles.iter().find(|tile| tree.name(tile.node) == "dir").unwrap();
        assert_eq!(folder.style, TileStyle::Folder { header: true });
        let film = tiles.iter().find(|tile| tree.name(tile.node) == "film.mov").unwrap();
        assert_eq!(film.style, TileStyle::Leaf(Kind::QuickTime));
        assert!((overlap(&folder.rect, &film.rect) - film.rect.area()).abs() < 1.0);

        let (x, y) = (film.rect.x + 5.0, film.rect.y + 5.0);
        assert_eq!(hit(&tiles, x, y).unwrap().node, film.node);
        assert_eq!(
            hit(&tiles, folder.rect.x + 5.0, folder.rect.y + 5.0).unwrap().node,
            folder.node
        );
        assert!(hit(&tiles, -1.0, 5.0).is_none());
    }

    #[test]
    fn enclosing_folders_are_only_selectable_when_picked() {
        let tree = tree("/r", &[("dir/film.mov", 900), ("dir/song.mp3", 50), ("x", 50)]);
        let tiles = layout(&tree, NodeId::ROOT, 800.0, 600.0);
        let dir = tree.child_named(NodeId::ROOT, "dir").unwrap();
        assert_eq!(selectable(&tiles, &[]).len(), 3);
        assert!(!selectable(&tiles, &[]).contains(&dir));
        assert!(selectable(&tiles, &[dir]).contains(&dir));
    }

    #[test]
    fn folders_of_tiny_files_are_filled_with_some_of_them() {
        let names: Vec<_> = (0..20_000)
            .map(|index| format!("{index}.{}", if index % 4 == 0 { "mov" } else { "jpg" }))
            .collect();
        let mut files: Vec<_> = names.iter().map(|name| (name.as_str(), 100)).collect();
        files.push(("large.zip", 2_000_000));
        let tree = tree("/r", &files);
        let tiles = layout(&tree, NodeId::ROOT, 400.0, 400.0);

        let leaves = &tiles[1..];
        let area = |tiles: &mut dyn Iterator<Item = &Tile>| -> f32 {
            tiles.map(|tile| tile.rect.area()).sum()
        };
        let covered = area(&mut leaves.iter());
        assert!(covered / (398.0 * 398.0) > 0.99, "{covered}");
        assert!(leaves.len() < 3000);
        let mut nodes: Vec<_> = leaves.iter().map(|tile| tile.node).collect();
        nodes.sort_by_key(|node| tree.name(*node).to_owned());
        nodes.dedup();
        assert_eq!(nodes.len(), leaves.len());

        let of_kind = |kind| area(&mut leaves.iter().filter(|t| t.style == TileStyle::Leaf(kind)));
        let share = of_kind(Kind::QuickTime) / (covered / 2.0);
        assert!((0.15..0.35).contains(&share), "{share}");
        for (index, tile) in leaves.iter().enumerate() {
            assert!(leaves[index + 1..].iter().all(|other| overlap(&tile.rect, &other.rect) < 1.0));
        }
    }

    #[test]
    fn tiny_files_and_empty_areas_are_fine() {
        let files: Vec<_> = (0..5000).map(|index| format!("f{index}")).collect();
        let mut files: Vec<_> = files.iter().map(|name| (name.as_str(), 1)).collect();
        files.push(("huge", 1_000_000_000));
        let tree = tree("/r", &files);
        assert_eq!(layout(&tree, NodeId::ROOT, 500.0, 500.0).len(), 2);
        assert_eq!(layout(&tree, NodeId::ROOT, 0.0, 0.0).len(), 1);
    }
}
