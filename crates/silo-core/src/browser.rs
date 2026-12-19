use crate::config::BrowserRef;
use crate::{desktop, firefox};

#[derive(Debug, Clone, PartialEq)]
pub struct BrowserEntry {
    pub desktop_file: String,
    pub display_name: String,
    pub icon: String,
    pub profile_args: Option<String>,
    pub exec: String,
    /// Args that Silo 1.2 saved for this entry, so saved settings can follow it.
    pub old_args: Vec<String>,
    /// The profile the browser opens when not told which, where that is known.
    /// A saved setting that names no profile leads here.
    pub default_profile: bool,
    /// Set when the browser's profiles could not all be read. Settings saved
    /// by Silo 1.2 are then left as they are and still lead here.
    pub partial: bool,
}

impl BrowserEntry {
    /// Whether a saved setting naming `desktop_file` and `args` means this one.
    pub fn answers_to(&self, desktop_file: &str, args: Option<&str>) -> bool {
        self.desktop_file == desktop_file
            && (self.profile_args.as_deref() == args
                || self.partial
                    && match args {
                        Some(args) => self.old_args.iter().any(|old| old == args),
                        None => self.default_profile,
                    })
    }
}

impl BrowserEntry {
    /// Where the entry comes in a saved order, last if it is not in it.
    pub fn order_in(&self, order: &[BrowserRef]) -> usize {
        order
            .iter()
            .position(|o| self.answers_to(&o.desktop_file, o.args.as_deref()))
            .unwrap_or(usize::MAX)
    }
}

/// The browsers the picker lists for a link. `must_show` is set when the
/// picker has something to say about the link: it then lists hidden browsers
/// rather than none.
pub fn picker_browsers(
    detected: Vec<BrowserEntry>,
    config: &crate::config::Config,
    must_show: bool,
) -> Vec<BrowserEntry> {
    let shown = with_config(detected.clone(), config);
    if !shown.is_empty() || !must_show {
        return shown;
    }
    let mut unhidden = config.clone();
    for o in &mut unhidden.browser_overrides {
        o.hidden = false;
    }
    with_config(detected, &unhidden)
}

/// What the rule editor offers: the browsers in the picker, plus the rule's
/// current target if it is not one of them, so that saving cannot drop it.
/// Returns the list and where the target is in it.
pub fn rule_choices(
    visible: &[BrowserEntry],
    all: &[BrowserEntry],
    current: Option<&BrowserRef>,
) -> (Vec<BrowserEntry>, Option<usize>) {
    let mut choices = visible.to_vec();
    let Some(current) = current else {
        return (choices, None);
    };
    let (desktop_file, args) = (&current.desktop_file, current.args.as_deref());

    if let Some(at) = choices.iter().position(|b| b.answers_to(desktop_file, args)) {
        return (choices, Some(at));
    }
    let target = all
        .iter()
        .find(|b| b.answers_to(desktop_file, args))
        .cloned()
        .unwrap_or_else(|| BrowserEntry {
            desktop_file: desktop_file.clone(),
            display_name: not_found_name(desktop_file),
            icon: String::new(),
            profile_args: current.args.clone(),
            exec: String::new(),
            old_args: Vec::new(),
            default_profile: false,
            partial: false,
        });
    choices.push(target);
    let at = choices.len() - 1;
    (choices, Some(at))
}

/// The name a saved browser has in a list of browsers when it is not found.
/// The words come first, as a list cuts off the end of a long name.
fn not_found_name(desktop_file: &str) -> String {
    let name = desktop_file
        .strip_prefix("custom:")
        .unwrap_or_else(|| desktop_file.strip_suffix(".desktop").unwrap_or(desktop_file));
    format!("Not found: {name}")
}

enum BrowserFamily {
    Chromium,
    Firefox,
    Unknown,
}

fn detect_family(desktop_id: &str) -> BrowserFamily {
    let id = desktop_id.to_lowercase();

    let firefox_ids = [
        "firefox",
        "librewolf",
        "waterfox",
        "floorp",
        "zen-browser",
        "mullvad-browser",
        "org.mozilla.firefox",
        "io.gitlab.librewolf-community",
        "one.ablaze.floorp",
        "zen_browser",
        "mullvadbrowser",
    ];

    if chromium_config_dirs(&id).is_some() {
        return BrowserFamily::Chromium;
    }
    // "zen" on its own would also match the likes of Zenmap
    if id == "zen.desktop" {
        return BrowserFamily::Firefox;
    }
    for known in &firefox_ids {
        if id.contains(known) {
            return BrowserFamily::Firefox;
        }
    }

    BrowserFamily::Unknown
}

/// Returns (profile_directory, display_name) pairs.
pub fn detect_chromium_profiles(local_state_path: &std::path::Path) -> Vec<(String, String)> {
    read_local_state(local_state_path).0
}

/// The profiles a `Local State` lists, and the folder of the one a start with
/// no profile named opens, if it says.
fn read_local_state(local_state_path: &std::path::Path) -> (Vec<(String, String)>, Option<String>) {
    let none = (Vec::new(), None);
    let content = match std::fs::read_to_string(local_state_path) {
        Ok(c) => c,
        Err(_) => return none,
    };

    let json: serde_json::Value = match serde_json::from_str(&content) {
        Ok(v) => v,
        Err(_) => return none,
    };

    let info_cache = match json.get("profile").and_then(|p| p.get("info_cache")) {
        Some(serde_json::Value::Object(map)) => map,
        _ => return none,
    };
    let last_used = json["profile"]["last_used"].as_str().map(str::to_string);

    let profiles = info_cache
        .iter()
        .filter_map(|(dir, info)| {
            let name = info.get("name")?.as_str()?;
            Some((dir.clone(), name.to_string()))
        })
        .collect();
    (profiles, last_used)
}

/// The applications folders of `XDG_DATA_DIRS`. As the XDG base directory
/// spec says, a part that is not a whole path is passed over and an empty
/// variable means the `usual` folders. One with no usable part means them too.
fn system_dirs(xdg_dirs: Option<String>, usual: [&str; 2]) -> Vec<std::path::PathBuf> {
    let named = xdg_dirs.unwrap_or_default();
    let mut folders: Vec<&str> = named.split(':').filter(|dir| dir.starts_with('/')).collect();
    if folders.is_empty() {
        folders = usual.to_vec();
    }
    folders.iter().map(|dir| std::path::Path::new(dir).join("applications")).collect()
}

/// The folders desktop files are read from, the person's own first. Where two
/// hold a file of one name, the first is the one that counts.
pub(crate) fn desktop_dirs() -> Vec<std::path::PathBuf> {
    ordered_desktop_dirs(
        dirs::data_dir(),
        std::env::var("XDG_DATA_DIRS").ok(),
        dirs::home_dir(),
    )
}

fn ordered_desktop_dirs(
    data_home: Option<std::path::PathBuf>,
    xdg_dirs: Option<String>,
    home: Option<std::path::PathBuf>,
) -> Vec<std::path::PathBuf> {
    let mut dirs = Vec::new();

    if let Some(data_home) = data_home {
        dirs.push(data_home.join("applications"));
    }

    dirs.extend(system_dirs(xdg_dirs, ["/usr/local/share", "/usr/share"]));

    // flatpak
    if let Some(home) = home {
        dirs.push(home.join(".local/share/flatpak/exports/share/applications"));
    }
    dirs.push("/var/lib/flatpak/exports/share/applications".into());

    // snap
    dirs.push("/var/lib/snapd/desktop/applications".into());

    dirs
}

/// The Chromium-family browsers known by their desktop IDs: a word of the ID
/// in lower case, and the folders its profiles may be in under the config
/// folder. The first row that matches counts, so a channel comes before the
/// stable browser whose name it contains.
const CHROMIUM: &[(&str, &[&str])] = &[
    ("google-chrome-beta", &["google-chrome-beta"]),
    ("google-chrome-unstable", &["google-chrome-unstable"]),
    ("google-chrome-canary", &["google-chrome-canary"]),
    ("google-chrome", &["google-chrome"]),
    // the Flatpaks, Chrome Dev among them, use the plain folder
    ("google.chrome", &["google-chrome"]),
    ("brave-browser-beta", &["BraveSoftware/Brave-Browser-Beta"]),
    ("brave-browser-dev", &["BraveSoftware/Brave-Browser-Dev"]),
    ("brave-browser-nightly", &["BraveSoftware/Brave-Browser-Nightly"]),
    ("brave-origin-beta", &["BraveSoftware/Brave-Origin-Beta"]),
    ("brave-origin-dev", &["BraveSoftware/Brave-Origin-Dev"]),
    ("brave-origin-nightly", &["BraveSoftware/Brave-Origin-Nightly"]),
    ("brave-origin", &["BraveSoftware/Brave-Origin"]),
    ("brave", &["BraveSoftware/Brave-Browser"]),
    ("vivaldi-snapshot", &["vivaldi-snapshot"]),
    ("vivaldi", &["vivaldi"]),
    ("microsoft-edge-beta", &["microsoft-edge-beta"]),
    ("microsoft-edge-dev", &["microsoft-edge-dev"]),
    ("microsoft-edge-canary", &["microsoft-edge-canary"]),
    ("microsoft-edge", &["microsoft-edge"]),
    // the Edge Flatpak ships the beta
    ("com.microsoft.edge", &["microsoft-edge-beta", "microsoft-edge"]),
    ("opera-beta", &["opera-beta"]),
    ("opera-developer", &["opera-developer"]),
    ("opera-gx", &["opera-gx"]),
    ("opera", &["opera"]),
    ("helium", &["net.imput.helium"]),
    ("thorium", &["thorium"]),
    ("yandex-browser-beta", &["yandex-browser-beta"]),
    ("yandex-browser", &["yandex-browser"]),
    ("chromium", &["chromium"]),
];

