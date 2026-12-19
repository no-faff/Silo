use silo_core::config;

/// On first run (no config), shows settings on the Welcome tab.
/// If a URL was passed, shows the picker behind it.
pub fn show(app: &adw::Application, url: Option<String>) {
    let browsers = silo_core::browser::discover();

    // Record the current default browser before we replace it
    let previous = silo_core::register::previous_default_browser();

    // Save a default config with the previous browser recorded.
    let default_config = config::Config {
        previous_default_browser: previous,
        ..config::Config::default()
    };
    if let Err(e) = config::save(&default_config) {
        eprintln!("silo: failed to save config: {e}");
    }

    if let Some(ref url) = url {
        if browsers.is_empty() {
            crate::app::show_error_dialog(
                app,
                "No browsers found",
                "Install a browser and try again.",
            );
            return;
        }
        let processed = silo_core::url::process_url(url);
        let is_file_url = url.starts_with("file://");
        if processed.domain.is_none() && !is_file_url {
            crate::app::show_error_dialog(app, "Cannot open link", &format!("Received a malformed URL:\n\n{url}"));
        } else {
            let (heading, hint, rule_pattern) = if is_file_url {
                let text = silo_core::url::file_text(&processed);
                (text.heading, Some(text.hint), Some(text.rule_pattern))
            } else {
                (processed.domain.as_deref().map(|s| s.to_string()), None, None)
            };
            let link = crate::picker::Link {
                url: &processed.final_url,
                heading: heading.as_deref(),
                hint: hint.as_deref(),
                was_redirected: processed.was_redirected,
                office_doc: processed.office_doc,
                rule_pattern: rule_pattern.as_deref(),
                gone: None,
            };
            crate::picker::show(app, &link, &browsers, &default_config);
        }
    }

    crate::settings::show_on_page(app, &default_config, &browsers, Some("welcome"));
}
