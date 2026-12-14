use crate::config::{BrowserRef, Config, Rule};
use crate::browser::BrowserEntry;

/// Finds the first rule whose pattern matches the given domain and path.
pub fn find_matching_rule<'a>(rules: &'a [Rule], domain: &str, path: &str) -> Option<&'a Rule> {
    rules.iter().find(|r| url_matches(domain, path, &r.pattern))
}

/// Returns true if the domain and path match a rule pattern.
///
/// Pattern syntax:
///   "github.com"          - exact domain (also matches www.github.com)
///   "*.google.com"        - any subdomain of google.com
///   "github.com/gist"     - domain + path prefix (/gist, /gist/abc, etc.)
///   "github.com/gist/*"   - domain + path wildcard (explicit)
///   "*.corp.com/internal"  - subdomain wildcard + path prefix
///   "ext:html"            - file extension (matches file:// URLs)
pub fn url_matches(domain: &str, path: &str, pattern: &str) -> bool {
    if pattern.is_empty() {
        return false;
    }

    let pattern = pattern.to_lowercase();
    let domain = domain.to_lowercase();
    let path = path.to_lowercase();

    if let Some(ext) = pattern.strip_prefix("ext:") {
        let suffix = format!(".{ext}");
        return path.ends_with(&suffix);
    }

    match pattern.find('/') {
        None => {
            // Domain-only pattern
            domain_matches(&pattern, &domain)
        }
        Some(idx) => {
            let domain_part = &pattern[..idx];
            let path_part = &pattern[idx..]; // includes the leading /

            domain_matches(domain_part, &domain) && path_matches(&path, path_part)
        }
    }
}

/// Matches a domain against a pattern. Supports exact, www prefix and
/// wildcard subdomains.
fn domain_matches(pattern: &str, domain: &str) -> bool {
    if let Some(suffix) = pattern.strip_prefix("*.") {
        domain.ends_with(&format!(".{suffix}"))
    } else {
        domain == pattern || domain == format!("www.{pattern}")
    }
}

/// Matches a URL path against a path pattern.
/// Without wildcards, acts as a prefix match.
/// With a trailing /*, requires at least one segment after the prefix.
fn path_matches(url_path: &str, pattern: &str) -> bool {
    if let Some(prefix) = pattern.strip_suffix("/*") {
        // Wildcard: must match prefix and have something after it
        if let Some(rest) = url_path.strip_prefix(prefix) {
            rest.starts_with('/')
        } else {
            false
        }
    } else {
        // Prefix match on path boundary: exact or followed by /
        url_path == pattern
            || url_path.starts_with(&format!("{pattern}/"))
    }
}

/// Returns rules whose browser points to a desktop file + args combination
/// not present in the detected browsers list. Exception rules (browser: None)
/// are never stale.
pub fn find_stale_rules<'a>(rules: &'a [Rule], browsers: &[BrowserEntry]) -> Vec<&'a Rule> {
    rules
        .iter()
        .filter(|r| {
            if let Some(ref browser) = r.browser {
                !browsers
                    .iter()
                    .any(|b| b.answers_to(&browser.desktop_file, browser.args.as_deref()))
                    && unlisted_profile(browsers, browser).is_none()
            } else {
                false // exception rules are never stale
            }
        })
        .collect()
}

/// Where a link goes without asking: the browser of the rule it matches, or
/// the fallback. `detected` is every browser found, hidden ones included, as
/// hiding one only takes it out of the picker.
pub fn destination(
    config: &Config,
    detected: &[BrowserEntry],
    domain: &str,
    path: &str,
) -> Option<BrowserEntry> {
    let all = crate::browser::with_names_and_custom(detected.to_vec(), config);
    let find = |wanted: &BrowserRef| {
        all.iter()
            .find(|b| b.answers_to(&wanted.desktop_file, wanted.args.as_deref()))
            .cloned()
            .or_else(|| unlisted_profile(&all, wanted))
    };

    // suspended means the picker for everything, the fallback included
    if config.rules_suspended {
        return None;
    }

    if let Some(rule) = find_matching_rule(&config.rules, domain, path) {
        // a rule with no browser asks for the picker
        let browser = rule.browser.as_ref()?;
        if let Some(entry) = find(browser) {
            return Some(entry);
        }
    }

    if config.always_ask {
        return None;
    }
    config.fallback_browser.as_ref().and_then(find)
}

