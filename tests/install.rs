#![cfg(target_os = "macos")]

use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn only_move_the_bundle_on_confirmation_and_never_replace_an_installation() {
    for (answer, installed, should_move) in [
        ("y\n", false, true),
        ("YES\n", false, true),
        ("\n", false, false),
        ("n\n", false, false),
        ("", false, false),
        ("y\n", true, false),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let app = temp.path().join("Treeasure.app");
        let folder = temp.path().join("Test Applications");
        let destination = folder.join("Treeasure.app");
        fs::create_dir(&app).unwrap();
        fs::write(app.join("version"), "new").unwrap();
        fs::create_dir(&folder).unwrap();
        if installed {
            fs::create_dir(&destination).unwrap();
            fs::write(destination.join("version"), "old").unwrap();
        }
        let mut child = Command::new("sh")
            .arg("scripts/offer-install.sh")
            .arg(&app)
            .arg(&folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        if !installed {
            child.stdin.take().unwrap().write_all(answer.as_bytes()).unwrap();
        }
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        assert_eq!(String::from_utf8_lossy(&output.stdout).contains("[y/N]"), !installed);
        assert_eq!(app.exists(), !should_move);
        assert_eq!(destination.exists(), installed || should_move);
        if destination.exists() {
            let version = fs::read_to_string(destination.join("version")).unwrap();
            assert_eq!(version, if installed { "old" } else { "new" });
        }
    }
}
