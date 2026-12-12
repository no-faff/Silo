use crate::config::BrowserRef;
use crate::{desktop, firefox};

#[derive(Debug, Clone, PartialEq)]
pub struct BrowserEntry {
    pub desktop_file: String,
    pub display_name: String,
    pub icon: String,
    pub profile_args: Option<String>,
    pub exec: String,
    /// Args that Silo 1.2 saved for this entry, so saved settings can follow it.
    pub old_args: Vec<String>,
    /// The profile the browser opens when not told which.
    pub default_profile: bool,
    /// Set when the browser's profiles could not all be read. Settings saved
    /// by Silo 1.2 are then left as they are and still lead here.
    pub partial: bool,
}

impl BrowserEntry {
    /// Whether a saved setting naming `desktop_file` and `args` means this one.
    pub fn answers_to(&self, desktop_file: &str, args: Option<&str>) -> bool {
        self.desktop_file == desktop_file
            && (self.profile_args.as_deref() == args
                || self.partial
                    && match args {
                        Some(args) => self.old_args.iter().any(|old| old == args),
                        None => self.default_profile,
                    })
    }
}

impl BrowserEntry {
    /// Where the entry comes in a saved order, last if it is not in it.
    pub fn order_in(&self, order: &[BrowserRef]) -> usize {
        order
            .iter()
            .position(|o| self.answers_to(&o.desktop_file, o.args.as_deref()))
            .unwrap_or(usize::MAX)
    }
}

/// What the rule editor offers: the browsers in the picker, plus the rule's
/// current target if it is not one of them, so that saving cannot drop it.
/// Returns the list and where the target is in it.
pub fn rule_choices(
    visible: &[BrowserEntry],
    all: &[BrowserEntry],
    current: Option<&BrowserRef>,
) -> (Vec<BrowserEntry>, Option<usize>) {
    let mut choices = visible.to_vec();
    let Some(current) = current else {
        return (choices, None);
    };
    let (desktop_file, args) = (&current.desktop_file, current.args.as_deref());

    if let Some(at) = choices.iter().position(|b| b.answers_to(desktop_file, args)) {
        return (choices, Some(at));
    }
    let target = all
        .iter()
        .find(|b| b.answers_to(desktop_file, args))
        .cloned()
        .unwrap_or_else(|| BrowserEntry {
            desktop_file: desktop_file.clone(),
            display_name: format!("{desktop_file} (not found)"),
            icon: String::new(),
            profile_args: current.args.clone(),
            exec: String::new(),
            old_args: Vec::new(),
            default_profile: false,
            partial: false,
        });
    choices.push(target);
    let at = choices.len() - 1;
    (choices, Some(at))
}

enum BrowserFamily {
    Chromium,
    Firefox,
    Unknown,
}

fn detect_family(desktop_id: &str) -> BrowserFamily {
    let id = desktop_id.to_lowercase();

    let chromium_ids = [
        "google-chrome",
        "chromium",
        "brave",
        "vivaldi",
        "microsoft-edge",
        "opera",
        "com.brave.browser",
        "com.google.chrome",
        "org.chromium.chromium",
        "com.vivaldi.vivaldi",
    ];
    let firefox_ids = [
        "firefox",
        "librewolf",
        "waterfox",
        "floorp",
        "zen-browser",
        "mullvad-browser",
        "org.mozilla.firefox",
        "io.gitlab.librewolf-community",
        "one.ablaze.floorp",
        "zen_browser",
        "mullvadbrowser",
    ];

    for known in &chromium_ids {
        if id.contains(known) {
            return BrowserFamily::Chromium;
        }
    }
    // "zen" on its own would also match the likes of Zenmap
    if id == "zen.desktop" {
        return BrowserFamily::Firefox;
    }
    for known in &firefox_ids {
        if id.contains(known) {
            return BrowserFamily::Firefox;
        }
    }

    BrowserFamily::Unknown
}

