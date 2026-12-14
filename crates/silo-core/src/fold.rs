//! Folds a custom browser into the browser Silo already lists, when it runs
//! exactly what that one runs.

use crate::browser::BrowserEntry;
use crate::config::{BrowserOverride, BrowserRef, Config, CustomBrowser};
use crate::{launcher, migrate};
use std::path::{Path, PathBuf};

/// Replaces each custom browser that opens exactly what a listed browser
/// opens with that browser. Returns whether anything changed.
///
/// A custom browser is folded when it would start the same program with the
/// same arguments as one listed browser (see `same_launch`), and only that
/// one. The rules and fallback that named it name the listed browser, the
/// custom browser's name becomes the listed browser's chosen name unless it
/// has one or another browser shows that name, and the custom browser is
/// deleted. The listed browser is hidden only if the custom browser was hidden
/// too, and takes the earlier place in the picker order of those that were
/// shown, so it is in the picker if either was and where it could first be
/// clicked. Every order entry and setting for the custom browser goes.
pub fn fold(config: &mut Config, browsers: &[BrowserEntry]) -> bool {
    let before = config.clone();
    let path = launcher::path_folders();
    let mut index = 0;

    while index < config.custom_browsers.len() {
        let custom = config.custom_browsers[index].clone();
        let alone = config.custom_browsers.iter().filter(|c| c.name == custom.name).count() == 1;
        let Some(entry) = alone.then(|| listed_for(&custom, browsers, &path)).flatten() else {
            index += 1;
            continue;
        };

        let old = BrowserRef { desktop_file: format!("custom:{}", custom.name), args: custom.args.clone() };
        let new = BrowserRef { desktop_file: entry.desktop_file.clone(), args: entry.profile_args.clone() };
        let custom_hidden = config
            .browser_overrides
            .iter()
            .any(|o| o.hidden && o.desktop_file == old.desktop_file && o.profile_args == old.args);
        let listed_hidden = config
            .browser_overrides
            .iter()
            .any(|o| o.hidden && entry.answers_to(&o.desktop_file, o.profile_args.as_deref()));
        let saved = config
            .rules
            .iter_mut()
            .filter_map(|r| r.browser.as_mut())
            .chain(config.fallback_browser.as_mut());
        for reference in saved {
            if *reference == old {
                *reference = new.clone();
            }
        }

        config.custom_browsers.remove(index);
        let others: Vec<String> = shown_names(config, browsers)
            .into_iter()
            .filter(|(e, _)| !std::ptr::eq(*e, entry))
            .map(|(_, name)| name)
            .chain(config.custom_browsers.iter().map(|c| c.name.clone()))
            .collect();
        config
            .browser_overrides
            .retain(|o| !(o.desktop_file == old.desktop_file && o.profile_args == old.args));
        carry_order(config, &old, entry, &new, custom_hidden, listed_hidden);
        tidy_override(config, entry, &custom.name, &others, custom_hidden);
    }

    *config != before
}

/// The name Settings shows for the browser a custom browser would be folded
/// into, if there is one.
pub fn already_listed(config: &Config, browsers: &[BrowserEntry], custom: &CustomBrowser) -> Option<String> {
    let entry = listed_for(custom, browsers, &launcher::path_folders())?;
    shown_names(config, browsers)
        .into_iter()
        .find(|(e, _)| std::ptr::eq(*e, entry))
        .map(|(_, name)| name)
}

/// Each browser with the name Settings shows for it.
fn shown_names<'a>(config: &Config, browsers: &'a [BrowserEntry]) -> Vec<(&'a BrowserEntry, String)> {
    browsers
        .iter()
        .map(|entry| {
            let chosen = config
                .browser_overrides
                .iter()
                .find(|o| o.desktop_file == entry.desktop_file && o.profile_args == entry.profile_args)
                .and_then(|o| o.display_name.clone());
            (entry, chosen.unwrap_or_else(|| entry.display_name.clone()))
        })
        .collect()
}

/// Puts the listed browser in the place in the picker order that the custom
/// browser or the listed browser held, whichever was shown and earlier. If
/// both were hidden it keeps its own place, or the custom browser's if it has
/// none. Every order entry for the custom browser is removed.
fn carry_order(
    config: &mut Config,
    old: &BrowserRef,
    entry: &BrowserEntry,
    new: &BrowserRef,
    custom_hidden: bool,
    listed_hidden: bool,
) {
    let order = &mut config.browser_order;
    let at_custom = order.iter().position(|o| o == old);
    let at_listed = order.iter().position(|o| entry.answers_to(&o.desktop_file, o.args.as_deref()));
    // Some(true) is the custom browser's place, Some(false) the listed one's
    let place = match ((!custom_hidden).then_some(at_custom).flatten(), (!listed_hidden).then_some(at_listed).flatten()) {
        (Some(c), Some(l)) => Some((c < l, c.min(l))),
        (Some(c), None) => Some((true, c)),
        (None, Some(l)) => Some((false, l)),
        (None, None) if custom_hidden && listed_hidden => {
            at_listed.map(|l| (false, l)).or(at_custom.map(|c| (true, c)))
        }
        (None, None) => None,
    };
    if let Some((true, c)) = place {
        order[c] = new.clone();
        if let Some(l) = at_listed.filter(|l| *l != c) {
            order.remove(l);
        }
    }
    order.retain(|o| o != old);
}