/// The profile a saved reference names, when its browser's profiles could not
/// all be listed (a profile group's database was unreadable) and so this one
/// may be missing from the list. It opens only if its folder is there.
fn unlisted_profile(all: &[BrowserEntry], wanted: &BrowserRef) -> Option<BrowserEntry> {
    let args = wanted.args.as_deref()?;
    let folder = match shlex::split(args)?.as_slice() {
        [flag, folder] if flag == "--profile" => std::path::PathBuf::from(folder),
        _ => return None,
    };
    if !folder.is_absolute() {
        return None;
    }
    let browser = all
        .iter()
        .find(|b| b.desktop_file == wanted.desktop_file && b.partial)?;
    if !matches!(std::fs::exists(&folder), Ok(true)) {
        return None;
    }
    Some(BrowserEntry {
        display_name: folder.file_name()?.to_string_lossy().to_string(),
        profile_args: Some(args.to_string()),
        old_args: Vec::new(),
        default_profile: false,
        ..browser.clone()
    })
}

/// Adds `new`, or saves it over the rule being edited, which was listed at
/// the given place. An edit keeps its place in the list.
pub fn put_rule(rules: &mut Vec<Rule>, editing: Option<(usize, &Rule)>, new: Rule) {
    let edited = editing.and_then(|(at, rule)| position_of(rules, at, rule));
    if let Some(at) = edited
        && rules[at].pattern == new.pattern
    {
        rules[at] = new;
        return;
    }
    let at = edited.or_else(|| rules.iter().position(|r| r.pattern == new.pattern));
    if let Some(at) = edited {
        rules.remove(at);
    }
    // a pattern has one rule
    let others_before = |at: usize| {
        rules[..at.min(rules.len())]
            .iter()
            .filter(|r| r.pattern != new.pattern)
            .count()
    };
    let kept_place = at.map(others_before);
    rules.retain(|r| r.pattern != new.pattern);
    let before = match (edited, kept_place) {
        // an edit keeps the place the person gave it
        (Some(_), Some(place)) => place,
        // a rule for a pattern that has one keeps its place, unless an earlier
        // rule catches its links: then it would never apply
        (None, Some(place)) => place.min(first_catching(rules, &new.pattern).unwrap_or(rules.len())),
        // a new rule goes ahead of an earlier one that would catch its links,
        // as the first matching rule wins
        _ => first_catching(rules, &new.pattern).unwrap_or(rules.len()),
    };
    rules.insert(before.min(rules.len()), new);
}

/// The place of the first rule that matches a link the pattern would match.
fn first_catching(rules: &[Rule], pattern: &str) -> Option<usize> {
    let pattern = pattern.to_lowercase();
    let (domain, path) = if let Some(ext) = pattern.strip_prefix("ext:") {
        (String::new(), format!("/x.{ext}"))
    } else {
        let (domain, path) = match pattern.find('/') {
            Some(idx) => (&pattern[..idx], &pattern[idx..]),
            None => (pattern.as_str(), "/"),
        };
        let path = match path.strip_suffix("/*") {
            Some(prefix) => format!("{prefix}/x"),
            None => path.to_string(),
        };
        (domain.replacen("*.", "x.", 1), path)
    };
    rules.iter().position(|r| url_matches(&domain, &path, &r.pattern))
}

/// Where `rule` is now: `at`, where it was listed, unless the list has changed
/// since. Two rules can share a pattern in a hand-edited config.
fn position_of(rules: &[Rule], at: usize, rule: &Rule) -> Option<usize> {
    if rules.get(at) == Some(rule) {
        Some(at)
    } else {
        rules.iter().position(|r| r == rule)
    }
}

/// Moves a rule one place up or down, if there is one to swap it with.
pub fn move_rule(rules: &mut [Rule], at: usize, rule: &Rule, up: bool) {
    let Some(at) = position_of(rules, at, rule) else {
        return;
    };
    let to = if up { at.checked_sub(1) } else { Some(at + 1) };
    if let Some(to) = to.filter(|&to| to < rules.len()) {
        rules.swap(at, to);
    }
}

