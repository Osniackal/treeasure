//! The bar below the treemap that shows which types of files the current folder consists of.

use gpui::{
    AnyElement, Context, Div, Stateful, div, linear_color_stop, linear_gradient, prelude::*, px,
    relative, rgb,
};
use treeasure_core::composition::{Composition, Filter, Section};
use treeasure_core::{Group, Kind, format};

use super::browser::Browser;
use super::theme;

const BAR_HEIGHT: f32 = 18.0;
/// Keeps sections with a tiny share visible and possible to point at.
const MIN_SECTION_WIDTH: f32 = 4.0;

/// Which types stand out in the treemap and the bars, by pointing at them or for good.
#[derive(Default)]
pub struct Highlight {
    pinned: Option<Filter>,
    kind: Option<Kind>,
    /// The group whose own bar is open.
    group: Option<Group>,
    over_overview: bool,
    over_details: bool,
}

impl Highlight {
    /// The types to highlight, if any. What is being pointed at has priority.
    pub fn filter(&self) -> Option<Filter> {
        self.kind.map(Filter::Kind).or(self.group.map(Filter::Group)).or(self.pinned)
    }

    pub fn toggle(&mut self, filter: Filter) {
        self.pinned = (self.pinned != Some(filter)).then_some(filter);
    }

    /// Adapts to a new composition. What has been pointed at is not there anymore, and a type that
    /// does not occur could not be deselected.
    pub fn reset(&mut self, composition: &Composition) {
        let pinned = self.pinned.filter(|filter| composition.contains(*filter));
        *self = Self { pinned, ..Self::default() };
    }

    fn point_at(&mut self, filter: Filter, inside: bool) {
        match (filter, inside) {
            (Filter::Kind(kind), true) => self.kind = Some(kind),
            // The pointer may have entered the next section before leaving this one.
            (Filter::Kind(kind), false) => self.kind = self.kind.filter(|other| *other != kind),
            (Filter::Group(group), true) => {
                self.group = Some(group);
                self.over_overview = true;
            }
            // The bar of the group stays open while the pointer is on its way there.
            (Filter::Group(_), false) => {}
        }
    }

    fn over_overview(&mut self, inside: bool) {
        self.over_overview = inside;
        self.close_unless_over();
    }

    /// `group` is the one shown by the details, which might have been closed by leaving the
    /// overview in the same movement.
    fn over_details(&mut self, group: Group, inside: bool) {
        self.over_details = inside;
        if inside {
            self.group = Some(group);
        }
        self.close_unless_over();
    }

    fn close_unless_over(&mut self) {
        if !self.over_overview && !self.over_details {
            self.group = None;
        }
    }

    /// Whether a section stands back because others are highlighted.
    fn dims(&self, section: Filter) -> bool {
        self.filter().is_some_and(|filter| match section {
            Filter::Kind(kind) => !filter.matches(kind),
            Filter::Group(group) => match filter {
                Filter::Kind(kind) => kind.group() != group,
                Filter::Group(other) => other != group,
            },
        })
    }
}

pub fn render(browser: &Browser, cx: &mut Context<Browser>) -> impl IntoElement + use<> {
    let composition = browser.browse.composition();
    let sections = composition.overview();
    let details = browser.highlight.group.map(|group| {
        // Lies on top of the treemap, so that nothing moves when it appears.
        div()
            .id("details")
            .occlude()
            .absolute()
            .left_0()
            .right_0()
            .bottom(relative(1.0))
            .px_1()
            .py_2()
            .flex()
            .flex_col()
            .gap_1()
            .border_t_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::RAISED))
            .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
                this.highlight.over_details(group, *inside);
                cx.notify();
            }))
            .children(bar_and_legend(browser, &composition.kinds_of(group), true, cx))
    });
    div()
        .id("composition")
        .relative()
        .flex_none()
        .px_1()
        .py_2()
        .flex()
        .flex_col()
        .gap_1()
        .on_hover(cx.listener(|this, inside: &bool, _, cx| {
            this.highlight.over_overview(*inside);
            cx.notify();
        }))
        .children(bar_and_legend(browser, &sections, false, cx))
        .children(details)
}

