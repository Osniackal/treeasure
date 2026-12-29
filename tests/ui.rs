//! Drives the real interface in an off-screen window: scan, look around, delete.
//!
//! Set `TREEASURE_SCREENSHOTS` to a folder to save an image of each step.

#[cfg(target_os = "macos")]
fn main() {
    macos::run();
}

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("skipped: off-screen windows are only supported on macOS");
}

#[cfg(target_os = "macos")]
mod macos {
    use std::fs;
    use std::path::Path;

    use gpui::{
        AppContext, Entity, Focusable, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
        Pixels, Point, VisualTestAppContext, WindowHandle, point, px, size,
    };
    use treeasure::app::{self, Treeasure};
    use treeasure::ui::browser::Browser;
    use treeasure::ui::sidebar::Tab;
    use treeasure_core::browse::Browse;
    use treeasure_core::composition::Filter;
    use treeasure_core::settings::Settings;
    use treeasure_core::{Group, NodeId};

    struct Session {
        cx: VisualTestAppContext,
        window: WindowHandle<Treeasure>,
        app: Entity<Treeasure>,
        shots: usize,
    }

    impl Session {
        fn open(folder: &Path) -> Self {
            let mut cx = VisualTestAppContext::new(gpui_platform::current_platform(false));
            cx.update(app::bind_actions);
            let folder = folder.to_owned();
            let window = cx
                .open_offscreen_window(size(px(1280.0), px(800.0)), |window, cx| {
                    let app = cx.new(|cx| Treeasure::new(Some(folder), Settings::default(), cx));
                    app.focus_handle(cx).focus(window, cx);
                    app
                })
                .unwrap();
            let app = cx.update_window(window.into(), |_, window, _| window.root().flatten());
            let app = app.unwrap().unwrap();
            Self { cx, window, app, shots: 0 }
        }

        fn browser(&self) -> Entity<Browser> {
            self.cx.read(|cx| self.app.read(cx).browser().expect("the scan is done").clone())
        }

        fn browse<R>(&self, read: impl FnOnce(&Browse) -> R) -> R {
            let browser = self.browser();
            self.cx.read(|cx| read(&browser.read(cx).browse))
        }

        fn zoomed_name(&self) -> String {
            self.browse(|browse| browse.tree().name(browse.zoom()).to_owned())
        }

        /// Draws the window, and saves the image if asked to.
        fn draw(&mut self, name: &str) {
            self.cx.run_until_parked();
            self.capture(name);
        }

        fn capture(&mut self, name: &str) {
            let image = self.cx.capture_screenshot(self.window.into()).unwrap();
            self.shots += 1;
            if let Some(folder) = std::env::var_os("TREEASURE_SCREENSHOTS") {
                let file = format!("{:02}-{name}.png", self.shots);
                image.save(Path::new(&folder).join(file)).unwrap();
            }
        }

        fn keys(&mut self, keys: &str) {
            self.cx.simulate_keystrokes(self.window.into(), keys);
        }

        /// The middle of the topmost tile of a node.
        fn tile(&mut self, path: &Path) -> Point<Pixels> {
            let browser = self.browser();
            self.cx.update(|cx| {
                browser.update(cx, |browser, _| {
                    let node = browser.browse.tree().find(path).unwrap();
                    let bounds = browser.treemap_bounds;
                    let tiles = browser.tiles(bounds.size);
                    let rect = tiles.iter().find(|tile| tile.node == node).unwrap().rect;
                    let middle = (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
                    bounds.origin + point(px(middle.0), px(middle.1))
                })
            })
        }

        fn browser_update(&mut self, update: impl FnOnce(&mut Browser)) {
            let browser = self.browser();
            self.cx.update(|cx| {
                browser.update(cx, |browser, cx| {
                    update(browser);
                    cx.notify();
                })
            });
        }

        fn click(&mut self, position: Point<Pixels>, modifiers: Modifiers) {
            self.cx.simulate_click(self.window.into(), position, modifiers);
        }

        fn mouse_down(&mut self, position: Point<Pixels>, button: MouseButton, click_count: usize) {
            let event = MouseDownEvent { position, button, click_count, ..Default::default() };
            self.cx.simulate_event(self.window.into(), event);
        }

        fn hover(&mut self, position: Point<Pixels>) {
            let event = MouseMoveEvent { position, ..Default::default() };
            self.cx.simulate_event(self.window.into(), event);
        }

        fn highlighted(&self) -> Option<Filter> {
            let browser = self.browser();
            self.cx.read(|cx| browser.read(cx).highlight.filter())
        }

        fn is_selected(&self, path: &Path) -> bool {
            self.browse(|browse| browse.is_selected(browse.tree().find(path).unwrap()))
        }

        fn show_tab(&mut self, tab: Tab) {
            let browser = self.browser();
            self.cx.update(|cx| browser.update(cx, |browser, cx| browser.show_tab(tab, cx)));
        }
    }