/// Removes that one rule.
pub fn delete_rule(rules: &mut Vec<Rule>, at: usize, rule: &Rule) {
    if let Some(at) = position_of(rules, at, rule) {
        rules.remove(at);
    }
}

/// Whether the Rules page's filter box leaves a rule listed: its pattern or its
/// browser line holds the text, whatever the case.
pub fn matches_filter(pattern: &str, browser_line: &str, filter: &str) -> bool {
    let filter = filter.trim().to_lowercase();
    pattern.to_lowercase().contains(&filter) || browser_line.to_lowercase().contains(&filter)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(pattern: &str) -> Rule {
        Rule {
            pattern: pattern.to_string(),
            browser: Some(BrowserRef {
                desktop_file: "firefox.desktop".to_string(),
                args: None,
            }),
        }
    }

    fn exception_rule(pattern: &str) -> Rule {
        Rule {
            pattern: pattern.to_string(),
            browser: None,
        }
    }

    // -- domain matching --

    #[test]
    fn exact_match() {
        assert!(url_matches("github.com", "/", "github.com"));
    }

    #[test]
    fn exact_no_match() {
        assert!(!url_matches("gitlab.com", "/", "github.com"));
    }

    #[test]
    fn www_prefix_matches() {
        assert!(url_matches("www.github.com", "/", "github.com"));
    }

    #[test]
    fn www_prefix_does_not_match_reverse() {
        // Pattern "www.github.com" should not match bare "github.com"
        assert!(!url_matches("github.com", "/", "www.github.com"));
    }

    #[test]
    fn wildcard_matches_subdomain() {
        assert!(url_matches("mail.google.com", "/", "*.google.com"));
    }

    #[test]
    fn wildcard_matches_deep_subdomain() {
        assert!(url_matches("a.b.google.com", "/", "*.google.com"));
    }

    #[test]
    fn wildcard_does_not_match_bare_domain() {
        assert!(!url_matches("google.com", "/", "*.google.com"));
    }

    #[test]
    fn wildcard_does_not_match_unrelated() {
        assert!(!url_matches("evil-google.com", "/", "*.google.com"));
    }

    #[test]
    fn case_insensitive() {
        assert!(url_matches("GitHub.com", "/", "github.com"));
        assert!(url_matches("github.com", "/", "GitHub.COM"));
    }

    // -- path matching --

    #[test]
    fn path_prefix_matches() {
        assert!(url_matches("github.com", "/gist", "github.com/gist"));
    }

    #[test]
    fn path_prefix_matches_subpath() {
        assert!(url_matches("github.com", "/gist/abc", "github.com/gist"));
    }

    #[test]
    fn path_prefix_does_not_match_similar() {
        assert!(!url_matches("github.com", "/gists", "github.com/gist"));
    }

    #[test]
    fn path_wildcard_matches() {
        assert!(url_matches("github.com", "/gist/abc", "github.com/gist/*"));
    }

    #[test]
    fn path_wildcard_does_not_match_bare() {
        assert!(!url_matches("github.com", "/gist", "github.com/gist/*"));
    }

    #[test]
    fn combined_wildcard_domain_and_path() {
        assert!(url_matches("app.corp.com", "/internal/page", "*.corp.com/internal"));
    }

    // -- find_matching_rule --

    #[test]
    fn find_rule_returns_first_match() {
        let rules = vec![rule("github.com"), rule("*.github.com")];
        let result = find_matching_rule(&rules, "github.com", "/");
        assert!(result.is_some());
        assert_eq!(result.unwrap().pattern, "github.com");
    }

    #[test]
    fn find_rule_returns_none_when_no_match() {
        let rules = vec![rule("github.com")];
        assert!(find_matching_rule(&rules, "gitlab.com", "/").is_none());
    }

    #[test]
    fn find_rule_matches_path() {
        let rules = vec![rule("github.com/gist")];
        assert!(find_matching_rule(&rules, "github.com", "/gist/abc").is_some());
        assert!(find_matching_rule(&rules, "github.com", "/pulls").is_none());
    }

    // -- exception rules --

    #[test]
    fn exception_rule_found() {
        let rules = vec![exception_rule("example.com")];
        let result = find_matching_rule(&rules, "example.com", "/");
        assert!(result.is_some());
        assert!(result.unwrap().browser.is_none());
    }

    // -- stale detection --

    #[test]
    fn stale_rule_detected() {
        let rules = vec![rule("example.com")];
        let browsers: Vec<BrowserEntry> = vec![];
        let stale = find_stale_rules(&rules, &browsers);
        assert_eq!(stale.len(), 1);
    }

    #[test]
    fn non_stale_rule_not_flagged() {
        let rules = vec![rule("example.com")];
        let browsers = vec![BrowserEntry {
            desktop_file: "firefox.desktop".to_string(),
            display_name: "Firefox".to_string(),
            icon: "firefox".to_string(),
            profile_args: None,
            exec: "firefox %u".to_string(),
            old_args: Vec::new(),
            default_profile: false,
            partial: false,
        }];
        let stale = find_stale_rules(&rules, &browsers);
        assert!(stale.is_empty());
    }

    #[test]
    fn exception_rule_never_stale() {
        let rules = vec![exception_rule("example.com")];
        let browsers: Vec<BrowserEntry> = vec![];
        let stale = find_stale_rules(&rules, &browsers);
        assert!(stale.is_empty());
    }

    // -- ext: pattern matching --

    #[test]
    fn ext_pattern_matches_html() {
        assert!(url_matches("", "/home/fred/cheatsheet.html", "ext:html"));
    }

    #[test]
    fn ext_pattern_matches_case_insensitive() {
        assert!(url_matches("", "/home/fred/README.HTML", "ext:html"));
    }

    #[test]
    fn ext_pattern_no_match_different_ext() {
        assert!(!url_matches("", "/home/fred/notes.txt", "ext:html"));
    }

    #[test]
    fn ext_pattern_no_match_no_ext() {
        assert!(!url_matches("", "/home/fred/makefile", "ext:html"));
    }

    #[test]
    fn ext_pattern_does_not_match_domain_urls() {
        // ext:html should match the path, not the domain
        assert!(!url_matches("example.com", "/page", "ext:html"));
    }

    #[test]
    fn ext_pattern_find_matching_rule() {
        let rules = vec![rule("ext:html")];
        assert!(find_matching_rule(&rules, "", "/home/fred/test.html").is_some());
        assert!(find_matching_rule(&rules, "", "/home/fred/test.txt").is_none());
    }

    // -- where a link goes --

    fn found(args: &str) -> BrowserEntry {
        BrowserEntry {
            desktop_file: "firefox.desktop".to_string(),
            display_name: args.to_string(),
            icon: "firefox".to_string(),
            profile_args: Some(args.to_string()),
            exec: "firefox %u".to_string(),
            old_args: Vec::new(),
            default_profile: false,
            partial: false,
        }
    }

    fn target(args: &str) -> BrowserRef {
        BrowserRef {
            desktop_file: "firefox.desktop".to_string(),
            args: Some(args.to_string()),
        }
    }

    fn hiding_a_and_b() -> Config {
        let hidden = |args: &str| crate::config::BrowserOverride {
            desktop_file: "firefox.desktop".to_string(),
            profile_args: Some(args.to_string()),
            display_name: None,
            hidden: true,
        };
        Config {
            rules: vec![Rule {
                pattern: "ruled.example".to_string(),
                browser: Some(target("a")),
            }],
            fallback_browser: Some(target("b")),
            browser_overrides: vec![hidden("a"), hidden("b")],
            ..Config::default()
        }
    }

    fn goes_to(config: &Config, domain: &str) -> Option<String> {
        let detected = [found("a"), found("b"), found("c")];
        destination(config, &detected, domain, "/").map(|e| e.display_name)
    }

    #[test]
    fn a_rule_and_the_fallback_open_a_hidden_browser() {
        let config = hiding_a_and_b();
        assert_eq!(goes_to(&config, "ruled.example"), Some("a".to_string()));
        assert_eq!(goes_to(&config, "other.example"), Some("b".to_string()));
    }

    #[test]
    fn a_rule_opens_a_browser_added_by_hand() {
        let config = Config {
            rules: vec![Rule {
                pattern: "ruled.example".to_string(),
                browser: Some(BrowserRef {
                    desktop_file: "custom:Helium".to_string(),
                    args: None,
                }),
            }],
            custom_browsers: vec![crate::config::CustomBrowser {
                name: "Helium".to_string(),
                command: "/opt/helium".to_string(),
                args: None,
            }],
            ..Config::default()
        };
        assert_eq!(goes_to(&config, "ruled.example"), Some("Helium".to_string()));
    }

    #[test]
    fn an_always_show_picker_rule_beats_the_fallback() {
        let mut config = hiding_a_and_b();
        config.rules[0].browser = None;
        assert_eq!(goes_to(&config, "ruled.example"), None);
        assert_eq!(goes_to(&config, "other.example"), Some("b".to_string()));
    }

    #[test]
    fn suspending_rules_shows_the_picker_for_every_link() {
        let mut config = hiding_a_and_b();
        config.rules_suspended = true;
        assert_eq!(goes_to(&config, "ruled.example"), None);
        assert_eq!(goes_to(&config, "other.example"), None);
    }

    #[test]
    fn always_ask_leaves_rules_working() {
        let mut config = hiding_a_and_b();
        config.always_ask = true;
        assert_eq!(goes_to(&config, "ruled.example"), Some("a".to_string()));
        assert_eq!(goes_to(&config, "other.example"), None);
    }

    /// A rule and the fallback on a profile that could not be listed, as when
    /// a profile group's database was unreadable.
    fn profile_not_listed(folder: &str) -> (Config, Vec<BrowserEntry>) {
        let args = format!("--profile {folder}");
        let mut listed = found("--profile /f/listed");
        listed.partial = true;
        let config = Config {
            rules: vec![Rule { pattern: "ruled.example".to_string(), browser: Some(target(&args)) }],
            fallback_browser: Some(target("--profile /f/listed")),
            ..Config::default()
        };
        (config, vec![listed])
    }

    #[test]
    fn a_rule_opens_its_profile_when_the_browsers_profiles_could_not_all_be_listed() {
        let dir = tempfile::TempDir::new().unwrap();
        let folder = dir.path().join("grouped");
        std::fs::create_dir(&folder).unwrap();
        let folder = folder.to_string_lossy().to_string();
        let (config, detected) = profile_not_listed(&folder);

        let entry = destination(&config, &detected, "ruled.example", "/").unwrap();

        assert_eq!(entry.profile_args, Some(format!("--profile {folder}")));
        assert_eq!(entry.exec, "firefox %u");
    }

    #[test]
    fn a_rule_on_a_profile_that_could_not_be_listed_is_not_stale_while_its_folder_is_there() {
        let dir = tempfile::TempDir::new().unwrap();
        let folder = dir.path().join("grouped");
        std::fs::create_dir(&folder).unwrap();
        let (config, detected) = profile_not_listed(&folder.to_string_lossy());
        assert!(find_stale_rules(&config.rules, &detected).is_empty());

        let (config, detected) = profile_not_listed("/nowhere/grouped");
        assert_eq!(find_stale_rules(&config.rules, &detected).len(), 1);
    }

    #[test]
    fn a_profile_folder_that_is_not_there_is_not_opened() {
        let (config, detected) = profile_not_listed("/nowhere/grouped");

        let entry = destination(&config, &detected, "ruled.example", "/").unwrap();

        assert_eq!(entry.profile_args, Some("--profile /f/listed".to_string()));
    }

    #[test]
    fn a_profile_missing_from_a_complete_list_is_not_opened() {
        let dir = tempfile::TempDir::new().unwrap();
        let folder = dir.path().join("deleted-in-the-manager");
        std::fs::create_dir(&folder).unwrap();
        let (config, mut detected) = profile_not_listed(&folder.to_string_lossy());
        detected[0].partial = false;

        let entry = destination(&config, &detected, "ruled.example", "/").unwrap();

        assert_eq!(entry.profile_args, Some("--profile /f/listed".to_string()));
    }

    #[test]
    fn a_rule_whose_browser_is_gone_leaves_the_fallback() {
        let mut config = hiding_a_and_b();
        config.rules[0].browser = Some(target("gone"));
        assert_eq!(goes_to(&config, "ruled.example"), Some("b".to_string()));
        config.fallback_browser = None;
        assert_eq!(goes_to(&config, "ruled.example"), None);
    }

    // -- saving a rule --

    fn patterns(rules: &[Rule]) -> Vec<&str> {
        rules.iter().map(|r| r.pattern.as_str()).collect()
    }

    #[test]
    fn an_edited_rule_keeps_its_place() {
        let mut rules = vec![rule("a.com"), rule("b.com"), rule("c.com")];

        put_rule(&mut rules, Some((1, &rule("b.com"))), exception_rule("b.com"));

        assert_eq!(patterns(&rules), ["a.com", "b.com", "c.com"]);
        assert!(rules[1].browser.is_none());
    }

    #[test]
    fn a_renamed_rule_keeps_its_place_and_replaces_any_with_the_new_pattern() {
        let mut rules = vec![rule("a.com"), rule("b.com"), rule("c.com")];

        put_rule(&mut rules, Some((1, &rule("b.com"))), rule("a.com"));

        assert_eq!(patterns(&rules), ["a.com", "c.com"]);
    }

    #[test]
    fn a_new_rule_goes_last_unless_its_pattern_already_has_one() {
        let mut rules = vec![rule("a.com"), rule("b.com")];

        put_rule(&mut rules, None, rule("c.com"));
        put_rule(&mut rules, None, exception_rule("a.com"));

        assert_eq!(patterns(&rules), ["a.com", "b.com", "c.com"]);
        assert!(rules[0].browser.is_none());
    }

    #[test]
    fn a_new_rule_goes_ahead_of_an_earlier_one_that_would_catch_its_links() {
        let mut rules = vec![rule("b.com"), exception_rule("*.example.com"), rule("c.com")];

        put_rule(&mut rules, None, rule("a.example.com"));
        assert_eq!(patterns(&rules), ["b.com", "a.example.com", "*.example.com", "c.com"]);

        let mut rules = vec![rule("a.com"), rule("github.com")];
        put_rule(&mut rules, None, rule("github.com/gist"));
        assert_eq!(patterns(&rules), ["a.com", "github.com/gist", "github.com"]);

        let mut rules = vec![exception_rule("*.example.com"), rule("a.com")];
        put_rule(&mut rules, None, rule("ext:pdf"));
        put_rule(&mut rules, None, rule("*.sub.example.com"));
        assert_eq!(patterns(&rules), ["*.sub.example.com", "*.example.com", "a.com", "ext:pdf"]);
    }

    #[test]
    fn a_new_broad_rule_stays_behind_an_earlier_more_specific_one() {
        let mut rules = vec![exception_rule("a.example.com"), rule("github.com/gist")];

        put_rule(&mut rules, None, rule("*.example.com"));
        put_rule(&mut rules, None, rule("github.com"));
        put_rule(&mut rules, None, rule("github.com/gist/*"));

        assert_eq!(
            patterns(&rules),
            ["a.example.com", "github.com/gist/*", "github.com/gist", "*.example.com", "github.com"]
        );
    }

    #[test]
    fn a_new_rule_for_a_pattern_that_has_one_moves_ahead_of_an_earlier_rule_that_catches_it() {
        let mut rules = vec![exception_rule("*.example.com"), rule("a.example.com")];

        put_rule(&mut rules, None, rule("a.example.com"));

        assert_eq!(patterns(&rules), ["a.example.com", "*.example.com"]);
        let found = find_matching_rule(&rules, "a.example.com", "/").unwrap();
        assert!(found.browser.is_some());
    }

    #[test]
    fn a_new_rule_for_a_pattern_that_has_one_keeps_its_place_when_nothing_earlier_catches_it() {
        let mut rules = vec![rule("b.com"), rule("a.example.com"), exception_rule("*.example.com")];

        put_rule(&mut rules, None, exception_rule("a.example.com"));

        assert_eq!(patterns(&rules), ["b.com", "a.example.com", "*.example.com"]);
        assert!(rules[1].browser.is_none());
    }

    #[test]
    fn an_edit_keeps_the_place_it_was_given_even_behind_a_rule_that_catches_it() {
        let mine = rule("b.com");
        let mut rules = vec![exception_rule("*.example.com"), mine.clone(), rule("a.example.com")];

        put_rule(&mut rules, Some((1, &mine)), rule("a.example.com"));

        assert_eq!(patterns(&rules), ["*.example.com", "a.example.com"]);
    }

    #[test]
    fn editing_one_of_two_alike_patterns_leaves_the_other() {
        let picker = exception_rule("a.com");
        let start = vec![rule("a.com"), rule("b.com"), picker.clone()];

        // saved without changes
        let mut rules = start.clone();
        put_rule(&mut rules, Some((2, &picker)), picker.clone());
        assert_eq!(rules, start);

        // renamed
        let mut rules = start.clone();
        put_rule(&mut rules, Some((2, &picker)), exception_rule("c.com"));
        assert_eq!(rules, [rule("a.com"), rule("b.com"), exception_rule("c.com")]);
    }

    // -- moving a rule --

    #[test]
    fn a_rule_is_moved_from_where_it_is() {
        let mut rules = vec![rule("b.com"), rule("c.com")];

        move_rule(&mut rules, 0, &rule("b.com"), false);
        assert_eq!(patterns(&rules), ["c.com", "b.com"]);

        move_rule(&mut rules, 1, &rule("b.com"), true);
        assert_eq!(patterns(&rules), ["b.com", "c.com"]);
    }

    #[test]
    fn moving_past_either_end_or_a_rule_that_is_gone_does_nothing() {
        let mut rules = vec![rule("b.com"), rule("c.com")];

        move_rule(&mut rules, 0, &rule("b.com"), true);
        move_rule(&mut rules, 1, &rule("c.com"), false);
        move_rule(&mut rules, 0, &rule("a.com"), false);

        assert_eq!(patterns(&rules), ["b.com", "c.com"]);
    }

    #[test]
    fn the_second_of_two_alike_patterns_is_the_one_moved_or_deleted() {
        let picker = Rule { pattern: "a.com".to_string(), browser: None };
        let start = vec![rule("a.com"), rule("b.com"), picker.clone()];

        let mut rules = start.clone();
        move_rule(&mut rules, 2, &picker, true);
        assert_eq!(rules, [rule("a.com"), picker.clone(), rule("b.com")]);

        let mut rules = start.clone();
        delete_rule(&mut rules, 2, &picker);
        assert_eq!(rules, [rule("a.com"), rule("b.com")]);
    }

    #[test]
    fn a_rule_that_shifted_since_it_was_listed_is_still_found() {
        let mut rules = vec![rule("b.com"), rule("c.com")];

        delete_rule(&mut rules, 5, &rule("c.com"));
        assert_eq!(patterns(&rules), ["b.com"]);

        delete_rule(&mut rules, 0, &rule("gone.com"));
        assert_eq!(patterns(&rules), ["b.com"]);
    }

    #[test]
    fn the_filter_looks_at_the_pattern_and_the_browser_line() {
        assert!(matches_filter("community.chocolatey.org", "Brave", "choc"));
        assert!(matches_filter("example.com", "Vivaldi - Work", "vivaldi - work"));
        assert!(matches_filter("GitHub.com", "Brave", "github"));
        assert!(matches_filter("example.com", "Brave", "  "));
        assert!(!matches_filter("example.com", "Brave", "choc"));
        // not across the two lines
        assert!(!matches_filter("example.com", "Brave", "combrave"));
    }

    #[test]
    fn a_hidden_custom_browser_still_opens_for_its_rules() {
        use crate::config::{BrowserOverride, Config, CustomBrowser};
        let custom = CustomBrowser { name: "Work".into(), command: "/opt/w".into(), args: None };
        let config = Config {
            custom_browsers: vec![custom],
            rules: vec![Rule {
                pattern: "work.test".into(),
                browser: Some(BrowserRef { desktop_file: "custom:Work".into(), args: None }),
            }],
            browser_overrides: vec![BrowserOverride {
                desktop_file: "custom:Work".into(),
                profile_args: None,
                display_name: None,
                hidden: true,
            }],
            ..Config::default()
        };
        let opened = destination(&config, &[], "work.test", "/").unwrap();
        assert_eq!(opened.display_name, "Work");
    }
}