fn chromium_config_dirs(desktop_id: &str) -> Option<&'static [&'static str]> {
    let id = desktop_id.to_lowercase();
    CHROMIUM.iter().find(|(word, _)| id.contains(word)).map(|(_, dirs)| *dirs)
}

/// The profile folder the Exec line itself names, with `--user-data-dir=` or
/// the `CHROME_USER_DATA_DIR` variable. `None` if it names none, `Some(None)`
/// if it names one that cannot be followed: the browser is given the words as
/// written, so only an absolute path says which folder it uses. Chromium reads
/// a flag's value only after `=`.
fn named_data_dir(exec: &str) -> Option<Option<std::path::PathBuf>> {
    let words = shlex::split(exec).unwrap_or_default();
    let value = words
        .iter()
        .rev()
        .find_map(|w| w.strip_prefix("--user-data-dir="))
        .or_else(|| words.iter().rev().find_map(|w| w.strip_prefix("CHROME_USER_DATA_DIR=")))?;
    let path = std::path::PathBuf::from(value);
    Some(path.is_absolute().then_some(path))
}

/// Words that many browsers and folders share, so they tell nothing apart.
const COMMON_WORDS: [&str; 13] = [
    "browser", "chrome", "chromium", "google", "stable", "desktop", "appimage", "flatpak", "linux",
    "amd64", "arm64", "aarch64", "portable",
];

/// Words that name a release channel. A build keeps its profiles apart from
/// its browser's other channels.
const CHANNELS: [&str; 11] = [
    "beta", "dev", "developer", "unstable", "canary", "nightly", "snapshot", "alpha", "preview",
    "insider", "insiders",
];

fn parts_of(name: &str) -> impl Iterator<Item = String> {
    name.split(['.', '-', '_', ' ']).map(str::to_lowercase)
}

/// Parts of a name that say where or how it was built, and nothing about
/// which browser it is.
const PACKAGING_WORDS: [&str; 6] = ["x86", "bin", "app", "lib", "opt", "usr"];

/// The words of a name that tell one browser from another.
fn words_of(name: &str) -> impl Iterator<Item = String> {
    parts_of(name).filter(|w| {
        w.len() >= 3
            && !w.chars().all(|c| c.is_ascii_digit())
            && !COMMON_WORDS.contains(&w.as_str())
            && !CHANNELS.contains(&w.as_str())
            && !PACKAGING_WORDS.contains(&w.as_str())
    })
}

/// A name without the domain ending an app ID starts with, such as the `dev`
/// of `dev.acme.Surfer`, which is no word of the browser's name.
fn without_domain_ending(name: &str) -> &str {
    match name.split_once('.') {
        Some((first, rest)) if rest.contains('.') && first.chars().all(char::is_alphabetic) => rest,
        _ => name,
    }
}

/// The channel words in a name. An app ID has its domain ending taken off
/// first.
fn channel_of(name: &str) -> std::collections::BTreeSet<String> {
    parts_of(name).filter(|w| CHANNELS.contains(&w.as_str())).collect()
}

/// The one folder under `bases` that holds Chromium profiles and is named after
/// the browser. A folder with the whole name of the desktop ID or the program
/// comes first, then one whose distinguishing words are all among those of one
/// of them. Where the folders looked in are shared with other programs, either
/// has to be of the browser's release channel. None if no folder does or
/// more than one, as a wrong one would open the browser in another's profile.
fn folder_named_after(
    desktop_id: &str,
    exec: &str,
    bases: &[std::path::PathBuf],
    path: &[std::path::PathBuf],
) -> Option<std::path::PathBuf> {
    let words = shlex::split(exec).unwrap_or_default();
    let program = words.iter().find(|w| {
        !w.contains('=') && std::path::Path::new(w).file_name().is_some_and(|n| n != "env")
    });
    // for a Flatpak the program is what runs inside it, named by --command,
    // and the end of the app ID names it too. Its folders are all its own
    let install = crate::firefox::install_of(exec);
    let own_folders = !matches!(install, crate::firefox::Install::Native);
    let app = match install {
        crate::firefox::Install::Flatpak(app) => Some(app),
        _ => None,
    };
    let program = match app {
        Some(_) => words.iter().enumerate().find_map(|(at, w)| match w.strip_prefix("--command") {
            Some("") => words.get(at + 1),
            Some(rest) => rest.strip_prefix('=').map(|_| w),
            None => None,
        }),
        None => program,
    };
    let program = program.map(|p| p.strip_prefix("--command=").unwrap_or(p));
    let linked = program
        .filter(|_| app.is_none())
        .and_then(|p| crate::launcher::find_on_path(p, path))
        .and_then(|p| std::fs::canonicalize(p).ok());
    let id = desktop_id.strip_suffix(".desktop").unwrap_or(desktop_id);
    let file_name = |p: &std::path::Path| p.file_name().map(|n| n.to_string_lossy().into_owned());
    // the desktop ID and app ID start with a domain ending where they are app
    // IDs. A program's file name does only where it is one of them
    let ids = [Some(id.to_string()), app.clone()];
    let others = [
        app.as_deref().and_then(|app| app.rsplit('.').next()).map(str::to_string),
        program.and_then(|p| file_name(std::path::Path::new(p))),
        linked.as_deref().and_then(file_name),
    ];
    let names: Vec<String> =
        ids.iter().chain(&others).flatten().map(|name| name.to_lowercase()).collect();
    let told: Vec<String> = ids
        .iter()
        .flatten()
        .map(|id| without_domain_ending(&id.to_lowercase()).to_string())
        .chain(others.iter().flatten().map(|name| {
            let is_id = ids.iter().flatten().any(|i| i.eq_ignore_ascii_case(name));
            let name = name.to_lowercase();
            if is_id { without_domain_ending(&name).to_string() } else { name }
        }))
        .collect();
    let distinguishing = |name: &str| -> std::collections::BTreeSet<String> {
        words_of(name).collect()
    };
    let own: Vec<_> = told.iter().map(|n| distinguishing(n)).filter(|w| !w.is_empty()).collect();
    let channel: std::collections::BTreeSet<String> =
        told.iter().flat_map(|n| channel_of(n)).collect();

    let folders: Vec<(String, std::path::PathBuf)> = bases
        .iter()
        .filter_map(|base| std::fs::read_dir(base).ok())
        .flatten()
        .flatten()
        .map(|entry| (entry.file_name().to_string_lossy().into_owned(), entry.path()))
        .filter(|(name, _)| !CHROMIUM.iter().any(|(_, dirs)| dirs.contains(&name.as_str())))
        .collect();
    let only = |is_named: &dyn Fn(&str) -> bool| {
        let mut matching = folders.iter().filter(|(name, folder)| {
            (own_folders || channel_of(without_domain_ending(name)) == channel)
                && is_named(name)
                && !detect_chromium_profiles(&folder.join("Local State")).is_empty()
        });
        let found = matching.next()?;
        Some(matching.next().is_none().then(|| found.1.clone()))
    };
    // a whole name that matches settles it, even where two folders have one
    only(&|name| names.contains(&name.to_lowercase()))
        .or_else(|| {
            only(&|name| {
                let words = distinguishing(without_domain_ending(&name.to_lowercase()));
                !words.is_empty() && own.iter().any(|own| words.is_subset(own))
            })
        })
        .flatten()
}

/// Scans .desktop file dirs and expands profiles for known browser families.
pub fn discover() -> Vec<BrowserEntry> {
    let home = dirs::home_dir().unwrap_or_default();
    let config_home = dirs::config_dir().unwrap_or_else(|| home.join(".config"));
    let listing = listing_dirs(
        dirs::data_dir(),
        std::env::var("XDG_DATA_DIRS").ok(),
        dirs::home_dir(),
    );
    discover_in(&desktop_dirs(), &listing, &config_home, &home)
}

