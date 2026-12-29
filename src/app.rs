//! The root view: which screen is shown, and the background jobs behind them.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    App, Context, Entity, FocusHandle, Focusable, KeyBinding, Menu, MenuItem, PathPromptOptions,
    Render, Task, Window, actions, div, prelude::*, rgb,
};
use treeasure_core::browse::Browse;
use treeasure_core::paths::home;
use treeasure_core::progress::ScanProgress;
use treeasure_core::scan::{Cache, ScanOptions, scan};
use treeasure_core::settings::Settings;
use treeasure_core::volumes::{self, Volume};
use treeasure_core::wsl;

use crate::ui::browser::Browser;
use crate::ui::platform::shortcut;
use crate::ui::{browser, scanning, theme, welcome};

actions!(treeasure, [Quit, OpenFolder, Rescan, FullRescan]);

/// How often progress bars are redrawn.
pub const PROGRESS_INTERVAL: Duration = Duration::from_millis(33);

pub fn bind_actions(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.bind_keys([
        KeyBinding::new(shortcut!("q"), Quit, None),
        KeyBinding::new(shortcut!("w"), Quit, None),
        KeyBinding::new(shortcut!("o"), OpenFolder, None),
        KeyBinding::new(shortcut!("r"), Rescan, None),
        KeyBinding::new(shortcut!("shift-r"), FullRescan, None),
    ]);
    browser::bind_keys(cx);
    cx.set_menus([
        Menu::new("Treeasure").items([MenuItem::action("Quit Treeasure", Quit)]),
        Menu::new("File").items([
            MenuItem::action("Scan Folder…", OpenFolder),
            MenuItem::action("Rescan", Rescan),
            MenuItem::action("Rescan Everything", FullRescan),
        ]),
        browser::menu(),
    ]);
}

pub struct ScanJob {
    pub root: PathBuf,
    pub progress: Arc<ScanProgress>,
    pub started: Instant,
    /// Dropping it stops the redraws and discards the result.
    _task: Task<()>,
}

impl Drop for ScanJob {
    fn drop(&mut self) {
        self.progress.cancel.cancel();
    }
}

enum Screen {
    Welcome { volumes: Vec<Volume>, has_wsl: bool, error: Option<String> },
    Scanning(ScanJob),
    Browsing(Entity<Browser>),
}

pub struct Treeasure {
    screen: Screen,
    welcome_task: Option<Task<()>>,
    last_root: Option<PathBuf>,
    settings: Settings,
    focus: FocusHandle,
}

impl Treeasure {
    pub fn new(folder: Option<PathBuf>, settings: Settings, cx: &mut Context<Self>) -> Self {
        let mut app = Self {
            screen: Screen::Welcome { volumes: Vec::new(), has_wsl: false, error: None },
            welcome_task: None,
            last_root: None,
            settings,
            focus: cx.focus_handle(),
        };
        if let Some(folder) = folder {
            app.start_scan(folder, cx);
        } else {
            app.show_welcome(None, cx);
        }
        app
    }

    pub fn browser(&self) -> Option<&Entity<Browser>> {
        match &self.screen {
            Screen::Browsing(browser) => Some(browser),
            _ => None,
        }
    }

    pub fn start_scan(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        self.scan(root, Cache::of_user(&home()), cx);
    }

    fn scan(&mut self, root: PathBuf, cache: Cache, cx: &mut Context<Self>) {
        let progress = Arc::new(ScanProgress::default());
        let wsl_files = self.settings.wsl_files;
        let work = cx.background_spawn({
            let (root, progress) = (root.clone(), progress.clone());
            async move {
                let options =
                    ScanOptions { cache: Some(cache), wsl_files, ..ScanOptions::default() };
                let Some(mut scan) = scan(&root, &options, &progress)? else {
                    return Ok((None, None));
                };
                let snapshot = scan.snapshot.take();
                Ok::<_, std::io::Error>((Some(Browse::new(scan, home())), snapshot))
            }
        });
        let task = cx.spawn(async move |this, cx| {
            let redraw = cx.spawn({
                let this = this.clone();
                async move |cx| redraw_regularly(this, cx).await
            });
            let result = work.await;
            drop(redraw);
            let result = result.map(|(browse, snapshot)| {
                if let Some(snapshot) = snapshot {
                    // Without it, the next scan merely takes longer.
                    cx.background_spawn(async move { snapshot.save().ok() }).detach();
                }
                browse
            });
            this.update(cx, |this, cx| this.finish_scan(result, cx)).ok();
        });
        self.welcome_task = None;
        self.last_root = Some(root.clone());
        self.screen =
            Screen::Scanning(ScanJob { root, progress, started: Instant::now(), _task: task });
        cx.notify();
    }

