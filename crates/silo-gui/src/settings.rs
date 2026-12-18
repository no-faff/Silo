use adw::prelude::*;
use gtk::gio;
use silo_core::browser::BrowserEntry;
use silo_core::config::{self, BrowserRef, Config, Rule};
use std::cell::RefCell;
use std::rc::Rc;

/// Whether the new order was saved.
fn save_browser_order_swapped(browsers: &[BrowserEntry], a: usize, b: usize) -> bool {
    let mut order: Vec<BrowserRef> = browsers
        .iter()
        .map(|e| BrowserRef {
            desktop_file: e.desktop_file.clone(),
            args: e.profile_args.clone(),
        })
        .collect();
    order.swap(a, b);
    let mut config = config::load();
    config.browser_order = order;
    crate::app::save_config(&config)
}

/// The rules on the Rules page, with the box that filters them. They are
/// listed again in place after each change.
#[derive(Clone)]
struct RulesList {
    window: adw::PreferencesWindow,
    search: gtk::SearchEntry,
    /// Holds the rows. They are added to a preferences group directly so that
    /// the Settings window's own search finds them.
    group: adw::PreferencesGroup,
    rows: Rc<RefCell<Vec<RuleRow>>>,
    no_match: adw::ActionRow,
}

struct RuleRow {
    row: adw::ActionRow,
    /// None for the "No rules yet" row
    text: Option<(String, String)>,
    arrows: Vec<gtk::Button>,
}

/// The heading with the filter box, and the group holding the rules.
fn build_rules_group(
    window: &adw::PreferencesWindow,
) -> (adw::PreferencesGroup, RulesList) {
    let rules_group = adw::PreferencesGroup::builder()
        .title("Link rules")
        .description("Links matching these rules skip the picker and open in the assigned browser. Where more than one rule matches, the one nearest the top is used.")
        .build();

    let search = gtk::SearchEntry::builder()
        .placeholder_text("Filter rules")
        .build();

    let no_match = adw::ActionRow::builder()
        .title("No matching rules")
        .visible(false)
        .build();

    let rules = RulesList {
        window: window.clone(),
        search: search.clone(),
        group: adw::PreferencesGroup::new(),
        rows: Rc::default(),
        no_match,
    };
    rules.group.add(&rules.no_match);

    let rules_for_search = rules.clone();
    search.connect_search_changed(move |_| rules_for_search.apply_filter());

    // Esc empties the box, and closes Settings once it is empty
    let window_for_stop = window.clone();
    search.connect_stop_search(move |search| {
        if search.text().is_empty() {
            window_for_stop.close();
        } else {
            search.set_text("");
        }
    });

    // "Add" button in group header
    let add_btn = gtk::Button::builder()
        .icon_name("list-add-symbolic")
        .tooltip_text("Add rule")
        .css_classes(["flat"])
        .valign(gtk::Align::Center)
        .build();

    let rules_for_add = rules.clone();
    add_btn.connect_clicked(move |_| show_add_rule_dialog(&rules_for_add, None));
    rules_group.set_header_suffix(Some(&add_btn));

    rules_group.add(&search);
    rules.refill();

    (rules_group, rules)
}

impl RulesList {
    /// Lists the rules as they are saved now, keeping the filter.
    fn refill(&self) {
        for old in self.rows.take() {
            self.group.remove(&old.row);
        }
        self.group.remove(&self.no_match);

        let config = config::load();

        // hidden and hand-added browsers still count as found
        let all_browsers =
            silo_core::browser::with_names_and_custom(silo_core::browser::discover(), &config);
        let stale_rules = silo_core::rule::find_stale_rules(&config.rules, &all_browsers);

        let rule_count = config.rules.len();
        for (idx, rule) in config.rules.iter().enumerate() {
            let is_stale = stale_rules.iter().any(|s| std::ptr::eq(*s, rule));

            let browser_name = match &rule.browser {
                Some(browser) => {
                    let name = all_browsers
                        .iter()
                        .find(|b| b.answers_to(&browser.desktop_file, browser.args.as_deref()))
                        .map(|b| b.display_name.as_str())
                        .unwrap_or(&browser.desktop_file);
                    if is_stale {
                        format!("{name} (not found)")
                    } else {
                        name.to_string()
                    }
                }
                None => "Always show picker".to_string(),
            };

            // plain text: a pattern may hold an "&"
            let row = adw::ActionRow::builder()
                .use_markup(false)
                .title(&rule.pattern)
                .subtitle(&browser_name)
                .activatable(true)
                .build();

            if is_stale {
                let warning = gtk::Image::from_icon_name("dialog-warning-symbolic");
                warning.add_css_class("warning");
                row.add_suffix(&warning);
            }

            // Click row to edit
            let rules = self.clone();
            let rule_for_edit = rule.clone();
            row.connect_activated(move |_| {
                show_add_rule_dialog(&rules, Some((idx, &rule_for_edit)));
            });

            let up = self.arrow(idx, rule, true, idx > 0);
            let down = self.arrow(idx, rule, false, idx + 1 < rule_count);
            row.add_suffix(&up);
            row.add_suffix(&down);

            let delete_btn = gtk::Button::builder()
                .icon_name("user-trash-symbolic")
                .tooltip_text("Delete rule")
                .valign(gtk::Align::Center)
                .css_classes(["flat"])
                .build();
            let rules = self.clone();
            let rule_for_delete = rule.clone();
            delete_btn.connect_clicked(move |_| {
                rules.change(|list| {
                    silo_core::rule::delete_rule(list, idx, &rule_for_delete);
                });
            });
            row.add_suffix(&delete_btn);

            self.group.add(&row);
            self.rows.borrow_mut().push(RuleRow {
                row,
                text: Some((rule.pattern.clone(), browser_name)),
                arrows: vec![up, down],
            });
        }

        if config.rules.is_empty() {
            let row = adw::ActionRow::builder()
                .title("No rules yet")
                .subtitle("Add one above or click 'Always' in the picker")
                .build();
            self.group.add(&row);
            self.rows.borrow_mut().push(RuleRow {
                row,
                text: None,
                arrows: Vec::new(),
            });
        }

        self.group.add(&self.no_match);
        self.apply_filter();
    }

    fn arrow(&self, idx: usize, rule: &Rule, up: bool, sensitive: bool) -> gtk::Button {
        let (icon, tooltip) = if up {
            ("go-up-symbolic", "Move up (higher priority)")
        } else {
            ("go-down-symbolic", "Move down (lower priority)")
        };
        let button = gtk::Button::builder()
            .icon_name(icon)
            .css_classes(["flat", "reorder-btn"])
            .valign(gtk::Align::Center)
            .tooltip_text(tooltip)
            .sensitive(sensitive)
            .build();

        let rules = self.clone();
        let rule = rule.clone();
        button.connect_clicked(move |_| {
            rules.change(|list| silo_core::rule::move_rule(list, idx, &rule, up));
        });
        button
    }

    /// Saves a change to the rules and lists them again.
    fn change(&self, edit: impl FnOnce(&mut Vec<Rule>)) {
        let mut config = config::load();
        edit(&mut config.rules);
        crate::app::save_config(&config);
        self.refill();
    }

    /// Moving a rule past ones that are filtered out would look like nothing
    /// happening, so the arrows go while the box holds text.
    fn apply_filter(&self) {
        let filter = self.search.text();
        let filtering = !filter.trim().is_empty();
        let mut any = false;
        for rule in self.rows.borrow().iter() {
            let shown = rule.text.as_ref().is_none_or(|(pattern, browser)| {
                silo_core::rule::matches_filter(pattern, browser, &filter)
            });
            rule.row.set_visible(shown);
            any |= shown;
            for arrow in &rule.arrows {
                arrow.set_visible(!filtering);
            }
        }
        self.no_match.set_visible(!any);
    }
}

