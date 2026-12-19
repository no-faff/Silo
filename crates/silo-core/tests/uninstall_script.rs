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

/// Puts the extension's helper and its manifest where install.sh puts them,
/// and returns the two.
fn helper(home: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let folder = home.join(".local/lib/silo");
    write_program(&folder.join("silo-host.py"), "");
    let manifest = home.join(".mozilla/native-messaging-hosts/com.nofaff.silo.json");
    let path = folder.join("silo-host.py");
    write_program(&manifest, &format!("{{\"path\": \"{}\"}}", path.display()));
    (folder, manifest)
}

fn set_mode(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// Whether this process can write in a folder made read-only, as root can.
fn writes_anywhere(folder: &Path) -> bool {
    let wrote = std::fs::write(folder.join("probe"), "").is_ok();
    if wrote {
        eprintln!("skipped: this process can write in a read-only folder, as root can");
    }
    wrote
}

#[test]
fn a_list_that_cannot_be_written_is_named_and_the_rest_removed() {
    let home = tempfile::tempdir().unwrap();
    write_program(&home.path().join("fake/xdg-settings"), "#!/bin/sh\n");
    let (folder, manifest) = helper(home.path());
    // as home-manager links it into the read-only store
    let store = home.path().join("store");
    let names = "[Default Applications]\nx-scheme-handler/https=com.nofaff.Silo.desktop;\n";
    write_program(&store.join("mimeapps.list"), names);
    let list = home.path().join(".config/mimeapps.list");
    std::fs::create_dir_all(list.parent().unwrap()).unwrap();
    symlink(store.join("mimeapps.list"), &list).unwrap();
    set_mode(&store, 0o555);
    if writes_anywhere(&store) {
        return;
    }

    let ended = script(home.path()).output().expect("bash runs");
    set_mode(&store, 0o755);

    let said = String::from_utf8_lossy(&ended.stdout);
    let told = format!(
        "Silo could not change {}, a link to {}, which can't be written, so it may still name Silo as your \
         default browser. Take Silo out of that file, or out of whatever writes it.",
        list.display(),
        std::fs::canonicalize(store.join("mimeapps.list")).unwrap().display()
    );
    assert!(!folder.exists(), "the helper is left: {said}");
    assert!(!manifest.exists(), "its manifest is left");
    assert!(said.contains(&told), "{said}");
    assert!(said.contains("Silo uninstalled."), "{said}");
    assert_eq!(ended.status.code(), Some(1), "{said}");
    assert_eq!(std::fs::read_to_string(&list).unwrap(), names);
}

#[test]
fn a_list_that_cannot_be_read_does_not_stop_the_uninstall() {
    let home = tempfile::tempdir().unwrap();
    write_program(&home.path().join("fake/xdg-settings"), "#!/bin/sh\n");
    let (folder, _) = helper(home.path());
    let list = home.path().join(".config/mimeapps.list");
    write_program(&list, "[Default Applications]\nx-scheme-handler/https=com.nofaff.Silo.desktop;\n");
    set_mode(&list, 0o000);
    let readable = std::fs::read(&list).is_ok();

    let ended = script(home.path()).output().expect("bash runs");
    set_mode(&list, 0o644);
    if readable {
        eprintln!("skipped: this process can read a file it has no permission to");
        return;
    }

    let said = String::from_utf8_lossy(&ended.stdout);
    assert!(!folder.exists(), "the helper is left: {said}");
    assert!(said.contains("Silo uninstalled."), "{said}");
    assert!(ended.status.success(), "{said}");
}

#[test]
fn a_program_in_a_folder_that_cannot_be_written_is_reported_and_the_rest_removed() {
    let home = tempfile::tempdir().unwrap();
    write_program(&home.path().join("fake/xdg-settings"), "#!/bin/sh\n");
    let (folder, manifest) = helper(home.path());
    let bin = home.path().join(".local/bin");
    // one from before 1.4.1, which does not know how to uninstall itself
    write_program(&bin.join("silo"), "#!/bin/sh\n");
    set_mode(&bin, 0o555);
    if writes_anywhere(&bin) {
        set_mode(&bin, 0o755);
        return;
    }

    let ended = script(home.path()).output().expect("bash runs");
    set_mode(&bin, 0o755);

    let said = String::from_utf8_lossy(&ended.stdout);
    assert!(!folder.exists(), "the helper is left: {said}");
    assert!(!manifest.exists(), "its manifest is left");
    assert!(bin.join("silo").exists());
    let told = format!("Silo's program, {}, could not be removed.", bin.join("silo").display());
    assert!(said.contains(&told), "{said}");
    assert!(!said.contains("Silo uninstalled."), "{said}");
    assert_eq!(ended.status.code(), Some(1), "{said}");
}

#[test]
fn a_desktop_entry_that_cannot_be_removed_does_not_stop_the_uninstall() {
    let home = tempfile::tempdir().unwrap();
    write_program(&home.path().join("fake/xdg-settings"), "#!/bin/sh\n");
    let (folder, manifest) = helper(home.path());
    let applications = home.path().join(".local/share/applications");
    write_program(&applications.join("com.nofaff.Silo.desktop"), "[Desktop Entry]\n");
    set_mode(&applications, 0o555);
    if writes_anywhere(&applications) {
        set_mode(&applications, 0o755);
        return;
    }

    let ended = script(home.path()).output().expect("bash runs");
    set_mode(&applications, 0o755);

    let said = String::from_utf8_lossy(&ended.stdout);
    let errors = String::from_utf8_lossy(&ended.stderr);
    assert!(!folder.exists(), "the helper is left: {said}");
    assert!(!manifest.exists(), "its manifest is left");
    assert!(errors.contains("com.nofaff.Silo.desktop"), "rm's own reason is not shown: {errors}");
    assert!(!said.contains("Silo uninstalled."), "{said}");
    assert_eq!(ended.status.code(), Some(1), "{said}");
}

/// What uninstall.sh says about the default browser, where Silo is the
/// default and its program no longer starts. `previous` is the earlier default
/// recorded, `here` whether its desktop file is there, and `xdg_settings`
/// whether xdg-settings is installed, one that fails to set any default.
fn said_about_the_default(previous: Option<&str>, here: bool, xdg_settings: bool) -> String {
    let home = tempfile::tempdir().unwrap();
    let applications = home.path().join(".local/share/applications");
    write_program(
        &applications.join("com.nofaff.Silo.desktop"),
        "[Desktop Entry]\nExec=/nowhere/silo %u\n",
    );
    write_program(
        &home.path().join(".config/mimeapps.list"),
        "[Default Applications]\nx-scheme-handler/https=com.nofaff.Silo.desktop;\n",
    );
    if let Some(previous) = previous {
        write_program(
            &home.path().join(".config/silo/config.json"),
            &format!("{{\"previous_default_browser\": \"{previous}\"}}"),
        );
        if here {
            write_program(&applications.join(previous), "[Desktop Entry]\n");
        }
    }
    // only the tools the script needs, so that xdg-settings is not among them
    let tools = home.path().join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    for tool in ["bash", "grep", "sed", "awk", "head", "rm", "readlink"] {
        let found = ["/usr/bin", "/bin"].iter().map(|dir| Path::new(dir).join(tool)).find(|p| p.exists());
        symlink(found.unwrap_or_else(|| panic!("{tool} not found")), tools.join(tool)).unwrap();
    }
    if xdg_settings {
        write_program(&home.path().join("fake/xdg-settings"), "#!/bin/sh\nexit 1\n");
    }
    let mut command = script(home.path());
    command.env("PATH", format!("{}:{}", home.path().join("fake").display(), tools.display()));
    // stdin is closed, so the settings are kept
    let ended = command.output().expect("bash runs");
    let said = String::from_utf8_lossy(&ended.stdout).to_string();
    let errors = String::from_utf8_lossy(&ended.stderr);
    assert!(said.contains("Silo uninstalled."), "{said}{errors}");
    said
}

#[test]
fn with_no_earlier_default_the_way_to_set_one_is_given() {
    let with = said_about_the_default(None, false, true);
    assert!(
        with.contains("No previous default browser recorded. Choose one in your system's settings, or run: xdg-settings set default-web-browser <browser>.desktop\n"),
        "{with}"
    );
    let without = said_about_the_default(None, false, false);
    assert!(without.contains("No previous default browser recorded. Choose one in your system's settings.\n"), "{without}");
    assert!(!without.contains("xdg-settings"), "{without}");
}

#[test]
fn an_earlier_default_that_could_not_be_set_is_said_in_plain_words() {
    let with = said_about_the_default(Some("x.desktop"), true, true);
    assert!(with.contains("Restoring default browser to x.desktop\n"), "{with}");
    assert!(
        with.contains("Silo could not change your default browser. Choose one in your system's settings.\n"),
        "{with}"
    );
    assert!(!with.contains("Set one manually"), "{with}");
    let without = said_about_the_default(Some("x.desktop"), true, false);
    assert!(
        without.contains("Silo could not change your default browser, as xdg-settings isn't installed. Choose one in your system's settings.\n"),
        "{without}"
    );
}

#[test]
fn an_earlier_default_that_has_gone_is_named() {
    let with = said_about_the_default(Some("x.desktop"), false, true);
    assert!(
        with.contains("x.desktop, your default browser before Silo, is no longer installed. Choose a default browser in your system's settings, or run: xdg-settings set default-web-browser <browser>.desktop\n"),
        "{with}"
    );
    let without = said_about_the_default(Some("x.desktop"), false, false);
    assert!(
        without.contains("x.desktop, your default browser before Silo, is no longer installed. Choose one in your system's settings.\n"),
        "{without}"
    );
}

#[test]
fn what_is_not_there_is_not_counted_as_left() {
    let home = tempfile::tempdir().unwrap();
    write_program(&home.path().join("fake/xdg-settings"), "#!/bin/sh\n");
    // as rm is on a read-only file system, where even what is not there can't
    // be removed
    write_program(
        &home.path().join("fake/rm"),
        "#!/bin/sh\necho \"rm: cannot remove: Read-only file system\" >&2\nexit 1\n",
    );

    let ended = script(home.path()).output().expect("bash runs");

    let said = String::from_utf8_lossy(&ended.stdout);
    let errors = String::from_utf8_lossy(&ended.stderr);
    assert!(ended.status.success(), "{said}{errors}");
    assert!(said.contains("Silo uninstalled."), "{said}");
    assert!(errors.is_empty(), "{errors}");
}
