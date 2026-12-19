use adw::prelude::*;
use gtk::gio;
use silo_core::browser::BrowserEntry;
use silo_core::config::Config;
use silo_core::rule::Route;

pub const APP_ID: &str = "com.nofaff.Silo";

/// Uses HANDLES_COMMAND_LINE rather than HANDLES_OPEN because the latter
/// mangles URLs into gio::File paths.
pub fn run() -> gtk::glib::ExitCode {
    // Before the application exists: a running Silo would be handed the
    // command and show Settings, and uninstalling needs no display
    let args: Vec<String> =
        std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    // uninstall.sh asks this to learn whether the installed program can run
    // and uninstall itself
    if args == ["--can-uninstall"] {
        return gtk::glib::ExitCode::SUCCESS;
    }
    if let Some(keep_config) = uninstall_requested(&args) {
        return uninstall(keep_config);
    }

    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();

    app.connect_command_line(on_command_line);

    app.run()
}

/// Whether the arguments ask for Silo to be uninstalled, and if so whether to
/// keep the settings. Only when there is nothing else among them. These are
/// this process's own arguments, so one handed over to a running Silo cannot
/// ask, and the extension's helper passes on nothing that starts with "-".
fn uninstall_requested(args: &[String]) -> Option<bool> {
    // uninstall.sh looks for this word in the program to learn whether it can
    // uninstall itself. black_box keeps it there as text: an optimised build
    // otherwise compares the argument without storing the word
    let keep = std::hint::black_box("--keep-config");
    let only_these = args.iter().all(|a| a == "--uninstall" || a == keep);
    (only_these && args.iter().any(|a| a == "--uninstall"))
        .then(|| args.iter().any(|a| a == keep))
}

