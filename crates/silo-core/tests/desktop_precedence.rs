// A test of its own: it sets XDG variables, which the whole process reads.

#[test]
fn a_persons_own_copy_of_a_desktop_file_replaces_the_system_one() {
    let dir = tempfile::TempDir::new().unwrap();
    let (own, system) = (dir.path().join("own"), dir.path().join("system"));
    let browser = |exec: &str, extra: &str| {
        format!(
            "[Desktop Entry]\nType=Application\nName=Test App\nExec={exec}\n\
             MimeType=x-scheme-handler/http;\n{extra}"
        )
    };
    for folder in [&own, &system] {
        std::fs::create_dir_all(folder.join("applications")).unwrap();
    }
    let write = |folder: &std::path::Path, id: &str, contents: &str| {
        std::fs::write(folder.join("applications").join(id), contents).unwrap();
    };
    for id in ["flagged", "no-display", "hidden", "deleted"] {
        write(&system, &format!("silo-test-{id}.desktop"), &browser("/bin/sh %U", ""));
    }
    write(&own, "silo-test-flagged.desktop", &browser("/bin/sh --flag %U", ""));
    write(&own, "silo-test-no-display.desktop", &browser("/bin/sh --mine %U", "NoDisplay=true\n"));
    write(&own, "silo-test-hidden.desktop", &browser("/bin/sh %U", "Hidden=true\n"));
    write(&own, "silo-test-deleted.desktop", "[Desktop Entry]\nHidden=true\n");
    // a package's second file for a browser, which the menu never shows, as
    // com.brave.Browser.desktop is beside brave-browser.desktop
    write(&system, "silo-test-twin.desktop", &browser("/bin/sh %U", "NoDisplay=true\n"));
    write(&own, "silo-test-twin-of-mine.desktop", &browser("/bin/sh %U", "NoDisplay=true\n"));
    // SAFETY: this process has no other thread reading the environment
    unsafe {
        std::env::set_var("XDG_DATA_HOME", &own);
        std::env::set_var("XDG_DATA_DIRS", &system);
        std::env::set_var("XDG_CONFIG_HOME", dir.path().join("config"));
    }

    let detected: Vec<_> = silo_core::browser::discover()
        .into_iter()
        .filter(|e| e.desktop_file.starts_with("silo-test-"))
        .collect();
    let mut found: Vec<(&str, &str)> =
        detected.iter().map(|e| (e.desktop_file.as_str(), e.exec.as_str())).collect();
    found.sort();

    assert_eq!(
        found,
        [
            ("silo-test-flagged.desktop", "/bin/sh --flag %U"),
            ("silo-test-no-display.desktop", "/bin/sh --mine %U"),
        ]
    );
    let by_id = |id: &str| silo_core::desktop::find_by_id(id).map(|e| e.exec);
    assert_eq!(by_id("silo-test-flagged.desktop"), Some("/bin/sh --flag %U".to_string()));
    assert_eq!(by_id("silo-test-deleted.desktop"), None);

    // uninstalling can hand links to the browser that is only off the menu
    let config = silo_core::config::Config {
        fallback_browser: Some(silo_core::config::BrowserRef {
            desktop_file: "silo-test-no-display.desktop".to_string(),
            args: None,
        }),
        ..Default::default()
    };
    let choice = silo_core::uninstall::choice(
        &config,
        Some("com.nofaff.Silo.desktop"),
        detected.clone(),
    );
    assert_eq!(
        choice,
        silo_core::uninstall::Choice::Chosen {
            id: "silo-test-no-display.desktop".to_string(),
            name: "Test App".to_string(),
        }
    );

    // with no choice of the person's to go by, one still on the menu comes first
    let mut menu_last = detected;
    menu_last.sort_by_key(|e| e.desktop_file != "silo-test-no-display.desktop");
    let choice = silo_core::uninstall::choice(
        &silo_core::config::Config::default(),
        Some("com.nofaff.Silo.desktop"),
        menu_last,
    );
    assert!(
        matches!(&choice, silo_core::uninstall::Choice::Chosen { id, .. } if id == "silo-test-flagged.desktop"),
        "{choice:?}"
    );
}