fn show_add_rule_dialog(rules: &RulesList, editing: Option<(usize, &Rule)>) {
    let existing = editing.map(|(_, rule)| rule);
    let heading = if existing.is_some() { "Edit rule" } else { "Add rule" };

    let pattern_row = adw::EntryRow::builder()
        .title("Pattern")
        .activates_default(true)
        .build();
    pattern_row.set_text(
        existing.map(|r| r.pattern.as_str()).unwrap_or("")
    );

    // Browser list: "Always show picker" + all detected browsers, and the
    // rule's own browser even if it is hidden
    let current = existing.and_then(|r| r.browser.clone());
    // looked for now: Settings may have been open since before a browser went
    let config = config::load();
    let detected = silo_core::browser::discover();
    let all_browsers = silo_core::browser::with_names_and_custom(detected.clone(), &config);
    let shown = silo_core::browser::with_config(detected, &config);
    let (browsers, current_at) =
        silo_core::browser::rule_choices(&shown, &all_browsers, current.as_ref());
    let browser_names: Vec<String> = std::iter::once("Always show picker".to_string())
        .chain(browsers.iter().map(|b| b.display_name.clone()))
        .collect();
    let model = gtk::StringList::new(
        &browser_names.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
    );
    let browser_row = adw::ComboRow::builder()
        .title("Browser")
        .model(&model)
        .build();

    // Pre-select browser if editing
    if let Some(at) = current_at {
        browser_row.set_selected(at as u32 + 1);
    }

    let hint = gtk::Label::builder()
        .label("e.g. github.com, *.corp.com, github.com/gist\ncontains:foo matches any link with foo in its domain or path")
        .css_classes(["dim-label", "caption"])
        .halign(gtk::Align::Start)
        .wrap(true)
        .margin_top(8)
        .build();
    // the one line that says why the pattern cannot be saved
    let problem = gtk::Label::builder()
        .css_classes(["error", "caption"])
        .halign(gtk::Align::Start)
        .wrap(true)
        .visible(false)
        .build();

    let content = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    content.append(&pattern_row);
    content.append(&browser_row);

    let outer = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .build();
    outer.append(&content);
    outer.append(&hint);
    outer.append(&problem);

    let dialog = adw::AlertDialog::builder()
        .heading(heading)
        .extra_child(&outer)
        .build();

    let save_id = if existing.is_some() { "save" } else { "add" };
    let save_label = if existing.is_some() { "Save" } else { "Add" };
    dialog.add_responses(&[("cancel", "Cancel"), (save_id, save_label)]);
    dialog.set_response_appearance(save_id, adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some(save_id));
    // Escape closes the dialog without saving
    dialog.set_close_response("cancel");
    // Enter in a field presses Add, so Add waits for something to add, and for
    // a pattern that can match a link
    let check_pattern = {
        let dialog = dialog.clone();
        let problem = problem.clone();
        move |row: &adw::EntryRow| {
            let (pattern, line) = silo_core::rule::checked_pattern(&row.text());
            problem.set_label(line.as_deref().unwrap_or(""));
            problem.set_visible(line.is_some());
            dialog.set_response_enabled(save_id, !pattern.is_empty() && line.is_none());
        }
    };
    check_pattern(&pattern_row);
    pattern_row.connect_changed(check_pattern);

    let pattern_ref = pattern_row.clone();
    let browser_ref = browser_row.clone();
    let browsers_clone = browsers;
    let editing = editing.map(|(at, rule)| (at, rule.clone()));
    let rules_ref = rules.clone();

    dialog.connect_response(None, move |_, response| {
        if response == "cancel" {
            return;
        }

        let (pattern, problem) = silo_core::rule::checked_pattern(&pattern_ref.text());
        if pattern.is_empty() || problem.is_some() {
            return;
        }

        let selected = browser_ref.selected();
        let browser = if selected == 0 {
            None
        } else if current_at.is_some_and(|at| at + 1 == selected as usize) {
            // not changed: keep it exactly as it was saved
            current.clone()
        } else {
            browsers_clone.get(selected as usize - 1).map(|b| BrowserRef {
                desktop_file: b.desktop_file.clone(),
                args: b.profile_args.clone(),
            })
        };

        // a saved rule the filter would hide looks as if it was not saved
        let filter = rules_ref.search.text();
        if !silo_core::rule::matches_filter(&pattern, &browser_names[selected as usize], &filter) {
            rules_ref.search.set_text("");
        }
        let editing = editing.as_ref().map(|(at, rule)| (*at, rule));
        rules_ref.change(|list| {
            silo_core::rule::put_rule(list, editing, Rule { pattern, browser });
        });
    });

    dialog.set_focus(Some(&pattern_row));
    dialog.present(Some(&rules.window));
}

/// The one line the Add and Edit custom browser dialog shows under its hint,
/// and whether it stops the browser being saved. When several apply, the
/// first of these wins: a name another custom browser has, a quote in the
/// command, a quote in the arguments, a listed browser it would fold into,
/// and a program that cannot be found, which is a warning that leaves saving
/// open.
fn custom_dialog_line(
    name: &str,
    name_taken: bool,
    check: Result<(), silo_core::launcher::LaunchError>,
    listed_as: Option<String>,
    program_missing: bool,
) -> Option<(String, bool)> {
    use silo_core::launcher::LaunchError;
    if name_taken {
        return Some((format!("You already have a custom browser called \"{name}\"."), true));
    }
    match check {
        Err(LaunchError::UnclosedQuoteInCommand { .. }) => {
            return Some(("The command has a quote that isn't closed.".to_string(), true));
        }
        Err(LaunchError::UnclosedQuote { .. }) => {
            return Some(("The arguments have a quote that isn't closed.".to_string(), true));
        }
        _ => {}
    }
    if let Some(shown) = listed_as {
        return Some((format!("Silo already lists this browser as \"{shown}\"."), true));
    }
    program_missing.then(|| ("Silo can't find this program.".to_string(), false))
}

/// What the dialog that asks before a custom browser is deleted says is using
/// it: the rules, the browser for links no rule matches, or both.
fn delete_body(rules: usize, fallback: bool) -> String {
    let counted = if rules == 1 { "1 rule uses it".to_string() } else { format!("{rules} rules use it") };
    match (rules, fallback) {
        (0, _) => "It opens links that no rule matches. Choose where they open instead.".to_string(),
        (_, true) => format!("{counted}, and it opens links that no rule matches. Choose where those links open instead."),
        (1, false) => format!("{counted}. Choose where its links open instead."),
        (_, false) => format!("{counted}. Choose where their links open instead."),
    }
}

/// Rebuilds Settings on the Browsers page from what is saved.
fn show_browsers_page_again(window: &adw::PreferencesWindow) {
    if let Some(app) = window.application().and_downcast::<adw::Application>() {
        window.destroy();
        let config = config::load();
        let browsers = silo_core::browser::discover_with_config(&config);
        show_on_page(&app, &config, &browsers, Some("browsers"));
    }
}

/// Deletes a custom browser. If nothing opens it, it goes at once. If a rule
/// or the browser for links no rule matches opens it, a dialog asks where
/// those links open instead, with the picker as the choice it starts on.
fn delete_custom_browser(window: &adw::PreferencesWindow, custom: &config::CustomBrowser) {
    let config = config::load();
    let (rules, fallback) = silo_core::custom::uses(&config, custom);
    if rules == 0 && !fallback {
        let mut config = config;
        // a browser that was changed or deleted elsewhere in the meantime
        // saves nothing, and the page shows what is there now
        if !silo_core::custom::delete(&mut config, custom, None) || crate::app::save_config(&config) {
            show_browsers_page_again(window);
        }
        return;
    }

    // the browsers the picker shows, in its order, without this one
    let own = silo_core::custom::reference(custom);
    let others: Vec<BrowserEntry> = silo_core::browser::with_config(silo_core::browser::discover(), &config)
        .into_iter()
        .filter(|b| !(b.desktop_file == own.desktop_file && b.profile_args == own.args))
        .collect();
    let mut names = vec!["Show the picker".to_string()];
    names.extend(others.iter().map(|b| b.display_name.clone()));
    let choices = gtk::StringList::new(&names.iter().map(String::as_str).collect::<Vec<_>>());
    let combo = adw::ComboRow::builder().title("Open them in").model(&choices).selected(0).build();
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    list.append(&combo);

    let dialog = adw::AlertDialog::builder()
        .heading(format!("Delete \"{}\"?", custom.name))
        .body(delete_body(rules, fallback))
        .extra_child(&list)
        .build();
    dialog.add_responses(&[("cancel", "Cancel"), ("delete", "Delete")]);
    dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
    dialog.set_close_response("cancel");

    let window_ref = window.clone();
    let custom = custom.clone();
    dialog.connect_response(None, move |_, response| {
        if response != "delete" {
            return;
        }
        let instead = match combo.selected() {
            0 => None,
            n => others.get(n as usize - 1).map(|b| BrowserRef {
                desktop_file: b.desktop_file.clone(),
                args: b.profile_args.clone(),
            }),
        };
        let mut config = config::load();
        if !silo_core::custom::delete(&mut config, &custom, instead) || crate::app::save_config(&config) {
            show_browsers_page_again(&window_ref);
        }
    });
    dialog.present(Some(window));
}