/// Hides the listed browser only if the custom browser was hidden as well, and
/// gives it the custom browser's name if it has no chosen name and no other
/// browser shows it.
fn tidy_override(config: &mut Config, entry: &BrowserEntry, name: &str, others: &[String], custom_hidden: bool) {
    let at = config
        .browser_overrides
        .iter()
        .position(|o| o.desktop_file == entry.desktop_file && o.profile_args == entry.profile_args);
    let mut over = at.map(|i| config.browser_overrides[i].clone()).unwrap_or_else(|| BrowserOverride {
        desktop_file: entry.desktop_file.clone(),
        profile_args: entry.profile_args.clone(),
        display_name: None,
        hidden: false,
    });

    over.hidden = over.hidden && custom_hidden;
    if over.display_name.is_none() && name != entry.display_name && !others.iter().any(|n| n == name) {
        over.display_name = Some(name.to_string());
    }

    let keep = over.display_name.is_some() || over.hidden;
    match (at, keep) {
        (Some(i), true) => config.browser_overrides[i] = over,
        (Some(i), false) => {
            config.browser_overrides.remove(i);
        }
        (None, true) => config.browser_overrides.push(over),
        (None, false) => {}
    }
}

/// The one browser in `browsers` that `custom` opens exactly as it does.
fn listed_for<'a>(custom: &CustomBrowser, browsers: &'a [BrowserEntry], path: &[PathBuf]) -> Option<&'a BrowserEntry> {
    let own = crate::browser::custom_entries(&Config { custom_browsers: vec![custom.clone()], ..Config::default() }, &[])
        .pop()?;
    let words = launcher::words(&own, None).ok()?;
    let listed: Vec<(&BrowserEntry, Vec<String>)> = browsers
        .iter()
        .filter(|b| !b.partial)
        .filter_map(|b| Some((b, launcher::words(b, None).ok()?)))
        .collect();

    let exact: Vec<_> = listed
        .iter()
        .filter(|(_, theirs)| same_launch(&words, theirs, path, &|ours, theirs| same_folder(ours, theirs)))
        .collect();
    if let [(entry, _)] = exact[..] {
        return Some(entry);
    }
    if !exact.is_empty() {
        return None;
    }

    // The profile folder has moved, as when a browser's folder went from
    // ~/.mozilla/firefox to ~/.config/mozilla/firefox. A profile keeps its
    // folder name when it moves, so it is the one listed profile with that
    // name, once the old folder is certainly gone.
    let moved: Vec<_> = listed
        .iter()
        .filter(|(_, theirs)| {
            same_launch(&words, theirs, path, &|ours, theirs| {
                migrate::is_gone(Path::new(ours))
                    && Path::new(theirs).exists()
                    && Path::new(ours).file_name().is_some_and(|n| Some(n) == Path::new(theirs).file_name())
            })
        })
        .collect();
    match moved[..] {
        [(entry, _)] => Some(entry),
        [] => None,
        _ => {
            eprintln!(
                "silo: more than one browser matches the custom browser {}, so it stays as it is",
                custom.name
            );
            None
        }
    }
}

/// Whether the words of a custom browser start the same program with the same
/// arguments as the words of a listed one. The profile folder after
/// `--profile` (or `-profile`, which Firefox reads the same) is compared by
/// `folders`; every other word must be equal.
fn same_launch(
    ours: &[String],
    theirs: &[String],
    path: &[PathBuf],
    folders: &dyn Fn(&str, &str) -> bool,
) -> bool {
    if ours.len() != theirs.len() || ours.is_empty() || !same_program(&ours[0], &theirs[0], path) {
        return false;
    }
    let flag = |word: &str| word == "--profile" || word == "-profile";
    let mut at = 1;
    while at < ours.len() {
        if flag(&theirs[at]) && flag(&ours[at]) && at + 1 < ours.len() {
            if !folders(&ours[at + 1], &theirs[at + 1]) {
                return false;
            }
            at += 2;
        } else if ours[at] == theirs[at] {
            at += 1;
        } else {
            return false;
        }
    }
    true
}

/// Whether two program words are the same program: the same word, the same file once the
/// path is searched and links are followed, or a bare command word that is the
/// file name of the other, which stands for the system's program of that name.
pub(crate) fn same_program(ours: &str, theirs: &str, path: &[PathBuf]) -> bool {
    if ours == theirs {
        return true;
    }
    if let (Some(a), Some(b)) = (resolve(ours, path), resolve(theirs, path))
        && a == b
    {
        return true;
    }
    !ours.contains('/') && Path::new(theirs).file_name().is_some_and(|name| name == ours)
}

