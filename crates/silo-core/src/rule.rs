use crate::config::{BrowserRef, Config, Rule};
use crate::browser::BrowserEntry;
use percent_encoding::percent_decode_str;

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
///   "ext:html"            - a path ending .html, in a file link or a web link
///   "contains:foo"        - the text foo anywhere in the domain and path (not the query)
pub fn url_matches(domain: &str, path: &str, pattern: &str) -> bool {
    if pattern.is_empty() {
        return false;
    }

    let pattern = pattern.to_lowercase();
    let domain = domain.to_lowercase();
    let path = path.to_lowercase();

    if let Some(ext) = pattern.strip_prefix("ext:") {
        let suffix = format!(".{ext}");
        return read_path(&path).ends_with(&read_path(&suffix));
    }

    // The text is read as written: * and / mean themselves, and the path is
    // read as a person reads it, so %20 is a space. This branch comes before
    // the split at the first /, which would take "contains:github.com" for a
    // domain.
    if let Some(text) = pattern.strip_prefix("contains:") {
        let text = text.trim();
        if text.is_empty() {
            return false;
        }
        let path = read_path(&path);
        return format!("{domain}{path}").contains(text)
            || format!("{}{path}", read_domain(&domain)).contains(text);
    }

    match pattern.find('/') {
        None => {
            // Domain-only pattern
            domain_matches(&pattern, &domain)
        }
        Some(idx) => {
            let domain_part = &pattern[..idx];
            let path_part = &pattern[idx..]; // includes the leading /

            domain_matches(domain_part, &domain) && path_matches(&read_path(&path), path_part)
        }
    }
}

/// A domain as a person reads it. A link holds an internationalised domain in
/// its xn-- form.
fn read_domain(domain: &str) -> String {
    idna::domain_to_unicode(domain).0
}

/// A path as a person reads it, in lower case: %20 is a space and %C3%A9 is
/// an e acute.
fn read_path(path: &str) -> String {
    decode_percent(path).to_lowercase()
}

/// Text with its percent-escapes decoded, keeping its capitals. An encoded /,
/// ? or # stays encoded, as it is part of a name and not a place where the
/// path divides or ends. So does a byte that is not UTF-8 text, so that two
/// such bytes are not read as the same one.
fn decode_percent(text: &str) -> String {
    const KEPT: [&str; 3] = ["%2f", "%3f", "%23"];
    let lower = text.to_ascii_lowercase();
    let mut read = String::new();
    let mut at = 0;
    while at < text.len() {
        let next = KEPT
            .iter()
            .filter_map(|kept| lower[at..].find(kept).map(|found| at + found))
            .min();
        let end = next.unwrap_or(text.len());
        for chunk in percent_decode_str(&text[at..end]).collect::<Vec<u8>>().utf8_chunks() {
            read.push_str(chunk.valid());
            for byte in chunk.invalid() {
                read.push_str(&format!("%{byte:02X}"));
            }
        }
        if let Some(found) = next {
            read.push_str(&text[found..found + 3]);
        }
        at = end + 3;
    }
    read
}

/// Matches a domain against a pattern, each as written or each as a person
/// reads it. Supports exact, www prefix and wildcard subdomains.
fn domain_matches(pattern: &str, domain: &str) -> bool {
    same_domain(pattern, domain) || same_domain(&read_domain_pattern(pattern), &read_domain(domain))
}

fn same_domain(pattern: &str, domain: &str) -> bool {
    if let Some(suffix) = pattern.strip_prefix("*.") {
        domain.ends_with(&format!(".{suffix}"))
    } else {
        domain == pattern || domain == format!("www.{pattern}")
    }
}

