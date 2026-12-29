//! Lists next to the treemap: folder outline, largest files, and cleanup suggestions.

use std::ops::Range;

use gpui::{
    AnyElement, ClickEvent, Context, Div, MouseButton, MouseDownEvent, Stateful, div, prelude::*,
    px, relative, rgb, uniform_list,
};
use treeasure_core::cleanup::Category;
use treeasure_core::{NodeId, format};

use super::browser::Browser;
use super::components::{NodeTooltip, path_label};
use super::theme;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Folders,
    LargestFiles,
    Cleanup,
}

impl Tab {
    const ALL: [(Tab, &'static str); 3] = [
        (Tab::Folders, "Folders"),
        (Tab::LargestFiles, "Largest files"),
        (Tab::Cleanup, "Cleanup"),
    ];
}

/// The nodes of the current list in the order they are displayed in.
fn listed(browser: &Browser) -> Vec<NodeId> {
    let browse = &browser.browse;
    match browser.tab {
        Tab::Folders => browse.rows().iter().map(|row| row.node).collect(),
        Tab::LargestFiles => browse.largest().to_vec(),
        Tab::Cleanup => browse.suggestions().iter().flat_map(|group| group.nodes.clone()).collect(),
    }
}

/// A line of the cleanup list. All lines of a list have to be equally high.
#[derive(Clone, Copy)]
enum CleanupLine {
    Group { index: usize, category: Category },
    Item(NodeId),
}

pub fn render(browser: &Browser, cx: &mut Context<Browser>) -> impl IntoElement + use<> {
    let tabs = Tab::ALL.map(|(tab, label)| {
        let active = browser.tab == tab;
        div()
            .id(label)
            .flex_1()
            .py_1()
            .flex()
            .justify_center()
            .rounded_md()
            .cursor_pointer()
            .text_color(rgb(if active { theme::TEXT } else { theme::MUTED }))
            .when(active, |tab| tab.bg(rgb(theme::RAISED_HOVER)))
            .on_click(cx.listener(move |this, _, _, cx| this.show_tab(tab, cx)))
            .child(label)
    });
    let list = match browser.tab {
        Tab::Folders => folders(browser, cx),
        Tab::LargestFiles => largest_files(browser, cx),
        Tab::Cleanup => cleanup(browser, cx),
    };
    div()
        .flex_none()
        .w(px(360.0))
        .h_full()
        .flex()
        .flex_col()
        .border_r_1()
        .border_color(rgb(theme::BORDER))
        .bg(rgb(theme::PANEL))
        .text_sm()
        .child(div().flex_none().p_2().child(
            div().p_0p5().flex().gap_0p5().rounded_lg().bg(rgb(theme::RAISED)).children(tabs),
        ))
        .child(div().flex_1().min_h_0().child(list))
}

fn folders(browser: &Browser, cx: &mut Context<Browser>) -> AnyElement {
    uniform_list(
        "folders",
        browser.browse.rows().len(),
        cx.processor(|this, range: Range<usize>, _, cx| {
            range.map(|index| folder_row(this, index, cx)).collect::<Vec<_>>()
        }),
    )
    .size_full()
    .track_scroll(&browser.list_scroll)
    .into_any_element()
}

fn folder_row(browser: &Browser, index: usize, cx: &mut Context<Browser>) -> Stateful<Div> {
    let browse = &browser.browse;
    let tree = browse.tree();
    let row = browse.rows()[index];
    let node = row.node;
    let parent_size = tree.parent(node).map_or(tree.size(node), |parent| tree.size(parent));
    let share = tree.size(node) as f32 / parent_size.max(1) as f32;
    let expanded = browse.is_expanded(node);
    let chevron = match (tree.is_dir(node) && !tree.children(node).is_empty(), expanded) {
        (true, true) => "▾",
        (true, false) => "▸",
        (false, _) => "",
    };
    let marker = if tree.is_dir(node) {
        div().size(px(10.0)).rounded_sm().border_1().border_color(rgb(theme::MUTED))
    } else {
        div().size(px(10.0)).rounded_sm().bg(theme::kind(tree.kind(node)))
    };

    selectable(browser, index, node, cx)
        .h(px(26.0))
        .pl(px(6.0 + 14.0 * f32::from(row.depth.min(14))))
        .child(
            div()
                .id(("chevron", index))
                .flex_none()
                .w(px(18.0))
                .flex()
                .justify_center()
                .text_color(rgb(theme::MUTED))
                // Expanding is not meant to change the selection.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.browse.set_expanded(node, !expanded);
                    cx.notify();
                }))
                .child(chevron),
        )
        .child(marker.flex_none())
        .child(div().flex_1().min_w_0().truncate().child(tree.name(node).to_owned()))
        .child(
            div()
                .flex_none()
                .w(px(48.0))
                .h(px(4.0))
                .rounded_full()
                .bg(rgb(theme::RAISED))
                .child(div().h_full().rounded_full().bg(rgb(theme::ACCENT)).w(relative(share))),
        )
        .child(size_column(tree.size(node)))
}

