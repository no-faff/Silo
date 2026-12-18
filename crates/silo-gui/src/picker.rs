use adw::prelude::*;
use silo_core::browser::BrowserEntry;
use silo_core::config::{self, BrowserRef, Config};
use silo_core::rule::{Gone, Route};
use std::cell::{Cell, RefCell};
use std::ffi::{CStr, OsString, c_char, c_int, c_ulong, c_void};
use std::rc::Rc;

static CSS_INIT: std::sync::Once = std::sync::Once::new();

/// Some desktops give focus to whatever window is under the mouse: Hyprland
/// and Sway always, GNOME and KDE when the person turns it on. There, losing
/// focus does not mean the picker was left behind. Hyprland and Sway each set
/// their own variable in the session they run, and GNOME and KDE are named in
/// `XDG_CURRENT_DESKTOP`. Each desktop's setting is read only where it is the
/// one running.
fn focus_follows_mouse(
    var: impl Fn(&str) -> Option<OsString>,
    gnome_focus_mode: impl Fn() -> Option<String>,
    kwinrc: impl Fn() -> Vec<String>,
) -> bool {
    let tiling = ["HYPRLAND_INSTANCE_SIGNATURE", "SWAYSOCK"]
        .iter()
        .any(|name| var(name).is_some_and(|value| !value.is_empty()));
    let current = var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let current = current.to_string_lossy();
    let desktop_is = |name: &str| current.split(':').any(|part| part == name);
    tiling
        || desktop_is("GNOME")
            && gnome_focus_mode().is_some_and(|mode| mode == "sloppy" || mode == "mouse")
        || desktop_is("KDE") && kwin_follows_mouse(&kwinrc())
}

/// Whether KWin's focus policy is one that follows the mouse. `files` are the
/// `kwinrc` files in the order KConfig reads them, and the first that sets the
/// policy counts. It is saved by name, and KConfig reads its number as well.
fn kwin_follows_mouse(files: &[String]) -> bool {
    let policy = files.iter().find_map(|file| {
        let mut windows = false;
        file.lines().map(str::trim).find_map(|line| {
            if line.starts_with('[') {
                windows = line == "[Windows]";
                return None;
            }
            let (key, value) = line.split_once('=')?;
            (windows && key.trim() == "FocusPolicy").then(|| value.trim().to_lowercase())
        })
    });
    // Plasma 5 has the last choice as well
    matches!(
        policy.as_deref(),
        Some("focusfollowsmouse" | "focusundermouse" | "focusstrictlyundermouse" | "1" | "2" | "3")
    )
}

/// GNOME's focus setting, or None where its schema is not installed.
fn gnome_focus_mode() -> Option<String> {
    // asking for settings of a schema that is missing ends the program, so it
    // is looked up first
    let schema = gtk::gio::SettingsSchemaSource::default()?
        .lookup("org.gnome.desktop.wm.preferences", true)?;
    let settings =
        gtk::gio::Settings::new_full(&schema, None::<&gtk::gio::SettingsBackend>, None);
    Some(settings.string("focus-mode").to_string())
}

/// The `kwinrc` files there are, the person's own first.
fn kwinrc_files() -> Vec<String> {
    config_files("kwinrc")
}

/// The texts of the files at `name` in the config folders, the person's own
/// first, then the system's.
fn config_files(name: &str) -> Vec<String> {
    let system = std::env::var("XDG_CONFIG_DIRS").ok().filter(|dirs| !dirs.is_empty());
    let system = system.as_deref().unwrap_or("/etc/xdg").split(':');
    std::iter::once(gtk::glib::user_config_dir())
        .chain(system.filter(|dir| dir.starts_with('/')).map(std::path::PathBuf::from))
        .filter_map(|dir| std::fs::read_to_string(dir.join(name)).ok())
        .collect()
}

/// Which of GTK's two signs says whether the picker has focus.
#[derive(Clone, Copy, Debug, PartialEq)]
enum FocusSign {
    /// The toplevel's FOCUSED state. A resize drag on Wayland leaves it set.
    Focused,
    /// The window's is-active property, with the window manager's active
    /// window to tell a grab from a move of focus (see `close_when_left`).
    IsActive,
}

impl FocusSign {
    /// The sign for `window`'s display.
    fn of(window: &adw::ApplicationWindow) -> Self {
        let display = WidgetExt::display(window);
        let Some(x11) = X11::of(&display) else {
            return FocusSign::Focused;
        };
        focus_sign(x11.supports_focused_hint(), &x11.window_manager_name(), || {
            let dirs = std::iter::once(gtk::glib::user_config_dir())
                .chain(gtk::glib::system_config_dirs())
                .collect::<Vec<_>>();
            openbox_rc(
                x11.root_text("_OB_CONFIG_FILE"),
                |path| std::fs::read_to_string(path).ok(),
                &dirs,
            )
        })
    }

    fn has_focus(self, window: &impl IsA<gtk::Window>) -> bool {
        let window = window.upcast_ref::<gtk::Window>();
        match self {
            FocusSign::Focused => window
                .surface()
                .and_downcast::<gtk::gdk::Toplevel>()
                .is_some_and(|t| t.state().contains(gtk::gdk::ToplevelState::FOCUSED)),
            FocusSign::IsActive => window.is_active(),
        }
    }
}

/// The sign to read on a window manager called `wm_name`, which supports
/// `_NET_WM_STATE_FOCUSED` or not. `openbox_rc` gives the text of the
/// settings file Openbox is using, where that is known.
///
/// GTK on X11 takes FOCUSED from that hint, and where the window manager does
/// not support it GTK keeps FOCUSED set for good, so the picker would never
/// close. is-active follows focus there instead. It is read only where focus
/// is known not to follow the mouse: anywhere else the picker would close as
/// the pointer left it, and losing the link is worse than a picker that waits
/// for Escape.
fn focus_sign(
    supports_focused_hint: bool,
    wm_name: &str,
    openbox_rc: impl FnOnce() -> Option<String>,
) -> FocusSign {
    if supports_focused_hint || wm_name != "Openbox" {
        return FocusSign::Focused;
    }
    match openbox_rc() {
        Some(rc) if !openbox_follows_mouse(&rc) => FocusSign::IsActive,
        _ => FocusSign::Focused,
    }
}

