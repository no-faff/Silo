use crate::config::Config;
use crate::browser::{self, BrowserEntry};
use crate::{desktop, launcher, register};
use std::path::{Path, PathBuf};

const SILO: &str = "com.nofaff.Silo.desktop";

/// The folders, under the home folder, that install.sh writes the extension's
/// helper manifest to. A test holds install.sh to this list.
pub const HELPER_MANIFEST_DIRS: &[&str] = &[".mozilla/native-messaging-hosts"];

const HELPER_MANIFEST: &str = "com.nofaff.silo.json";

/// Where install.sh puts the helper, under the home folder.
const HELPER_DIR: &str = ".local/lib/silo";

/// What uninstalling will do about the default browser.
#[derive(Debug, Clone, PartialEq)]
pub enum Choice {
    /// Silo is not the default, which is left as it is.
    NotSilo,
    /// The browser that was the default before Silo.
    Restore { id: String, name: String },
    /// The browser that was the default before Silo has gone.
    Replace { id: String, name: String, gone: String },
    /// No earlier default was recorded.
    Chosen { id: String, name: String },
    /// The only other browsers were added by hand in Silo, and none of those
    /// can be made the default.
    OnlyCustom,
    /// No other browser is installed.
    NoBrowser,
}

/// What happened to the default browser.
#[derive(Debug, Clone, PartialEq)]
pub enum DefaultBrowser {
    NotSilo,
    Restored { name: String },
    Replaced { gone: String, name: String },
    Chosen { name: String },
    OnlyCustom,
    NoBrowser,
    /// `no_tool` says that xdg-settings, which changes it, is not installed.
    Failed { name: String, no_tool: bool },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProgramLeft {
    pub path: PathBuf,
    pub by_package: bool,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub default: DefaultBrowser,
    pub program: Result<(), ProgramLeft>,
    /// The mimeapps.list files that name Silo and could not be changed.
    pub lists: Vec<register::ListLeft>,
    /// The other files and folders of Silo's that could not be removed.
    pub files: Vec<register::FileLeft>,
}

/// `current` is the default browser now, or None when it could not be asked.
/// `restorable` names the recorded browser if it can be made the default again,
/// `installed` names a browser that can replace it, `any_name` any desktop
/// file, and `others` is the browsers to choose among, the best first.
/// `custom_here` says whether a browser added by hand can still be started.
pub fn choose(
    current: Option<&str>,
    recorded: Option<&str>,
    restorable: impl Fn(&str) -> Option<String>,
    installed: impl Fn(&str) -> Option<String>,
    any_name: impl Fn(&str) -> Option<String>,
    others: &[String],
    custom_here: bool,
) -> Choice {
    if current.is_some_and(|current| current != SILO) {
        return Choice::NotSilo;
    }
    let usable = |id: &str| if id == SILO { None } else { installed(id) };
    let recorded = recorded.filter(|id| *id != SILO);
    if let Some(id) = recorded
        && let Some(name) = restorable(id)
    {
        return Choice::Restore { id: id.to_string(), name };
    }
    let Some((id, name)) = others.iter().find_map(|id| Some((id.clone(), usable(id)?))) else {
        return if custom_here { Choice::OnlyCustom } else { Choice::NoBrowser };
    };
    match recorded {
        Some(gone) => Choice::Replace {
            id,
            name,
            gone: any_name(gone)
                .unwrap_or_else(|| gone.strip_suffix(".desktop").unwrap_or(gone).to_string()),
        },
        None => Choice::Chosen { id, name },
    }
}

/// Whether the browser that was the default before Silo can be made it again.
fn restorable(entry: &desktop::DesktopEntry, path: &[PathBuf]) -> bool {
    // one that is only left off the app menu (NoDisplay) still opens links
    !entry.hidden && !launcher::program_is_missing(&entry.exec, path)
}

/// The choice for this machine as it is now.
/// `found` is the browsers detected on it.
pub fn choice(config: &Config, current: Option<&str>, found: Vec<BrowserEntry>) -> Choice {
    let path = launcher::path_folders();
    let listed: std::collections::HashSet<String> =
        found.iter().map(|b| b.desktop_file.clone()).collect();
    let installed = |id: &str| {
        desktop::find_by_id(id)
            .filter(|e| listed.contains(id) && !launcher::program_is_missing(&e.exec, &path))
            .map(|e| e.name)
    };
    let restored = |id: &str| {
        desktop::find_by_id(id).filter(|e| restorable(e, &path)).map(|e| e.name)
    };
    let any_name = |id: &str| desktop::find_by_id(id).map(|e| e.name);
    // The browser the person chose for links no rule matches, then the ones
    // they have not hidden, then the hidden ones, so that links have somewhere
    // to open when all are hidden. Each list is in the person's saved order.
    // Of the browsers not in that order, those on the app menu come first
    let place = |e: &BrowserEntry| {
        let on_menu = desktop::find_by_id(&e.desktop_file).is_some_and(|d| d.is_browser());
        (e.order_in(&config.browser_order), !on_menu)
    };
    let mut others: Vec<String> = Vec::new();
    others.extend(config.fallback_browser.iter().map(|b| b.desktop_file.clone()));
    let not_hidden = browser::with_config(found.clone(), config);
    for mut list in [not_hidden, found] {
        list.sort_by_cached_key(place);
        others.extend(list.into_iter().map(|b| b.desktop_file));
    }
    let custom_here = config
        .custom_browsers
        .iter()
        .any(|b| {
            !b.command.trim().is_empty()
                && launcher::check(&b.command, None).is_ok()
                && !launcher::program_is_missing(&b.command, &path)
        });
    let recorded = config.previous_default_browser.as_deref();
    choose(current, recorded, restored, installed, any_name, &others, custom_here)
}

/// The Uninstall page's description.
pub fn page_description(choice: &Choice) -> String {
    let start = "This removes Silo from your system";
    match choice {
        Choice::NotSilo => format!("{start}."),
        Choice::Restore { name, .. } => format!("{start} and makes {name} your default browser again."),
        Choice::Replace { name, gone, .. } => format!(
            "{start}. {gone}, your default browser before Silo, is no longer installed, so {name} will become your default browser."
        ),
        Choice::Chosen { name, .. } => format!("{start} and makes {name} your default browser."),
        Choice::OnlyCustom => format!(
            "{start}. Silo can't make a browser you added by hand your default, and it found no other, so you will need to set a default browser yourself."
        ),
        Choice::NoBrowser => format!(
            "{start}. No other browser is installed, so links will not open until you install one."
        ),
    }
}

/// What the Welcome page says, before Silo is the default browser, about the
/// browser that is the default now. Uninstalling restores it only when Silo is
/// still the default then, and only while it is installed.
pub fn welcome_promise(name: &str) -> String {
    format!(
        "You need to do this to allow Silo to work. If Silo is still your default browser when you uninstall it, {name} becomes your default browser again, as long as it is still installed."
    )
}

/// The subtitle of the Uninstall row.
pub fn row_subtitle(choice: &Choice) -> String {
    match choice {
        Choice::Restore { name, .. } => format!("Remove Silo and make {name} your default browser again"),
        Choice::Replace { name, .. } | Choice::Chosen { name, .. } => {
            format!("Remove Silo and make {name} your default browser")
        }
        Choice::NotSilo | Choice::OnlyCustom | Choice::NoBrowser => "Remove Silo from your system".to_string(),
    }
}

/// What the confirmation says before Silo is uninstalled.
pub fn confirm_body(choice: &Choice) -> String {
    let start = "This will remove Silo, its settings and rules, and the helper its browser extension uses.";
    let about_default = match choice {
        Choice::NotSilo => return start.to_string(),
        Choice::Restore { name, .. } => format!("{name} will be your default browser again."),
        Choice::Chosen { name, .. } => format!("{name} will become your default browser."),
        // the second sentence of the page
        Choice::Replace { .. } | Choice::OnlyCustom | Choice::NoBrowser => page_description(choice)
            .strip_prefix("This removes Silo from your system. ")
            .unwrap_or_default()
            .to_string(),
    };
    format!("{start} {about_default}")
}

/// What became of the default, given how setting it went and what the default
/// reads as afterwards.
fn outcome(choice: Choice, set: bool, now: Option<&str>) -> DefaultBrowser {
    let (id, name, done) = match choice {
        Choice::NotSilo => return DefaultBrowser::NotSilo,
        Choice::OnlyCustom => return DefaultBrowser::OnlyCustom,
        Choice::NoBrowser => return DefaultBrowser::NoBrowser,
        Choice::Restore { id, name } => {
            (id, name.clone(), DefaultBrowser::Restored { name })
        }
        Choice::Replace { id, name, gone } => {
            (id, name.clone(), DefaultBrowser::Replaced { gone, name })
        }
        Choice::Chosen { id, name } => (id, name.clone(), DefaultBrowser::Chosen { name }),
    };
    if set && now == Some(id.as_str()) { done } else { DefaultBrowser::Failed { name, no_tool: false } }
}

/// Makes `id` the default browser, and says whether xdg-settings did. What it
/// says when it can't is its own, and is not passed on.
fn set_default(id: &str) -> bool {
    let mut command = register::xdg_settings(30);
    command.args(["set", "default-web-browser", id]);
    register::answer_of(command).is_some_and(|output| output.status.success())
}

fn change_default(config: &Config, found: Vec<BrowserEntry>) -> DefaultBrowser {
    let current = register::default_to_replace();
    let choice = choice(config, current.as_deref(), found);
    let id = match &choice {
        Choice::NotSilo => return DefaultBrowser::NotSilo,
        Choice::OnlyCustom => return DefaultBrowser::OnlyCustom,
        Choice::NoBrowser => return DefaultBrowser::NoBrowser,
        Choice::Restore { id, .. } | Choice::Replace { id, .. } | Choice::Chosen { id, .. } => id.clone(),
    };
    // With no answer, Silo may or may not be the default: nothing is changed
    if current.is_none() {
        let (Choice::Restore { name, .. } | Choice::Replace { name, .. } | Choice::Chosen { name, .. }) = choice
        else {
            return DefaultBrowser::NotSilo;
        };
        let no_tool = launcher::find_on_path("xdg-settings", &launcher::path_folders()).is_none();
        return DefaultBrowser::Failed { name, no_tool };
    }
    let set = set_default(&id);
    let now = register::ask_default_browser();
    outcome(choice, set, now.as_deref())
}

/// Removes the extension's helper and the manifests that start it. A manifest
/// that starts something else is kept.
fn remove_helper(home: &Path) -> Vec<register::FileLeft> {
    let mut left = Vec::new();
    let helper = home.join(HELPER_DIR);
    for folder in HELPER_MANIFEST_DIRS {
        let manifest = home.join(folder).join(HELPER_MANIFEST);
        let ours = std::fs::read_to_string(&manifest)
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|json| json.get("path")?.as_str().map(PathBuf::from))
            .is_some_and(|program| program.starts_with(&helper));
        if ours {
            left.extend(register::remove_file(&manifest));
        }
    }
    left.extend(register::remove_folder(&helper));
    left
}

