//! Start screen: pick what to scan.

use gpui::{Context, div, prelude::*, px, rgb};
use treeasure_core::format;
use treeasure_core::paths::home;
use treeasure_core::volumes::Volume;

use super::components::{ButtonStyle, button, checkbox, progress_bar};
use super::theme;
use crate::app::Treeasure;

/// Above this share of used space, a volume is shown as nearly full.
const NEARLY_FULL: f32 = 0.9;

/// `wsl_files` is the setting of that name, or `None` if there is no WSL.
pub fn render(
    volumes: &[Volume],
    wsl_files: Option<bool>,
    error: Option<&str>,
    cx: &mut Context<Treeasure>,
) -> impl IntoElement {
    let volumes = volumes.iter().enumerate().map(|(index, volume)| {
        let color =
            if volume.used_fraction() > NEARLY_FULL { theme::DANGER } else { theme::ACCENT };
        let space =
            format!("{} available of {}", format::bytes(volume.free), format::bytes(volume.total));
        let path = volume.path.clone();
        div()
            .id(("volume", index))
            .p_4()
            .flex()
            .flex_col()
            .gap_2()
            .rounded_lg()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::PANEL))
            .cursor_pointer()
            .hover(|style| style.bg(rgb(theme::RAISED)))
            .on_click(cx.listener(move |this, _, _, cx| this.start_scan(path.clone(), cx)))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .gap_4()
                    .child(div().truncate().child(volume.name.clone()))
                    .child(div().flex_none().text_sm().text_color(rgb(theme::MUTED)).child(space)),
            )
            .child(progress_bar(volume.used_fraction(), color))
    });

    div()
        .id("welcome")
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .child(
            div()
                .w(px(560.0))
                .py_8()
                .flex()
                .flex_col()
                .gap_3()
                .child(div().text_2xl().child("What is filling your disk?"))
                .child(
                    div()
                        .pb_2()
                        .text_color(rgb(theme::MUTED))
                        .child("Pick a volume or folder. Nothing is deleted without asking."),
                )
                .when_some(error, |this, error| {
                    this.child(div().text_color(rgb(theme::WARNING)).child(error.to_owned()))
                })
                .children(volumes)
                .when_some(wsl_files, |this, on| {
                    this.child(
                        checkbox(
                            "wsl-files",
                            "Show files inside WSL instead of its virtual disk",
                            on,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_wsl_files(cx))),
                    )
                })
                .child(
                    div()
                        .pt_2()
                        .flex()
                        .gap_2()
                        .child(
                            button("home", "Scan home folder", ButtonStyle::Primary, true)
                                .on_press(cx.listener(|this, _, _, cx| {
                                    this.start_scan(home(), cx);
                                })),
                        )
                        .child(
                            button("choose", "Choose folder…", ButtonStyle::Normal, true)
                                .on_press(cx.listener(|this, _, _, cx| this.choose_folder(cx))),
                        ),
                ),
        )
}