/// The text of the settings file Openbox is using. Openbox names a file it
/// was started with (`--config-file`, as LXDE does) in `_OB_CONFIG_FILE`, given
/// here as `named`. Otherwise it takes the first `openbox/rc.xml` in `dirs`,
/// the config folders in order, passing over one that is not an Openbox
/// settings file. None where that file can't be read.
fn openbox_rc(
    named: Option<String>,
    read: impl Fn(&std::path::Path) -> Option<String>,
    dirs: &[std::path::PathBuf],
) -> Option<String> {
    let is_openbox = |text: &String| text.contains("<openbox_config");
    match named {
        // a relative path is relative to where Openbox was started
        Some(path) => {
            let path = std::path::Path::new(&path);
            path.is_absolute().then(|| read(path)).flatten().filter(is_openbox)
        }
        None => dirs
            .iter()
            .find_map(|dir| read(&dir.join("openbox/rc.xml")).filter(is_openbox)),
    }
}

/// Whether an Openbox settings file has focus follow the mouse. Openbox reads
/// `<focus><followMouse>` as true when it says yes, true or on, in any case;
/// without it, focus is given by a click.
fn openbox_follows_mouse(rc: &str) -> bool {
    let mut text = String::with_capacity(rc.len());
    let mut rest = rc;
    while let Some(start) = rest.find("<!--") {
        text.push_str(&rest[..start]);
        rest = rest[start..].find("-->").map_or("", |end| &rest[start + end + 3..]);
    }
    text.push_str(rest);
    let value = (|| {
        let focus = text.split_once("<focus>")?.1.split_once("</focus>")?.0;
        Some(focus.split_once("<followMouse>")?.1.split_once("</followMouse>")?.0.trim())
    })();
    value.is_some_and(|v| ["yes", "true", "on"].iter().any(|t| v.eq_ignore_ascii_case(t)))
}

/// What Silo asks the X server and window manager, through GTK's X11 backend
/// and libX11.
///
/// Their functions are looked up when Silo runs rather than linked: a GTK
/// built without X11 does not have them, and a linked function that is missing
/// stops Silo from starting at all. On an X11 display they are there, since
/// GTK's X11 backend is in use and links libX11. A function not found makes
/// the answer unknown.
struct X11 {
    display: gtk::gdk::Display,
    xdisplay: *mut c_void,
    screen: *mut c_void,
}

const XA_WINDOW: c_ulong = 33;

impl X11 {
    /// None unless `display` is X11.
    fn of(display: &gtk::gdk::Display) -> Option<Self> {
        use gtk::glib::object::ObjectType;
        type Of = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
        if display.type_().name() != "GdkX11Display" {
            return None;
        }
        let get_xdisplay: Of = Self::find(c"gdk_x11_display_get_xdisplay")?;
        let get_screen: Of = Self::find(c"gdk_x11_display_get_screen")?;
        // SAFETY: both take the GdkX11Display `display` is
        let (xdisplay, screen) = unsafe {
            let ptr = display.as_ptr().cast();
            (get_xdisplay(ptr), get_screen(ptr))
        };
        (!xdisplay.is_null() && !screen.is_null()).then(|| X11 {
            display: display.clone(),
            xdisplay,
            screen,
        })
    }

    /// The function called `name`, as type `F`, which must be the type of a C
    /// function pointer matching its declaration.
    fn find<F: Copy>(name: &CStr) -> Option<F> {
        // SAFETY: dlsym with RTLD_DEFAULT only looks a name up in the
        // libraries already loaded
        let found = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
        if found.is_null() || std::mem::size_of::<F>() != std::mem::size_of_val(&found) {
            return None;
        }
        // SAFETY: F is a function pointer type, the size of a pointer
        Some(unsafe { std::mem::transmute_copy::<*mut c_void, F>(&found) })
    }

    fn supports_focused_hint(&self) -> bool {
        type Supports = unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int;
        let Some(supports) = Self::find::<Supports>(c"gdk_x11_screen_supports_net_wm_hint") else {
            // unknown: FOCUSED, which never closes the picker wrongly
            return true;
        };
        // SAFETY: a GdkX11Screen and a NUL-terminated name
        unsafe { supports(self.screen, c"_NET_WM_STATE_FOCUSED".as_ptr()) != 0 }
    }

    fn window_manager_name(&self) -> String {
        type Name = unsafe extern "C" fn(*mut c_void) -> *const c_char;
        let Some(name) = Self::find::<Name>(c"gdk_x11_screen_get_window_manager_name") else {
            return String::new();
        };
        // SAFETY: a GdkX11Screen; the name belongs to GTK and is copied at once
        unsafe {
            let name = name(self.screen);
            if name.is_null() {
                String::new()
            } else {
                CStr::from_ptr(name).to_string_lossy().into_owned()
            }
        }
    }

    /// The X window of `surface`.
    fn xid(&self, surface: &gtk::gdk::Surface) -> Option<c_ulong> {
        use gtk::glib::object::ObjectType;
        type Xid = unsafe extern "C" fn(*mut c_void) -> c_ulong;
        if surface.display() != self.display {
            return None;
        }
        let xid = Self::find::<Xid>(c"gdk_x11_surface_get_xid")?;
        // SAFETY: a surface of this GdkX11Display is a GdkX11Surface
        Some(unsafe { xid(surface.as_ptr().cast()) }).filter(|&id| id != 0)
    }

    /// The window the window manager has made active, 0 for none.
    fn active_window(&self) -> Option<c_ulong> {
        let (kind, format, data) = self.root_property("_NET_ACTIVE_WINDOW")?;
        let one = data.len() == std::mem::size_of::<c_ulong>();
        if kind != XA_WINDOW || format != 32 || !one {
            return None;
        }
        Some(c_ulong::from_ne_bytes(data.try_into().ok()?))
    }

    /// A text property of the root window.
    fn root_text(&self, name: &str) -> Option<String> {
        let (_, format, data) = self.root_property(name)?;
        (format == 8).then(|| String::from_utf8(data).ok()).flatten()
    }

