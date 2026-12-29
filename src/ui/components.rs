//! Building blocks shared by the screens.

use gpui::{
    AnyView, App, Context, Div, ElementId, Render, SharedString, Stateful, Window, div, prelude::*,
    px, relative, rgb,
};
use treeasure_core::{NodeId, Tree, format};

use super::theme;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonStyle {
    Normal,
    Primary,
    Danger,
}

/// A button without behaviour. A disabled one ignores the listener passed to [`on_press`].
///
/// [`on_press`]: Button::on_press
pub struct Button {
    element: Stateful<Div>,
    enabled: bool,
}

pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    style: ButtonStyle,
    enabled: bool,
) -> Button {
    let (background, hover) = match style {
        ButtonStyle::Normal => (theme::RAISED, theme::RAISED_HOVER),
        ButtonStyle::Primary => (theme::ACCENT, 0x6aa0ff),
        ButtonStyle::Danger => (theme::DANGER, theme::DANGER_HOVER),
    };
    let element = div()
        .id(id)
        .flex_none()
        .px_3()
        .py_1()
        .rounded_md()
        .bg(rgb(background))
        .text_sm()
        .whitespace_nowrap()
        .child(label.into())
        .map(|button| {
            if enabled {
                button.cursor_pointer().hover(move |style| style.bg(rgb(hover)))
            } else {
                button.opacity(0.4)
            }
        });
    Button { element, enabled }
}

impl Button {
    pub fn on_press(
        self,
        listener: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div> {
        if self.enabled { self.element.on_click(listener) } else { self.element }
    }
}

pub fn checkbox(id: &'static str, label: &'static str, checked: bool) -> Stateful<Div> {
    let (color, mark) = if checked { (theme::ACCENT, "✓") } else { (theme::RAISED, "") };
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .text_sm()
        .cursor_pointer()
        .child(
            div()
                .size(px(16.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .border_1()
                .border_color(rgb(theme::BORDER))
                .bg(rgb(color))
                .text_xs()
                .child(mark),
        )
        .child(label)
}

/// A horizontal bar filled from 0 to 1.
pub fn progress_bar(fraction: f32, color: u32) -> Div {
    div()
        .w_full()
        .h(px(8.0))
        .rounded_full()
        .overflow_hidden()
        .bg(rgb(theme::RAISED))
        .child(div().h_full().rounded_full().bg(rgb(color)).w(relative(fraction.clamp(0.0, 1.0))))
}

/// A dimmed layer over the whole window with a card in its middle. Blocks what is behind it.
pub fn modal(card: impl IntoElement) -> Div {
    div()
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui::black().opacity(0.55))
        .child(
            div()
                .w(px(520.0))
                .p_5()
                .flex()
                .flex_col()
                .gap_3()
                .rounded_xl()
                .border_1()
                .border_color(rgb(theme::BORDER))
                .bg(rgb(theme::PANEL))
                .shadow_lg()
                .child(card),
        )
}

struct Tooltip(SharedString);

/// Wide enough for most names; longer ones wrap.
const MAX_TOOLTIP_WIDTH: f32 = 460.0;

impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        tooltip_box().child(self.0.clone())
    }
}

fn tooltip_box() -> Div {
    div()
        .max_w(px(MAX_TOOLTIP_WIDTH))
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(rgb(theme::BORDER))
        .bg(rgb(theme::RAISED))
        .text_color(rgb(theme::TEXT))
        .text_xs()
}

/// Describes a file or folder, starting with its full name.
#[derive(Clone)]
pub struct NodeTooltip {
    name: SharedString,
    detail: SharedString,
}

impl NodeTooltip {
    pub fn new(tree: &Tree, node: NodeId) -> Self {
        let content = if tree.is_dir(node) {
            format::plural(tree.files(node), "file")
        } else {
            tree.kind(node).label().to_owned()
        };
        Self {
            name: tree.name(node).to_owned().into(),
            detail: format!("{} · {content}", format::bytes(tree.size(node))).into(),
        }
    }

    pub fn element(&self) -> Div {
        tooltip_box()
            .shadow_md()
            .child(self.name.clone())
            .child(div().text_color(rgb(theme::MUTED)).child(self.detail.clone()))
    }

    /// To be passed to `tooltip` of an element.
    pub fn build(self) -> impl Fn(&mut Window, &mut App) -> AnyView {
        move |_, cx| cx.new(|_| self.clone()).into()
    }
}

impl Render for NodeTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.element()
    }
}

/// To be passed to `tooltip` of an element.
pub fn tooltip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let text = text.into();
    move |_, cx| {
        let text = text.clone();
        cx.new(|_| Tooltip(text)).into()
    }
}

/// A path on one line. If it does not fit, its middle is left out: the end matters the most.
pub fn path_label(path: impl Into<SharedString>) -> Div {
    div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis_middle().child(path.into())
}