fn remove_config() -> Vec<register::FileLeft> {
    let file = crate::config::config_path();
    let left: Vec<_> = [file.clone(), file.with_extension("json.tmp")]
        .iter()
        .filter_map(|path| register::remove_file(path))
        .collect();
    if let Some(folder) = file.parent() {
        // only when nothing else is in it
        let _ = std::fs::remove_dir(folder);
    }
    left
}

/// Whether the program was installed by a package. `claimed` is what rpm and
/// dpkg say, or None when neither answers.
fn by_package(program: &Path, claimed: Option<bool>) -> bool {
    claimed.unwrap_or_else(|| program.starts_with("/usr") && !program.starts_with("/usr/local"))
}

const PACKAGE_TOOLS: [(&str, &str); 2] = [("rpm", "-qf"), ("dpkg", "-S")];

fn claimed_by_package(program: &Path, tools: &[(&str, &str)], seconds: u32) -> Option<bool> {
    let mut asked = None;
    let mut ran_out_of_time = false;
    for (tool, flag) in tools {
        let mut command = register::limited(seconds, tool);
        command.arg(flag).arg(program);
        let Some(output) = register::answer_of(command) else {
            continue;
        };
        // 1 is the tool saying no package has it. Other codes, a time limit
        // or a tool that is not there among them, are no answer
        match output.status.code() {
            Some(0) => return Some(true),
            Some(1) => asked = Some(false),
            // the codes `timeout` gives when it stops or kills the tool
            Some(124 | 137) | None => ran_out_of_time = true,
            _ => {}
        }
    }
    if ran_out_of_time { None } else { asked }
}