    /// The type, format and bytes of the root window's property `name`. A
    /// format 32 property comes as one C long for each item.
    fn root_property(&self, name: &str) -> Option<(c_ulong, c_int, Vec<u8>)> {
        use std::ffi::{c_long, c_uchar};
        type InternAtom = unsafe extern "C" fn(*mut c_void, *const c_char, c_int) -> c_ulong;
        type RootWindow = unsafe extern "C" fn(*mut c_void) -> c_ulong;
        type GetProperty = unsafe extern "C" fn(
            *mut c_void,
            c_ulong,
            c_ulong,
            c_long,
            c_long,
            c_int,
            c_ulong,
            *mut c_ulong,
            *mut c_int,
            *mut c_ulong,
            *mut c_ulong,
            *mut *mut c_uchar,
        ) -> c_int;
        type Free = unsafe extern "C" fn(*mut c_void) -> c_int;
        let intern_atom = Self::find::<InternAtom>(c"XInternAtom")?;
        let root_window = Self::find::<RootWindow>(c"XDefaultRootWindow")?;
        let get_property = Self::find::<GetProperty>(c"XGetWindowProperty")?;
        let free = Self::find::<Free>(c"XFree")?;
        let name = std::ffi::CString::new(name).ok()?;
        // SAFETY: each is the libX11 function of that name, called as declared
        // in X11/Xlib.h on the display GTK opened. The data XGetWindowProperty
        // gives is copied, then freed with XFree on every path.
        unsafe {
            // only_if_exists: a property never set has no atom
            let atom = intern_atom(self.xdisplay, name.as_ptr(), 1);
            if atom == 0 {
                return None;
            }
            let (mut kind, mut format, mut items, mut after) = (0, 0, 0, 0);
            let mut data: *mut c_uchar = std::ptr::null_mut();
            // AnyPropertyType, up to 4096 longs
            let status = get_property(
                self.xdisplay,
                root_window(self.xdisplay),
                atom,
                0,
                4096,
                0,
                0,
                &mut kind,
                &mut format,
                &mut items,
                &mut after,
                &mut data,
            );
            if data.is_null() {
                return None;
            }
            let unit = match format {
                8 => 1,
                16 => std::mem::size_of::<std::ffi::c_short>(),
                32 => std::mem::size_of::<c_long>(),
                _ => 0,
            };
            let bytes = (status == 0 && kind != 0 && unit != 0)
                .then(|| std::slice::from_raw_parts(data, items as usize * unit).to_vec());
            free(data.cast());
            Some((kind, format, bytes?))
        }
    }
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

/// What the picker is for: the link, and what is shown and saved about it.
pub struct Link<'a> {
    pub url: &'a str,
    pub heading: Option<&'a str>,
    pub hint: Option<&'a str>,
    pub was_redirected: bool,
    pub office_doc: Option<silo_core::url::OfficeDocType>,
    /// The pattern a rule saved with "Always" has; the heading when `None`.
    pub rule_pattern: Option<&'a str>,
    /// The saved browser for this link that was not found.
    pub gone: Option<Missing<'a>>,
}

/// A saved browser that was not found, and what the link is matched on, so it
/// can be matched again when the settings change.
#[derive(Clone, Copy)]
pub struct Missing<'a> {
    pub gone: &'a Gone,
    pub domain: &'a str,
    pub path: &'a str,
}

/// Returns the picker window so callers can overlay dialogs on it.
pub fn show(
    app: &adw::Application,
    link: &Link,
    browsers: &[BrowserEntry],
    config: &Config,
) -> adw::ApplicationWindow {
    let Link { url, heading, hint, was_redirected, office_doc, rule_pattern, gone } = *link;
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
    let close_on_focus_loss = Rc::new(RefCell::new(CloseOnFocusLoss::default()));
    settings_btn.connect_clicked(move |_| {
        if crate::settings::present_open(&app_for_settings).is_none() {
            let config = config::load();
            let browsers = silo_core::browser::discover_with_config(&config);
            crate::settings::show(&app_for_settings, &config, &browsers);
        }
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
    let scrolled = gtk::ScrolledWindow::builder()
        .child(&list_box)
        .vexpand(true)
        .build();

    // -- assemble layout --

    let content_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .build();
    let banner = gone.map(|missing| gone_banner(app, missing));
    if let Some(banner) = &banner {
        content_box.append(&banner.widget);
    }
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

    let list = Rc::new(PickerList {
        list_box: list_box.clone(),
        scrolled: scrolled.clone(),
        entries: RefCell::new(browsers.to_vec()),
        url: url.clone(),
        pattern: rule_pattern_str.clone(),
        show_buttons,
        waiting,
        banner,
    });
    fill_rows(&list, &window);

    // -- row activation handler (open once, no rule) --

    {
        let list = Rc::downgrade(&list);
        let window_ref = window.clone();
        list_box.connect_row_activated(move |_, row| {
            let Some(list) = list.upgrade() else {
                return;
            };
            if let Some(entry) = list.entry(row.index() as usize) {
                open_once(&window_ref, &list.url, &entry);
            }
        });
    }

    // -- keyboard shortcuts: 1-9, 0, Escape --

    let key_controller = gtk::EventControllerKey::new();
    let list_for_keys = Rc::downgrade(&list);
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
            && let Some(list) = list_for_keys.upgrade()
            && let Some(entry) = list.entry(i)
        {
            open_once(&window_for_keys, &list.url, &entry);
            return gtk::glib::Propagation::Stop;
        }

        gtk::glib::Propagation::Proceed
    });

    window.add_controller(key_controller);

    // The window keeps the list alive. Every handler holds it weakly, so with
    // no owner the rows and the number keys would do nothing.
    {
        let owned = list.clone();
        window.connect_unrealize(move |_| {
            let _ = &owned;
        });
    }

    watch_config(&list, &window);

    // modal so it takes focus even when settings is open behind. A modal
    // window takes all input from the other windows of its group, and the
    // Settings window is modal too, so the picker has a group of its own
    // and neither blocks the other.
    gtk::WindowGroup::new().add_window(&window);
    window.set_modal(true);
    window.present();

    let sign = FocusSign::of(&window);
    stay_for_settings(app, &window, &close_on_focus_loss, sign);

    // Close when another window takes focus. This reads the toplevel's
    // FOCUSED state rather than the window's is-active property wherever
    // FOCUSED follows focus (see focus_sign): dragging a resize edge on
    // Wayland clears is-active for the length of the drag while the toplevel
    // keeps FOCUSED, so is-active would close the picker the moment its edge
    // is grabbed. Not done where focus follows the mouse: the picker would
    // close as soon as the pointer left it.
    if !focus_follows_mouse(|name| std::env::var_os(name), gnome_focus_mode, kwinrc_files)
        && let Some(toplevel) = window
            .surface()
            .and_then(|s| s.downcast::<gtk::gdk::Toplevel>().ok())
    {
        let window_for_focus = window.downgrade();
        let state = close_on_focus_loss.clone();
        let closing = Rc::new(Cell::new(false));
        let changed = Rc::new(move || {
            let Some(window) = window_for_focus.upgrade() else {
                return;
            };
            if state.borrow_mut().focus(sign.has_focus(&window)) && !closing.replace(true) {
                // GTK emits the FOCUSED change from inside its handling of
                // the compositor's configure event and keeps using the
                // window's surface once the handler returns. Closing the
                // window here destroys that surface under GTK and Silo
                // crashes, so the close waits until GTK has finished, and
                // happens only if the window still has no focus by then.
                let (window, state, closing) = (window.downgrade(), state.clone(), closing.clone());
                gtk::glib::idle_add_local_once(move || match sign {
                    FocusSign::Focused => close_without_focus(&window, &state, &closing, sign),
                    FocusSign::IsActive => close_when_left(window, state, closing),
                });
            }
        });
        let on_state = changed.clone();
        toplevel.connect_notify_local(Some("state"), move |_, _| on_state());
        window.connect_is_active_notify(move |_| changed());
    }

    window
}

