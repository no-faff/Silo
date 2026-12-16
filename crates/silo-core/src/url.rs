/// Lowercased domain from a URL, or None if unparseable.
pub fn extract_domain(input: &str) -> Option<String> {
    let parsed = url::Url::parse(input).ok()?;
    let host = parsed.host_str()?;
    Some(host.to_lowercase())
}

/// Office document type detected from a URL's file extension.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OfficeDocType {
    Spreadsheet,
    Document,
    Presentation,
}

/// Result of URL processing: redirect unwrapping + domain/path extraction.
#[derive(Debug, Clone)]
pub struct ProcessedUrl {
    pub original_url: String,
    pub final_url: String,
    pub domain: Option<String>,
    pub path: String,
    pub was_redirected: bool,
    pub office_doc: Option<OfficeDocType>,
}

/// Single entry point for URL processing. Unwraps redirects, extracts domain
/// and path, detects Office documents.
pub fn process_url(input: &str) -> ProcessedUrl {
    let final_url = unwrap_redirects(input);
    let was_redirected = final_url != input;

    let (domain, path, office_doc) = match url::Url::parse(&final_url) {
        Ok(parsed) => {
            let domain = parsed.host_str().map(|h| h.to_lowercase());
            let path = parsed.path().to_lowercase();
            let office_doc = detect_office_document(&path);
            (domain, path, office_doc)
        }
        Err(_) => (None, String::new(), None),
    };

    ProcessedUrl {
        original_url: input.to_string(),
        final_url,
        domain,
        path,
        was_redirected,
        office_doc,
    }
}

/// Recursively unwraps redirect wrappers (SafeLinks, Google redirect).
/// Returns the innermost URL, or the original if no wrappers detected.
fn unwrap_redirects(input: &str) -> String {
    let mut current = input.to_string();

    for _ in 0..10 {
        match try_unwrap(&current) {
            Some(inner) => current = inner,
            None => break,
        }
    }

    current
}

/// Attempts a single unwrap pass. Returns the inner URL if a known redirect
/// wrapper was detected, or None if the URL is not a redirect.
fn try_unwrap(raw: &str) -> Option<String> {
    let parsed = url::Url::parse(raw).ok()?;
    let host = parsed.host_str()?.to_lowercase();

    // Outlook SafeLinks
    if host.ends_with("safelinks.protection.outlook.com") {
        let inner = parsed
            .query_pairs()
            .find(|(k, _)| k == "url")
            .map(|(_, v)| v.to_string())?;
        if is_web_address(&inner) {
            return Some(inner);
        }
    }

    // Google redirect (google.com and Google's country domains).
    // The destination is in q=, or in url= when q= holds no web address, as q=
    // can be empty or hold search words. Only a web address is taken.
    if is_google_host(&host) && parsed.path() == "/url" {
        let value = |name: &str| {
            parsed
                .query_pairs()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.to_string())
                .filter(|v| is_web_address(v))
        };
        return value("q").or_else(|| value("url"));
    }

    None
}

/// Whether the host is google.com, google.cat or a country domain such as
/// google.de, google.co.uk or google.com.au, or a subdomain of one. A host
/// that only has a "google" label, such as google.example.net, is not.
fn is_google_host(host: &str) -> bool {
    let labels: Vec<&str> = host.trim_end_matches('.').split('.').collect();
    let Some(at) = labels.iter().rposition(|label| *label == "google") else {
        return false;
    };
    let country = |label: &str| label.len() == 2 && label.bytes().all(|b| b.is_ascii_lowercase());
    match labels[at + 1..] {
        ["com" | "cat"] => true,
        [cc] => country(cc),
        ["co" | "com", cc] => country(cc),
        _ => false,
    }
}

/// Whether the text is an http or https address as it stands. It is opened as
/// written, so a space before it or a missing // is not tidied away.
fn is_web_address(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://")) && url::Url::parse(text).is_ok()
}

/// The address for what Silo was started with: an absolute path becomes a
/// `file://` address, encoded so that a `#`, `?` or `%` in a name stays part of
/// the name. Anything else is left as it is.
pub fn address_of(arg: String) -> String {
    match url::Url::from_file_path(&arg) {
        Ok(address) => address.to_string(),
        Err(()) => arg,
    }
}

