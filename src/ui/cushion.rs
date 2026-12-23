//! The matte shine of tiles, known from cushion treemaps.
//!
//! See van Wijk and van de Wetering, "Cushion Treemaps" (1999).

use std::sync::{Arc, LazyLock};

use gpui::{Bounds, Corners, Pixels, RenderImage, Window, point, px, size};
use image::{Frame, Rgba, RgbaImage};

/// Width and height of the image in pixels.
const RESOLUTION: u32 = 96;
/// Direction towards the light, which shines from above and slightly from the left.
const LIGHT: [f32; 3] = [-0.30, -0.45, 0.84];
const AMBIENT: f32 = 0.35;
const HIGHLIGHT_OPACITY: f32 = 1.2;
const SHADOW_OPACITY: f32 = 0.85;

/// A shape of cushion.
///
/// One translucent image serves all tiles. It is stretched over a tile by the GPU, which costs far
/// less than computing the shading for the pixels of each.
pub struct Cushion(LazyLock<Arc<RenderImage>>);

/// Separates files, also those of the same color.
pub static FILE: Cushion = Cushion(LazyLock::new(|| render(FILE_BULGE, f32::MAX)));
/// Lies on top of all files of a folder. It is flatter, as the cushions of nested folders add
/// up, and has no shine, which would wash out the colors.
pub static FOLDER: Cushion = Cushion(LazyLock::new(|| render(FOLDER_BULGE, 1.0)));

/// How far the surface bulges. Larger values give steeper, darker edges.
const FILE_BULGE: f32 = 1.2;
const FOLDER_BULGE: f32 = 0.5;

fn render(bulge: f32, max_brightness: f32) -> Arc<RenderImage> {
    let image = RgbaImage::from_fn(RESOLUTION, RESOLUTION, |x, y| {
        let position = |pixel| (pixel as f32 + 0.5) / RESOLUTION as f32 * 2.0 - 1.0;
        overlay(brightness(bulge, position(x), position(y)).min(max_brightness))
    });
    Arc::new(RenderImage::new(vec![Frame::new(image)]))
}

/// Light reflected by a parabolic cushion. Positions go from -1 to 1. The result is relative to a
/// flat surface, which has a brightness of 1.
fn brightness(bulge: f32, x: f32, y: f32) -> f32 {
    let normal = [bulge * x, bulge * y, 1.0];
    let length = normal.iter().map(|part| part * part).sum::<f32>().sqrt();
    let reflected = normal.iter().zip(LIGHT).map(|(a, b)| a * b).sum::<f32>() / length;
    AMBIENT + (1.0 - AMBIENT) * reflected.max(0.0) / LIGHT[2]
}

/// Translucent white or black that changes a color below it to the given brightness.
fn overlay(brightness: f32) -> Rgba<u8> {
    let (shade, opacity) = if brightness > 1.0 {
        (255, (brightness - 1.0) * HIGHLIGHT_OPACITY)
    } else {
        (0, (1.0 - brightness) * SHADOW_OPACITY)
    };
    Rgba([shade, shade, shade, (opacity.clamp(0.0, 1.0) * 255.0).round() as u8])
}

impl Cushion {
    /// Shades what has been painted within `bounds`.
    pub fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        // The outermost pixels stay outside, as they would be blended with whatever is next to the
        // image in GPUI's texture atlas.
        let texel = 1.0 / (RESOLUTION - 2) as f32;
        let (dx, dy) = (bounds.size.width.as_f32() * texel, bounds.size.height.as_f32() * texel);
        let image_bounds = Bounds {
            origin: bounds.origin - point(px(dx), px(dy)),
            size: bounds.size + size(px(2.0 * dx), px(2.0 * dy)),
        };
        // Shading is decoration, so failing to upload the image is no reason to fail.
        let _ =
            window.paint_image(bounds, image_bounds, Corners::default(), self.0.clone(), 0, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_comes_from_the_top_left() {
        for bulge in [FILE_BULGE, FOLDER_BULGE] {
            assert!((brightness(bulge, 0.0, 0.0) - 1.0).abs() < 1e-6);
            assert!(brightness(bulge, -0.3, -0.4) > 1.0);
            assert!(brightness(bulge, 1.0, 1.0) < 0.85);
        }
        // Neighbours meet with clearly different brightnesses, which makes the edge visible.
        let file = |x, y| brightness(FILE_BULGE, x, y);
        assert!(file(-1.0, 0.0) - file(1.0, 0.0) > 0.25);
        assert!(file(0.0, -1.0) - file(0.0, 1.0) > 0.25);
    }
}