/// `precedence` is the folders in the order their files count, `listing` the
/// same ones in the order their browsers are listed.
fn discover_in(
    precedence: &[std::path::PathBuf],
    listing: &[std::path::PathBuf],
    config_home: &std::path::Path,
    home: &std::path::Path,
) -> Vec<BrowserEntry> {
    // the file of each name that counts
    let mut winners = std::collections::HashMap::new();
    for dir in precedence {
        let Ok(read_dir) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in read_dir.flatten() {
            let path = entry.path();
            // a file that can be read replaces any of its name further on,
            // one that hides the browser included
            if path.extension().is_some_and(|e| e == "desktop")
                && std::fs::read_to_string(&path).is_ok()
            {
                winners.entry(entry.file_name()).or_insert(path);
            }
        }
    }

    let parse = |path: &std::path::Path| {
        desktop::parse(path).filter(|de| de.id != "com.nofaff.Silo.desktop")
    };
    let mut entries = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();
    for dir in listing {
        let Ok(read_dir) = std::fs::read_dir(dir) else {
            continue;
        };
        // a name takes its place from the first folder that holds a browser
        // of it, whichever file it is read from. One the app menu shows nowhere
        // is left out, as a package's second file for a browser is; one a
        // person has only taken off their menu is kept
        for entry in read_dir.flatten() {
            let name = entry.file_name();
            if !seen_ids.contains(&name)
                && parse(&entry.path()).is_some_and(|de| de.is_browser())
                && let Some(de) = winners.get(&name).and_then(|path| parse(path))
                && de.opens_links()
            {
                seen_ids.insert(name);
                expand_entry(&de, config_home, home, &mut entries);
            }
        }
    }

    entries
}

/// The folders in the order browsers are listed, which is the order of their
/// number keys in the picker until the person has put them in one of their
/// own. It is not the order in which files of one name count.
fn listing_dirs(
    data_home: Option<std::path::PathBuf>,
    xdg_dirs: Option<String>,
    home: Option<std::path::PathBuf>,
) -> Vec<std::path::PathBuf> {
    let mut dirs = system_dirs(xdg_dirs, ["/usr/share", "/usr/local/share"]);
    if let Some(data_home) = data_home {
        dirs.push(data_home.join("applications"));
    }
    dirs.push("/var/lib/flatpak/exports/share/applications".into());
    if let Some(home) = home {
        dirs.push(home.join(".local/share/flatpak/exports/share/applications"));
    }
    dirs.push("/var/lib/snapd/desktop/applications".into());
    dirs
}

/// Builds a list of candidate paths for a Chromium `Local State` file. A
/// folder the Exec line names is the only one. Otherwise they are in the place
/// the browser's install keeps its files: the standard config folder, the
/// Flatpak app's own, or one of the two inside the Snap's home. Another
/// install's folder is never listed, as it holds that install's profiles. A browser that is not known by
/// its ID has the folder named after it, if one is.
fn chromium_local_state_paths(
    desktop_id: &str,
    exec: &str,
    config_home: &std::path::Path,
    home: &std::path::Path,
) -> Vec<std::path::PathBuf> {
    if let Some(named) = named_data_dir(exec) {
        return named.into_iter().map(|dir| dir.join("Local State")).collect();
    }
    let bases = match firefox::install_of(exec) {
        // ~/.var/app/{flatpak_id}/config
        firefox::Install::Flatpak(app) => vec![home.join(".var/app").join(app).join("config")],
        // a snap whose launcher names a config folder uses `common`, and any
        // other the usual one under its own HOME, ~/snap/{name}/current
        firefox::Install::Snap(snap) => {
            let snap = home.join("snap").join(snap);
            vec![snap.join("common"), snap.join("current/.config")]
        }
        firefox::Install::Native => vec![config_home.to_path_buf()],
    };
    let folders: Vec<std::path::PathBuf> = match chromium_config_dirs(desktop_id) {
        Some(known) => known
            .iter()
            .flat_map(|folder| bases.iter().map(move |base| base.join(folder)))
            .collect(),
        None => Vec::from_iter(folder_named_after(desktop_id, exec, &bases, &crate::launcher::path_folders())),
    };
    folders.into_iter().map(|folder| folder.join("Local State")).collect()
}

/// The entries for a Chromium-family browser's profiles. Empty if none can be
/// found.
fn chromium_profile_entries(
    de: &desktop::DesktopEntry,
    config_home: &std::path::Path,
    home: &std::path::Path,
) -> Vec<BrowserEntry> {
    for local_state in chromium_local_state_paths(&de.id, &de.exec, config_home, home) {
        let (profiles, last_used) = read_local_state(&local_state);
        if !profiles.is_empty() {
            return chromium_entries(de, profiles, last_used);
        }
    }
    Vec::new()
}

fn expand_entry(
    de: &desktop::DesktopEntry,
    config_home: &std::path::Path,
    home: &std::path::Path,
    entries: &mut Vec<BrowserEntry>,
) {
    match detect_family(&de.id) {
        // a browser not known by its ID may still be a Chromium
        BrowserFamily::Chromium | BrowserFamily::Unknown => {
            let found = chromium_profile_entries(de, config_home, home);
            if found.is_empty() {
                entries.push(single_entry(de));
            } else {
                entries.extend(found);
            }
        }
        BrowserFamily::Firefox => {
            let places = firefox::Places {
                home,
                config_home,
                legacy_home: std::env::var("MOZ_LEGACY_HOME").is_ok_and(|v| v.starts_with('1')),
            };
            let profiles = firefox::detect(&de.id, &de.exec, &places);
            if profiles.is_empty() {
                entries.push(single_entry(de));
            }
            for profile in profiles {
                entries.push(BrowserEntry {
                    desktop_file: de.id.clone(),
                    display_name: format!("{} - {}", de.name, profile.name),
                    icon: de.icon.clone(),
                    profile_args: Some(profile.launch_args()),
                    exec: de.exec.clone(),
                    old_args: profile.old_args,
                    default_profile: profile.is_default,
                    partial: profile.partial,
                });
            }
        }
    }
}

/// Every entry a saved setting can point at: `detected` under its chosen
/// names, hidden ones included, followed by the browsers added by hand.
pub fn with_names_and_custom(
    mut detected: Vec<BrowserEntry>,
    config: &crate::config::Config,
) -> Vec<BrowserEntry> {
    apply_names(&mut detected, config);
    let custom = custom_entries(config, &detected);
    detected.extend(custom);
    detected
}

/// Gives entries the names chosen for them. A custom browser keeps the name it
/// was saved with: Edit changes that, and rewrites what refers to it.
pub fn apply_names(entries: &mut [BrowserEntry], config: &crate::config::Config) {
    for entry in entries.iter_mut().filter(|e| !e.desktop_file.starts_with("custom:")) {
        if let Some(ov) = config
            .browser_overrides
            .iter()
            .find(|o| entry.answers_to(&o.desktop_file, o.profile_args.as_deref()))
            && let Some(ref name) = ov.display_name {
                entry.display_name = name.clone();
            }
    }
}

fn chromium_entries(
    de: &desktop::DesktopEntry,
    profiles: Vec<(String, String)>,
    last_used: Option<String>,
) -> Vec<BrowserEntry> {
    // the profile the launcher names, or the one last used, or `Default`, or
    // with none of those listed the first: a saved rule that names no profile
    // then still has one to open
    let listed = |wanted: &str| profiles.iter().any(|(dir, _)| dir == wanted);
    // Chromium takes the last of the flags given, so a row's own, which comes
    // after the launcher's, is the one that counts
    let pinned = shlex::split(&de.exec).and_then(|words| {
        words.iter().rev().find_map(|w| w.strip_prefix("--profile-directory=")).map(String::from)
    });
    let default = pinned
        .filter(|folder| listed(folder))
        .or_else(|| last_used.filter(|last| listed(last)))
        .or_else(|| listed("Default").then(|| "Default".into()))
        .or_else(|| profiles.first().map(|(dir, _)| dir.clone()))
        .unwrap_or_default();
    profiles
        .into_iter()
        .map(|(dir, name)| BrowserEntry {
            default_profile: dir == default,
            desktop_file: de.id.clone(),
            display_name: format!("{} - {}", de.name, name),
            icon: de.icon.clone(),
            profile_args: Some(format!(
                "--profile-directory={}",
                shlex::try_quote(&dir).unwrap_or(std::borrow::Cow::Borrowed(&dir))
            )),
            exec: de.exec.clone(),
            old_args: Vec::new(),
            partial: false,
        })
        .collect()
}

