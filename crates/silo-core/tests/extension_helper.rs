//! The helper that hands Silo the links the browser extension sends it.

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};

/// What the helper starts `silo` with when it is sent `message`, or None when
/// it does not start it. It has to end cleanly either way.
fn handed_on(message: &str) -> Option<String> {
    let folder = tempfile::tempdir().unwrap();
    let silo = folder.path().join("silo");
    let said = folder.path().join("said");
    std::fs::write(&silo, "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"${0%/*}/said\"\n").unwrap();
    std::fs::set_permissions(&silo, std::fs::Permissions::from_mode(0o755)).unwrap();

    let helper = concat!(env!("CARGO_MANIFEST_DIR"), "/../../native-host/silo-host.py");
    let mut child = Command::new("python3")
        .arg(helper)
        .env("PATH", format!("{}:/usr/bin:/bin", folder.path().display()))
        .env("HOME", folder.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("python3 runs");
    let mut sent = u32::try_from(message.len()).unwrap().to_ne_bytes().to_vec();
    sent.extend_from_slice(message.as_bytes());
    child.stdin.take().unwrap().write_all(&sent).unwrap();
    // the pipe closes once `silo` has ended too
    let ended = child.wait_with_output().unwrap();
    assert!(ended.status.success(), "the helper failed on {message}");
    std::fs::read_to_string(said).ok()
}

#[test]
fn a_link_is_handed_to_silo() {
    let link = "https://example.com/a?b=-c";
    assert_eq!(handed_on(&format!(r#"{{"url":"{link}"}}"#)), Some(format!("{link}\n")));
}

#[test]
fn silo_is_never_handed_an_option() {
    for url in ["--uninstall", "--keep-config", "--settings", "-h", "--x=https://a.com"] {
        assert_eq!(handed_on(&format!(r#"{{"url":"{url}"}}"#)), None, "{url}");
    }
}

#[test]
fn a_message_with_no_link_in_it_starts_nothing() {
    for message in [r#"{"url":5}"#, r#"{"url":["--uninstall"]}"#, r#"{"url":null}"#, r#""url""#, "{}"] {
        assert_eq!(handed_on(message), None, "{message}");
    }
}
