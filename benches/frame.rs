//! Time to build one frame of the browser, which has to stay below 8.3 ms for 120 Hz displays.
//!
//! Shows the folder named by `TREEASURE_BENCH_DIR`, or the current one. Not based on Criterion, as
//! AppKit needs the main thread and a single long-lived window.

#[cfg(target_os = "macos")]
fn main() {
    use std::time::Instant;

    use gpui::{AppContext, VisualTestAppContext, px, size};
    use treeasure::app::Treeasure;
    use treeasure_core::settings::Settings;

    const FRAMES: usize = 300;

    let folder = std::env::var_os("TREEASURE_BENCH_DIR").unwrap_or_else(|| ".".into());
    let mut cx = VisualTestAppContext::new(gpui_platform::current_platform(false));
    let window = cx
        .open_offscreen_window(size(px(1600.0), px(1000.0)), |_, cx| {
            cx.new(|cx| Treeasure::new(Some(folder.into()), Settings::default(), cx))
        })
        .unwrap();
    cx.run_until_parked();

    let mut times: Vec<_> = (0..FRAMES)
        .map(|_| {
            cx.update_window(window.into(), |_, window, cx| {
                window.refresh();
                let start = Instant::now();
                window.draw(cx).clear(cx);
                start.elapsed()
            })
            .unwrap()
        })
        .collect();
    times.sort();
    let tiles = cx.update(|cx| {
        let app = window.entity(cx).unwrap();
        let browser = app.read(cx).browser().expect("the scan is done").clone();
        browser.update(cx, |browser, _| browser.tiles(browser.treemap_bounds.size).len())
    });
    println!("{tiles} tiles");
    println!("median {:?}, 99th percentile {:?}", times[FRAMES / 2], times[FRAMES * 99 / 100]);
}

#[cfg(not(target_os = "macos"))]
fn main() {}
