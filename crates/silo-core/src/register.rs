use std::path::PathBuf;
use std::process::Command;

const DESKTOP_FILENAME: &str = "com.nofaff.Silo.desktop";

/// Queries xdg-settings for the current default browser with a 3-second
/// timeout. Returns the .desktop file ID or an empty string on failure.
pub fn get_default_browser() -> String {
    Command::new("timeout")
        .args(["3", "xdg-settings", "get", "default-web-browser"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// Returns true if Silo is currently the default browser.
pub fn is_silo_default() -> bool {
    get_default_browser() == DESKTOP_FILENAME
}
const ICON_BYTES: &[u8] = include_bytes!("../../../data/icons/hicolor/128x128/apps/com.nofaff.Silo.png");

fn desktop_install_path() -> PathBuf {
    dirs::data_dir()
        .expect("could not determine XDG_DATA_HOME")
        .join("applications")
        .join(DESKTOP_FILENAME)
}

fn icon_install_path() -> PathBuf {
    dirs::data_dir()
        .expect("could not determine XDG_DATA_HOME")
        .join("icons/hicolor/128x128/apps/com.nofaff.Silo.png")
}

/// Installs the icon and a launcher-only .desktop file (no MimeType) so
/// Silo shows in the app launcher before the user sets it as default.
pub fn install_launcher_entry() {
    // Icon
    let icon_dest = icon_install_path();
    if let Some(parent) = icon_dest.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if !icon_dest.exists() {
        let _ = std::fs::write(&icon_dest, ICON_BYTES);
        let _ = Command::new("gtk-update-icon-cache")
            .arg(dirs::data_dir().expect("could not determine XDG_DATA_HOME").join("icons/hicolor"))
            .status();
    }

    // Launcher .desktop file without MimeType (won't register as browser)
    let dest = desktop_install_path();
    if dest.exists() {
        return; // Don't overwrite a full .desktop file from set_default_browser
    }
    let binary = match std::env::current_exe() {
        Ok(b) => b,
        Err(_) => return,
    };
    let contents = format!(
        "[Desktop Entry]\n\
         Name=Silo\n\
         Comment=Browser picker with profile support\n\
         Exec={} --settings\n\
         Icon=com.nofaff.Silo\n\
         Type=Application\n\
         Categories=Network;Utility;\n\
         StartupNotify=false\n",
        binary.display()
    );
    if let Some(parent) = dest.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = dest.with_extension("desktop.tmp");
    if std::fs::write(&tmp, contents).is_ok() {
        let _ = std::fs::rename(&tmp, &dest);
        if let Some(parent) = dest.parent() {
            let _ = Command::new("update-desktop-database").arg(parent).status();
        }
    }
}

/// Writes the .desktop file to ~/.local/share/applications/ pointing at
/// the current binary, then updates the desktop database.
pub fn install_desktop_file() -> Result<(), String> {
    let binary = std::env::current_exe()
        .map_err(|e| format!("could not find own binary path: {e}"))?;

    let contents = format!(
        "[Desktop Entry]\n\
         Name=Silo\n\
         Comment=Browser picker with profile support\n\
         Exec={} %u\n\
         Icon=com.nofaff.Silo\n\
         Type=Application\n\
         Categories=Network;Utility;\n\
         MimeType=x-scheme-handler/http;x-scheme-handler/https;\n\
         StartupNotify=false\n",
        binary.display()
    );

    let dest = desktop_install_path();
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("could not create {}: {e}", parent.display()))?;
    }

    let tmp = dest.with_extension("desktop.tmp");
    std::fs::write(&tmp, contents)
        .map_err(|e| format!("could not write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &dest)
        .map_err(|e| format!("could not rename to {}: {e}", dest.display()))?;

    // best-effort, not fatal if missing
    let _ = Command::new("update-desktop-database")
        .arg(dest.parent().unwrap())
        .status();

    // install icon
    let icon_dest = icon_install_path();
    if let Some(parent) = icon_dest.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&icon_dest, ICON_BYTES);
    let _ = Command::new("gtk-update-icon-cache")
        .arg(dirs::data_dir().expect("could not determine XDG_DATA_HOME").join("icons/hicolor"))
        .status();

    Ok(())
}

/// The default browser that setting Silo as the default would replace: its
/// .desktop ID, or None when the default is Silo already or none is set.
pub fn previous_default_browser() -> Option<String> {
    replaced_by_silo(get_default_browser())
}

fn replaced_by_silo(current: String) -> Option<String> {
    if current.is_empty() || current == DESKTOP_FILENAME {
        None
    } else {
        Some(current)
    }
}

/// Installs the .desktop file then registers Silo as default browser. The
/// browser it replaces is read first, with `previous_default_browser`, so that
/// it can be saved before this changes it.
pub fn set_default_browser() -> Result<(), String> {
    install_desktop_file()?;

    let status = Command::new("xdg-settings")
        .args(["set", "default-web-browser", DESKTOP_FILENAME])
        .status()
        .map_err(|e| format!("could not run xdg-settings: {e}"))?;

    if !status.success() {
        return Err("xdg-settings set failed".to_string());
    }

    Ok(())
}

/// Strips references to `desktop_filename` from mimeapps.list content,
/// preserving comments, section headers and blank lines.
fn strip_desktop_from_mimeapps(contents: &str, desktop_filename: &str) -> String {
    let cleaned: String = contents
        .lines()
        .filter_map(|line| {
            if line.contains(desktop_filename) && line.contains('=') {
                let (key, value) = line.split_once('=').unwrap();
                let filtered: Vec<&str> = value
                    .split(';')
                    .filter(|s| !s.is_empty() && *s != desktop_filename)
                    .collect();
                if filtered.is_empty() {
                    None // Remove this line entirely
                } else {
                    Some(format!("{key}={};", filtered.join(";")))
                }
            } else {
                Some(line.to_string())
            }
        })
        .collect::<Vec<_>>()
        .join("\n");

    cleaned + "\n"
}

/// Removes all references to Silo from mimeapps.list files so it doesn't
/// linger as a registered handler after uninstall.
fn clean_mimeapps_list() {
    let paths = [
        dirs::config_dir().map(|d| d.join("mimeapps.list")),
        dirs::data_dir().map(|d| d.join("applications/mimeapps.list")),
    ];

    for path in paths.into_iter().flatten() {
        if let Ok(contents) = std::fs::read_to_string(&path) {
            let cleaned = strip_desktop_from_mimeapps(&contents, DESKTOP_FILENAME);
            let tmp = path.with_extension("list.tmp");
            if std::fs::write(&tmp, &cleaned).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }
}

/// Finds any installed browser .desktop file to use as a fallback default.
fn find_any_browser() -> Option<String> {
    let browsers = crate::browser::discover();
    browsers.into_iter()
        .map(|b| b.desktop_file)
        .find(|f| f != DESKTOP_FILENAME)
}

/// Removes the .desktop file, restores the previous default browser,
/// deletes config and removes the binary.
pub fn uninstall() -> Result<(), String> {
    let config = crate::config::load();

    // restore previous default browser
    let current = get_default_browser();

    if current == DESKTOP_FILENAME {
        // Try the recorded previous browser, otherwise find any installed browser
        let fallback = config.previous_default_browser.clone()
            .or_else(find_any_browser);

        if let Some(ref browser) = fallback {
            let _ = Command::new("xdg-settings")
                .args(["set", "default-web-browser", browser])
                .status();
        }
    }

    // remove .desktop file
    let desktop = desktop_install_path();
    let _ = std::fs::remove_file(&desktop);
    if let Some(parent) = desktop.parent() {
        let _ = Command::new("update-desktop-database")
            .arg(parent)
            .status();
    }

    // remove Silo from mimeapps.list so it doesn't linger as a handler
    clean_mimeapps_list();

    // remove icon
    let _ = std::fs::remove_file(icon_install_path());

    // remove config file (not the entire directory)
    let config_file = crate::config::config_path();
    let _ = std::fs::remove_file(&config_file);

    // remove the binary itself
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(&exe);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_another_browsers_default_is_one_to_restore() {
        assert_eq!(replaced_by_silo("firefox.desktop".into()), Some("firefox.desktop".into()));
        assert_eq!(replaced_by_silo(DESKTOP_FILENAME.into()), None);
        assert_eq!(replaced_by_silo(String::new()), None);
    }

    #[test]
    fn strip_removes_silo_only_entry() {
        let input = "[Default Applications]\n\
                     x-scheme-handler/http=com.nofaff.Silo.desktop;\n\
                     x-scheme-handler/https=com.nofaff.Silo.desktop;\n";
        let result = strip_desktop_from_mimeapps(input, DESKTOP_FILENAME);
        assert_eq!(
            result,
            "[Default Applications]\n"
        );
    }

    #[test]
    fn strip_preserves_other_handlers() {
        let input = "[Default Applications]\n\
                     x-scheme-handler/http=com.nofaff.Silo.desktop;firefox.desktop;\n";
        let result = strip_desktop_from_mimeapps(input, DESKTOP_FILENAME);
        assert_eq!(
            result,
            "[Default Applications]\n\
             x-scheme-handler/http=firefox.desktop;\n"
        );
    }

    #[test]
    fn strip_preserves_comments() {
        let input = "# This is a comment\n\
                     [Default Applications]\n\
                     x-scheme-handler/http=com.nofaff.Silo.desktop;\n";
        let result = strip_desktop_from_mimeapps(input, DESKTOP_FILENAME);
        assert_eq!(
            result,
            "# This is a comment\n\
             [Default Applications]\n"
        );
    }

    #[test]
    fn strip_preserves_blank_lines() {
        let input = "[Default Applications]\n\
                     x-scheme-handler/http=firefox.desktop;\n\
                     \n\
                     [Added Associations]\n\
                     x-scheme-handler/http=firefox.desktop;\n";
        let result = strip_desktop_from_mimeapps(input, DESKTOP_FILENAME);
        // No Silo entries, so output should be identical to input
        assert_eq!(result, input);
    }

    #[test]
    fn strip_preserves_section_headers() {
        let input = "[Default Applications]\n\
                     x-scheme-handler/http=com.nofaff.Silo.desktop;\n\
                     \n\
                     [Added Associations]\n\
                     x-scheme-handler/http=com.nofaff.Silo.desktop;firefox.desktop;\n";
        let result = strip_desktop_from_mimeapps(input, DESKTOP_FILENAME);
        assert_eq!(
            result,
            "[Default Applications]\n\
             \n\
             [Added Associations]\n\
             x-scheme-handler/http=firefox.desktop;\n"
        );
    }

    #[test]
    fn strip_preserves_unrelated_lines() {
        let input = "[Default Applications]\n\
                     text/html=firefox.desktop;\n\
                     x-scheme-handler/http=com.nofaff.Silo.desktop;\n";
        let result = strip_desktop_from_mimeapps(input, DESKTOP_FILENAME);
        assert_eq!(
            result,
            "[Default Applications]\n\
             text/html=firefox.desktop;\n"
        );
    }
}
