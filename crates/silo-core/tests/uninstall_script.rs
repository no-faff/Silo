//! uninstall.sh, which does the job itself when the program cannot.

use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::{Command, Stdio};

/// Writes a file that can be run. A child process writes it: a file this
/// process has open for writing cannot be run by a test starting beside it.
fn write_program(at: &Path, contents: &str) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    let written = Command::new("sh")
        .args(["-c", "printf %s \"$2\" > \"$1\" && chmod 755 \"$1\"", "sh"])
        .arg(at)
        .arg(contents)
        .status()
        .unwrap();
    assert!(written.success());
}

/// uninstall.sh with `home` as the home folder and `home/fake` first on the
/// PATH.
fn script(home: &Path) -> Command {
    let mut command = Command::new("bash");
    command
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/../../uninstall.sh"))
        .env_clear()
        .env("HOME", home)
        .env("PATH", format!("{}:/usr/bin:/bin", home.join("fake").display()))
        .stdin(Stdio::null());
    command
}

fn run(home: &Path) {
    let status = script(home).status().expect("bash runs");
    assert!(status.success(), "uninstall.sh failed");
}

#[test]
fn a_linked_program_is_removed_with_its_link() {
    let home = tempfile::tempdir().unwrap();
    // one from before 1.4.1, which does not know how to uninstall itself
    let program = home.path().join("apps/silo");
    write_program(&program, "#!/bin/sh\n");
    write_program(&home.path().join("fake/xdg-settings"), "#!/bin/sh\n");
    let link = home.path().join(".local/bin/silo");
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    symlink(&program, &link).unwrap();

    run(home.path());

    assert!(link.symlink_metadata().is_err(), "the link is left");
    assert!(!program.exists(), "the program is left");
}

/// The default uninstall.sh sets, and the folders xdg-settings is shown, where
/// the earlier default's desktop file is in `applications` under `data`, given
/// as a path below the home folder.
fn restore_from(data: &str) -> (Option<String>, Vec<String>) {
    let home = tempfile::tempdir().unwrap();
    write_program(&home.path().join(data).join("applications/x.desktop"), "[Desktop Entry]\n");
    write_program(
        &home.path().join(".config/silo/config.json"),
        "{\"previous_default_browser\": \"x.desktop\"}",
    );
    write_program(
        &home.path().join("fake/xdg-settings"),
        "#!/bin/sh\ncase $1 in get) echo com.nofaff.Silo.desktop ;; \
         set) echo \"$3\" > \"$HOME/set\"; echo \"$XDG_DATA_DIRS\" > \"$HOME/shown\" ;; esac\n",
    );

    run(home.path());

    let read = |name: &str| std::fs::read_to_string(home.path().join(name)).ok();
    let shown = read("shown").unwrap_or_default();
    let below_home = format!("{}/", home.path().display());
    let shown = shown.trim().split(':').map(|d| d.replace(&below_home, "~/")).collect();
    (read("set").map(|id| id.trim().to_string()), shown)
}

#[test]
fn xdg_settings_is_shown_where_flatpak_and_snap_browsers_are() {
    let (set, shown) = restore_from(".local/share/flatpak/exports/share");
    assert_eq!(set.as_deref(), Some("x.desktop"));
    for folder in ["~/.local/share/flatpak/exports/share", "/var/lib/snapd/desktop", "/usr/share"] {
        assert!(shown.iter().any(|s| s == folder), "{folder} is not in {shown:?}");
    }
}

#[test]
fn an_earlier_default_in_the_persons_own_folder_is_restored() {
    assert_eq!(restore_from(".local/share").0.as_deref(), Some("x.desktop"));
}

#[test]
fn a_linked_program_that_cannot_be_removed_keeps_its_link_and_is_reported() {
    let home = tempfile::tempdir().unwrap();
    let folder = home.path().join("apps");
    write_program(&folder.join("silo"), "#!/bin/sh\n");
    write_program(&home.path().join("fake/xdg-settings"), "#!/bin/sh\n");
    let link = home.path().join(".local/bin/silo");
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    symlink(folder.join("silo"), &link).unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();

    let ended = script(home.path()).output().expect("bash runs");
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();

    let said = String::from_utf8_lossy(&ended.stdout);
    assert!(!ended.status.success(), "it ended as if all had gone");
    assert!(link.exists(), "the link to what is left is gone");
    assert!(said.contains("could not be removed"), "{said}");
    assert!(!said.contains("Silo uninstalled."), "{said}");
}
