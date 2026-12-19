use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const DESKTOP_FILENAME: &str = "com.nofaff.Silo.desktop";

/// `program`, stopped if it has not ended after `seconds`.
pub(crate) fn limited(seconds: u32, program: &str) -> Command {
    let mut command = Command::new("timeout");
    // -k kills one that does not stop when asked
    command.args(["-k", "2", &seconds.to_string(), program]);
    command
}

/// What a `limited` command said and how it ended, or None when it could not
/// be started.
pub(crate) fn answer_of(mut command: Command) -> Option<Output> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let stdout = read_aside(child.stdout.take()?);
    let stderr = read_aside(child.stderr.take()?);
    let status = child.wait().ok()?;
    // A process the command started can keep a pipe open after it has ended,
    // so what has been said a second later is the answer
    let last = Instant::now() + Duration::from_secs(1);
    let said = |(bytes, ended): (Arc<Mutex<Vec<u8>>>, Receiver<()>)| {
        let _ = ended.recv_timeout(last.saturating_duration_since(Instant::now()));
        bytes.lock().map(|bytes| bytes.clone()).unwrap_or_default()
    };
    Some(Output { status, stdout: said(stdout), stderr: said(stderr) })
}

/// Reads `pipe` on a thread of its own. The receiver hears when it closes.
fn read_aside(mut pipe: impl Read + Send + 'static) -> (Arc<Mutex<Vec<u8>>>, Receiver<()>) {
    let bytes = Arc::new(Mutex::new(Vec::new()));
    let (ended, hears) = std::sync::mpsc::channel();
    let kept = bytes.clone();
    std::thread::spawn(move || {
        let mut chunk = [0; 1024];
        while let Ok(n @ 1..) = pipe.read(&mut chunk) {
            if let Ok(mut kept) = kept.lock() {
                kept.extend_from_slice(&chunk[..n]);
            }
        }
        let _ = ended.send(());
    });
    (bytes, hears)
}

/// The system's data folders with those of Flatpak and Snap browsers, which a
/// terminal or a service may not have in `XDG_DATA_DIRS`.
fn with_export_dirs(xdg_dirs: Option<String>, home: Option<PathBuf>) -> String {
    // as browser::system_dirs reads it
    let named: Vec<&str> = xdg_dirs.iter().flat_map(|dirs| dirs.split(':')).collect();
    let whole: Vec<&str> = named.into_iter().filter(|dir| dir.starts_with('/')).collect();
    let mut dirs = if whole.is_empty() {
        "/usr/local/share:/usr/share".to_string()
    } else {
        whole.join(":")
    };
    let exports = home
        .map(|home| home.join(".local/share/flatpak/exports/share").display().to_string())
        .into_iter()
        .chain(["/var/lib/flatpak/exports/share".into(), "/var/lib/snapd/desktop".into()]);
    for folder in exports {
        if !dirs.split(':').any(|named| named.trim_end_matches('/') == folder) {
            dirs = format!("{dirs}:{folder}");
        }
    }
    dirs
}

/// `xdg-settings` with a time limit. It gets and sets only a browser whose
/// desktop file is in the data folders it is shown.
pub(crate) fn xdg_settings(seconds: u32) -> Command {
    let mut command = limited(seconds, "xdg-settings");
    let xdg_dirs = std::env::var("XDG_DATA_DIRS").ok();
    command.env("XDG_DATA_DIRS", with_export_dirs(xdg_dirs, dirs::home_dir()));
    command
}

/// Queries xdg-settings for the current default browser with a 3-second
/// timeout. Returns the .desktop file ID or an empty string on failure.
pub fn get_default_browser() -> String {
    ask_default_browser().unwrap_or_default()
}

/// The same, or None when xdg-settings could not be asked, which is not the
/// same as there being no default.
pub fn ask_default_browser() -> Option<String> {
    let mut command = xdg_settings(3);
    command.args(["get", "default-web-browser"]);
    answer_of(command)
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
}

/// The default browser as uninstalling has to see it. `asked` is what
/// xdg-settings says, `entry_works` whether Silo's desktop entry still starts a
/// program and `listed` the default for web links that mimeapps.list records.
fn effective_default(asked: String, entry_works: bool, listed: Option<String>) -> String {
    if !entry_works && listed.as_deref() == Some(DESKTOP_FILENAME) {
        DESKTOP_FILENAME.to_string()
    } else {
        asked
    }
}

