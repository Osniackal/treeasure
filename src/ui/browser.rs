//! The result of a scan: folder outline, treemap, and everything that acts on the selection.

use std::rc::Rc;
use std::sync::Arc;

use freegui_core::browse::{Browse, DeletePlan};
use freegui_core::delete::{self, Method, Outcome};
use freegui_core::progress::DeleteProgress;
use freegui_core::treemap::{self as layout, Tile};
use freegui_core::{Kind, NodeId, format, volumes};
use gpui::{
    App, Bounds, ClipboardItem, Context, Div, Entity, FocusHandle, KeyBinding, Menu, MenuItem,
    Modifiers, Pixels, Point, Render, ScrollStrategy, Size, Task, UniformListScrollHandle, Window,
    actions, anchored, deferred, div, prelude::*, px, rgb,
};

use super::components::{ButtonStyle, button, path_label, tooltip};
use super::sidebar::Tab;
use super::{dialog, sidebar, theme, treemap};
use crate::app::{FreeGui, redraw_regularly};

actions!(
    browser,
    [
        ZoomIn,
        ZoomOut,
        Reveal,
        Open,
        CopyPath,
        Delete,
        Dismiss,
        Confirm,
        SelectPrevious,
        SelectNext,
        Expand,
        Collapse
    ]
);

const CONTEXT: &str = "Browser";

pub fn bind_keys(cx: &mut App) {
    let context = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("cmd-down", ZoomIn, context),
        KeyBinding::new("cmd-=", ZoomIn, context),
        KeyBinding::new("cmd-up", ZoomOut, context),
        KeyBinding::new("cmd--", ZoomOut, context),
        KeyBinding::new("cmd-shift-r", Reveal, context),
        KeyBinding::new("cmd-c", CopyPath, context),
        KeyBinding::new("cmd-backspace", Delete, context),
        KeyBinding::new("escape", Dismiss, context),
        KeyBinding::new("enter", Confirm, context),
        KeyBinding::new("up", SelectPrevious, context),
        KeyBinding::new("down", SelectNext, context),
        KeyBinding::new("right", Expand, context),
        KeyBinding::new("left", Collapse, context),
    ]);
}

pub fn menu() -> Menu {
    Menu::new("Selection").items([
        MenuItem::action("Zoom In", ZoomIn),
        MenuItem::action("Zoom Out", ZoomOut),
        MenuItem::separator(),
        MenuItem::action("Open", Open),
        MenuItem::action("Reveal in Finder", Reveal),
        MenuItem::action("Copy Path", CopyPath),
        MenuItem::separator(),
        MenuItem::action("Delete…", Delete),
    ])
}

/// Identifies what a treemap layout was made for.
#[derive(PartialEq)]
struct LayoutKey {
    zoom: NodeId,
    revision: u64,
    size: Size<Pixels>,
}

pub struct DeleteJob {
    pub progress: Arc<DeleteProgress>,
    pub method: Method,
    _task: Task<()>,
}

pub struct Message {
    text: String,
    is_error: bool,
}

pub struct Browser {
    pub browse: Browse,
    pub tab: Tab,
    /// When set, files of other kinds are dimmed.
    pub highlighted_kind: Option<Kind>,
    /// The node under the pointer in the treemap.
    pub hovered: Option<NodeId>,
    /// Where the pointer last was in the treemap.
    pub pointer: Point<Pixels>,
    pub list_scroll: UniformListScrollHandle,
    pub treemap_bounds: Bounds<Pixels>,
    tiles: Rc<[Tile]>,
    tiles_key: Option<LayoutKey>,
    context_menu: Option<Point<Pixels>>,
    plan: Option<DeletePlan>,
    job: Option<DeleteJob>,
    message: Option<Message>,
    focus: FocusHandle,
}

impl Browser {
    pub fn new(browse: Browse, focus: FocusHandle) -> Self {
        Self {
            browse,
            tab: Tab::Folders,
            highlighted_kind: None,
            hovered: None,
            pointer: Point::default(),
            list_scroll: UniformListScrollHandle::new(),
            treemap_bounds: Bounds::default(),
            tiles: Rc::new([]),
            tiles_key: None,
            context_menu: None,
            plan: None,
            job: None,
            message: None,
            focus,
        }
    }

    pub fn is_deleting(&self) -> bool {
        self.job.is_some()
    }