/// Like discover(), but adds the custom browsers from the config and applies
/// overrides (hiding, name changes) and the saved order to all of them.
pub fn discover_with_config(config: &crate::config::Config) -> Vec<BrowserEntry> {
    with_config(discover(), config)
}

/// discover_with_config() for browsers already detected.
pub fn with_config(
    mut entries: Vec<BrowserEntry>,
    config: &crate::config::Config,
) -> Vec<BrowserEntry> {
    let custom = custom_entries(config, &entries);
    entries.extend(custom);
    apply_names(&mut entries, config);

    // Remove hidden browsers
    entries.retain(|e| {
        !config
            .browser_overrides
            .iter()
            .any(|o| o.hidden && e.answers_to(&o.desktop_file, o.profile_args.as_deref()))
    });

    // Apply custom ordering. The sort is stable, so a browser with no saved
    // place comes after those that have one, in the order it was found or
    // added.
    if !config.browser_order.is_empty() {
        entries.sort_by_key(|e| e.order_in(&config.browser_order));
    }

    entries
}

/// The browsers added by hand in Settings. One that starts the program of a
/// browser in `found` the same way wears that browser's icon.
pub fn custom_entries(config: &crate::config::Config, found: &[BrowserEntry]) -> Vec<BrowserEntry> {
    let path = crate::launcher::path_folders();
    config
        .custom_browsers
        .iter()
        .map(|cb| {
            let mut entry = BrowserEntry {
                desktop_file: format!("custom:{}", cb.name),
                display_name: cb.name.clone(),
                icon: "application-x-executable".to_string(),
                profile_args: cb.args.clone(),
                exec: cb.command.clone(),
                old_args: Vec::new(),
                default_profile: false,
                partial: false,
            };
            if let Some(icon) = crate::fold::icon_for(&entry, found, &path) {
                entry.icon = icon;
            }
            entry
        })
        .collect()
}