/// The dialog that adds a custom browser, or with `editing` changes that one.
fn show_custom_browser_dialog(window: &adw::PreferencesWindow, editing: Option<config::CustomBrowser>) {
    let name_row = adw::EntryRow::builder()
        .title("Name")
        .activates_default(true)
        .build();

    let command_row = adw::EntryRow::builder()
        .title("Command")
        .activates_default(true)
        .build();

    let browse_btn = gtk::Button::builder()
        .icon_name("document-open-symbolic")
        .tooltip_text("Browse for executable")
        .css_classes(["flat"])
        .valign(gtk::Align::Center)
        .build();

    let command_for_browse = command_row.clone();
    let name_for_browse = name_row.clone();
    let window_for_browse = window.clone();
    browse_btn.connect_clicked(move |_| {
        let file_dialog = gtk::FileDialog::builder()
            .title("Choose browser executable")
            .build();

        let cmd_ref = command_for_browse.clone();
        let name_ref = name_for_browse.clone();
        file_dialog.open(Some(&window_for_browse), gtk::gio::Cancellable::NONE, move |result| {
            if let Ok(file) = result
                && let Some(path) = file.path() {
                    let path_str = path.to_string_lossy().to_string();
                    cmd_ref.set_text(&path_str);
                    // Auto-fill name from filename if empty
                    if name_ref.text().trim().is_empty()
                        && let Some(stem) = path.file_stem() {
                            let raw = stem.to_string_lossy();
                            // Strip version-like suffixes (e.g. "helium-0.10.7.1-x86_64" -> "Helium")
                            let name = raw.split('-')
                                .next()
                                .unwrap_or(&raw);
                            let mut chars = name.chars();
                            let capitalised: String = match chars.next() {
                                Some(c) => c.to_uppercase().to_string() + chars.as_str(),
                                None => String::new(),
                            };
                            name_ref.set_text(&capitalised);
                        }
                }
        });
    });
    command_row.add_suffix(&browse_btn);

    let args_row = adw::EntryRow::builder()
        .title("Arguments (optional)")
        .activates_default(true)
        .build();
    if let Some(custom) = &editing {
        name_row.set_text(&custom.name);
        command_row.set_text(&custom.command);
        args_row.set_text(custom.args.as_deref().unwrap_or(""));
    }

    let hint = gtk::Label::builder()
        .label("Full path to the browser, e.g. /usr/bin/qutebrowser or ~/Apps/browser.AppImage")
        .css_classes(["dim-label", "caption"])
        .halign(gtk::Align::Start)
        .margin_top(8)
        .wrap(true)
        .build();

    let content = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    content.append(&name_row);
    content.append(&command_row);
    content.append(&args_row);

    let outer = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .build();
    outer.append(&content);
    outer.append(&hint);
    let already_listed = gtk::Label::builder()
        .css_classes(["error", "caption"])
        .halign(gtk::Align::Start)
        .wrap(true)
        .visible(false)
        .build();
    outer.append(&already_listed);

    let (heading, button) = if editing.is_some() {
        ("Edit custom browser", "Save")
    } else {
        ("Add custom browser", "Add")
    };
    let dialog = adw::AlertDialog::builder()
        .heading(heading)
        .body("For browsers not detected automatically, such as AppImages or portable builds.")
        .extra_child(&outer)
        .build();
    dialog.add_responses(&[("cancel", "Cancel"), ("add", button)]);
    dialog.set_response_appearance("add", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("add"));
    // Escape closes the dialog without saving
    dialog.set_close_response("cancel");
    // Enter in a field presses Add, so Add waits for a name and a command
    dialog.set_response_enabled("add", false);
    // Add waits for a name and a command, and refuses a name another custom
    // browser has and a browser that Silo would fold into one it already
    // lists.
    let config_now = config::load();
    let detected = silo_core::browser::discover();
    let update_add = {
        let dialog = dialog.clone();
        let name_row = name_row.clone();
        let command_row = command_row.clone();
        let args_row = args_row.clone();
        let already_listed = already_listed.clone();
        let editing = editing.clone();
        move |_: &adw::EntryRow| {
            let name = name_row.text().trim().to_string();
            let command = command_row.text().trim().to_string();
            let args = args_row.text().trim().to_string();
            let args = (!args.is_empty()).then_some(args);
            let listed_as = (!command.is_empty())
                .then(|| config::CustomBrowser {
                    name: name.clone(),
                    command: command.clone(),
                    args: args.clone(),
                })
                .and_then(|custom| silo_core::fold::already_listed(&config_now, &detected, &custom));
            let line = custom_dialog_line(
                &name,
                silo_core::custom::name_taken(&config_now, &name, editing.as_ref()),
                silo_core::launcher::check(&command, args.as_deref()),
                listed_as,
                silo_core::launcher::program_is_missing(&command, &silo_core::launcher::path_folders()),
            );
            let refusal = line.as_ref().is_some_and(|(_, refuses)| *refuses);
            already_listed.set_visible(line.is_some());
            if let Some((text, refuses)) = &line {
                already_listed.set_label(text);
                already_listed.remove_css_class(if *refuses { "warning" } else { "error" });
                already_listed.add_css_class(if *refuses { "error" } else { "warning" });
            }
            let filled = !name.is_empty() && !command.is_empty();
            dialog.set_response_enabled("add", filled && !refusal);
        }
    };
    update_add(&args_row);
    name_row.connect_changed(update_add.clone());
    command_row.connect_changed(update_add.clone());
    args_row.connect_changed(update_add);

    let name_ref = name_row.clone();
    let command_ref = command_row.clone();
    let args_ref = args_row.clone();
    let window_ref = window.clone();
    let editing_ref = editing.clone();

    dialog.connect_response(None, move |_, response| {
        if response == "cancel" {
            return;
        }

        let name = name_ref.text().trim().to_string();
        let command = command_ref.text().trim().to_string();
        if name.is_empty() || command.is_empty() {
            return;
        }

        let args_text = args_ref.text().trim().to_string();
        let args = if args_text.is_empty() { None } else { Some(args_text) };

        let mut config = config::load();
        let custom = config::CustomBrowser { name, command, args };
        // an edit of a browser that was deleted or renamed elsewhere in the
        // meantime saves nothing, and the page below shows what is there now
        let changed = match &editing_ref {
            Some(old) => silo_core::custom::edit(&mut config, old, custom),
            None => {
                config.custom_browsers.push(custom);
                true
            }
        };

        // a refused save keeps the window, so the message stays on screen
        if changed && !crate::app::save_config(&config) {
            return;
        }

        if let Some(app) = window_ref.application().and_downcast::<adw::Application>() {
            window_ref.destroy();
            let config = config::load();
            let browsers = silo_core::browser::discover_with_config(&config);
            show_on_page(&app, &config, &browsers, Some("browsers"));
        }
    });

    dialog.present(Some(window));
}

/// Opens Settings on the Browsers page with the edit dialog of the custom
/// browser saved with this `name`, `command` and `args` open. If no custom
/// browser is saved exactly so any more, only the page opens.
pub fn edit_custom_browser(app: &adw::Application, name: &str, command: &str, args: Option<&str>) {
    let (config, browsers) = crate::app::load_config_and_browsers();
    let window = match present_open(app) {
        Some(open) => {
            open.set_visible_page_name("browsers");
            open
        }
        None => show_on_page(app, &config, &browsers, Some("browsers")),
    };
    let found = config
        .custom_browsers
        .iter()
        .find(|c| c.name == name && c.command == command && c.args.as_deref() == args);
    if let Some(custom) = found {
        show_custom_browser_dialog(&window, Some(custom.clone()));
    }
}

/// Opens Settings on the Rules page. A window already open is built again, as
/// its lists of browsers are from when it was built, unless a dialog is up in
/// it, which is left as it is.
pub fn show_rules_page(app: &adw::Application) -> adw::PreferencesWindow {
    if let Some(open) = present_open(app) {
        if open.visible_dialog().is_some() {
            open.set_visible_page_name("rules");
            return open;
        }
        open.destroy();
    }
    let (config, browsers) = crate::app::load_config_and_browsers();
    show_on_page(app, &config, &browsers, Some("rules"))
}