/// The default for web links that a mimeapps.list records.
fn listed_default(contents: &str) -> Option<String> {
    let mut defaults = false;
    contents.lines().map(str::trim).find_map(|line| {
        if line.starts_with('[') {
            defaults = line == "[Default Applications]";
            return None;
        }
        let (key, value) = line.split_once('=')?;
        let web = matches!(key.trim(), "x-scheme-handler/http" | "x-scheme-handler/https");
        let first = value.split(';').next()?.trim();
        (defaults && web && !first.is_empty()).then(|| first.to_string())
    })
}

/// The default browser for uninstalling: xdg-settings' answer, or Silo when it
/// is the recorded default and can no longer start, which xdg-settings passes
/// over. None when xdg-settings could not be asked.
pub fn default_to_replace() -> Option<String> {
    let asked = ask_default_browser()?;
    let path = crate::launcher::path_folders();
    let entry_works = crate::desktop::find_by_id(DESKTOP_FILENAME)
        .and_then(|e| entry_program(&e.exec))
        .is_some_and(|program| {
            if program.contains('/') {
                std::path::Path::new(&program).exists()
            } else {
                crate::launcher::find_on_path(&program, &path).is_some()
            }
        });
    let lists = [
        dirs::config_dir().map(|d| d.join("mimeapps.list")),
        dirs::data_dir().map(|d| d.join("applications/mimeapps.list")),
    ];
    let listed = lists
        .into_iter()
        .flatten()
        .find_map(|list| listed_default(&std::fs::read_to_string(list).ok()?));
    Some(effective_default(asked, entry_works, listed))
}

/// Returns true if Silo is currently the default browser.
pub fn is_silo_default() -> bool {
    get_default_browser() == DESKTOP_FILENAME
}
const ICON_BYTES: &[u8] = include_bytes!("../../../data/icons/hicolor/128x128/apps/com.nofaff.Silo.png");

fn desktop_install_path() -> PathBuf {
    dirs::data_dir()
        .expect("could not determine XDG_DATA_HOME")
        .join("applications")
        .join(DESKTOP_FILENAME)
}

fn icon_install_path() -> PathBuf {
    dirs::data_dir()
        .expect("could not determine XDG_DATA_HOME")
        .join("icons/hicolor/128x128/apps/com.nofaff.Silo.png")
}

/// The path of Linux's name for a running program whose file has been
/// replaced, as install.sh replaces it, without the mark Linux adds.
fn without_replaced_mark(program: PathBuf) -> PathBuf {
    let marked = program.to_str().and_then(|p| p.strip_suffix(" (deleted)"));
    match marked {
        Some(unmarked) if !program.exists() => PathBuf::from(unmarked),
        _ => program,
    }
}

/// Where this program is, which is where its replacement is if it has been
/// upgraded while running.
pub(crate) fn current_program() -> std::io::Result<PathBuf> {
    std::env::current_exe().map(without_replaced_mark)
}

/// The program an Exec line of Silo's starts: what `exec_word` wrote, read
/// back.
fn entry_program(exec: &str) -> Option<String> {
    let value = exec.replace("\\\\", "\\");
    let mut words = shlex::split(&value)?.into_iter();
    let first = words.next()?;
    let program = if first == "env" { words.next()? } else { first };
    Some(program.replace("%%", "%"))
}