/// Closes the picker if it still has no focus.
fn close_without_focus(
    window: &gtk::glib::WeakRef<adw::ApplicationWindow>,
    state: &Rc<RefCell<CloseOnFocusLoss>>,
    closing: &Cell<bool>,
    sign: FocusSign,
) {
    closing.set(false);
    if let Some(window) = window.upgrade().filter(|w| w.is_visible())
        && state.borrow_mut().focus(sign.has_focus(&window))
    {
        window.close();
    }
}

/// Closes the picker, read by is-active, once the window manager has made
/// another window active, or none.
///
/// is-active also falls while the window manager holds the keyboard without
/// moving focus: while the person drags the picker by its header or edges,
/// cycles through windows with Alt+Tab, or has a window menu open. The window
/// manager's active window stays the picker then, so it is asked, and asked
/// again while the picker has no focus, since the focus that comes back or
/// leaves as the grab ends may bring no further change of is-active. Where it
/// can't be asked the picker stays.
fn close_when_left(
    window: gtk::glib::WeakRef<adw::ApplicationWindow>,
    state: Rc<RefCell<CloseOnFocusLoss>>,
    closing: Rc<Cell<bool>>,
) {
    // true when it is settled, closed or not
    let settled = move || {
        let Some(picker) = window.upgrade().filter(|w| w.is_visible()) else {
            return true;
        };
        if FocusSign::IsActive.has_focus(&picker) {
            closing.set(false);
            return true;
        }
        let display = WidgetExt::display(&picker);
        let x11 = X11::of(&display);
        let left = x11.as_ref().and_then(|x11| {
            let picker = x11.xid(&picker.surface()?)?;
            Some(x11.active_window()? != picker)
        });
        match left {
            Some(true) => {
                close_without_focus(&window, &state, &closing, FocusSign::IsActive);
                true
            }
            Some(false) => false,
            None => {
                closing.set(false);
                true
            }
        }
    };
    if !settled() {
        gtk::glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
            if settled() {
                gtk::glib::ControlFlow::Break
            } else {
                gtk::glib::ControlFlow::Continue
            }
        });
    }
}

/// The line that says a saved browser for this link was not found, with a
/// button to the setting that names it.
fn gone_banner(
    app: &adw::Application,
    missing: Missing,
) -> Banner {
    // plain text: a pattern may hold an "&"
    let widget = adw::Banner::builder().use_markup(false).revealed(true).build();
    let gone = Rc::new(RefCell::new(missing.gone.clone()));
    set_line(&widget, missing.gone);

    let app = app.clone();
    let about = gone.clone();
    widget.connect_button_clicked(move |_| {
        let gone = about.borrow().clone();
        match gone {
            Gone::Rule { pattern, browser, .. } => {
                crate::settings::edit_rule(&app, &pattern, &browser)
            }
            Gone::Fallback { .. } => crate::settings::show_rules_page(&app),
        };
    });
    Banner {
        widget,
        gone,
        domain: missing.domain.to_string(),
        path: missing.path.to_string(),
    }
}

/// Puts the line about `gone` and its button on the banner.
fn set_line(banner: &adw::Banner, gone: &Gone) {
    let (Gone::Rule { browser, listed, .. } | Gone::Fallback { browser, listed }) = gone;
    let installed = listed
        .then(|| silo_core::desktop::find_by_id(&browser.desktop_file))
        .flatten()
        .map(|entry| entry.name);
    banner.set_title(&silo_core::rule::gone_line(gone, installed.as_deref()));
    banner.set_button_label(Some(match gone {
        Gone::Rule { .. } => "Edit rule",
        Gone::Fallback { .. } => "Open Settings",
    }));
}

/// Says the browser did not start, over the picker, which stays open.
fn show_launch_error(
    window: &adw::ApplicationWindow,
    entry: &BrowserEntry,
    error: &silo_core::launcher::LaunchError,
) {
    crate::app::launch_failure_dialog(entry, error, || {}).present(Some(window));
}

/// What the picker's rows are built from and what their handlers act on. A
/// handler reads its entry from `entries` when it runs, so after the list is
/// rebuilt a row and the entry behind it cannot disagree.
struct PickerList {
    list_box: gtk::ListBox,
    scrolled: gtk::ScrolledWindow,
    entries: RefCell<Vec<BrowserEntry>>,
    url: String,
    pattern: String,
    show_buttons: bool,
    /// See the unrealize handler in `show`: shared with the "Always" buttons.
    waiting: Rc<RefCell<Option<(BrowserEntry, String)>>>,
    banner: Option<Banner>,
}

/// The line about a saved browser that was not found.
struct Banner {
    widget: adw::Banner,
    /// What the line and its button are about.
    gone: Rc<RefCell<Gone>>,
    domain: String,
    path: String,
}

impl PickerList {
    fn entry(&self, index: usize) -> Option<BrowserEntry> {
        self.entries.borrow().get(index).cloned()
    }

    /// What the banner is about, while it is shown.
    fn gone(&self) -> Option<Gone> {
        self.banner
            .as_ref()
            .filter(|banner| banner.widget.is_revealed())
            .map(|banner| banner.gone.borrow().clone())
    }
}

/// Opens the link in `entry` without saving a rule, then closes the picker, or
/// says why the browser did not start and keeps the picker.
fn open_once(window: &adw::ApplicationWindow, url: &str, entry: &BrowserEntry) {
    save_window_size(window);
    if let Err(e) = silo_core::launcher::launch(entry, url) {
        show_launch_error(window, entry, &e);
        return;
    }
    window.close();
}

