//! Progress of a running scan.

use gpui::{Context, div, prelude::*, px, rgb};
use treeasure_core::format;

use super::components::{ButtonStyle, button, progress_bar};
use super::theme;
use crate::app::{ScanJob, Treeasure};

pub fn render(job: &ScanJob, cx: &mut Context<Treeasure>) -> impl IntoElement {
    let progress = &job.progress;
    let fraction = progress.fraction();
    // All folders are read; what remains is assembling and analysing the tree.
    let title = if fraction >= 1.0 {
        "Analysing…".to_owned()
    } else {
        format!("Scanning {}", job.root.display())
    };
    let found = format!(
        "{} · {}",
        format::plural(progress.files(), "file"),
        format::bytes(progress.bytes())
    );
    let elapsed = format!("{:.0} s", job.started.elapsed().as_secs_f32());

    div().size_full().flex().items_center().justify_center().child(
        div()
            .w(px(520.0))
            .flex()
            .flex_col()
            .gap_4()
            .child(div().text_xl().truncate().child(title))
            .child(progress_bar(fraction, theme::ACCENT))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_sm()
                    .text_color(rgb(theme::MUTED))
                    .child(found)
                    .child(format!("{:.0}% · {elapsed}", fraction * 100.0)),
            )
            .child(
                div().flex().child(
                    button("cancel-scan", "Cancel", ButtonStyle::Normal, true)
                        .on_press(cx.listener(|this, _, _, cx| this.show_welcome(None, cx))),
                ),
            ),
    )
}