/// Returns (profile_directory, display_name) pairs.
pub fn detect_chromium_profiles(local_state_path: &std::path::Path) -> Vec<(String, String)> {
    let content = match std::fs::read_to_string(local_state_path) {
        Ok(c) => c,
        Err(_) => return Vec::new(),
    };

    let json: serde_json::Value = match serde_json::from_str(&content) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };

    let info_cache = match json.get("profile").and_then(|p| p.get("info_cache")) {
        Some(serde_json::Value::Object(map)) => map,
        _ => return Vec::new(),
    };

    info_cache
        .iter()
        .filter_map(|(dir, info)| {
            let name = info.get("name")?.as_str()?;
            Some((dir.clone(), name.to_string()))
        })
        .collect()
}

fn desktop_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs = Vec::new();

    if let Ok(xdg_dirs) = std::env::var("XDG_DATA_DIRS") {
        for dir in xdg_dirs.split(':') {
            dirs.push(std::path::PathBuf::from(dir).join("applications"));
        }
    } else {
        dirs.push("/usr/share/applications".into());
        dirs.push("/usr/local/share/applications".into());
    }

    if let Some(data_home) = dirs::data_dir() {
        dirs.push(data_home.join("applications"));
    }

    // flatpak
    dirs.push("/var/lib/flatpak/exports/share/applications".into());
    if let Some(home) = dirs::home_dir() {
        dirs.push(home.join(".local/share/flatpak/exports/share/applications"));
    }

    // snap
    dirs.push("/var/lib/snapd/desktop/applications".into());

    dirs
}

fn chromium_config_dirs(desktop_id: &str) -> Vec<&'static str> {
    let id = desktop_id.to_lowercase();
    if id.contains("google-chrome") || id.contains("google.chrome") {
        vec!["google-chrome", "google-chrome-stable"]
    } else if id.contains("chromium") {
        vec!["chromium"]
    } else if id.contains("brave") {
        vec!["BraveSoftware/Brave-Browser"]
    } else if id.contains("vivaldi") {
        vec!["vivaldi"]
    } else if id.contains("microsoft-edge") {
        vec!["microsoft-edge"]
    } else if id.contains("opera") {
        vec!["opera"]
    } else {
        vec![]
    }
}

/// Scans .desktop file dirs and expands profiles for known browser families.
pub fn discover() -> Vec<BrowserEntry> {
    let mut entries = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();

    for dir in desktop_dirs() {
        let read_dir = match std::fs::read_dir(&dir) {
            Ok(d) => d,
            Err(_) => continue,
        };

        for entry in read_dir.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "desktop")
                && let Some(de) = desktop::parse(&path)
                    && de.is_browser() && de.id != "com.nofaff.Silo.desktop"
                    && seen_ids.insert(de.id.clone()) {
                        expand_entry(&de, &mut entries);
                    }
        }
    }

    entries
}

/// Returns the snap package name for known snap browsers, if any.
pub(crate) fn snap_name(desktop_id: &str) -> Option<&'static str> {
    let id = desktop_id.to_lowercase();
    if id.contains("firefox") {
        Some("firefox")
    } else if id.contains("chromium") {
        Some("chromium")
    } else {
        None
    }
}

/// Builds a list of candidate paths for a Chromium `Local State` file, in the
/// place the browser's install keeps its files: the standard config folder,
/// the Flatpak app's own, or the Snap's own. Another install's folder is never
/// listed, as it holds that install's profiles.
fn chromium_local_state_paths(
    desktop_id: &str,
    exec: &str,
    config_home: &std::path::Path,
    home: &std::path::Path,
) -> Vec<std::path::PathBuf> {
    let config_dirs = chromium_config_dirs(desktop_id);
    let join = |base: std::path::PathBuf| {
        config_dirs
            .iter()
            .map(|dir_name| base.join(dir_name).join("Local State"))
            .collect()
    };

    match firefox::install_of(desktop_id, exec) {
        // ~/.var/app/{flatpak_id}/config/{config_dir_name}/Local State
        firefox::Install::Flatpak(app) => join(home.join(".var/app").join(app).join("config")),
        // ~/snap/{snap_name}/common/{config_dir_name}/Local State
        firefox::Install::Snap(snap) => join(home.join("snap").join(snap).join("common")),
        firefox::Install::Native => join(config_home.to_path_buf()),
    }
}

