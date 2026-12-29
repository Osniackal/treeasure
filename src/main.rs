// Without this, Windows opens a console next to the window. Debug builds keep it for messages.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use gpui::{
    App, Bounds, Focusable, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size,
};

use treeasure::app::{self, Treeasure};
use treeasure_core::paths::home;
use treeasure_core::settings::Settings;

fn main() {
    // An optional folder to scan right away.
    let folder = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    // Before there is a window that this could block.
    let settings = Settings::load(&home());

    gpui_platform::application().with_quit_mode(gpui::QuitMode::LastWindowClosed).run(
        move |cx: &mut App| {
            app::bind_actions(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1280.0), px(820.0)),
                    cx,
                ))),
                window_min_size: Some(size(px(820.0), px(520.0))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Treeasure".into()),
                    ..TitlebarOptions::default()
                }),
                ..WindowOptions::default()
            };
            let window = cx.open_window(options, |window, cx| {
                let app = cx.new(|cx| Treeasure::new(folder, settings, cx));
                app.focus_handle(cx).focus(window, cx);
                app
            });
            cx.spawn(async move |cx| {
                if let Err(error) = window.await {
                    eprintln!("could not open a window: {error}");
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
            cx.activate(true);
        },
    );
}