/// Opens Settings on the Rules page with the edit dialog for the rule saved
/// with this `pattern` and `browser`. If no rule is saved exactly so any more,
/// only the page opens.
pub fn edit_rule(
    app: &adw::Application,
    pattern: &str,
    browser: &BrowserRef,
) -> adw::PreferencesWindow {
    let window = show_rules_page(app);
    let rule = (pattern.to_string(), browser.desktop_file.clone(), browser.args.clone());
    // the window has the action from the moment it is built
    if let Err(e) = window.activate_action(EDIT_RULE, Some(&rule.to_variant())) {
        eprintln!("silo: {e}");
    }
    window
}

const EDIT_RULE: &str = "rules.edit";

/// Lets `edit_rule` reach the Rules page of the window.
fn add_edit_rule_action(window: &adw::PreferencesWindow, rules: &RulesList) {
    let edit = gio::SimpleAction::new(
        "edit",
        Some(gtk::glib::VariantTy::new("(ssms)").expect("a valid type string")),
    );
    let rules = rules.clone();
    edit.connect_activate(move |_, wanted| {
        let Some((pattern, desktop_file, args)) =
            wanted.and_then(|v| v.get::<(String, String, Option<String>)>())
        else {
            return;
        };
        // a dialog already up is left as it is: a second copy of a rule's
        // dialog would save what the first has since changed
        if rules.window.visible_dialog().is_some() {
            return;
        }
        let wanted = BrowserRef { desktop_file, args };
        let config = config::load();
        let found = config
            .rules
            .iter()
            .enumerate()
            .find(|(_, r)| r.pattern == pattern && r.browser.as_ref() == Some(&wanted));
        if let Some((at, rule)) = found {
            show_add_rule_dialog(&rules, Some((at, rule)));
        }
    });
    let group = gio::SimpleActionGroup::new();
    group.add_action(&edit);
    window.insert_action_group("rules", Some(&group));
}

/// Brings the open Settings window forward, if there is one.
pub fn present_open(app: &adw::Application) -> Option<adw::PreferencesWindow> {
    let open = app
        .windows()
        .into_iter()
        .find_map(|w| w.downcast::<adw::PreferencesWindow>().ok())?;
    open.present();
    Some(open)
}

/// Shows Settings, or brings the open Settings window forward if there is one.
pub fn show(app: &adw::Application, config: &Config, browsers: &[BrowserEntry]) -> adw::PreferencesWindow {
    present_open(app).unwrap_or_else(|| {
        let window = show_on_page(app, config, browsers, None);
        if let Some(why) = config::problem() {
            crate::app::show_config_problem(
                Some(window.upcast_ref()),
                &why,
                crate::app::Unread::Settings,
                || {},
            );
        }
        window
    })
}

