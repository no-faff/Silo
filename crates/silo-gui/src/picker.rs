use adw::prelude::*;
use silo_core::browser::BrowserEntry;
use silo_core::config::{self, BrowserRef, Config};
use silo_core::rule::{Gone, Route};
use std::cell::{Cell, RefCell};
use std::ffi::{CStr, c_char, c_int, c_ulong, c_void};
use std::rc::Rc;

static CSS_INIT: std::sync::Once = std::sync::Once::new();

/// GSettings schemas holding the `focus-mode` that Mutter, Metacity and the
/// window managers built on them read: GNOME's, Cinnamon's for Muffin and
/// MATE's for Marco.
const GNOME_WM: &str = "org.gnome.desktop.wm.preferences";
const CINNAMON_WM: &str = "org.cinnamon.desktop.wm.preferences";
const MARCO: &str = "org.mate.Marco.general";

/// The program that gives windows focus, found from the program itself:
/// a desktop's name says nothing reliable about which one is running.
#[derive(Debug)]
enum Manager {
    /// Mutter, Metacity or one built on them, with the schema it reads
    FocusMode(&'static str),
    KWin,
    Xfwm4,
    Cosmic(Peer),
    Labwc(Peer),
    /// Openbox, with the settings file it names on the root window
    Openbox(Option<String>),
    /// one whose setting Silo does not read
    Unknown,
}

/// The process at the other end of Silo's Wayland connection.
#[derive(Debug, Default)]
struct Peer {
    argv: Vec<String>,
    /// None where it can't be read
    cwd: Option<std::path::PathBuf>,
    /// None where it can't be read
    environ: Option<Vec<(String, String)>>,
}

impl Peer {
    /// The value of `name` in the peer's environment, or in Silo's where the
    /// peer's can't be read. None when it is empty.
    fn var(&self, name: &str, silo: &dyn Fn(&str) -> Option<String>) -> Option<String> {
        let value = match &self.environ {
            Some(vars) => vars.iter().find(|(key, _)| key == name).map(|(_, v)| v.clone()),
            None => silo(name),
        };
        value.filter(|v| !v.is_empty())
    }

    /// The peer's own config folder, as the XDG base directory rules give it.
    fn config_home(&self, silo: &dyn Fn(&str) -> Option<String>) -> Option<std::path::PathBuf> {
        let named = self.var("XDG_CONFIG_HOME", silo).map(std::path::PathBuf::from);
        named
            .filter(|dir| dir.is_absolute())
            .or_else(|| Some(std::path::Path::new(&self.var("HOME", silo)?).join(".config")))
    }

    /// The absolute folders listed in the peer's variable `name`, or in
    /// `default` where it is not set.
    fn dirs(
        &self,
        name: &str,
        default: &str,
        silo: &dyn Fn(&str) -> Option<String>,
    ) -> Vec<std::path::PathBuf> {
        let list = self.var(name, silo).unwrap_or_else(|| default.to_string());
        list.split(':')
            .filter(|dir| dir.starts_with('/'))
            .map(std::path::PathBuf::from)
            .collect()
    }
}

/// The program found on Wayland, from the command line of the process that
/// answers Silo's connection. That is the compositor itself, except under
/// `kwin_wayland_wrapper`, which makes KWin's socket and starts it.
fn manager_on_wayland(peer: Peer) -> Manager {
    let program = peer.argv.first().map(std::path::Path::new);
    match program.and_then(|p| p.file_name()).and_then(|n| n.to_str()).unwrap_or("") {
        "gnome-shell" | "gala" => Manager::FocusMode(GNOME_WM),
        "kwin_wayland" | "kwin_wayland_wrapper" => Manager::KWin,
        "cosmic-comp" => Manager::Cosmic(peer),
        "labwc" => Manager::Labwc(peer),
        _ => Manager::Unknown,
    }
}

/// The program found on X11, from the name the window manager publishes.
/// `ob_config_file` gives the file Openbox names, where it does.
fn manager_on_x11(name: &str, ob_config_file: impl FnOnce() -> Option<String>) -> Manager {
    match name {
        "GNOME Shell" | "Mutter" | "Metacity" | "Mutter(Gala)" | "Mutter(Budgie)" => {
            Manager::FocusMode(GNOME_WM)
        }
        "Mutter (Muffin)" => Manager::FocusMode(CINNAMON_WM),
        "Metacity (Marco)" => Manager::FocusMode(MARCO),
        "KWin" => Manager::KWin,
        "Xfwm4" => Manager::Xfwm4,
        "Openbox" => Manager::Openbox(ob_config_file()),
        _ => Manager::Unknown,
    }
}

/// Where the decision reads what it needs.
struct Readers<'a> {
    /// a schema's `focus-mode`, None where the schema is not installed
    focus_mode: &'a dyn Fn(&str) -> Option<String>,
    read: &'a dyn Fn(&std::path::Path) -> Option<String>,
    /// Silo's own environment
    env: &'a dyn Fn(&str) -> Option<String>,
    /// the texts of the `kwinrc` files, in the order KConfig reads them
    kwinrc: &'a dyn Fn() -> Vec<String>,
    /// Silo's config folders, the person's own first
    config_dirs: &'a dyn Fn() -> Vec<std::path::PathBuf>,
}

/// Whether a loss of focus is to close the picker.
#[derive(Debug, PartialEq)]
enum Closes {
    Yes,
    No,
    /// xfwm4's setting is asked of xfconf, which answers later
    AskXfconf,
}

