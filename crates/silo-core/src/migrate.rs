//! Moves saved settings over to the way a profile is now written.

use crate::browser::BrowserEntry;
use crate::config::{self, BrowserOverride, BrowserRef, Config};
use std::path::Path;

/// Points every saved reference to a profile at its entry in `browsers`.
/// Returns whether anything changed.
///
/// A reference can be in one of two old forms. `-P <name>` goes to the entry
/// that was found under that name. No args at all means the browser was listed
/// once, without its profiles: a rule or the fallback then goes to the default
/// profile, while its place in the order and hiding it apply to every profile.
pub fn migrate(config: &mut Config, browsers: &[BrowserEntry]) -> bool {
    let before = config.clone();

    let saved = config
        .rules
        .iter_mut()
        .filter_map(|r| r.browser.as_mut())
        .chain(config.fallback_browser.as_mut());
    for reference in saved {
        if let Some(entry) = successor(browsers, &reference.desktop_file, reference.args.as_deref()) {
            reference.args = entry.profile_args.clone();
        }
    }

    migrate_order(&mut config.browser_order, browsers);
    migrate_overrides(&mut config.browser_overrides, browsers);

    *config != before
}

/// The entry that takes the place of an old reference, if it is one.
fn successor<'a>(
    browsers: &'a [BrowserEntry],
    desktop_file: &str,
    args: Option<&str>,
) -> Option<&'a BrowserEntry> {
    let own = || browsers.iter().filter(|b| b.desktop_file == desktop_file && !b.partial);
    own()
        .find(|b| match args {
            Some(args) => b.old_args.iter().any(|old| old == args),
            None => b.default_profile,
        })
        .or_else(|| args.and_then(|args| moved_to(own(), args)))
}

/// The folder in `--profile <folder>` args.
fn profile_folder(args: &str) -> Option<std::path::PathBuf> {
    match shlex::split(args)?.as_slice() {
        [flag, folder] if flag == "--profile" => Some(folder.into()),
        _ => None,
    }
}

/// Whether the folder and the folder it was in are certainly not there. A
/// profile on a drive that is not mounted, or in a folder that cannot be read,
/// is not gone, and a profile deleted from a folder that is still there has
/// not moved.
pub(crate) fn is_gone(folder: &Path) -> bool {
    let missing = |p: &Path| matches!(std::fs::exists(p), Ok(false));
    missing(folder) && folder.parent().is_none_or(missing)
}

/// Prints a line to stderr once in a run, as a link is checked more than once.
fn say_once(line: String) {
    use std::sync::Mutex;
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    if let Ok(mut said) = SAID.lock()
        && !said.contains(&line)
    {
        eprintln!("{line}");
        said.push(line);
    }
}

/// The entry for a profile folder that has moved, such as when the browser's
/// folder went from `~/.mozilla/firefox` to `~/.config/mozilla/firefox`.
/// Firefox keeps a profile's folder name when its folder moves, so the entry
/// is the one profile of this browser with that name. A folder that is still
/// there, an entry already listed under the saved args, or more than one
/// profile with the name, leaves the reference as it is.
fn moved_to<'a>(
    mut own: impl Iterator<Item = &'a BrowserEntry> + Clone,
    args: &str,
) -> Option<&'a BrowserEntry> {
    let folder = profile_folder(args)?;
    let name = folder.file_name()?;
    if own.clone().any(|b| b.profile_args.as_deref() == Some(args)) || !is_gone(&folder) {
        return None;
    }
    let mut same_name = own.by_ref().filter(|b| {
        b.profile_args.as_deref().and_then(profile_folder).is_some_and(|f| f.file_name() == Some(name))
    });
    let found = same_name.next()?;
    if same_name.next().is_some() {
        say_once(format!(
            "silo: the profile folder {} has gone and more than one profile has that name, so settings for it stay as they are",
            folder.display()
        ));
        return None;
    }
    Some(found)
}

/// Whether a reference with no args stood for a browser that is now listed
/// profile by profile.
fn was_single(browsers: &[BrowserEntry], desktop_file: &str, args: Option<&str>) -> bool {
    args.is_none() && successor(browsers, desktop_file, None).is_some_and(|e| e.profile_args.is_some())
}