/// Adds a row to the list for each entry in `list.entries`, with the "Always"
/// and "Once" buttons where the link has a rule pattern.
fn fill_rows(list: &Rc<PickerList>, window: &adw::ApplicationWindow) {
    let entries = list.entries.borrow().clone();
    // "Always" changes the rule the banner is about, where it is about one
    let gone = list.gone();
    let always_for = silo_core::rule::links_of(match &gone {
        Some(Gone::Rule { pattern, .. }) => pattern,
        _ => &list.pattern,
    });
    for (i, entry) in entries.iter().enumerate() {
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

        if list.show_buttons {
            let always_btn = gtk::Button::builder()
                .label("Always")
                .css_classes(["picker-btn", "always-btn"])
                .valign(gtk::Align::Center)
                .tooltip_text(format!(
                    "Always open {always_for} in {}",
                    entry.display_name
                ))
                .build();

            let once_btn = gtk::Button::builder()
                .label("Once")
                .css_classes(["picker-btn", "once-btn"])
                .valign(gtk::Align::Center)
                .tooltip_text(format!("Open in {}", entry.display_name))
                .build();

            row.add_suffix(&always_btn);
            row.add_suffix(&once_btn);

            {
                let weak = Rc::downgrade(list);
                let win = window.clone();
                once_btn.connect_clicked(move |_| {
                    let Some(list) = weak.upgrade() else {
                        return;
                    };
                    if let Some(entry) = list.entry(i) {
                        open_once(&win, &list.url, &entry);
                    }
                });
            }

            {
                let weak = Rc::downgrade(list);
                let win = window.clone();
                always_btn.connect_clicked(move |_| {
                    let Some(list) = weak.upgrade() else {
                        return;
                    };
                    let Some(entry) = list.entry(i) else {
                        return;
                    };
                    always_open(&win, &list, &entry);
                });
            }
        }

        if !shortcut.is_empty() {
            let shortcut_label = gtk::Label::builder()
                .label(&shortcut)
                .css_classes(["dim-label"])
                .build();
            row.add_suffix(&shortcut_label);
        }

        list.list_box.append(&row);
    }
}