    /// The treemap for the current zoom level, computed again only if something changed.
    pub fn tiles(&mut self, size: Size<Pixels>) -> Rc<[Tile]> {
        let key = LayoutKey { zoom: self.browse.zoom(), revision: self.browse.revision(), size };
        if self.tiles_key.as_ref() != Some(&key) {
            let (width, height) = (size.width.as_f32(), size.height.as_f32());
            self.tiles = layout::layout(self.browse.tree(), key.zoom, width, height).into();
            self.tiles_key = Some(key);
        }
        self.tiles.clone()
    }

    /// The treemap as last displayed.
    pub fn current_tiles(&self) -> &[Tile] {
        &self.tiles
    }

    /// The node drawn at a position of the window.
    pub fn node_at(&self, position: Point<Pixels>) -> Option<NodeId> {
        let position = position - self.treemap_bounds.origin;
        let tile = layout::hit(&self.tiles, position.x.as_f32(), position.y.as_f32())?;
        Some(tile.node)
    }

    /// Selects a node on behalf of a click: on its own, or with ⇧ or ⌘ in addition to others.
    /// `order` lists the nodes displayed where the click happened, for selecting a range of them.
    pub fn click(
        &mut self,
        node: NodeId,
        modifiers: Modifiers,
        order: impl FnOnce(&Self) -> Vec<NodeId>,
        cx: &mut Context<Self>,
    ) {
        if modifiers.shift {
            let order = order(self);
            self.browse.select_range(node, &order);
        } else if modifiers.platform {
            self.browse.toggle_selected(node);
        } else {
            self.browse.select(node);
        }
        cx.notify();
    }

    pub fn show_in_outline(&mut self, node: NodeId) {
        if self.tab == Tab::Folders
            && let Some(row) = self.browse.reveal(node)
        {
            self.list_scroll.scroll_to_item(row, ScrollStrategy::Center);
        }
    }