fn migrate_order(order: &mut Vec<BrowserRef>, browsers: &[BrowserEntry]) {
    let mut moved: Vec<BrowserRef> = Vec::new();
    let mut changed = false;

    for reference in order.iter() {
        let desktop_file = &reference.desktop_file;
        let args = reference.args.as_deref();
        let replacements: Vec<BrowserRef> = if was_single(browsers, desktop_file, args) {
            changed = true;
            browsers
                .iter()
                .filter(|b| &b.desktop_file == desktop_file)
                .map(|b| BrowserRef {
                    desktop_file: desktop_file.clone(),
                    args: b.profile_args.clone(),
                })
                .collect()
        } else if let Some(entry) = successor(browsers, desktop_file, args) {
            changed |= entry.profile_args != reference.args;
            vec![BrowserRef {
                desktop_file: desktop_file.clone(),
                args: entry.profile_args.clone(),
            }]
        } else {
            vec![reference.clone()]
        };
        moved.extend(replacements);
    }

    // two old names can lead to one profile
    if changed {
        let mut seen: Vec<BrowserRef> = Vec::new();
        moved.retain(|r| {
            let new = !seen.contains(r);
            seen.push(r.clone());
            new
        });
        *order = moved;
    }
}

fn migrate_overrides(overrides: &mut Vec<BrowserOverride>, browsers: &[BrowserEntry]) {
    let mut moved: Vec<BrowserOverride> = Vec::new();

    for old in overrides.drain(..) {
        let args = old.profile_args.as_deref();
        if was_single(browsers, &old.desktop_file, args) {
            for entry in browsers.iter().filter(|b| b.desktop_file == old.desktop_file) {
                let new = BrowserOverride {
                    desktop_file: old.desktop_file.clone(),
                    profile_args: entry.profile_args.clone(),
                    display_name: old.display_name.clone().filter(|_| entry.default_profile),
                    hidden: old.hidden,
                };
                if new.hidden || new.display_name.is_some() {
                    add_override(&mut moved, new);
                }
            }
        } else if let Some(entry) = successor(browsers, &old.desktop_file, args) {
            let profile_args = entry.profile_args.clone();
            add_override(&mut moved, BrowserOverride { profile_args, ..old });
        } else {
            add_override(&mut moved, old);
        }
    }

    *overrides = moved;
}

/// Adds an override, folding it into one already there for the same profile.
fn add_override(overrides: &mut Vec<BrowserOverride>, new: BrowserOverride) {
    match overrides
        .iter_mut()
        .find(|o| o.desktop_file == new.desktop_file && o.profile_args == new.profile_args)
    {
        Some(there) => {
            there.hidden |= new.hidden;
            there.display_name = there.display_name.take().or(new.display_name);
        }
        None => overrides.push(new),
    }
}

