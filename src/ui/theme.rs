//! Colors.

use std::sync::LazyLock;

use gpui::{Hsla, hsla};
use treeasure_core::composition::Filter;
use treeasure_core::{Group, Kind};

pub const BACKGROUND: u32 = 0x16181d;
pub const PANEL: u32 = 0x1d2026;
pub const RAISED: u32 = 0x282c35;
pub const RAISED_HOVER: u32 = 0x343945;
pub const BORDER: u32 = 0x30353f;
pub const TEXT: u32 = 0xe4e7ec;
pub const MUTED: u32 = 0x98a0ae;
pub const ACCENT: u32 = 0x4c8dff;
pub const SELECTED: u32 = 0x2a4066;
pub const DANGER: u32 = 0xd9484f;
pub const DANGER_HOVER: u32 = 0xe85d64;
pub const WARNING: u32 = 0xe5a84b;
pub const FOLDER: u32 = 0x23272f;

/// Hues in degrees, saturation, and lightness of a group, the latter from its first to its last kind.
/// Together they span the color wheel, so that a folder with varied content is colorful. Blue and
/// violet are lighter than the others because they appear darker to the eye.
fn palette(group: Group) -> ([f32; 2], f32, [f32; 2]) {
    match group {
        Group::DiskImages => ([356.0, 368.0], 0.80, [0.68, 0.50]),
        Group::Archives => ([17.0, 34.0], 0.88, [0.66, 0.48]),
        Group::Documents => ([44.0, 60.0], 0.88, [0.66, 0.46]),
        Group::Data => ([72.0, 98.0], 0.62, [0.62, 0.40]),
        Group::Images => ([122.0, 156.0], 0.52, [0.64, 0.40]),
        Group::Binaries => ([170.0, 200.0], 0.68, [0.62, 0.42]),
        Group::Video => ([208.0, 230.0], 0.88, [0.70, 0.58]),
        Group::Code => ([245.0, 280.0], 0.78, [0.74, 0.62]),
        Group::Audio => ([290.0, 312.0], 0.64, [0.72, 0.54]),
        Group::Temporary => ([324.0, 344.0], 0.80, [0.72, 0.54]),
        Group::Other => ([220.0, 220.0], 0.12, [0.62, 0.50]),
    }
}

/// The shade at `position`, from 0 to 1, of a group's colors.
fn shade_of(group: Group, position: f32) -> Hsla {
    let (hues, saturation, lightness) = palette(group);
    let between = |[from, to]: [f32; 2]| from + (to - from) * position;
    hsla(between(hues).rem_euclid(360.0) / 360.0, saturation, between(lightness), 1.0)
}

/// Looked up for every tile of every frame.
static KIND_COLORS: LazyLock<[Hsla; Kind::COUNT]> = LazyLock::new(|| {
    let mut colors = [Hsla::default(); Kind::COUNT];
    for group in Group::ALL {
        let kinds = group.kinds();
        for (index, kind) in kinds.iter().enumerate() {
            let last = (kinds.len() - 1).max(1);
            colors[*kind as usize] = shade_of(*group, index as f32 / last as f32);
        }
    }
    colors
});

/// Kinds of the same group have different shades of the same color.
pub fn kind(kind: Kind) -> Hsla {
    KIND_COLORS[kind as usize]
}

pub fn filter(filter: Filter) -> Hsla {
    match filter {
        Filter::Group(group) => shade_of(group, 0.5),
        Filter::Kind(own) => kind(own),
    }
}

/// Scales the lightness of a color, for the shading of tiles.
pub fn shade(color: impl Into<Hsla>, factor: f32) -> Hsla {
    let mut color = color.into();
    color.l = (color.l * factor).min(1.0);
    color
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_has_its_own_color() {
        for (index, first) in Kind::ALL.iter().enumerate() {
            for second in &Kind::ALL[index + 1..] {
                assert_ne!(kind(*first), kind(*second), "{first:?} and {second:?}");
            }
        }
    }
}
