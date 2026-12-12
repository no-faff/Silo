use adw::prelude::*;
use silo_core::browser::BrowserEntry;
use silo_core::config::{self, BrowserRef, Config, Rule};
use std::cell::RefCell;
use std::ffi::OsString;
use std::rc::Rc;

static CSS_INIT: std::sync::Once = std::sync::Once::new();

/// Hyprland and Sway give focus to whatever window is under the mouse, so
/// losing focus there does not mean the picker was left behind. Each sets its
/// own variable in the session it runs.
fn focus_follows_mouse(var: impl Fn(&str) -> Option<OsString>) -> bool {
    ["HYPRLAND_INSTANCE_SIGNATURE", "SWAYSOCK"]
        .iter()
        .any(|name| var(name).is_some_and(|value| !value.is_empty()))
}

fn load_picker_css() {
    CSS_INIT.call_once(|| {
        let provider = gtk::CssProvider::new();
        provider.load_from_string(
            ".picker-btn { \
                min-width: 56px; \
                min-height: 24px; \
                padding: 2px 10px; \
                border-radius: 14px; \
                font-weight: 400; \
            } \
            .once-btn { \
                background: alpha(@accent_color, 0.12); \
                color: alpha(@accent_color, 0.85); \
            } \
            .once-btn:hover { \
                background: alpha(@accent_color, 0.25); \
                color: @accent_color; \
            } \
            .always-btn { \
                background: alpha(@error_color, 0.1); \
                color: alpha(@error_color, 0.7); \
            } \
            .always-btn:hover { \
                background: alpha(@error_color, 0.22); \
                color: alpha(@error_color, 0.9); \
            }"
        );
        if let Some(display) = gtk::gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
    });
}

