//! install.sh, run with a home folder of its own.

use std::os::unix::fs::symlink;
use std::process::{Command, Stdio};

#[test]
fn a_link_into_a_folder_that_has_gone_is_reported() {
    let home = tempfile::tempdir().unwrap();
    let link = home.path().join(".local/bin/silo");
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    symlink(home.path().join("gone/silo"), &link).unwrap();

    let ended = Command::new("bash")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/../../install.sh"))
        .current_dir(home.path())
        .env_clear()
        .env("HOME", home.path())
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::null())
        .output()
        .expect("bash runs");

    let said = String::from_utf8_lossy(&ended.stdout);
    assert!(!ended.status.success(), "it ended as if it had installed");
    assert!(said.contains("Silo was not installed"), "no reason given: {said}");
    assert!(said.contains("gone/silo"), "the link's end is not named: {said}");
    assert!(link.symlink_metadata().is_ok(), "the link is gone");
}

#[test]
fn a_folder_where_the_program_goes_is_reported() {
    let home = tempfile::tempdir().unwrap();
    let folder = home.path().join(".local/bin/silo");
    std::fs::create_dir_all(&folder).unwrap();

    let ended = Command::new("bash")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/../../install.sh"))
        .current_dir(home.path())
        .env_clear()
        .env("HOME", home.path())
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::null())
        .output()
        .expect("bash runs");

    let said = String::from_utf8_lossy(&ended.stdout);
    assert!(!ended.status.success(), "it ended as if it had installed");
    assert!(said.contains("is a folder"), "no reason given: {said}");
}