/// The icon of the browser in `found` that `custom` starts the same way, if
/// there is one. That is a browser whose program and fixed arguments, without
/// its profile and without a link, are the start of the custom browser's own
/// words; the one with the most words wins, and the first found on a tie. A
/// `flatpak run` command also takes the icon of a found browser that runs the
/// same Flatpak app. Anything else has no icon of its own to give.
pub fn icon_for(custom: &BrowserEntry, found: &[BrowserEntry], path: &[PathBuf]) -> Option<String> {
    let ours = launcher::words(custom, None).ok()?;
    let our_app = flatpak_app(&ours);
    let mut best: Option<(usize, &BrowserEntry)> = None;
    for entry in found.iter().filter(|e| !e.desktop_file.starts_with("custom:") && !e.icon.is_empty()) {
        let bare = BrowserEntry { profile_args: None, ..entry.clone() };
        let Ok(theirs) = launcher::words(&bare, None) else { continue };
        let leading = !theirs.is_empty()
            && theirs.len() <= ours.len()
            && same_program(&ours[0], &theirs[0], path)
            && ours[1..theirs.len()] == theirs[1..];
        let same_app = our_app.is_some() && our_app == flatpak_app(&theirs);
        // a leading match is worth its word count; the same Flatpak app is
        // worth one, so any leading match is better
        let score = if leading { theirs.len() + 1 } else if same_app { 1 } else { 0 };
        if score > 0 && best.is_none_or(|(top, _)| score > top) {
            best = Some((score, entry));
        }
    }
    best.map(|(_, entry)| entry.icon.clone())
}

/// The app id in `flatpak run [options] <app id> ...`: the first word that is
/// not an option and holds a dot, as every app id does, so the value of an
/// option written as `--branch stable` is not taken for it.
fn flatpak_app(words: &[String]) -> Option<&str> {
    let program = Path::new(words.first()?).file_name()?;
    if program != "flatpak" || words.get(1).map(String::as_str) != Some("run") {
        return None;
    }
    words[2..].iter().map(String::as_str).find(|w| !w.starts_with('-') && w.contains('.'))
}

/// The file a program word runs: a word with a `/` is a path, any other is
/// looked for in `path`, as a command is run.
fn resolve(word: &str, path: &[PathBuf]) -> Option<PathBuf> {
    launcher::find_on_path(word, path).and_then(|file| std::fs::canonicalize(file).ok())
}