/// Saves a rule sending the link's pattern to `entry` and opens the link. If
/// the rule cannot be saved, says so first, and opens the link once the
/// message is closed.
fn always_open(window: &adw::ApplicationWindow, list: &PickerList, entry: &BrowserEntry) {
    // a message about the last choice is still on screen
    if list.waiting.borrow().is_some() {
        return;
    }
    // Save the rule first and say if it could not be: the browser
    // opening takes the picker's focus, and the picker closes with it.
    if let Err(e) = save_rule(list.gone().as_ref(), &list.pattern, entry, window) {
        *list.waiting.borrow_mut() = Some((entry.clone(), list.url.clone()));
        let waiting = list.waiting.clone();
        let win = window.clone();
        crate::app::show_save_error(Some(window.upcast_ref()), &e, move || {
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
    if let Err(e) = silo_core::launcher::launch(entry, &list.url) {
        show_launch_error(window, entry, &e);
        return;
    }
    window.close();
}

/// Rebuilds the rows from the saved settings whenever the settings file
/// changes, so a browser corrected, hidden, renamed, moved or deleted in
/// Settings while the picker is open is the one the picker opens. A save
/// usually writes the file in several steps, so the rows are rebuilt once,
/// shortly after the last of them. The monitor and the pending rebuild stop
/// when the picker closes.
fn watch_config(list: &Rc<PickerList>, window: &adw::ApplicationWindow) {
    let file = gtk::gio::File::for_path(config::config_path());
    let Ok(monitor) = file.monitor_file(
        gtk::gio::FileMonitorFlags::NONE,
        gtk::gio::Cancellable::NONE,
    ) else {
        return;
    };

    let pending: Rc<RefCell<Option<gtk::glib::SourceId>>> = Rc::new(RefCell::new(None));
    {
        let pending = pending.clone();
        let list = Rc::downgrade(list);
        let window = window.downgrade();
        monitor.connect_changed(move |_, _, _, _| {
            if let Some(id) = pending.borrow_mut().take() {
                id.remove();
            }
            let fired = pending.clone();
            let list = list.clone();
            let window = window.clone();
            let id = gtk::glib::timeout_add_local_once(
                std::time::Duration::from_millis(150),
                move || {
                    // the source is finished: nothing is left to remove
                    fired.borrow_mut().take();
                    if let (Some(list), Some(window)) = (list.upgrade(), window.upgrade()) {
                        refresh(&list, &window);
                    }
                },
            );
            *pending.borrow_mut() = Some(id);
        });
    }

    window.connect_unrealize(move |_| {
        if let Some(id) = pending.borrow_mut().take() {
            id.remove();
        }
        monitor.cancel();
    });
}

/// Shows the browsers as the saved settings now list them, if that differs
/// from what the picker shows. A file that cannot be read as settings leaves
/// the picker as it is. The highlighted row stays on its browser, or goes to
/// the row now in its place; the scroll position stays, and so does keyboard
/// focus on a row. When no browser is left the picker closes and Silo says so,
/// as it does for a link that arrives when there is none.
fn refresh(list: &Rc<PickerList>, window: &adw::ApplicationWindow) {
    if config::problem().is_some() {
        return;
    }
    let (config, detected) = crate::app::load_config_and_detect();
    // the link is matched again, as the setting may have been changed and
    // still find no browser, or another may now be the one at fault
    let mut banner_changed = false;
    // the browser the link goes to, once the fault the line named is mended
    let mut mended = None;
    if let Some(banner) = &list.banner {
        let was = list.gone();
        match silo_core::rule::destination(&config, &detected, &banner.domain, &banner.path) {
            Route::Ask(Some(gone)) => {
                set_line(&banner.widget, &gone);
                banner.widget.set_revealed(true);
                *banner.gone.borrow_mut() = gone;
            }
            route => {
                banner.widget.set_revealed(false);
                if let Route::Open(entry) = route
                    && was.is_some()
                {
                    mended = Some(entry);
                }
            }
        }
        banner_changed = was != list.gone();
    }
    // a picker opened with the line keeps something to choose once it is fixed
    let fresh = silo_core::browser::picker_browsers(detected, &config, list.banner.is_some());
    if *list.entries.borrow() == fresh && !banner_changed {
        return;
    }

    if fresh.is_empty() {
        if let Some(app) = window.application().and_downcast::<adw::Application>() {
            crate::app::show_error_dialog(&app, "No browsers found", "Install a browser and try again.");
        }
        window.close();
        return;
    }

    let selected = list.list_box.selected_row().map(|row| row.index() as usize);
    let focus_in_list = GtkWindowExt::focus(window)
        .is_some_and(|w| w == list.list_box || w.is_ancestor(&list.list_box));
    let adjustment = list.scrolled.vadjustment();
    let scroll = adjustment.value();

    let mended = mended.and_then(|entry| row_of(&fresh, &entry));
    let highlight = mended.or_else(|| highlight_after(&list.entries.borrow(), selected, &fresh));
    *list.entries.borrow_mut() = fresh;
    list.list_box.remove_all();
    fill_rows(list, window);

    if let Some(row) = highlight.and_then(|i| list.list_box.row_at_index(i as i32)) {
        list.list_box.select_row(Some(&row));
        if focus_in_list || mended.is_some() {
            row.grab_focus();
        }
    }
    // the new rows have no size until they are laid out
    gtk::glib::idle_add_local_once(move || adjustment.set_value(scroll));
}

/// Whether the picker closes when another window takes focus. It stays while any
/// Silo Settings window is up.
#[derive(Default)]
struct CloseOnFocusLoss {
    had_focus: bool,
    settings_up: bool,
}

impl CloseOnFocusLoss {
    /// Takes whether the picker has focus now. True when it is to close.
    fn focus(&mut self, focused: bool) -> bool {
        self.had_focus |= focused;
        !focused && self.had_focus && !self.settings_up
    }

    fn settings_opened(&mut self) {
        self.settings_up = true;
    }

    /// Takes whether another Settings window is up and whether the picker has
    /// focus now. True when the picker is to come forward.
    fn settings_gone(&mut self, any_left: bool, focused: bool) -> bool {
        if any_left || !self.settings_up {
            return false;
        }
        // it may come forward without focus, and is not to close at once. One
        // that has focus already is not told of it again
        *self = CloseOnFocusLoss { had_focus: focused, settings_up: false };
        true
    }
}

/// The row of `entry` in the picker's list.
fn row_of(entries: &[BrowserEntry], entry: &BrowserEntry) -> Option<usize> {
    entries
        .iter()
        .position(|b| b.answers_to(&entry.desktop_file, entry.profile_args.as_deref()))
}

/// Holds `picker` open while any Silo Settings window is up, one that was
/// open before it or one opened since, and brings it forward once none is left.
fn stay_for_settings(
    app: &adw::Application,
    picker: &adw::ApplicationWindow,
    state: &Rc<RefCell<CloseOnFocusLoss>>,
    sign: FocusSign,
) {
    let watch = {
        let (picker, state) = (picker.downgrade(), state.clone());
        move |app: &adw::Application, window: &gtk::Window| {
            if window.is::<adw::PreferencesWindow>() {
                watch_settings(app, &picker, &state, sign, window);
            }
        }
    };
    for window in app.windows() {
        watch(app, &window);
    }
    let app_for_added = app.clone();
    let added = app.connect_window_added(move |_, window| watch(&app_for_added, window));
    // the application outlives the picker
    let added = Cell::new(Some(added));
    let app = app.clone();
    picker.connect_unrealize(move |_| {
        if let Some(added) = added.take() {
            app.disconnect(added);
        }
    });
}

fn watch_settings(
    app: &adw::Application,
    picker: &gtk::glib::WeakRef<adw::ApplicationWindow>,
    state: &Rc<RefCell<CloseOnFocusLoss>>,
    sign: FocusSign,
    settings: &gtk::Window,
) {
    state.borrow_mut().settings_opened();
    // The picker comes forward as the window is closed, while that still has
    // the keyboard: GNOME may give a window no focus if it asks once the
    // window has gone. Settings' own handler is connected after this one where
    // the picker was there first, so this one is an after-handler, which runs
    // only when no other handler has stopped the close
    let (app_at_close, picker_at_close) = (app.clone(), picker.clone());
    settings.connect_local("close-request", true, move |values| {
        let closing = values[0].get::<gtk::Window>().expect("the window closing");
        let another = app_at_close
            .windows()
            .iter()
            .any(|w| *w != closing && w.is::<adw::PreferencesWindow>());
        if !another && let Some(picker) = picker_at_close.upgrade().filter(|p| p.is_realized()) {
            picker.present();
        }
        Some(false.to_value())
    });
    let (app, picker, state) = (app.clone(), picker.clone(), state.clone());
    // a destroyed window does not emit destroy while anything still holds it,
    // but it is always unrealized
    settings.connect_unrealize(move |_| {
        let (app, picker, state) = (app.clone(), picker.clone(), state.clone());
        gtk::glib::idle_add_local_once(move || {
            // a picker that has closed can still be held, and presenting it
            // would leave an unseen window that takes the keys
            let Some(picker) = picker.upgrade().filter(|p| p.is_realized()) else {
                return;
            };
            // Settings is sometimes replaced by a new window
            let any_left = app.windows().iter().any(|w| w.is::<adw::PreferencesWindow>());
            if state.borrow_mut().settings_gone(any_left, sign.has_focus(&picker)) {
                picker.present();
            }
        });
    });
}

/// The row to highlight when the list shown changes from `old` to `new` and
/// `selected` was highlighted in `old`: the same browser if it is still
/// listed, otherwise the row at the same place (the last row if the list got
/// shorter). `None` when nothing was highlighted or `new` is empty.
fn highlight_after(
    old: &[BrowserEntry],
    selected: Option<usize>,
    new: &[BrowserEntry],
) -> Option<usize> {
    if new.is_empty() {
        return None;
    }
    let last = new.len() - 1;
    let selected = selected?;
    let same = old.get(selected).and_then(|chosen| {
        new.iter()
            .position(|entry| entry.answers_to(&chosen.desktop_file, chosen.profile_args.as_deref()))
    });
    Some(same.unwrap_or(selected.min(last)))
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
    gone: Option<&Gone>,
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

    let browser = BrowserRef {
        desktop_file: entry.desktop_file.clone(),
        args: entry.profile_args.clone(),
    };
    silo_core::rule::put_choice(&mut config.rules, gone, pattern, browser);

    let saved = config::save(&config);
    if let Err(e) = &saved {
        eprintln!("silo: failed to save config: {e}");
    }
    saved
}

#[cfg(test)]
mod tests {
    use super::*;

    const RC_CLICK: &str = "<openbox_config>\n<focus>\n  <focusNew>yes</focusNew>\n  \
        <!-- <followMouse>yes</followMouse> -->\n  <followMouse>no</followMouse>\n</focus>\n\
        </openbox_config>";
    const RC_MOUSE: &str = "<openbox_config><focus><followMouse> True </followMouse></focus>\
        </openbox_config>";

    fn openbox(rc: Option<&str>) -> FocusSign {
        focus_sign(false, "Openbox", || rc.map(str::to_string))
    }

    #[test]
    fn openbox_with_click_to_focus_is_read_by_is_active() {
        assert_eq!(openbox(Some(RC_CLICK)), FocusSign::IsActive);
    }

    #[test]
    fn openbox_with_focus_following_the_mouse_keeps_focused() {
        assert_eq!(openbox(Some(RC_MOUSE)), FocusSign::Focused);
    }

    #[test]
    fn openbox_with_no_settings_file_found_keeps_focused() {
        assert_eq!(openbox(None), FocusSign::Focused);
    }

    #[test]
    fn openbox_with_no_followmouse_line_is_click_to_focus() {
        let rc_without = "<openbox_config><focus><focusNew>yes</focusNew></focus></openbox_config>";
        assert_eq!(openbox(Some(rc_without)), FocusSign::IsActive);
        assert_eq!(openbox(Some("<openbox_config/>")), FocusSign::IsActive);
    }

    #[test]
    fn other_window_managers_keep_focused() {
        let rc = || Some(RC_CLICK.to_string());
        assert_eq!(focus_sign(false, "Fluxbox", rc), FocusSign::Focused);
        assert_eq!(focus_sign(true, "Xfwm4", rc), FocusSign::Focused);
        // one that supports the hint is read by FOCUSED whatever it is called
        assert_eq!(focus_sign(true, "Openbox", rc), FocusSign::Focused);
    }

    fn files<'a>(files: &'a [(&str, &str)]) -> impl Fn(&std::path::Path) -> Option<String> + 'a {
        move |path| {
            let path = path.to_str()?;
            files.iter().find(|(p, _)| *p == path).map(|(_, text)| text.to_string())
        }
    }

    fn dirs() -> Vec<std::path::PathBuf> {
        ["/home/a/.config", "/etc/xdg/lxqt", "/etc/xdg"].map(std::path::PathBuf::from).to_vec()
    }

    #[test]
    fn the_file_openbox_was_started_with_is_read() {
        // LXDE starts Openbox with lxde-rc.xml
        let on_disk = [
            ("/home/a/.config/openbox/lxde-rc.xml", RC_MOUSE),
            ("/home/a/.config/openbox/rc.xml", RC_CLICK),
        ];
        let named = Some("/home/a/.config/openbox/lxde-rc.xml".to_string());
        assert_eq!(openbox_rc(named, files(&on_disk), &dirs()).as_deref(), Some(RC_MOUSE));
    }

    #[test]
    fn a_named_file_that_cant_be_used_is_unknown() {
        let on_disk = [("/home/a/.config/openbox/rc.xml", RC_CLICK), ("/home/a/x.xml", "<other/>")];
        for named in ["/home/a/missing.xml", "/home/a/x.xml", "x.xml"] {
            let rc = openbox_rc(Some(named.to_string()), files(&on_disk), &dirs());
            assert_eq!(rc, None, "{named}");
        }
    }

    #[test]
    fn with_no_file_named_the_first_openbox_rc_xml_is_read() {
        let on_disk = [
            ("/home/a/.config/openbox/rc.xml", "<not openbox/>"),
            ("/etc/xdg/lxqt/openbox/rc.xml", RC_MOUSE),
            ("/etc/xdg/openbox/rc.xml", RC_CLICK),
        ];
        assert_eq!(openbox_rc(None, files(&on_disk), &dirs()).as_deref(), Some(RC_MOUSE));
        assert_eq!(openbox_rc(None, files(&on_disk[2..]), &dirs()).as_deref(), Some(RC_CLICK));
        assert_eq!(openbox_rc(None, files(&[]), &dirs()), None);
    }

    #[test]
    fn followmouse_is_read_as_openbox_reads_it() {
        for value in ["yes", "on", "TRUE", " Yes "] {
            let text = format!("<focus><followMouse>{value}</followMouse></focus>");
            assert!(openbox_follows_mouse(&text), "{value}");
        }
        for value in ["no", "off", "false", ""] {
            let text = format!("<focus><followMouse>{value}</followMouse></focus>");
            assert!(!openbox_follows_mouse(&text), "{value}");
        }
        // one outside the focus section is not the setting
        assert!(!openbox_follows_mouse("<mouse><followMouse>yes</followMouse></mouse><focus/>"));
        // nor is an unclosed comment's
        assert!(!openbox_follows_mouse("<focus><!-- <followMouse>yes</followMouse></focus>"));
    }


    #[test]
    fn the_picker_stays_while_a_settings_window_is_up() {
        let mut close = CloseOnFocusLoss::default();
        assert!(!close.focus(true));
        close.settings_opened();
        assert!(!close.focus(false), "closed as Settings took focus");
        assert!(!close.settings_gone(true, false), "came forward with one still up");
        assert!(!close.focus(false), "closed with one still up");
        assert!(close.settings_gone(false, false), "did not come forward");
        assert!(!close.focus(false), "closed before it had focus again");
        assert!(!close.focus(true));
        assert!(close.focus(false), "stays open for good");
        assert!(!close.settings_gone(false, false), "came forward twice");

        // Settings closed while the picker had focus already
        close.settings_opened();
        assert!(close.settings_gone(false, true));
        assert!(close.focus(false), "a click elsewhere left it open");
    }

    #[test]
    fn with_no_settings_opened_losing_focus_closes_the_picker() {
        let mut close = CloseOnFocusLoss::default();
        assert!(!close.focus(false), "closed before it ever had focus");
        assert!(!close.focus(true));
        assert!(close.focus(false));
    }

    #[test]
    fn the_row_of_the_browser_a_link_now_goes_to_is_found() {
        let entry = |file: &str, args: Option<&str>| BrowserEntry {
            desktop_file: file.into(),
            display_name: file.into(),
            icon: String::new(),
            profile_args: args.map(String::from),
            exec: String::new(),
            old_args: Vec::new(),
            default_profile: false,
            partial: false,
        };
        let rows = [entry("a.desktop", None), entry("b.desktop", Some("--x")), entry("b.desktop", Some("--y"))];
        assert_eq!(row_of(&rows, &entry("b.desktop", Some("--y"))), Some(2));
        assert_eq!(row_of(&rows, &entry("c.desktop", None)), None);
    }

    fn env<'a>(pairs: &'a [(&str, &str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
        move |name| {
            pairs
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| OsString::from(v))
        }
    }

    /// Whether focus follows the mouse with these variables, GNOME setting and
    /// `kwinrc` files.
    fn follows(vars: &'static [(&'static str, &'static str)], gnome: Option<&str>, kwinrc: &[&str]) -> bool {
        let gnome = gnome.map(String::from);
        let kwinrc: Vec<String> = kwinrc.iter().map(|f| f.to_string()).collect();
        focus_follows_mouse(env(vars), || gnome.clone(), || kwinrc.clone())
    }

    const GNOME: &[(&str, &str)] = &[("XDG_CURRENT_DESKTOP", "GNOME")];
    const UBUNTU: &[(&str, &str)] = &[("XDG_CURRENT_DESKTOP", "ubuntu:GNOME")];
    const KDE: &[(&str, &str)] = &[("XDG_CURRENT_DESKTOP", "KDE")];

    fn windows(policy: &str) -> String {
        format!("[Windows]\nFocusPolicy={policy}\n")
    }

    #[test]
    fn hyprland_and_sway_move_focus_with_the_mouse() {
        assert!(follows(&[("HYPRLAND_INSTANCE_SIGNATURE", "abc_1")], None, &[]));
        assert!(follows(&[("SWAYSOCK", "/run/user/1000/sway-ipc.sock")], None, &[]));
    }

    #[test]
    fn gnome_with_focus_following_the_mouse() {
        for mode in ["sloppy", "mouse"] {
            assert!(follows(GNOME, Some(mode), &[]), "{mode}");
            assert!(follows(UBUNTU, Some(mode), &[]), "{mode}");
        }
        assert!(!follows(GNOME, Some("click"), &[]));
        assert!(!follows(GNOME, None, &[]));
    }

    #[test]
    fn kde_with_focus_following_the_mouse() {
        for policy in ["FocusFollowsMouse", "FocusUnderMouse", "focusundermouse", "1", "2", "FocusStrictlyUnderMouse", "3"] {
            assert!(follows(KDE, None, &[&windows(policy)]), "{policy}");
        }
        for policy in ["ClickToFocus", "0"] {
            assert!(!follows(KDE, None, &[&windows(policy)]), "{policy}");
        }
        assert!(!follows(KDE, None, &["[Windows]\n"]));
        assert!(!follows(KDE, None, &["[Desktops]\nFocusPolicy=FocusFollowsMouse\n"]));
    }

    #[test]
    fn the_persons_kwinrc_counts_over_the_systems() {
        let (own, system) = (windows("ClickToFocus"), windows("FocusFollowsMouse"));
        assert!(!follows(KDE, None, &[&own, &system]));
        assert!(follows(KDE, None, &["[Windows]\n", &system]));
    }

    #[test]
    fn one_desktops_setting_is_not_read_on_another() {
        assert!(!follows(KDE, Some("sloppy"), &[]));
        assert!(!follows(GNOME, None, &[&windows("FocusFollowsMouse")]));
    }

    #[test]
    fn other_desktops_do_not() {
        let kwinrc = windows("FocusFollowsMouse");
        assert!(!follows(&[("XDG_CURRENT_DESKTOP", "XFCE")], Some("sloppy"), &[&kwinrc]));
        assert!(!follows(&[("HYPRLAND_INSTANCE_SIGNATURE", ""), ("SWAYSOCK", "")], None, &[]));
    }

    fn listed(desktop_file: &str, profile_args: Option<&str>, exec: &str) -> BrowserEntry {
        BrowserEntry {
            desktop_file: desktop_file.to_string(),
            display_name: desktop_file.to_string(),
            icon: String::new(),
            profile_args: profile_args.map(String::from),
            exec: exec.to_string(),
            old_args: Vec::new(),
            default_profile: false,
            partial: false,
        }
    }

    fn browsers(names: &[&str]) -> Vec<BrowserEntry> {
        names.iter().map(|n| listed(n, None, n)).collect()
    }

    #[test]
    fn the_highlight_stays_on_the_same_browser_when_the_order_changes() {
        let old = browsers(&["a", "b", "c"]);
        let new = browsers(&["c", "a", "b"]);
        assert_eq!(highlight_after(&old, Some(1), &new), Some(2));
    }

    #[test]
    fn the_highlight_tells_profiles_of_one_browser_apart() {
        let old = vec![listed("ff", Some("-P one"), "ff"), listed("ff", Some("-P two"), "ff")];
        let new = vec![listed("ff", Some("-P two"), "ff"), listed("ff", Some("-P one"), "ff")];
        assert_eq!(highlight_after(&old, Some(0), &new), Some(1));
    }

    #[test]
    fn the_highlight_stays_on_a_browser_whose_command_was_corrected() {
        let old = vec![listed("custom:Work", None, "/nonexistent/browser"), listed("b", None, "b")];
        let new = vec![listed("a", None, "a"), listed("custom:Work", None, "/bin/true")];
        assert_eq!(highlight_after(&old, Some(0), &new), Some(1));
    }

    #[test]
    fn the_highlight_goes_to_the_same_place_when_its_browser_is_gone() {
        let old = browsers(&["a", "b", "c", "d"]);
        let new = browsers(&["a", "c", "d"]);
        assert_eq!(highlight_after(&old, Some(1), &new), Some(1));
    }

    #[test]
    fn the_highlight_goes_to_the_last_row_when_the_list_got_shorter() {
        let old = browsers(&["a", "b", "c", "d"]);
        let new = browsers(&["a", "b"]);
        assert_eq!(highlight_after(&old, Some(3), &new), Some(1));
    }

    #[test]
    fn nothing_is_highlighted_when_nothing_was_or_nothing_is_left() {
        let old = browsers(&["a", "b"]);
        assert_eq!(highlight_after(&old, None, &old), None);
        assert_eq!(highlight_after(&old, Some(1), &[]), None);
    }

    #[test]
    fn a_selection_past_the_old_list_is_treated_as_the_last_row() {
        let old = browsers(&["a", "b"]);
        let new = browsers(&["x", "y", "z"]);
        assert_eq!(highlight_after(&old, Some(5), &new), Some(2));
    }

    #[test]
    fn two_lists_show_the_same_only_when_every_part_of_every_entry_is_the_same() {
        let base = browsers(&["a", "b"]);
        assert!(base == base.clone());
        let mut corrected = base.clone();
        corrected[1].exec = "other".to_string();
        assert!(base != corrected);
        let mut renamed = base.clone();
        renamed[0].display_name = "Renamed".to_string();
        assert!(base != renamed);
        let mut reicon = base.clone();
        reicon[0].icon = "other-icon".to_string();
        assert!(base != reicon);
        assert!(base != base[..1].to_vec());
    }
}
