// A test of its own: it sets XDG_DATA_DIRS, which the whole process reads.

#[test]
fn a_desktop_file_is_found_wherever_browsers_are_looked_for() {
    let data = tempfile::TempDir::new().unwrap();
    let apps = data.path().join("applications");
    std::fs::create_dir(&apps).unwrap();
    std::fs::write(
        apps.join("silo-test-browser.desktop"),
        "[Desktop Entry]\nType=Application\nName=Test App\nExec=test-browser %u\n",
    )
    .unwrap();
    // SAFETY: this process has no other thread reading the environment
    unsafe { std::env::set_var("XDG_DATA_DIRS", data.path()) };

    let entry = silo_core::desktop::find_by_id("silo-test-browser.desktop");

    assert_eq!(entry.map(|e| e.name), Some("Test App".to_string()));
}