/// Whether two folders are the same folder on disk. Both must be there.
fn same_folder(ours: &str, theirs: &str) -> bool {
    match (std::fs::canonicalize(ours), std::fs::canonicalize(theirs)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Rule;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use tempfile::TempDir;

    const FF: &str = "org.mozilla.firefox.desktop";

    struct World {
        dir: TempDir,
        program: PathBuf,
        fox2: PathBuf,
        orig: PathBuf,
    }

    fn world() -> World {
        let dir = TempDir::new().unwrap();
        let bin = dir.path().join("lib/firefox");
        std::fs::create_dir_all(&bin).unwrap();
        let program = bin.join("firefox");
        std::fs::write(&program, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let fox2 = dir.path().join("ff/bb.Profile 1");
        let orig = dir.path().join("ff/aa.default-release");
        std::fs::create_dir_all(&fox2).unwrap();
        std::fs::create_dir_all(&orig).unwrap();
        World { dir, program, fox2, orig }
    }

    fn quoted(path: &Path) -> String {
        format!("--profile {}", shlex::try_quote(&path.to_string_lossy()).unwrap())
    }

    fn found(desktop: &str, name: &str, exec: &str, args: Option<String>) -> BrowserEntry {
        BrowserEntry {
            desktop_file: desktop.into(),
            display_name: name.into(),
            icon: String::new(),
            profile_args: args,
            exec: exec.into(),
            old_args: Vec::new(),
            default_profile: false,
            partial: false,
        }
    }

    fn firefox(w: &World) -> Vec<BrowserEntry> {
        let exec = format!("{} %u", w.program.display());
        vec![
            found(FF, "Firefox - Original profile", &exec, Some(quoted(&w.orig))),
            found(FF, "Firefox - Fox2", &exec, Some(quoted(&w.fox2))),
            found("brave-browser.desktop", "Brave - Person 1", "brave-browser %U", Some("--profile-directory='Person 1'".into())),
        ]
    }

    fn custom(name: &str, command: &str, args: Option<String>) -> CustomBrowser {
        CustomBrowser { name: name.into(), command: command.into(), args }
    }

    fn rule(pattern: &str, desktop: &str, args: Option<String>) -> Rule {
        Rule { pattern: pattern.into(), browser: Some(BrowserRef { desktop_file: desktop.into(), args }) }
    }

    fn config_with(customs: Vec<CustomBrowser>) -> Config {
        Config { custom_browsers: customs, ..Config::default() }
    }

    fn fox2_ref(w: &World) -> BrowserRef {
        BrowserRef { desktop_file: FF.into(), args: Some(quoted(&w.fox2)) }
    }

    #[test]
    fn a_custom_browser_for_a_profile_is_folded_into_it() {
        let w = world();
        let args = quoted(&w.fox2);
        let mut config = config_with(vec![custom("Work", &w.program.to_string_lossy(), Some(args.clone()))]);
        config.rules = vec![
            rule("a.com", "custom:Work", Some(args.clone())),
            rule("b.com", "vivaldi.desktop", None),
            rule("c.com", "custom:Work", Some(args.clone())),
        ];
        config.fallback_browser = Some(BrowserRef { desktop_file: "custom:Work".into(), args: Some(args) });

        assert!(fold(&mut config, &firefox(&w)));

        assert!(config.custom_browsers.is_empty());
        assert_eq!(config.rules[0].browser, Some(fox2_ref(&w)));
        assert_eq!(config.rules[1].browser.as_ref().unwrap().desktop_file, "vivaldi.desktop");
        assert_eq!(config.rules[2].browser, Some(fox2_ref(&w)));
        assert_eq!(config.fallback_browser, Some(fox2_ref(&w)));
        assert_eq!(config.rules.iter().map(|r| r.pattern.as_str()).collect::<Vec<_>>(), ["a.com", "b.com", "c.com"]);
        // the custom browser's name goes onto the profile
        assert_eq!(config.browser_overrides.len(), 1);
        assert_eq!(config.browser_overrides[0].display_name.as_deref(), Some("Work"));
        assert!(!config.browser_overrides[0].hidden);
    }

    #[test]
    fn a_custom_browser_whose_path_has_a_space_folds_into_the_same_program() {
        let w = world();
        let spaced = w.dir.path().join("My Apps/firefox");
        std::fs::create_dir_all(spaced.parent().unwrap()).unwrap();
        std::fs::write(&spaced, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&spaced, std::fs::Permissions::from_mode(0o755)).unwrap();
        let args = quoted(&w.fox2);
        let listed_exec = format!("{} %u", shlex::try_quote(&spaced.to_string_lossy()).unwrap());
        let browsers = vec![found(FF, "Firefox - Fox2", &listed_exec, Some(args.clone()))];
        let mut config = config_with(vec![custom("Work", &spaced.to_string_lossy(), Some(args))]);

        assert!(fold(&mut config, &browsers));

        assert!(config.custom_browsers.is_empty());
    }

    fn hide(desktop: &str, args: Option<String>) -> BrowserOverride {
        BrowserOverride { desktop_file: desktop.into(), profile_args: args, display_name: None, hidden: true }
    }

    fn custom_ref(w: &World) -> BrowserRef {
        BrowserRef { desktop_file: "custom:Work".into(), args: Some(quoted(&w.fox2)) }
    }

    fn work_config(w: &World) -> Config {
        config_with(vec![custom("Work", &w.program.to_string_lossy(), Some(quoted(&w.fox2)))])
    }

    fn other_ref() -> BrowserRef {
        BrowserRef { desktop_file: "brave-browser.desktop".into(), args: None }
    }

    #[test]
    fn the_listed_browser_is_hidden_only_when_both_were() {
        let w = world();
        for (custom_hidden, listed_hidden) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut config = work_config(&w);
            if custom_hidden {
                config.browser_overrides.push(hide("custom:Work", Some(quoted(&w.fox2))));
            }
            if listed_hidden {
                config.browser_overrides.push(hide(FF, Some(quoted(&w.fox2))));
            }

            assert!(fold(&mut config, &firefox(&w)));

            let hidden = config.browser_overrides.iter().any(|o| o.hidden && o.desktop_file == FF);
            assert_eq!(hidden, custom_hidden && listed_hidden, "custom {custom_hidden}, listed {listed_hidden}");
            assert!(config.browser_overrides.iter().all(|o| o.desktop_file != "custom:Work"));
        }
    }

    #[test]
    fn the_folded_browser_takes_the_earlier_place_of_those_shown() {
        let w = world();
        let (c, l, o) = (custom_ref(&w), fox2_ref(&w), other_ref());
        type Case<'a> = (&'a str, Vec<BrowserRef>, bool, bool, Vec<BrowserRef>);
        let cases: Vec<Case> = vec![
            ("custom first and shown", vec![c.clone(), o.clone(), l.clone()], false, false, vec![l.clone(), o.clone()]),
            ("listed first and shown", vec![l.clone(), o.clone(), c.clone()], false, false, vec![l.clone(), o.clone()]),
            ("custom first but hidden", vec![c.clone(), o.clone(), l.clone()], true, false, vec![o.clone(), l.clone()]),
            ("only the custom has a place", vec![o.clone(), c.clone()], false, false, vec![o.clone(), l.clone()]),
            ("both hidden keeps the listed place", vec![c.clone(), o.clone(), l.clone()], true, true, vec![o.clone(), l.clone()]),
            ("both hidden, only the custom has a place", vec![o.clone(), c.clone()], true, true, vec![o.clone(), l.clone()]),
        ];
        for (what, order, custom_hidden, listed_hidden, expected) in cases {
            let mut config = work_config(&w);
            config.browser_order = order;
            if custom_hidden {
                config.browser_overrides.push(hide("custom:Work", Some(quoted(&w.fox2))));
            }
            if listed_hidden {
                config.browser_overrides.push(hide(FF, Some(quoted(&w.fox2))));
            }

            assert!(fold(&mut config, &firefox(&w)));

            assert_eq!(config.browser_order, expected, "{what}");
        }
    }

    #[test]
    fn folding_makes_no_place_for_a_browser_that_had_none() {
        let w = world();
        let (l, o) = (fox2_ref(&w), other_ref());
        for (what, order) in [("only the listed has a place", vec![o.clone(), l.clone()]), ("neither has a place", vec![o.clone()])] {
            let mut config = work_config(&w);
            config.browser_order = order.clone();

            assert!(fold(&mut config, &firefox(&w)));

            assert_eq!(config.browser_order, order, "{what}");
        }
    }

    #[test]
    fn every_entry_for_the_custom_browser_goes() {
        let w = world();
        let mut config = work_config(&w);
        config.browser_order = vec![custom_ref(&w), other_ref()];
        config.browser_overrides = vec![hide("custom:Work", Some(quoted(&w.fox2)))];

        assert!(fold(&mut config, &firefox(&w)));

        assert!(config.browser_order.iter().all(|o| !o.desktop_file.starts_with("custom:")));
        assert!(config.browser_overrides.iter().all(|o| !o.desktop_file.starts_with("custom:")));
    }

    #[test]
    fn a_custom_browser_that_is_not_folded_keeps_its_place_and_hidden_state() {
        let w = world();
        let mut config = config_with(vec![custom("Work", "/opt/other/browser", Some("--x".into()))]);
        let work = BrowserRef { desktop_file: "custom:Work".into(), args: Some("--x".into()) };
        config.browser_order = vec![other_ref(), work.clone()];
        config.browser_overrides = vec![hide("custom:Work", Some("--x".into()))];
        let before = config.clone();

        assert!(!fold(&mut config, &firefox(&w)));

        assert_eq!(config, before);
    }

    #[test]
    fn a_hidden_profile_stays_hidden_when_the_custom_browser_was_hidden_too() {
        let w = world();
        let mut config = work_config(&w);
        config.browser_overrides = vec![
            hide(FF, Some(quoted(&w.fox2))),
            hide("custom:Work", Some(quoted(&w.fox2))),
        ];

        assert!(fold(&mut config, &firefox(&w)));

        assert_eq!(config.browser_overrides.len(), 1);
        assert!(config.browser_overrides[0].hidden);
        assert_eq!(config.browser_overrides[0].display_name.as_deref(), Some("Work"));
    }

    #[test]
    fn a_hidden_profile_is_shown_again_when_the_custom_browser_was_shown() {
        let w = world();
        let mut config = work_config(&w);
        config.browser_overrides = vec![hide(FF, Some(quoted(&w.fox2)))];

        assert!(fold(&mut config, &firefox(&w)));

        assert_eq!(config.browser_overrides.len(), 1);
        assert!(!config.browser_overrides[0].hidden);
        assert_eq!(config.browser_overrides[0].display_name.as_deref(), Some("Work"));
    }

    #[test]
    fn a_name_the_profile_already_has_is_kept() {
        let w = world();
        let mut config = config_with(vec![custom("Work", &w.program.to_string_lossy(), Some(quoted(&w.fox2)))]);
        config.browser_overrides = vec![BrowserOverride {
            desktop_file: FF.into(),
            profile_args: Some(quoted(&w.fox2)),
            display_name: Some("Mine".into()),
            hidden: false,
        }];

        assert!(fold(&mut config, &firefox(&w)));
        assert_eq!(config.browser_overrides[0].display_name.as_deref(), Some("Mine"));
    }

    #[test]
    fn a_name_equal_to_the_one_shown_adds_no_override() {
        let w = world();
        let mut config = config_with(vec![custom("Firefox - Fox2", &w.program.to_string_lossy(), Some(quoted(&w.fox2)))]);
        assert!(fold(&mut config, &firefox(&w)));
        assert!(config.browser_overrides.is_empty());
        assert!(config.custom_browsers.is_empty());
    }

    #[test]
    fn a_name_another_entry_shows_is_not_taken_but_the_rules_still_move() {
        let w = world();
        let mut config = config_with(vec![custom("Firefox - Original profile", &w.program.to_string_lossy(), Some(quoted(&w.fox2)))]);
        config.rules = vec![rule("a.com", "custom:Firefox - Original profile", Some(quoted(&w.fox2)))];

        assert!(fold(&mut config, &firefox(&w)));

        assert!(config.browser_overrides.is_empty());
        assert_eq!(config.rules[0].browser, Some(fox2_ref(&w)));
    }

    #[test]
    fn the_flag_spellings_quotes_and_symlinked_folders_all_match() {
        let w = world();
        let link = w.dir.path().join("link");
        std::os::unix::fs::symlink(w.dir.path().join("ff"), &link).unwrap();
        let program = w.program.to_string_lossy().to_string();
        let folder = w.fox2.to_string_lossy().to_string();
        let through_link = link.join("bb.Profile 1").to_string_lossy().to_string();
        for args in [
            format!("--profile \"{folder}\""),
            format!("-profile '{folder}'"),
            format!("--profile \"{through_link}\""),
        ] {
            let mut config = config_with(vec![custom("Work", &program, Some(args.clone()))]);
            assert!(fold(&mut config, &firefox(&w)), "{args}");
            assert!(config.custom_browsers.is_empty(), "{args}");
        }
    }

    #[test]
    fn a_bare_command_is_the_system_program_the_desktop_entry_runs() {
        // as on Arch: the entry runs the program in the library folder and
        // `firefox` is the wrapper on the path
        let w = world();
        let mut config = config_with(vec![custom("Work", "firefox", Some(quoted(&w.fox2)))]);
        assert!(fold(&mut config, &firefox(&w)));
        assert!(config.custom_browsers.is_empty());

        // a path to another file of that name is a different program
        let other = w.dir.path().join("Apps/firefox");
        std::fs::create_dir_all(other.parent().unwrap()).unwrap();
        std::fs::write(&other, "#!/bin/sh\n").unwrap();
        let mut config = config_with(vec![custom("Nightly", &other.to_string_lossy(), Some(quoted(&w.fox2)))]);
        let before = config.clone();
        assert!(!fold(&mut config, &firefox(&w)));
        assert_eq!(config, before);
    }

    #[test]
    fn a_program_reached_by_another_path_to_the_same_file_matches() {
        let w = world();
        let link = w.dir.path().join("bin-firefox");
        std::os::unix::fs::symlink(&w.program, &link).unwrap();
        let mut config = config_with(vec![custom("Work", &link.to_string_lossy(), Some(quoted(&w.fox2)))]);
        assert!(fold(&mut config, &firefox(&w)));
    }

    #[test]
    fn a_home_folder_tilde_is_read_as_the_launcher_reads_it() {
        let home = dirs::home_dir().unwrap();
        let entry = found("qb.desktop", "qutebrowser", "/usr/bin/qutebrowser %u", Some(format!("--basedir {}/qb", home.display())));
        let mut config = config_with(vec![custom("Qute", "/usr/bin/qutebrowser", Some("--basedir ~/qb".into()))]);
        assert!(fold(&mut config, &[entry]));
    }

    #[test]
    fn a_browser_with_no_profiles_folds_into_the_one_listed() {
        let entry = found("org.qutebrowser.qutebrowser.desktop", "qutebrowser", "qutebrowser %u", None);
        let mut config = config_with(vec![custom("My qute", "qutebrowser", None)]);
        config.rules = vec![rule("a.com", "custom:My qute", None)];

        assert!(fold(&mut config, std::slice::from_ref(&entry)));

        assert!(config.custom_browsers.is_empty());
        let moved = config.rules[0].browser.as_ref().unwrap();
        assert_eq!(moved.desktop_file, "org.qutebrowser.qutebrowser.desktop");
        assert_eq!(moved.args, None);
        assert_eq!(config.browser_overrides[0].display_name.as_deref(), Some("My qute"));
    }

    #[test]
    fn chromium_folds_only_on_the_same_profile_directory_and_nothing_more() {
        let w = world();
        let mut config = config_with(vec![custom("P1", "brave-browser", Some("--profile-directory='Person 1'".into()))]);
        assert!(fold(&mut config, &firefox(&w)));
        assert_eq!(config.rules.len(), 0);

        for args in ["--profile-directory=Default", "--profile-directory='Person 1' --user-data-dir=/x"] {
            let mut config = config_with(vec![custom("P1", "brave-browser", Some(args.into()))]);
            let before = config.clone();
            assert!(!fold(&mut config, &firefox(&w)), "{args}");
            assert_eq!(config, before, "{args}");
        }
    }

    #[test]
    fn anything_that_differs_leaves_the_custom_browser_exactly_as_it_is() {
        let w = world();
        let program = w.program.to_string_lossy().to_string();
        let missing = w.dir.path().join("ff/none");
        let cases: Vec<(String, Option<String>)> = vec![
            ("/usr/bin/other-browser".into(), Some(quoted(&w.fox2))),
            (program.clone(), Some(format!("{} --new-window", quoted(&w.fox2)))),
            (program.clone(), Some(format!("--profile={}", w.fox2.display()))),
            (program.clone(), Some(quoted(&missing))),
            (program.clone(), Some("-P Fox2".into())),
            (program.clone(), None),
            ("flatpak".into(), Some(format!("run org.mozilla.firefox {}", quoted(&w.fox2)))),
            (program.clone(), Some("--profile ~/no/such/folder".into())),
        ];
        for (command, args) in cases {
            let mut config = config_with(vec![custom("X", &command, args.clone())]);
            config.rules = vec![rule("a.com", "custom:X", args.clone())];
            let before = config.clone();
            assert!(!fold(&mut config, &firefox(&w)), "{command} {args:?}");
            assert_eq!(config, before, "{command} {args:?}");
        }
    }

    #[test]
    fn a_partial_entry_is_never_folded_onto() {
        let w = world();
        let mut browsers = firefox(&w);
        browsers[1].partial = true;
        let mut config = config_with(vec![custom("Work", &w.program.to_string_lossy(), Some(quoted(&w.fox2)))]);
        let before = config.clone();
        assert!(!fold(&mut config, &browsers));
        assert_eq!(config, before);
    }

    #[test]
    fn two_entries_that_would_both_match_leave_it_alone() {
        let w = world();
        let mut browsers = firefox(&w);
        browsers.push(browsers[1].clone());
        let mut config = config_with(vec![custom("Work", &w.program.to_string_lossy(), Some(quoted(&w.fox2)))]);
        let before = config.clone();
        assert!(!fold(&mut config, &browsers));
        assert_eq!(config, before);
    }

    #[test]
    fn two_custom_browsers_for_one_profile_both_go_and_the_first_names_it() {
        let w = world();
        let program = w.program.to_string_lossy().to_string();
        let mut config = config_with(vec![
            custom("First", &program, Some(quoted(&w.fox2))),
            custom("Second", "firefox", Some(format!("-profile '{}'", w.fox2.display()))),
        ]);
        config.rules = vec![
            rule("a.com", "custom:First", Some(quoted(&w.fox2))),
            rule("b.com", "custom:Second", Some(format!("-profile '{}'", w.fox2.display()))),
        ];

        assert!(fold(&mut config, &firefox(&w)));

        assert!(config.custom_browsers.is_empty());
        assert_eq!(config.rules[0].browser, Some(fox2_ref(&w)));
        assert_eq!(config.rules[1].browser, Some(fox2_ref(&w)));
        assert_eq!(config.browser_overrides.len(), 1);
        assert_eq!(config.browser_overrides[0].display_name.as_deref(), Some("First"));
    }

    #[test]
    fn two_custom_browsers_with_one_name_are_left_alone() {
        let w = world();
        let program = w.program.to_string_lossy().to_string();
        let mut config = config_with(vec![
            custom("Same", &program, Some(quoted(&w.fox2))),
            custom("Same", &program, Some(quoted(&w.orig))),
        ]);
        let before = config.clone();
        assert!(!fold(&mut config, &firefox(&w)));
        assert_eq!(config, before);
    }

    #[test]
    fn a_rule_naming_the_custom_browser_with_other_arguments_stays() {
        let w = world();
        let mut config = config_with(vec![custom("Work", &w.program.to_string_lossy(), Some(quoted(&w.fox2)))]);
        config.rules = vec![rule("a.com", "custom:Work", Some("--other".into()))];
        let rules = config.rules.clone();
        assert!(fold(&mut config, &firefox(&w)));
        assert_eq!(config.rules, rules);
    }

    #[test]
    fn a_folder_that_has_moved_folds_only_when_it_is_certainly_gone() {
        let w = world();
        let program = w.program.to_string_lossy().to_string();
        // the old folder and its parent are gone; one listed profile has the name
        let old = w.dir.path().join("old-mozilla/firefox/bb.Profile 1");
        let mut config = config_with(vec![custom("Work", &program, Some(quoted(&old)))]);
        config.rules = vec![rule("a.com", "custom:Work", Some(quoted(&old)))];
        assert!(fold(&mut config, &firefox(&w)));
        assert!(config.custom_browsers.is_empty());
        assert_eq!(config.rules[0].browser, Some(fox2_ref(&w)));

        // the old parent is still there: the folder is missing, not gone
        std::fs::create_dir_all(w.dir.path().join("old-mozilla/firefox")).unwrap();
        let mut config = config_with(vec![custom("Work", &program, Some(quoted(&old)))]);
        let before = config.clone();
        assert!(!fold(&mut config, &firefox(&w)));
        assert_eq!(config, before);

        // two listed profiles with that folder name
        let gone = w.dir.path().join("gone-parent/x/bb.Profile 1");
        let mut browsers = firefox(&w);
        let twin = w.dir.path().join("ff2/bb.Profile 1");
        std::fs::create_dir_all(&twin).unwrap();
        let exec = format!("{} %u", w.program.display());
        browsers.push(found(FF, "Firefox - Twin", &exec, Some(quoted(&twin))));
        let mut config = config_with(vec![custom("Work", &program, Some(quoted(&gone)))]);
        let before = config.clone();
        assert!(!fold(&mut config, &browsers));
        assert_eq!(config, before);
    }

    #[test]
    fn folding_twice_changes_nothing_the_second_time() {
        let w = world();
        let mut config = config_with(vec![custom("Work", &w.program.to_string_lossy(), Some(quoted(&w.fox2)))]);
        assert!(fold(&mut config, &firefox(&w)));
        let after = config.clone();
        assert!(!fold(&mut config, &firefox(&w)));
        assert_eq!(config, after);
    }

    #[test]
    fn the_dialog_is_told_the_name_of_the_browser_it_would_fold_into() {
        let w = world();
        let browsers = firefox(&w);
        let config = Config {
            browser_overrides: vec![BrowserOverride {
                desktop_file: FF.into(),
                profile_args: Some(quoted(&w.fox2)),
                display_name: Some("Fox two".into()),
                hidden: true,
            }],
            ..Config::default()
        };
        let same = custom("New", "firefox", Some(quoted(&w.fox2)));
        assert_eq!(already_listed(&config, &browsers, &same).as_deref(), Some("Fox two"));
        let other = custom("New", "firefox", Some("--profile /nowhere".into()));
        assert_eq!(already_listed(&config, &browsers, &other), None);
    }

    fn with_icon(mut entry: BrowserEntry, icon: &str) -> BrowserEntry {
        entry.icon = icon.into();
        entry
    }

    fn own(command: &str, args: Option<&str>) -> BrowserEntry {
        crate::browser::custom_entries(
            &config_with(vec![custom("Mine", command, args.map(String::from))]),
            &[],
        )
        .pop()
        .unwrap()
    }

    fn icon_of(command: &str, args: Option<&str>, found: &[BrowserEntry]) -> Option<String> {
        icon_for(&own(command, args), found, &launcher::path_folders())
    }

    #[test]
    fn a_custom_browser_for_a_found_program_takes_its_icon() {
        let w = world();
        let link = w.dir.path().join("link-to-firefox");
        std::os::unix::fs::symlink(&w.program, &link).unwrap();
        let found: Vec<_> = firefox(&w).into_iter().map(|e| with_icon(e, "firefox-icon")).collect();
        assert_eq!(
            icon_of(&link.to_string_lossy(), Some("--new-window"), &found).as_deref(),
            Some("firefox-icon")
        );
        let entry = crate::browser::custom_entries(
            &config_with(vec![custom("Mine", &link.to_string_lossy(), None)]),
            &found,
        );
        assert_eq!(entry[0].icon, "firefox-icon");
    }

    #[test]
    fn a_bare_command_takes_the_icon_of_the_program_it_names() {
        let w = world();
        let found = vec![with_icon(found(FF, "Firefox", &format!("{} %u", w.program.display()), None), "firefox-icon")];
        assert_eq!(icon_of("firefox", Some("--new-window"), &found).as_deref(), Some("firefox-icon"));
    }

    #[test]
    fn the_longest_match_wins_and_a_tie_goes_to_the_first_found() {
        let w = world();
        let program = w.program.display().to_string();
        let found = vec![
            with_icon(found("a.desktop", "A", &program, None), "plain"),
            with_icon(found("b.desktop", "B", &format!("{program} --private-window %u"), None), "private"),
            with_icon(found("c.desktop", "C", &format!("{program} --private-window %u"), None), "private-too"),
        ];
        assert_eq!(icon_of(&program, Some("--private-window"), &found).as_deref(), Some("private"));
        assert_eq!(icon_of(&program, Some("--other"), &found).as_deref(), Some("plain"));
    }

    #[test]
    fn a_flatpak_custom_takes_the_icon_of_the_same_app_id_only() {
        let found = vec![
            with_icon(
                found("org.chromium.Chromium.desktop", "Chromium", "/usr/bin/flatpak run --branch=stable --arch=x86_64 --command=chromium org.chromium.Chromium @@u %U @@", None),
                "chromium-icon",
            ),
            with_icon(
                found("org.mozilla.firefox.desktop", "Firefox", "/usr/bin/flatpak run --branch=stable --arch=x86_64 --command=firefox org.mozilla.firefox @@u %u @@", None),
                "firefox-icon",
            ),
        ];
        assert_eq!(icon_of("flatpak run org.mozilla.firefox", None, &found).as_deref(), Some("firefox-icon"));
        assert_eq!(icon_of("flatpak run --user org.chromium.Chromium", None, &found).as_deref(), Some("chromium-icon"));
        assert_eq!(
            icon_of("flatpak run --branch stable --command firefox org.mozilla.firefox", None, &found).as_deref(),
            Some("firefox-icon")
        );
    }

    #[test]
    fn flatpak_with_another_app_id_stays_generic() {
        let found = vec![with_icon(
            found("org.mozilla.firefox.desktop", "Firefox", "/usr/bin/flatpak run --branch=stable org.mozilla.firefox @@u %u @@", None),
            "firefox-icon",
        )];
        assert_eq!(icon_of("flatpak run org.example.Other", None, &found), None);
        assert_eq!(own("flatpak run org.example.Other", None).icon, "application-x-executable");
    }

    #[test]
    fn only_a_program_that_is_listed_takes_a_listed_icon() {
        let w = world();
        let listed: Vec<_> = firefox(&w).into_iter().map(|e| with_icon(e, "firefox-icon")).collect();
        let program = w.program.to_string_lossy().into_owned();
        assert_eq!(icon_of(&program, None, &listed).as_deref(), Some("firefox-icon"));
        assert_eq!(icon_of("/opt/unknown/browser", None, &listed), None);
        assert_eq!(own("/opt/unknown/browser", None).icon, "application-x-executable");
    }
}