    fn write(path: &Path, kilobytes: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![1; kilobytes * 1000]).unwrap();
    }

    pub fn run() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap().join("Example");
        for (path, kilobytes) in [
            ("Movies/Holiday/beach.mov", 9000),
            ("Movies/Holiday/city.mov", 5000),
            ("Movies/interview.mp4", 4000),
            ("Pictures/raw.dng", 3500),
            ("Pictures/portrait.png", 1200),
            ("Projects/app/Cargo.toml", 1),
            ("Projects/app/src/main.rs", 40),
            ("Projects/app/target/debug/app.rlib", 6000),
            ("Projects/web/package.json", 1),
            ("Projects/web/node_modules/library/index.js", 2500),
            ("Music/album.flac", 3000),
            ("backup.zip", 2800),
            ("notes.pdf", 900),
        ] {
            write(&root.join(path), kilobytes);
        }

        let mut session = Session::open(&root);
        session.draw("overview");
        assert_eq!(session.browse(|browse| browse.tree().files(NodeId::ROOT)), 13);

        // Double-clicking a nested file zooms in one level at a time.
        let beach = root.join("Movies/Holiday/beach.mov");
        for expected in ["Movies", "Holiday"] {
            let position = session.tile(&beach);
            session.click(position, Modifiers::default());
            session.mouse_down(position, MouseButton::Left, 2);
            session.draw("zoomed");
            assert_eq!(session.zoomed_name(), expected);
        }
        session.keys("cmd-up cmd-up");
        assert_eq!(session.zoomed_name(), "Example");

        session.draw("zoomed-out");
        let position = session.tile(&root.join("backup.zip"));
        session.mouse_down(position, MouseButton::Right, 1);
        session.draw("context-menu");
        session.keys("escape");

        select_several(&mut session, &root);
        look_into_composition(&mut session);

        // Backing out of the dialog deletes nothing.
        session.click(position, Modifiers::default());
        let second = session.tile(&root.join("notes.pdf"));
        session.click(second, Modifiers { platform: true, ..Modifiers::default() });
        assert_eq!(session.browse(|browse| browse.selection().len()), 2);
        session.keys("cmd-backspace");
        session.draw("dialog");
        session.keys("escape");
        session.draw("dialog-closed");
        assert!(root.join("backup.zip").exists());

        session.show_tab(Tab::Cleanup);
        session.draw("cleanup");
        assert_eq!(session.browse(|browse| browse.suggestions().len()), 2);
        session.show_tab(Tab::LargestFiles);
        session.draw("largest");

        let before = session.browse(|browse| browse.tree().size(NodeId::ROOT));
        session.keys("cmd-backspace");
        session.draw("dialog-again");
        session
            .click(point(px(DELETE_PERMANENTLY.0), px(DELETE_PERMANENTLY.1)), Modifiers::default());
        session.draw("deleted");
        assert!(!root.join("backup.zip").exists());
        assert!(!root.join("notes.pdf").exists());
        assert!(beach.exists());
        let after = session.browse(|browse| browse.tree().size(NodeId::ROOT));
        assert!(before - after >= 3_700_000);
        assert!(session.browse(|browse| browse.selection().is_empty()));