/// The entries for a Chromium-family browser's profiles. Empty if none can be
/// found.
fn chromium_profile_entries(
    de: &desktop::DesktopEntry,
    config_home: &std::path::Path,
    home: &std::path::Path,
) -> Vec<BrowserEntry> {
    for local_state in chromium_local_state_paths(&de.id, &de.exec, config_home, home) {
        let profiles = detect_chromium_profiles(&local_state);
        if !profiles.is_empty() {
            return chromium_entries(de, profiles);
        }
    }
    Vec::new()
}

fn expand_entry(de: &desktop::DesktopEntry, entries: &mut Vec<BrowserEntry>) {
    let home = dirs::home_dir().unwrap_or_default();
    let config_home = dirs::config_dir().unwrap_or_else(|| home.join(".config"));

    match detect_family(&de.id) {
        BrowserFamily::Chromium => {
            let found = chromium_profile_entries(de, &config_home, &home);
            if found.is_empty() {
                entries.push(single_entry(de));
            } else {
                entries.extend(found);
            }
        }
        BrowserFamily::Firefox => {
            let places = firefox::Places {
                home: &home,
                config_home: &config_home,
                legacy_home: std::env::var("MOZ_LEGACY_HOME").is_ok_and(|v| v.starts_with('1')),
            };
            let profiles = firefox::detect(&de.id, &de.exec, &places);
            if profiles.is_empty() {
                entries.push(single_entry(de));
            }
            for profile in profiles {
                entries.push(BrowserEntry {
                    desktop_file: de.id.clone(),
                    display_name: format!("{} - {}", de.name, profile.name),
                    icon: de.icon.clone(),
                    profile_args: Some(profile.launch_args()),
                    exec: de.exec.clone(),
                    old_args: profile.old_args,
                    default_profile: profile.is_default,
                    partial: profile.partial,
                });
            }
        }
        BrowserFamily::Unknown => {
            entries.push(single_entry(de));
        }
    }
}

/// Every entry a saved setting can point at: `detected` under its chosen
/// names, hidden ones included, followed by the browsers added by hand.
pub fn with_names_and_custom(
    mut detected: Vec<BrowserEntry>,
    config: &crate::config::Config,
) -> Vec<BrowserEntry> {
    apply_names(&mut detected, config);
    let custom = custom_entries(config, &detected);
    detected.extend(custom);
    detected
}

/// Gives entries the names chosen for them. A custom browser keeps the name it
/// was saved with: Edit changes that, and rewrites what refers to it.
pub fn apply_names(entries: &mut [BrowserEntry], config: &crate::config::Config) {
    for entry in entries.iter_mut().filter(|e| !e.desktop_file.starts_with("custom:")) {
        if let Some(ov) = config
            .browser_overrides
            .iter()
            .find(|o| entry.answers_to(&o.desktop_file, o.profile_args.as_deref()))
            && let Some(ref name) = ov.display_name {
                entry.display_name = name.clone();
            }
    }
}

fn chromium_entries(de: &desktop::DesktopEntry, profiles: Vec<(String, String)>) -> Vec<BrowserEntry> {
    profiles
        .into_iter()
        .map(|(dir, name)| BrowserEntry {
            default_profile: dir == "Default",
            desktop_file: de.id.clone(),
            display_name: format!("{} - {}", de.name, name),
            icon: de.icon.clone(),
            profile_args: Some(format!(
                "--profile-directory={}",
                shlex::try_quote(&dir).unwrap_or(std::borrow::Cow::Borrowed(&dir))
            )),
            exec: de.exec.clone(),
            old_args: Vec::new(),
            partial: false,
        })
        .collect()
}