/// Details have their bar at the bottom, next to the one they belong to.
fn bar_and_legend(
    browser: &Browser,
    sections: &[Section],
    details: bool,
    cx: &mut Context<Browser>,
) -> [AnyElement; 2] {
    let bar = div()
        .w_full()
        .h(px(BAR_HEIGHT))
        .flex()
        .gap(px(1.0))
        .rounded_md()
        .overflow_hidden()
        .children(sections.iter().map(|section| bar_section(browser, *section, cx)));
    let legend = div()
        .flex()
        .flex_wrap()
        .text_xs()
        .children(sections.iter().map(|section| chip(browser, *section, cx)));
    let mut parts = [bar.into_any_element(), legend.into_any_element()];
    if details {
        parts.reverse();
    }
    parts
}

fn bar_section(browser: &Browser, section: Section, cx: &mut Context<Browser>) -> Stateful<Div> {
    let color = theme::filter(section.filter);
    let background = linear_gradient(
        180.0,
        linear_color_stop(theme::shade(color, 1.1), 0.0),
        linear_color_stop(theme::shade(color, 0.8), 1.0),
    );
    interactive("section", browser, section, cx)
        .h_full()
        .flex_basis(px(0.0))
        // Flexbox does not fill the line if the factors add up to less than one.
        .flex_grow(section.size as f32)
        .min_w(px(MIN_SECTION_WIDTH))
        .bg(background)
}

fn chip(browser: &Browser, section: Section, cx: &mut Context<Browser>) -> Stateful<Div> {
    let highlight = &browser.highlight;
    let highlighted = highlight.filter().is_some() && !highlight.dims(section.filter);
    interactive("chip", browser, section, cx)
        .px_2()
        .py_0p5()
        .flex()
        .items_center()
        .gap_1p5()
        .rounded_md()
        .when(highlighted, |chip| chip.bg(rgb(theme::SELECTED)))
        .child(div().size(px(10.0)).rounded_sm().bg(theme::filter(section.filter)))
        .child(section.filter.label())
        .child(div().text_color(rgb(theme::MUTED)).child(format::bytes(section.size)))
}

/// The behaviour shared by everything that stands for a type: pointing at it highlights it, and a
/// click makes that permanent.
fn interactive(
    id: &'static str,
    browser: &Browser,
    section: Section,
    cx: &mut Context<Browser>,
) -> Stateful<Div> {
    let filter = section.filter;
    let index = match filter {
        Filter::Group(group) => group as usize,
        Filter::Kind(kind) => Group::ALL.len() + kind as usize,
    };
    div()
        .id((id, index))
        .cursor_pointer()
        .when(browser.highlight.dims(filter), |element| element.opacity(0.35))
        .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
            this.highlight.point_at(filter, *inside);
            cx.notify();
        }))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.highlight.toggle(filter);
            cx.notify();
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIDEO: Filter = Filter::Group(Group::Video);

    #[test]
    fn details_stay_open_on_the_way_from_the_overview() {
        // The two events of one movement may arrive in either order.
        for details_first in [true, false] {
            let mut highlight = Highlight::default();
            highlight.point_at(VIDEO, true);
            assert_eq!(highlight.filter(), Some(VIDEO));
            highlight.point_at(VIDEO, false);
            if details_first {
                highlight.over_details(Group::Video, true);
                highlight.over_overview(false);
            } else {
                highlight.over_overview(false);
                highlight.over_details(Group::Video, true);
            }
            highlight.point_at(Filter::Kind(Kind::Mpeg4), true);
            assert_eq!(highlight.filter(), Some(Filter::Kind(Kind::Mpeg4)));
            highlight.point_at(Filter::Kind(Kind::Mpeg4), false);
            assert_eq!(highlight.filter(), Some(VIDEO));
            highlight.over_details(Group::Video, false);
            assert_eq!(highlight.filter(), None);
        }
    }

    #[test]
    fn pointing_overrides_a_pinned_type_for_a_moment() {
        let mut highlight = Highlight::default();
        let pdf = Filter::Kind(Kind::Pdf);
        highlight.toggle(pdf);
        highlight.point_at(VIDEO, true);
        assert!(highlight.dims(pdf));
        highlight.over_overview(false);
        assert_eq!(highlight.filter(), Some(pdf));
        assert!(!highlight.dims(Filter::Group(Group::Documents)));

        highlight.reset(&Composition::new(vec![(Kind::Pdf, 1)]));
        assert_eq!(highlight.filter(), Some(pdf));
        highlight.reset(&Composition::new(vec![(Kind::Music, 1)]));
        assert_eq!(highlight.filter(), None);
    }
}
