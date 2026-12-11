use adw::prelude::*;
use gtk::gio;
use silo_core::browser::BrowserEntry;
use silo_core::config::Config;

pub const APP_ID: &str = "com.nofaff.Silo";

/// Uses HANDLES_COMMAND_LINE rather than HANDLES_OPEN because the latter
/// mangles URLs into gio::File paths.
pub fn run() -> gtk::glib::ExitCode {
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();

    app.connect_command_line(on_command_line);

    app.run()
}

fn on_command_line(
    app: &adw::Application,
    cmd: &gio::ApplicationCommandLine,
) -> gtk::glib::ExitCode {
    silo_core::register::install_launcher_entry();

    let args = cmd.arguments();
    let args: Vec<String> = args
        .iter()
        .skip(1)
        .filter_map(|a| a.to_str().map(|s| s.to_string()))
        .collect();

    if args.iter().any(|a| a == "--settings") {
        show_settings_or_first_run(app, None);
        return gtk::glib::ExitCode::SUCCESS;
    }

    // Convert bare file paths to file:// URLs so the picker handles them
    let args: Vec<String> = args
        .into_iter()
        .map(|a| {
            if a.starts_with('/') {
                format!("file://{a}")
            } else {
                a
            }
        })
        .collect();

    let url = args.iter().find(|a| {
        a.starts_with("http://") || a.starts_with("https://") || a.contains("://")
    });

    match url {
        Some(url) => {
            if app.windows().is_empty() {
                // fresh launch, handle immediately
                handle_url(app, url);
            } else {
                // D-Bus activation while already running, defer to
                // avoid focus issues with existing windows
                let app = app.clone();
                let url = url.clone();
                gtk::glib::idle_add_local_once(move || {
                    handle_url(&app, &url);
                });
            }
        }
        None => show_settings_or_first_run(app, None),
    }

    gtk::glib::ExitCode::SUCCESS
}

/// The config and the browsers as the picker lists them, with settings saved by
/// an earlier version brought up to date.
pub fn load_config_and_browsers() -> (Config, Vec<BrowserEntry>) {
    let (config, detected) = silo_core::migrate::load_and_detect(
        &silo_core::config::config_path(),
        silo_core::browser::discover,
    );
    let browsers = silo_core::browser::with_config(detected, &config);
    (config, browsers)
}

fn show_settings_or_first_run(app: &adw::Application, then_url: Option<String>) {
    if !silo_core::config::exists() {
        crate::first_run::show(app, then_url);
        return;
    }

    let (config, browsers) = load_config_and_browsers();
    crate::settings::show(app, &config, &browsers);
}

fn handle_url(app: &adw::Application, url: &str) {
    // close any existing picker windows (but not the settings PreferencesWindow)
    for win in app.windows() {
        if win.downcast_ref::<adw::PreferencesWindow>().is_none() {
            win.destroy();
        }
    }

    if !silo_core::config::exists() {
        crate::first_run::show(app, Some(url.to_string()));
        return;
    }

    let processed = silo_core::url::process_url(url);

    let is_file_url = url.starts_with("file://");

    if processed.domain.is_none() && !is_file_url {
        show_error_dialog(app, "Cannot open link", &format!("Received a malformed URL:\n\n{url}"));
        return;
    }

    let (config, browsers) = load_config_and_browsers();

    if browsers.is_empty() {
        show_error_dialog(app, "No browsers found", "Install a browser and try again.");
        return;
    }

    // Use the unwrapped URL for launching
    let launch_url = &processed.final_url;

    if browsers.len() == 1 {
        if let Err(e) = silo_core::launcher::launch(&browsers[0], launch_url) {
            eprintln!("silo: {e}");
        }
        return;
    }

    // For file URLs, derive heading, hint and rule pattern from the file path
    let (heading, hint, rule_pattern, rule_domain) = if is_file_url {
        let path = std::path::Path::new(processed.path.as_str());
        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Local file");
        let ext = path.extension().and_then(|e| e.to_str());
        let heading = ext.map(|e| format!(".{e} files"));
        let hint = format!("Choose a browser to open {filename}. Esc to close.");
        let pattern = ext.map(|e| format!("ext:{e}")).unwrap_or_default();
        (heading, Some(hint), Some(pattern), String::new())
    } else {
        let domain = processed.domain.as_deref().unwrap_or("").to_string();
        (Some(domain.clone()), None, None, domain)
    };

    // Check rules (unless suspended)
    if !config.rules_suspended
        && let Some(rule) = silo_core::rule::find_matching_rule(&config.rules, &rule_domain, &processed.path) {
            match &rule.browser {
                Some(browser) => {
                    // Normal rule: launch matching browser
                    if let Some(entry) = browsers
                        .iter()
                        .find(|b| b.answers_to(&browser.desktop_file, browser.args.as_deref()))
                    {
                        if let Err(e) = silo_core::launcher::launch(entry, launch_url) {
                            eprintln!("silo: {e}");
                        }
                        return;
                    }
                    // Browser not found (stale rule), fall through to picker
                }
                None => {
                    // Exception rule: always show picker (fall through)
                }
            }
        }

    if !config.always_ask
        && let Some(ref fallback) = config.fallback_browser
            && let Some(entry) = browsers
                .iter()
                .find(|b| b.answers_to(&fallback.desktop_file, fallback.args.as_deref()))
            {
                if let Err(e) = silo_core::launcher::launch(entry, launch_url) {
                    eprintln!("silo: {e}");
                }
                return;
            }

    crate::picker::show(app, launch_url, heading.as_deref(), hint.as_deref(), &browsers, &config, processed.was_redirected, processed.office_doc, rule_pattern.as_deref());
}

pub fn show_error_dialog(app: &adw::Application, heading: &str, body: &str) {
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Silo")
        .default_width(360)
        .default_height(200)
        .build();
    window.present();

    let dialog = adw::AlertDialog::builder()
        .heading(heading)
        .body(body)
        .build();
    dialog.add_responses(&[("close", "Dismiss")]);
    let window_ref = window.clone();
    dialog.connect_response(None, move |_, _| {
        window_ref.close();
    });
    dialog.present(Some(&window));
}