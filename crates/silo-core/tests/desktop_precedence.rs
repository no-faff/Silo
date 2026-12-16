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
        write(&system, &format!("silo-test-{id}.desktop"), &browser("app %U", ""));
    }
    write(&own, "silo-test-flagged.desktop", &browser("app --flag %U", ""));
    write(&own, "silo-test-no-display.desktop", &browser("app %U", "NoDisplay=true\n"));
    write(&own, "silo-test-hidden.desktop", &browser("app %U", "Hidden=true\n"));
    write(&own, "silo-test-deleted.desktop", "[Desktop Entry]\nHidden=true\n");
    // SAFETY: this process has no other thread reading the environment
    unsafe {
        std::env::set_var("XDG_DATA_HOME", &own);
        std::env::set_var("XDG_DATA_DIRS", &system);
        std::env::set_var("XDG_CONFIG_HOME", dir.path().join("config"));
    }

    let found: Vec<(String, String)> = silo_core::browser::discover()
        .into_iter()
        .filter(|e| e.desktop_file.starts_with("silo-test-"))
        .map(|e| (e.desktop_file, e.exec))
        .collect();

    assert_eq!(found, [("silo-test-flagged.desktop".to_string(), "app --flag %U".to_string())]);
    let by_id = |id: &str| silo_core::desktop::find_by_id(id).map(|e| e.exec);
    assert_eq!(by_id("silo-test-flagged.desktop"), Some("app --flag %U".to_string()));
    assert_eq!(by_id("silo-test-deleted.desktop"), None);
}
