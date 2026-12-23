//! Colors.

use freegui_core::Kind;
use gpui::{Hsla, Rgba, rgb};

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

pub fn kind(kind: Kind) -> Rgba {
    rgb(match kind {
        Kind::Video => 0x5b8def,
        Kind::Image => 0x3fb68b,
        Kind::Audio => 0xd36fb5,
        Kind::Archive => 0xe0803f,
        Kind::DiskImage => 0xd9574f,
        Kind::Document => 0xe3bf4a,
        Kind::Code => 0x8f73e0,
        Kind::Binary => 0x4aaec4,
        Kind::Data => 0x93b34a,
        Kind::Other => 0x7a8292,
    })
}

/// Scales the lightness of a color, for the shading of tiles.
pub fn shade(color: impl Into<Hsla>, factor: f32) -> Hsla {
    let mut color = color.into();
    color.l = (color.l * factor).min(1.0);
    color
}