/// The start of an Exec line that runs `program`, quoted and escaped as the
/// desktop entry specification asks. Such a path is put behind `env`, as
/// xdg-settings reads the line's first word without its quotes and will not
/// set a default whose first word is no program.
fn exec_word(program: &std::path::Path) -> String {
    let path = program.display().to_string().replace('%', "%%");
    if !path.contains(|c: char| " \t\n\"'\\><~|&;$*?#()`".contains(c)) {
        return if path.contains('%') { format!("env {path}") } else { path };
    }
    let mut quoted = String::from("\"");
    for c in path.chars() {
        if "\"`$\\".contains(c) {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    // the file's own escaping of a value takes one backslash of each pair
    format!("env {}", quoted.replace('\\', "\\\\"))
}

/// Installs the icon and a launcher-only .desktop file (no MimeType) so
/// Silo shows in the app launcher before the user sets it as default.
pub fn install_launcher_entry() {
    // Icon
    let icon_dest = icon_install_path();
    if let Some(parent) = icon_dest.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if !icon_dest.exists() {
        let _ = std::fs::write(&icon_dest, ICON_BYTES);
        let _ = Command::new("gtk-update-icon-cache")
            .arg(dirs::data_dir().expect("could not determine XDG_DATA_HOME").join("icons/hicolor"))
            .status();
    }

    // Launcher .desktop file without MimeType (won't register as browser)
    let dest = desktop_install_path();
    if dest.exists() {
        return; // Don't overwrite a full .desktop file from set_default_browser
    }
    let binary = match current_program() {
        Ok(b) => b,
        Err(_) => return,
    };
    let contents = format!(
        "[Desktop Entry]\n\
         Name=Silo\n\
         Comment=Browser picker with profile support\n\
         Exec={} --settings\n\
         Icon=com.nofaff.Silo\n\
         Type=Application\n\
         Categories=Network;Utility;\n\
         StartupNotify=false\n",
        exec_word(&binary)
    );
    if let Some(parent) = dest.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = dest.with_extension("desktop.tmp");
    if std::fs::write(&tmp, contents).is_ok() {
        let _ = std::fs::rename(&tmp, &dest);
        if let Some(parent) = dest.parent() {
            let _ = Command::new("update-desktop-database").arg(parent).status();
        }
    }
}

/// Writes the .desktop file to ~/.local/share/applications/ pointing at
/// the current binary, then updates the desktop database.
pub fn install_desktop_file() -> Result<(), String> {
    let binary = current_program()
        .map_err(|e| format!("could not find own binary path: {e}"))?;

    let contents = format!(
        "[Desktop Entry]\n\
         Name=Silo\n\
         Comment=Browser picker with profile support\n\
         Exec={} %u\n\
         Icon=com.nofaff.Silo\n\
         Type=Application\n\
         Categories=Network;Utility;\n\
         MimeType=x-scheme-handler/http;x-scheme-handler/https;\n\
         StartupNotify=false\n",
        exec_word(&binary)
    );

    let dest = desktop_install_path();
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("could not create {}: {e}", parent.display()))?;
    }

    let tmp = dest.with_extension("desktop.tmp");
    std::fs::write(&tmp, contents)
        .map_err(|e| format!("could not write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &dest)
        .map_err(|e| format!("could not rename to {}: {e}", dest.display()))?;

    // best-effort, not fatal if missing
    let _ = Command::new("update-desktop-database")
        .arg(dest.parent().unwrap())
        .status();

    // install icon
    let icon_dest = icon_install_path();
    if let Some(parent) = icon_dest.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&icon_dest, ICON_BYTES);
    let _ = Command::new("gtk-update-icon-cache")
        .arg(dirs::data_dir().expect("could not determine XDG_DATA_HOME").join("icons/hicolor"))
        .status();

    Ok(())
}

/// The default browser that setting Silo as the default would replace: its
/// .desktop ID, or None when the default is Silo already or none is set.
pub fn previous_default_browser() -> Option<String> {
    replaced_by_silo(get_default_browser())
}

fn replaced_by_silo(current: String) -> Option<String> {
    if current.is_empty() || current == DESKTOP_FILENAME {
        None
    } else {
        Some(current)
    }
}

/// Installs the .desktop file then registers Silo as default browser. The
/// browser it replaces is read first, with `previous_default_browser`, so that
/// it can be saved before this changes it.
pub fn set_default_browser() -> Result<(), String> {
    install_desktop_file()?;

    let status = Command::new("xdg-settings")
        .args(["set", "default-web-browser", DESKTOP_FILENAME])
        .status()
        .map_err(|e| format!("could not run xdg-settings: {e}"))?;

    if !status.success() {
        return Err("xdg-settings set failed".to_string());
    }

    Ok(())
}

/// Strips references to `desktop_filename` from mimeapps.list content,
/// preserving comments, section headers and blank lines.
fn strip_desktop_from_mimeapps(contents: &str, desktop_filename: &str) -> String {
    let cleaned: String = contents
        .lines()
        .filter_map(|line| {
            if line.contains(desktop_filename) && line.contains('=') {
                let (key, value) = line.split_once('=').unwrap();
                let filtered: Vec<&str> = value
                    .split(';')
                    .filter(|s| !s.is_empty() && *s != desktop_filename)
                    .collect();
                if filtered.is_empty() {
                    None // Remove this line entirely
                } else {
                    Some(format!("{key}={};", filtered.join(";")))
                }
            } else {
                Some(line.to_string())
            }
        })
        .collect::<Vec<_>>()
        .join("\n");

    cleaned + "\n"
}

/// A mimeapps.list that names Silo and could not be changed.
#[derive(Debug, Clone, PartialEq)]
pub struct ListLeft {
    /// The list where Silo looked for it.
    pub path: PathBuf,
    /// The file it leads to, when the list is a link.
    pub target: Option<PathBuf>,
}

/// Removes all references to Silo from mimeapps.list files so it doesn't
/// linger as a registered handler after uninstall. Returns the lists that
/// name Silo and could not be changed.
fn clean_mimeapps_list(data_dirs: &[PathBuf]) -> Vec<ListLeft> {
    let paths = dirs::config_dir()
        .into_iter()
        .map(|d| d.join("mimeapps.list"))
        .chain(data_dirs.iter().map(|d| d.join("applications/mimeapps.list")));

    paths.filter_map(|path| clean_mimeapps_file(&path)).collect()
}

/// A file that does not name Silo is left alone, and so is one that can't be
/// read, as nothing is known of what it names. A link is written through, so
/// that a list kept elsewhere stays linked. Returns the list when it names Silo
/// and could not be changed, as one linked into a read-only folder can't.
fn clean_mimeapps_file(path: &std::path::Path) -> Option<ListLeft> {
    let real = std::fs::canonicalize(path).ok()?;
    let contents = std::fs::read_to_string(&real).ok()?;
    if !contents.contains(DESKTOP_FILENAME) {
        return None;
    }
    let cleaned = strip_desktop_from_mimeapps(&contents, DESKTOP_FILENAME);
    let tmp = real.with_extension("list.tmp");
    let changed = std::fs::write(&tmp, &cleaned).and_then(|()| std::fs::rename(&tmp, &real));
    if changed.is_ok() {
        return None;
    }
    let _ = std::fs::remove_file(&tmp);
    let is_link = path.symlink_metadata().is_ok_and(|m| m.is_symlink());
    Some(ListLeft { path: path.to_path_buf(), target: is_link.then_some(real) })
}

/// A file or folder that uninstalling could not remove.
#[derive(Debug, Clone, PartialEq)]
pub struct FileLeft {
    pub path: PathBuf,
    /// Why, in plain words: "permission denied".
    pub reason: String,
}

/// An error as a person reads it: its own words, without the error number
/// and in lower case, to follow a colon.
pub(crate) fn plain_reason(error: &std::io::Error) -> String {
    let said = error.to_string();
    let said = said.split(" (os error").next().unwrap_or_default();
    let mut letters = said.chars();
    letters.next().map(|first| first.to_lowercase().chain(letters).collect()).unwrap_or_default()
}

/// Removes the file at `path`. One that is not there is not left.
pub(crate) fn remove_file(path: &std::path::Path) -> Option<FileLeft> {
    left_after(path, std::fs::remove_file(path))
}

/// Removes the folder at `path` and all in it.
pub(crate) fn remove_folder(path: &std::path::Path) -> Option<FileLeft> {
    left_after(path, std::fs::remove_dir_all(path))
}

/// What is left at `path` once removing it has given `result`. A read-only
/// file system refuses to remove even what is not there, so a failure counts
/// only where something is still there.
fn left_after(path: &std::path::Path, result: std::io::Result<()>) -> Option<FileLeft> {
    let error = result.err()?;
    let gone = matches!(path.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound);
    (!gone).then(|| FileLeft { path: path.to_path_buf(), reason: plain_reason(&error) })
}

/// Removes the desktop file and icon from each of `data_dirs`, and returns
/// those that are left.
fn remove_entries(data_dirs: &[PathBuf]) -> Vec<FileLeft> {
    let mut left = Vec::new();
    for data in data_dirs {
        let applications = data.join("applications");
        let entry = applications.join(DESKTOP_FILENAME);
        let was_there = entry.symlink_metadata().is_ok();
        match remove_file(&entry) {
            Some(kept) => left.push(kept),
            None if was_there => refresh_database("update-desktop-database", &applications, 10),
            None => {}
        }
        left.extend(remove_file(&data.join("icons/hicolor/128x128/apps/com.nofaff.Silo.png")));
    }
    left
}

fn refresh_database(tool: &str, applications: &std::path::Path, seconds: u32) {
    let _ = limited(seconds, tool).arg(applications).status();
}

/// Removes the desktop file, the icon and Silo's lines in mimeapps.list, from
/// the data folder Silo writes to and from ~/.local/share, where install.sh
/// writes.
/// Returns the files that could not be removed and the lists that name Silo
/// and could not be changed.
pub(crate) fn remove_registration() -> (Vec<FileLeft>, Vec<ListLeft>) {
    let mut data_dirs: Vec<PathBuf> = dirs::data_dir().into_iter().collect();
    if let Some(home) = dirs::home_dir() {
        let usual = home.join(".local/share");
        if !data_dirs.contains(&usual) {
            data_dirs.push(usual);
        }
    }
    (remove_entries(&data_dirs), clean_mimeapps_list(&data_dirs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_another_browsers_default_is_one_to_restore() {
        assert_eq!(replaced_by_silo("firefox.desktop".into()), Some("firefox.desktop".into()));
        assert_eq!(replaced_by_silo(DESKTOP_FILENAME.into()), None);
        assert_eq!(replaced_by_silo(String::new()), None);
    }

    #[test]
    fn flatpak_and_snap_folders_are_added_once() {
        let with = |dirs: Option<&str>| with_export_dirs(dirs.map(String::from), Some("/h".into()));
        let exports = "/h/.local/share/flatpak/exports/share:/var/lib/flatpak/exports/share:/var/lib/snapd/desktop";
        assert_eq!(with(None), format!("/usr/local/share:/usr/share:{exports}"));
        assert_eq!(with(Some("")), with(None));
        assert_eq!(with(Some(":relative")), with(None), "no whole path");
        assert_eq!(with(Some("relative::/a")), with(Some("/a")), "whole paths only");
        assert_eq!(
            with(Some("/a:/var/lib/snapd/desktop/")),
            "/a:/var/lib/snapd/desktop/:/h/.local/share/flatpak/exports/share:/var/lib/flatpak/exports/share"
        );
    }

    #[test]
    fn a_child_left_holding_the_output_does_not_hold_up_the_answer() {
        let mut command = limited(1, "sh");
        command.args(["-c", "echo hello; echo no >&2; sleep 6 & exit 3"]);
        let started = std::time::Instant::now();
        let answer = answer_of(command).expect("sh runs");
        assert!(started.elapsed().as_secs() < 4, "waited for the child");
        assert_eq!(answer.status.code(), Some(3));
        assert_eq!((answer.stdout, answer.stderr), (b"hello\n".to_vec(), b"no\n".to_vec()));
    }

    #[test]
    fn a_database_update_that_does_not_end_is_given_up_on() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let tool = folder.path().join("hangs");
        std::fs::write(&tool, "#!/bin/sh\nsleep 6\n").unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        let started = std::time::Instant::now();
        refresh_database(tool.to_str().unwrap(), folder.path(), 1);
        assert!(started.elapsed().as_secs() < 4, "waited for it");
    }

    #[test]
    fn a_linked_list_stays_a_link_and_an_unnamed_one_is_not_rewritten() {
        let folder = tempfile::tempdir().unwrap();
        let real = folder.path().join("dotfiles-mimeapps.list");
        let link = folder.path().join("mimeapps.list");
        std::fs::write(&real, "[Default Applications]\ntext/html=com.nofaff.Silo.desktop;a.desktop;\n").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();

        clean_mimeapps_file(&link);

        assert!(link.symlink_metadata().unwrap().is_symlink(), "the link was replaced");
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "[Default Applications]\ntext/html=a.desktop;\n");

        let other = folder.path().join("other.list");
        std::fs::write(&other, "no newline at the end").unwrap();
        clean_mimeapps_file(&other);
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "no newline at the end");
    }

    /// Makes `folder` writable or not.
    fn writable(folder: &std::path::Path, yes: bool) {
        use std::os::unix::fs::PermissionsExt;
        let mode = if yes { 0o755 } else { 0o555 };
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn an_error_is_put_in_plain_words() {
        let denied = std::io::Error::from_raw_os_error(13);
        assert_eq!(plain_reason(&denied), "permission denied");
        assert_eq!(plain_reason(&std::io::Error::from_raw_os_error(30)), "read-only file system");
    }

    #[test]
    fn only_what_is_still_there_is_left() {
        let folder = tempfile::tempdir().unwrap();
        let there = folder.path().join("there");
        std::fs::write(&there, "").unwrap();
        // a read-only file system refuses to remove even what is not there
        let refused = || Err(std::io::Error::from_raw_os_error(30));
        assert_eq!(left_after(&folder.path().join("not there"), refused()), None);
        assert_eq!(
            left_after(&there, refused()),
            Some(FileLeft { path: there.clone(), reason: "read-only file system".into() })
        );
        assert_eq!(left_after(&there, Ok(())), None);
    }

    #[test]
    fn an_entry_that_cannot_be_removed_is_reported() {
        let data = tempfile::tempdir().unwrap();
        let applications = data.path().join("applications");
        std::fs::create_dir(&applications).unwrap();
        let entry = applications.join(DESKTOP_FILENAME);
        std::fs::write(&entry, "[Desktop Entry]\n").unwrap();
        writable(&applications, false);
        if std::fs::write(applications.join("probe"), "").is_ok() {
            writable(&applications, true);
            eprintln!("skipped: this process can write in a read-only folder, as root can");
            return;
        }

        let left = remove_entries(&[data.path().to_path_buf()]);
        writable(&applications, true);

        // the icon is not there, which is not a failure
        assert_eq!(left, [FileLeft { path: entry.clone(), reason: "permission denied".into() }]);
        assert_eq!(remove_file(&data.path().join("nothing")), None, "a file that is not there");
        assert_eq!(remove_file(&entry), None);
        assert!(!entry.exists());
    }

    #[test]
    fn a_list_that_names_silo_and_cannot_be_written_is_reported() {
        let parent = tempfile::tempdir().unwrap();
        let folder = parent.path().join("read-only");
        std::fs::create_dir(&folder).unwrap();
        let names = "[Default Applications]\nx-scheme-handler/https=com.nofaff.Silo.desktop;\n";
        let held = folder.join("mimeapps.list");
        let other = folder.join("other.list");
        std::fs::write(&held, names).unwrap();
        std::fs::write(&other, "[Default Applications]\nx-scheme-handler/https=a.desktop;\n").unwrap();
        let link = parent.path().join("mimeapps.list");
        std::os::unix::fs::symlink(&held, &link).unwrap();
        writable(&folder, false);
        if std::fs::write(folder.join("probe"), "").is_ok() {
            writable(&folder, true);
            eprintln!("skipped: this process can write in a read-only folder, as root can");
            return;
        }

        let plain = clean_mimeapps_file(&held);
        let linked = clean_mimeapps_file(&link);
        let unnamed = clean_mimeapps_file(&other);
        writable(&folder, true);

        assert_eq!(plain, Some(ListLeft { path: held.clone(), target: None }));
        assert_eq!(linked, Some(ListLeft { path: link, target: std::fs::canonicalize(&held).ok() }));
        assert_eq!(unnamed, None, "a list that does not name Silo has nothing to change");
        assert_eq!(std::fs::read_to_string(&held).unwrap(), names);
        let names: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names.len(), 2, "a copy was left: {names:?}");
    }

    #[test]
    fn a_silo_that_no_longer_starts_is_still_the_default_that_was_set() {
        // xdg-settings names the system's own pick when Silo's program has gone
        let listed = || Some(DESKTOP_FILENAME.to_string());
        assert_eq!(effective_default("ff.desktop".into(), false, listed()), DESKTOP_FILENAME);
        assert_eq!(effective_default("ff.desktop".into(), true, listed()), "ff.desktop");
        assert_eq!(effective_default("ff.desktop".into(), false, Some("ff.desktop".into())), "ff.desktop");
        assert_eq!(effective_default("ff.desktop".into(), false, None), "ff.desktop");
    }

    #[test]
    fn the_recorded_default_for_web_links_is_read() {
        let list = "[Added Associations]\nx-scheme-handler/https=b.desktop;\n\
                    [Default Applications]\ntext/html=c.desktop\nx-scheme-handler/https=a.desktop;b.desktop;\n";
        assert_eq!(listed_default(list).as_deref(), Some("a.desktop"));
        assert_eq!(listed_default("[Default Applications]\ntext/html=c.desktop\n"), None);
    }

    #[test]
    fn a_program_replaced_while_it_runs_keeps_its_path() {
        let path = |p: &str| without_replaced_mark(PathBuf::from(p));
        assert_eq!(path("/nowhere/bin/silo (deleted)"), PathBuf::from("/nowhere/bin/silo"));
        assert_eq!(path("/nowhere/bin/silo"), PathBuf::from("/nowhere/bin/silo"));

        let folder = tempfile::tempdir().unwrap();
        let odd = folder.path().join("silo (deleted)");
        std::fs::write(&odd, "").unwrap();
        assert_eq!(without_replaced_mark(odd.clone()), odd, "a file of that name");
    }

    #[test]
    fn a_program_in_a_folder_with_a_space_is_one_word_of_the_exec_line() {
        let word = |p: &str| exec_word(std::path::Path::new(p));
        assert_eq!(word("/home/a/.local/bin/silo"), "/home/a/.local/bin/silo");
        assert_eq!(word("/home/a/My Apps/silo"), "env \"/home/a/My Apps/silo\"");
        // escaped for the quoting, and each backslash again for the file
        assert_eq!(word("/a/$x/silo"), "env \"/a/\\\\$x/silo\"");
        assert_eq!(word("/a/50%/silo"), "env /a/50%%/silo");
    }

    #[test]
    fn silo_reads_back_the_program_it_wrote() {
        for path in ["/b/silo", "/a/My Apps/silo", "/a/$x/silo", "/a/50%/silo", "/a/q\"b\\c/silo"] {
            let exec = format!("{} %u", exec_word(std::path::Path::new(path)));
            assert_eq!(entry_program(&exec).as_deref(), Some(path), "{exec}");
        }
    }

    #[test]
    fn strip_removes_silo_only_entry() {
        let input = "[Default Applications]\n\
                     x-scheme-handler/http=com.nofaff.Silo.desktop;\n\
                     x-scheme-handler/https=com.nofaff.Silo.desktop;\n";
        let result = strip_desktop_from_mimeapps(input, DESKTOP_FILENAME);
        assert_eq!(
            result,
            "[Default Applications]\n"
        );
    }

    #[test]
    fn strip_preserves_other_handlers() {
        let input = "[Default Applications]\n\
                     x-scheme-handler/http=com.nofaff.Silo.desktop;firefox.desktop;\n";
        let result = strip_desktop_from_mimeapps(input, DESKTOP_FILENAME);
        assert_eq!(
            result,
            "[Default Applications]\n\
             x-scheme-handler/http=firefox.desktop;\n"
        );
    }

    #[test]
    fn strip_preserves_comments() {
        let input = "# This is a comment\n\
                     [Default Applications]\n\
                     x-scheme-handler/http=com.nofaff.Silo.desktop;\n";
        let result = strip_desktop_from_mimeapps(input, DESKTOP_FILENAME);
        assert_eq!(
            result,
            "# This is a comment\n\
             [Default Applications]\n"
        );
    }

    #[test]
    fn strip_preserves_blank_lines() {
        let input = "[Default Applications]\n\
                     x-scheme-handler/http=firefox.desktop;\n\
                     \n\
                     [Added Associations]\n\
                     x-scheme-handler/http=firefox.desktop;\n";
        let result = strip_desktop_from_mimeapps(input, DESKTOP_FILENAME);
        // No Silo entries, so output should be identical to input
        assert_eq!(result, input);
    }

    #[test]
    fn strip_preserves_section_headers() {
        let input = "[Default Applications]\n\
                     x-scheme-handler/http=com.nofaff.Silo.desktop;\n\
                     \n\
                     [Added Associations]\n\
                     x-scheme-handler/http=com.nofaff.Silo.desktop;firefox.desktop;\n";
        let result = strip_desktop_from_mimeapps(input, DESKTOP_FILENAME);
        assert_eq!(
            result,
            "[Default Applications]\n\
             \n\
             [Added Associations]\n\
             x-scheme-handler/http=firefox.desktop;\n"
        );
    }

    #[test]
    fn strip_preserves_unrelated_lines() {
        let input = "[Default Applications]\n\
                     text/html=firefox.desktop;\n\
                     x-scheme-handler/http=com.nofaff.Silo.desktop;\n";
        let result = strip_desktop_from_mimeapps(input, DESKTOP_FILENAME);
        assert_eq!(
            result,
            "[Default Applications]\n\
             text/html=firefox.desktop;\n"
        );
    }
}