/// Loads the config at `path` and finds the browsers, bringing old settings up
/// to date on the way: they follow a profile to the way it is now written, and
/// a custom browser that opens what a listed browser opens is folded into it.
/// One detection serves all of this, as it happens on every link.
///
/// The file is written only if something changed, and one that cannot be read
/// as a config is left exactly as it is.
pub fn load_and_detect(
    path: &Path,
    detect: impl FnOnce() -> Vec<BrowserEntry>,
) -> (Config, Vec<BrowserEntry>) {
    let browsers = detect();
    let config = match config::try_load_from(path) {
        Ok(mut config) => {
            let moved = migrate(&mut config, &browsers);
            let folded = crate::fold::fold(&mut config, &browsers);
            if (moved || folded)
                && let Err(e) = config::save_to(&config, path)
            {
                eprintln!("silo: failed to save config: {e}");
            }
            config
        }
        // reports why, and gives the defaults
        Err(_) => config::load_from(path),
    };
    (config, browsers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Rule;
    use tempfile::TempDir;

    const FF: &str = "org.mozilla.firefox.desktop";
    const ONE: &str = "--profile /f/aa.default-release";
    const TWO: &str = "--profile '/f/bb.Profile 1'";
    const THREE: &str = "--profile /f/zz.default";

    fn entry(desktop: &str, args: Option<&str>, old: &[&str], default: bool) -> BrowserEntry {
        BrowserEntry {
            desktop_file: desktop.into(),
            display_name: args.unwrap_or(desktop).into(),
            icon: String::new(),
            profile_args: args.map(Into::into),
            exec: String::new(),
            old_args: old.iter().map(|s| s.to_string()).collect(),
            default_profile: default,
            partial: false,
        }
    }

    fn detected() -> Vec<BrowserEntry> {
        vec![
            entry(FF, Some(ONE), &["-P default-release"], true),
            entry(FF, Some(TWO), &[], false),
            entry(FF, Some(THREE), &["-P default"], false),
            entry("brave.desktop", Some("--profile-directory=Default"), &[], false),
        ]
    }

    fn browser(desktop: &str, args: Option<&str>) -> BrowserRef {
        BrowserRef { desktop_file: desktop.into(), args: args.map(Into::into) }
    }

    fn rule(pattern: &str, desktop: &str, args: Option<&str>) -> Rule {
        Rule { pattern: pattern.into(), browser: Some(browser(desktop, args)) }
    }

    fn over(args: Option<&str>, name: Option<&str>, hidden: bool) -> BrowserOverride {
        BrowserOverride {
            desktop_file: FF.into(),
            profile_args: args.map(Into::into),
            display_name: name.map(Into::into),
            hidden,
        }
    }

    #[test]
    fn rules_and_fallback_follow_their_profile() {
        let mut config = Config {
            fallback_browser: Some(browser(FF, Some("-P default"))),
            rules: vec![
                rule("a.com", FF, Some("-P default-release")),
                rule("b.com", FF, None),
            ],
            ..Config::default()
        };

        assert!(migrate(&mut config, &detected()));

        assert_eq!(config.fallback_browser, Some(browser(FF, Some(THREE))));
        assert_eq!(config.rules[0], rule("a.com", FF, Some(ONE)));
        assert_eq!(config.rules[1], rule("b.com", FF, Some(ONE)));
    }

    #[test]
    fn settings_follow_a_profile_folder_that_has_moved() {
        let old = "--profile '/home/x/.mozilla/firefox/bb.Profile 1'";
        let mut config = Config {
            fallback_browser: Some(browser(FF, Some(&old))),
            rules: vec![rule("a.com", FF, Some(&old))],
            browser_order: vec![browser(FF, Some(&old))],
            browser_overrides: vec![over(Some(&old), Some("Work"), true)],
            ..Config::default()
        };

        assert!(migrate(&mut config, &detected()));

        assert_eq!(config.fallback_browser, Some(browser(FF, Some(TWO))));
        assert_eq!(config.rules[0], rule("a.com", FF, Some(TWO)));
        assert_eq!(config.browser_order, [browser(FF, Some(TWO))]);
        assert_eq!(config.browser_overrides, [over(Some(TWO), Some("Work"), true)]);
    }

    #[test]
    fn a_folder_that_has_not_moved_is_left_alone() {
        let dir = TempDir::new().unwrap();
        let there = dir.path().join("aa.default-release");
        std::fs::create_dir(&there).unwrap();
        let args = format!("--profile {}", there.display());
        let mut config = Config {
            rules: vec![rule("a.com", FF, Some(&args))],
            ..Config::default()
        };

        assert!(!migrate(&mut config, &detected()));

        assert_eq!(config.rules[0], rule("a.com", FF, Some(&args)));
    }

    #[test]
    fn a_folder_deleted_from_a_folder_that_is_there_has_not_moved() {
        let dir = TempDir::new().unwrap();
        let args = format!("--profile {}/aa.default-release", dir.path().display());
        let mut config = Config {
            rules: vec![rule("a.com", FF, Some(&args))],
            ..Config::default()
        };

        assert!(!migrate(&mut config, &detected()));

        assert_eq!(config.rules[0], rule("a.com", FF, Some(&args)));
    }

    #[test]
    fn two_profiles_with_one_folder_name_leave_the_old_reference_alone() {
        let mut browsers = detected();
        browsers.push(entry(FF, Some("--profile /g/aa.default-release"), &[], false));
        let old = "--profile /home/x/.mozilla/firefox/aa.default-release";
        let mut config = Config {
            rules: vec![rule("a.com", FF, Some(old))],
            ..Config::default()
        };

        assert!(!migrate(&mut config, &browsers));

        assert_eq!(config.rules[0], rule("a.com", FF, Some(old)));
    }

    #[test]
    fn a_moved_folder_is_not_matched_to_another_browser() {
        let old = "--profile /home/x/.mozilla/firefox/aa.default-release";
        let mut browsers = detected();
        browsers.retain(|b| b.desktop_file != FF);
        browsers.push(entry("floorp.desktop", Some(ONE), &[], false));
        let mut config = Config {
            rules: vec![rule("a.com", FF, Some(old))],
            ..Config::default()
        };

        assert!(!migrate(&mut config, &browsers));
    }

    #[test]
    fn fallback_with_no_args_takes_the_default_profile() {
        let mut config = Config {
            fallback_browser: Some(browser(FF, None)),
            ..Config::default()
        };

        assert!(migrate(&mut config, &detected()));

        assert_eq!(config.fallback_browser, Some(browser(FF, Some(ONE))));
    }

    #[test]
    fn order_keeps_each_profile_in_place() {
        let mut config = Config {
            browser_order: vec![
                browser(FF, Some("-P default")),
                browser("brave.desktop", Some("--profile-directory=Default")),
                browser(FF, Some("-P default-release")),
            ],
            ..Config::default()
        };

        assert!(migrate(&mut config, &detected()));

        assert_eq!(
            config.browser_order,
            [
                browser(FF, Some(THREE)),
                browser("brave.desktop", Some("--profile-directory=Default")),
                browser(FF, Some(ONE)),
            ]
        );
    }

    #[test]
    fn order_of_the_single_entry_becomes_all_its_profiles_there() {
        let brave = || browser("brave.desktop", Some("--profile-directory=Default"));
        let mut config = Config {
            browser_order: vec![browser(FF, None), brave()],
            ..Config::default()
        };

        assert!(migrate(&mut config, &detected()));

        assert_eq!(
            config.browser_order,
            [
                browser(FF, Some(ONE)),
                browser(FF, Some(TWO)),
                browser(FF, Some(THREE)),
                brave(),
            ]
        );
    }

    #[test]
    fn override_follows_its_profile() {
        let mut config = Config {
            browser_overrides: vec![over(Some("-P default-release"), Some("Mine"), true)],
            ..Config::default()
        };

        assert!(migrate(&mut config, &detected()));

        assert_eq!(config.browser_overrides, [over(Some(ONE), Some("Mine"), true)]);
    }

    #[test]
    fn hiding_the_single_entry_hides_every_profile() {
        let mut config = Config {
            browser_overrides: vec![over(None, None, true)],
            ..Config::default()
        };

        assert!(migrate(&mut config, &detected()));

        assert_eq!(
            config.browser_overrides,
            [
                over(Some(ONE), None, true),
                over(Some(TWO), None, true),
                over(Some(THREE), None, true),
            ]
        );
    }

    #[test]
    fn renaming_the_single_entry_renames_the_default_profile() {
        let mut config = Config {
            browser_overrides: vec![over(None, Some("My Fox"), false)],
            ..Config::default()
        };

        assert!(migrate(&mut config, &detected()));

        assert_eq!(config.browser_overrides, [over(Some(ONE), Some("My Fox"), false)]);
    }

    #[test]
    fn unrelated_settings_are_left_alone() {
        let mut config = Config {
            fallback_browser: Some(browser("custom:Helium", None)),
            rules: vec![
                rule("a.com", "brave.desktop", Some("--profile-directory=Default")),
                rule("b.com", "gone.desktop", Some("-P default-release")),
                rule("c.com", FF, Some("-P no-such-profile")),
                rule("d.com", "gone.desktop", None),
                Rule { pattern: "e.com".into(), browser: None },
            ],
            browser_order: vec![browser("gone.desktop", None), browser("gone.desktop", None)],
            ..Config::default()
        };
        let before = config.clone();

        assert!(!migrate(&mut config, &detected()));
        assert_eq!(config, before);
    }

    #[test]
    fn nothing_moves_for_a_browser_whose_profiles_could_not_all_be_read() {
        let mut browsers = vec![
            entry(FF, Some(ONE), &["-P default-release"], true),
            entry(FF, Some(THREE), &["-P default"], false),
        ];
        browsers.iter_mut().for_each(|b| b.partial = true);
        let mut config = Config {
            rules: vec![rule("a.com", FF, Some("-P default-release")), rule("b.com", FF, None)],
            browser_order: vec![browser(FF, None)],
            browser_overrides: vec![over(None, None, true)],
            ..Config::default()
        };
        let before = config.clone();

        assert!(!migrate(&mut config, &browsers));
        assert_eq!(config, before);
        assert!(crate::rule::find_stale_rules(&config.rules, &browsers).is_empty());
    }

    #[test]
    fn a_second_run_changes_nothing() {
        let mut config = Config {
            rules: vec![rule("a.com", FF, None)],
            browser_order: vec![browser(FF, None)],
            browser_overrides: vec![over(None, Some("My Fox"), true)],
            ..Config::default()
        };

        assert!(migrate(&mut config, &detected()));
        let once = config.clone();

        assert!(!migrate(&mut config, &detected()));
        assert_eq!(config, once);
    }

    #[test]
    fn the_file_is_rewritten_only_when_something_changed() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");

        // written by hand, so a rewrite would show
        let current = format!(
            r#"{{"fallback_browser":{{"desktop_file":"{FF}","args":"-P nobody"}},"previous_default_browser":null}}"#
        );
        std::fs::write(&path, &current).unwrap();
        load_and_detect(&path, detected);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), current);

        std::fs::write(&path, current.replace("-P nobody", "-P default")).unwrap();
        load_and_detect(&path, detected);
        assert_eq!(
            config::try_load_from(&path).unwrap().fallback_browser,
            Some(browser(FF, Some(THREE)))
        );
        assert!(!dir.path().join("config.json.tmp").exists());
    }

    #[test]
    fn a_broken_config_is_left_untouched() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        std::fs::write(&path, "{ half a conf").unwrap();

        load_and_detect(&path, detected);

        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ half a conf");
    }

    #[test]
    fn one_detection_serves_both_the_migration_and_the_caller() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        let old = Config {
            fallback_browser: Some(browser(FF, None)),
            ..Config::default()
        };
        config::save_to(&old, &path).unwrap();
        let mut looked = 0;

        let (config, browsers) = load_and_detect(&path, || {
            looked += 1;
            detected()
        });

        assert_eq!(looked, 1);
        assert_eq!(browsers.len(), detected().len());
        assert_eq!(config.fallback_browser, Some(browser(FF, Some(ONE))));
        assert_eq!(config::try_load_from(&path).unwrap(), config);
    }

    #[test]
    fn a_custom_browser_is_folded_with_the_migration_and_saved_once() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        let folder = dir.path().join("ff/bb.Profile 1");
        std::fs::create_dir_all(&folder).unwrap();
        let args = format!("--profile \"{}\"", folder.display());
        let mut profile = entry(FF, Some(&args), &[], false);
        profile.exec = "firefox %u".into();
        profile.display_name = "Firefox - Fox2".into();
        let detect = || vec![profile.clone()];

        let old = Config {
            custom_browsers: vec![config::CustomBrowser {
                name: "Work".into(),
                command: "firefox".into(),
                args: Some(args.clone()),
            }],
            rules: vec![rule("a.com", "custom:Work", Some(&args))],
            ..Config::default()
        };
        config::save_to(&old, &path).unwrap();

        let (config, _) = load_and_detect(&path, detect);

        assert!(config.custom_browsers.is_empty());
        assert_eq!(config.rules[0].browser, Some(browser(FF, Some(&args))));
        assert_eq!(config::try_load_from(&path).unwrap(), config);

        // nothing left to fold: the file is not written again
        let written = std::fs::metadata(&path).unwrap().modified().unwrap();
        let (again, _) = load_and_detect(&path, detect);
        assert_eq!(again, config);
        assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), written);
    }
}