pub fn show_on_page(
    app: &adw::Application,
    config: &Config,
    browsers: &[BrowserEntry],
    page: Option<&str>,
) -> adw::PreferencesWindow {
    let window = adw::PreferencesWindow::builder()
        .application(app)
        .title("Silo Settings")
        .default_width(550)
        .default_height(680)
        .build();

    // -- welcome --

    let welcome_page = adw::PreferencesPage::builder()
        .title("Welcome")
        .icon_name("go-home-symbolic")
        .name("welcome")
        .build();

    let welcome_group = adw::PreferencesGroup::builder()
        .description("Silo lets you choose which browser opens your links.\n\nWhen you click a link in an email, chat or any app, Silo pops up with a list of your browsers and their profiles. You choose one, Silo disappears and the link opens in your chosen browser.\n\nClick a browser to open the link. Click the \"Always\" button next to a browser to create a rule so that domain always opens there.\n\nUse the <b>Browsers</b> tab to hide browsers or profiles you don't use. The <b>Rules</b> tab lets you set domains, or words in a link, that should always open in a specific browser, and decide what happens when no rule matches. The <b>Open</b> tab lets you paste a URL and open it in any browser, or check it for safety.\n\nSilo also unwraps tracking redirects. If a link has been wrapped by Outlook SafeLinks or Google, Silo strips the wrapper and shows you where it really goes.")
        .build();

    welcome_page.add(&welcome_group);

    // -- setup --

    let current_default_desktop = silo_core::register::get_default_browser();
    let is_default = current_default_desktop == "com.nofaff.Silo.desktop";

    let setup_description = if is_default {
        "Silo is intercepting your links.".to_string()
    } else {
        // Look up the base browser name from the .desktop file, not from
        // the profile list (profiles are a Silo concept, not a system one)
        let current_name = silo_core::desktop::find_by_id(&current_default_desktop)
            .map(|entry| entry.name);

        match current_name {
            Some(name) => silo_core::uninstall::welcome_promise(&name),
            None => "You need to do this to allow Silo to work.".to_string(),
        }
    };

    let setup_title = if is_default { "Done" } else { "Silo needs to be your default browser" };

    let setup_group = adw::PreferencesGroup::builder()
        .title(setup_title)
        .description(&setup_description)
        .build();

    if is_default {
        let status_row = adw::ActionRow::builder()
            .title("Silo is your default browser")
            .subtitle("You can close this window now. Silo will appear when you click a link.")
            .build();
        status_row.add_prefix(&gtk::Image::from_icon_name("emblem-ok-symbolic"));
        setup_group.add(&status_row);
    }

    welcome_page.add(&setup_group);

    let btn_group = adw::PreferencesGroup::builder()
        .visible(!is_default)
        .build();

    let register_btn = gtk::Button::builder()
        .label("Set as default browser")
        .css_classes(["suggested-action", "pill"])
        .halign(gtk::Align::Center)
        .build();

    let setup_group_ref = setup_group.clone();
    let app_ref = app.clone();
    let window_for_setup = window.clone();
    register_btn.connect_clicked(move |btn| {
        btn.set_sensitive(false);
        btn.set_label("Setting up, please wait...");

        let setup_group = setup_group_ref.clone();
        let btn_ref = btn.clone();
        let win = window_for_setup.clone();
        let app = app_ref.clone();

        let timed_out = {
            let (setup_group, btn_ref) = (setup_group.clone(), btn_ref.clone());
            move || {
                eprintln!("silo: xdg-settings timed out after 30 seconds");
                btn_ref.set_label("Set as default browser");
                btn_ref.set_sensitive(true);
                setup_group.set_description(Some(
                    "Registration timed out. xdg-settings did not respond within 30 seconds. Try again or set the default browser manually in your system settings.",
                ));
            }
        };
        let timed_out_again = timed_out.clone();

        // The browser Silo replaces is saved before it is replaced, so that
        // a settings file that cannot be saved never leaves the system default
        // changed with no record of what it was.
        when_done(Some(std::time::Duration::from_secs(30)), silo_core::register::previous_default_browser, timed_out, move |previous| {
            if let Some(previous) = previous {
                let mut config = config::load();
                config.previous_default_browser = Some(previous);
                if !crate::app::save_config(&config) {
                    // keep the window, so the message stays on screen
                    btn_ref.set_label("Set as default browser");
                    btn_ref.set_sensitive(true);
                    return;
                }
            }
            let (setup_group, btn_ref) = (setup_group.clone(), btn_ref.clone());
            when_done(Some(std::time::Duration::from_secs(30)), silo_core::register::set_default_browser, timed_out_again, move |result| {
                match result {
                    Ok(()) => {
                        // Reopen settings - it'll show the "all set" state
                        win.destroy();
                        let config = config::load();
                        let browsers = silo_core::browser::discover_with_config(&config);
                        show_on_page(&app, &config, &browsers, Some("welcome"));
                    }
                    Err(e) => {
                        eprintln!("silo: {e}");
                        btn_ref.set_label("Set as default browser");
                        btn_ref.set_sensitive(true);
                        setup_group.set_description(Some(&format!("Registration failed: {e}. Try again.")));
                    }
                }
            });
        });
    });

    btn_group.add(&adw::PreferencesRow::builder().child(&register_btn).build());

    // Remove card styling from this group (load CSS once globally)
    use std::sync::Once;
    static CSS_INIT: Once = Once::new();
    CSS_INIT.call_once(|| {
        let provider = gtk::CssProvider::new();
        provider.load_from_string("\
            .bare-group { margin-top: -12px; } \
            .bare-group list { background: none; box-shadow: none; border: none; } \
            .bare-group row { background: none; border: none; } \
            .bare-group row:focus { outline: none; } \
            .reorder-btn { min-width: 0; min-height: 0; padding: 4px; } \
            .reorder-btn image { -gtk-icon-size: 12px; }");
        if let Some(display) = gtk::gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
    });
    btn_group.add_css_class("bare-group");

    welcome_page.add(&btn_group);

    // -- browsers --

    let browsers_page = adw::PreferencesPage::builder()
        .title("Browsers")
        .icon_name("view-app-grid-symbolic")
        .name("browsers")
        .build();

    let all_browsers = {
        let mut b = silo_core::browser::discover();
        silo_core::browser::apply_names(&mut b, config);
        let custom = silo_core::browser::custom_entries(config, &b);
        b.extend(custom);
        // Apply same ordering as the picker so the settings list matches
        if !config.browser_order.is_empty() {
            b.sort_by_key(|e| e.order_in(&config.browser_order));
        }
        b
    };

    let detected_group = adw::PreferencesGroup::builder()
        .title("Browsers")
        .description("Browsers and profiles found on your system, and any you added. Hide any you do not use. Reorder with the arrow buttons.")
        .build();

    let refresh_btn = gtk::Button::builder()
        .icon_name("view-refresh-symbolic")
        .tooltip_text("Re-detect browsers")
        .css_classes(["flat"])
        .valign(gtk::Align::Center)
        .build();

    let window_for_refresh = window.clone();
    let app_for_refresh = app.clone();
    refresh_btn.connect_clicked(move |_| {
        window_for_refresh.destroy();
        let config = config::load();
        let browsers = silo_core::browser::discover_with_config(&config);
        show_on_page(&app_for_refresh, &config, &browsers, Some("browsers"));
    });
    detected_group.set_header_suffix(Some(&refresh_btn));

    let browser_count = all_browsers.len();
    for (idx, entry) in all_browsers.iter().enumerate() {
        let is_hidden = config
            .browser_overrides
            .iter()
            .any(|o| o.hidden && entry.answers_to(&o.desktop_file, o.profile_args.as_deref()));

        let custom = config
            .custom_browsers
            .iter()
            .find(|c| {
                entry.desktop_file == format!("custom:{}", c.name)
                    && entry.exec == c.command
                    && entry.profile_args == c.args
            })
            .cloned();
        let subtitle = match &custom {
            Some(cb) => match &cb.args {
                Some(args) => format!("{} {}", cb.command, args),
                None => cb.command.clone(),
            },
            None => entry.desktop_file.clone(),
        };
        let row = adw::ActionRow::builder()
            .use_markup(false)
            .title(&entry.display_name)
            .subtitle(&subtitle)
            .build();

        let icon = crate::app::browser_icon(&entry.icon, 24);
        row.add_prefix(&icon);

        // a custom browser has its edit and delete buttons before the switch,
        // so every row's switch and arrows line up
        if let Some(cb) = custom {
            let edit_btn = gtk::Button::builder()
                .icon_name("document-edit-symbolic")
                .tooltip_text("Edit custom browser")
                .valign(gtk::Align::Center)
                .css_classes(["flat"])
                .build();
            let window_for_edit = window.clone();
            let custom_for_edit = cb.clone();
            edit_btn.connect_clicked(move |_| {
                show_custom_browser_dialog(&window_for_edit, Some(custom_for_edit.clone()));
            });
            row.add_suffix(&edit_btn);

            let delete_btn = gtk::Button::builder()
                .icon_name("user-trash-symbolic")
                .tooltip_text("Delete custom browser")
                .valign(gtk::Align::Center)
                .css_classes(["flat"])
                .build();
            let window_for_del = window.clone();
            delete_btn.connect_clicked(move |_| {
                delete_custom_browser(&window_for_del, &cb);
            });
            row.add_suffix(&delete_btn);
        }

        // Hide/show toggle
        let toggle = gtk::Switch::builder()
            .valign(gtk::Align::Center)
            .active(!is_hidden)
            .build();

        let toggled = entry.clone();
        let reverting = Rc::new(std::cell::Cell::new(false));
        let saved = Rc::new(std::cell::Cell::new(!is_hidden));
        toggle.connect_active_notify(move |toggle| {
            if reverting.get() {
                return;
            }
            let mut config = config::load();
            let hidden = !toggle.is_active();

            if let Some(ov) = config
                .browser_overrides
                .iter_mut()
                .find(|o| toggled.answers_to(&o.desktop_file, o.profile_args.as_deref()))
            {
                ov.hidden = hidden;
            } else if hidden {
                config.browser_overrides.push(config::BrowserOverride {
                    desktop_file: toggled.desktop_file.clone(),
                    profile_args: toggled.profile_args.clone(),
                    display_name: None,
                    hidden,
                });
            }

            config.browser_overrides.retain(|o| {
                o.hidden || o.display_name.is_some()
            });

            // a change that was not saved is put back
            if crate::app::save_config(&config) {
                saved.set(!hidden);
            } else {
                // once the switch has finished changing
                let (toggle, reverting, saved) = (toggle.clone(), reverting.clone(), saved.clone());
                gtk::glib::idle_add_local_once(move || {
                    reverting.set(true);
                    toggle.set_active(saved.get());
                    reverting.set(false);
                });
            }
        });
        row.add_suffix(&toggle);

        // Move up button
        let up_btn = gtk::Button::builder()
            .icon_name("go-up-symbolic")
            .css_classes(["flat", "reorder-btn"])
            .valign(gtk::Align::Center)
            .tooltip_text("Move up")
            .sensitive(idx > 0)
            .build();

        if idx > 0 {
            let all_b = all_browsers.clone();
            let move_idx = idx;
            let win_for_up = window.clone();
            let app_for_up = app.clone();
            up_btn.connect_clicked(move |_| {
                if !save_browser_order_swapped(&all_b, move_idx, move_idx - 1) {
                    return;
                }
                win_for_up.destroy();
                let config = config::load();
                let browsers = silo_core::browser::discover_with_config(&config);
                show_on_page(&app_for_up, &config, &browsers, Some("browsers"));
            });
        }
        row.add_suffix(&up_btn);

        // Move down button
        let down_btn = gtk::Button::builder()
            .icon_name("go-down-symbolic")
            .css_classes(["flat", "reorder-btn"])
            .valign(gtk::Align::Center)
            .tooltip_text("Move down")
            .sensitive(idx < browser_count - 1)
            .build();

        if idx < browser_count - 1 {
            let all_b = all_browsers.clone();
            let move_idx = idx;
            let win_for_down = window.clone();
            let app_for_down = app.clone();
            down_btn.connect_clicked(move |_| {
                if !save_browser_order_swapped(&all_b, move_idx, move_idx + 1) {
                    return;
                }
                win_for_down.destroy();
                let config = config::load();
                let browsers = silo_core::browser::discover_with_config(&config);
                show_on_page(&app_for_down, &config, &browsers, Some("browsers"));
            });
        }
        row.add_suffix(&down_btn);

        detected_group.add(&row);
    }

    browsers_page.add(&detected_group);

    // -- custom browsers --

    let custom_group = adw::PreferencesGroup::builder()
        .title("Custom browsers")
        .description("Add browsers that were not detected automatically.")
        .build();

    let add_row = adw::ActionRow::builder()
        .title("Add custom browser")
        .activatable(true)
        .build();
    add_row.add_prefix(&gtk::Image::from_icon_name("list-add-symbolic"));
    let window_for_custom = window.clone();
    add_row.connect_activated(move |_| {
        show_custom_browser_dialog(&window_for_custom, None);
    });
    custom_group.add(&add_row);

    browsers_page.add(&custom_group);

    // -- rules --

    let rules_page = adw::PreferencesPage::builder()
        .title("Rules")
        .icon_name("view-list-symbolic")
        .name("rules")
        .build();

    // Unmatched links behaviour
    let unmatched_group = adw::PreferencesGroup::builder()
        .description("Would you like unmatched links to go to a specific browser silently, or always see the picker?")
        .build();

    let unmatched_row = adw::ComboRow::builder()
        .title("When no rule matches")
        .build();

    // the saved fallback is listed even if it is hidden
    let fallback = config.fallback_browser.as_ref().filter(|_| !config.always_ask);
    let all_browsers = silo_core::browser::with_names_and_custom(
        silo_core::browser::discover(),
        config,
    );
    let (browsers_for_unmatched, fallback_at) =
        silo_core::browser::rule_choices(browsers, &all_browsers, fallback);

    let unmatched_names: Vec<String> = std::iter::once("Show the picker".to_string())
        .chain(browsers_for_unmatched.iter().map(|b| b.display_name.clone()))
        .collect();
    let unmatched_model = gtk::StringList::new(
        &unmatched_names
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>(),
    );
    unmatched_row.set_model(Some(&unmatched_model));

    if let Some(at) = fallback_at {
        unmatched_row.set_selected(at as u32 + 1);
    }

    let shown = Rc::new(std::cell::Cell::new(unmatched_row.selected()));
    let reverting = Rc::new(std::cell::Cell::new(false));
    unmatched_row.connect_selected_notify(move |row| {
        if reverting.get() {
            return;
        }
        let mut config = config::load();
        let selected = row.selected();
        if selected == 0 {
            config.always_ask = true;
            config.fallback_browser = None;
        } else {
            config.always_ask = false;
            config.fallback_browser = browsers_for_unmatched.get(selected as usize - 1).map(|b| {
                silo_core::config::BrowserRef {
                    desktop_file: b.desktop_file.clone(),
                    args: b.profile_args.clone(),
                }
            });
        }
        // a change that was not saved is put back
        if crate::app::save_config(&config) {
            shown.set(selected);
        } else {
            let (row, shown, reverting) = (row.clone(), shown.clone(), reverting.clone());
            gtk::glib::idle_add_local_once(move || {
                reverting.set(true);
                row.set_selected(shown.get());
                reverting.set(false);
            });
        }
    });

    unmatched_group.add(&unmatched_row);
    rules_page.add(&unmatched_group);

    // Link rules
    let (rules_group, rules_list) = build_rules_group(&window);
    let refresh_list = rules_list.clone();
    add_edit_rule_action(&window, &rules_list);
    rules_page.add(&rules_group);
    rules_page.add(&rules_list.group);

    let suspend_group = adw::PreferencesGroup::new();

    let suspend_row = adw::SwitchRow::builder()
        .title("Suspend rules")
        .subtitle("Temporarily ignore all rules and show the picker")
        .active(config.rules_suspended)
        .build();

    let window_for_suspend = window.clone();
    let reverting = Rc::new(std::cell::Cell::new(false));
    let saved = Rc::new(std::cell::Cell::new(config.rules_suspended));
    suspend_row.connect_active_notify(move |row| {
        if reverting.get() {
            return;
        }
        let mut config = config::load();
        config.rules_suspended = row.is_active();
        // a change that was not saved is put back
        if crate::app::save_config(&config) {
            saved.set(config.rules_suspended);
        } else {
            let (row, reverting, saved) = (row.clone(), reverting.clone(), saved.clone());
            gtk::glib::idle_add_local_once(move || {
                reverting.set(true);
                row.set_active(saved.get());
                reverting.set(false);
            });
        }
        let _ = &window_for_suspend;
    });

    suspend_group.add(&suspend_row);
    rules_page.add(&suspend_group);

    // Export/import
    let config_group = adw::PreferencesGroup::builder()
        .title("Back up your settings")
        .build();

    let export_row = adw::ActionRow::builder()
        .title("Export config")
        .subtitle("Save your settings and rules to a file")
        .activatable(true)
        .build();
    export_row.add_prefix(&gtk::Image::from_icon_name("document-save-symbolic"));

    let window_for_export = window.clone();
    export_row.connect_activated(move |_| {
        let dialog = gtk::FileDialog::builder()
            .title("Export Silo config")
            .initial_name("silo-config.json")
            .build();

        let filter = gtk::FileFilter::new();
        filter.add_pattern("*.json");
        filter.set_name(Some("JSON files"));
        let filters = gtk::gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        dialog.set_filters(Some(&filters));

        let win_ref = window_for_export.clone();
        dialog.save(Some(&window_for_export), gtk::gio::Cancellable::NONE, move |result| {
            if let Ok(file) = result
                && let Some(path) = file.path() {
                    let source = config::config_path();
                    let tmp = path.with_extension("json.tmp");
                    match std::fs::copy(&source, &tmp) {
                        Ok(_) => {
                            if let Err(e) = std::fs::rename(&tmp, &path) {
                                eprintln!("silo: export rename failed: {e}");
                                let toast = adw::Toast::new("Export failed");
                                win_ref.add_toast(toast);
                            } else {
                                let toast = adw::Toast::new("Config exported");
                                win_ref.add_toast(toast);
                            }
                        }
                        Err(e) => {
                            eprintln!("silo: export failed: {e}");
                            let toast = adw::Toast::new("Export failed");
                            win_ref.add_toast(toast);
                        }
                    }
                }
        });
    });

    let import_row = adw::ActionRow::builder()
        .title("Import config")
        .subtitle("Load settings and rules from a file. This replaces your current config.")
        .activatable(true)
        .build();
    import_row.add_prefix(&gtk::Image::from_icon_name("document-open-symbolic"));

    let window_for_import = window.clone();
    import_row.connect_activated(move |_| {
        let dialog = gtk::FileDialog::builder()
            .title("Import Silo config")
            .build();

        let filter = gtk::FileFilter::new();
        filter.add_pattern("*.json");
        filter.set_name(Some("JSON files"));
        let filters = gtk::gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        dialog.set_filters(Some(&filters));

        let win_ref = window_for_import.clone();
        dialog.open(Some(&window_for_import), gtk::gio::Cancellable::NONE, move |result| {
            if let Ok(file) = result
                && let Some(path) = file.path() {
                    match config::try_load_from(&path) {
                        Ok(imported) => {
                            let confirm = adw::AlertDialog::builder()
                                .heading("Import config?")
                                .body("This will replace your current settings and rules.")
                                .build();
                            confirm.add_responses(&[("cancel", "Cancel"), ("import", "Import")]);
                            confirm.set_response_appearance("import", adw::ResponseAppearance::Destructive);
                            confirm.set_default_response(Some("cancel"));

                            let win = win_ref.clone();
                            confirm.connect_response(None, move |_, response| {
                                if response != "import" {
                                    return;
                                }
                                if let Err(e) = config::replace(&imported) {
                                    eprintln!("silo: import save failed: {e}");
                                    let failed = adw::AlertDialog::builder()
                                        .heading("Import failed")
                                        .body(format!("Silo couldn't save the imported settings: {e}"))
                                        .build();
                                    failed.add_responses(&[("close", "Close")]);
                                    failed.present(Some(&win));
                                    return;
                                }
                                if let Some(app) = win.application().and_downcast::<adw::Application>() {
                                    win.destroy();
                                    // an imported file may be from an earlier version
                                    let (config, browsers) = crate::app::load_config_and_browsers();
                                    show_on_page(&app, &config, &browsers, Some("rules"));
                                } else {
                                    win.destroy();
                                }
                            });
                            confirm.present(Some(&win_ref));
                        }
                        Err(e) => {
                            eprintln!("silo: invalid config file: {e}");
                            let err = adw::AlertDialog::builder()
                                .heading("Import failed")
                                .body("The file is not a valid Silo config.")
                                .build();
                            err.add_responses(&[("close", "Dismiss")]);
                            err.present(Some(&win_ref));
                        }
                    }
                }
        });
    });

    config_group.add(&export_row);
    config_group.add(&import_row);
    rules_page.add(&config_group);

    // -- open --

    let open_page = adw::PreferencesPage::builder()
        .title("Open")
        .icon_name("send-to-symbolic")
        .build();

    let open_group = adw::PreferencesGroup::builder()
        .title("Open a link")
        .description("Paste a URL and choose which browser to open it in.")
        .build();

    let url_row = adw::EntryRow::builder()
        .title("URL")
        .build();

    let open_browser_row = adw::ComboRow::builder()
        .title("Browser")
        .build();

    let open_browser_names: Vec<String> = browsers.iter().map(|b| b.display_name.clone()).collect();
    let open_model = gtk::StringList::new(
        &open_browser_names.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
    );
    open_browser_row.set_model(Some(&open_model));

    let no_browsers = browsers.is_empty();

    let open_btn = gtk::Button::builder()
        .label("Open")
        .css_classes(["suggested-action"])
        .valign(gtk::Align::Center)
        .sensitive(!no_browsers)
        .build();

    let url_for_open = url_row.clone();
    let browser_for_open = open_browser_row.clone();
    let browsers_for_open = browsers.to_vec();
    let window_for_open = window.clone();
    open_btn.connect_clicked(move |_| {
        let text = url_for_open.text().to_string();
        if text.is_empty() {
            return;
        }
        let processed = silo_core::url::process_url(&text);
        let selected = browser_for_open.selected() as usize;
        if let Some(entry) = browsers_for_open.get(selected)
            && let Err(e) = silo_core::launcher::launch(entry, &processed.final_url) {
                eprintln!("silo: {e}");
                crate::app::launch_failure_dialog(entry, &e, || {}).present(Some(&window_for_open));
            }
    });

    // Enter in the address field does what Open does
    // held weakly: the button's own handler holds the field
    let open_from_field = open_btn.downgrade();
    url_row.connect_entry_activated(move |_| {
        if let Some(open) = open_from_field.upgrade() {
            open.emit_clicked();
        }
    });

    open_browser_row.add_suffix(&open_btn);

    let redirect_row = adw::ActionRow::builder()
        .use_markup(false)
        .visible(false)
        .build();
    redirect_row.add_prefix(&gtk::Image::from_icon_name("mail-forward-symbolic"));

    let redirect_row_ref = redirect_row.clone();
    let debounce_id: Rc<RefCell<Option<gtk::glib::SourceId>>> = Rc::new(RefCell::new(None));
    url_row.connect_changed(move |row| {
        let text = row.text().to_string();
        if text.is_empty() {
            redirect_row_ref.set_visible(false);
            return;
        }

        // Cancel any pending debounce
        if let Some(id) = debounce_id.borrow_mut().take() {
            id.remove();
        }

        let redirect_row = redirect_row_ref.clone();
        let debounce = debounce_id.clone();
        let id = gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(300), move || {
            let processed = silo_core::url::process_url(&text);
            if processed.was_redirected {
                redirect_row.set_title("Showing the real destination");
                redirect_row.set_subtitle(&processed.final_url);
                redirect_row.set_visible(true);
            } else {
                redirect_row.set_visible(false);
            }
            *debounce.borrow_mut() = None;
        });
        *debounce_id.borrow_mut() = Some(id);
    });

    if no_browsers {
        let no_browsers_row = adw::ActionRow::builder()
            .title("No browsers found")
            .subtitle("Install a browser or check the Browsers tab")
            .build();
        no_browsers_row.add_prefix(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
        open_group.add(&no_browsers_row);
    }

    open_group.add(&url_row);
    open_group.add(&redirect_row);
    open_group.add(&open_browser_row);

    open_page.add(&open_group);

    // Safety check
    let safety_group = adw::PreferencesGroup::builder()
        .title("Safety check")
        .description("Check the URL above against Google's Transparency Report for known threats.")
        .build();

    let check_btn_row = adw::ActionRow::builder()
        .title("Check URL")
        .subtitle("Opens the Transparency Report in the browser selected above")
        .activatable(!no_browsers)
        .sensitive(!no_browsers)
        .build();
    check_btn_row.add_prefix(&gtk::Image::from_icon_name("security-high-symbolic"));

    let url_for_check = url_row.clone();
    let browser_for_check = open_browser_row.clone();
    let browsers_for_check = browsers.to_vec();
    let window_for_check = window.clone();
    check_btn_row.connect_activated(move |_| {
        let text = url_for_check.text().to_string();
        if text.is_empty() {
            return;
        }
        let processed = silo_core::url::process_url(&text);
        let report_url = format!(
            "https://transparencyreport.google.com/safe-browsing/search?url={}",
            gtk::glib::Uri::escape_string(&processed.final_url, None, true)
        );
        let selected = browser_for_check.selected() as usize;
        if let Some(entry) = browsers_for_check.get(selected)
            && let Err(e) = silo_core::launcher::launch(entry, &report_url) {
                eprintln!("silo: {e}");
                crate::app::launch_failure_dialog(entry, &e, || {}).present(Some(&window_for_check));
            }
    });

    safety_group.add(&check_btn_row);
    open_page.add(&safety_group);

    // -- about --

    let about_page = adw::PreferencesPage::builder()
        .title("About")
        .icon_name("help-about-symbolic")
        .build();

    let info_group = adw::PreferencesGroup::builder()
        .title(format!("Silo {}", env!("CARGO_PKG_VERSION")))
        .description("Browser picker with profile support. MIT licence.")
        .build();

    let github_row = adw::ActionRow::builder()
        .title("GitHub")
        .subtitle("github.com/no-faff/silo")
        .activatable(true)
        .build();
    github_row.add_prefix(&gtk::Image::from_icon_name("starred-symbolic"));
    github_row.add_suffix(&gtk::Image::from_icon_name("external-link-symbolic"));
    let window_for_github = window.clone();
    github_row.connect_activated(move |_| {
        let launcher = gtk::UriLauncher::new("https://github.com/no-faff/silo");
        launcher.launch(Some(&window_for_github), gtk::gio::Cancellable::NONE, |_| {});
    });

    let issue_row = adw::ActionRow::builder()
        .title("Report an issue")
        .activatable(true)
        .build();
    issue_row.add_prefix(&gtk::Image::from_icon_name("mail-send-symbolic"));
    issue_row.add_suffix(&gtk::Image::from_icon_name("external-link-symbolic"));
    let window_for_issue = window.clone();
    issue_row.connect_activated(move |_| {
        let launcher = gtk::UriLauncher::new("https://github.com/no-faff/silo/issues");
        launcher.launch(Some(&window_for_issue), gtk::gio::Cancellable::NONE, |_| {});
    });

    let donate_row = adw::ActionRow::builder()
        .title("Buy me a cuppa")
        .activatable(true)
        .build();
    donate_row.add_prefix(&gtk::Image::from_icon_name("emblem-favorite-symbolic"));
    donate_row.add_suffix(&gtk::Image::from_icon_name("external-link-symbolic"));
    let window_for_donate = window.clone();
    donate_row.connect_activated(move |_| {
        let launcher = gtk::UriLauncher::new("https://nofaff.netlify.app");
        launcher.launch(Some(&window_for_donate), gtk::gio::Cancellable::NONE, |_| {});
    });

    info_group.add(&github_row);
    info_group.add(&issue_row);
    info_group.add(&donate_row);
    about_page.add(&info_group);

    let privacy_group = adw::PreferencesGroup::builder()
        .title("Privacy")
        .description("Silo has no analytics, no telemetry and no network access. Your config is a plain JSON file stored locally and never leaves your machine.")
        .build();
    about_page.add(&privacy_group);

    // -- uninstall --

    let uninstall_page = adw::PreferencesPage::builder()
        .title("Uninstall")
        .name("uninstall")
        .icon_name("user-trash-symbolic")
        .build();

    // What uninstalling would do as things are now, which the page and the
    // confirmation both say
    fn current_choice() -> silo_core::uninstall::Choice {
        let (config, found) = crate::app::load_config_and_detect();
        let current = silo_core::register::default_to_replace();
        silo_core::uninstall::choice(&config, current.as_deref(), found)
    }

    // Filled in when the page is shown: finding the answer asks the system
    // and reads every browser
    let uninstall_group = adw::PreferencesGroup::new();

    let uninstall_row = adw::ActionRow::builder()
        .use_markup(false)
        .title("Uninstall Silo")
        .activatable(true)
        .build();
    uninstall_row.add_prefix(&gtk::Image::from_icon_name("user-trash-symbolic"));

    // True while the uninstall runs, when the window is not to be closed: its
    // report is shown in it
    let uninstalling = std::rc::Rc::new(std::cell::Cell::new(false));

    let window_for_uninstall = window.clone();
    let working = uninstalling.clone();
    uninstall_row.connect_activated(move |_| {
        let dialog = adw::AlertDialog::builder()
            .heading("Uninstall Silo?")
            .body(silo_core::uninstall::confirm_body(&current_choice()))
            .build();
        dialog.add_responses(&[("cancel", "Cancel"), ("uninstall", "Uninstall")]);
        dialog.set_response_appearance("uninstall", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));

        let win = window_for_uninstall.clone();
        let working = working.clone();
        dialog.connect_response(None, move |_, response| {
            if response == "uninstall" {
                // Setting the default can take many seconds, so it runs off
                // this thread. Every system call it makes has a time limit
                let hold = win.application().map(|app| app.hold());
                let progress = progress_dialog("Uninstalling Silo\u{2026}");
                progress.present(Some(&win));
                working.set(true);
                let win = win.clone();
                let stopped = (progress.clone(), working.clone());
                let working = working.clone();
                when_done(
                    None,
                    || silo_core::uninstall::uninstall(false),
                    move || {
                        let (progress, working) = stopped;
                        working.set(false);
                        progress.force_close();
                    },
                    move |report| {
                        let _hold = hold;
                        working.set(false);
                        progress.force_close();
                        let lines = report.lines();
                        for line in &lines {
                            eprintln!("silo: {line}");
                        }
                        let done = adw::AlertDialog::builder()
                            .heading(report.heading(false).unwrap_or_default())
                            .body(lines.join("\n\n"))
                            .build();
                        done.add_responses(&[("close", "Close")]);
                        done.connect_response(None, move |_, _| {
                            std::process::exit(0);
                        });
                        done.present(Some(&win));
                    },
                );
            }
        });
        dialog.present(Some(&window_for_uninstall));
    });

    uninstall_group.add(&uninstall_row);
    uninstall_page.add(&uninstall_group);

    // Worked out each time the page is shown, as Silo may have been made the
    // default, or a browser removed, since the window opened
    {
        let group = uninstall_group.clone();
        let row = uninstall_row.clone();
        window.connect_visible_page_name_notify(move |win| {
            if win.visible_page_name().as_deref() == Some("uninstall") {
                let choice = current_choice();
                group.set_description(Some(&gtk::glib::markup_escape_text(
                    &silo_core::uninstall::page_description(&choice),
                )));
                row.set_subtitle(&silo_core::uninstall::row_subtitle(&choice));
            }
        });
    }

    // -- assemble window --

    window.add(&welcome_page);
    window.add(&browsers_page);
    window.add(&rules_page);
    window.add(&open_page);
    window.add(&about_page);
    window.add(&uninstall_page);

    // The cursor goes to the filter box whenever the Rules page comes up
    window.connect_visible_page_name_notify(move |win| {
        if win.visible_page_name().as_deref() == Some("rules") {
            let search = rules_list.search.clone();
            gtk::glib::idle_add_local_once(move || {
                search.grab_focus();
            });
        }
    });

    // Show the requested page, welcome if not registered, browsers otherwise
    if let Some(name) = page {
        window.set_visible_page_name(name);
    } else if !is_default {
        window.set_visible_page_name("welcome");
    } else {
        window.set_visible_page_name("browsers");
    }

    // Refresh rules when window regains focus
    {
        let rules_list = refresh_list.clone();
        window.connect_notify_local(Some("is-active"), move |win, _| {
            if win.is_active() {
                rules_list.refill();
            }
        });
    }

    let confirmed = std::rc::Rc::new(std::cell::Cell::new(false));
    window.connect_close_request(move |win| {
        if uninstalling.get() {
            return gtk::glib::Propagation::Stop;
        }

        if is_default {
            return gtk::glib::Propagation::Proceed;
        }

        // Check if Silo is now the default browser
        if silo_core::register::is_silo_default() {
            return gtk::glib::Propagation::Proceed;
        }

        // closing was confirmed in the dialog below
        if confirmed.get() {
            return gtk::glib::Propagation::Proceed;
        }

        // Not default yet: warn the user
        let dialog = adw::AlertDialog::builder()
            .heading("Silo is not your default browser")
            .body("Silo won't work until you set it as your default browser.")
            .build();
        dialog.add_responses(&[("close", "Close anyway"), ("back", "Go back")]);
        dialog.set_response_appearance("close", adw::ResponseAppearance::Destructive);
        dialog.set_response_appearance("back", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("back"));

        let win_ref = win.clone();
        let confirmed = confirmed.clone();
        dialog.connect_response(None, move |_, response| {
            if response == "close" {
                // closed rather than destroyed, so that a picker waiting for
                // this window hears of it while the click is fresh
                confirmed.set(true);
                win_ref.close();
            } else {
                win_ref.set_visible_page_name("welcome");
            }
        });
        dialog.present(Some(win));

        gtk::glib::Propagation::Stop
    });

    window.present();

    window
}