fn remove_program() -> Result<(), ProgramLeft> {
    let Ok(path) = register::current_program() else {
        return Ok(());
    };
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => {
            let reason = register::plain_reason(&e);
            let by_package = by_package(&path, claimed_by_package(&path, &PACKAGE_TOOLS, 10));
            Err(ProgramLeft { path, by_package, reason })
        }
    }
}

/// Whether Silo's desktop entry stays once the rest has been removed.
fn keeps_entry(default: &DefaultBrowser, kept_config: bool, removed: bool) -> bool {
    // custom browsers are known only from the settings
    let opens_links = match default {
        DefaultBrowser::Failed { .. } => true,
        DefaultBrowser::OnlyCustom => kept_config,
        _ => false,
    };
    !removed && opens_links
}

/// Removes `~/.local/bin/silo` where it is a link that no longer leads
/// anywhere, as it is once the program it led to has been removed.
fn remove_dead_link(home: &Path) {
    let link = home.join(".local/bin/silo");
    let is_link = link.symlink_metadata().is_ok_and(|m| m.is_symlink());
    if is_link && matches!(link.try_exists(), Ok(false)) {
        let _ = std::fs::remove_file(&link);
    }
}

/// Uninstalls Silo, going on past whatever fails, and says what happened.
pub fn uninstall(keep_config: bool) -> Report {
    // settings saved by an earlier version are brought up to date first, as
    // their order and hidden browsers may name profiles the old way
    let (config, found) =
        crate::migrate::load_and_detect(&crate::config::config_path(), browser::discover);
    let default = change_default(&config, found);
    let mut files = Vec::new();
    if let Some(home) = dirs::home_dir() {
        files.extend(remove_helper(&home));
    }
    if !keep_config {
        files.extend(remove_config());
    }
    let program = remove_program();
    if let Some(home) = dirs::home_dir() {
        remove_dead_link(&home);
    }
    // While Silo may still be the default and its program is still there, the
    // entry stays, so that links go on opening
    let (entries, lists) = if keeps_entry(&default, keep_config, program.is_ok()) {
        (Vec::new(), Vec::new())
    } else {
        register::remove_registration()
    };
    files.splice(0..0, entries);
    Report { default, program, lists, files }
}