/// Whether the picker closes when it loses focus under `manager`. Only where
/// the program's own setting says focus is given by a click: where focus
/// follows the mouse, focus goes as the pointer leaves the picker, and
/// closing there loses the link. Where the setting can't be read the picker
/// stays, which costs a person with click focus an Escape and loses nothing.
fn closes_on_focus_loss(manager: &Manager, readers: &Readers) -> Closes {
    let yes = |closes: bool| if closes { Closes::Yes } else { Closes::No };
    match manager {
        Manager::FocusMode(schema) => yes((readers.focus_mode)(schema).as_deref() == Some("click")),
        Manager::KWin => yes(!kwin_follows_mouse(&(readers.kwinrc)())),
        Manager::Xfwm4 => Closes::AskXfconf,
        Manager::Cosmic(peer) => {
            let setting = cosmic_files(peer, readers.env).iter().find_map(|f| (readers.read)(f));
            yes(setting.is_none_or(|text| text.trim() == "false"))
        }
        Manager::Labwc(peer) => {
            let Some((files, merge)) = labwc_rc_files(peer, readers.env) else {
                return Closes::No;
            };
            let mut texts = files.iter().filter_map(|f| (readers.read)(f));
            let follows = if merge {
                texts.find_map(|text| labwc_follows_mouse(&text))
            } else {
                texts.find(|text| !text.is_empty()).and_then(|text| labwc_follows_mouse(&text))
            };
            yes(follows != Some(true))
        }
        Manager::Openbox(named) => {
            let rc = openbox_rc(named.clone(), readers.read, &(readers.config_dirs)());
            yes(rc.is_some_and(|rc| !openbox_follows_mouse(&rc)))
        }
        Manager::Unknown => Closes::No,
    }
}

/// What xfconf answered when asked for xfwm4's `/general/click_to_focus`.
#[derive(Debug)]
enum Xfconf {
    /// the property is not set, and xfwm4 gives focus by a click
    NotFound,
    /// no answer, or one that is not a true or false
    Other,
}

fn xfwm4_closes(answer: Result<bool, Xfconf>) -> bool {
    matches!(answer, Ok(true) | Err(Xfconf::NotFound))
}

/// The files that may hold COSMIC's `focus_follows_cursor`, the one that
/// counts first: the person's, then the system's defaults.
fn cosmic_files(peer: &Peer, silo: &dyn Fn(&str) -> Option<String>) -> Vec<std::path::PathBuf> {
    const KEY: &str = "cosmic/com.system76.CosmicComp/v1/focus_follows_cursor";
    peer.config_home(silo)
        .into_iter()
        .chain(peer.dirs("XDG_DATA_DIRS", "/usr/local/share:/usr/share", silo))
        .map(|dir| dir.join(KEY))
        .collect()
}

/// The `rc.xml` files labwc reads, as its command line and environment give
/// them, the one whose setting counts first. True with them when labwc merges
/// them, so that a file that does not set a value leaves it to the next. None
/// where the file can't be known.
fn labwc_rc_files(
    peer: &Peer,
    silo: &dyn Fn(&str) -> Option<String>,
) -> Option<(Vec<std::path::PathBuf>, bool)> {
    let (mut file, mut dir, mut merge) = (None, None, false);
    let mut args = peer.argv.iter().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--" {
            break;
        }
        if let Some(long) = arg.strip_prefix("--") {
            let (name, value) = match long.split_once('=') {
                Some((name, value)) => (name, Some(value.to_string())),
                None => (long, None),
            };
            match name {
                "config" | "config-dir" | "startup" | "session" => {
                    let value = value.or_else(|| args.next().cloned());
                    match name {
                        "config" => file = value,
                        "config-dir" => dir = value,
                        _ => {}
                    }
                }
                "merge-config" => merge = true,
                _ => {}
            }
        } else if let Some(shorts) = arg.strip_prefix('-') {
            // options may share one dash, and one that takes a value takes
            // the rest of the word or the next word
            for (at, option) in shorts.char_indices() {
                if matches!(option, 'c' | 'C' | 's' | 'S') {
                    let rest = &shorts[at + 1..];
                    let value =
                        if rest.is_empty() { args.next().cloned() } else { Some(rest.to_string()) };
                    match option {
                        'c' => file = value,
                        'C' => dir = value,
                        _ => {}
                    }
                    break;
                }
                merge |= option == 'm';
            }
        }
    }
    // a relative path is relative to where labwc was started
    let resolve = |path: String| {
        let path = std::path::PathBuf::from(path);
        if path.is_absolute() { Some(path) } else { Some(peer.cwd.as_ref()?.join(path)) }
    };
    if let Some(file) = file {
        return Some((vec![resolve(file)?], false));
    }
    if let Some(dir) = dir {
        return Some((vec![resolve(dir)?.join("rc.xml")], false));
    }
    let files = peer
        .config_home(silo)
        .into_iter()
        .chain(peer.dirs("XDG_CONFIG_DIRS", "/etc/xdg", silo))
        .map(|dir| dir.join("labwc/rc.xml"))
        .collect();
    Some((files, merge))
}