    pub fn show_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.list_scroll = UniformListScrollHandle::new();
        cx.notify();
    }

    pub fn zoom_to(&mut self, node: NodeId, cx: &mut Context<Self>) {
        self.browse.zoom_to(node);
        self.hovered = None;
        cx.notify();
    }

    pub fn zoom_towards(&mut self, node: NodeId, cx: &mut Context<Self>) {
        self.browse.zoom_towards(node);
        self.hovered = None;
        cx.notify();
    }

    pub fn zoom_out(&mut self, cx: &mut Context<Self>) {
        self.browse.zoom_out();
        self.hovered = None;
        cx.notify();
    }

    fn zoom_in(&mut self, cx: &mut Context<Self>) {
        if let Some(node) = self.browse.cursor() {
            self.zoom_to(node, cx);
        }
    }

    pub fn open_context_menu(
        &mut self,
        node: NodeId,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if !self.browse.is_selected(node) {
            self.browse.select(node);
        }
        self.context_menu = Some(position);
        cx.notify();
    }

    fn reveal(&mut self, cx: &mut Context<Self>) {
        if let Some(node) = self.browse.cursor() {
            cx.reveal_path(&self.browse.tree().path(node));
        }
    }

    fn open(&mut self, cx: &mut Context<Self>) {
        if let Some(node) = self.browse.cursor() {
            cx.open_with_system(&self.browse.tree().path(node));
        }
    }

    fn copy_paths(&mut self, cx: &mut Context<Self>) {
        let tree = self.browse.tree();
        let paths = self.browse.selection().iter().map(|id| tree.path(*id).display().to_string());
        let paths: Vec<_> = paths.collect();
        if !paths.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(paths.join("\n")));
        }
    }

    fn ask_to_delete(&mut self, cx: &mut Context<Self>) {
        if self.job.is_none() && !self.browse.selection().is_empty() {
            self.plan = Some(self.browse.plan_delete());
            cx.notify();
        }
    }

    pub fn close_dialog(&mut self, cx: &mut Context<Self>) {
        self.plan = None;
        cx.notify();
    }

    /// Enter only ever confirms the recoverable choice.
    fn confirm(&mut self, cx: &mut Context<Self>) {
        if self.plan.as_ref().is_some_and(|plan| !plan.in_trash) {
            self.start_delete(Method::Trash, cx);
        }
    }

    /// Carries out the plan of the open dialog.
    pub fn start_delete(&mut self, method: Method, cx: &mut Context<Self>) {
        let Some(plan) = self.plan.take_if(|plan| !plan.targets.is_empty()) else {
            return;
        };
        let total = plan.targets.iter().map(|target| target.files).sum();
        let progress = Arc::new(DeleteProgress::new(total));
        let work = cx.background_spawn({
            let (progress, home) = (progress.clone(), self.browse.home().to_owned());
            async move { delete::delete(&plan.targets, method, &home, &progress) }
        });
        let task = cx.spawn(async move |this, cx| {
            let redraw = cx.spawn({
                let this = this.clone();
                async move |cx| redraw_regularly(this, cx).await
            });
            let outcomes = work.await;
            drop(redraw);
            this.update(cx, |this, cx| this.finish_delete(&plan.nodes, &outcomes, method, cx)).ok();
        });
        self.message = None;
        self.job = Some(DeleteJob { progress, method, _task: task });
        cx.notify();
    }

    fn finish_delete(
        &mut self,
        nodes: &[NodeId],
        outcomes: &[Outcome],
        method: Method,
        cx: &mut Context<Self>,
    ) {
        let removed = format::bytes(self.browse.apply_outcomes(nodes, outcomes));
        self.message = Some(match unfinished(outcomes) {
            Some(problem) => Message { text: problem, is_error: true },
            None => {
                let text = match method {
                    Method::Trash => {
                        format!("Moved {removed} to the Trash. Empty the Trash to free the space.")
                    }
                    Method::Permanent => {
                        let free = volumes::space(self.browse.tree().root_path());
                        let free = free.map_or(String::new(), |(_, free)| {
                            format!(" {} are available now.", format::bytes(free))
                        });
                        format!("Deleted {removed}.{free}")
                    }
                };
                Message { text, is_error: false }
            }
        });
        self.job = None;
        self.hovered = None;
        cx.notify();
    }

    fn dismiss(&mut self, cx: &mut Context<Self>) {
        if self.context_menu.take().is_none() && self.plan.take().is_none() {
            if self.browse.selection().is_empty() {
                self.browse.zoom_out();
            } else {
                self.browse.clear_selection();
            }
        }
        cx.notify();
    }

    /// Keyboard navigation belongs to the outline, and pauses while a dialog is open.
    fn navigates(&self) -> bool {
        self.tab == Tab::Folders && self.plan.is_none() && self.job.is_none()
    }

    fn move_cursor(&mut self, by: isize, cx: &mut Context<Self>) {
        if self.navigates() {
            let row = self.browse.move_cursor(by);
            self.list_scroll.scroll_to_item(row, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn expand(&mut self, cx: &mut Context<Self>) {
        if self.navigates() {
            self.browse.expand_cursor();
            cx.notify();
        }
    }

    fn collapse(&mut self, cx: &mut Context<Self>) {
        if self.navigates() {
            if let Some(row) = self.browse.collapse_cursor() {
                self.list_scroll.scroll_to_item(row, ScrollStrategy::Nearest);
            }
            cx.notify();
        }
    }

    fn render_context_menu(
        &self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        type Command = fn(&mut Browser, &mut Context<Browser>);
        let items: [(&'static str, Command); 5] = [
            ("Zoom in", Browser::zoom_in),
            ("Open", Browser::open),
            ("Reveal in Finder", Browser::reveal),
            ("Copy path", Browser::copy_paths),
            ("Delete…", Browser::ask_to_delete),
        ];
        let items = items.map(|(label, command)| {
            div()
                .id(label)
                .px_3()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .hover(|style| style.bg(rgb(theme::ACCENT)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.context_menu = None;
                    command(this, cx);
                    cx.notify();
                }))
                .child(label)
        });
        deferred(
            anchored().position(position).snap_to_window_with_margin(px(8.0)).child(
                div()
                    .occlude()
                    .w(px(190.0))
                    .p_1()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .bg(rgb(theme::RAISED))
                    .shadow_lg()
                    .text_sm()
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        this.context_menu = None;
                        cx.notify();
                    }))
                    .children(items),
            ),
        )
    }

    /// Kinds of files with their share, which double as a filter of the treemap.
    fn render_legend(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let chips = self.browse.kinds().iter().map(|(kind, size)| {
            let kind = *kind;
            let active = self.highlighted_kind == Some(kind);
            div()
                .id(kind.label())
                .px_2()
                .py_0p5()
                .flex()
                .items_center()
                .gap_1p5()
                .rounded_md()
                .cursor_pointer()
                .when(active, |chip| chip.bg(rgb(theme::SELECTED)))
                .hover(|style| style.bg(rgb(theme::RAISED)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.highlighted_kind = (!active).then_some(kind);
                    cx.notify();
                }))
                .child(div().size(px(10.0)).rounded_sm().bg(theme::kind(kind)))
                .child(kind.label())
                .child(div().text_color(rgb(theme::MUTED)).child(format::bytes(*size)))
        });
        div().flex_none().p_1().flex().flex_wrap().text_xs().children(chips)
    }

    fn render_status(&self) -> impl IntoElement + use<> {
        let tree = self.browse.tree();
        let selected = self.browse.selection().len() as u64;
        let (text, color) = if let Some(node) = self.hovered {
            let path = tree.path(node).display().to_string();
            (format!("{}  —  {path}", format::bytes(tree.size(node))), theme::TEXT)
        } else if let Some(message) = &self.message {
            (message.text.clone(), if message.is_error { theme::WARNING } else { theme::TEXT })
        } else {
            let zoom = self.browse.zoom();
            let files = format::plural(tree.files(zoom), "file");
            (format!("{} in {files}", format::bytes(tree.size(zoom))), theme::MUTED)
        };
        let selection = (selected > 0).then(|| {
            let size = format::bytes(self.browse.selected_size());
            format!("{} selected · {size}", format::plural(selected, "item"))
        });
        div()
            .flex_none()
            .h(px(28.0))
            .px_3()
            .flex()
            .items_center()
            .gap_4()
            .border_t_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::PANEL))
            .text_xs()
            .child(path_label(text).flex_1().text_color(rgb(color)))
            .children(selection.map(|text| div().flex_none().child(text)))
    }

    /// Explains why numbers may be too low, and where to change that.
    fn render_unreadable(&self) -> Option<impl IntoElement + use<>> {
        let count = self.browse.unreadable().len() as u64;
        let examples = self.browse.unreadable().iter().take(8);
        let mut paths: Vec<_> = examples.map(|path| path.display().to_string()).collect();
        if count > 8 {
            paths.push("…".to_owned());
        }
        (count > 0).then(|| {
            let settings =
                "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles";
            div()
                .flex_none()
                .px_3()
                .py_1()
                .flex()
                .items_center()
                .justify_between()
                .bg(rgb(theme::RAISED))
                .text_xs()
                .child(
                    div()
                        .id("unreadable")
                        .text_color(rgb(theme::WARNING))
                        .tooltip(tooltip(paths.join("\n")))
                        .child(format!(
                            "{} could not be read and are missing here.",
                            format::plural(count, "folder")
                        )),
                )
                .when(cfg!(target_os = "macos"), |row| {
                    row.child(
                        div()
                            .id("full-disk-access")
                            .cursor_pointer()
                            .underline()
                            .on_click(move |_, _, cx| cx.open_url(settings))
                            .child("Allow Full Disk Access…"),
                    )
                })
        })
    }
}