/// The same for an argument given in `folder`: a relative path that names a
/// file there is that file's address. A path, relative or whole, names the file
/// the system would open for it.
pub fn address_given_in(arg: String, folder: Option<&std::path::Path>) -> String {
    let path = !arg.contains("://") && !arg.starts_with('-');
    // joining leaves a whole path as it is
    let file = folder.filter(|_| path).map(|folder| folder.join(&arg)).filter(|f| f.is_file());
    let Some(mut file) = file else {
        return address_of(arg);
    };
    // an address drops `..` as text, which names another file when the folder
    // before it is a link, so the links are followed first
    if file.components().any(|c| c == std::path::Component::ParentDir)
        && let (Some(parent), Some(name)) = (file.parent(), file.file_name())
        && let Ok(parent) = parent.canonicalize()
    {
        file = parent.join(name);
    }
    url::Url::from_file_path(&file).map(String::from).unwrap_or(arg)
}

/// What the picker says about a local file, and the rule its "Always" saves.
#[derive(Debug)]
pub struct FileText {
    pub heading: Option<String>,
    pub hint: String,
    pub rule_pattern: String,
}

pub fn file_text(processed: &ProcessedUrl) -> FileText {
    // the name as it is on disk: `processed.path` is encoded and in lower case
    let on_disk = url::Url::parse(&processed.final_url)
        .ok()
        .and_then(|u| u.to_file_path().ok());
    let path = on_disk
        .as_deref()
        .unwrap_or_else(|| std::path::Path::new(processed.path.as_str()));
    let filename = path.file_name().map(|n| n.to_string_lossy().into_owned());
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase());
    // an extension the read form cannot match or the rule dialog would refuse,
    // such as one holding a # or a space, is saved encoded
    let saved = ext.clone().map(|ext| {
        let pattern = format!("ext:{ext}");
        let usable = crate::rule::url_matches("", &processed.path, &pattern)
            && crate::rule::pattern_problem(&pattern).is_none();
        match std::path::Path::new(processed.path.as_str()).extension() {
            Some(encoded) if !usable => encoded.to_string_lossy().into_owned(),
            _ => ext,
        }
    });
    FileText {
        heading: ext.as_ref().map(|e| format!(".{e} files")),
        hint: format!(
            "Choose a browser to open {}. Esc to close.",
            filename.as_deref().unwrap_or("Local file")
        ),
        rule_pattern: saved.map(|e| format!("ext:{e}")).unwrap_or_default(),
    }
}