fn uninstall(keep_config: bool) -> gtk::glib::ExitCode {
    use std::io::Write;

    let report = silo_core::uninstall::uninstall(keep_config);
    let mut out = std::io::stdout();
    if let Some(heading) = report.heading(keep_config) {
        let _ = writeln!(out, "{heading}.");
    }
    for line in report.lines() {
        let _ = writeln!(out, "{line}");
    }
    if report.failed() { gtk::glib::ExitCode::FAILURE } else { gtk::glib::ExitCode::SUCCESS }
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
    // a relative one is named from the folder of whoever ran Silo, which is not
    // this program's own when the command was handed over by a second one
    let folder = cmd.cwd();
    let args: Vec<String> = args
        .into_iter()
        .map(|a| silo_core::url::address_given_in(a, folder.as_deref()))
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

/// The config and every browser found, with settings saved by an earlier
/// version brought up to date.
pub(crate) fn load_config_and_detect() -> (Config, Vec<BrowserEntry>) {
    silo_core::migrate::load_and_detect(
        &silo_core::config::config_path(),
        silo_core::browser::discover,
    )
}

/// The same, with the browsers as the picker lists them.
pub fn load_config_and_browsers() -> (Config, Vec<BrowserEntry>) {
    let (config, detected) = load_config_and_detect();
    let browsers = silo_core::browser::with_config(detected, &config);
    (config, browsers)
}

fn show_settings_or_first_run(app: &adw::Application, then_url: Option<String>) {
    if !silo_core::config::exists() {
        crate::first_run::show(app, then_url);
        return;
    }

    if crate::settings::present_open(app).is_some() {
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

    let (config, detected) = load_config_and_detect();

    // Use the unwrapped URL for launching
    let launch_url = &processed.final_url;

    // For file URLs, derive heading, hint and rule pattern from the file path
    let (heading, hint, rule_pattern, rule_domain) = if is_file_url {
        let text = silo_core::url::file_text(&processed);
        (text.heading, Some(text.hint), Some(text.rule_pattern), String::new())
    } else {
        let domain = processed.domain.as_deref().unwrap_or("").to_string();
        (Some(domain.clone()), None, None, domain)
    };

    // A rule or the fallback opens its browser even if the picker hides it
    let gone = match silo_core::rule::destination(&config, &detected, &rule_domain, &processed.path)
    {
        Route::Open(entry) => {
            if let Err(e) = silo_core::launcher::launch(&entry, launch_url) {
                eprintln!("silo: {e}");
                show_launch_failure(app, &entry, &e);
            }
            return;
        }
        Route::Ask(gone) => gone,
    };

    let browsers = silo_core::browser::picker_browsers(detected, &config, gone.is_some());

    // a settings file that can't be read leaves no rules to follow
    let problem = silo_core::config::problem();

    if browsers.is_empty() {
        // with the file unread, the browsers added by hand are not known, so
        // the file is what to report
        match problem {
            Some(why) => {
                let hold = std::cell::RefCell::new(Some(app.hold()));
                show_config_problem(None, &why, Unread::LinkNotOpened, move || {
                    hold.borrow_mut().take();
                });
            }
            None => show_error_dialog(app, "No browsers found", "Install a browser and try again."),
        }
        return;
    }

    // with a saved browser gone, or the settings unread, the picker is shown to
    // say so
    if browsers.len() == 1 && gone.is_none() && problem.is_none() {
        if let Err(e) = silo_core::launcher::launch(&browsers[0], launch_url) {
            eprintln!("silo: {e}");
            show_launch_failure(app, &browsers[0], &e);
        }
        return;
    }

    let link = crate::picker::Link {
        url: launch_url,
        heading: heading.as_deref(),
        hint: hint.as_deref(),
        was_redirected: processed.was_redirected,
        office_doc: processed.office_doc,
        rule_pattern: rule_pattern.as_deref(),
        gone: gone.as_ref().map(|gone| crate::picker::Missing {
            gone,
            domain: &rule_domain,
            path: &processed.path,
        }),
    };
    let picker = crate::picker::show(app, &link, &browsers, &config);
    if let Some(why) = problem {
        show_config_problem(Some(picker.upcast_ref()), &why, Unread::Link, || {});
    }
}

pub fn show_error_dialog(app: &adw::Application, heading: &str, body: &str) {
    let dialog = adw::AlertDialog::builder()
        .heading(heading)
        .body(body)
        .build();
    dialog.add_responses(&[("close", "Dismiss")]);
    present_alone(app, &dialog);
}

/// Shows `dialog` as a window of its own, sized to it, and keeps Silo running
/// until it has been answered. Handlers connected before this call run before
/// the hold is dropped.
fn present_alone(app: &adw::Application, dialog: &adw::AlertDialog) {
    let hold = std::cell::RefCell::new(Some(app.hold()));
    dialog.connect_response(None, move |_, _| {
        hold.borrow_mut().take();
    });
    dialog.present(None::<&gtk::Widget>);
}

/// The message for a browser that did not start. A custom browser's message
/// says what is wrong with it and has a button that opens its edit dialog in
/// Settings. `on_done` runs when the message is answered.
pub fn launch_failure_dialog(
    entry: &BrowserEntry,
    error: &silo_core::launcher::LaunchError,
    on_done: impl Fn() + 'static,
) -> adw::AlertDialog {
    let dialog = adw::AlertDialog::builder().heading("Failed to open browser").build();
    let Some(saved_as) = entry.desktop_file.strip_prefix("custom:") else {
        dialog.set_body(&error.to_string());
        dialog.add_responses(&[("close", "Dismiss")]);
        dialog.connect_response(None, move |_, _| on_done());
        return dialog;
    };

    let body = silo_core::launcher::failure_text(entry, error).unwrap_or_else(|| error.to_string());
    dialog.set_body(&body);
    dialog.add_responses(&[("close", "Dismiss"), ("settings", "Open Settings")]);
    dialog.set_response_appearance("settings", adw::ResponseAppearance::Suggested);

    let saved_as = saved_as.to_string();
    let (command, args) = (entry.exec.clone(), entry.profile_args.clone());
    dialog.connect_response(None, move |_, response| {
        if response == "settings"
            && let Some(app) = gio::Application::default().and_downcast::<adw::Application>()
        {
            crate::settings::edit_custom_browser(&app, &saved_as, &command, args.as_deref());
        }
        on_done();
    });
    dialog
}

/// The image for a browser's icon: a theme icon name, or, when the desktop
/// entry gives a file path, the image in that file.
pub fn browser_icon(icon: &str, pixel_size: i32) -> gtk::Image {
    let image = if icon.starts_with('/') {
        gtk::Image::from_gicon(&gio::FileIcon::new(&gio::File::for_path(icon)))
    } else {
        gtk::Image::from_icon_name(icon)
    };
    image.set_pixel_size(pixel_size);
    image
}

/// Says a browser did not start, in a window of its own: for a link that a
/// rule, the fallback or the only browser opens without the picker.
pub fn show_launch_failure(
    app: &adw::Application,
    entry: &BrowserEntry,
    error: &silo_core::launcher::LaunchError,
) {
    present_alone(app, &launch_failure_dialog(entry, error, || {}));
}

/// Saves the config, and says whether it was saved. If it was not, says so in
/// the window that is open, once, however many changes are refused while the
/// message is up.
pub fn save_config(config: &Config) -> bool {
    let Err(e) = silo_core::config::save(config) else {
        return true;
    };
    eprintln!("silo: failed to save config: {e}");
    thread_local!(static SHOWING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    let parent = gio::Application::default()
        .and_downcast::<adw::Application>()
        .and_then(|app| app.active_window());
    // a message with no window to sit on is never shown, so would never be closed
    if let Some(parent) = parent
        && !SHOWING.get()
    {
        SHOWING.set(true);
        show_save_error(Some(&parent), &e, Unread::Settings, || SHOWING.set(false));
    }
    false
}

/// Tells the user why the config was not saved: because the settings file
/// can't be read, or for another reason, such as a folder that cannot be
/// written to. `place` says what the save was for, which the message about a
/// file that can't be read names. `on_close` runs when the message is
/// dismissed.
pub fn show_save_error(
    parent: Option<&gtk::Window>,
    error: &std::io::Error,
    place: Unread,
    on_close: impl Fn() + 'static,
) {
    match unread_reason(error, silo_core::config::problem()) {
        Some(why) => show_config_problem(parent, &why, place, on_close),
        None => show_message(
            parent,
            "Silo couldn't save your settings",
            "Your change hasn't been saved.",
            &format!("{}\n{error}", silo_core::config::config_path().display()),
            on_close,
        ),
    }
}

/// Why a save was refused because the settings file can't be read, given
/// `problem`, what is wrong with the file now. A file with a mistake in it is
/// refused as invalid data. One that can't be opened at all is refused with
/// the system's own error, as a write to a folder that can't be written to
/// is, so `problem` is what tells those two apart.
fn unread_reason(error: &std::io::Error, problem: Option<String>) -> Option<String> {
    problem.or_else(|| {
        (error.kind() == std::io::ErrorKind::InvalidData)
            .then(|| error.to_string().trim_start_matches("invalid config: ").to_string())
    })
}

/// Where Silo says that the settings file can't be read. Loading such a file
/// gives the default settings, and saving over it is refused.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unread {
    /// Settings, which shows the defaults, or a change made in it.
    Settings,
    /// A link, over the picker. No rule, hidden browser or browser for links
    /// no rule matches was used for it.
    Link,
    /// A link with no browser to offer, which is not opened. The browsers
    /// added by hand are in the file.
    LinkNotOpened,
    /// "Always" in the picker, which starts the chosen browser with the link
    /// once the message is closed.
    Choice,
}

/// What the message says in `place`, and whether it offers to open Settings.
pub struct UnreadText {
    pub body: &'static str,
    pub open_settings: bool,
}

pub fn unread_text(place: Unread) -> UnreadText {
    let (body, open_settings) = match place {
        Unread::Settings => (
            "Silo can't read your settings file, so it is showing the default settings and won't save any changes over it. Fix the file and open Settings again, or use Import config on the Rules tab.",
            false,
        ),
        Unread::Link => (
            "Silo can't read your settings file, so none of your settings were used for this link. Choose a browser for it here. To put your settings right, fix the file, or open Settings and use Import config on the Rules tab.",
            true,
        ),
        Unread::LinkNotOpened => (
            "Silo can't read your settings file, and it found no browser installed, so this link wasn't opened. Any browser you added by hand is in that file. To put your settings right, fix the file, or open Settings and use Import config on the Rules tab.",
            true,
        ),
        Unread::Choice => (
            "Silo can't read your settings file, so it can't save this choice. The link opens in the browser you chose when you close this message. To put your settings right, fix the file, or open Settings and use Import config on the Rules tab.",
            false,
        ),
    };
    UnreadText { body, open_settings }
}

/// Tells the user their settings file cannot be read, and where. The message
/// for a link that no browser has been chosen for yet offers to open Settings
/// on the Rules tab, where Import config is; a picker underneath keeps the
/// link while Settings is open. `on_close` runs when the dialog is dismissed,
/// whichever way.
pub fn show_config_problem(
    parent: Option<&gtk::Window>,
    why: &str,
    place: Unread,
    on_close: impl Fn() + 'static,
) {
    let text = unread_text(place);
    let dialog = message_dialog(
        "Silo can't read your settings",
        text.body,
        &format!("{}\n{why}", silo_core::config::config_path().display()),
    );
    if text.open_settings {
        dialog.add_responses(&[("settings", "Open Settings")]);
        dialog.set_response_appearance("settings", adw::ResponseAppearance::Suggested);
    }
    dialog.connect_response(None, move |_, response| {
        if response == "settings"
            && let Some(app) = gio::Application::default().and_downcast::<adw::Application>()
        {
            crate::settings::show_rules_page(&app);
        }
        on_close();
    });
    dialog.present(parent);
}

/// A message with some selectable detail under it and one Close button.
fn show_message(
    parent: Option<&gtk::Window>,
    heading: &str,
    body: &str,
    detail: &str,
    on_close: impl Fn() + 'static,
) {
    let dialog = message_dialog(heading, body, detail);
    dialog.connect_response(None, move |_, _| on_close());
    dialog.present(parent);
}

/// The same, not yet shown, for more responses to be added after Close.
fn message_dialog(heading: &str, body: &str, detail: &str) -> adw::AlertDialog {
    let dialog = adw::AlertDialog::builder().heading(heading).body(body).build();
    let place = gtk::Label::builder()
        .label(detail)
        .selectable(true)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .justify(gtk::Justification::Center)
        .css_classes(["dim-label"])
        .build();
    place.set_focusable(false);
    dialog.set_extra_child(Some(&place));
    dialog.add_responses(&[("close", "Close")]);
    dialog
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_uninstall_options_alone_uninstall() {
        let asked = |args: &[&str]| {
            uninstall_requested(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
        };
        assert_eq!(asked(&["--uninstall"]), Some(false));
        assert_eq!(asked(&["--uninstall", "--keep-config"]), Some(true));
        assert_eq!(asked(&["--keep-config"]), None);
        assert_eq!(asked(&["--uninstall", "https://example.com"]), None);
        assert_eq!(asked(&[]), None);
    }

    #[test]
    fn a_save_refused_over_an_unreadable_file_names_the_file() {
        use std::io::{Error, ErrorKind};
        let unread = Some("Permission denied (os error 13)".to_string());
        // a file that cannot be opened at all is refused with the system's error
        let refused = Error::from(ErrorKind::PermissionDenied);
        assert_eq!(unread_reason(&refused, unread.clone()), unread);
        let broken = Error::new(ErrorKind::InvalidData, "invalid config: expected value");
        assert_eq!(unread_reason(&broken, None).as_deref(), Some("expected value"));
        // a file that reads, in a folder that cannot be written to
        let unwritable = Error::from(ErrorKind::PermissionDenied);
        assert_eq!(unread_reason(&unwritable, None), None);
    }

    #[test]
    fn the_settings_message_says_what_became_of_the_link() {
        let settings = unread_text(Unread::Settings);
        assert!(settings.body.contains("default settings"), "{}", settings.body);
        assert!(!settings.open_settings);

        // a link is never told about Settings being open, or about the
        // defaults, which the person did not see
        for place in [Unread::Link, Unread::LinkNotOpened, Unread::Choice] {
            let text = unread_text(place);
            assert!(text.body.starts_with("Silo can't read your settings file"), "{}", text.body);
            assert!(!text.body.contains("again"), "{}", text.body);
            assert!(text.body.contains("Import config on the Rules tab"), "{}", text.body);
        }
        assert!(unread_text(Unread::Link).body.contains("Choose a browser for it here"));
        assert!(unread_text(Unread::Link).open_settings);
        assert!(unread_text(Unread::LinkNotOpened).body.contains("this link wasn't opened"));
        assert!(unread_text(Unread::LinkNotOpened).open_settings);
        // closing the message is what opens the link
        assert!(unread_text(Unread::Choice).body.contains("when you close this message"));
        assert!(!unread_text(Unread::Choice).open_settings);
    }
}
