// A test of its own: it sets XDG variables, which the whole process reads.

use silo_core::config::{BrowserOverride, BrowserRef, Config};
use silo_core::uninstall::{Choice, choice};

#[test]
fn a_browser_hidden_in_silo_is_not_chosen() {
    let dir = tempfile::TempDir::new().unwrap();
    let apps = dir.path().join("system/applications");
    std::fs::create_dir_all(&apps).unwrap();
    for id in ["a", "b", "c"] {
        std::fs::write(
            apps.join(format!("silo-test-{id}.desktop")),
            format!(
                "[Desktop Entry]\nType=Application\nName={id}\nExec=/bin/sh %U\n\
                 MimeType=x-scheme-handler/http;\n"
            ),
        )
        .unwrap();
    }
    // SAFETY: this process has no other thread reading the environment
    unsafe {
        std::env::set_var("XDG_DATA_HOME", dir.path().join("own"));
        std::env::set_var("XDG_DATA_DIRS", dir.path().join("system"));
        std::env::set_var("XDG_CONFIG_HOME", dir.path().join("config"));
    }
    let detected: Vec<_> = silo_core::browser::discover()
        .into_iter()
        .filter(|e| e.desktop_file.starts_with("silo-test-"))
        .collect();
    assert_eq!(detected.len(), 3);

    let file = |id: &str| format!("silo-test-{id}.desktop");
    let row = |id: &str| BrowserRef { desktop_file: file(id), args: None };
    let hidden = |id: &str| BrowserOverride {
        desktop_file: file(id),
        profile_args: None,
        display_name: None,
        hidden: true,
    };
    let chosen = |config: &Config| match choice(config, Some("com.nofaff.Silo.desktop"), detected.clone()) {
        Choice::Chosen { id, .. } => id,
        other => panic!("{other:?}"),
    };

    // hidden rows keep their places in the saved order
    let mut config = Config {
        browser_order: vec![row("a"), row("c"), row("b")],
        browser_overrides: vec![hidden("a")],
        ..Config::default()
    };
    assert_eq!(chosen(&config), file("c"));

    // the browser they chose for links no rule matches is still theirs
    config.fallback_browser = Some(row("a"));
    assert_eq!(chosen(&config), file("a"));
    config.fallback_browser = None;

    // with every browser hidden, links are still given somewhere to open
    config.browser_overrides = vec![hidden("a"), hidden("b"), hidden("c")];
    assert_eq!(chosen(&config), file("a"));
}
