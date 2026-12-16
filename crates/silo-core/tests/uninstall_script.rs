//! uninstall.sh, which does the job itself when the program cannot.

use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::{Command, Stdio};

fn write_program(at: &Path, contents: &str) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, contents).unwrap();
    std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Runs uninstall.sh with `home` as the home folder and `home/fake` first on
/// the PATH.
fn run(home: &Path) {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../uninstall.sh");
    let status = Command::new("bash")
        .arg(script)
        .env_clear()
        .env("HOME", home)
        .env("PATH", format!("{}:/usr/bin:/bin", home.join("fake").display()))
        .stdin(Stdio::null())
        .status()
        .expect("bash runs");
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
