//! Browsers added by hand: changing one, and what has to follow it.

use crate::config::{BrowserRef, Config, CustomBrowser};

/// What saved settings call a custom browser.
pub fn reference(custom: &CustomBrowser) -> BrowserRef {
    BrowserRef { desktop_file: format!("custom:{}", custom.name), args: custom.args.clone() }
}

/// Whether another custom browser already has `name`. `editing` is the one
/// being edited, which does not count against itself.
pub fn name_taken(config: &Config, name: &str, editing: Option<&CustomBrowser>) -> bool {
    config.custom_browsers.iter().any(|c| c.name == name && Some(c) != editing)
}

/// Replaces `old` with `new` where it stands in the list. Every rule, the
/// fallback, the saved order and the chosen name or hidden setting that named
/// `old` name `new` instead. Returns false, and changes nothing, if `old` is
/// not in the list or another custom browser has the name `new` has.
pub fn edit(config: &mut Config, old: &CustomBrowser, new: CustomBrowser) -> bool {
    let Some(at) = config.custom_browsers.iter().position(|c| c == old) else {
        return false;
    };
    if name_taken(config, &new.name, Some(old)) {
        return false;
    }

    let (was, now) = (reference(old), reference(&new));
    let saved = config
        .rules
        .iter_mut()
        .filter_map(|r| r.browser.as_mut())
        .chain(config.fallback_browser.as_mut())
        .chain(config.browser_order.iter_mut());
    for reference in saved {
        if *reference == was {
            *reference = now.clone();
        }
    }
    for over in &mut config.browser_overrides {
        if over.desktop_file == was.desktop_file && over.profile_args == was.args {
            over.desktop_file = now.desktop_file.clone();
            over.profile_args = now.args.clone();
        }
    }

    config.custom_browsers[at] = new;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{BrowserOverride, Rule};

    fn custom(name: &str, command: &str, args: Option<&str>) -> CustomBrowser {
        CustomBrowser { name: name.into(), command: command.into(), args: args.map(Into::into) }
    }

    fn rule(pattern: &str, browser: &CustomBrowser) -> Rule {
        Rule { pattern: pattern.into(), browser: Some(reference(browser)) }
    }

    #[test]
    fn an_edit_is_carried_to_everything_that_named_the_browser() {
        let work = custom("Work", "/opt/b/browser", Some("--profile a"));
        let other = custom("Other", "/opt/o", None);
        let mut config = Config {
            custom_browsers: vec![other.clone(), work.clone()],
            rules: vec![rule("a.com", &work), rule("b.com", &other), rule("c.com", &work)],
            fallback_browser: Some(reference(&work)),
            browser_order: vec![reference(&other), reference(&work)],
            browser_overrides: vec![BrowserOverride {
                desktop_file: "custom:Work".into(),
                profile_args: Some("--profile a".into()),
                display_name: None,
                hidden: true,
            }],
            ..Config::default()
        };

        let renamed = custom("Job", "/opt/b/browser2", Some("--profile b"));
        assert!(edit(&mut config, &work, renamed.clone()));

        assert_eq!(config.custom_browsers, [other.clone(), renamed.clone()]);
        assert_eq!(config.rules[0].browser, Some(reference(&renamed)));
        assert_eq!(config.rules[1].browser, Some(reference(&other)));
        assert_eq!(config.rules[2].browser, Some(reference(&renamed)));
        assert_eq!(config.fallback_browser, Some(reference(&renamed)));
        assert_eq!(config.browser_order, [reference(&other), reference(&renamed)]);
        assert_eq!(config.browser_overrides[0].desktop_file, "custom:Job");
        assert_eq!(config.browser_overrides[0].profile_args.as_deref(), Some("--profile b"));
        assert!(config.browser_overrides[0].hidden);
    }

    #[test]
    fn a_rule_naming_the_name_with_other_arguments_is_left_alone() {
        let work = custom("Work", "/opt/b", Some("--a"));
        let stale = BrowserRef { desktop_file: "custom:Work".into(), args: Some("--z".into()) };
        let mut config = Config {
            custom_browsers: vec![work.clone()],
            rules: vec![Rule { pattern: "a.com".into(), browser: Some(stale.clone()) }],
            ..Config::default()
        };
        assert!(edit(&mut config, &work, custom("Job", "/opt/b", Some("--a"))));
        assert_eq!(config.rules[0].browser, Some(stale));
    }

    #[test]
    fn a_name_another_custom_browser_has_is_refused_and_nothing_changes() {
        let work = custom("Work", "/opt/b", None);
        let home = custom("Home", "/opt/h", None);
        let mut config = Config {
            custom_browsers: vec![work.clone(), home.clone()],
            rules: vec![rule("a.com", &work)],
            ..Config::default()
        };
        let before = config.clone();
        assert!(!edit(&mut config, &work, custom("Home", "/opt/b", None)));
        assert_eq!(config, before);
        assert!(name_taken(&config, "Home", Some(&work)));
        assert!(!name_taken(&config, "Work", Some(&work)));
        assert!(name_taken(&config, "Work", None));
    }

    #[test]
    fn keeping_the_name_is_not_a_clash() {
        let work = custom("Work", "/opt/b", None);
        let mut config = Config { custom_browsers: vec![work.clone()], ..Config::default() };
        assert!(edit(&mut config, &work, custom("Work", "/opt/c", Some("--x"))));
        assert_eq!(config.custom_browsers[0].command, "/opt/c");
    }

    #[test]
    fn a_browser_that_is_not_there_is_not_edited() {
        let mut config = Config::default();
        assert!(!edit(&mut config, &custom("Work", "/opt/b", None), custom("Job", "/opt/b", None)));
        assert!(config.custom_browsers.is_empty());
    }

    #[test]
    fn an_edited_browser_keeps_its_place_and_hidden_state() {
        let work = custom("Work", "/opt/b/browser", Some("--profile a"));
        let found = |name: &str| crate::browser::BrowserEntry {
            desktop_file: format!("{name}.desktop"),
            display_name: name.into(),
            icon: String::new(),
            profile_args: None,
            exec: name.into(),
            old_args: Vec::new(),
            default_profile: false,
            partial: false,
        };
        let mut config = Config {
            custom_browsers: vec![work.clone()],
            browser_order: vec![reference(&work), BrowserRef { desktop_file: "brave.desktop".into(), args: None }],
            ..Config::default()
        };
        let shown = |config: &Config| {
            crate::browser::with_config(vec![found("brave")], config)
                .into_iter()
                .map(|e| e.display_name)
                .collect::<Vec<_>>()
        };
        assert_eq!(shown(&config), ["Work", "brave"]);

        assert!(edit(&mut config, &work, custom("Job", "/opt/b/browser2", Some("--profile b"))));
        assert_eq!(shown(&config), ["Job", "brave"]);

        config.browser_overrides = vec![BrowserOverride {
            desktop_file: "custom:Job".into(),
            profile_args: Some("--profile b".into()),
            display_name: None,
            hidden: true,
        }];
        let job = custom("Job", "/opt/b/browser2", Some("--profile b"));
        assert!(edit(&mut config, &job, custom("Boss", "/opt/b/browser3", Some("--profile c"))));
        assert_eq!(shown(&config), ["brave"]);
        assert_eq!(config.browser_overrides[0].desktop_file, "custom:Boss");
        assert!(config.browser_overrides[0].hidden);
    }
}