/// Describes what kept a deletion from finishing, if anything.
fn unfinished(outcomes: &[Outcome]) -> Option<String> {
    let mut errors = outcomes.iter().filter_map(|outcome| match outcome {
        Outcome::Failed(error) => Some(error),
        _ => None,
    });
    if let Some(first) = errors.next() {
        let count = format::plural(1 + errors.count() as u64, "item");
        return Some(format!("Could not completely delete {count}: {first}. Rescan to update."));
    }
    outcomes.contains(&Outcome::Cancelled).then(|| {
        "Cancelled. Some files may be gone already; rescan to update the sizes.".to_owned()
    })
}

/// The bar above the browser: leaving, zooming, breadcrumbs, and actions for the selection.
pub fn navigation(browser: &Entity<Browser>, cx: &mut Context<FreeGui>) -> Div {
    let state = browser.read(cx);
    let browse = &state.browse;
    let idle = !state.is_deleting() && state.plan.is_none();
    let has_selection = !browse.selection().is_empty() && idle;
    let zoomed = browse.zoom() != NodeId::ROOT;
    let lineage = browse.tree().lineage(browse.zoom());
    let last = lineage.len() - 1;
    let crumbs: Vec<_> = lineage
        .into_iter()
        .map(|node| (node, browse.tree().name(node).to_owned()))
        .enumerate()
        .collect();

    // Wraps a method of the browser as a click listener.
    let on_browser = |command: fn(&mut Browser, &mut Context<Browser>)| {
        let browser = browser.clone();
        move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| browser.update(cx, command)
    };

    let crumbs = crumbs.into_iter().map(|(index, (node, name))| {
        let browser = browser.clone();
        div()
            .flex()
            .items_center()
            .min_w_0()
            .when(index > 0, |crumb| crumb.child(div().text_color(rgb(theme::MUTED)).child("›")))
            .child(
                div()
                    .id(("crumb", index))
                    .px_1p5()
                    .rounded_md()
                    .truncate()
                    .cursor_pointer()
                    .when(index < last, |crumb| crumb.text_color(rgb(theme::MUTED)))
                    .hover(|style| style.bg(rgb(theme::RAISED)))
                    .on_click(move |_, _, cx| browser.update(cx, |this, cx| this.zoom_to(node, cx)))
                    .child(name),
            )
    });

    div()
        .flex_none()
        .h(px(44.0))
        .px_3()
        .flex()
        .items_center()
        .gap_2()
        .border_b_1()
        .border_color(rgb(theme::BORDER))
        .bg(rgb(theme::PANEL))
        .child(
            button("start", "‹ Start", ButtonStyle::Normal, idle)
                .on_press(cx.listener(|this, _, _, cx| this.show_welcome(None, cx))),
        )
        .child(
            button("rescan", "Rescan", ButtonStyle::Normal, idle)
                .on_press(cx.listener(|this, _, _, cx| this.rescan(cx)))
                .tooltip(tooltip("⌘R")),
        )
        .child(
            button("zoom-out", "Zoom out", ButtonStyle::Normal, zoomed && idle)
                .on_press(on_browser(Browser::zoom_out))
                .tooltip(tooltip("⌘↑")),
        )
        .child(
            button("zoom-in", "Zoom in", ButtonStyle::Normal, has_selection)
                .on_press(on_browser(Browser::zoom_in))
                .tooltip(tooltip("⌘↓ or double-click")),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .overflow_hidden()
                .text_sm()
                .children(crumbs),
        )
        .child(
            button("reveal", "Reveal", ButtonStyle::Normal, has_selection)
                .on_press(on_browser(Browser::reveal))
                .tooltip(tooltip("Show in Finder  ⇧⌘R")),
        )
        .child(
            button("delete", "Delete…", ButtonStyle::Danger, has_selection)
                .on_press(on_browser(Browser::ask_to_delete))
                .tooltip(tooltip("⌘⌫")),
        )
}