/// Like discover(), but adds the custom browsers from the config and applies
/// overrides (hiding, name changes) and the saved order to all of them.
pub fn discover_with_config(config: &crate::config::Config) -> Vec<BrowserEntry> {
    with_config(discover(), config)
}

/// discover_with_config() for browsers already detected.
pub fn with_config(
    mut entries: Vec<BrowserEntry>,
    config: &crate::config::Config,
) -> Vec<BrowserEntry> {
    let custom = custom_entries(config, &entries);
    entries.extend(custom);
    apply_names(&mut entries, config);

    // Remove hidden browsers
    entries.retain(|e| {
        !config
            .browser_overrides
            .iter()
            .any(|o| o.hidden && e.answers_to(&o.desktop_file, o.profile_args.as_deref()))
    });

    // Apply custom ordering. The sort is stable, so a browser with no saved
    // place comes after those that have one, in the order it was found or
    // added.
    if !config.browser_order.is_empty() {
        entries.sort_by_key(|e| e.order_in(&config.browser_order));
    }

    entries
}

/// The browsers added by hand in Settings. One that starts the program of a
/// browser in `found` the same way wears that browser's icon.
pub fn custom_entries(config: &crate::config::Config, found: &[BrowserEntry]) -> Vec<BrowserEntry> {
    let path = crate::launcher::path_folders();
    config
        .custom_browsers
        .iter()
        .map(|cb| {
            let mut entry = BrowserEntry {
                desktop_file: format!("custom:{}", cb.name),
                display_name: cb.name.clone(),
                icon: "application-x-executable".to_string(),
                profile_args: cb.args.clone(),
                exec: cb.command.clone(),
                old_args: Vec::new(),
                default_profile: false,
                partial: false,
            };
            if let Some(icon) = crate::fold::icon_for(&entry, found, &path) {
                entry.icon = icon;
            }
            entry
        })
        .collect()
}