/// labwc's `followMouse` in a settings file, None where the file does not
/// set it. labwc reads an attribute as a child element, so it may be written
/// `<focus><followMouse>`, `<focus followMouse="">` or, on any element,
/// `followMouse.focus=""`. Where it is set more than once, the last counts.
/// A value labwc can't read leaves it as it was.
fn labwc_follows_mouse(rc: &str) -> Option<bool> {
    let text = without_comments(rc);
    // each value with where it stands in the file
    let mut found = Vec::new();
    for (at, _) in text.match_indices('<') {
        let rest = &text[at + 1..];
        let tag = rest.split_once('>').map_or(rest, |(tag, _)| tag);
        // a dotted attribute is read as the element path it names
        if let Some(value) = attribute(tag, "followMouse.focus") {
            found.push((at, value));
        }
        let Some(after) = tag.strip_prefix("focus") else { continue };
        if !after.is_empty() && !after.starts_with(|c: char| c == '/' || c.is_whitespace()) {
            continue;
        }
        if let Some(value) = attribute(after, "followMouse") {
            found.push((at, value));
        }
        if tag.ends_with('/') || tag.len() == rest.len() {
            continue;
        }
        let body = &rest[tag.len() + 1..];
        let body = body.split_once("</focus>").map_or(body, |(body, _)| body);
        let body_at = at + 1 + tag.len() + 1;
        for (start, _) in body.match_indices("<followMouse>") {
            let value = &body[start + "<followMouse>".len()..];
            if let Some((value, _)) = value.split_once("</followMouse>") {
                found.push((body_at + start, value));
            }
        }
    }
    found.sort_by_key(|(at, _)| *at);
    found.into_iter().rev().find_map(|(_, value)| labwc_bool(value))
}

/// A boolean as labwc reads one. Surrounding spaces are trimmed.
fn labwc_bool(value: &str) -> Option<bool> {
    let value = value.trim();
    let is = |words: [&str; 3]| words.iter().any(|w| value.eq_ignore_ascii_case(w));
    if is(["yes", "true", "on"]) || value == "1" {
        Some(true)
    } else if is(["no", "false", "off"]) || value == "0" {
        Some(false)
    } else {
        None
    }
}

/// The value of the attribute `name` in the text of a start tag.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    tag.match_indices(name).find_map(|(at, _)| {
        if !tag[..at].ends_with(char::is_whitespace) {
            return None;
        }
        let rest = tag[at + name.len()..].trim_start().strip_prefix('=')?.trim_start();
        let quote = rest.chars().next().filter(|q| *q == '"' || *q == '\'')?;
        Some(rest[1..].split_once(quote)?.0)
    })
}