/// Returns the picker window so callers can overlay dialogs on it.
pub fn show(
    app: &adw::Application,
    url: &str,
    heading: Option<&str>,
    hint: Option<&str>,
    browsers: &[BrowserEntry],
    config: &Config,
    was_redirected: bool,
    office_doc: Option<silo_core::url::OfficeDocType>,
    rule_pattern: Option<&str>,
) -> adw::ApplicationWindow {
    load_picker_css();

    let url = url.to_string();
    let heading_str = heading.unwrap_or("").to_string();
    let hint_str = hint.unwrap_or("Choose a browser. Esc to close.").to_string();
    let rule_pattern_str = rule_pattern.unwrap_or(&heading_str).to_string();

    // -- header bar with settings gear --

    let header = adw::HeaderBar::new();

    let settings_btn = gtk::Button::builder()
        .icon_name("emblem-system-symbolic")
        .tooltip_text("Settings")
        .css_classes(["flat"])
        .build();

    let app_for_settings = app.clone();
    settings_btn.connect_clicked(move |_| {
        if crate::settings::present_open(&app_for_settings).is_some() {
            return;
        }
        let config = config::load();
        let browsers = silo_core::browser::discover_with_config(&config);
        crate::settings::show(&app_for_settings, &config, &browsers);
    });
    header.pack_end(&settings_btn);

    // -- domain hero display --

    let domain_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .halign(gtk::Align::Center)
        .margin_top(4)
        .margin_bottom(8)
        .margin_start(12)
        .margin_end(12)
        .build();

    if !heading_str.is_empty() {
        let domain_label = gtk::Label::builder()
            .label(&heading_str)
            .css_classes(["title-1"])
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(40)
            .build();
        domain_box.append(&domain_label);
    }

    if was_redirected {
        let redirect_label = gtk::Label::builder()
            .label("Showing the real destination")
            .css_classes(["dim-label", "caption"])
            .margin_top(4)
            .build();
        domain_box.append(&redirect_label);
    }

    if let Some(doc_type) = office_doc {
        let label = match doc_type {
            silo_core::url::OfficeDocType::Spreadsheet => "Spreadsheet",
            silo_core::url::OfficeDocType::Document => "Document",
            silo_core::url::OfficeDocType::Presentation => "Presentation",
        };
        let doc_label = gtk::Label::builder()
            .label(label)
            .css_classes(["dim-label", "caption"])
            .margin_top(4)
            .build();
        domain_box.append(&doc_label);
    }

    let hint_label = gtk::Label::builder()
        .label(&hint_str)
        .css_classes(["dim-label", "caption"])
        .margin_top(6)
        .build();
    domain_box.append(&hint_label);

    // -- browser list --

    let list_box = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["boxed-list"])
        .build();

    let show_buttons = !rule_pattern_str.is_empty();
    let tooltip_target = if let Some(ext) = rule_pattern_str.strip_prefix("ext:") {
        format!(".{ext} files")
    } else {
        rule_pattern_str.clone()
    };
    let mut always_buttons: Vec<gtk::Button> = Vec::new();
    let mut once_buttons: Vec<gtk::Button> = Vec::new();

    for (i, entry) in browsers.iter().enumerate() {
        let shortcut = match i {
            0..=8 => format!("{}", i + 1),
            9 => "0".to_string(),
            _ => String::new(),
        };

        let row = adw::ActionRow::builder()
            .use_markup(false)
            .title(&entry.display_name)
            .activatable(true)
            .build();

        let icon = crate::app::browser_icon(&entry.icon, 32);
        row.add_prefix(&icon);

        if show_buttons {
            let always_btn = gtk::Button::builder()
                .label("Always")
                .css_classes(["picker-btn", "always-btn"])
                .valign(gtk::Align::Center)
                .tooltip_text(format!("Always open {} in {}", tooltip_target, entry.display_name))
                .build();

            let once_btn = gtk::Button::builder()
                .label("Once")
                .css_classes(["picker-btn", "once-btn"])
                .valign(gtk::Align::Center)
                .tooltip_text(format!("Open in {}", entry.display_name))
                .build();

            row.add_suffix(&always_btn);
            row.add_suffix(&once_btn);
            always_buttons.push(always_btn);
            once_buttons.push(once_btn);
        }

        if !shortcut.is_empty() {
            let shortcut_label = gtk::Label::builder()
                .label(&shortcut)
                .css_classes(["dim-label"])
                .build();
            row.add_suffix(&shortcut_label);
        }

        list_box.append(&row);
    }

    let scrolled = gtk::ScrolledWindow::builder()
        .child(&list_box)
        .vexpand(true)
        .build();

    // -- assemble layout --

    let content_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .build();
    content_box.append(&domain_box);
    content_box.append(&scrolled);

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&content_box));

    let (default_w, default_h) = config
        .picker_size
        .as_ref()
        .map(|s| (s.width, s.height))
        .unwrap_or((600, 614));

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .content(&toolbar)
        .title("Silo")
        .default_width(default_w)
        .default_height(default_h)
        .build();

    // -- row activation handler (open once, no rule) --

    let browsers_clone = browsers.to_vec();
    let url_clone = url.clone();
    let window_ref = window.clone();

    list_box.connect_row_activated(move |_, row| {
        let index = row.index() as usize;
        if let Some(entry) = browsers_clone.get(index) {
            save_window_size(&window_ref);

            if let Err(e) = silo_core::launcher::launch(entry, &url_clone) {
                show_launch_error(&window_ref, entry, &e);
                return;
            }

            window_ref.close();
        }
    });

    // -- wire up "Once" buttons --

    for (i, btn) in once_buttons.into_iter().enumerate() {
        let entry = browsers[i].clone();
        let url_for_btn = url.clone();
        let win_for_btn = window.clone();

        btn.connect_clicked(move |_| {
            save_window_size(&win_for_btn);

            if let Err(e) = silo_core::launcher::launch(&entry, &url_for_btn) {
                show_launch_error(&win_for_btn, &entry, &e);
                return;
            }
            win_for_btn.close();
        });
    }

    // -- wire up "Always" buttons --

    // The browser and link chosen with "Always" while Silo could not save the
    // rule. They wait for the message to be closed, and open once, whichever
    // way the picker goes: a second link destroys it without a response.
    // Destroying a window does not emit its destroy signal while anything
    // still holds the window, but it always unrealizes it.
    let waiting: Rc<RefCell<Option<(BrowserEntry, String)>>> = Rc::new(RefCell::new(None));
    {
        let waiting = waiting.clone();
        window.connect_unrealize(move |_| {
            let Some((entry, url)) = waiting.borrow_mut().take() else {
                return;
            };
            if let Err(e) = silo_core::launcher::launch(&entry, &url)
                && let Some(app) = gtk::gio::Application::default()
                    .and_then(|a| a.downcast::<adw::Application>().ok())
            {
                crate::app::show_launch_failure(&app, &entry, &e);
            }
        });
    }

    for (i, btn) in always_buttons.into_iter().enumerate() {
        let entry = browsers[i].clone();
        let url_for_btn = url.clone();
        let pattern_for_btn = rule_pattern_str.clone();
        let win_for_btn = window.clone();
        let waiting = waiting.clone();

        btn.connect_clicked(move |_| {
            // a message about the last choice is still on screen
            if waiting.borrow().is_some() {
                return;
            }
            // Save the rule first and say if it could not be: the browser
            // opening takes the picker's focus, and the picker closes with it.
            if let Err(e) = save_rule(&pattern_for_btn, &entry, &win_for_btn) {
                *waiting.borrow_mut() = Some((entry.clone(), url_for_btn.clone()));
                let waiting = waiting.clone();
                let win = win_for_btn.clone();
                crate::app::show_save_error(Some(win_for_btn.upcast_ref()), &e, move || {
                    let Some((entry, url)) = waiting.borrow_mut().take() else {
                        return;
                    };
                    match silo_core::launcher::launch(&entry, &url) {
                        Ok(()) => win.close(),
                        Err(e) => show_launch_error(&win, &entry, &e),
                    }
                });
                return;
            }
            if let Err(e) = silo_core::launcher::launch(&entry, &url_for_btn) {
                show_launch_error(&win_for_btn, &entry, &e);
                return;
            }
            win_for_btn.close();
        });
    }

    // -- keyboard shortcuts: 1-9, 0, Escape --

    let key_controller = gtk::EventControllerKey::new();
    let browsers_for_keys = browsers.to_vec();
    let url_for_keys = url.clone();
    let window_for_keys = window.clone();

    key_controller.connect_key_pressed(move |_, keyval, _, _| {
        if keyval == gtk::gdk::Key::Escape {
            window_for_keys.close();
            return gtk::glib::Propagation::Stop;
        }

        let index = match keyval {
            gtk::gdk::Key::_1 => Some(0),
            gtk::gdk::Key::_2 => Some(1),
            gtk::gdk::Key::_3 => Some(2),
            gtk::gdk::Key::_4 => Some(3),
            gtk::gdk::Key::_5 => Some(4),
            gtk::gdk::Key::_6 => Some(5),
            gtk::gdk::Key::_7 => Some(6),
            gtk::gdk::Key::_8 => Some(7),
            gtk::gdk::Key::_9 => Some(8),
            gtk::gdk::Key::_0 => Some(9),
            _ => None,
        };

        if let Some(i) = index
            && let Some(entry) = browsers_for_keys.get(i) {
                save_window_size(&window_for_keys);

                if let Err(e) = silo_core::launcher::launch(entry, &url_for_keys) {
                    show_launch_error(&window_for_keys, entry, &e);
                    return gtk::glib::Propagation::Stop;
                }

                window_for_keys.close();
                return gtk::glib::Propagation::Stop;
            }

        gtk::glib::Propagation::Proceed
    });

    window.add_controller(key_controller);

    // modal so it takes focus even when settings is open behind
    window.set_modal(true);
    window.present();

    // Close when another window takes focus. This watches the toplevel's
    // FOCUSED state rather than the window's is-active property: dragging
    // a resize edge clears is-active for the length of the drag while the
    // toplevel keeps FOCUSED, so is-active would close the picker the
    // moment its edge is grabbed. Not done where focus follows the mouse: the
    // picker would close as soon as the pointer left it.
    if !focus_follows_mouse(|name| std::env::var_os(name))
        && let Some(toplevel) = window
            .surface()
            .and_then(|s| s.downcast::<gtk::gdk::Toplevel>().ok())
    {
        let window_for_focus = window.clone();
        let had_focus = std::cell::Cell::new(false);
        let closing = Rc::new(std::cell::Cell::new(false));
        toplevel.connect_notify_local(Some("state"), move |toplevel, _| {
            let focused = toplevel
                .state()
                .contains(gtk::gdk::ToplevelState::FOCUSED);
            if focused {
                had_focus.set(true);
            } else if had_focus.get() && !closing.replace(true) {
                // GTK emits this change from inside its handling of the
                // compositor's configure event and keeps using the window's
                // surface once the handler returns. Closing the window here
                // destroys that surface under GTK and Silo crashes, so the
                // close waits until GTK has finished, and happens only if the
                // window still has no focus by then.
                let window = window_for_focus.clone();
                let toplevel = toplevel.clone();
                let closing = closing.clone();
                gtk::glib::idle_add_local_once(move || {
                    closing.set(false);
                    if !toplevel.state().contains(gtk::gdk::ToplevelState::FOCUSED) {
                        window.close();
                    }
                });
            }
        });
    }

    window
}