/// A spinner and a line, which stay until `force_close`.
fn progress_dialog(line: &str) -> adw::Dialog {
    let spinner = gtk::Spinner::builder().spinning(true).width_request(32).height_request(32).build();
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .margin_top(24)
        .margin_bottom(24)
        .margin_start(48)
        .margin_end(48)
        .build();
    content.append(&spinner);
    content.append(&gtk::Label::new(Some(line)));
    adw::Dialog::builder().child(&content).can_close(false).build()
}

/// Runs `work` on another thread and `done` on this one with its result, once
/// it has finished. `gave_up` runs instead if the thread ends with no result,
/// or if it takes longer than `limit`.
fn when_done<T: Send + 'static>(
    limit: Option<std::time::Duration>,
    work: impl FnOnce() -> T + Send + 'static,
    gave_up: impl FnOnce() + 'static,
    done: impl FnOnce(T) + 'static,
) {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        tx.send(work()).ok();
    });
    let started = std::time::Instant::now();
    let mut callbacks = Some((gave_up, done));
    gtk::glib::timeout_add_local(std::time::Duration::from_millis(50), move || {
        match rx.try_recv() {
            Ok(result) => {
                if let Some((_, done)) = callbacks.take() {
                    done(result);
                }
                gtk::glib::ControlFlow::Break
            }
            Err(std::sync::mpsc::TryRecvError::Empty)
                if limit.is_none_or(|limit| started.elapsed() <= limit) =>
            {
                gtk::glib::ControlFlow::Continue
            }
            Err(_) => {
                if let Some((gave_up, _)) = callbacks.take() {
                    gave_up();
                }
                gtk::glib::ControlFlow::Break
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{custom_dialog_line, delete_body};
    use silo_core::launcher::LaunchError;

    const COMMAND: fn() -> LaunchError = || LaunchError::UnclosedQuoteInCommand { command: "\"b".into() };
    const ARGS: fn() -> LaunchError = || LaunchError::UnclosedQuote { arguments: "'x".into() };

    fn line(
        taken: bool,
        check: Result<(), LaunchError>,
        listed: Option<&str>,
        missing: bool,
    ) -> Option<(String, bool)> {
        custom_dialog_line("Work", taken, check, listed.map(String::from), missing)
    }

    #[test]
    fn nothing_wrong_shows_no_line() {
        assert_eq!(line(false, Ok(()), None, false), None);
    }

    #[test]
    fn each_fault_has_its_own_line_and_only_the_missing_program_still_allows_saving() {
        assert_eq!(
            line(true, Ok(()), None, false),
            Some(("You already have a custom browser called \"Work\".".into(), true))
        );
        assert_eq!(
            line(false, Err(COMMAND()), None, false),
            Some(("The command has a quote that isn't closed.".into(), true))
        );
        assert_eq!(
            line(false, Err(ARGS()), None, false),
            Some(("The arguments have a quote that isn't closed.".into(), true))
        );
        assert_eq!(
            line(false, Ok(()), Some("Firefox"), false),
            Some(("Silo already lists this browser as \"Firefox\".".into(), true))
        );
        assert_eq!(
            line(false, Ok(()), None, true),
            Some(("Silo can't find this program.".into(), false))
        );
    }

    #[test]
    fn when_several_apply_the_first_in_the_order_given_wins() {
        let all = |taken, check, listed| line(taken, check, listed, true);
        assert_eq!(all(true, Err(COMMAND()), Some("F")).unwrap().0, "You already have a custom browser called \"Work\".");
        assert_eq!(all(false, Err(COMMAND()), Some("F")).unwrap().0, "The command has a quote that isn't closed.");
        assert_eq!(all(false, Err(ARGS()), Some("F")).unwrap().0, "The arguments have a quote that isn't closed.");
        assert_eq!(all(false, Ok(()), Some("F")).unwrap().0, "Silo already lists this browser as \"F\".");
        assert_eq!(all(false, Ok(()), None).unwrap().0, "Silo can't find this program.");
    }

    #[test]
    fn the_delete_dialog_says_what_uses_the_browser() {
        assert_eq!(
            delete_body(3, true),
            "3 rules use it, and it opens links that no rule matches. Choose where those links open instead."
        );
        assert_eq!(
            delete_body(1, true),
            "1 rule uses it, and it opens links that no rule matches. Choose where those links open instead."
        );
        assert_eq!(delete_body(3, false), "3 rules use it. Choose where their links open instead.");
        assert_eq!(delete_body(1, false), "1 rule uses it. Choose where its links open instead.");
        assert_eq!(delete_body(0, true), "It opens links that no rule matches. Choose where they open instead.");
    }
}