/// `xml` with its comments taken out.
fn without_comments(xml: &str) -> String {
    let mut text = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(start) = rest.find("<!--") {
        text.push_str(&rest[..start]);
        rest = rest[start..].find("-->").map_or("", |end| &rest[start + end + 3..]);
    }
    text.push_str(rest);
    text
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

/// `focus-mode` in the GSettings schema `schema`, or None where the schema is
/// not installed.
fn focus_mode(schema: &str) -> Option<String> {
    // asking for settings of a schema or key that is missing ends the
    // program, so both are looked up first
    let schema = gtk::gio::SettingsSchemaSource::default()?.lookup(schema, true)?;
    if !schema.has_key("focus-mode") {
        return None;
    }
    let settings =
        gtk::gio::Settings::new_full(&schema, None::<&gtk::gio::SettingsBackend>, None);
    Some(settings.string("focus-mode").to_string())
}

/// The `kwinrc` files there are, the person's own first.
fn kwinrc_files() -> Vec<String> {
    config_files("kwinrc")
}

/// The text of the file at `path`, None where it can't be read. Bytes that are
/// not UTF-8 are replaced rather than refused, as the programs whose settings
/// these are read them all the same.
fn read_text(path: &std::path::Path) -> Option<String> {
    std::fs::read(path).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// The texts of the files at `name` in the config folders, the person's own
/// first, then the system's.
fn config_files(name: &str) -> Vec<String> {
    let system = std::env::var("XDG_CONFIG_DIRS").ok().filter(|dirs| !dirs.is_empty());
    let system = system.as_deref().unwrap_or("/etc/xdg").split(':');
    std::iter::once(gtk::glib::user_config_dir())
        .chain(system.filter(|dir| dir.starts_with('/')).map(std::path::PathBuf::from))
        .filter_map(|dir| read_text(&dir.join(name)))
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
    /// Whether a loss of focus read by this sign closes the picker once GTK
    /// is done with the change, or only once the window manager's active
    /// window has moved, which is what tells a grab from a move of focus where
    /// only is-active can be read.
    fn closes_at_once(self) -> bool {
        match self {
            FocusSign::Focused => true,
            FocusSign::IsActive => false,
        }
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

/// How the picker is watched for a loss of focus that closes it.
#[derive(Debug, PartialEq)]
enum Watch {
    Now(FocusSign),
    /// once xfconf has answered that xfwm4 gives focus by a click
    AfterXfconf(FocusSign),
}

impl Watch {
    /// How `window` is watched, or None where a loss of focus is not to close
    /// it. Read again at each picker, since the setting may have changed.
    fn of(window: &adw::ApplicationWindow) -> Option<Watch> {
        let display = WidgetExt::display(window);
        let config_dirs = || {
            std::iter::once(gtk::glib::user_config_dir())
                .chain(gtk::glib::system_config_dirs())
                .collect::<Vec<_>>()
        };
        let readers = Readers {
            focus_mode: &focus_mode,
            read: &read_text,
            env: &|name| std::env::var(name).ok(),
            kwinrc: &kwinrc_files,
            config_dirs: &config_dirs,
        };
        match X11::of(&display) {
            Some(x11) => {
                let name = x11.window_manager_name();
                let manager = manager_on_x11(&name, || x11.root_text("_OB_CONFIG_FILE"));
                watch(closes_on_focus_loss(&manager, &readers), x11.supports_focused_hint())
            }
            None => {
                let manager = wayland_peer(&display).map_or(Manager::Unknown, manager_on_wayland);
                watch(closes_on_focus_loss(&manager, &readers), true)
            }
        }
    }

    fn sign(&self) -> FocusSign {
        match *self {
            Watch::Now(sign) | Watch::AfterXfconf(sign) => sign,
        }
    }
}

/// How the picker is watched where the decision is `closes`, on a display
/// that supports `_NET_WM_STATE_FOCUSED` or not; Wayland always does.
///
/// GTK on X11 takes FOCUSED from that hint, and where the window manager does
/// not support it GTK keeps FOCUSED set for good, so the picker would never
/// close. is-active follows focus there instead.
fn watch(closes: Closes, supports_focused_hint: bool) -> Option<Watch> {
    let sign = if supports_focused_hint { FocusSign::Focused } else { FocusSign::IsActive };
    match closes {
        Closes::Yes => Some(Watch::Now(sign)),
        Closes::AskXfconf => Some(Watch::AfterXfconf(sign)),
        Closes::No => None,
    }
}

/// Asks xfconf for xfwm4's `/general/click_to_focus` and gives `answer` what
/// it said. The picker is up meanwhile; no reply within half a second counts
/// as none.
fn ask_xfconf(answer: impl FnOnce(Result<bool, Xfconf>) + 'static) {
    use gtk::gio;
    use gtk::glib::Variant;
    use gtk::glib::variant::{StaticVariantType, ToVariant};
    gio::bus_get(gio::BusType::Session, None::<&gio::Cancellable>, move |bus| {
        let Ok(bus) = bus else {
            return answer(Err(Xfconf::Other));
        };
        bus.call(
            Some("org.xfce.Xfconf"),
            "/org/xfce/Xfconf",
            "org.xfce.Xfconf",
            "GetProperty",
            Some(&("xfwm4", "/general/click_to_focus").to_variant()),
            Some(&<(Variant,)>::static_variant_type()),
            gio::DBusCallFlags::NONE,
            500,
            None::<&gio::Cancellable>,
            move |reply| {
                answer(match reply {
                    Ok(reply) => {
                        reply.child_value(0).as_variant().and_then(|v| v.get()).ok_or(Xfconf::Other)
                    }
                    Err(error)
                        if gio::DBusError::remote_error(&error).as_deref()
                            == Some("org.xfce.Xfconf.Error.PropertyNotFound") =>
                    {
                        Err(Xfconf::NotFound)
                    }
                    Err(_) => Err(Xfconf::Other),
                })
            },
        );
    });
}

/// The process that answers Silo's connection to `display`, where it is a
/// Wayland display. None where it can't be found, as in a sandbox that hides
/// other processes.
///
/// GTK's and libwayland's functions are looked up when Silo runs rather than
/// linked, for the reason `X11` gives.
fn wayland_peer(display: &gtk::gdk::Display) -> Option<Peer> {
    use gtk::glib::object::ObjectType;
    type WlDisplay = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
    type Fd = unsafe extern "C" fn(*mut c_void) -> c_int;
    if display.type_().name() != "GdkWaylandDisplay" {
        return None;
    }
    let wl_display: WlDisplay = find_function(c"gdk_wayland_display_get_wl_display")?;
    let fd_of: Fd = find_function(c"wl_display_get_fd")?;
    // SAFETY: `display` is a GdkWaylandDisplay
    let wl = unsafe { wl_display(display.as_ptr().cast()) };
    if wl.is_null() {
        return None;
    }
    // SAFETY: a wl_display
    let fd = unsafe { fd_of(wl) };
    let mut peer = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut size = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: fills `peer`, `size` bytes, with the credentials of the other
    // end of the connection; the socket itself is left as it is
    let read = unsafe {
        let peer = (&raw mut peer).cast();
        libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_PEERCRED, peer, &raw mut size)
    };
    // a process outside Silo's view is given as 0
    if read != 0 || peer.pid <= 0 {
        return None;
    }
    let proc = std::path::PathBuf::from(format!("/proc/{}", peer.pid));
    let words = |bytes: Vec<u8>| {
        let bytes = bytes.strip_suffix(&[0]).unwrap_or(&bytes);
        bytes.split(|&b| b == 0).map(|w| String::from_utf8_lossy(w).into_owned()).collect::<Vec<_>>()
    };
    // argv[0] names the program even through a wrapper script, where
    // `/proc/PID/exe` names the wrapped file and `comm` is cut short
    let argv = words(std::fs::read(proc.join("cmdline")).ok()?);
    let environ = std::fs::read(proc.join("environ")).ok().map(|bytes| {
        words(bytes)
            .into_iter()
            .filter_map(|pair| pair.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())))
            .collect()
    });
    Some(Peer { argv, cwd: std::fs::read_link(proc.join("cwd")).ok(), environ })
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
    let text = without_comments(rc);
    let value = (|| {
        let focus = text.split_once("<focus>")?.1.split_once("</focus>")?.0;
        Some(focus.split_once("<followMouse>")?.1.split_once("</followMouse>")?.0.trim())
    })();
    value.is_some_and(|v| ["yes", "true", "on"].iter().any(|t| v.eq_ignore_ascii_case(t)))
}

/// The function called `name`, as type `F`, which must be the type
/// of a C function pointer matching its declaration.
fn find_function<F: Copy>(name: &CStr) -> Option<F> {
    // SAFETY: dlsym with RTLD_DEFAULT only looks a name up in the
    // libraries already loaded
    let found = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
    if found.is_null() || std::mem::size_of::<F>() != std::mem::size_of_val(&found) {
        return None;
    }
    // SAFETY: F is a function pointer type, the size of a pointer
    Some(unsafe { std::mem::transmute_copy::<*mut c_void, F>(&found) })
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
        let get_xdisplay: Of = find_function(c"gdk_x11_display_get_xdisplay")?;
        let get_screen: Of = find_function(c"gdk_x11_display_get_screen")?;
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

    fn supports_focused_hint(&self) -> bool {
        type Supports = unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int;
        let Some(supports) = find_function::<Supports>(c"gdk_x11_screen_supports_net_wm_hint") else {
            // unknown: FOCUSED, which never closes the picker wrongly
            return true;
        };
        // SAFETY: a GdkX11Screen and a NUL-terminated name
        unsafe { supports(self.screen, c"_NET_WM_STATE_FOCUSED".as_ptr()) != 0 }
    }

    fn window_manager_name(&self) -> String {
        type Name = unsafe extern "C" fn(*mut c_void) -> *const c_char;
        let Some(name) = find_function::<Name>(c"gdk_x11_screen_get_window_manager_name") else {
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
        let xid = find_function::<Xid>(c"gdk_x11_surface_get_xid")?;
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
        let intern_atom = find_function::<InternAtom>(c"XInternAtom")?;
        let root_window = find_function::<RootWindow>(c"XDefaultRootWindow")?;
        let get_property = find_function::<GetProperty>(c"XGetWindowProperty")?;
        let free = find_function::<Free>(c"XFree")?;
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

    let watch = Watch::of(&window);
    // with no watcher, what the sign reads is never used
    let sign = watch.as_ref().map_or(FocusSign::Focused, Watch::sign);
    stay_for_settings(app, &window, &close_on_focus_loss, sign);

    // Close when another window takes focus, where focus is given by a click
    // (see closes_on_focus_loss). This reads the toplevel's FOCUSED state
    // rather than the window's is-active property wherever FOCUSED follows
    // focus (see watch): dragging a resize edge on Wayland clears is-active
    // for the length of the drag while the toplevel keeps FOCUSED, so
    // is-active would close the picker the moment its edge is grabbed.
    if let Some(watch) = watch
        && let Some(toplevel) = window
            .surface()
            .and_then(|s| s.downcast::<gtk::gdk::Toplevel>().ok())
    {
        let armed = Rc::new(Cell::new(matches!(watch, Watch::Now(_))));
        let window_for_focus = window.downgrade();
        let state = close_on_focus_loss.clone();
        let closing = Rc::new(Cell::new(false));
        let armed_for_focus = armed.clone();
        let changed = Rc::new(move || {
            let Some(window) = window_for_focus.upgrade() else {
                return;
            };
            // the focus is followed before the watcher is armed, so that it
            // knows whether the picker has had focus
            let lost = state.borrow_mut().focus(sign.has_focus(&window));
            if lost && armed_for_focus.get() && !closing.replace(true) {
                // GTK emits the FOCUSED change from inside its handling of
                // the compositor's configure event and keeps using the
                // window's surface once the handler returns. Closing the
                // window here destroys that surface under GTK and Silo
                // crashes, so the close waits until GTK has finished, and
                // happens only if the window still has no focus by then.
                let (window, state, closing) = (window.downgrade(), state.clone(), closing.clone());
                gtk::glib::idle_add_local_once(move || {
                    if sign.closes_at_once() {
                        close_without_focus(&window, &state, &closing, sign)
                    } else {
                        close_when_left(window, state, closing)
                    }
                });
            }
        });
        let on_state = changed.clone();
        toplevel.connect_notify_local(Some("state"), move |_, _| on_state());
        let on_active = changed.clone();
        window.connect_is_active_notify(move |_| on_active());
        if let Watch::AfterXfconf(_) = watch {
            // the picker may have lost focus while xfconf was asked
            ask_xfconf(move |answer| {
                if xfwm4_closes(answer) {
                    armed.set(true);
                    changed();
                }
            });
        }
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
        crate::app::show_save_error(Some(window.upcast_ref()), &e, crate::app::Unread::Choice, move || {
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

    const RC_LINE_LESS: &str = "<openbox_config><focus><focusNew>yes</focusNew></focus></openbox_config>";

    /// A made-up machine: GSettings, files, Silo's environment and `kwinrc`.
    #[derive(Default)]
    struct World {
        modes: Vec<(&'static str, &'static str)>,
        files: Vec<(String, String)>,
        env: Vec<(&'static str, &'static str)>,
        kwinrc: Vec<String>,
    }

    impl World {
        fn mode(mut self, schema: &'static str, mode: &'static str) -> Self {
            self.modes.push((schema, mode));
            self
        }

        fn file(mut self, path: &str, text: &str) -> Self {
            self.files.push((path.to_string(), text.to_string()));
            self
        }

        fn var(mut self, name: &'static str, value: &'static str) -> Self {
            self.env.push((name, value));
            self
        }

        fn kwinrc(mut self, text: &str) -> Self {
            self.kwinrc.push(text.to_string());
            self
        }

        fn closes(&self, manager: &Manager) -> Closes {
            let focus_mode = |schema: &str| {
                self.modes.iter().find(|(s, _)| *s == schema).map(|(_, m)| m.to_string())
            };
            let read = |path: &std::path::Path| {
                let path = path.to_str()?;
                self.files.iter().find(|(p, _)| p == path).map(|(_, text)| text.clone())
            };
            let env = |name: &str| self.env.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string());
            let kwinrc = || self.kwinrc.clone();
            let readers = Readers {
                focus_mode: &focus_mode,
                read: &read,
                env: &env,
                kwinrc: &kwinrc,
                config_dirs: &dirs,
            };
            closes_on_focus_loss(manager, &readers)
        }

        fn on_wayland(&self, argv: &[&str]) -> Closes {
            self.closes(&manager_on_wayland(peer(argv)))
        }

        fn on_x11(&self, name: &str) -> Closes {
            self.closes(&manager_on_x11(name, || None))
        }

        /// How the picker is watched on X11 under `name`.
        fn watched_on_x11(&self, name: &str, supports_focused_hint: bool) -> Option<Watch> {
            watch(self.on_x11(name), supports_focused_hint)
        }
    }

    /// A compositor started from `/w` with HOME `/home/a` and nothing else set.
    fn peer(argv: &[&str]) -> Peer {
        Peer {
            argv: argv.iter().map(|a| a.to_string()).collect(),
            cwd: Some("/w".into()),
            environ: Some(vec![("HOME".to_string(), "/home/a".to_string())]),
        }
    }

    const OPENBOX_RC: &str = "/home/a/.config/openbox/rc.xml";

    #[test]
    fn openbox_with_click_to_focus_is_read_by_is_active() {
        let world = World::default().file(OPENBOX_RC, RC_CLICK);
        assert_eq!(world.watched_on_x11("Openbox", false), Some(Watch::Now(FocusSign::IsActive)));
    }

    #[test]
    fn openbox_with_focus_following_the_mouse_is_not_watched() {
        let world = World::default().file(OPENBOX_RC, RC_MOUSE);
        assert_eq!(world.watched_on_x11("Openbox", false), None);
    }

    #[test]
    fn openbox_with_no_settings_file_found_is_not_watched() {
        assert_eq!(World::default().watched_on_x11("Openbox", false), None);
    }

    #[test]
    fn openbox_with_no_followmouse_line_is_click_to_focus() {
        for rc in [RC_LINE_LESS, "<openbox_config/>"] {
            let world = World::default().file(OPENBOX_RC, rc);
            assert_eq!(world.watched_on_x11("Openbox", false), Some(Watch::Now(FocusSign::IsActive)));
        }
    }

    #[test]
    fn a_window_manager_that_supports_the_hint_is_read_by_focused() {
        let world = World::default().file(OPENBOX_RC, RC_CLICK);
        assert_eq!(world.watched_on_x11("Openbox", true), Some(Watch::Now(FocusSign::Focused)));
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

    fn windows(policy: &str) -> String {
        format!("[Windows]\nFocusPolicy={policy}\n")
    }

    const KWIN_WRAPPER: &[&str] = &["/usr/bin/kwin_wayland_wrapper", "--xwayland"];

    #[test]
    fn kwin_under_lxqt_follows_the_mouse() {
        let world = World::default()
            .var("XDG_CURRENT_DESKTOP", "LXQt")
            .kwinrc(&windows("FocusFollowsMouse"));
        assert_eq!(world.on_wayland(KWIN_WRAPPER), Closes::No);
    }

    #[test]
    fn kwin_found_by_its_wrapper_or_itself() {
        let click = World::default().kwinrc(&windows("ClickToFocus"));
        let none = World::default();
        for world in [&click, &none] {
            assert_eq!(world.on_wayland(KWIN_WRAPPER), Closes::Yes);
            assert_eq!(world.on_wayland(&["kwin_wayland", "--socket", "wayland-0"]), Closes::Yes);
            assert_eq!(world.on_x11("KWin"), Closes::Yes);
        }
    }

    #[test]
    fn kwin_with_focus_following_the_mouse() {
        for policy in ["FocusFollowsMouse", "FocusUnderMouse", "focusundermouse", "1", "2", "FocusStrictlyUnderMouse", "3"] {
            let world = World::default().kwinrc(&windows(policy));
            assert_eq!(world.on_x11("KWin"), Closes::No, "{policy}");
        }
        for policy in ["ClickToFocus", "0"] {
            let world = World::default().kwinrc(&windows(policy));
            assert_eq!(world.on_x11("KWin"), Closes::Yes, "{policy}");
        }
        assert_eq!(World::default().kwinrc("[Windows]\n").on_x11("KWin"), Closes::Yes);
        let elsewhere = World::default().kwinrc("[Desktops]\nFocusPolicy=FocusFollowsMouse\n");
        assert_eq!(elsewhere.on_x11("KWin"), Closes::Yes);
    }

    #[test]
    fn the_persons_kwinrc_counts_over_the_systems() {
        let (own, system) = (windows("ClickToFocus"), windows("FocusFollowsMouse"));
        assert_eq!(World::default().kwinrc(&own).kwinrc(&system).on_x11("KWin"), Closes::Yes);
        assert_eq!(World::default().kwinrc("[Windows]\n").kwinrc(&system).on_x11("KWin"), Closes::No);
    }

    const LABWC: &[&str] = &["labwc"];
    const LABWC_RC: &str = "/home/a/.config/labwc/rc.xml";

    fn labwc_rc(follow: &str) -> String {
        format!("<labwc_config><focus><followMouse>{follow}</followMouse></focus></labwc_config>")
    }

    #[test]
    fn labwc_follows_the_mouse() {
        for value in ["yes", "True", "on", "1", " yes "] {
            let world = World::default().file(LABWC_RC, &labwc_rc(value));
            assert_eq!(world.on_wayland(LABWC), Closes::No, "{value}");
        }
        let attribute = "<labwc_config><focus followMouse=\"yes\" /></labwc_config>";
        assert_eq!(World::default().file(LABWC_RC, attribute).on_wayland(LABWC), Closes::No);
        let dotted = "<labwc_config followMouse.focus='yes'></labwc_config>";
        assert_eq!(World::default().file(LABWC_RC, dotted).on_wayland(LABWC), Closes::No);
        for value in ["no", "off", "0", "maybe"] {
            let world = World::default().file(LABWC_RC, &labwc_rc(value));
            assert_eq!(world.on_wayland(LABWC), Closes::Yes, "{value}");
        }
        let without = "<labwc_config><focus><followMouseRequiresMovement>yes\
            </followMouseRequiresMovement></focus><!-- <focus followMouse=\"yes\"/> --></labwc_config>";
        assert_eq!(World::default().file(LABWC_RC, without).on_wayland(LABWC), Closes::Yes);
        let twice = "<labwc_config><focus><followMouse>yes</followMouse></focus>\
            <focus><followMouse>no</followMouse></focus><focus><followMouse>?</followMouse></focus></labwc_config>";
        assert_eq!(World::default().file(LABWC_RC, twice).on_wayland(LABWC), Closes::Yes);
        assert_eq!(World::default().on_wayland(LABWC), Closes::Yes);
    }

    #[test]
    fn labwc_reads_the_file_it_was_given() {
        let (yes, no) = (labwc_rc("yes"), labwc_rc("no"));
        let given = World::default().file("/a/rc.xml", &yes).file(LABWC_RC, &no);
        for argv in [&["labwc", "-C", "/a"][..], &["labwc", "--config-dir", "/a"], &["labwc", "--config-dir=/a"], &["labwc", "-C/a"], &["labwc", "-dC", "/a"]] {
            assert_eq!(given.on_wayland(argv), Closes::No, "{argv:?}");
        }
        // Budgie 10.10's start line
        let budgie = World::default().file("/home/a/.config/budgie-desktop/labwc/rc.xml", &yes);
        let argv = ["labwc", "--config-dir", "/home/a/.config/budgie-desktop/labwc", "-S", "budgie-desktop"];
        assert_eq!(budgie.on_wayland(&argv), Closes::No);
        // a relative file is found from where labwc was started
        let relative = World::default().file("/w/rel.xml", &yes);
        assert_eq!(relative.on_wayland(&["labwc", "-c", "rel.xml"]), Closes::No);
        let mut unknown_start = peer(&["labwc", "-c", "rel.xml"]);
        unknown_start.cwd = None;
        assert_eq!(World::default().closes(&manager_on_wayland(unknown_start)), Closes::No);
        // the file given wins over the folder given
        let both = World::default().file("/a/rc.xml", &no).file("/b.xml", &yes);
        assert_eq!(both.on_wayland(&["labwc", "-C", "/a", "-c", "/b.xml"]), Closes::No);
    }

    #[test]
    fn labwc_reads_the_first_file_that_has_anything_in_it() {
        let (yes, no) = (labwc_rc("yes"), labwc_rc("no"));
        let system = World::default().file(LABWC_RC, "").file("/etc/xdg/labwc/rc.xml", &yes);
        assert_eq!(system.on_wayland(LABWC), Closes::No);
        let own = World::default().file(LABWC_RC, "<labwc_config/>").file("/etc/xdg/labwc/rc.xml", &yes);
        assert_eq!(own.on_wayland(LABWC), Closes::Yes);
        let ordered = World::default().file(LABWC_RC, &no).file("/etc/xdg/labwc/rc.xml", &yes);
        assert_eq!(ordered.on_wayland(LABWC), Closes::Yes);
    }

    #[test]
    fn labwc_merging_its_files_takes_each_setting_from_the_last_that_sets_it() {
        let (yes, no) = (labwc_rc("yes"), labwc_rc("no"));
        let unset = World::default().file(LABWC_RC, "<labwc_config/>").file("/etc/xdg/labwc/rc.xml", &yes);
        assert_eq!(unset.on_wayland(&["labwc", "-m"]), Closes::No);
        assert_eq!(unset.on_wayland(&["labwc", "--merge-config"]), Closes::No);
        let over = World::default().file(LABWC_RC, &no).file("/etc/xdg/labwc/rc.xml", &yes);
        assert_eq!(over.on_wayland(&["labwc", "-m"]), Closes::Yes);
        // a folder given takes only its own file, merged or not
        let given = unset.file("/a/rc.xml", "<labwc_config/>");
        assert_eq!(given.on_wayland(&["labwc", "-m", "-C", "/a"]), Closes::Yes);
    }

    #[test]
    fn labwc_finds_its_folders_in_its_own_environment() {
        let mut started = peer(&["labwc"]);
        started.environ = Some(vec![
            ("XDG_CONFIG_HOME".to_string(), "/c".to_string()),
            ("XDG_CONFIG_DIRS".to_string(), "/d".to_string()),
        ]);
        let world = World::default().var("XDG_CONFIG_HOME", "/silo").file("/d/labwc/rc.xml", &labwc_rc("yes"));
        assert_eq!(world.closes(&manager_on_wayland(started)), Closes::No);
        // and in Silo's where its own can't be read
        let mut hidden = peer(&["labwc"]);
        hidden.environ = None;
        let world = World::default().var("XDG_CONFIG_HOME", "/silo").file("/silo/labwc/rc.xml", &labwc_rc("yes"));
        assert_eq!(world.closes(&manager_on_wayland(hidden)), Closes::No);
    }

    const COSMIC: &[&str] = &["cosmic-comp"];
    const COSMIC_OWN: &str = "/home/a/.config/cosmic/com.system76.CosmicComp/v1/focus_follows_cursor";
    const COSMIC_SYSTEM: &str = "/usr/share/cosmic/com.system76.CosmicComp/v1/focus_follows_cursor";

    #[test]
    fn cosmic_follows_the_cursor() {
        assert_eq!(World::default().file(COSMIC_OWN, "true").on_wayland(COSMIC), Closes::No);
        for text in ["false", " false\n"] {
            assert_eq!(World::default().file(COSMIC_OWN, text).on_wayland(COSMIC), Closes::Yes);
        }
        assert_eq!(World::default().on_wayland(COSMIC), Closes::Yes);
        assert_eq!(World::default().file(COSMIC_SYSTEM, "true").on_wayland(COSMIC), Closes::No);
        let own_first = World::default().file(COSMIC_OWN, "false").file(COSMIC_SYSTEM, "true");
        assert_eq!(own_first.on_wayland(COSMIC), Closes::Yes);
        assert_eq!(World::default().file(COSMIC_OWN, "maybe").on_wayland(COSMIC), Closes::No);
    }

    #[test]
    fn xfwm4_click_to_focus() {
        assert_eq!(World::default().on_x11("Xfwm4"), Closes::AskXfconf);
        assert!(!xfwm4_closes(Ok(false)));
        assert!(xfwm4_closes(Ok(true)));
        assert!(xfwm4_closes(Err(Xfconf::NotFound)));
        assert!(!xfwm4_closes(Err(Xfconf::Other)));
    }

    #[test]
    fn muffin_and_marco_focus_mode() {
        for (name, schema) in [("Mutter (Muffin)", CINNAMON_WM), ("Metacity (Marco)", MARCO)] {
            for mode in ["sloppy", "mouse"] {
                assert_eq!(World::default().mode(schema, mode).on_x11(name), Closes::No, "{name} {mode}");
            }
            assert_eq!(World::default().mode(schema, "click").on_x11(name), Closes::Yes, "{name}");
            // GNOME's key is not theirs
            assert_eq!(World::default().mode(GNOME_WM, "click").on_x11(name), Closes::No, "{name}");
        }
    }

    #[test]
    fn the_gnome_key_serves_the_mutter_family() {
        let wayland = [&["/usr/bin/gnome-shell"][..], &["gala"]];
        let x11 = ["GNOME Shell", "Mutter", "Metacity", "Mutter(Gala)", "Mutter(Budgie)"];
        let click = World::default().mode(GNOME_WM, "click");
        for mode in ["sloppy", "mouse"] {
            let follows = World::default().mode(GNOME_WM, mode);
            for argv in wayland {
                assert_eq!(click.on_wayland(argv), Closes::Yes, "{argv:?}");
                assert_eq!(follows.on_wayland(argv), Closes::No, "{argv:?}");
            }
            for name in x11 {
                assert_eq!(click.on_x11(name), Closes::Yes, "{name}");
                assert_eq!(follows.on_x11(name), Closes::No, "{name}");
            }
        }
        // no schema installed
        assert_eq!(World::default().on_x11("GNOME Shell"), Closes::No);
    }

    #[test]
    fn the_program_counts_not_the_desktop_name() {
        let world = World::default()
            .var("XDG_CURRENT_DESKTOP", "GNOME")
            .mode(GNOME_WM, "click")
            .file(LABWC_RC, &labwc_rc("yes"));
        assert_eq!(world.on_wayland(LABWC), Closes::No);
        let kde = World::default().var("XDG_CURRENT_DESKTOP", "KDE").mode(GNOME_WM, "sloppy");
        assert_eq!(kde.on_wayland(&["gnome-shell"]), Closes::No);
    }

    #[test]
    fn unknown_programs_stay_open() {
        let world = World::default()
            .var("XDG_CURRENT_DESKTOP", "GNOME")
            .mode(GNOME_WM, "click")
            .kwinrc(&windows("ClickToFocus"));
        for argv in [&["Hyprland"][..], &["sway"], &["niri", "--session"], &["wayfire"], &["river"], &["cosmic-session"], &[]] {
            assert_eq!(world.on_wayland(argv), Closes::No, "{argv:?}");
        }
        for name in ["i3", "Fluxbox", "IceWM 3.6.0 (Linux 6.x/x86_64)", "unknown", "", "gnome shell", "KWin "] {
            assert_eq!(world.on_x11(name), Closes::No, "{name}");
        }
    }

    #[test]
    fn the_sign_is_is_active_where_the_hint_is_missing() {
        // every program whose setting says click, read where the window
        // manager does not support _NET_WM_STATE_FOCUSED, closes only once
        // the window manager's active window has moved
        let world = World::default()
            .mode(GNOME_WM, "click")
            .mode(CINNAMON_WM, "click")
            .mode(MARCO, "click")
            .file(OPENBOX_RC, RC_CLICK);
        let names = ["GNOME Shell", "Mutter", "Metacity", "Mutter(Gala)", "Mutter(Budgie)", "Mutter (Muffin)", "Metacity (Marco)", "KWin", "Openbox"];
        for name in names {
            let watched = world.watched_on_x11(name, false);
            assert_eq!(watched, Some(Watch::Now(FocusSign::IsActive)), "{name}");
            assert!(!watched.unwrap().sign().closes_at_once(), "{name}");
            let watched = world.watched_on_x11(name, true);
            assert_eq!(watched, Some(Watch::Now(FocusSign::Focused)), "{name}");
            assert!(watched.unwrap().sign().closes_at_once(), "{name}");
        }
        let xfwm4 = world.watched_on_x11("Xfwm4", false);
        assert_eq!(xfwm4, Some(Watch::AfterXfconf(FocusSign::IsActive)));
        assert!(!xfwm4.unwrap().sign().closes_at_once());
        assert_eq!(world.watched_on_x11("Xfwm4", true), Some(Watch::AfterXfconf(FocusSign::Focused)));
    }

    #[test]
    fn a_settings_file_is_read_whatever_its_encoding() {
        // a name in Latin-1 inside an otherwise plain file
        let path = std::env::temp_dir().join(format!("silo-test-rc-{}.xml", std::process::id()));
        std::fs::write(&path, b"<focus><followMouse>yes</followMouse></focus><theme>Caf\xe9</theme>").unwrap();
        let text = read_text(&path);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(text.as_deref().and_then(labwc_follows_mouse), Some(true));
        assert_eq!(read_text(std::path::Path::new("/nonexistent/silo/rc.xml")), None);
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
