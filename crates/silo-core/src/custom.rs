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

/// Whether a different custom browser is saved with the same name and
/// arguments, so that whatever names `custom` names it too.
fn another_is_saved_as(config: &Config, custom: &CustomBrowser) -> bool {
    let named = reference(custom);
    let mut seen = false;
    for c in &config.custom_browsers {
        if c == custom && !seen {
            seen = true;
        } else if reference(c) == named {
            return true;
        }
    }
    false
}

/// How many rules open `custom`, and whether the browser for links no rule
/// matches is `custom`. The saved order and the hidden setting are not uses:
/// they go with the browser.
pub fn uses(config: &Config, custom: &CustomBrowser) -> (usize, bool) {
    let named = reference(custom);
    if another_is_saved_as(config, custom) {
        return (0, false);
    }
    let rules = config.rules.iter().filter(|r| r.browser.as_ref() == Some(&named)).count();
    let fallback = !config.always_ask && config.fallback_browser.as_ref() == Some(&named);
    (rules, fallback)
}

/// Deletes `custom`, which must be in the list exactly as given, with its place
/// in the saved order and its chosen name or hidden setting. Each rule and the
/// fallback that opened it open `instead`, or with `None` show the picker: a
/// rule with no browser, and the fallback `Show the picker`. A fallback that
/// names it while the picker is chosen is cleared. Returns false, and changes
/// nothing, if `custom` is not in the list.
pub fn delete(config: &mut Config, custom: &CustomBrowser, instead: Option<BrowserRef>) -> bool {
    let Some(at) = config.custom_browsers.iter().position(|c| c == custom) else {
        return false;
    };
    let named = reference(custom);
    // a rule or setting that names it names the other one too, so they stay
    let also_there = another_is_saved_as(config, custom);
    config.custom_browsers.remove(at);

    if also_there {
        return true;
    }
    for rule in &mut config.rules {
        if rule.browser.as_ref() == Some(&named) {
            rule.browser = instead.clone();
        }
    }
    if config.fallback_browser.as_ref() == Some(&named) {
        if config.always_ask {
            config.fallback_browser = None;
        } else {
            config.always_ask = instead.is_none();
            config.fallback_browser = instead;
        }
    }
    config.browser_order.retain(|o| *o != named);
    config.browser_overrides.retain(|o| !(o.desktop_file == named.desktop_file && o.profile_args == named.args));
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

    fn chosen() -> BrowserRef {
        BrowserRef { desktop_file: "firefox.desktop".into(), args: None }
    }

    fn used() -> (Config, CustomBrowser) {
        let work = custom("Work", "/opt/b/browser", Some("--profile a"));
        let other = custom("Work", "/opt/b/browser", Some("--profile b"));
        let config = Config {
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
        (config, work)
    }

    #[test]
    fn uses_counts_rules_and_a_fallback_in_use() {
        let (mut config, work) = used();
        assert_eq!(uses(&config, &work), (2, true));
        // a fallback under "always ask" is not in use
        config.always_ask = true;
        assert_eq!(uses(&config, &work), (2, false));
        // other arguments are another browser
        let elsewhere = custom("Work", "/opt/b/browser", Some("--profile z"));
        assert_eq!(uses(&config, &elsewhere), (0, false));
    }

    #[test]
    fn deleting_points_its_rules_and_the_fallback_at_the_chosen_browser() {
        let (mut config, work) = used();
        assert!(delete(&mut config, &work, Some(chosen())));
        assert_eq!(config.rules[0].browser, Some(chosen()));
        assert_eq!(config.rules[2].browser, Some(chosen()));
        assert_eq!(config.fallback_browser, Some(chosen()));
        assert!(!config.always_ask);
    }

    #[test]
    fn deleting_with_the_picker_turns_its_rules_into_picker_rules_and_the_fallback_into_the_picker() {
        let (mut config, work) = used();
        assert!(delete(&mut config, &work, None));
        assert_eq!(config.rules[0].browser, None);
        assert_eq!(config.rules[2].browser, None);
        assert_eq!(config.rules.iter().map(|r| r.pattern.as_str()).collect::<Vec<_>>(), ["a.com", "b.com", "c.com"]);
        assert!(config.always_ask);
        assert_eq!(config.fallback_browser, None);
    }

    #[test]
    fn deleting_removes_its_place_and_hidden_state() {
        let (mut config, work) = used();
        assert!(delete(&mut config, &work, None));
        assert!(config.browser_overrides.is_empty());
        assert_eq!(config.browser_order.len(), 1);
        assert_eq!(config.browser_order[0].args.as_deref(), Some("--profile b"));
    }

    #[test]
    fn deleting_matches_the_whole_saved_browser() {
        let (mut config, work) = used();
        assert!(delete(&mut config, &work, None));
        assert_eq!(config.custom_browsers.len(), 1);
        assert_eq!(config.custom_browsers[0].args.as_deref(), Some("--profile b"));
    }

    #[test]
    fn a_browser_that_is_not_there_is_not_deleted() {
        let (mut config, _) = used();
        let before = config.clone();
        let absent = custom("Gone", "/x", None);
        assert!(!delete(&mut config, &absent, None));
        assert_eq!(config, before);
    }

    #[test]
    fn other_rules_and_browsers_are_left_alone() {
        let (mut config, work) = used();
        assert!(delete(&mut config, &work, Some(chosen())));
        assert_eq!(config.rules[1].browser.as_ref().unwrap().args.as_deref(), Some("--profile b"));
        assert_eq!(config.rules.len(), 3);
    }

    #[test]
    fn a_fallback_that_names_it_under_always_ask_is_cleared() {
        let (mut config, work) = used();
        config.always_ask = true;
        assert!(delete(&mut config, &work, Some(chosen())));
        assert_eq!(config.fallback_browser, None);
        assert!(config.always_ask);
    }

    #[test]
    fn deleting_one_of_two_browsers_saved_the_same_way_leaves_what_names_them() {
        let work = custom("Work", "/opt/one", Some("--profile a"));
        let twin = custom("Work", "/opt/two", Some("--profile a"));
        let mut config = Config {
            custom_browsers: vec![work.clone(), twin.clone()],
            rules: vec![rule("a.com", &work)],
            fallback_browser: Some(reference(&work)),
            browser_order: vec![reference(&work)],
            ..Config::default()
        };
        assert_eq!(uses(&config, &work), (0, false));
        let before = config.clone();

        assert!(delete(&mut config, &work, None));

        assert_eq!(config.custom_browsers, vec![twin]);
        assert_eq!(config.rules, before.rules);
        assert_eq!(config.fallback_browser, before.fallback_browser);
        assert_eq!(config.browser_order, before.browser_order);
    }
}