        // Captured before the scan gets to run, and then cancelled.
        let app = session.app.clone();
        session.cx.update(|cx| app.update(cx, |app, cx| app.rescan(cx)));
        session.capture("scanning");
        session.cx.update(|cx| app.update(cx, |app, cx| app.show_welcome(None, cx)));
        session.draw("welcome");
        session.cx.read(|cx| assert!(app.read(cx).browser().is_none()));

        show_tiny_files(&temp.path().canonicalize().unwrap().join("Tiny"));
        println!("ui test passed");
    }

    /// Files too small to be visible are represented by some of them, which work like any other.
    fn show_tiny_files(root: &Path) {
        write(&root.join("archive.zip"), 40_000);
        for index in 0..5000 {
            let extension = ["jpg", "jpg", "png", "mp4"][index % 4];
            write(&root.join(format!("Pictures/{index}.{extension}")), 4);
        }
        let mut session = Session::open(root);
        session.draw("tiny-files");
        let bounds = {
            let browser = session.browser();
            session.cx.read(|cx| browser.read(cx).treemap_bounds)
        };
        // The end of the treemap, which only the smallest files get to.
        session.click(bounds.bottom_right() - point(px(6.0), px(6.0)), Modifiers::default());
        session.draw("tiny-file-selected");
        session.browse(|browse| {
            let selected: Vec<_> =
                browse.tree().iter().filter(|id| browse.is_selected(*id)).collect();
            assert_eq!(selected.len(), 1);
            assert!(!browse.tree().is_dir(selected[0]));
        });
    }

    fn select_several(session: &mut Session, root: &Path) {
        let shift = Modifiers { shift: true, ..Modifiers::default() };
        let command = Modifiers { platform: true, ..Modifiers::default() };

        // In the outline: the root, followed by its content.
        let row = |index: usize| point(px(150.0), px(107.0 + 26.0 * index as f32));
        let selected = |session: &Session| -> Vec<bool> {
            session.browse(|browse| {
                browse.rows().iter().map(|row| browse.is_selected(row.node)).collect()
            })
        };
        session.browser_update(|browser| {
            let folders: Vec<_> = browser.browse.rows()[1..].iter().map(|row| row.node).collect();
            for folder in folders {
                browser.browse.set_expanded(folder, false);
            }
        });
        session.draw("outline");
        session.click(row(1), Modifiers::default());
        session.click(row(3), shift);
        session.click(row(6), command);
        session.draw("selected-rows");
        assert_eq!(selected(session), [false, true, true, true, false, false, true]);
        session.click(row(2), command);
        assert_eq!(selected(session), [false, true, false, true, false, false, true]);

        // In the treemap, where the folder around the files is not part of the range.
        let [beach, city, interview] = ["Holiday/beach.mov", "Holiday/city.mov", "interview.mp4"]
            .map(|name| root.join("Movies").join(name));
        let position = session.tile(&beach);
        session.click(position, Modifiers::default());
        let position = session.tile(&interview);
        session.click(position, shift);
        session.hover(position);
        session.draw("selected-tiles");
        assert!([&beach, &city, &interview].iter().all(|path| session.is_selected(path)));
        assert_eq!(session.browse(|browse| browse.selection().len()), 3);
        session.keys("escape");
    }

    fn look_into_composition(session: &mut Session) {
        // The largest group, video, is at the left. Its own bar opens above.
        // The legend can wrap, moving both bars with the bottom edge of the treemap.
        let browser = session.browser();
        let edge = session.cx.read(|cx| browser.read(cx).treemap_bounds.bottom());
        let overview = point(px(500.0), edge + px(17.0));
        session.hover(overview);
        session.draw("group");
        assert_eq!(session.highlighted(), Some(Filter::Group(Group::Video)));
        session.hover(point(overview.x, edge - px(17.0)));
        session.draw("group-details");
        assert!(
            matches!(session.highlighted(), Some(Filter::Kind(kind)) if kind.group() == Group::Video)
        );
        session.hover(point(px(800.0), px(300.0)));
        session.draw("group-closed");
        assert_eq!(session.highlighted(), None);
    }

    /// Position of the button in the dialog for two items.
    const DELETE_PERMANENTLY: (f32, f32) = (680.0, 480.0);
}