/// Says the browser did not start, over the picker, which stays open.
fn show_launch_error(
    window: &adw::ApplicationWindow,
    entry: &BrowserEntry,
    error: &silo_core::launcher::LaunchError,
) {
    crate::app::launch_failure_dialog(entry, error, || {}).present(Some(window));
}

fn save_window_size(window: &adw::ApplicationWindow) {
    let mut config = config::load();
    let (w, h) = window.default_size();
    config.picker_size = Some(silo_core::config::WindowSize {
        width: w,
        height: h,
    });
    if let Err(e) = config::save(&config) {
        eprintln!("silo: failed to save config: {e}");
    }
}

fn save_rule(
    pattern: &str,
    entry: &BrowserEntry,
    window: &adw::ApplicationWindow,
) -> std::io::Result<()> {
    let mut config = config::load();

    let (w, h) = window.default_size();
    config.picker_size = Some(silo_core::config::WindowSize {
        width: w,
        height: h,
    });

    let new_rule = Rule {
        pattern: pattern.to_string(),
        browser: Some(BrowserRef {
            desktop_file: entry.desktop_file.clone(),
            args: entry.profile_args.clone(),
        }),
    };
    silo_core::rule::put_rule(&mut config.rules, None, new_rule);

    let saved = config::save(&config);
    if let Err(e) = &saved {
        eprintln!("silo: failed to save config: {e}");
    }
    saved
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(pairs: &'a [(&str, &str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
        move |name| {
            pairs
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| OsString::from(v))
        }
    }

    #[test]
    fn hyprland_and_sway_move_focus_with_the_mouse() {
        let hyprland = [("HYPRLAND_INSTANCE_SIGNATURE", "abc_1")];
        assert!(focus_follows_mouse(env(&hyprland)));
        let sway = [("SWAYSOCK", "/run/user/1000/sway-ipc.sock")];
        assert!(focus_follows_mouse(env(&sway)));
    }

    #[test]
    fn other_desktops_do_not() {
        let gnome = [("XDG_CURRENT_DESKTOP", "GNOME")];
        assert!(!focus_follows_mouse(env(&gnome)));
        let empty = [("HYPRLAND_INSTANCE_SIGNATURE", ""), ("SWAYSOCK", "")];
        assert!(!focus_follows_mouse(env(&empty)));
    }
}