impl Report {
    /// The first line: whether Silo has gone or only its settings. None when
    /// neither is so.
    pub fn heading(&self, kept_config: bool) -> Option<&'static str> {
        match (&self.program, kept_config) {
            (Ok(()), _) => Some("Silo has been uninstalled"),
            (Err(_), false) => Some("Silo's settings have been removed"),
            (Err(_), true) => None,
        }
    }

    /// What happened, a line for each thing the person needs to know.
    pub fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        match &self.default {
            DefaultBrowser::NotSilo => {}
            DefaultBrowser::Restored { name } => {
                lines.push(format!("{name} is your default browser again."));
            }
            DefaultBrowser::Replaced { gone, name } => lines.push(format!(
                "{gone} is no longer installed, so {name} is now your default browser."
            )),
            DefaultBrowser::Chosen { name } => {
                lines.push(format!("{name} is now your default browser."));
            }
            DefaultBrowser::OnlyCustom => lines.push(
                "Silo could not make a browser you added by hand your default, and found no other, so you will need to set a default browser yourself."
                    .to_string(),
            ),
            DefaultBrowser::NoBrowser => lines.push(
                "No other browser is installed, so links will not open until you install one and make it your default browser."
                    .to_string(),
            ),
            DefaultBrowser::Failed { no_tool, .. } => {
                let mut line = if *no_tool {
                    "Silo could not change your default browser, as xdg-settings isn't installed.".to_string()
                } else {
                    "Silo could not change your default browser.".to_string()
                };
                // a list's line says what to do in its place
                if self.lists.is_empty() {
                    line.push_str(" Choose one in your system's settings.");
                }
                lines.push(line);
            }
        }
        let unchanged = "which can't be written, so it may still name Silo as your default browser. Take Silo out of that file, or out of whatever writes it.";
        for list in &self.lists {
            let path = list.path.display();
            lines.push(match &list.target {
                Some(target) => {
                    format!("Silo could not change {path}, a link to {}, {unchanged}", target.display())
                }
                None => format!("Silo could not change {path}, {unchanged}"),
            });
        }
        if let Err(left) = &self.program {
            let path = left.path.display();
            lines.push(if left.by_package {
                format!("Silo's program, {path}, was installed by your package manager. Remove the silo package with your package manager to finish.")
            } else {
                format!("Silo's program, {path}, could not be removed: {}.", left.reason)
            });
        }
        for left in &self.files {
            lines.push(format!("{} could not be removed: {}.", left.path.display(), left.reason));
        }
        lines
    }

    /// Whether something is left for the person to do.
    pub fn failed(&self) -> bool {
        self.program.is_err()
            || !self.lists.is_empty()
            || !self.files.is_empty()
            || matches!(self.default, DefaultBrowser::Failed { .. } | DefaultBrowser::OnlyCustom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(current: Option<&str>, recorded: Option<&str>, here: &[(&str, &str)], others: &[&str]) -> Choice {
        let installed = |id: &str| here.iter().find(|(i, _)| *i == id).map(|(_, n)| n.to_string());
        let any = |id: &str| (id == "old.desktop").then(|| "Old".to_string());
        let others: Vec<String> = others.iter().map(|s| s.to_string()).collect();
        choose(current, recorded, installed, installed, any, &others, false)
    }

    const HERE: &[(&str, &str)] = &[("aaa.desktop", "AAA"), ("bbb.desktop", "BBB"), (SILO, "Silo")];

    #[test]
    fn the_recorded_browser_is_restored() {
        let choice = pick(Some(SILO), Some("aaa.desktop"), HERE, &["bbb.desktop"]);
        assert_eq!(choice, Choice::Restore { id: "aaa.desktop".into(), name: "AAA".into() });
    }

    #[test]
    fn a_recorded_browser_that_has_gone_is_replaced() {
        let choice = pick(Some(SILO), Some("old.desktop"), HERE, &[SILO, "missing.desktop", "bbb.desktop"]);
        assert_eq!(
            choice,
            Choice::Replace { id: "bbb.desktop".into(), name: "BBB".into(), gone: "Old".into() }
        );
    }

    #[test]
    fn a_gone_browser_with_no_desktop_file_is_named_after_its_id() {
        let choice = pick(Some(SILO), Some("zen.desktop"), HERE, &["aaa.desktop"]);
        assert_eq!(
            choice,
            Choice::Replace { id: "aaa.desktop".into(), name: "AAA".into(), gone: "zen".into() }
        );
    }

    #[test]
    fn with_nothing_recorded_the_first_other_browser_is_chosen() {
        let choice = pick(Some(SILO), None, HERE, &["bbb.desktop", "aaa.desktop"]);
        assert_eq!(choice, Choice::Chosen { id: "bbb.desktop".into(), name: "BBB".into() });
    }

    #[test]
    fn with_no_other_browser_none_is_chosen() {
        assert_eq!(pick(Some(SILO), Some("old.desktop"), &[], &[]), Choice::NoBrowser);
        assert_eq!(pick(Some(SILO), None, HERE, &[SILO]), Choice::NoBrowser);
    }

    #[test]
    fn a_custom_browser_is_not_counted_as_no_browser() {
        let with = |command: &str| {
            let mut config = Config::default();
            config.custom_browsers.push(crate::config::CustomBrowser {
                name: "Mine".into(),
                command: command.into(),
                args: None,
            });
            choice(&config, Some(SILO), Vec::new())
        };
        assert_eq!(with("/bin/sh"), Choice::OnlyCustom);
        assert_eq!(with("/nowhere/browser"), Choice::NoBrowser, "its program has gone");
        assert_eq!(with("\"/bin/sh"), Choice::NoBrowser, "an unclosed quote");
        assert_eq!(with("  "), Choice::NoBrowser, "no command");
    }

    #[test]
    fn with_only_custom_browsers_each_place_says_so() {
        assert_eq!(
            page_description(&Choice::OnlyCustom),
            "This removes Silo from your system. Silo can't make a browser you added by hand your default, and it found no other, so you will need to set a default browser yourself."
        );
        assert_eq!(row_subtitle(&Choice::OnlyCustom), "Remove Silo from your system");
        assert_eq!(
            confirm_body(&Choice::OnlyCustom),
            "This will remove Silo, its settings and rules, and the helper its browser extension uses. Silo can't make a browser you added by hand your default, and it found no other, so you will need to set a default browser yourself."
        );
        let done = report(outcome(Choice::OnlyCustom, true, Some(SILO)), None);
        assert_eq!(
            done.lines(),
            ["Silo could not make a browser you added by hand your default, and found no other, so you will need to set a default browser yourself."]
        );
        assert!(done.failed(), "a default is left to choose");
    }

    fn hanging_tool(folder: &Path) -> String {
        use std::os::unix::fs::PermissionsExt;
        let tool = folder.join("hangs");
        std::fs::write(&tool, "#!/bin/sh\nsleep 6\n").unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        tool.display().to_string()
    }

    #[test]
    fn a_package_tool_that_does_not_answer_is_given_up_on() {
        let folder = tempfile::tempdir().unwrap();
        let tool = hanging_tool(folder.path());
        let started = std::time::Instant::now();
        assert_eq!(claimed_by_package(Path::new("/bin/sh"), &[(&tool, "-qf")], 1), None);
        assert!(started.elapsed().as_secs() < 4, "waited for the tool");
    }

    #[test]
    fn a_tool_that_ran_out_of_time_is_not_outvoted() {
        let folder = tempfile::tempdir().unwrap();
        let hangs = hanging_tool(folder.path());
        let no = folder.path().join("no");
        std::fs::write(&no, "#!/bin/sh\nexit 1\n").unwrap();
        std::fs::set_permissions(&no, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let tools = [(hangs.as_str(), "-qf"), (no.to_str().unwrap(), "-S")];
        assert_eq!(claimed_by_package(Path::new("/bin/sh"), &tools, 1), None);
    }

    #[test]
    fn only_a_package_tool_that_answers_counts() {
        let ask = |tool: &str| claimed_by_package(Path::new("/bin/sh"), &[(tool, "-c")], 5);
        assert_eq!(ask("/nowhere/rpm"), None, "not there to ask");
        assert_eq!(claimed_by_package(Path::new("exit 0"), &[("sh", "-c")], 5), Some(true));
        assert_eq!(claimed_by_package(Path::new("exit 1"), &[("sh", "-c")], 5), Some(false));
        assert_eq!(claimed_by_package(Path::new("exit 2"), &[("sh", "-c")], 5), None);
    }

    #[test]
    fn the_entry_stays_only_while_it_can_open_a_link() {
        let failed = DefaultBrowser::Failed { name: "A".into(), no_tool: false };
        assert!(keeps_entry(&failed, false, false));
        assert!(keeps_entry(&DefaultBrowser::OnlyCustom, true, false));
        assert!(!keeps_entry(&DefaultBrowser::OnlyCustom, false, false), "no settings, no browsers");
        assert!(!keeps_entry(&DefaultBrowser::OnlyCustom, true, true), "no program");
        assert!(!keeps_entry(&DefaultBrowser::NoBrowser, true, false));
    }

    #[test]
    fn a_default_that_is_not_silo_is_left() {
        assert_eq!(pick(Some("aaa.desktop"), Some("bbb.desktop"), HERE, &[]), Choice::NotSilo);
        assert_eq!(pick(Some(""), Some("bbb.desktop"), HERE, &[]), Choice::NotSilo);
    }

    #[test]
    fn a_default_that_cannot_be_asked_still_has_a_choice() {
        let choice = pick(None, Some("aaa.desktop"), HERE, &[]);
        assert_eq!(choice, Choice::Restore { id: "aaa.desktop".into(), name: "AAA".into() });
    }

    fn restore() -> Choice {
        Choice::Restore { id: "aaa.desktop".into(), name: "AAA".into() }
    }

    #[test]
    fn the_default_is_read_back_after_it_is_set() {
        assert_eq!(
            outcome(restore(), true, Some("aaa.desktop")),
            DefaultBrowser::Restored { name: "AAA".into() }
        );
        assert_eq!(
            outcome(restore(), true, Some(SILO)),
            DefaultBrowser::Failed { name: "AAA".into(), no_tool: false }
        );
        assert_eq!(
            outcome(restore(), false, Some(SILO)),
            DefaultBrowser::Failed { name: "AAA".into(), no_tool: false }
        );
    }

    fn manifest(home: &Path, path: &str) -> PathBuf {
        let file = home.join(HELPER_MANIFEST_DIRS[0]).join(HELPER_MANIFEST);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, format!(r#"{{"name":"com.nofaff.silo","path":"{path}"}}"#)).unwrap();
        file
    }

    #[test]
    fn the_helper_and_its_manifest_are_removed() {
        let home = tempfile::tempdir().unwrap();
        let helper = home.path().join(HELPER_DIR).join("silo-host.py");
        std::fs::create_dir_all(helper.parent().unwrap()).unwrap();
        std::fs::write(&helper, "").unwrap();
        let file = manifest(home.path(), helper.to_str().unwrap());

        remove_helper(home.path());

        assert!(!file.exists(), "the manifest is left");
        assert!(!helper.parent().unwrap().exists(), "the helper is left");
    }

    #[test]
    fn a_manifest_that_starts_something_else_is_kept() {
        let home = tempfile::tempdir().unwrap();
        let file = manifest(home.path(), "/opt/other/host.py");

        remove_helper(home.path());

        assert!(file.exists());
    }

    #[test]
    fn install_sh_writes_no_manifest_outside_the_list() {
        let script = include_str!("../../../install.sh");
        let written: Vec<&str> = script
            .split('"')
            .filter_map(|quoted| quoted.strip_prefix("${HOME}/"))
            .filter(|path| path.ends_with("native-messaging-hosts"))
            .collect();
        assert!(!written.is_empty(), "no manifest folder found in install.sh");
        for folder in written {
            assert!(HELPER_MANIFEST_DIRS.contains(&folder), "{folder} is not in the list");
        }
        let uninstall = include_str!("../../../uninstall.sh");
        for folder in HELPER_MANIFEST_DIRS {
            assert!(uninstall.contains(folder), "uninstall.sh does not name {folder}");
        }
    }

    #[test]
    fn only_a_link_that_leads_nowhere_is_removed() {
        let home = tempfile::tempdir().unwrap();
        let link = home.path().join(".local/bin/silo");
        let program = home.path().join("apps/silo");
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        std::fs::write(&program, "").unwrap();

        std::os::unix::fs::symlink(&program, &link).unwrap();
        remove_dead_link(home.path());
        assert!(link.exists(), "its program is there");

        std::fs::remove_file(&program).unwrap();
        remove_dead_link(home.path());
        assert!(link.symlink_metadata().is_err(), "the link is left");

        std::fs::write(&link, "").unwrap();
        remove_dead_link(home.path());
        assert!(link.exists(), "a program, not a link");

        // a link to itself cannot be followed, so nothing is known of its end
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&link, &link).unwrap();
        remove_dead_link(home.path());
        assert!(link.symlink_metadata().is_ok(), "removed without knowing");
    }

    #[test]
    fn a_browser_left_off_the_menu_is_still_restored() {
        let folder = tempfile::tempdir().unwrap();
        let entry = |extra: &str| {
            let file = folder.path().join("a.desktop");
            std::fs::write(&file, format!("[Desktop Entry]\nName=A\nExec=/bin/sh %u\n{extra}\n")).unwrap();
            desktop::parse(&file).unwrap()
        };
        assert!(restorable(&entry("NoDisplay=true"), &[]), "a browser off the menu");
        assert!(!restorable(&entry("Hidden=true"), &[]), "a deleted entry");
        assert!(restorable(&entry("MimeType=x-scheme-handler/http;"), &[]));
    }

    #[test]
    fn a_program_came_from_a_package_when_a_package_claims_it() {
        assert!(by_package(Path::new("/opt/silo/silo"), Some(true)));
        assert!(!by_package(Path::new("/usr/bin/silo"), Some(false)));
        assert!(by_package(Path::new("/usr/bin/silo"), None));
        assert!(!by_package(Path::new("/opt/silo/silo"), None));
        assert!(!by_package(Path::new("/usr/local/bin/silo"), None));
        assert!(!by_package(Path::new("/home/ann/.local/bin/silo"), None));
    }

    fn report(default: DefaultBrowser, by_package: Option<bool>) -> Report {
        let program = match by_package {
            None => Ok(()),
            Some(by_package) => Err(ProgramLeft {
                path: "/usr/bin/silo".into(),
                by_package,
                reason: "permission denied".into(),
            }),
        };
        Report { default, program, lists: Vec::new(), files: Vec::new() }
    }

    #[test]
    fn each_state_of_the_page_has_its_words() {
        let replace = Choice::Replace { id: "b".into(), name: "BBB".into(), gone: "Old".into() };
        assert_eq!(
            page_description(&restore()),
            "This removes Silo from your system and makes AAA your default browser again."
        );
        assert_eq!(row_subtitle(&restore()), "Remove Silo and make AAA your default browser again");
        assert_eq!(
            page_description(&replace),
            "This removes Silo from your system. Old, your default browser before Silo, is no longer installed, so BBB will become your default browser."
        );
        assert_eq!(row_subtitle(&replace), "Remove Silo and make BBB your default browser");
        let chosen = Choice::Chosen { id: "b".into(), name: "BBB".into() };
        assert_eq!(
            page_description(&chosen),
            "This removes Silo from your system and makes BBB your default browser."
        );
        assert_eq!(
            page_description(&Choice::NoBrowser),
            "This removes Silo from your system. No other browser is installed, so links will not open until you install one."
        );
        assert_eq!(row_subtitle(&Choice::NoBrowser), "Remove Silo from your system");
        let start = "This will remove Silo, its settings and rules, and the helper its browser extension uses.";
        assert_eq!(confirm_body(&restore()), format!("{start} AAA will be your default browser again."));
        assert_eq!(confirm_body(&chosen), format!("{start} BBB will become your default browser."));
        assert_eq!(confirm_body(&Choice::NotSilo), start);
        assert_eq!(
            confirm_body(&replace),
            "This will remove Silo, its settings and rules, and the helper its browser extension uses. Old, your default browser before Silo, is no longer installed, so BBB will become your default browser."
        );
    }

    #[test]
    fn the_welcome_page_promises_only_what_uninstalling_does() {
        assert_eq!(
            welcome_promise("AAA"),
            "You need to do this to allow Silo to work. If Silo is still your default browser when you uninstall it, AAA becomes your default browser again, as long as it is still installed."
        );
    }

    #[test]
    fn a_default_that_could_not_be_changed_is_said_in_plain_words() {
        let failed = |no_tool| report(DefaultBrowser::Failed { name: "AAA".into(), no_tool }, None);
        assert_eq!(
            failed(true).lines(),
            ["Silo could not change your default browser, as xdg-settings isn't installed. Choose one in your system's settings."]
        );
        let mut done = failed(false);
        assert_eq!(done.lines(), ["Silo could not change your default browser. Choose one in your system's settings."]);
        done.lists = vec![register::ListLeft { path: "/a/mimeapps.list".into(), target: None }];
        assert_eq!(
            done.lines()[0],
            "Silo could not change your default browser.",
            "the list's line says what to do"
        );
    }

    #[test]
    fn the_helper_that_cannot_be_removed_is_reported() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        let helper = home.path().join(HELPER_DIR).join("silo-host.py");
        std::fs::create_dir_all(helper.parent().unwrap()).unwrap();
        std::fs::write(&helper, "").unwrap();
        let file = manifest(home.path(), helper.to_str().unwrap());
        let lib = home.path().join(".local/lib");
        let folder = file.parent().unwrap().to_path_buf();
        for read_only in [&lib, &folder] {
            std::fs::set_permissions(read_only, std::fs::Permissions::from_mode(0o555)).unwrap();
        }
        let writes = std::fs::write(lib.join("probe"), "").is_ok();

        let left = remove_helper(home.path());
        for read_only in [&lib, &folder] {
            std::fs::set_permissions(read_only, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        if writes {
            eprintln!("skipped: this process can write in a read-only folder, as root can");
            return;
        }

        let denied = |path: &Path| register::FileLeft { path: path.to_path_buf(), reason: "permission denied".into() };
        assert_eq!(left, [denied(&file), denied(&home.path().join(HELPER_DIR))]);
    }

    #[test]
    fn each_list_that_could_not_be_changed_is_named() {
        let mut done = report(DefaultBrowser::Restored { name: "AAA".into() }, Some(false));
        done.lists = vec![
            register::ListLeft { path: "/home/ann/.config/mimeapps.list".into(), target: Some("/nix/store/x/mimeapps.list".into()) },
            register::ListLeft { path: "/home/ann/.local/share/applications/mimeapps.list".into(), target: None },
        ];
        assert_eq!(
            done.lines(),
            [
                "AAA is your default browser again.",
                "Silo could not change /home/ann/.config/mimeapps.list, a link to /nix/store/x/mimeapps.list, which can't be written, so it may still name Silo as your default browser. Take Silo out of that file, or out of whatever writes it.",
                "Silo could not change /home/ann/.local/share/applications/mimeapps.list, which can't be written, so it may still name Silo as your default browser. Take Silo out of that file, or out of whatever writes it.",
                "Silo's program, /usr/bin/silo, could not be removed: permission denied.",
            ]
        );
        done.program = Ok(());
        assert_eq!(done.heading(false), Some("Silo has been uninstalled"));
        assert!(done.failed(), "a list still names Silo");
    }

    #[test]
    fn the_report_says_each_thing_that_happened() {
        let done = report(DefaultBrowser::Restored { name: "AAA".into() }, None);
        assert_eq!(done.heading(false), Some("Silo has been uninstalled"));
        assert_eq!(done.lines(), ["AAA is your default browser again."]);
        assert!(!done.failed());

        let gone = DefaultBrowser::Replaced { gone: "Old".into(), name: "BBB".into() };
        assert_eq!(
            report(gone, None).lines(),
            ["Old is no longer installed, so BBB is now your default browser."]
        );
        assert_eq!(
            report(DefaultBrowser::Chosen { name: "BBB".into() }, None).lines(),
            ["BBB is now your default browser."]
        );
        assert_eq!(
            report(DefaultBrowser::NoBrowser, None).lines(),
            ["No other browser is installed, so links will not open until you install one and make it your default browser."]
        );

        let packaged = report(DefaultBrowser::NotSilo, Some(true));
        assert_eq!(packaged.heading(false), Some("Silo's settings have been removed"));
        assert_eq!(packaged.heading(true), None);
        assert_eq!(
            packaged.lines(),
            ["Silo's program, /usr/bin/silo, was installed by your package manager. Remove the silo package with your package manager to finish."]
        );
        assert!(packaged.failed());

        let failed = DefaultBrowser::Failed { name: "AAA".into(), no_tool: false };
        let mut done = report(failed, Some(false));
        done.files = vec![
            register::FileLeft { path: "/home/ann/.local/lib/silo".into(), reason: "permission denied".into() },
        ];
        assert_eq!(
            done.lines(),
            [
                "Silo could not change your default browser. Choose one in your system's settings.",
                "Silo's program, /usr/bin/silo, could not be removed: permission denied.",
                "/home/ann/.local/lib/silo could not be removed: permission denied.",
            ]
        );
        done.program = Ok(());
        done.default = DefaultBrowser::NotSilo;
        assert!(done.failed(), "the helper is left");
    }
}