fn single_entry(de: &desktop::DesktopEntry) -> BrowserEntry {
    BrowserEntry {
        desktop_file: de.id.clone(),
        display_name: de.name.clone(),
        icon: de.icon.clone(),
        profile_args: None,
        exec: de.exec.clone(),
        old_args: Vec::new(),
        default_profile: false,
        partial: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join(name)
    }

    #[test]
    fn detect_chromium_profiles_from_local_state() {
        let profiles = detect_chromium_profiles(&fixture("chromium-local-state.json"));
        assert_eq!(profiles.len(), 2);
        assert!(profiles
            .iter()
            .any(|(dir, name)| dir == "Default" && name == "Personal"));
        assert!(profiles
            .iter()
            .any(|(dir, name)| dir == "Profile 1" && name == "Work"));
    }

    #[test]
    fn detect_chromium_profiles_missing_file() {
        let profiles = detect_chromium_profiles(&PathBuf::from("/nonexistent"));
        assert!(profiles.is_empty());
    }

    #[test]
    fn detect_family_chrome() {
        assert!(matches!(
            detect_family("google-chrome.desktop"),
            BrowserFamily::Chromium
        ));
    }

    #[test]
    fn detect_family_firefox() {
        assert!(matches!(
            detect_family("firefox.desktop"),
            BrowserFamily::Firefox
        ));
    }

    #[test]
    fn detect_family_zen_under_each_of_its_ids() {
        for id in ["zen.desktop", "zen-browser.desktop", "app.zen_browser.zen.desktop"] {
            assert!(matches!(detect_family(id), BrowserFamily::Firefox), "{id}");
        }
        assert!(matches!(detect_family("zenmap.desktop"), BrowserFamily::Unknown));
    }

    #[test]
    fn every_entry_a_rule_can_name_includes_hidden_renamed_and_custom_ones() {
        use crate::config::{BrowserOverride, Config, CustomBrowser};
        let detected = vec![BrowserEntry {
            desktop_file: "firefox.desktop".into(),
            display_name: "Firefox - Fox2".into(),
            icon: "firefox".into(),
            profile_args: Some("--profile /f/b".into()),
            exec: "firefox %u".into(),
            old_args: Vec::new(),
            default_profile: false,
            partial: false,
        }];
        let config = Config {
            browser_overrides: vec![BrowserOverride {
                desktop_file: "firefox.desktop".into(),
                profile_args: Some("--profile /f/b".into()),
                display_name: Some("Work".into()),
                hidden: true,
            }],
            custom_browsers: vec![CustomBrowser {
                name: "Helium".into(),
                command: "/opt/helium".into(),
                args: None,
            }],
            ..Config::default()
        };

        let all = with_names_and_custom(detected, &config);

        let names: Vec<&str> = all.iter().map(|e| e.display_name.as_str()).collect();
        assert_eq!(names, ["Work", "Helium"]);
        assert_eq!(all[1].desktop_file, "custom:Helium");
    }

    fn ff(args: &str, old: &[&str], partial: bool) -> BrowserEntry {
        BrowserEntry {
            desktop_file: "firefox.desktop".into(),
            display_name: args.into(),
            icon: "firefox".into(),
            profile_args: Some(args.into()),
            exec: "firefox %u".into(),
            old_args: old.iter().map(|s| s.to_string()).collect(),
            default_profile: !old.is_empty(),
            partial,
        }
    }

    #[test]
    fn old_args_lead_to_an_entry_only_while_its_profiles_cannot_all_be_read() {
        let entry = ff("--profile /f/a", &["-P a"], true);
        assert!(entry.answers_to("firefox.desktop", Some("--profile /f/a")));
        assert!(entry.answers_to("firefox.desktop", Some("-P a")));
        assert!(entry.answers_to("firefox.desktop", None));
        assert!(!entry.answers_to("firefox.desktop", Some("-P b")));
        assert!(!entry.answers_to("other.desktop", Some("-P a")));

        // once everything is read, settings are rewritten instead
        let read = ff("--profile /f/a", &["-P a"], false);
        assert!(!read.answers_to("firefox.desktop", Some("-P a")));
        assert!(!read.answers_to("firefox.desktop", None));
    }

    #[test]
    fn hiding_renaming_and_ordering_saved_by_the_old_args_still_apply() {
        use crate::config::{BrowserOverride, Config};
        let over = |args: &str, name: Option<&str>, hidden| BrowserOverride {
            desktop_file: "firefox.desktop".into(),
            profile_args: Some(args.into()),
            display_name: name.map(Into::into),
            hidden,
        };
        let detected = vec![
            ff("--profile /f/a", &["-P a"], true),
            ff("--profile /f/b", &["-P b"], true),
            ff("--profile /f/c", &["-P c"], true),
        ];
        let config = Config {
            browser_overrides: vec![over("-P a", None, true), over("-P b", Some("Bee"), false)],
            browser_order: vec![BrowserRef {
                desktop_file: "firefox.desktop".into(),
                args: Some("-P c".into()),
            }],
            ..Config::default()
        };

        let shown = with_config(detected, &config);

        let names: Vec<&str> = shown.iter().map(|e| e.display_name.as_str()).collect();
        assert_eq!(names, ["--profile /f/c", "Bee"]);
    }

    #[test]
    fn rule_editor_keeps_a_target_that_the_picker_does_not_list() {
        let shown = ff("--profile /f/a", &[], false);
        let hidden = ff("--profile /f/b", &[], false);
        let all = vec![shown.clone(), hidden];
        let visible = vec![shown];
        let target = |args: &str| BrowserRef {
            desktop_file: "firefox.desktop".into(),
            args: Some(args.into()),
        };
        let listed = |current: Option<&BrowserRef>| {
            let (choices, at) = rule_choices(&visible, &all, current);
            let names: Vec<String> = choices.into_iter().map(|e| e.display_name).collect();
            (names, at)
        };

        assert_eq!(listed(None), (vec!["--profile /f/a".into()], None));
        assert_eq!(listed(Some(&target("--profile /f/a"))), (vec!["--profile /f/a".into()], Some(0)));
        assert_eq!(
            listed(Some(&target("--profile /f/b"))),
            (vec!["--profile /f/a".into(), "--profile /f/b".into()], Some(1))
        );
        assert_eq!(
            listed(Some(&target("--profile /gone"))),
            (vec!["--profile /f/a".into(), "firefox.desktop (not found)".into()], Some(1))
        );
    }

    #[test]
    fn chromium_default_profile_takes_over_from_the_single_entry() {
        let de = desktop::DesktopEntry {
            id: "chromium.desktop".into(),
            name: "Chromium".into(),
            exec: "chromium %U".into(),
            icon: "chromium".into(),
            mime_types: Vec::new(),
            no_display: false,
        };
        let entries = chromium_entries(
            &de,
            vec![("Default".into(), "Me".into()), ("Profile 1".into(), "Work".into())],
        );

        let defaults: Vec<bool> = entries.iter().map(|e| e.default_profile).collect();
        assert_eq!(defaults, [true, false]);

        let mut config = crate::config::Config {
            fallback_browser: Some(BrowserRef { desktop_file: de.id.clone(), args: None }),
            ..crate::config::Config::default()
        };
        assert!(crate::migrate::migrate(&mut config, &entries));
        assert_eq!(
            config.fallback_browser.unwrap().args.as_deref(),
            Some("--profile-directory=Default")
        );
    }

    #[test]
    fn detect_family_mullvad_under_each_of_its_ids() {
        for id in ["mullvad-browser.desktop", "net.mullvad.MullvadBrowser.desktop"] {
            assert!(matches!(detect_family(id), BrowserFamily::Firefox), "{id}");
        }
    }

    #[test]
    fn detect_family_unknown() {
        assert!(matches!(
            detect_family("someapp.desktop"),
            BrowserFamily::Unknown
        ));
    }

    #[test]
    fn snap_name_known_browsers() {
        assert_eq!(snap_name("firefox.desktop"), Some("firefox"));
        assert_eq!(snap_name("chromium-browser.desktop"), Some("chromium"));
        assert_eq!(snap_name("google-chrome.desktop"), None);
    }

    #[test]
    fn chromium_local_state_paths_native_and_flatpak_are_separate() {
        let home = PathBuf::from("/home/test");
        let config_home = home.join(".config");
        let native = chromium_local_state_paths(
            "com.google.Chrome.desktop",
            "/usr/bin/google-chrome-stable %U",
            &config_home,
            &home,
        );
        assert_eq!(
            native,
            [
                PathBuf::from("/home/test/.config/google-chrome/Local State"),
                PathBuf::from("/home/test/.config/google-chrome-stable/Local State"),
            ]
        );
        let flatpak = chromium_local_state_paths(
            "com.google.Chrome.desktop",
            "/usr/bin/flatpak run --command=chrome com.google.Chrome @@u %U @@",
            &config_home,
            &home,
        );
        assert_eq!(
            flatpak,
            [
                PathBuf::from("/home/test/.var/app/com.google.Chrome/config/google-chrome/Local State"),
                PathBuf::from("/home/test/.var/app/com.google.Chrome/config/google-chrome-stable/Local State"),
            ]
        );
    }

    #[test]
    fn chromium_local_state_paths_snap_has_its_own() {
        let home = PathBuf::from("/home/test");
        let config_home = home.join(".config");
        let paths = chromium_local_state_paths(
            "chromium-browser.desktop",
            "env BAMF=x /snap/bin/chromium %U",
            &config_home,
            &home,
        );
        assert_eq!(
            paths,
            [PathBuf::from("/home/test/snap/chromium/common/chromium/Local State")]
        );
    }

    #[test]
    fn flatpak_brave_paths_are_its_own() {
        let home = PathBuf::from("/home/test");
        let config_home = home.join(".config");
        let paths = chromium_local_state_paths(
            "com.brave.Browser.desktop",
            "/usr/bin/flatpak run --command=brave com.brave.Browser @@u %U @@",
            &config_home,
            &home,
        );
        assert_eq!(
            paths,
            [PathBuf::from(
                "/home/test/.var/app/com.brave.Browser/config/BraveSoftware/Brave-Browser/Local State"
            )]
        );
    }

    // -- which install's profiles a Chromium-family browser lists --

    fn local_state(home: &std::path::Path, folder: &str, profile: &str) {
        let dir = home.join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("Local State"),
            format!(r#"{{"profile":{{"info_cache":{{"Default":{{"name":"{profile}"}}}}}}}}"#),
        )
        .unwrap();
    }

    fn chromium_entry(id: &str, exec: &str) -> desktop::DesktopEntry {
        desktop::DesktopEntry {
            id: id.to_string(),
            name: "Chromium".to_string(),
            exec: exec.to_string(),
            icon: String::new(),
            mime_types: vec!["x-scheme-handler/http".to_string()],
            no_display: false,
        }
    }

    fn profile_names(de: &desktop::DesktopEntry, home: &std::path::Path) -> Vec<String> {
        chromium_profile_entries(de, &home.join(".config"), home)
            .into_iter()
            .map(|e| e.display_name)
            .collect()
    }

    #[test]
    fn each_install_of_a_chromium_browser_lists_its_own_profiles() {
        let dir = tempfile::TempDir::new().unwrap();
        let home = dir.path();
        local_state(home, ".config/chromium", "native");
        local_state(home, ".var/app/org.chromium.Chromium/config/chromium", "flatpak");
        local_state(home, "snap/chromium/common/chromium", "snap");

        let native = chromium_entry("chromium-browser.desktop", "/usr/bin/chromium-browser %U");
        let flatpak = chromium_entry(
            "org.chromium.Chromium.desktop",
            "/usr/bin/flatpak run --branch=stable --command=chromium org.chromium.Chromium @@u %U @@",
        );
        let snap = chromium_entry("chromium_chromium.desktop", "env FOO=1 /snap/bin/chromium %U");

        assert_eq!(profile_names(&native, home), ["Chromium - native"]);
        assert_eq!(profile_names(&flatpak, home), ["Chromium - flatpak"]);
        assert_eq!(profile_names(&snap, home), ["Chromium - snap"]);
    }

    #[test]
    fn a_flatpak_command_given_as_two_words_still_finds_the_app() {
        let dir = tempfile::TempDir::new().unwrap();
        local_state(dir.path(), ".var/app/org.chromium.Chromium/config/chromium", "flatpak");
        let flatpak = chromium_entry(
            "org.chromium.Chromium.desktop",
            "/usr/bin/flatpak run --command chromium org.chromium.Chromium @@u %U @@",
        );

        assert_eq!(profile_names(&flatpak, dir.path()), ["Chromium - flatpak"]);
    }

    #[test]
    fn a_flatpak_chromium_with_no_profiles_of_its_own_lists_none() {
        let dir = tempfile::TempDir::new().unwrap();
        local_state(dir.path(), ".config/chromium", "native");
        let flatpak = chromium_entry(
            "org.chromium.Chromium.desktop",
            "/usr/bin/flatpak run org.chromium.Chromium",
        );

        assert!(profile_names(&flatpak, dir.path()).is_empty());
    }

    #[test]
    fn brave_vivaldi_and_native_chromium_list_their_native_profiles() {
        let dir = tempfile::TempDir::new().unwrap();
        let home = dir.path();
        local_state(home, ".config/BraveSoftware/Brave-Browser", "brave");
        local_state(home, ".config/vivaldi", "vivaldi");
        local_state(home, ".config/chromium", "chromium");

        for (id, exec, name) in [
            ("brave-browser.desktop", "/usr/bin/brave-browser-stable %U", "brave"),
            ("vivaldi-stable.desktop", "/usr/bin/vivaldi-stable %U", "vivaldi"),
            ("ungoogled-chromium.desktop", "/usr/bin/ungoogled-chromium %U", "chromium"),
        ] {
            let de = chromium_entry(id, exec);
            assert_eq!(profile_names(&de, home), [format!("Chromium - {name}")], "{id}");
        }
    }

    fn listed(desktop: &str, name: &str, args: Option<&str>) -> BrowserEntry {
        BrowserEntry {
            desktop_file: desktop.into(),
            display_name: name.into(),
            icon: String::new(),
            profile_args: args.map(Into::into),
            exec: desktop.into(),
            old_args: Vec::new(),
            default_profile: false,
            partial: false,
        }
    }

    fn found() -> Vec<BrowserEntry> {
        vec![listed("firefox.desktop", "Firefox", None), listed("brave.desktop", "Brave", None)]
    }

    fn with_customs(customs: &[(&str, &str)]) -> crate::config::Config {
        crate::config::Config {
            custom_browsers: customs
                .iter()
                .map(|(name, command)| crate::config::CustomBrowser {
                    name: (*name).into(),
                    command: (*command).into(),
                    args: None,
                })
                .collect(),
            ..crate::config::Config::default()
        }
    }

    fn reference(desktop: &str) -> crate::config::BrowserRef {
        crate::config::BrowserRef { desktop_file: desktop.into(), args: None }
    }

    fn names(entries: &[BrowserEntry]) -> Vec<&str> {
        entries.iter().map(|e| e.display_name.as_str()).collect()
    }

    #[test]
    fn a_custom_browser_takes_its_saved_place_in_the_order() {
        let mut config = with_customs(&[("Work", "/opt/w")]);
        config.browser_order = vec![reference("brave.desktop"), reference("custom:Work"), reference("firefox.desktop")];
        assert_eq!(names(&with_config(found(), &config)), ["Brave", "Work", "Firefox"]);
    }

    #[test]
    fn a_hidden_custom_browser_is_left_out_of_the_picker() {
        let mut config = with_customs(&[("Work", "/opt/w")]);
        config.browser_overrides = vec![crate::config::BrowserOverride {
            desktop_file: "custom:Work".into(),
            profile_args: None,
            display_name: None,
            hidden: true,
        }];
        assert_eq!(names(&with_config(found(), &config)), ["Firefox", "Brave"]);
    }

    #[test]
    fn a_custom_browser_with_no_saved_place_comes_after_the_found_ones() {
        let mut config = with_customs(&[("A", "/a"), ("B", "/b")]);
        config.browser_order = vec![reference("brave.desktop"), reference("firefox.desktop")];
        assert_eq!(names(&with_config(found(), &config)), ["Brave", "Firefox", "A", "B"]);
        config.browser_order.clear();
        assert_eq!(names(&with_config(found(), &config)), ["Firefox", "Brave", "A", "B"]);
    }

    #[test]
    fn a_saved_name_never_renames_a_custom_browser() {
        let mut config = with_customs(&[("Work", "/opt/w")]);
        config.browser_overrides = vec![crate::config::BrowserOverride {
            desktop_file: "custom:Work".into(),
            profile_args: None,
            display_name: Some("Renamed".into()),
            hidden: false,
        }];
        assert_eq!(names(&with_config(found(), &config)), ["Firefox", "Brave", "Work"]);
        assert_eq!(names(&with_names_and_custom(found(), &config)), ["Firefox", "Brave", "Work"]);
    }
}