fn largest_files(browser: &Browser, cx: &mut Context<Browser>) -> AnyElement {
    uniform_list(
        "largest-files",
        browser.browse.largest().len(),
        cx.processor(|this, range: Range<usize>, _, cx| {
            let row = |index| item_row(this, index, this.browse.largest()[index], cx);
            range.map(row).collect::<Vec<_>>()
        }),
    )
    .size_full()
    .track_scroll(&browser.list_scroll)
    .into_any_element()
}

fn cleanup(browser: &Browser, cx: &mut Context<Browser>) -> AnyElement {
    let lines = cleanup_lines(browser);
    if lines.is_empty() {
        return div()
            .p_4()
            .text_color(rgb(theme::MUTED))
            .child("No caches, build output or other disposable files were found here.")
            .into_any_element();
    }
    uniform_list(
        "cleanup",
        lines.len(),
        cx.processor(move |this, range: Range<usize>, _, cx| {
            let row = |index: usize| match lines[index] {
                CleanupLine::Group { index: group, category } => {
                    group_row(this, group, category, cx)
                }
                CleanupLine::Item(node) => item_row(this, index, node, cx),
            };
            range.map(row).collect::<Vec<_>>()
        }),
    )
    .size_full()
    .track_scroll(&browser.list_scroll)
    .into_any_element()
}

fn cleanup_lines(browser: &Browser) -> Vec<CleanupLine> {
    let mut lines = Vec::new();
    for (index, group) in browser.browse.suggestions().iter().enumerate() {
        lines.push(CleanupLine::Group { index, category: group.category });
        lines.extend(group.nodes.iter().map(|node| CleanupLine::Item(*node)));
    }
    lines
}

fn group_row(
    browser: &Browser,
    index: usize,
    category: Category,
    cx: &mut Context<Browser>,
) -> Stateful<Div> {
    let browse = &browser.browse;
    let nodes = &browse.suggestions()[index].nodes;
    let size = nodes.iter().map(|node| browse.tree().size(*node)).sum();
    let all_selected = nodes.iter().all(|node| browse.is_selected(*node));
    div()
        .id(("group", index))
        .w_full()
        .h(px(44.0))
        .px_3()
        .flex()
        .items_center()
        .gap_2()
        .bg(rgb(theme::RAISED))
        .child(two_lines(category.label().to_owned(), category.consequence().to_owned()))
        .child(
            div()
                .id(("group-all", index))
                .flex_none()
                .px_1p5()
                .rounded_md()
                .text_xs()
                .text_color(rgb(theme::ACCENT))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(theme::RAISED_HOVER)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(group) = this.browse.suggestions().get(index) {
                        let nodes = group.nodes.clone();
                        this.browse.toggle_all(&nodes);
                        cx.notify();
                    }
                }))
                .child(if all_selected { "Select none" } else { "Select all" }),
        )
        .child(size_column(size))
}

/// A row for a file or folder outside of its hierarchy, which therefore shows its location.
fn item_row(
    browser: &Browser,
    index: usize,
    node: NodeId,
    cx: &mut Context<Browser>,
) -> Stateful<Div> {
    let tree = browser.browse.tree();
    let path = tree.path(node);
    let folder = path.parent().unwrap_or(&path);
    let location = match folder.strip_prefix(browser.browse.home()) {
        Ok(relative) => format!("~/{}", relative.display()),
        Err(_) => folder.display().to_string(),
    };
    selectable(browser, index, node, cx)
        .h(px(44.0))
        .pl_3()
        .child(two_lines(tree.name(node).to_owned(), location))
        .child(size_column(tree.size(node)))
}

/// The behaviour shared by all rows that stand for a node.
fn selectable(
    browser: &Browser,
    index: usize,
    node: NodeId,
    cx: &mut Context<Browser>,
) -> Stateful<Div> {
    let selected = browser.browse.is_selected(node);
    div()
        .id(("row", index))
        .w_full()
        .pr_3()
        .flex()
        .items_center()
        .gap_1p5()
        .when(selected, |row| row.bg(rgb(theme::SELECTED)))
        .when(!selected, |row| row.hover(|style| style.bg(rgb(theme::RAISED))))
        .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
            let modifiers = event.modifiers();
            // Quick clicks that change the selection are not meant to zoom.
            if event.click_count() == 2 && !modifiers.modified() {
                this.zoom_to(node, cx);
            } else {
                this.click(node, modifiers, listed, cx);
            }
        }))
        .tooltip(NodeTooltip::new(browser.browse.tree(), node).build())
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                this.open_context_menu(node, event.position, cx);
            }),
        )
}

fn two_lines(title: String, detail: String) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(div().truncate().child(title))
        .child(path_label(detail).text_xs().text_color(rgb(theme::MUTED)))
}

fn size_column(size: u64) -> Div {
    div()
        .flex_none()
        .w(px(66.0))
        .flex()
        .justify_end()
        .text_xs()
        .text_color(rgb(theme::MUTED))
        .child(format::bytes(size))
}