fn single_entry(de: &desktop::DesktopEntry) -> BrowserEntry {
    BrowserEntry {
        desktop_file: de.id.clone(),
        display_name: de.name.clone(),
        icon: de.icon.clone(),
        profile_args: None,
        exec: de.exec.clone(),
        old_args: Vec::new(),
        default_profile: false,
        partial: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join(name)
    }

    #[test]
    fn an_empty_data_dirs_variable_means_the_usual_folders() {
        for order in [ordered_desktop_dirs, listing_dirs] {
            let dirs = |xdg: &str| order(None, Some(xdg.to_string()), None);
            let unset = order(None, None, None);
            assert_eq!(dirs(""), unset);
            assert_eq!(dirs(":"), unset);
            let named = dirs("/x::relative:/y:");
            assert!(named.contains(&"/x/applications".into()));
            assert!(named.contains(&"/y/applications".into()));
            assert!(named.iter().all(|d| d.is_absolute()), "{named:?}");
        }
    }

    #[test]
    fn both_folder_orders_hold_the_same_folders() {
        for xdg in [None, Some("/x:/y".to_string())] {
            let dirs = |order: fn(_, _, _) -> Vec<std::path::PathBuf>| {
                let mut dirs = order(Some("/h/share".into()), xdg.clone(), Some("/h".into()));
                dirs.sort();
                dirs
            };
            assert_eq!(dirs(listing_dirs), dirs(ordered_desktop_dirs));
        }
    }

    #[test]
    fn a_persons_own_desktop_files_do_not_move_browsers_up_the_list() {
        let root = tempfile::tempdir().unwrap();
        let folder = |name: &str| {
            let folder = root.path().join(name);
            std::fs::create_dir_all(&folder).unwrap();
            folder
        };
        let (own, first, second) = (folder("own"), folder("first"), folder("second"));
        let browser = |folder: &std::path::Path, id: &str, name: &str| {
            std::fs::write(
                folder.join(id),
                format!("[Desktop Entry]\nName={name}\nExec=/bin/sh %u\nMimeType=x-scheme-handler/http;\n"),
            )
            .unwrap();
        };
        browser(&first, "a.desktop", "A");
        browser(&second, "b.desktop", "B");
        browser(&own, "b.desktop", "B with my options");
        browser(&own, "z.desktop", "Z");

        let precedence = [own.clone(), first.clone(), second.clone()];
        let listing = [first, second, own];
        let names: Vec<String> = discover_in(&precedence, &listing, root.path(), root.path())
            .into_iter()
            .map(|b| b.display_name)
            .collect();

        assert_eq!(names, ["A", "B with my options", "Z"]);
    }

    #[test]
    fn a_nearer_folder_of_desktop_files_comes_first() {
        let dirs = ordered_desktop_dirs(Some("/h/share".into()), None, Some("/h".into()));
        let at = |folder: &str| dirs.iter().position(|d| d == std::path::Path::new(folder)).unwrap();
        assert_eq!(at("/h/share/applications"), 0);
        assert!(at("/usr/local/share/applications") < at("/usr/share/applications"));
        assert!(
            at("/h/.local/share/flatpak/exports/share/applications")
                < at("/var/lib/flatpak/exports/share/applications")
        );
    }

    #[test]
    fn hidden_browsers_are_listed_when_the_picker_must_show_and_all_are_hidden() {
        let config = crate::config::Config {
            browser_overrides: vec![crate::config::BrowserOverride {
                desktop_file: "a.desktop".to_string(),
                profile_args: None,
                display_name: None,
                hidden: true,
            }],
            ..Default::default()
        };
        let detected = vec![BrowserEntry {
            desktop_file: "a.desktop".to_string(),
            display_name: "A".to_string(),
            icon: String::new(),
            profile_args: None,
            exec: "a".to_string(),
            old_args: Vec::new(),
            default_profile: false,
            partial: false,
        }];
        assert!(picker_browsers(detected.clone(), &config, false).is_empty());
        assert_eq!(picker_browsers(detected, &config, true).len(), 1);
    }

    #[test]
    fn detect_chromium_profiles_from_local_state() {
        let profiles = detect_chromium_profiles(&fixture("chromium-local-state.json"));
        assert_eq!(profiles.len(), 2);
        assert!(profiles
            .iter()
            .any(|(dir, name)| dir == "Default" && name == "Personal"));
        assert!(profiles
            .iter()
            .any(|(dir, name)| dir == "Profile 1" && name == "Work"));
    }

    #[test]
    fn detect_chromium_profiles_missing_file() {
        let profiles = detect_chromium_profiles(&PathBuf::from("/nonexistent"));
        assert!(profiles.is_empty());
    }

    #[test]
    fn detect_family_chrome() {
        assert!(matches!(
            detect_family("google-chrome.desktop"),
            BrowserFamily::Chromium
        ));
    }

    #[test]
    fn detect_family_firefox() {
        assert!(matches!(
            detect_family("firefox.desktop"),
            BrowserFamily::Firefox
        ));
    }

    #[test]
    fn detect_family_zen_under_each_of_its_ids() {
        for id in ["zen.desktop", "zen-browser.desktop", "app.zen_browser.zen.desktop"] {
            assert!(matches!(detect_family(id), BrowserFamily::Firefox), "{id}");
        }
        assert!(matches!(detect_family("zenmap.desktop"), BrowserFamily::Unknown));
    }

    #[test]
    fn every_entry_a_rule_can_name_includes_hidden_renamed_and_custom_ones() {
        use crate::config::{BrowserOverride, Config, CustomBrowser};
        let detected = vec![BrowserEntry {
            desktop_file: "firefox.desktop".into(),
            display_name: "Firefox - Fox2".into(),
            icon: "firefox".into(),
            profile_args: Some("--profile /f/b".into()),
            exec: "firefox %u".into(),
            old_args: Vec::new(),
            default_profile: false,
            partial: false,
        }];
        let config = Config {
            browser_overrides: vec![BrowserOverride {
                desktop_file: "firefox.desktop".into(),
                profile_args: Some("--profile /f/b".into()),
                display_name: Some("Work".into()),
                hidden: true,
            }],
            custom_browsers: vec![CustomBrowser {
                name: "Helium".into(),
                command: "/opt/helium".into(),
                args: None,
            }],
            ..Config::default()
        };

        let all = with_names_and_custom(detected, &config);

        let names: Vec<&str> = all.iter().map(|e| e.display_name.as_str()).collect();
        assert_eq!(names, ["Work", "Helium"]);
        assert_eq!(all[1].desktop_file, "custom:Helium");
    }

    fn ff(args: &str, old: &[&str], partial: bool) -> BrowserEntry {
        BrowserEntry {
            desktop_file: "firefox.desktop".into(),
            display_name: args.into(),
            icon: "firefox".into(),
            profile_args: Some(args.into()),
            exec: "firefox %u".into(),
            old_args: old.iter().map(|s| s.to_string()).collect(),
            default_profile: !old.is_empty(),
            partial,
        }
    }

    #[test]
    fn old_args_lead_to_an_entry_only_while_its_profiles_cannot_all_be_read() {
        let entry = ff("--profile /f/a", &["-P a"], true);
        assert!(entry.answers_to("firefox.desktop", Some("--profile /f/a")));
        assert!(entry.answers_to("firefox.desktop", Some("-P a")));
        assert!(entry.answers_to("firefox.desktop", None));
        assert!(!entry.answers_to("firefox.desktop", Some("-P b")));
        assert!(!entry.answers_to("other.desktop", Some("-P a")));

        // once everything is read, settings are rewritten instead
        let read = ff("--profile /f/a", &["-P a"], false);
        assert!(!read.answers_to("firefox.desktop", Some("-P a")));
        assert!(!read.answers_to("firefox.desktop", None));
    }

    #[test]
    fn hiding_renaming_and_ordering_saved_by_the_old_args_still_apply() {
        use crate::config::{BrowserOverride, Config};
        let over = |args: &str, name: Option<&str>, hidden| BrowserOverride {
            desktop_file: "firefox.desktop".into(),
            profile_args: Some(args.into()),
            display_name: name.map(Into::into),
            hidden,
        };
        let detected = vec![
            ff("--profile /f/a", &["-P a"], true),
            ff("--profile /f/b", &["-P b"], true),
            ff("--profile /f/c", &["-P c"], true),
        ];
        let config = Config {
            browser_overrides: vec![over("-P a", None, true), over("-P b", Some("Bee"), false)],
            browser_order: vec![BrowserRef {
                desktop_file: "firefox.desktop".into(),
                args: Some("-P c".into()),
            }],
            ..Config::default()
        };

        let shown = with_config(detected, &config);

        let names: Vec<&str> = shown.iter().map(|e| e.display_name.as_str()).collect();
        assert_eq!(names, ["--profile /f/c", "Bee"]);
    }

    #[test]
    fn rule_editor_keeps_a_target_that_the_picker_does_not_list() {
        let shown = ff("--profile /f/a", &[], false);
        let hidden = ff("--profile /f/b", &[], false);
        let all = vec![shown.clone(), hidden];
        let visible = vec![shown];
        let target = |args: &str| BrowserRef {
            desktop_file: "firefox.desktop".into(),
            args: Some(args.into()),
        };
        let listed = |current: Option<&BrowserRef>| {
            let (choices, at) = rule_choices(&visible, &all, current);
            let names: Vec<String> = choices.into_iter().map(|e| e.display_name).collect();
            (names, at)
        };

        assert_eq!(listed(None), (vec!["--profile /f/a".into()], None));
        assert_eq!(listed(Some(&target("--profile /f/a"))), (vec!["--profile /f/a".into()], Some(0)));
        assert_eq!(
            listed(Some(&target("--profile /f/b"))),
            (vec!["--profile /f/a".into(), "--profile /f/b".into()], Some(1))
        );
        assert_eq!(
            listed(Some(&target("--profile /gone"))),
            (vec!["--profile /f/a".into(), "Not found: firefox".into()], Some(1))
        );
        let custom = BrowserRef { desktop_file: "custom:Work".into(), args: None };
        assert_eq!(
            listed(Some(&custom)),
            (vec!["--profile /f/a".into(), "Not found: Work".into()], Some(1))
        );
    }

    #[test]
    fn chromium_default_profile_takes_over_from_the_single_entry() {
        let de = desktop::DesktopEntry {
            id: "chromium.desktop".into(),
            name: "Chromium".into(),
            exec: "chromium %U".into(),
            icon: "chromium".into(),
            mime_types: Vec::new(),
            no_display: false,
            hidden: false,
        };
        let entries = chromium_entries(
            &de,
            vec![("Default".into(), "Me".into()), ("Profile 1".into(), "Work".into())],
            None,
        );

        let defaults: Vec<bool> = entries.iter().map(|e| e.default_profile).collect();
        assert_eq!(defaults, [true, false]);

        let mut config = crate::config::Config {
            fallback_browser: Some(BrowserRef { desktop_file: de.id.clone(), args: None }),
            ..crate::config::Config::default()
        };
        assert!(crate::migrate::migrate(&mut config, &entries));
        assert_eq!(
            config.fallback_browser.unwrap().args.as_deref(),
            Some("--profile-directory=Default")
        );
    }

    #[test]
    fn detect_family_mullvad_under_each_of_its_ids() {
        for id in ["mullvad-browser.desktop", "net.mullvad.MullvadBrowser.desktop"] {
            assert!(matches!(detect_family(id), BrowserFamily::Firefox), "{id}");
        }
    }

    #[test]
    fn detect_family_unknown() {
        assert!(matches!(
            detect_family("someapp.desktop"),
            BrowserFamily::Unknown
        ));
    }

    #[test]
    fn chromium_local_state_paths_native_and_flatpak_are_separate() {
        let home = PathBuf::from("/home/test");
        let config_home = home.join(".config");
        let native = chromium_local_state_paths(
            "com.google.Chrome.desktop",
            "/usr/bin/google-chrome-stable %U",
            &config_home,
            &home,
        );
        assert_eq!(
            native,
            [
                PathBuf::from("/home/test/.config/google-chrome/Local State"),
            ]
        );
        let flatpak = chromium_local_state_paths(
            "com.google.Chrome.desktop",
            "/usr/bin/flatpak run --command=chrome com.google.Chrome @@u %U @@",
            &config_home,
            &home,
        );
        assert_eq!(
            flatpak,
            [
                PathBuf::from("/home/test/.var/app/com.google.Chrome/config/google-chrome/Local State"),
            ]
        );
    }

    #[test]
    fn chromium_local_state_paths_snap_has_its_own() {
        let home = PathBuf::from("/home/test");
        let config_home = home.join(".config");
        let paths = chromium_local_state_paths(
            "chromium-browser.desktop",
            "env BAMF=x /snap/bin/chromium %U",
            &config_home,
            &home,
        );
        assert_eq!(
            paths,
            [
                PathBuf::from("/home/test/snap/chromium/common/chromium/Local State"),
                PathBuf::from("/home/test/snap/chromium/current/.config/chromium/Local State"),
            ]
        );
    }

    #[test]
    fn flatpak_brave_paths_are_its_own() {
        let home = PathBuf::from("/home/test");
        let config_home = home.join(".config");
        let paths = chromium_local_state_paths(
            "com.brave.Browser.desktop",
            "/usr/bin/flatpak run --command=brave com.brave.Browser @@u %U @@",
            &config_home,
            &home,
        );
        assert_eq!(
            paths,
            [PathBuf::from(
                "/home/test/.var/app/com.brave.Browser/config/BraveSoftware/Brave-Browser/Local State"
            )]
        );
    }

    // -- which install's profiles a Chromium-family browser lists --

    fn local_state(home: &std::path::Path, folder: &str, profile: &str) {
        let dir = home.join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("Local State"),
            format!(r#"{{"profile":{{"info_cache":{{"Default":{{"name":"{profile}"}}}}}}}}"#),
        )
        .unwrap();
    }

    fn chromium_entry(id: &str, exec: &str) -> desktop::DesktopEntry {
        desktop::DesktopEntry {
            id: id.to_string(),
            name: "Chromium".to_string(),
            exec: exec.to_string(),
            icon: String::new(),
            mime_types: vec!["x-scheme-handler/http".to_string()],
            no_display: false,
            hidden: false,
        }
    }

    fn profile_names(de: &desktop::DesktopEntry, home: &std::path::Path) -> Vec<String> {
        chromium_profile_entries(de, &home.join(".config"), home)
            .into_iter()
            .map(|e| e.display_name)
            .collect()
    }

    #[test]
    fn each_install_of_a_chromium_browser_lists_its_own_profiles() {
        let dir = tempfile::TempDir::new().unwrap();
        let home = dir.path();
        local_state(home, ".config/chromium", "native");
        local_state(home, ".var/app/org.chromium.Chromium/config/chromium", "flatpak");
        local_state(home, "snap/chromium/common/chromium", "snap");

        let native = chromium_entry("chromium-browser.desktop", "/usr/bin/chromium-browser %U");
        let flatpak = chromium_entry(
            "org.chromium.Chromium.desktop",
            "/usr/bin/flatpak run --branch=stable --command=chromium org.chromium.Chromium @@u %U @@",
        );
        let snap = chromium_entry("chromium_chromium.desktop", "env FOO=1 /snap/bin/chromium %U");

        assert_eq!(profile_names(&native, home), ["Chromium - native"]);
        assert_eq!(profile_names(&flatpak, home), ["Chromium - flatpak"]);
        assert_eq!(profile_names(&snap, home), ["Chromium - snap"]);
    }

    #[test]
    fn a_flatpak_command_given_as_two_words_still_finds_the_app() {
        let dir = tempfile::TempDir::new().unwrap();
        local_state(dir.path(), ".var/app/org.chromium.Chromium/config/chromium", "flatpak");
        let flatpak = chromium_entry(
            "org.chromium.Chromium.desktop",
            "/usr/bin/flatpak run --command chromium org.chromium.Chromium @@u %U @@",
        );

        assert_eq!(profile_names(&flatpak, dir.path()), ["Chromium - flatpak"]);
    }

    #[test]
    fn a_flatpak_chromium_with_no_profiles_of_its_own_lists_none() {
        let dir = tempfile::TempDir::new().unwrap();
        local_state(dir.path(), ".config/chromium", "native");
        let flatpak = chromium_entry(
            "org.chromium.Chromium.desktop",
            "/usr/bin/flatpak run org.chromium.Chromium",
        );

        assert!(profile_names(&flatpak, dir.path()).is_empty());
    }

    #[test]
    fn brave_vivaldi_and_native_chromium_list_their_native_profiles() {
        let dir = tempfile::TempDir::new().unwrap();
        let home = dir.path();
        local_state(home, ".config/BraveSoftware/Brave-Browser", "brave");
        local_state(home, ".config/vivaldi", "vivaldi");
        local_state(home, ".config/chromium", "chromium");

        for (id, exec, name) in [
            ("brave-browser.desktop", "/usr/bin/brave-browser-stable %U", "brave"),
            ("vivaldi-stable.desktop", "/usr/bin/vivaldi-stable %U", "vivaldi"),
            ("ungoogled-chromium.desktop", "/usr/bin/ungoogled-chromium %U", "chromium"),
        ] {
            let de = chromium_entry(id, exec);
            assert_eq!(profile_names(&de, home), [format!("Chromium - {name}")], "{id}");
        }
    }

    fn listed(desktop: &str, name: &str, args: Option<&str>) -> BrowserEntry {
        BrowserEntry {
            desktop_file: desktop.into(),
            display_name: name.into(),
            icon: String::new(),
            profile_args: args.map(Into::into),
            exec: desktop.into(),
            old_args: Vec::new(),
            default_profile: false,
            partial: false,
        }
    }

    fn found() -> Vec<BrowserEntry> {
        vec![listed("firefox.desktop", "Firefox", None), listed("brave.desktop", "Brave", None)]
    }

    fn with_customs(customs: &[(&str, &str)]) -> crate::config::Config {
        crate::config::Config {
            custom_browsers: customs
                .iter()
                .map(|(name, command)| crate::config::CustomBrowser {
                    name: (*name).into(),
                    command: (*command).into(),
                    args: None,
                })
                .collect(),
            ..crate::config::Config::default()
        }
    }

    fn reference(desktop: &str) -> crate::config::BrowserRef {
        crate::config::BrowserRef { desktop_file: desktop.into(), args: None }
    }

    fn names(entries: &[BrowserEntry]) -> Vec<&str> {
        entries.iter().map(|e| e.display_name.as_str()).collect()
    }

    #[test]
    fn a_custom_browser_takes_its_saved_place_in_the_order() {
        let mut config = with_customs(&[("Work", "/opt/w")]);
        config.browser_order = vec![reference("brave.desktop"), reference("custom:Work"), reference("firefox.desktop")];
        assert_eq!(names(&with_config(found(), &config)), ["Brave", "Work", "Firefox"]);
    }

    #[test]
    fn a_hidden_custom_browser_is_left_out_of_the_picker() {
        let mut config = with_customs(&[("Work", "/opt/w")]);
        config.browser_overrides = vec![crate::config::BrowserOverride {
            desktop_file: "custom:Work".into(),
            profile_args: None,
            display_name: None,
            hidden: true,
        }];
        assert_eq!(names(&with_config(found(), &config)), ["Firefox", "Brave"]);
    }

    #[test]
    fn a_custom_browser_with_no_saved_place_comes_after_the_found_ones() {
        let mut config = with_customs(&[("A", "/a"), ("B", "/b")]);
        config.browser_order = vec![reference("brave.desktop"), reference("firefox.desktop")];
        assert_eq!(names(&with_config(found(), &config)), ["Brave", "Firefox", "A", "B"]);
        config.browser_order.clear();
        assert_eq!(names(&with_config(found(), &config)), ["Firefox", "Brave", "A", "B"]);
    }

    #[test]
    fn a_saved_name_never_renames_a_custom_browser() {
        let mut config = with_customs(&[("Work", "/opt/w")]);
        config.browser_overrides = vec![crate::config::BrowserOverride {
            desktop_file: "custom:Work".into(),
            profile_args: None,
            display_name: Some("Renamed".into()),
            hidden: false,
        }];
        assert_eq!(names(&with_config(found(), &config)), ["Firefox", "Brave", "Work"]);
        assert_eq!(names(&with_names_and_custom(found(), &config)), ["Firefox", "Brave", "Work"]);
    }

    // -- every Chromium-family browser lists its own profiles --

    fn state(home: &std::path::Path, folder: &str, profiles: &[(&str, &str)], last_used: Option<&str>) {
        let dir = home.join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        let cache: serde_json::Map<String, serde_json::Value> = profiles
            .iter()
            .map(|(folder, name)| (folder.to_string(), serde_json::json!({ "name": name })))
            .collect();
        let mut profile = serde_json::json!({ "info_cache": cache });
        if let Some(last_used) = last_used {
            profile["last_used"] = last_used.into();
        }
        std::fs::write(dir.join("Local State"), serde_json::json!({ "profile": profile }).to_string())
            .unwrap();
    }

    fn expanded(de: &desktop::DesktopEntry, home: &std::path::Path) -> Vec<BrowserEntry> {
        let mut entries = Vec::new();
        expand_entry(de, &home.join(".config"), home, &mut entries);
        entries
    }

    /// The profile folder each entry opens, or "one entry" for a browser
    /// listed without profiles.
    fn opens(de: &desktop::DesktopEntry, home: &std::path::Path) -> Vec<String> {
        expanded(de, home)
            .into_iter()
            .map(|e| e.profile_args.unwrap_or_else(|| "one entry".into()))
            .collect()
    }

    fn dir_args(folder: &str) -> String {
        format!("--profile-directory={folder}")
    }

    #[test]
    fn each_channel_lists_the_profiles_in_its_own_folder() {
        for (id, own, stable) in [
            ("google-chrome-beta.desktop", "google-chrome-beta", "google-chrome"),
            ("google-chrome-unstable.desktop", "google-chrome-unstable", "google-chrome"),
            ("brave-browser-beta.desktop", "BraveSoftware/Brave-Browser-Beta", "BraveSoftware/Brave-Browser"),
            ("brave-browser-nightly.desktop", "BraveSoftware/Brave-Browser-Nightly", "BraveSoftware/Brave-Browser"),
            ("brave-origin.desktop", "BraveSoftware/Brave-Origin", "BraveSoftware/Brave-Browser"),
            ("brave-origin-dev.desktop", "BraveSoftware/Brave-Origin-Dev", "BraveSoftware/Brave-Origin"),
            ("vivaldi-snapshot.desktop", "vivaldi-snapshot", "vivaldi"),
            ("microsoft-edge-dev.desktop", "microsoft-edge-dev", "microsoft-edge"),
            ("opera-beta.desktop", "opera-beta", "opera"),
            ("opera-developer.desktop", "opera-developer", "opera"),
            ("yandex-browser-beta.desktop", "yandex-browser-beta", "yandex-browser"),
            ("helium.desktop", "net.imput.helium", "chromium"),
            ("thorium-browser.desktop", "thorium", "chromium"),
        ] {
            let dir = tempfile::TempDir::new().unwrap();
            let config = |folder: &str| format!(".config/{folder}");
            state(dir.path(), &config(stable), &[("Default", "A")], None);
            state(dir.path(), &config(own), &[("Profile 7", "C")], None);
            let de = chromium_entry(id, "/usr/bin/x %U");
            assert_eq!(opens(&de, dir.path()), [dir_args("'Profile 7'")], "{id}");
        }
    }

    #[test]
    fn the_edge_flatpak_lists_its_profiles() {
        let dir = tempfile::TempDir::new().unwrap();
        state(dir.path(), ".var/app/com.microsoft.Edge/config/microsoft-edge-beta", &[("Default", "A")], None);
        let de = chromium_entry(
            "com.microsoft.Edge.desktop",
            "/usr/bin/flatpak run --command=/app/bin/edge com.microsoft.Edge @@u %U @@",
        );
        assert_eq!(opens(&de, dir.path()), [dir_args("Default")]);
    }

    #[test]
    fn another_chromium_browser_is_found_by_the_name_of_its_folder() {
        let found = |folders: &[&str]| {
            let dir = tempfile::TempDir::new().unwrap();
            for folder in folders {
                state(dir.path(), &format!(".config/{folder}"), &[("Default", "A")], None);
            }
            opens(&chromium_entry("foobar-browser.desktop", "/opt/foobar %U"), dir.path())
        };
        assert_eq!(found(&["foobar-browser"]), [dir_args("Default")]);
        // two folders could be its own, so neither is taken
        assert_eq!(found(&["foobar-chrome", "net.foobar.app"]), ["one entry"]);
        // another program's folder, and one sharing only a common word
        assert_eq!(found(&["Code", "some-browser"]), ["one entry"]);
        // words shorter than three letters do not count
        assert!(!takes("xy-qz.desktop", "xy-qz %U", "qz"));
    }

    #[test]
    fn a_folder_the_table_names_is_not_taken_by_name() {
        let dir = tempfile::TempDir::new().unwrap();
        state(dir.path(), ".config/net.imput.helium", &[("Default", "A")], None);
        let de = chromium_entry("imput.desktop", "/opt/imput %U");
        assert_eq!(opens(&de, dir.path()), ["one entry"]);
    }

    #[test]
    fn the_exec_lines_user_data_dir_is_the_only_folder_read() {
        let dir = tempfile::TempDir::new().unwrap();
        let home = dir.path();
        state(home, ".config/chromium", &[("Default", "A")], None);
        state(home, "work data", &[("Profile 2", "W")], None);
        let full = home.join("work data").display().to_string();
        for line in [
            format!("/usr/bin/chromium \"--user-data-dir={full}\" %U"),
            format!("env \"CHROME_USER_DATA_DIR={full}\" /usr/bin/chromium %U"),
            format!("/usr/bin/flatpak run --command=chromium org.chromium.Chromium \"--user-data-dir={full}\" @@u %U @@"),
        ] {
            for id in ["chromium-work.desktop", "foo.desktop"] {
                let de = chromium_entry(id, &line);
                assert_eq!(opens(&de, home), [dir_args("'Profile 2'")], "{id} {line}");
            }
        }
        // the browser is given these as written, so Silo cannot tell which
        // folder it uses
        for flag in [
            "--user-data-dir=/nowhere",
            "--user-data-dir=relative",
            "\"--user-data-dir=~/work data\"",
            "\"--user-data-dir=$HOME/work data\"",
        ] {
            let de = chromium_entry("chromium-work.desktop", &format!("/usr/bin/chromium {flag} %U"));
            assert_eq!(opens(&de, home), ["one entry"], "{flag}");
        }
        // given twice, the last is the one the browser and env use
        for line in [
            format!("/usr/bin/chromium --user-data-dir=/nowhere \"--user-data-dir={full}\" %U"),
            format!("env CHROME_USER_DATA_DIR=/nowhere \"CHROME_USER_DATA_DIR={full}\" /usr/bin/chromium %U"),
        ] {
            let de = chromium_entry("chromium-work.desktop", &line);
            assert_eq!(opens(&de, home), [dir_args("'Profile 2'")], "{line}");
        }
        // Chromium reads a value only after =, so this uses its own folder
        let spaced = format!("/usr/bin/chromium --user-data-dir \"{full}\" %U");
        let de = chromium_entry("chromium-work.desktop", &spaced);
        assert_eq!(opens(&de, home), [dir_args("Default")]);
    }

    #[test]
    fn a_folder_with_the_browsers_whole_name_wins_over_one_sharing_a_word() {
        let dir = tempfile::TempDir::new().unwrap();
        state(dir.path(), ".config/Foobar-Browser", &[("Default", "A")], None);
        state(dir.path(), ".config/foobar-notes", &[("Profile 1", "N")], None);
        let de = chromium_entry("foobar-browser.desktop", "/opt/fb %U");
        assert_eq!(opens(&de, dir.path()), [dir_args("Default")]);
    }

    #[test]
    fn a_program_given_by_name_is_followed_to_what_it_links_to() {
        let dir = tempfile::TempDir::new().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        let target = dir.path().join("quuxly-browser");
        std::fs::write(&target, "").unwrap();
        std::os::unix::fs::symlink(&target, bin.join("abc")).unwrap();
        state(dir.path(), ".config/quuxly", &[("Default", "A")], None);

        let found = folder_named_after("x.desktop", "abc %U", &[dir.path().join(".config")], &[bin]);

        assert_eq!(found, Some(dir.path().join(".config/quuxly")));
    }

    #[test]
    fn the_profile_a_plain_start_opens_is_the_default() {
        let default_of = |profiles: &[(&str, &str)], last_used: Option<&str>| {
            let dir = tempfile::TempDir::new().unwrap();
            state(dir.path(), ".config/chromium", profiles, last_used);
            expanded(&chromium_entry("chromium.desktop", "chromium %U"), dir.path())
                .into_iter()
                .filter(|e| e.default_profile)
                .map(|e| e.display_name)
                .collect::<Vec<_>>()
        };
        let numbered = [("Profile 1", "One"), ("Profile 2", "Two")];
        let mixed = [("Default", "Me"), ("Profile 1", "One")];
        assert_eq!(default_of(&numbered, Some("Profile 2")), ["Chromium - Two"]);
        assert_eq!(default_of(&mixed, Some("Profile 1")), ["Chromium - One"]);
        assert_eq!(default_of(&mixed, None), ["Chromium - Me"]);
        assert_eq!(default_of(&mixed, Some("")), ["Chromium - Me"]);
        assert_eq!(default_of(&mixed, Some("System Profile")), ["Chromium - Me"]);
    }

    #[test]
    fn with_no_last_used_and_no_default_folder_the_first_profile_is_the_default() {
        let dir = tempfile::TempDir::new().unwrap();
        state(dir.path(), ".config/chromium", &[("Profile 1", "One"), ("Profile 2", "Two")], None);
        let defaults: Vec<String> = expanded(&chromium_entry("chromium.desktop", "chromium %U"), dir.path())
            .into_iter()
            .filter(|e| e.default_profile)
            .map(|e| e.display_name)
            .collect();
        assert_eq!(defaults, ["Chromium - One"]);
    }

    #[test]
    fn a_launcher_that_names_its_profile_opens_that_one_by_default() {
        let dir = tempfile::TempDir::new().unwrap();
        let home = dir.path();
        let profiles = [("Default", "A"), ("Profile 1", "One"), ("Work", "W")];
        state(home, ".config/chromium", &profiles, Some("Default"));
        let default_of = |exec: &str| {
            expanded(&chromium_entry("chromium.desktop", exec), home)
                .into_iter()
                .filter(|e| e.default_profile)
                .map(|e| e.display_name)
                .collect::<Vec<_>>()
        };
        assert_eq!(default_of("chromium --profile-directory=Work %U"), ["Chromium - W"]);
        // the last one given counts, as it does to Chromium
        let twice = "chromium --profile-directory=Work \"--profile-directory=Profile 1\" %U";
        assert_eq!(default_of(twice), ["Chromium - One"]);
        // pinned to a folder that is not there yet
        assert_eq!(default_of("chromium --profile-directory=New %U"), ["Chromium - A"]);

        let de = chromium_entry("chromium.desktop", "chromium --profile-directory=Work %U");
        let rows = expanded(&de, home);
        assert_eq!(rows.len(), 3, "every profile is still listed");
        // a row's own flag comes after the launcher's, so it is the one that counts
        let row = rows.iter().find(|e| e.display_name == "Chromium - One").unwrap();
        let words = crate::launcher::words(row, Some("https://x.org/")).unwrap();
        let at = |flag: &str| words.iter().position(|w| w == flag).unwrap();
        assert!(at("--profile-directory=Work") < at("--profile-directory=Profile 1"), "{words:?}");
        // and a setting saved for that row still finds it
        assert!(row.answers_to("chromium.desktop", Some("--profile-directory='Profile 1'")));
    }

    #[test]
    fn settings_for_a_browser_newly_listed_by_profile_follow_it() {
        use crate::config::{BrowserOverride, Config, Rule};
        let dir = tempfile::TempDir::new().unwrap();
        state(
            dir.path(),
            ".config/net.imput.helium",
            &[("Default", "Me"), ("Profile 1", "Work")],
            Some("Profile 1"),
        );
        let saved = BrowserRef { desktop_file: "helium.desktop".into(), args: None };
        let mut config = Config {
            rules: vec![Rule { pattern: "example.org".into(), browser: Some(saved.clone()) }],
            fallback_browser: Some(saved.clone()),
            browser_order: vec![saved.clone()],
            browser_overrides: vec![BrowserOverride {
                desktop_file: "helium.desktop".into(),
                profile_args: None,
                display_name: None,
                hidden: true,
            }],
            ..Config::default()
        };
        let entries = expanded(&chromium_entry("helium.desktop", "/opt/helium %U"), dir.path());

        crate::migrate::migrate(&mut config, &entries);

        let work = Some("--profile-directory='Profile 1'".to_string());
        assert_eq!(config.rules[0].browser.as_ref().unwrap().args, work);
        assert_eq!(config.fallback_browser.unwrap().args, work);
        assert_eq!(config.browser_order.len(), 2);
        assert_eq!(config.browser_overrides.len(), 2);
        assert!(config.browser_overrides.iter().all(|o| o.hidden));
    }

    #[test]
    fn another_channels_folder_is_not_taken_for_a_builds_own() {
        for (id, exec, folder) in [
            ("wavebox-beta.desktop", "wavebox-beta %U", ".config/wavebox"),
            ("wavebox.desktop", "wavebox %U", ".config/wavebox-beta"),
            ("foo-nightly.desktop", "foo-nightly %U", ".config/bar-nightly"),
        ] {
            let dir = tempfile::TempDir::new().unwrap();
            state(dir.path(), folder, &[("Default", "A")], None);

            let found = folder_named_after(id, exec, &[dir.path().join(".config")], &[]);

            assert_eq!(found, None, "{id} beside {folder}");
        }
    }

    /// Whether `id` running `exec` takes `folder`, the only one with profiles.
    fn takes(id: &str, exec: &str, folder: &str) -> bool {
        let dir = tempfile::TempDir::new().unwrap();
        state(dir.path(), &format!(".config/{folder}"), &[("Default", "A")], None);
        folder_named_after(id, exec, &[dir.path().join(".config")], &[]).is_some()
    }

    #[test]
    fn one_shared_word_does_not_make_another_browsers_folder() {
        assert!(!takes("acme-surfer.desktop", "surfer %U", "acme-mail"));
        assert!(!takes("acme.desktop", "acme %U", "acme-mail"));
        assert!(takes("com.acme.Surfer.desktop", "surf %U", "acme-surfer"));
        assert!(takes("x.desktop", "/o/Acme-Surfer-2.1-linux-amd64.AppImage %U", "acme-surfer"));
    }

    #[test]
    fn a_folder_is_taken_when_all_its_words_are_the_browsers() {
        let appimage = "/a/Acme-Surfer-130.0.6723.58-x86_64.AppImage %U";
        assert!(takes("x.desktop", appimage, "acme-surfer"));
        assert!(takes("flashpeak-slimjet.desktop", "flashpeak-slimjet %U", "slimjet"));
        assert!(!takes("acme-web.desktop", "acme-web %U", "acme-pdf"));
        // a program named by its app ID has one all the same
        assert!(takes("dev.acme.Surfer.desktop", "/usr/bin/dev.acme.Surfer %U", "surfer"));
        // the start of another program's file name is no domain ending
        assert!(!takes("x.desktop", "/a/Acme.Mail.AppImage %U", "mail-two"));
        assert!(takes("x.desktop", "/a/Acme.Mail.AppImage %U", "acme-mail"));
    }

    #[test]
    fn a_browser_with_folders_of_its_own_needs_no_matching_channel() {
        let dir = tempfile::TempDir::new().unwrap();
        state(dir.path(), ".var/app/org.acme.Surfer.Beta/config/surfer", &[("Default", "A")], None);
        let exec = "/usr/bin/flatpak run --command=surfer org.acme.Surfer.Beta @@u %U @@";
        let de = chromium_entry("org.acme.Surfer.Beta.desktop", exec);
        assert_eq!(opens(&de, dir.path()), [dir_args("Default")]);
        // by another desktop file, the whole app ID still names it
        let other = tempfile::TempDir::new().unwrap();
        state(other.path(), ".var/app/com.acme.Surfer/config/acme-surfer", &[("Default", "A")], None);
        let de = chromium_entry("surfer-work.desktop", "/var/lib/flatpak/exports/bin/com.acme.Surfer %U");
        assert_eq!(opens(&de, other.path()), [dir_args("Default")]);
    }

    #[test]
    fn a_folder_of_the_whole_name_is_of_the_browsers_channel() {
        assert!(!takes("foo-beta.desktop", "foo %U", "foo"));
        assert!(takes("foo-beta.desktop", "foo %U", "foo-beta"));
        assert!(takes("foo.desktop", "foo %U", "foo"));
    }

    #[test]
    fn each_build_of_an_unlisted_browser_finds_its_own_folder() {
        let dir = tempfile::TempDir::new().unwrap();
        state(dir.path(), ".config/wavebox", &[("Default", "A")], None);
        state(dir.path(), ".config/wavebox-beta", &[("Default", "B")], None);
        for name in ["wavebox", "wavebox-beta"] {
            let found = folder_named_after(
                &format!("{name}.desktop"),
                &format!("{name} %U"),
                &[dir.path().join(".config")],
                &[],
            );
            assert_eq!(found, Some(dir.path().join(".config").join(name)));
        }
    }

    const BRAVE_NATIVE: &str = ".config/BraveSoftware/Brave-Browser";

    #[test]
    fn a_snap_lists_only_the_profiles_inside_it() {
        let dir = tempfile::TempDir::new().unwrap();
        state(dir.path(), BRAVE_NATIVE, &[("Default", "A"), ("Profile 1", "B")], None);
        state(dir.path(), "snap/brave/current/.config/BraveSoftware/Brave-Browser", &[("Profile 2", "C")], None);
        let de = chromium_entry("brave_brave.desktop", "/snap/bin/brave %U");

        assert_eq!(opens(&de, dir.path()), [dir_args("'Profile 2'")]);
    }

    #[test]
    fn a_snap_never_lists_the_native_installs_profiles() {
        let dir = tempfile::TempDir::new().unwrap();
        state(dir.path(), BRAVE_NATIVE, &[("Default", "A"), ("Profile 1", "B")], None);
        let de = chromium_entry("brave_brave.desktop", "/snap/bin/brave %U");

        assert_eq!(opens(&de, dir.path()), ["one entry"]);
    }

    #[test]
    fn a_snap_of_any_name_uses_its_own_home() {
        for (id, exec, folder) in [
            (
                "vivaldi_vivaldi-stable.desktop",
                "/snap/bin/vivaldi.vivaldi-stable --class=Vivaldi-snap %U",
                "snap/vivaldi/current/.config/vivaldi",
            ),
            (
                "opera-developer_opera-developer.desktop",
                "/snap/bin/opera-developer %U",
                "snap/opera-developer/current/.config/opera-developer",
            ),
            (
                "opera-gx_opera-gx.desktop",
                "/var/lib/snapd/snap/bin/opera-gx %U",
                "snap/opera-gx/current/.config/opera-gx",
            ),
            (
                "chromium_chromium.desktop",
                "/snap/bin/chromium %U",
                "snap/chromium/common/chromium",
            ),
        ] {
            let dir = tempfile::TempDir::new().unwrap();
            state(dir.path(), folder, &[("Default", "A")], None);

            assert_eq!(opens(&chromium_entry(id, exec), dir.path()), [dir_args("Default")], "{id}");
        }
    }

    #[test]
    fn the_start_of_an_app_id_is_not_a_release_channel() {
        let dir = tempfile::TempDir::new().unwrap();
        state(dir.path(), ".var/app/dev.acme.Surfer/config/surfer", &[("Default", "A")], None);
        let de = chromium_entry(
            "dev.acme.Surfer.desktop",
            "/usr/bin/flatpak run --command=surfer dev.acme.Surfer @@u %U @@",
        );

        assert_eq!(opens(&de, dir.path()), [dir_args("Default")]);
    }

    #[test]
    fn a_flatpak_is_named_by_its_command_and_the_end_of_its_app_id() {
        let dir = tempfile::TempDir::new().unwrap();
        state(dir.path(), ".var/app/dev.acme.Surfer/config/surfer", &[("Default", "A")], None);
        for run in ["--command=surfer dev.acme.Surfer", "--command surfer dev.acme.Surfer", "dev.acme.Surfer"] {
            let exec = format!("/usr/bin/flatpak run {run} @@u %U @@");
            let de = chromium_entry("dev.acme.Surfer.desktop", &exec);
            assert_eq!(opens(&de, dir.path()), [dir_args("Default")], "{run}");
        }
    }

    #[test]
    fn a_snaps_two_folders_are_matched_as_one_list() {
        let dir = tempfile::TempDir::new().unwrap();
        state(dir.path(), "snap/quux/common/quux-helper", &[("Default", "A")], None);
        state(dir.path(), "snap/quux/current/.config/quux", &[("Profile 1", "B")], None);
        let de = chromium_entry("quux_quux.desktop", "/snap/bin/quux %U");

        assert_eq!(opens(&de, dir.path()), [dir_args("'Profile 1'")]);
    }
}