    fn finish_scan(&mut self, result: std::io::Result<Option<Browse>>, cx: &mut Context<Self>) {
        match result {
            Ok(Some(browse)) => {
                let focus = self.focus.clone();
                self.screen = Screen::Browsing(cx.new(|_| Browser::new(browse, focus)));
                cx.notify();
            }
            Ok(None) => self.show_welcome(None, cx),
            Err(error) => {
                let root = self.last_root.as_deref().unwrap_or(Path::new("")).display();
                self.show_welcome(Some(format!("Could not scan {root}: {error}")), cx);
            }
        }
    }

    pub fn show_welcome(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        self.screen = Screen::Welcome { volumes: Vec::new(), has_wsl: false, error };
        let work = cx.background_spawn(async { (volumes::list(), !wsl::distros().is_empty()) });
        self.welcome_task = Some(cx.spawn(async move |this, cx| {
            let (drives, available) = work.await;
            this.update(cx, |this, cx| {
                if let Screen::Welcome { volumes, has_wsl, .. } = &mut this.screen {
                    *volumes = drives;
                    *has_wsl = available;
                    cx.notify();
                }
            })
            .ok();
        }));
        cx.notify();
    }

    /// Applies to the next scan.
    pub fn toggle_wsl_files(&mut self, cx: &mut Context<Self>) {
        self.settings.wsl_files = !self.settings.wsl_files;
        let settings = self.settings.clone();
        // If it cannot be saved, it still applies until the app is closed.
        cx.background_spawn(async move { settings.save(&home()).ok() }).detach();
        cx.notify();
    }

    pub fn choose_folder(&mut self, cx: &mut Context<Self>) {
        if self.is_deleting(cx) {
            return;
        }
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Scan".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = answer.await
                && let Some(path) = paths.into_iter().next()
            {
                this.update(cx, |this, cx| this.start_scan(path, cx)).ok();
            }
        })
        .detach();
    }

    pub fn rescan(&mut self, cx: &mut Context<Self>) {
        self.rescan_with(Cache::of_user(&home()), cx);
    }

    /// Scans again without relying on the journal of changes.
    fn rescan_everything(&mut self, cx: &mut Context<Self>) {
        self.rescan_with(Cache { reuse: false, ..Cache::of_user(&home()) }, cx);
    }

    fn rescan_with(&mut self, cache: Cache, cx: &mut Context<Self>) {
        if let Some(root) = self.last_root.clone()
            && !self.is_deleting(cx)
        {
            self.scan(root, cache, cx);
        }
    }

    /// Leaving the browser during a deletion would hide its progress and result.
    fn is_deleting(&self, cx: &App) -> bool {
        matches!(&self.screen, Screen::Browsing(browser) if browser.read(cx).is_deleting())
    }
}

/// Redraws a view until it is gone or the calling task is dropped.
pub async fn redraw_regularly<T: 'static>(view: gpui::WeakEntity<T>, cx: &mut gpui::AsyncApp) {
    loop {
        cx.background_executor().timer(PROGRESS_INTERVAL).await;
        if view.update(cx, |_, cx| cx.notify()).is_err() {
            return;
        }
    }
}

impl Focusable for Treeasure {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Treeasure {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let browsing = matches!(self.screen, Screen::Browsing(_));
        let screen = match &self.screen {
            Screen::Welcome { volumes, has_wsl, error } => {
                let wsl_files = has_wsl.then_some(self.settings.wsl_files);
                welcome::render(volumes, wsl_files, error.as_deref(), cx).into_any_element()
            }
            Screen::Scanning(job) => scanning::render(job, cx).into_any_element(),
            Screen::Browsing(browser) => div()
                .size_full()
                .flex()
                .flex_col()
                .child(browser::navigation(browser, cx))
                .child(div().flex_1().min_h_0().child(browser.clone()))
                .into_any_element(),
        };
        div()
            .size_full()
            .bg(rgb(theme::BACKGROUND))
            .text_color(rgb(theme::TEXT))
            .on_action(cx.listener(|this, _: &OpenFolder, _, cx| this.choose_folder(cx)))
            .on_action(cx.listener(|this, _: &Rescan, _, cx| this.rescan(cx)))
            .on_action(cx.listener(|this, _: &FullRescan, _, cx| this.rescan_everything(cx)))
            .when(!browsing, |root| root.track_focus(&self.focus))
            .child(screen)
    }
}
