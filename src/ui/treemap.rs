//! Draws the treemap and turns mouse input on it into actions.

use freegui_core::format;
use freegui_core::treemap::{HEADER_HEIGHT, Rect, Tile, TileStyle, selectable};
use gpui::{
    App, BorderStyle, Bounds, Context, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels,
    Point, SharedString, TextAlign, Window, anchored, canvas, deferred, div, fill, outline, point,
    prelude::*, px, rgb, size,
};

use super::browser::Browser;
use super::components::NodeTooltip;
use super::{cushion, theme};

const FONT_SIZE: Pixels = px(11.0);
const LINE_HEIGHT: Pixels = px(14.0);
/// Average width of a character, to shorten labels without measuring them.
const CHARACTER_WIDTH: f32 = 6.2;
const MIN_LABEL_SIZE: (f32, f32) = (44.0, 18.0);
/// Smaller tiles get a flat color, as shading would not be noticeable.
const MIN_SHADED_SIDE: f32 = 4.0;
/// Keeps the tooltip clear of the pointer.
const TOOLTIP_OFFSET: (f32, f32) = (12.0, 18.0);

pub fn render(cx: &mut Context<Browser>) -> impl IntoElement + use<> {
    let browser = cx.entity();
    div()
        .id("treemap")
        .size_full()
        .overflow_hidden()
        .rounded_md()
        .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
            this.hovered = this.node_at(event.position);
            this.pointer = event.position;
            // The tooltip follows the pointer, so every movement counts.
            cx.notify();
        }))
        .on_hover(cx.listener(|this, inside: &bool, _, cx| {
            if !inside && this.hovered.take().is_some() {
                cx.notify();
            }
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, _, cx| {
                let Some(node) = this.node_at(event.position) else {
                    return;
                };
                let modifiers = event.modifiers;
                // Quick clicks that change the selection are not meant to zoom.
                if event.click_count == 2 && !modifiers.modified() {
                    this.zoom_towards(node, cx);
                } else if event.click_count == 1 || modifiers.modified() {
                    let order = |this: &Browser| {
                        let picked: Vec<_> =
                            this.browse.anchor().into_iter().chain([node]).collect();
                        selectable(this.current_tiles(), &picked)
                    };
                    this.click(node, modifiers, order, cx);
                    this.show_in_outline(node);
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, event: &MouseDownEvent, _, cx| {
                if let Some(node) = this.node_at(event.position) {
                    this.open_context_menu(node, event.position, cx);
                }
            }),
        )
        .child(
            canvas(
                {
                    let browser = browser.clone();
                    move |bounds, _, cx| {
                        browser.update(cx, |this, _| {
                            this.treemap_bounds = bounds;
                            this.tiles(bounds.size)
                        })
                    }
                },
                move |bounds, tiles, window, cx| {
                    paint(&tiles, bounds.origin, &browser, window, cx);
                },
            )
            .size_full(),
        )
}

/// The name of the tile under the pointer, which often has no room for it.
pub fn tooltip(browser: &Browser) -> Option<impl IntoElement + use<>> {
    let node = browser.hovered?;
    let content = NodeTooltip::new(browser.browse.tree(), node);
    let position = browser.pointer + point(px(TOOLTIP_OFFSET.0), px(TOOLTIP_OFFSET.1));
    let anchored = anchored().position(position).snap_to_window_with_margin(px(8.0));
    Some(deferred(anchored.child(content.element())))
}

fn paint(
    tiles: &[Tile],
    origin: Point<Pixels>,
    browser: &gpui::Entity<Browser>,
    window: &mut Window,
    cx: &mut App,
) {
    let mut labels = Vec::new();
    let mut outlines = Vec::new();
    {
        let browser = browser.read(cx);
        let tree = browser.browse.tree();
        for tile in tiles {
            let Appearance { color, shaded, dimmed, label } = appearance(tile, browser);
            // A gap of one pixel separates neighbours.
            let mut rect = tile.rect;
            rect.width = (rect.width - 1.0).max(1.0);
            rect.height = (rect.height - 1.0).max(1.0);
            let bounds = to_bounds(rect, origin);
            window.paint_quad(fill(bounds, color));
            if shaded {
                cushion::paint(bounds, window);
            }
            if dimmed {
                window.paint_quad(fill(bounds, Hsla::from(rgb(theme::BACKGROUND)).opacity(0.75)));
            }

            if let Some((color, with_size)) = label {
                labels.push((tile.node, bounds, color, with_size));
            }
            if browser.browse.is_selected(tile.node) {
                outlines.push((bounds, gpui::white()));
            } else if browser.hovered == Some(tile.node) {
                outlines.push((bounds, gpui::white().opacity(0.6)));
            }
        }
        // Texts are created here to end the borrow of the tree before painting them.
        labels
            .iter()
            .filter_map(|(node, bounds, color, with_size)| {
                let text =
                    label_text(tree.name(*node), tree.size(*node), bounds.size.width, *with_size)?;
                Some((bounds.origin, text, *color))
            })
            .collect::<Vec<_>>()
    }
    .into_iter()
    .for_each(|(origin, text, color)| paint_label(origin, text, color, window, cx));

    for (bounds, color) in outlines {
        window.paint_quad(outline(bounds, color, BorderStyle::Solid).border_widths(px(2.0)));
    }
}

struct Appearance {
    color: Hsla,
    /// Whether it looks like a cushion instead of flat.
    shaded: bool,
    /// Whether it stands back because other types are highlighted.
    dimmed: bool,
    /// If there is room for a label, its color and whether it may include the size.
    label: Option<(Hsla, bool)>,
}

fn appearance(tile: &Tile, browser: &Browser) -> Appearance {
    let Rect { width, height, .. } = tile.rect;
    match tile.style {
        TileStyle::Folder { header } => {
            let color = theme::shade(rgb(theme::FOLDER), 1.0 + 0.12 * f32::from(tile.depth.min(6)));
            debug_assert!(!header || height >= HEADER_HEIGHT);
            let label = header.then(|| (rgb(theme::MUTED).into(), true));
            Appearance { color, shaded: false, dimmed: false, label }
        }
        TileStyle::Leaf(kind) => {
            let mut color: Hsla = theme::kind(kind).into();
            let dimmed = browser.highlighted_kind.is_some_and(|highlighted| highlighted != kind);
            if dimmed {
                color.s *= 0.4;
            }
            let shaded = width.min(height) >= MIN_SHADED_SIDE;
            let fits = width >= MIN_LABEL_SIZE.0 && height >= MIN_LABEL_SIZE.1;
            let text = if dimmed { rgb(theme::MUTED).into() } else { gpui::black().opacity(0.85) };
            Appearance { color, shaded, dimmed, label: fits.then_some((text, true)) }
        }
    }
}

fn to_bounds(rect: Rect, origin: Point<Pixels>) -> Bounds<Pixels> {
    Bounds {
        origin: origin + point(px(rect.x), px(rect.y)),
        size: size(px(rect.width), px(rect.height)),
    }
}

/// The name, shortened to fit, followed by the size if there is room for both.
fn label_text(name: &str, bytes: u64, width: Pixels, with_size: bool) -> Option<SharedString> {
    let available = ((width.as_f32() - 8.0) / CHARACTER_WIDTH) as usize;
    let length = name.chars().count();
    // Shaping rejects line breaks, which file names may contain.
    let clean = |character: char| if character.is_control() { ' ' } else { character };
    if length > available {
        let shortened: String = name.chars().take(available.checked_sub(1)?).map(clean).collect();
        return Some(format!("{shortened}…").into());
    }
    let mut text: String = name.chars().map(clean).collect();
    let size = format::bytes(bytes);
    if with_size && length + 2 + size.len() <= available {
        text.push_str("  ");
        text.push_str(&size);
    }
    Some(text.into())
}

fn paint_label(
    origin: Point<Pixels>,
    text: SharedString,
    color: Hsla,
    window: &mut Window,
    cx: &mut App,
) {
    let mut run = window.text_style().to_run(text.len());
    run.color = color;
    let line = window.text_system().shape_line(text, FONT_SIZE, &[run], None);
    // A label that cannot be drawn is no reason to fail; the tile remains usable.
    let _ = line.paint(
        origin + point(px(4.0), px(1.0)),
        LINE_HEIGHT,
        TextAlign::Left,
        None,
        window,
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_shrink_with_the_tile() {
        let label = |width| label_text("holiday.mov", 2_000_000, px(width), true);
        assert_eq!(label(300.0).unwrap(), "holiday.mov  2.0 MB");
        assert_eq!(label(80.0).unwrap(), "holiday.mov");
        assert_eq!(label(50.0).unwrap(), "holid…");
        assert_eq!(label(5.0), None);
        assert_eq!(label_text("a\nb", 1, px(40.0), false).unwrap(), "a b");
    }
}