impl Render for Browser {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dialog = match (&self.job, &self.plan) {
            (Some(job), _) => Some(dialog::deleting(job).into_any_element()),
            (None, Some(plan)) => Some(dialog::confirm(plan, cx).into_any_element()),
            (None, None) => None,
        };
        let context_menu = self.context_menu.map(|position| self.render_context_menu(position, cx));

        let covered = dialog.is_some() || context_menu.is_some();
        let tooltip = if covered { None } else { treemap::tooltip(self) };

        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom_in(cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom_out(cx)))
            .on_action(cx.listener(|this, _: &Reveal, _, cx| this.reveal(cx)))
            .on_action(cx.listener(|this, _: &Open, _, cx| this.open(cx)))
            .on_action(cx.listener(|this, _: &CopyPath, _, cx| this.copy_paths(cx)))
            .on_action(cx.listener(|this, _: &Delete, _, cx| this.ask_to_delete(cx)))
            .on_action(cx.listener(|this, _: &Dismiss, _, cx| this.dismiss(cx)))
            .on_action(cx.listener(|this, _: &Confirm, _, cx| this.confirm(cx)))
            .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| this.move_cursor(-1, cx)))
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.move_cursor(1, cx)))
            .on_action(cx.listener(|this, _: &Expand, _, cx| this.expand(cx)))
            .on_action(cx.listener(|this, _: &Collapse, _, cx| this.collapse(cx)))
            .children(self.render_unreadable())
            .child(
                div().flex_1().min_h_0().flex().child(sidebar::render(self, cx)).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().flex_1().min_h_0().p_1().child(treemap::render(cx)))
                        .child(self.render_legend(cx)),
                ),
            )
            .child(self.render_status())
            .children(tooltip)
            .children(context_menu)
            .children(dialog)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_failures_before_cancellation() {
        assert_eq!(unfinished(&[Outcome::Deleted]), None);
        let failed = || Outcome::Failed("busy".to_owned());
        let text = unfinished(&[failed(), Outcome::Deleted, failed(), Outcome::Cancelled]).unwrap();
        assert!(text.contains("2 items: busy"), "{text}");
        assert!(unfinished(&[Outcome::Cancelled]).unwrap().starts_with("Cancelled"));
    }
}