/// Matches a URL path against a path pattern.
/// Without wildcards, acts as a prefix match.
/// With a trailing /*, requires at least one segment after the prefix.
/// `url_path` is given as read, and `pattern` as written, so that an encoded
/// asterisk is not taken for the wildcard.
fn path_matches(url_path: &str, pattern: &str) -> bool {
    if let Some(prefix) = pattern.strip_suffix("/*") {
        // Wildcard: must match prefix and have something after it
        if let Some(rest) = url_path.strip_prefix(&read_path(prefix)) {
            rest.starts_with('/')
        } else {
            false
        }
    } else {
        // Prefix match on path boundary: exact or followed by /
        let pattern = read_path(pattern);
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

/// Where a link goes.
#[derive(Debug)]
pub enum Route {
    /// The browser of the rule it matches, or the fallback.
    Open(BrowserEntry),
    /// The picker, naming the saved browser that was not found, if one was not.
    Ask(Option<Gone>),
}

/// A saved setting whose browser was not found.
#[derive(Debug, Clone, PartialEq)]
pub enum Gone {
    Rule { pattern: String, browser: BrowserRef, listed: bool },
    /// `listed`, here and above: the browser is found, so only the profile
    /// the setting names is missing.
    Fallback { browser: BrowserRef, listed: bool },
}

/// The links a pattern takes, as the picker names them.
pub fn links_of(pattern: &str) -> String {
    if let Some(ext) = pattern.strip_prefix("ext:") {
        format!(".{ext} files")
    } else if let Some(text) = pattern.strip_prefix(CONTAINS) {
        format!("links containing {text}")
    } else {
        pattern.to_string()
    }
}

/// The line the picker shows for a browser that was not found. `installed` is
/// the name of the browser's desktop file, given when the browser is found and
/// only its profile is missing.
pub fn gone_line(gone: &Gone, installed: Option<&str>) -> String {
    let (setting, browser) = match gone {
        Gone::Rule { pattern, browser, .. } => {
            (format!("Your rule for {} opens", links_of(pattern)), browser)
        }
        Gone::Fallback { browser, .. } => ("Links that no rule matches go to".to_string(), browser),
    };
    let custom = browser.desktop_file.strip_prefix("custom:");
    match installed.filter(|_| custom.is_none()) {
        Some(name) => {
            let vowel = name.starts_with(['A', 'E', 'I', 'O', 'U', 'a', 'e', 'i', 'o', 'u']);
            let article = if vowel { "an" } else { "a" };
            format!("{setting} {article} {name} profile that Silo can't find.")
        }
        None => {
            let id = &browser.desktop_file;
            let name = custom.unwrap_or_else(|| id.strip_suffix(".desktop").unwrap_or(id));
            format!("{setting} a browser that Silo can't find: {name}.")
        }
    }
}

/// The browser a saved reference opens, if it is found.
fn find_saved(all: &[BrowserEntry], wanted: &BrowserRef) -> Option<BrowserEntry> {
    all.iter()
        .find(|b| b.answers_to(&wanted.desktop_file, wanted.args.as_deref()))
        .cloned()
        .or_else(|| unlisted_profile(all, wanted))
}

/// Where a link goes: without asking, or through the picker. `detected` is
/// every browser found, hidden ones included, as hiding one only takes it out
/// of the picker. A rule whose browser is not found asks, and leaves the
/// fallback alone: the person chose a browser for those links.
pub fn destination(
    config: &Config,
    detected: &[BrowserEntry],
    domain: &str,
    path: &str,
) -> Route {
    let all = crate::browser::with_names_and_custom(detected.to_vec(), config);

    // suspended means the picker for everything, the fallback included
    if config.rules_suspended {
        return Route::Ask(None);
    }

    let listed = |wanted: &BrowserRef| all.iter().any(|b| b.desktop_file == wanted.desktop_file);

    if let Some(rule) = find_matching_rule(&config.rules, domain, path) {
        // a rule with no browser asks for the picker
        let Some(browser) = rule.browser.as_ref() else {
            return Route::Ask(None);
        };
        return match find_saved(&all, browser) {
            Some(entry) => Route::Open(entry),
            None => Route::Ask(Some(Gone::Rule {
                pattern: rule.pattern.clone(),
                browser: browser.clone(),
                listed: listed(browser),
            })),
        };
    }

    match config.fallback_browser.as_ref().filter(|_| !config.always_ask) {
        None => Route::Ask(None),
        Some(browser) => match find_saved(&all, browser) {
            Some(entry) => Route::Open(entry),
            None => Route::Ask(Some(Gone::Fallback { browser: browser.clone(), listed: listed(browser) })),
        },
    }
}

/// Saves the "Always" choice of `browser` for a link. Where the picker was
/// shown because a rule's browser was not found, that rule takes the choice,
/// keeping its pattern and place, as a rule for `pattern` could sit behind it
/// and never be reached. Otherwise a rule for `pattern` is saved.
pub fn put_choice(rules: &mut Vec<Rule>, gone: Option<&Gone>, pattern: &str, browser: BrowserRef) {
    let broken = match gone {
        Some(Gone::Rule { pattern, browser, .. }) => rules
            .iter()
            .position(|r| &r.pattern == pattern && r.browser.as_ref() == Some(browser)),
        _ => None,
    };
    match broken {
        Some(at) => rules[at].browser = Some(browser),
        None => put_rule(rules, None, Rule { pattern: pattern.to_string(), browser: Some(browser) }),
    }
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

/// Whether two patterns are one rule: capitals do not tell them apart, nor
/// does writing a domain or a path encoded, as neither changes what a pattern
/// matches.
fn same_pattern(a: &str, b: &str) -> bool {
    read_pattern(a) == read_pattern(b)
}

/// A pattern with its domain and path as a person reads them, in lower case.
/// The closing /* stays apart from an encoded asterisk.
fn read_pattern(pattern: &str) -> (String, bool) {
    let pattern = pattern.to_lowercase();
    if pattern.starts_with(CONTAINS) {
        return (pattern, false);
    }
    if pattern.starts_with("ext:") {
        return (read_path(&pattern), false);
    }
    let (written, wildcard) = match pattern.strip_suffix("/*") {
        Some(prefix) => (prefix, true),
        None => (pattern.as_str(), false),
    };
    let (domain, path) = written.split_at(written.find('/').unwrap_or(written.len()));
    (format!("{}{}", read_domain_pattern(domain), read_path(path)), wildcard)
}

/// A rule's domain as a person reads it, keeping a leading `*.`.
fn read_domain_pattern(pattern: &str) -> String {
    match pattern.strip_prefix("*.") {
        Some(suffix) => format!("*.{}", read_domain(suffix)),
        None => read_domain(pattern),
    }
}

/// Adds `new`, or saves it over the rule being edited, which was listed at
/// the given place. An edit keeps its place in the list.
pub fn put_rule(rules: &mut Vec<Rule>, editing: Option<(usize, &Rule)>, new: Rule) {
    let edited = editing.and_then(|(at, rule)| position_of(rules, at, rule));
    if let Some(at) = edited
        && same_pattern(&rules[at].pattern, &new.pattern)
    {
        rules[at] = new.clone();
        // the pattern encoded another way would take the edited rule's links
        rules.retain(|r| {
            !same_pattern(&r.pattern, &new.pattern)
                || r.pattern.to_lowercase() == new.pattern.to_lowercase()
        });
        return;
    }
    let at = edited.or_else(|| rules.iter().position(|r| same_pattern(&r.pattern, &new.pattern)));
    if let Some(at) = edited {
        rules.remove(at);
    }
    // a pattern has one rule
    let others_before = |at: usize| {
        rules[..at.min(rules.len())]
            .iter()
            .filter(|r| !same_pattern(&r.pattern, &new.pattern))
            .count()
    };
    let kept_place = at.map(others_before);
    rules.retain(|r| !same_pattern(&r.pattern, &new.pattern));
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
    let stand_ins = stand_in_links(&pattern.to_lowercase());
    rules
        .iter()
        .position(|r| stand_ins.iter().any(|(domain, path)| url_matches(domain, path, &r.pattern)))
}

/// Links the pattern matches, as a domain and a path each, for finding the
/// earlier rules that would catch them.
fn stand_in_links(pattern: &str) -> Vec<(String, String)> {
    if let Some(ext) = pattern.strip_prefix("ext:") {
        return vec![(String::new(), format!("/x.{ext}"))];
    }
    if let Some(text) = pattern.strip_prefix(CONTAINS) {
        // The text can fall anywhere in the domain and path: wholly in the
        // path, or starting at a domain, which ends at the first slash.
        let text = text.trim();
        if text.is_empty() {
            return Vec::new();
        }
        let in_domain = match text.find('/') {
            Some(at) => (text[..at].to_string(), text[at..].to_string()),
            None => (text.to_string(), "/".to_string()),
        };
        let (domain, path) = in_domain;
        // a rule for the domain's subdomains or its www form catches it too
        return vec![
            (String::new(), text.to_string()),
            (format!("x.{domain}"), path.clone()),
            (format!("www.{domain}"), path.clone()),
            (domain, path),
        ];
    }
    let (domain, path) = match pattern.find('/') {
        Some(idx) => (&pattern[..idx], &pattern[idx..]),
        None => (pattern, "/"),
    };
    let path = match path.strip_suffix("/*") {
        Some(prefix) => format!("{prefix}/x"),
        None => path.to_string(),
    };
    vec![(domain.replacen("*.", "x.", 1), path)]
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

/// Whether the Rules page's filter box leaves a rule listed: its pattern, as
/// saved or as a person reads it, or its browser line holds the text, whatever
/// the case.
pub fn matches_filter(pattern: &str, browser_line: &str, filter: &str) -> bool {
    let filter = filter.trim().to_lowercase();
    let (mut read, wildcard) = read_pattern(pattern);
    if wildcard {
        read.push_str("/*");
    }
    pattern.to_lowercase().contains(&filter)
        || read.contains(&filter)
        || browser_line.to_lowercase().contains(&filter)
}

/// Cleans what was typed into the rule dialog's pattern field: surrounding
/// spaces and a leading `https://` or `http://` come off. A `contains:` rule
/// is saved with its prefix in lower case, keeping the capitals the person
/// typed, and with its text reduced to what the rule looks at, so a pasted
/// address `contains:https://foo.com:8080/x?q=1` is saved as
/// `contains:foo.com/x`.
pub fn clean_pattern(raw: &str) -> String {
    let raw = raw.trim();
    let pattern = ["https://", "http://"]
        .iter()
        .find_map(|scheme| {
            raw.get(..scheme.len())
                .filter(|start| start.eq_ignore_ascii_case(scheme))
                .map(|_| &raw[scheme.len()..])
        })
        .unwrap_or(raw);
    match pattern.get(..CONTAINS.len()) {
        Some(prefix) if prefix.eq_ignore_ascii_case(CONTAINS) => {
            format!("{CONTAINS}{}", address_text(&pattern[CONTAINS.len()..]))
        }
        _ => pattern.to_string(),
    }
}

/// What the rule dialog saves for what was typed, and the line it shows when
/// that cannot match any link. Add and Save wait for text and for no line.
pub fn checked_pattern(typed: &str) -> (String, Option<String>) {
    let pattern = clean_pattern(typed);
    let problem = pattern_problem(&pattern);
    (pattern, problem)
}

/// The text of a `contains:` rule as the rule reads a link: without a scheme,
/// a port, a query or a fragment, and with percent-escapes decoded. Text that
/// is not a pasted address keeps its `?` and `#`, and is left as typed when
/// decoding it would leave another escape to decode on the next save.
fn address_text(typed: &str) -> String {
    let typed = typed.trim();
    let (after_scheme, had_scheme) = match typed.find("://") {
        Some(at) if is_scheme(&typed[..at]) => (&typed[at + 3..], true),
        _ => (typed, false),
    };
    // a ? or # ends an address after its host or path; elsewhere it is a
    // character of the text, as in C# or what?
    let ends_at = after_scheme.find(['?', '#']).filter(|&at| {
        had_scheme || after_scheme[..at].contains(['/', '.'])
    });
    let address = ends_at.map_or(after_scheme, |at| &after_scheme[..at]);
    let (host, path) = match address.find('/') {
        Some(at) => address.split_at(at),
        None => (address, ""),
    };
    // a trailing :digits is a port only on a host: after a scheme, or on
    // localhost or a name with a dot, and not in text such as time:12
    let host = match host.rsplit_once(':') {
        Some((name, port))
            if (had_scheme || name == "localhost" || name.contains('.'))
                && !port.is_empty()
                && port.bytes().all(|b| b.is_ascii_digit()) =>
        {
            name
        }
        _ => host,
    };
    let address = format!("{host}{path}");
    let decoded = decode_percent(&address);
    let keep_typed = decode_percent(&decoded) != decoded;
    if keep_typed { address } else { decoded }.trim().to_string()
}

fn is_scheme(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic())
        && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

const CONTAINS: &str = "contains:";

/// The one line the rule dialog shows under its hint when `pattern` (as
/// `clean_pattern` gives it) can never match a link, or None when it can be
/// saved. A `*` works in two places only: a leading `*.` on the domain and a
/// closing `/*` on the path. Anywhere else it is a character no domain holds.
pub fn pattern_problem(pattern: &str) -> Option<String> {
    let lower = pattern.to_lowercase();
    if let Some(text) = lower.strip_prefix(CONTAINS) {
        if text.trim().is_empty() {
            return Some("Type the text to look for after contains:, for example contains:foo".to_string());
        }
        if text.contains('*') {
            let word = single_word(pattern.get(CONTAINS.len()..).unwrap_or_default());
            return Some(format!(
                "contains: looks for exactly what you type, so leave out the *. For example contains:{word}"
            ));
        }
        return None;
    }
    if let Some(ext) = lower.strip_prefix("ext:") {
        // the extension has no dot of its own: ext:.pdf looks for ..pdf
        let cannot_match = ext.trim().is_empty()
            || ext.starts_with('.')
            || ext.contains('*')
            || ext.contains(char::is_whitespace);
        return cannot_match.then(|| "ext: takes just the extension, for example ext:pdf".to_string());
    }
    if !lower.contains('*') {
        return None;
    }
    let (domain, path) = match lower.find('/') {
        Some(at) => (&lower[..at], &lower[at..]),
        None => (lower.as_str(), ""),
    };
    let domain = domain.strip_prefix("*.").unwrap_or(domain);
    let path = path.strip_suffix("/*").unwrap_or(path);
    if !domain.contains('*') && !path.contains('*') {
        return None;
    }
    let word = single_word(pattern);
    Some(format!(
        "A * only works at the start, as in *.corp.com, or at the end of a path, as in github.com/gist/*. To match {word} anywhere in a link, use contains:{word}"
    ))
}

/// The word a person typed around their stars when there is just one, as in
/// `*foo*`, with spaces and dots trimmed off; otherwise `foo`.
fn single_word(typed: &str) -> String {
    let mut pieces = typed.split('*').filter(|piece| !piece.is_empty());
    match (pieces.next(), pieces.next()) {
        (Some(piece), None) => {
            let word = piece.trim_matches(|c: char| c == ' ' || c == '.');
            if word.is_empty() { "foo" } else { word }.to_string()
        }
        _ => "foo".to_string(),
    }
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
        opened(destination(config, &detected, domain, "/"))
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

        let Route::Open(entry) = destination(&config, &detected, "ruled.example", "/") else {
            panic!("not opened")
        };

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

        assert_eq!(
            asks(destination(&config, &detected, "ruled.example", "/")),
            Some(gone_rule("ruled.example", target("--profile /nowhere/grouped")))
        );
    }

    #[test]
    fn a_profile_missing_from_a_complete_list_is_not_opened() {
        let dir = tempfile::TempDir::new().unwrap();
        let folder = dir.path().join("deleted-in-the-manager");
        std::fs::create_dir(&folder).unwrap();
        let folder = folder.to_string_lossy().to_string();
        let (config, mut detected) = profile_not_listed(&folder);
        detected[0].partial = false;

        assert_eq!(
            asks(destination(&config, &detected, "ruled.example", "/")),
            Some(gone_rule("ruled.example", target(&format!("--profile {folder}"))))
        );
    }

    fn opened(route: Route) -> Option<String> {
        match route {
            Route::Open(entry) => Some(entry.display_name),
            Route::Ask(_) => None,
        }
    }

    fn asks(route: Route) -> Option<Gone> {
        match route {
            Route::Ask(gone) => gone,
            Route::Open(entry) => panic!("opened {}", entry.display_name),
        }
    }

    fn gone_rule(pattern: &str, browser: BrowserRef) -> Gone {
        Gone::Rule { pattern: pattern.to_string(), browser, listed: true }
    }

    fn route(config: &Config, domain: &str) -> Route {
        destination(config, &[found("a"), found("b"), found("c")], domain, "/")
    }

    #[test]
    fn a_rule_whose_browser_is_gone_asks_and_names_the_rule() {
        let mut config = hiding_a_and_b();
        config.rules[0].browser = Some(target("gone"));
        let expected = Some(gone_rule("ruled.example", target("gone")));
        assert_eq!(asks(route(&config, "ruled.example")), expected);
        config.fallback_browser = None;
        assert_eq!(asks(route(&config, "ruled.example")), expected);
        config.always_ask = true;
        assert_eq!(asks(route(&config, "ruled.example")), expected);
    }

    #[test]
    fn a_missing_profile_of_a_browser_that_is_found_is_told_apart_from_a_missing_browser() {
        let listed = |args: &str, desktop_file: &str| {
            let browser = BrowserRef { desktop_file: desktop_file.to_string(), args: Some(args.to_string()) };
            let config = Config { fallback_browser: Some(browser), ..Config::default() };
            match asks(route(&config, "x.org")) {
                Some(Gone::Fallback { listed, .. }) => listed,
                other => panic!("{other:?}"),
            }
        };
        assert!(listed("-P missing", "firefox.desktop"));
        assert!(!listed("-P missing", "other.desktop"));
    }

    #[test]
    fn a_fallback_whose_browser_is_gone_asks_and_names_it() {
        let mut config = hiding_a_and_b();
        config.fallback_browser = Some(target("gone"));
        assert_eq!(
            asks(route(&config, "other.example")),
            Some(Gone::Fallback { browser: target("gone"), listed: true })
        );
    }

    #[test]
    fn asking_for_the_picker_names_no_browser() {
        let mut config = hiding_a_and_b();
        config.fallback_browser = Some(target("gone"));
        config.rules[0].browser = None;
        assert_eq!(asks(route(&config, "ruled.example")), None);
        config.always_ask = true;
        assert_eq!(asks(route(&config, "other.example")), None);
        config.always_ask = false;
        config.rules_suspended = true;
        config.rules[0].browser = Some(target("gone"));
        assert_eq!(asks(route(&config, "ruled.example")), None);
        assert_eq!(asks(route(&config, "other.example")), None);
    }

    #[test]
    fn the_line_names_the_rule_and_the_browser() {
        let firefox = |args: &str| BrowserRef {
            desktop_file: "org.mozilla.firefox.desktop".to_string(),
            args: Some(args.to_string()),
        };
        let gone = BrowserRef { desktop_file: "gone-browser.desktop".to_string(), args: None };
        let custom = BrowserRef { desktop_file: "custom:Work".to_string(), args: None };
        let line = |pattern: &str, browser: &BrowserRef, installed| {
            gone_line(&gone_rule(pattern, browser.clone()), installed)
        };
        assert_eq!(
            line("example.org", &firefox("--profile /x"), Some("Firefox")),
            "Your rule for example.org opens a Firefox profile that Silo can't find."
        );
        assert_eq!(
            line("ext:pdf", &gone, None),
            "Your rule for .pdf files opens a browser that Silo can't find: gone-browser."
        );
        assert_eq!(
            line("contains:foo", &gone, None),
            "Your rule for links containing foo opens a browser that Silo can't find: gone-browser."
        );
        assert_eq!(
            line("example.org", &custom, None),
            "Your rule for example.org opens a browser that Silo can't find: Work."
        );
        assert_eq!(
            gone_line(&Gone::Fallback { browser: firefox("--profile /x"), listed: true }, Some("Firefox")),
            "Links that no rule matches go to a Firefox profile that Silo can't find."
        );
        let opera = |name| line("a.com", &firefox("--profile /x"), Some(name));
        assert_eq!(opera("Opera"), "Your rule for a.com opens an Opera profile that Silo can't find.");
        assert_eq!(
            gone_line(&Gone::Fallback { browser: firefox("--profile /x"), listed: true }, Some("Ungoogled Chromium")),
            "Links that no rule matches go to an Ungoogled Chromium profile that Silo can't find."
        );
        assert_eq!(
            gone_line(&Gone::Fallback { browser: gone, listed: false }, None),
            "Links that no rule matches go to a browser that Silo can't find: gone-browser."
        );
    }

    // -- saving a rule --

    #[test]
    fn a_choice_for_a_rule_whose_browser_is_gone_takes_that_rule() {
        for broken in ["github.com/gist", "contains:gist"] {
            let mut config = Config {
                rules: vec![
                    rule("a.com"),
                    Rule { pattern: broken.to_string(), browser: Some(target("gone")) },
                    rule("c.com"),
                ],
                ..Config::default()
            };
            let gone = asks(destination(&config, &[found("b")], "github.com", "/gist/abc"));

            put_choice(&mut config.rules, gone.as_ref(), "github.com", target("b"));

            assert_eq!(patterns(&config.rules), ["a.com", broken, "c.com"]);
            let next = destination(&config, &[found("b")], "github.com", "/gist/abc");
            assert_eq!(opened(next), Some("b".to_string()));
        }
    }

    #[test]
    fn a_choice_with_no_broken_rule_saves_a_rule_for_the_link() {
        let mut rules = vec![rule("a.com")];
        let fallback = Gone::Fallback { browser: target("gone"), listed: true };

        put_choice(&mut rules, Some(&fallback), "b.com", target("b"));
        put_choice(&mut rules, None, "c.com", target("b"));
        // a rule changed since the picker opened is left as it now is
        let stale = gone_rule("a.com", target("gone"));
        put_choice(&mut rules, Some(&stale), "d.com", target("b"));

        assert_eq!(patterns(&rules), ["a.com", "b.com", "c.com", "d.com"]);
    }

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
    fn the_filter_finds_a_rule_by_its_pattern_as_read() {
        assert!(matches_filter("xn--mnchen-3ya.de", "Brave", "münchen"));
        assert!(matches_filter("*.xn--mnchen-3ya.de", "Brave", "MÜNCHEN"));
        assert!(matches_filter("e.org/my%20docs", "Brave", "my docs"));
        assert!(matches_filter("xn--mnchen-3ya.de", "Brave", "xn--"));
        assert!(!matches_filter("xn--mnchen-3ya.de", "Brave", "berlin"));
        assert!(matches_filter("e.org/my%20docs/*", "Brave", "my docs/*"));
        assert!(matches_filter("xn--mnchen-3ya.de/*", "Brave", "münchen.de/*"));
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
        let Route::Open(opened) = destination(&config, &[], "work.test", "/") else {
            panic!("not opened")
        };
        assert_eq!(opened.display_name, "Work");
    }

    // -- contains: rules --

    fn processed(url: &str) -> (String, String) {
        let p = crate::url::process_url(url);
        (p.domain.unwrap_or_default(), p.path)
    }

    fn link_matches(url: &str, pattern: &str) -> bool {
        let (domain, path) = processed(url);
        url_matches(&domain, &path, pattern)
    }

    #[test]
    fn contains_matches_text_in_the_domain() {
        assert!(url_matches("foo.example.org", "/", "contains:foo"));
        assert!(url_matches("example.org", "/", "contains:ample.o"));
        assert!(!url_matches("bar.example.org", "/", "contains:foo"));
    }

    #[test]
    fn contains_matches_text_in_the_path() {
        assert!(url_matches("example.org", "/x/foo/y", "contains:foo"));
        assert!(url_matches("github.com", "/gist/abc", "contains:github.com/gist"));
        assert!(url_matches("github.com", "/gist/abc", "contains:com/gist"));
        assert!(!url_matches("github.com", "/other", "contains:github.com/gist"));
    }

    #[test]
    fn contains_ignores_case_both_ways() {
        assert!(url_matches("example.org", "/FOO", "contains:Foo"));
        assert!(url_matches("example.org", "/foo", "contains:FOO"));
        assert!(url_matches("Foo.Example.org", "/", "contains:foo"));
        assert!(url_matches("example.org", "/foo", "Contains:foo"));
        assert!(url_matches("example.org", "/foo", "CONTAINS:foo"));
    }

    #[test]
    fn contains_does_not_look_at_the_query() {
        assert!(link_matches("https://example.org/a/foo?x=1", "contains:foo"));
        assert!(!link_matches("https://example.org/a?x=foo#foo", "contains:foo"));
        assert!(link_matches("https://example.org/a?x=foo#foo", "contains:/a"));
        assert!(!link_matches("https://duckduckgo.com/?q=foo", "contains:foo"));
    }

    #[test]
    fn contains_does_not_see_the_scheme_or_the_port() {
        assert!(link_matches("https://example.org:8080/x", "contains:example.org/x"));
        assert!(!link_matches("https://example.org:8080/", "contains:8080"));
        assert!(!link_matches("https://example.org:8080/", "contains:https"));
        assert!(!link_matches("https://example.org/", "contains:org:"));
    }

    #[test]
    fn contains_reads_a_percent_encoded_path() {
        let url = "https://e.org/my%20docs/caf%C3%A9";
        assert!(link_matches(url, "contains:my docs"));
        assert!(link_matches(url, "contains:café"));
        assert!(link_matches(url, "contains:docs/caf"));
        assert!(!link_matches(url, "contains:my%20docs"));
    }

    #[test]
    fn an_encoded_slash_question_mark_or_hash_is_not_read_as_one() {
        assert!(url_matches("x.org", "/a%2fgist%2fb", "contains:a%2fgist"));
        assert!(!url_matches("x.org", "/a%2fgist%2fb", "contains:a/gist"));
        assert!(!url_matches("x.org", "/a%3fx", "contains:?x"));
        assert!(!url_matches("x.org", "/a%23x", "contains:#x"));
        assert!(url_matches("x.org", "/a%2Fb", "contains:a%2fb"));
        assert!(url_matches("x.org", "/a/b%20c", "contains:a/b c"));
    }

    #[test]
    fn a_control_character_in_a_path_is_not_an_encoded_slash() {
        // %01 followed by the text 2f decodes to a control character and 2f
        assert!(!url_matches("x.org", "/a%012fb", "contains:%2f"));
        assert!(url_matches("x.org", "/a%2fb%012f", "contains:%2f"));
    }

    #[test]
    fn contains_reads_a_domain_written_in_its_own_letters() {
        let (domain, path) = processed("https://münchen.example/x");
        assert!(domain.starts_with("xn--"));
        assert!(url_matches(&domain, &path, "contains:münchen"));
        assert!(url_matches(&domain, &path, "contains:münchen.example/x"));
        assert!(url_matches(&domain, &path, "contains:xn--"));
        assert!(!url_matches(&domain, &path, "contains:berlin"));
        assert!(link_matches("https://example.org/münchen", "contains:münchen"));
    }

    // -- domain and path rules in the person's own letters --

    #[test]
    fn a_domain_rule_matches_however_the_domain_is_written() {
        for link in ["https://münchen.de/x", "https://xn--mnchen-3ya.de/x", "https://WWW.MÜNCHEN.de/x"] {
            // mu\u{308} is a u followed by a combining diaeresis
            for pattern in ["münchen.de", "MÜNCHEN.de", "xn--mnchen-3ya.de", "mu\u{308}nchen.de", "münchen.de/x"] {
                assert!(link_matches(link, pattern), "{pattern} did not match {link}");
            }
        }
        assert!(link_matches("https://a.münchen.de/", "*.münchen.de"));
        assert!(link_matches("https://a.münchen.de/", "*.xn--mnchen-3ya.de"));
        assert!(!link_matches("https://münchen.de/", "*.münchen.de"));
        assert!(!link_matches("https://munchen.de/", "münchen.de"));
        assert!(!link_matches("https://evilmünchen.de/", "münchen.de"));
    }

    #[test]
    fn a_path_rule_matches_with_the_path_encoded_or_read() {
        let link = "https://e.org/My%20Docs/caf%C3%A9/a.pdf";
        for pattern in [
            "e.org/my docs",
            "e.org/my%20docs",
            "e.org/My Docs/café",
            "e.org/my%20docs/caf%C3%A9",
            "e.org/my docs/*",
            "e.org/my docs/café/*",
        ] {
            assert!(link_matches(link, pattern), "{pattern} did not match");
        }
        assert!(!link_matches(link, "e.org/my doc"));
        assert!(!link_matches(link, "e.org/my docs/café/a.pdf/*"));
        // an encoded slash is part of a name, not a place where the path divides
        assert!(!link_matches("https://e.org/a%2Fb", "e.org/a/b"));
        assert!(!link_matches("https://e.org/a%2Fb/c", "e.org/a"));
        assert!(link_matches("https://e.org/a%2Fb", "e.org/a%2fb"));
    }

    #[test]
    fn escapes_that_are_not_text_are_told_apart() {
        assert!(link_matches("https://e.org/my%20caf%E9", "e.org/my caf%e9"));
        assert!(!link_matches("https://e.org/caf%E8", "e.org/caf%e9"));
        assert!(!link_matches("https://e.org/caf%FF", "e.org/caf%e9"));
        assert!(!link_matches("https://e.org/x.%E8", "ext:%e9"));
        assert!(link_matches("https://e.org/caf%E9", "contains:caf%e9"));
    }

    #[test]
    fn an_encoded_asterisk_in_a_path_rule_is_not_the_wildcard() {
        assert!(link_matches("https://e.org/wiki/%2A", "e.org/wiki/%2a"));
        assert!(!link_matches("https://e.org/wiki/Anything", "e.org/wiki/%2a"));
    }

    #[test]
    fn two_spellings_of_one_rule_are_one_rule() {
        for (first, second) in [
            ("münchen.de", "xn--mnchen-3ya.de"),
            ("*.münchen.de", "*.xn--mnchen-3ya.de"),
            ("e.org/my docs", "e.org/my%20docs"),
            ("e.org/café/*", "e.org/caf%C3%A9/*"),
            ("ext:résumé", "ext:r%C3%A9sum%C3%A9"),
        ] {
            let mut rules = vec![rule(first), rule("a.com")];
            put_rule(&mut rules, None, exception_rule(second));
            assert_eq!(patterns(&rules), [second, "a.com"]);
        }
        // the wildcard and an encoded asterisk are two rules
        let mut rules = vec![rule("e.org/wiki/*")];
        put_rule(&mut rules, None, rule("e.org/wiki/%2A"));
        assert_eq!(rules.len(), 2);
    }

    #[test]
    fn an_edited_rule_leaves_no_other_spelling_to_take_its_links() {
        let typed = rule("münchen.de");
        let saved = rule("xn--mnchen-3ya.de");
        let mut rules = vec![typed, saved.clone(), rule("a.com")];
        put_rule(&mut rules, Some((1, &saved)), exception_rule("xn--mnchen-3ya.de"));
        assert_eq!(patterns(&rules), ["xn--mnchen-3ya.de", "a.com"]);
        assert!(rules[0].browser.is_none());
    }

    #[test]
    fn a_pasted_address_with_a_byte_that_is_not_text_matches_its_link() {
        let url = "https://e.org/my%20caf%E9";
        let saved = clean_pattern(&format!("contains:{url}"));
        assert_eq!(saved, "contains:e.org/my caf%E9");
        assert!(link_matches(url, &saved));
        assert_eq!(clean_pattern(&saved), saved);
    }

    #[test]
    fn an_extension_rule_matches_an_accented_extension() {
        assert!(link_matches("file:///home/a/x.r%C3%A9sum%C3%A9", "ext:résumé"));
        assert!(link_matches("https://e.org/x.r%C3%A9sum%C3%A9", "ext:RÉSUMÉ"));
        assert!(!link_matches("https://e.org/x.resume", "ext:résumé"));
    }

    #[test]
    fn contains_reads_a_decoded_capital() {
        assert!(link_matches("https://e.org/caf%C3%89", "contains:café"));
        assert!(link_matches("https://e.org/caf%C3%89", "contains:CAFÉ"));
    }

    #[test]
    fn a_contains_with_no_text_matches_nothing() {
        assert!(url_matches("example.org", "/foo", "contains:foo"));
        for pattern in ["contains:", "contains:   ", "CONTAINS:", "Contains:\t"] {
            assert!(!url_matches("example.org", "/", pattern), "{pattern}");
            assert!(!url_matches("", "", pattern), "{pattern}");
            assert!(!url_matches("", "/home/fred/notes.txt", pattern), "{pattern}");
            assert!(!url_matches("example.org", "/contains:", pattern), "{pattern}");
        }
        // a rule whose text is only a space inside is not text either
        assert!(!url_matches("example.org", "/a b", "contains: "));
    }

    #[test]
    fn contains_text_is_trimmed_and_keeps_inner_spaces() {
        assert!(url_matches("example.org", "/foo", "contains: foo "));
        assert!(url_matches("example.org", "/my%20docs", "contains:my docs"));
        assert!(!url_matches("example.org", "/mydocs", "contains:my docs"));
    }

    #[test]
    fn contains_with_a_slash_is_not_read_as_a_domain() {
        assert!(url_matches("github.com", "/gist", "contains:github.com/gist"));
        assert!(url_matches("github.com", "/gist/x", "contains:/gist/"));
        // an ordinary path rule is unchanged
        assert!(url_matches("github.com", "/gist/x", "github.com/gist"));
        assert!(!url_matches("github.com", "/gists", "github.com/gist"));
    }

    #[test]
    fn contains_text_is_literal() {
        assert!(!url_matches("foo.org", "/", "contains:*foo*"));
        assert!(!url_matches("foo.org", "/", "contains:foo*"));
        assert!(url_matches("example.org", "/a*b", "contains:a*b"));
    }

    #[test]
    fn a_wrapped_link_is_checked_by_where_it_goes() {
        let safelinks = "https://eur01.safelinks.protection.outlook.com/?url=https%3A%2F%2Ffoo.example.org%2Fx&data=1";
        assert!(link_matches(safelinks, "contains:foo.example"));
        assert!(!link_matches(safelinks, "contains:safelinks"));
        assert!(!link_matches(safelinks, "contains:outlook"));

        let elsewhere = "https://eur01.safelinks.protection.outlook.com/foo/?url=https%3A%2F%2Fother.org%2F";
        assert!(!link_matches(elsewhere, "contains:foo"));
        assert!(link_matches(elsewhere, "contains:other.org"));

        let nested = "https://eur01.safelinks.protection.outlook.com/?url=https%3A%2F%2Fwww.google.com%2Furl%3Fq%3Dhttps%253A%252F%252Ffoo.example.org%252F";
        assert!(link_matches(nested, "contains:foo.example"));
        assert!(!link_matches(nested, "contains:google"));
    }

    #[test]
    fn contains_matches_a_file_path() {
        assert!(url_matches("", "/home/fred/notes.txt", "contains:notes"));
        assert!(link_matches("file:///tmp/foo-notes.txt", "contains:notes"));
        assert!(!link_matches("file:///tmp/foo-notes.txt", "contains:other"));
    }

    #[test]
    fn the_first_matching_rule_wins_whatever_its_kind() {
        let a = Rule { pattern: "contains:foo".into(), browser: Some(target("a")) };
        let b = Rule { pattern: "github.com".into(), browser: Some(target("b")) };
        let rules = vec![a.clone(), b.clone()];
        assert_eq!(find_matching_rule(&rules, "github.com", "/foo"), Some(&a));
        let rules = vec![b.clone(), a.clone()];
        assert_eq!(find_matching_rule(&rules, "github.com", "/foo"), Some(&b));
        assert_eq!(find_matching_rule(&rules, "github.com", "/bar"), Some(&b));
        assert_eq!(find_matching_rule(&rules, "gitlab.com", "/foo"), Some(&a));
    }

    fn contains_config(pattern: &str, browser: Option<BrowserRef>) -> Config {
        Config {
            rules: vec![Rule { pattern: pattern.to_string(), browser }],
            fallback_browser: Some(target("b")),
            ..Config::default()
        }
    }

    fn goes_to_path(config: &Config, domain: &str, path: &str) -> Option<String> {
        let detected = [found("a"), found("b"), found("c")];
        opened(destination(config, &detected, domain, path))
    }

    #[test]
    fn a_contains_rule_opens_its_browser_and_leaves_other_links_to_the_fallback() {
        let config = contains_config("contains:foo", Some(target("a")));
        assert_eq!(goes_to_path(&config, "x.org", "/foo"), Some("a".to_string()));
        assert_eq!(goes_to_path(&config, "x.org", "/bar"), Some("b".to_string()));
    }

    #[test]
    fn a_contains_rule_with_no_browser_asks_for_the_picker() {
        let config = contains_config("contains:foo", None);
        assert_eq!(goes_to_path(&config, "x.org", "/foo"), None);
        assert_eq!(goes_to_path(&config, "x.org", "/bar"), Some("b".to_string()));
    }

    #[test]
    fn a_contains_rule_whose_browser_is_gone_is_stale_and_asks() {
        let config = contains_config("contains:foo", Some(target("gone")));
        assert_eq!(goes_to_path(&config, "x.org", "/foo"), None);
        let detected = [found("a"), found("b")];
        assert_eq!(find_stale_rules(&config.rules, &detected).len(), 1);
    }

    #[test]
    fn a_contains_rule_opens_a_hidden_browser() {
        let mut config = hiding_a_and_b();
        config.rules[0].pattern = "contains:ruled".to_string();
        assert_eq!(goes_to_path(&config, "x.org", "/ruled"), Some("a".to_string()));
        assert_eq!(goes_to_path(&config, "x.org", "/other"), Some("b".to_string()));
    }

    #[test]
    fn a_new_domain_rule_goes_ahead_of_an_earlier_contains_rule_that_catches_it() {
        let mut rules = vec![rule("a.com"), rule("contains:foo")];
        put_rule(&mut rules, None, rule("foo.org"));
        assert_eq!(patterns(&rules), ["a.com", "foo.org", "contains:foo"]);

        let mut rules = vec![rule("a.com"), rule("contains:foo")];
        put_rule(&mut rules, None, rule("github.com/foo"));
        assert_eq!(patterns(&rules), ["a.com", "github.com/foo", "contains:foo"]);

        let mut rules = vec![rule("a.com"), rule("contains:foo")];
        put_rule(&mut rules, None, rule("bar.org"));
        assert_eq!(patterns(&rules), ["a.com", "contains:foo", "bar.org"]);
    }

    #[test]
    fn a_new_contains_rule_goes_last_unless_a_shorter_one_holds_its_text() {
        let mut rules = vec![rule("contains:fo"), rule("github.com")];
        put_rule(&mut rules, None, rule("contains:foo"));
        assert_eq!(patterns(&rules), ["contains:foo", "contains:fo", "github.com"]);

        let mut rules = vec![rule("github.com"), rule("a.com")];
        put_rule(&mut rules, None, rule("contains:foo"));
        assert_eq!(patterns(&rules), ["github.com", "a.com", "contains:foo"]);

        // an ext: rule that catches a text ending in its extension
        let mut rules = vec![rule("ext:pdf"), rule("a.com")];
        put_rule(&mut rules, None, rule("contains:report.pdf"));
        assert_eq!(patterns(&rules), ["contains:report.pdf", "ext:pdf", "a.com"]);
    }

    #[test]
    fn a_new_contains_rule_goes_ahead_of_a_domain_rule_that_would_catch_its_links() {
        let mut rules = vec![rule("a.com"), rule("github.com")];
        put_rule(&mut rules, None, rule("contains:github.com/gist"));
        assert_eq!(patterns(&rules), ["a.com", "contains:github.com/gist", "github.com"]);
        let found = find_matching_rule(&rules, "github.com", "/gist/abc").unwrap();
        assert_eq!(found.pattern, "contains:github.com/gist");

        let mut rules = vec![rule("foo.example.org"), rule("a.com")];
        put_rule(&mut rules, None, rule("contains:foo.example.org"));
        assert_eq!(patterns(&rules), ["contains:foo.example.org", "foo.example.org", "a.com"]);

        let mut rules = vec![rule("*.corp.com/internal"), rule("a.com")];
        put_rule(&mut rules, None, rule("contains:x.corp.com/internal/wiki"));
        assert_eq!(
            patterns(&rules),
            ["contains:x.corp.com/internal/wiki", "*.corp.com/internal", "a.com"]
        );

        // a word that no earlier rule can hold stays last
        let mut rules = vec![rule("github.com/gist"), rule("a.com")];
        put_rule(&mut rules, None, rule("contains:corp"));
        assert_eq!(patterns(&rules), ["github.com/gist", "a.com", "contains:corp"]);
    }

    #[test]
    fn a_new_contains_rule_goes_ahead_of_a_subdomain_or_www_rule_that_would_catch_it() {
        let mut rules = vec![rule("*.github.com"), rule("a.com")];
        put_rule(&mut rules, None, rule("contains:github.com/gist"));
        assert_eq!(patterns(&rules), ["contains:github.com/gist", "*.github.com", "a.com"]);

        let mut rules = vec![rule("www.github.com"), rule("a.com")];
        put_rule(&mut rules, None, rule("contains:github.com/gist"));
        assert_eq!(patterns(&rules), ["contains:github.com/gist", "www.github.com", "a.com"]);
    }

    #[test]
    fn the_same_contains_text_twice_is_one_rule() {
        let mut rules = vec![rule("contains:foo"), rule("a.com")];
        put_rule(&mut rules, None, exception_rule("contains:foo"));
        assert_eq!(patterns(&rules), ["contains:foo", "a.com"]);
        assert!(rules[0].browser.is_none());
    }

    #[test]
    fn an_edited_contains_rule_keeps_its_place() {
        let mut rules = vec![rule("a.com"), rule("contains:foo"), rule("c.com")];
        put_rule(&mut rules, Some((1, &rule("contains:foo"))), rule("contains:foobar"));
        assert_eq!(patterns(&rules), ["a.com", "contains:foobar", "c.com"]);
    }

    #[test]
    fn a_pattern_in_other_capitals_is_the_same_rule() {
        let mut rules = vec![rule("contains:foo"), rule("a.com")];
        put_rule(&mut rules, None, exception_rule("contains:Foo"));
        assert_eq!(patterns(&rules), ["contains:Foo", "a.com"]);

        let mut rules = vec![rule("GitHub.com"), rule("a.com")];
        put_rule(&mut rules, None, rule("github.com"));
        assert_eq!(patterns(&rules), ["github.com", "a.com"]);

        let mut rules = vec![rule("a.com"), rule("contains:foo")];
        put_rule(&mut rules, Some((1, &rule("contains:foo"))), exception_rule("contains:FOO"));
        assert_eq!(patterns(&rules), ["a.com", "contains:FOO"]);
    }

    #[test]
    fn the_filter_lists_contains_rules() {
        assert!(matches_filter("contains:foo", "Brave", "contains"));
        assert!(matches_filter("contains:foo", "Brave", "foo"));
        assert!(!matches_filter("github.com", "Brave", "contains"));
    }

    #[test]
    fn a_contains_stand_in_for_ordering_is_the_text_and_not_a_domain() {
        // the rule's text holds a slash: it must not be split into a domain
        // "contains:foo" and a path
        let rules = vec![rule("contains:foo")];
        assert_eq!(first_catching(&rules, "contains:foo/bar"), Some(0));
        assert_eq!(first_catching(&rules, "contains:bar/baz"), None);
        let rules = vec![rule("github.com/foo")];
        assert_eq!(first_catching(&rules, "contains:foo/bar"), None);
        // no text: nothing catches it and it catches nothing
        let rules = vec![rule("contains:"), rule("contains:foo")];
        assert_eq!(first_catching(&rules, "contains:"), None);
        assert_eq!(first_catching(&rules, "contains:   "), None);
    }

    // -- cleaning and checking what the dialog is given --

    /// What the dialog's inline clean-up gave for every form before
    /// `clean_pattern` took it over.
    fn old_clean(raw: &str) -> String {
        let raw = raw.trim().to_string();
        raw.strip_prefix("https://")
            .or_else(|| raw.strip_prefix("http://"))
            .unwrap_or(&raw)
            .to_string()
    }

    #[test]
    fn clean_pattern_trims_a_contains_rule_and_writes_its_prefix_in_lower_case() {
        assert_eq!(clean_pattern("Contains: Foo "), "contains:Foo");
        assert_eq!(clean_pattern("  CONTAINS:  "), "contains:");
        assert_eq!(clean_pattern("contains:my docs"), "contains:my docs");
        assert_eq!(clean_pattern("  contains:foo/bar  "), "contains:foo/bar");
    }

    #[test]
    fn clean_pattern_reduces_a_pasted_address_after_contains_to_what_is_matched() {
        for (typed, saved) in [
            ("contains:https://foo.com:8080/x?q=1", "contains:foo.com/x"),
            ("contains:http://foo.com/x#top", "contains:foo.com/x"),
            ("contains:HTTPS://Foo.com/X", "contains:Foo.com/X"),
            ("contains:foo.com:8080", "contains:foo.com"),
            ("contains:foo.com:8080/a", "contains:foo.com/a"),
            ("contains:foo.com?q=foo", "contains:foo.com"),
            ("contains:a.b/c?q=1#x", "contains:a.b/c"),
            // a ? or # in text that is not an address is part of the text
            ("contains:C#/docs", "contains:C#/docs"),
            ("contains:what?", "contains:what?"),
            ("contains:a#b", "contains:a#b"),
            ("contains:search?q=foo", "contains:search?q=foo"),
            // an escape left after decoding stays as typed, so saving again
            // changes nothing
            ("contains:a%2520b", "contains:a%2520b"),
            ("contains:%FF", "contains:%FF"),
            ("contains:time:12", "contains:time:12"),
            ("contains:Category:2024", "contains:Category:2024"),
            ("contains:localhost:8080/x", "contains:localhost/x"),
            ("contains:%2541", "contains:%2541"),
            ("contains:my%20docs", "contains:my docs"),
            ("contains:caf%C3%A9", "contains:café"),
            ("contains:%C3%89cole", "contains:École"),
            ("  Contains:  https://foo.com/x  ", "contains:foo.com/x"),
            ("contains:ftp://foo.com", "contains:foo.com"),
            ("contains:a%2fb", "contains:a%2fb"),
            // not an address: kept as typed
            ("contains:foo", "contains:foo"),
            ("contains:v:8080x", "contains:v:8080x"),
            ("contains:/a:80/b", "contains:/a:80/b"),
            ("contains:a:b/c", "contains:a:b/c"),
        ] {
            assert_eq!(clean_pattern(typed), saved, "{typed}");
        }
    }

    #[test]
    fn a_pasted_address_after_contains_that_leaves_no_text_is_the_empty_line() {
        for typed in ["contains:https://", "contains:https://?q=1", "contains:https://#x"] {
            let saved = clean_pattern(typed);
            assert_eq!(saved, "contains:", "{typed}");
            assert!(pattern_problem(&saved).unwrap().starts_with("Type the text"));
        }
    }

    #[test]
    fn a_cleaned_pattern_matches_the_link_it_was_pasted_from() {
        for url in [
            "https://foo.com:8080/x?q=1",
            "http://foo.com/x#top",
            "https://example.org/my%20docs/caf%C3%A9",
        ] {
            let saved = clean_pattern(&format!("contains:{url}"));
            assert!(link_matches(url, &saved), "{saved} did not match {url}");
            assert_eq!(pattern_problem(&saved), None, "{saved}");
        }
    }

    #[test]
    fn what_the_dialog_checks_is_what_it_saves() {
        for typed in [
            "contains:https://foo.com:8080/x?q=1",
            "Contains: Foo ",
            "contains:my%20docs",
            "HTTPS://Github.com/gist",
            "  http://x.com/p ",
            "*foo*",
            "ext:.pdf",
            "contains:*",
            "contains:%2a",
            "contains:a%2520b",
            "contains:%2541",
            "contains:C#/docs",
            "contains:foo.com/x?a=%2541",
            "",
        ] {
            let (saved, problem) = checked_pattern(typed);
            // saving the rule again, as an edit does, changes nothing and
            // finds the same problem
            assert_eq!(checked_pattern(&saved), (saved.clone(), problem), "{typed:?}");
        }
    }

    #[test]
    fn clean_pattern_takes_off_a_scheme_in_any_case() {
        assert_eq!(clean_pattern("HTTPS://Github.com/gist"), "Github.com/gist");
        assert_eq!(clean_pattern("Http://x.com"), "x.com");
    }

    #[test]
    fn clean_pattern_leaves_the_other_forms_as_they_were() {
        for raw in [
            "https://github.com/",
            "http://x.com/p",
            " *.corp.com ",
            "ext:html",
            "github.com/gist/*",
            "github.com",
            "*foo*",
            "",
            "   ",
        ] {
            assert_eq!(clean_pattern(raw), old_clean(raw), "{raw:?}");
        }
    }

    #[test]
    fn a_star_that_cannot_work_is_a_problem_and_never_matched_anything() {
        let cases = [
            ("*foo*", "foo.org", "/"),
            ("foo*", "foo.org", "/"),
            ("*", "foo.org", "/"),
            ("*.*.com", "a.b.com", "/"),
            ("*.foo.*", "x.foo.org", "/"),
            ("github.com/*/issues", "github.com", "/a/issues"),
            ("github.com/gist*", "github.com", "/gistx"),
            ("contains:*foo*", "foo.org", "/"),
            ("ext:*", "x.org", "/a.pdf"),
            ("ext:*.pdf", "x.org", "/a.pdf"),
        ];
        for (pattern, domain, path) in cases {
            assert!(!url_matches(domain, path, pattern), "{pattern} matched");
            assert!(pattern_problem(pattern).is_some(), "{pattern} has no problem");
        }
    }

    #[test]
    fn the_star_line_takes_its_word_from_what_was_typed() {
        let star = |word: &str| {
            format!(
                "A * only works at the start, as in *.corp.com, or at the end of a path, as in github.com/gist/*. To match {word} anywhere in a link, use contains:{word}"
            )
        };
        assert_eq!(pattern_problem("*foo*"), Some(star("foo")));
        assert_eq!(pattern_problem("foo*"), Some(star("foo")));
        assert_eq!(pattern_problem("*.corp.*"), Some(star("corp")));
        assert_eq!(pattern_problem("*Corp*"), Some(star("Corp")));
        assert_eq!(pattern_problem("* foo *"), Some(star("foo")));
        assert_eq!(pattern_problem("*.google.com/*/x"), Some(star("foo")));
        assert_eq!(pattern_problem("*"), Some(star("foo")));
        assert_eq!(pattern_problem("github.com/*/issues"), Some(star("foo")));
        assert_eq!(pattern_problem("*..*"), Some(star("foo")));

        let contains_star = |word: &str| {
            format!("contains: looks for exactly what you type, so leave out the *. For example contains:{word}")
        };
        assert_eq!(pattern_problem("contains:*foo*"), Some(contains_star("foo")));
        assert_eq!(pattern_problem("contains:*corp*"), Some(contains_star("corp")));
        assert_eq!(pattern_problem("contains:a*b"), Some(contains_star("foo")));
        assert_eq!(pattern_problem("contains:*"), Some(contains_star("foo")));
    }

    #[test]
    fn only_one_problem_shows_and_the_empty_contains_comes_first() {
        let empty = "Type the text to look for after contains:, for example contains:foo";
        assert_eq!(pattern_problem("contains:"), Some(empty.to_string()));
        assert_eq!(pattern_problem("contains:   "), Some(empty.to_string()));
        assert_eq!(pattern_problem("CONTAINS:"), Some(empty.to_string()));
        assert!(pattern_problem("contains:*").unwrap().starts_with("contains: looks for"));
        let ext = "ext: takes just the extension, for example ext:pdf";
        assert_eq!(pattern_problem("ext:*.pdf"), Some(ext.to_string()));
        assert_eq!(pattern_problem("ext:*"), Some(ext.to_string()));
        assert_eq!(pattern_problem("EXT:*"), Some(ext.to_string()));
        for never in ["ext:.pdf", "ext:", "ext:  ", "EXT:.PDF", "ext: pdf", "ext:p df"] {
            assert_eq!(pattern_problem(never), Some(ext.to_string()), "{never}");
            assert!(!url_matches("x.org", "/a.pdf", never), "{never} matched");
        }
        assert_eq!(pattern_problem("ext:pdf"), None);
    }

    #[test]
    fn the_stars_that_work_are_not_problems_and_do_match() {
        let working = [
            ("*.corp.com", "a.corp.com", "/"),
            ("github.com/gist/*", "github.com", "/gist/abc"),
            ("*.corp.com/internal/*", "a.corp.com", "/internal/x"),
            ("*.corp.com/*", "a.corp.com", "/x"),
        ];
        for (pattern, domain, path) in working {
            assert!(url_matches(domain, path, pattern), "{pattern} did not match");
            assert_eq!(pattern_problem(pattern), None, "{pattern}");
        }
        for pattern in [
            "github.com/gist",
            "github.com",
            "ext:pdf",
            "contains:foo",
            "contains:foo/bar",
            "",
        ] {
            assert_eq!(pattern_problem(pattern), None, "{pattern}");
        }
        assert_eq!(pattern_problem(&clean_pattern(" Contains: Foo ")), None);
    }
}
