//! Confirmation and progress of deletions.

use gpui::{Context, Div, div, prelude::*, rgb};
use treeasure_core::browse::DeletePlan;
use treeasure_core::delete::{Method, TRASH};
use treeasure_core::format;

use super::browser::{Browser, DeleteJob};
use super::components::{ButtonStyle, button, modal, path_label, progress_bar};
use super::theme;

const LISTED_ITEMS: usize = 8;

pub fn confirm(plan: &DeletePlan, cx: &mut Context<Browser>) -> impl IntoElement + use<> {
    let count = plan.targets.len();
    let possible = count > 0;
    let title = if possible {
        format!("Delete {} ({})?", format::plural(count as u64, "item"), format::bytes(plan.size))
    } else {
        "This cannot be deleted".to_owned()
    };
    let paths = plan
        .targets
        .iter()
        .take(LISTED_ITEMS)
        .map(|target| path_label(target.path.display().to_string()));
    let more = count.saturating_sub(LISTED_ITEMS);
    let protected = plan.protected.iter().take(LISTED_ITEMS).map(|path| {
        let text = format!("Protected, will be kept: {}", path.display());
        path_label(text).text_color(rgb(theme::WARNING))
    });
    let explanation = match (possible, plan.in_trash, plan.in_wsl) {
        (false, ..) => {
            "Your system or account depends on it. You can still delete things inside.".to_owned()
        }
        (true, _, true) => {
            "This includes files in WSL, which has no Recycle Bin, so it cannot be undone."
                .to_owned()
        }
        (true, true, _) => format!("This includes items from the {TRASH}, so it cannot be undone."),
        (true, false, false) => {
            format!("Items in the {TRASH} can be put back, but take up space until you empty it.")
        }
    };

    modal(
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_lg().child(title))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .text_sm()
                    .text_color(rgb(theme::MUTED))
                    .children(paths)
                    .when(more > 0, |list| list.child(format!("and {more} more")))
                    .children(protected),
            )
            .child(div().text_sm().child(explanation))
            .child(
                buttons()
                    .child(
                        button("dialog-cancel", "Cancel", ButtonStyle::Normal, true)
                            .on_press(cx.listener(|this, _, _, cx| this.close_dialog(cx))),
                    )
                    .when(possible, |row| {
                        row.child(
                            button(
                                "dialog-permanent",
                                "Delete permanently",
                                ButtonStyle::Danger,
                                true,
                            )
                            .on_press(cx.listener(|this, _, _, cx| {
                                this.start_delete(Method::Permanent, cx);
                            })),
                        )
                    })
                    .when(plan.can_use_trash(), |row| {
                        row.child(
                            button(
                                "dialog-trash",
                                format!("Move to {TRASH}"),
                                ButtonStyle::Primary,
                                true,
                            )
                            .on_press(cx.listener(|this, _, _, cx| {
                                this.start_delete(Method::Trash, cx);
                            })),
                        )
                    }),
            ),
    )
}

pub fn deleting(job: &DeleteJob) -> impl IntoElement + use<> {
    let progress = job.progress.clone();
    let cancelled = progress.cancel.is_cancelled();
    let title = match job.method {
        _ if cancelled => "Stopping…".to_owned(),
        Method::Trash => format!("Moving to the {TRASH}…"),
        Method::Permanent => "Deleting…".to_owned(),
    };
    let count = format!(
        "{} of {}",
        format::count(progress.done().min(progress.total())),
        format::plural(progress.total(), "file")
    );
    modal(
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_lg().child(title))
            .child(progress_bar(progress.fraction(), theme::ACCENT))
            .child(div().text_sm().text_color(rgb(theme::MUTED)).child(count))
            .child(
                buttons().child(
                    button("stop", "Stop", ButtonStyle::Normal, !cancelled)
                        .on_press(move |_, _, _| progress.cancel.cancel()),
                ),
            ),
    )
}

fn buttons() -> Div {
    div().pt_2().flex().justify_end().gap_2()
}