/// Returns the Office document type if the URL path ends with a known
/// Office file extension.
fn detect_office_document(path: &str) -> Option<OfficeDocType> {
    // path is already lowercased by the caller
    if path.ends_with(".xlsx") || path.ends_with(".xls") || path.ends_with(".xlsm") {
        Some(OfficeDocType::Spreadsheet)
    } else if path.ends_with(".docx") || path.ends_with(".doc") || path.ends_with(".docm") {
        Some(OfficeDocType::Document)
    } else if path.ends_with(".pptx") || path.ends_with(".ppt") || path.ends_with(".pptm") {
        Some(OfficeDocType::Presentation)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // -- extract_domain (existing tests) --

    #[test]
    fn simple_https_url() {
        assert_eq!(
            extract_domain("https://github.com/no-faff/silo"),
            Some("github.com".to_string())
        );
    }

    #[test]
    fn http_url() {
        assert_eq!(
            extract_domain("http://example.com/page?q=1"),
            Some("example.com".to_string())
        );
    }

    #[test]
    fn url_with_port() {
        assert_eq!(
            extract_domain("https://localhost:8080/path"),
            Some("localhost".to_string())
        );
    }

    #[test]
    fn url_with_subdomain() {
        assert_eq!(
            extract_domain("https://mail.google.com"),
            Some("mail.google.com".to_string())
        );
    }

    #[test]
    fn uppercase_domain_lowercased() {
        assert_eq!(
            extract_domain("https://GitHub.COM/page"),
            Some("github.com".to_string())
        );
    }

    #[test]
    fn garbage_input() {
        assert_eq!(extract_domain("not a url"), None);
    }

    #[test]
    fn empty_input() {
        assert_eq!(extract_domain(""), None);
    }

    // -- SafeLinks unwrapping --

    #[test]
    fn safelinks_unwraps() {
        let wrapped = "https://eur02.safelinks.protection.outlook.com/?url=https%3A%2F%2Fexample.com%2Fpage&data=abc";
        let result = process_url(wrapped);
        assert!(result.was_redirected);
        assert_eq!(result.final_url, "https://example.com/page");
        assert_eq!(result.domain, Some("example.com".to_string()));
    }

    #[test]
    fn safelinks_missing_url_param() {
        let broken = "https://eur02.safelinks.protection.outlook.com/?data=abc";
        let result = process_url(broken);
        assert!(!result.was_redirected);
    }

    // -- Google redirect unwrapping --

    #[test]
    fn google_redirect_unwraps() {
        let wrapped = "https://www.google.com/url?q=https%3A%2F%2Fexample.com%2Fpage&sa=t";
        let result = process_url(wrapped);
        assert!(result.was_redirected);
        assert_eq!(result.final_url, "https://example.com/page");
    }

    #[test]
    fn google_regional_redirect_unwraps() {
        let wrapped = "https://www.google.co.uk/url?q=https%3A%2F%2Fexample.com&sa=t";
        let result = process_url(wrapped);
        assert!(result.was_redirected);
        assert_eq!(result.final_url, "https://example.com");
    }

    #[test]
    fn google_non_redirect_path() {
        let normal = "https://www.google.com/search?q=rust";
        let result = process_url(normal);
        assert!(!result.was_redirected);
    }

    #[test]
    fn evil_google_not_unwrapped() {
        let evil = "https://evilgoogle.com/url?q=https%3A%2F%2Fexample.com";
        let result = process_url(evil);
        assert!(!result.was_redirected);
    }

    #[test]
    fn google_url_parameter_unwraps_when_q_is_missing_or_empty() {
        for wrapped in [
            "https://www.google.com/url?sa=t&url=https%3A%2F%2Fexample.com%2Fpage&usg=x",
            "https://www.google.com/url?sa=t&rct=j&q=&esrc=s&url=https%3A%2F%2Fexample.com%2Fpage",
        ] {
            let result = process_url(wrapped);
            assert_eq!(result.final_url, "https://example.com/page", "{wrapped}");
            assert_eq!(result.domain, Some("example.com".to_string()), "{wrapped}");
        }
    }

    #[test]
    fn google_url_parameter_unwraps_beside_search_words_in_q() {
        let result = process_url("https://www.google.com/url?q=rust+book&url=https%3A%2F%2Fexample.com%2F");
        assert_eq!(result.final_url, "https://example.com/");
        let both = process_url("https://www.google.com/url?q=https%3A%2F%2Fa.example&url=https%3A%2F%2Fb.example");
        assert_eq!(both.final_url, "https://a.example");
    }

    #[test]
    fn google_redirect_takes_only_web_addresses() {
        for inner in ["rust+book", "www.example.com", "file%3A%2F%2F%2Fetc%2Fpasswd", "mailto%3Aa%40b.com", "--incognito"] {
            for name in ["q", "url"] {
                let wrapped = format!("https://www.google.com/url?{name}={inner}");
                let result = process_url(&wrapped);
                assert_eq!(result.final_url, wrapped);
            }
        }
        for inner in ["%20https%3A%2F%2Fexample.com", "https%3Aexample.com"] {
            let wrapped = format!("https://www.google.com/url?q={inner}");
            assert_eq!(process_url(&wrapped).final_url, wrapped);
        }
        let plain = process_url("https://www.google.com/url?q=HTTP%3A%2F%2Fexample.com");
        assert_eq!(plain.final_url, "HTTP://example.com");
    }

    #[test]
    fn safelinks_takes_only_web_addresses() {
        for inner in ["chrome%3A%2F%2Fsettings", "ftp%3A%2F%2Fhost%2Ffile", "file%3A%2F%2Fhost%2Ffile", "--incognito"] {
            let wrapped = format!("https://eur02.safelinks.protection.outlook.com/?url={inner}&data=abc");
            assert_eq!(process_url(&wrapped).final_url, wrapped);
        }
    }

    #[test]
    fn googles_own_hosts_are_unwrapped() {
        for host in [
            "google.com",
            "www.google.com",
            "news.google.com",
            "www.google.co.uk",
            "google.com.au",
            "www.google.de",
            "www.google.cat",
            "WWW.GOOGLE.COM",
            "www.google.com.",
        ] {
            let result = process_url(&format!("https://{host}/url?q=https%3A%2F%2Fexample.com%2F"));
            assert_eq!(result.final_url, "https://example.com/", "{host}");
        }
    }

    #[test]
    fn hosts_that_only_look_like_google_are_not_unwrapped() {
        for host in [
            "google.example.net",
            "www.google.co.uk.evil.com",
            "google.com.evil.com",
            "notgoogle.com",
            "google.evil",
            "google.co.evil",
            "google.net.uk",
            "google.com.a1",
            "google",
        ] {
            let wrapped = format!("https://{host}/url?url=https%3A%2F%2Fexample.com%2F");
            assert_eq!(process_url(&wrapped).final_url, wrapped, "{host}");
        }
    }

    // -- Nested/recursive unwrapping --

    #[test]
    fn nested_safelinks_wrapping_google() {
        let inner = "https://example.com/page";
        let google = format!("https://www.google.com/url?q={}", urlencoding(inner));
        let safelinks = format!(
            "https://eur02.safelinks.protection.outlook.com/?url={}",
            urlencoding(&google)
        );
        let result = process_url(&safelinks);
        assert!(result.was_redirected);
        assert_eq!(result.final_url, inner);
    }

    #[test]
    fn recursion_limit_stops() {
        // A URL that unwraps to itself would loop forever without the limit.
        // Simulate by checking that unwrap_redirects returns after max passes.
        let url = "https://example.com/page";
        let result = unwrap_redirects(url);
        assert_eq!(result, url);
    }

    // -- Non-redirect passthrough --

    #[test]
    fn normal_url_not_redirected() {
        let result = process_url("https://github.com/no-faff/silo");
        assert!(!result.was_redirected);
        assert_eq!(result.final_url, "https://github.com/no-faff/silo");
        assert_eq!(result.domain, Some("github.com".to_string()));
        assert_eq!(result.path, "/no-faff/silo");
    }

    #[test]
    fn malformed_url_passthrough() {
        let result = process_url("not a url");
        assert!(!result.was_redirected);
        assert_eq!(result.domain, None);
        assert_eq!(result.path, "");
    }

    // -- Path extraction --

    #[test]
    fn path_extracted() {
        let result = process_url("https://github.com/gist/abc");
        assert_eq!(result.path, "/gist/abc");
    }

    #[test]
    fn path_lowercased() {
        let result = process_url("https://github.com/Gist/ABC");
        assert_eq!(result.path, "/gist/abc");
    }

    // -- Office document detection --

    #[test]
    fn xlsx_detected() {
        let result = process_url("https://sharepoint.com/sites/team/report.xlsx");
        assert_eq!(result.office_doc, Some(OfficeDocType::Spreadsheet));
    }

    #[test]
    fn docx_detected() {
        let result = process_url("https://sharepoint.com/sites/team/notes.docx");
        assert_eq!(result.office_doc, Some(OfficeDocType::Document));
    }

    #[test]
    fn pptx_detected() {
        let result = process_url("https://sharepoint.com/sites/team/slides.pptx");
        assert_eq!(result.office_doc, Some(OfficeDocType::Presentation));
    }

    #[test]
    fn xls_legacy_detected() {
        let result = process_url("https://sharepoint.com/report.xls");
        assert_eq!(result.office_doc, Some(OfficeDocType::Spreadsheet));
    }

    #[test]
    fn non_office_url() {
        let result = process_url("https://github.com/readme.md");
        assert_eq!(result.office_doc, None);
    }

    // -- what the picker says about a local file --

    fn file(url: &str) -> FileText {
        file_text(&process_url(url))
    }

    #[test]
    fn a_local_file_is_named_as_it_is_on_disk() {
        let text = file("file:///home/a/My%20File.PDF");
        assert_eq!(text.hint, "Choose a browser to open My File.PDF. Esc to close.");
        assert_eq!(text.heading.as_deref(), Some(".pdf files"));
        assert_eq!(text.rule_pattern, "ext:pdf");
    }

    #[test]
    fn an_accented_extension_is_shown_and_saved_in_its_own_letters() {
        let text = file("file:///home/a/x.R%C3%A9sum%C3%A9");
        assert_eq!(text.hint, "Choose a browser to open x.Résumé. Esc to close.");
        assert_eq!(text.heading.as_deref(), Some(".résumé files"));
        assert_eq!(text.rule_pattern, "ext:résumé");
    }

    #[test]
    fn the_saved_file_rule_matches_the_file_and_can_be_edited() {
        for url in [
            "file:///home/a/x.r%C3%A9sum%C3%A9",
            "file:///home/a/notes.my%20file",
            "file:///home/a/odd.a%23b",
            "file:///home/a/odd.a%3Fb",
            "file:///home/a/x.caf%E9",
            "file:///home/a/page.html",
        ] {
            let processed = process_url(url);
            let pattern = file_text(&processed).rule_pattern;
            assert!(crate::rule::url_matches("", &processed.path, &pattern), "{pattern} for {url}");
            assert_eq!(crate::rule::pattern_problem(&pattern), None, "{pattern} for {url}");
        }
    }

    #[test]
    fn the_heading_is_read_even_when_the_rule_is_saved_encoded() {
        let text = file("file:///home/a/notes.my%20file");
        assert_eq!(text.heading.as_deref(), Some(".my file files"));
        assert_eq!(text.rule_pattern, "ext:my%20file");
    }

    #[test]
    fn a_file_with_no_extension_has_no_heading_and_no_rule() {
        let text = file("file:///home/a/Make%20File");
        assert_eq!(text.hint, "Choose a browser to open Make File. Esc to close.");
        assert_eq!(text.heading, None);
        assert_eq!(text.rule_pattern, "");
    }

    // -- a file given as a plain path --

    #[test]
    fn a_plain_path_becomes_the_address_of_that_file() {
        for name in ["C# notes.html", "100%41.txt", "what?.html", "My File.pdf"] {
            let path = format!("/home/a/{name}");
            let address = address_of(path.clone());
            let back = url::Url::parse(&address).unwrap().to_file_path().unwrap();
            assert_eq!(back, std::path::PathBuf::from(&path), "{address}");
        }
    }

    #[test]
    fn anything_but_an_absolute_path_is_left_as_given() {
        for arg in ["https://example.com/a b#c", "file:///tmp/a%20b", "notes.html", "./a#b", "--settings", ""] {
            assert_eq!(address_of(arg.to_string()), arg);
        }
        // a file that is not there still has an address
        assert_eq!(address_of("/nowhere/x.pdf".into()), "file:///nowhere/x.pdf");
    }

    #[test]
    fn a_relative_path_to_a_file_is_opened_from_the_callers_folder() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("real/sub")).unwrap();
        std::fs::write(root.join("real/report #1.html"), "").unwrap();
        std::fs::write(root.join("real/sub/a.html"), "").unwrap();
        std::os::unix::fs::symlink(root.join("real/sub"), root.join("link")).unwrap();
        let file = |folder: &str, arg: &str| {
            let address = address_given_in(arg.to_string(), Some(&root.join(folder)));
            url::Url::parse(&address).ok().and_then(|u| u.to_file_path().ok())
        };

        assert_eq!(file("real", "report #1.html"), Some(root.join("real/report #1.html")));
        assert_eq!(file("real", "./sub/a.html"), Some(root.join("real/sub/a.html")));
        // `..` after a link goes up from where the link leads
        assert_eq!(file(".", "link/../report #1.html"), Some(root.join("real/report #1.html")));
        let whole = root.join("link/../report #1.html");
        assert_eq!(file("real", whole.to_str().unwrap()), Some(root.join("real/report #1.html")));
        for arg in ["missing.html", "sub", "--settings", "https://example.com", ""] {
            assert_eq!(address_given_in(arg.to_string(), Some(&root.join("real"))), arg);
        }
    }

    // -- helpers --

    fn urlencoding(input: &str) -> String {
        url::form_urlencoded::Serializer::new(String::new())
            .append_pair("_", input)
            .finish()
            .strip_prefix("_=")
            .unwrap()
            .to_string()
    }
}
