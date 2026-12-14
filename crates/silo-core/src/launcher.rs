use crate::browser::BrowserEntry;
use std::fmt;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Why a browser did not start. The spawn failures hold the program word as
/// run and the system's own message.
#[derive(Debug, Clone, PartialEq)]
pub enum LaunchError {
    /// The arguments saved for the browser have a quote that is never closed,
    /// so they cannot be split into words. Holds them as saved.
    UnclosedQuote { arguments: String },
    /// The command saved for the browser has a quote that is never closed.
    /// Holds it as saved.
    UnclosedQuoteInCommand { command: String },
    /// The program does not exist.
    NotFound { program: String, message: String },
    /// The program word names a folder.
    Folder { program: String, message: String },
    /// The program is a file with no permission to run at all.
    NotAllowedToRun { program: String, message: String },
    /// The program is a file marked runnable that the kernel cannot run: a
    /// script with no `#!` line, or a program built for another processor.
    NotAProgram { program: String, message: String },
    /// Anything else, as a message.
    Other(String),
}

impl fmt::Display for LaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LaunchError::UnclosedQuote { .. } => f.write_str("invalid arguments"),
            LaunchError::UnclosedQuoteInCommand { .. } => f.write_str("invalid Exec line"),
            LaunchError::NotFound { message, .. }
            | LaunchError::Folder { message, .. }
            | LaunchError::NotAllowedToRun { message, .. }
            | LaunchError::NotAProgram { message, .. }
            | LaunchError::Other(message) => f.write_str(message),
        }
    }
}

impl From<&str> for LaunchError {
    fn from(message: &str) -> Self {
        LaunchError::Other(message.to_string())
    }
}

/// The program and arguments that open `url` in the browser, in the order they
/// are run, with a leading `~` in a word taken as the home folder. A `%u` or
/// `%U` that is a whole argument becomes the link, and one inside an argument
/// (`--app=%u`) is replaced by the link within that argument. The link goes
/// last when no argument took it, and the program word is never searched. An
/// argument that is not a flag, or holds a space, quote or shell character, is
/// left as written. Without a link, the same words with the link left out; a
/// `%u` inside an argument is then left as written.
pub fn words(entry: &BrowserEntry, url: Option<&str>) -> Result<Vec<String>, LaunchError> {
    let whole = entry
        .desktop_file
        .starts_with("custom:")
        .then(|| dirs::home_dir().and_then(|home| program_words(&entry.exec, &home, Path::is_file)))
        .flatten();
    let parts = match whole {
        Some(program) => vec![program],
        None => shlex::split(&entry.exec)
            .ok_or_else(|| LaunchError::UnclosedQuoteInCommand { command: entry.exec.clone() })?,
    };
    if parts.is_empty() {
        return Err("empty Exec line".into());
    }

    let mut words = vec![expand_home(&parts[0])];
    let mut link_placed = false;

    for part in &parts[1..] {
        match part.as_str() {
            "%u" | "%U" => {
                link_placed = true;
                words.extend(url.map(String::from));
            }
            "%f" | "%F" | "%i" | "%c" | "%k" => continue,
            other => {
                let (word, held_link) = fill_link(&expand_home(other), url);
                link_placed |= held_link;
                words.push(word);
            }
        }
    }

    if let Some(ref args) = entry.profile_args {
        let parsed = shlex::split(args)
            .ok_or_else(|| LaunchError::UnclosedQuote { arguments: args.clone() })?;
        words.extend(parsed.iter().map(|word| expand_home(word)));
    }

    if !link_placed {
        words.extend(url.map(String::from));
    }

    Ok(words)
}

/// `word` with each `%u` and `%U` in it replaced by `url`, and whether the link
/// was put in. Only a word that is a flag (it starts with `-`) and holds no space,
/// quote or character a shell reads is filled in: any other word that holds a
/// code is returned as written, so a link is never put into text that a
/// program such as `sh -c` would run. A `%%` is passed over as written, so
/// `%%u` is not a field code. The link is put in once and is not searched for
/// field codes. With no link the word comes back as written.
fn fill_link(word: &str, url: Option<&str>) -> (String, bool) {
    let fillable = word.starts_with('-')
        && !word.chars().any(|c| {
            c.is_whitespace() || "\"'`$\\;&|<>(){}[]*?!#~".contains(c)
        });
    let mut out = String::with_capacity(word.len());
    let mut held_link = false;
    let mut chars = word.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.peek() {
            Some('%') => {
                chars.next();
                out.push_str("%%");
            }
            Some('u' | 'U') => {
                let code = chars.next().unwrap_or('u');
                match url {
                    Some(url) if fillable => {
                        held_link = true;
                        out.push_str(url);
                    }
                    _ => {
                        out.push('%');
                        out.push(code);
                    }
                }
            }
            _ => out.push('%'),
        }
    }
    (out, held_link)
}

/// The program a custom browser's command names when the whole command is one
/// file: it holds a `/` and, with a leading `~` taken as `home`, `is_file`
/// says it is a file. Such a command is the program as it stands, spaces and
/// quotes included, which is what the Browse button puts in the box. `None`
/// for anything else, which is split into words. A bare word never counts,
/// so it cannot match a file of that name in the folder Silo started from.
fn program_words(command: &str, home: &Path, is_file: impl Fn(&Path) -> bool) -> Option<String> {
    if !command.contains('/') {
        return None;
    }
    let program = match command.strip_prefix('~') {
        Some(rest) if rest.starts_with('/') => format!("{}{rest}", home.display()),
        _ => command.to_string(),
    };
    is_file(Path::new(&program)).then_some(program)
}

/// A word that is `~` or starts with `~/` names the home folder, as it does in
/// a shell. `~user` and a `~` anywhere else in a word are left as they are.
fn expand_home(word: &str) -> String {
    let Some(rest) = word.strip_prefix('~') else {
        return word.to_string();
    };
    match dirs::home_dir() {
        Some(home) if rest.is_empty() || rest.starts_with('/') => {
            format!("{}{rest}", home.display())
        }
        _ => word.to_string(),
    }
}

pub fn launch(entry: &BrowserEntry, url: &str) -> Result<(), LaunchError> {
    let words = words(entry, Some(url))?;
    let executable = &words[0];

    let mut cmd = Command::new(executable);
    cmd.args(&words[1..]);

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }

    cmd.spawn().map_err(|e| {
        classify(&e, executable, find_on_path(executable, &path_folders()).as_deref())
    })?;

    Ok(())
}

/// What a custom browser's failure message says, when it has a message of its
/// own: the browser's name, the command or arguments as saved, and what to do
/// about it. `None` for a found browser and for a failure with no message of
/// its own, which are shown as the error text.
pub fn failure_text(entry: &BrowserEntry, error: &LaunchError) -> Option<String> {
    if !entry.desktop_file.starts_with("custom:") {
        return None;
    }
    let name = entry.display_name.as_str();
    let command = entry.exec.as_str();
    let correct_command = "Correct its command in Silo's settings.";
    Some(match error {
        LaunchError::UnclosedQuote { arguments } => format!(
            "The arguments for \"{name}\" have a quote that isn't closed, so Silo can't tell where they end: {arguments}\n\nClose the quote in its arguments in Silo's settings."
        ),
        LaunchError::UnclosedQuoteInCommand { command } => format!(
            "The command for \"{name}\" has a quote that isn't closed, so Silo can't tell where it ends: {command}\n\nClose the quote in its command in Silo's settings."
        ),
        LaunchError::NotFound { .. } => {
            format!("Silo can't find the program for \"{name}\": {command}\n\n{correct_command}")
        }
        LaunchError::NotAllowedToRun { .. } => format!(
            "Silo can't start the program for \"{name}\", as the file isn't allowed to run as a program: {command}\n\nAllow it to run as a program in the file's properties."
        ),
        LaunchError::Folder { .. } => {
            format!("The command for \"{name}\" is a folder, not a program: {command}\n\n{correct_command}")
        }
        LaunchError::NotAProgram { .. } => format!(
            "The file for \"{name}\" isn't a program this computer can run: {command}\n\n{correct_command}"
        ),
        LaunchError::Other(_) => return None,
    })
}

/// Linux's error number for a file the kernel cannot run as a program
/// (`Exec format error`); `std::io::ErrorKind` has no stable name for it.
const ENOEXEC: i32 = 8;

/// Says why starting `program` failed with `error`. `file` is what the program
/// word names on disk: the word itself when it holds a `/`, otherwise the file
/// found for it on the PATH, with `None` for a bare word that is in none of
/// its folders. A permission failure that is neither a folder
/// nor a file with no execute bit at all is left as the system's own message,
/// because none of the specific messages would be true of it.
pub fn classify(error: &io::Error, program: &str, file: Option<&Path>) -> LaunchError {
    let message = format!("failed to launch {program}: {error}");
    let program = program.to_string();
    if error.kind() == io::ErrorKind::NotFound {
        // The system also reports a missing file when a script exists but the
        // interpreter named on its `#!` line does not, so the program is only
        // called missing when nothing is there.
        if file.is_some_and(Path::exists) {
            return LaunchError::Other(message);
        }
        return LaunchError::NotFound { program, message };
    }
    if error.raw_os_error() == Some(ENOEXEC) {
        return LaunchError::NotAProgram { program, message };
    }
    if error.kind() == io::ErrorKind::PermissionDenied {
        let file = file.unwrap_or(Path::new(""));
        if file.is_dir() {
            return LaunchError::Folder { program, message };
        }
        if file.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 == 0) {
            return LaunchError::NotAllowedToRun { program, message };
        }
    }
    LaunchError::Other(message)
}

/// Whether a custom browser's command and arguments can be split into words.
/// A command that is an existing file is the program as it stands, so a quote
/// in its name is not a fault. Returns the same two kinds `words` returns, and
/// starts nothing.
pub fn check(command: &str, args: Option<&str>) -> Result<(), LaunchError> {
    if !is_existing_file(command) && shlex::split(command).is_none() {
        return Err(LaunchError::UnclosedQuoteInCommand { command: command.to_string() });
    }
    match args {
        Some(args) if shlex::split(args).is_none() => {
            Err(LaunchError::UnclosedQuote { arguments: args.to_string() })
        }
        _ => Ok(()),
    }
}

/// Whether `command` is one existing file, as `words` reads a custom browser's
/// command.
fn is_existing_file(command: &str) -> bool {
    dirs::home_dir().is_some_and(|home| program_words(command, &home, Path::is_file).is_some())
}

/// Whether the program a custom browser's command runs is certainly not there:
/// a word with a `/` that names nothing, or a bare word in none of `folders`.
/// A folder counts as there. A command that cannot be split is not reported,
/// as `check` reports it.
pub fn program_is_missing(command: &str, folders: &[PathBuf]) -> bool {
    if is_existing_file(command) {
        return false;
    }
    let Some(word) = shlex::split(command).and_then(|words| words.into_iter().next()) else {
        return false;
    };
    let program = expand_home(&word);
    if program.contains('/') {
        !Path::new(&program).exists()
    } else {
        find_on_path(&program, folders).is_none()
    }
}

/// The folders of the PATH, in order.
pub fn path_folders() -> Vec<PathBuf> {
    std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default()
}

/// The file a program word runs: a word with a `/` is a path, any other is
/// looked for in `folders`, as a command is run. `None` when a bare word is in
/// none of them.
pub fn find_on_path(word: &str, folders: &[PathBuf]) -> Option<PathBuf> {
    if word.contains('/') {
        return Some(PathBuf::from(word));
    }
    folders.iter().map(|folder| folder.join(word)).find(|candidate| candidate.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(exec: &str, args: Option<&str>) -> BrowserEntry {
        BrowserEntry {
            desktop_file: "custom:Work".into(),
            display_name: "Work".into(),
            icon: String::new(),
            profile_args: args.map(Into::into),
            exec: exec.into(),
            old_args: Vec::new(),
            default_profile: false,
            partial: false,
        }
    }

    #[test]
    fn the_link_goes_where_the_exec_line_puts_it_or_last() {
        let desktop = entry("firefox --new-window %u", Some("--profile '/p/a b'"));
        assert_eq!(
            words(&desktop, Some("https://x.org/")).unwrap(),
            ["firefox", "--new-window", "https://x.org/", "--profile", "/p/a b"]
        );

        let custom = entry("/opt/b/browser", Some("--profile \"/p/a b\""));
        assert_eq!(
            words(&custom, Some("https://x.org/")).unwrap(),
            ["/opt/b/browser", "--profile", "/p/a b", "https://x.org/"]
        );
    }

    #[test]
    fn without_a_link_the_words_have_none() {
        let desktop = entry("firefox %u", Some("--profile /p/a"));
        assert_eq!(words(&desktop, None).unwrap(), ["firefox", "--profile", "/p/a"]);
        let custom = entry("firefox", Some("--profile /p/a"));
        assert_eq!(words(&custom, None).unwrap(), ["firefox", "--profile", "/p/a"]);
    }

    #[test]
    fn field_codes_other_than_the_link_are_dropped() {
        let desktop = entry("browser %f %i %c %k", None);
        assert_eq!(words(&desktop, Some("https://x.org/")).unwrap(), ["browser", "https://x.org/"]);
    }

    #[test]
    fn a_link_field_code_inside_an_argument_is_replaced_by_the_link() {
        let url = Some("https://x.org/");
        let app = entry("chromium --app=%u", None);
        assert_eq!(words(&app, url).unwrap(), ["chromium", "--app=https://x.org/"]);
        let app = entry("chromium --app=%U", None);
        assert_eq!(words(&app, url).unwrap(), ["chromium", "--app=https://x.org/"]);
    }

    #[test]
    fn the_link_is_added_last_only_when_no_argument_held_a_link_code() {
        let url = Some("https://x.org/");
        let both = entry("b %u --also=%U --last", None);
        assert_eq!(
            words(&both, url).unwrap(),
            ["b", "https://x.org/", "--also=https://x.org/", "--last"]
        );
        let none = entry("b --new-window", None);
        assert_eq!(words(&none, url).unwrap(), ["b", "--new-window", "https://x.org/"]);
    }

    #[test]
    fn a_field_code_in_the_program_word_is_never_expanded() {
        let url = Some("https://x.org/");
        let custom = entry("/opt/%u/browser --x", None);
        assert_eq!(words(&custom, url).unwrap(), ["/opt/%u/browser", "--x", "https://x.org/"]);
    }

    #[test]
    fn a_program_file_with_a_field_code_in_its_path_still_gets_the_link() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir(temp.path().join("with%upercent")).unwrap();
        let file = file_with_mode(&temp.path().join("with%upercent"), "browser", b"#!/bin/sh\n", 0o755);
        let custom = entry(&file, None);
        assert_eq!(words(&custom, Some("https://x.org/")).unwrap(), [file, "https://x.org/".to_string()]);
    }

    #[test]
    fn an_escaped_percent_is_not_a_field_code_and_the_link_is_still_added() {
        let custom = entry("b --p=%%u", None);
        assert_eq!(words(&custom, Some("https://x.org/")).unwrap(), ["b", "--p=%%u", "https://x.org/"]);
    }

    #[test]
    fn the_link_is_put_in_once_and_never_searched_for_field_codes() {
        let custom = entry("b --app=%u", None);
        assert_eq!(
            words(&custom, Some("https://x.org/%u")).unwrap(),
            ["b", "--app=https://x.org/%u"]
        );
    }

    #[test]
    fn a_link_is_never_put_into_text_a_program_would_run() {
        let url = Some("https://x.org/?a=$(touch x)&b=1");
        let shell = entry("sh -c \"mybrowser %u\"", None);
        let link = "https://x.org/?a=$(touch x)&b=1";
        assert_eq!(words(&shell, url).unwrap(), ["sh", "-c", "mybrowser %u", link]);
        let plain = entry("b app=%u --a=$HOME/%u", None);
        assert_eq!(words(&plain, url).unwrap(), ["b", "app=%u", "--a=$HOME/%u", link]);
    }

    #[test]
    fn a_flag_with_a_link_code_after_an_equals_sign_gets_the_link() {
        let url = Some("https://x.org/?a=1&b=2");
        assert_eq!(words(&entry("b -app=%u", None), url).unwrap(), ["b", "-app=https://x.org/?a=1&b=2"]);
        assert_eq!(
            words(&entry("b --url=%u --x", None), url).unwrap(),
            ["b", "--url=https://x.org/?a=1&b=2", "--x"]
        );
    }

    #[test]
    fn without_a_link_a_code_inside_an_argument_is_left_as_written() {
        let custom = entry("b --app=%u %u --x", None);
        assert_eq!(words(&custom, None).unwrap(), ["b", "--app=%u", "--x"]);
    }

    #[test]
    fn a_line_with_nothing_or_bad_quoting_is_refused() {
        assert!(words(&entry("", None), None).is_err());
        assert!(words(&entry("browser 'unclosed", None), None).is_err());
        assert!(words(&entry("browser", Some("--profile 'unclosed")), None).is_err());
    }

    #[test]
    fn arguments_with_an_unclosed_quote_are_returned_as_saved() {
        let custom = entry("browser", Some("--profile 'unclosed"));
        assert_eq!(
            words(&custom, None),
            Err(LaunchError::UnclosedQuote { arguments: "--profile 'unclosed".into() })
        );
        assert_eq!(launch(&custom, "https://x.org/").unwrap_err().to_string(), "invalid arguments");
    }

    #[test]
    fn a_program_that_does_not_exist_is_not_found() {
        let _one = one_start_at_a_time();
        let custom = entry("/nonexistent/folder/browser", None);
        match launch(&custom, "https://x.org/") {
            Err(LaunchError::NotFound { program, message }) => {
                assert_eq!(program, "/nonexistent/folder/browser");
                assert!(message.starts_with("failed to launch /nonexistent/folder/browser: "));
            }
            other => panic!("expected NotFound, got {other:?}"),
        }
    }

    #[test]
    fn a_command_with_an_unclosed_quote_is_returned_as_saved() {
        let custom = entry("\"/opt/My 'Apps/b", None);
        assert_eq!(
            words(&custom, None),
            Err(LaunchError::UnclosedQuoteInCommand { command: "\"/opt/My 'Apps/b".into() })
        );
        assert_eq!(launch(&custom, "https://x.org/").unwrap_err().to_string(), "invalid Exec line");
    }

    /// A program written and started by one test can be held open by a process
    /// another test starts at the same moment, which fails the start with
    /// "Text file busy". Tests that start programs take this first.
    static STARTING: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn one_start_at_a_time() -> std::sync::MutexGuard<'static, ()> {
        STARTING.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn file_with_mode(folder: &Path, name: &str, bytes: &[u8], mode: u32) -> String {
        let path = folder.join(name);
        std::fs::write(&path, bytes).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn a_script_whose_interpreter_is_missing_is_not_called_a_missing_program() {
        let _one = one_start_at_a_time();
        let temp = tempfile::tempdir().unwrap();
        let file = file_with_mode(temp.path(), "browser", b"#!/nonexistent/interpreter\n", 0o755);
        assert!(matches!(launch(&entry(&file, None), "https://x.org/"), Err(LaunchError::Other(_))));
    }

    #[test]
    fn a_folder_is_told_as_a_folder() {
        let _one = one_start_at_a_time();
        let temp = tempfile::tempdir().unwrap();
        for folder in ["/", temp.path().to_str().unwrap()] {
            match launch(&entry(folder, None), "https://x.org/") {
                Err(LaunchError::Folder { program, .. }) => assert_eq!(program, folder),
                other => panic!("expected Folder for {folder}, got {other:?}"),
            }
        }
    }

    #[test]
    fn a_file_without_permission_to_run_is_not_allowed_to_run() {
        let _one = one_start_at_a_time();
        let temp = tempfile::tempdir().unwrap();
        let file = file_with_mode(temp.path(), "browser", b"#!/bin/sh\n", 0o644);
        match launch(&entry(&file, None), "https://x.org/") {
            Err(LaunchError::NotAllowedToRun { program, .. }) => assert_eq!(program, file),
            other => panic!("expected NotAllowedToRun, got {other:?}"),
        }
    }

    #[test]
    fn a_runnable_file_that_is_not_a_program_is_not_a_program() {
        let _one = one_start_at_a_time();
        let temp = tempfile::tempdir().unwrap();
        let file = file_with_mode(temp.path(), "browser", b"not a program\n", 0o755);
        match launch(&entry(&file, None), "https://x.org/") {
            Err(LaunchError::NotAProgram { program, .. }) => assert_eq!(program, file),
            other => panic!("expected NotAProgram, got {other:?}"),
        }
    }

    #[test]
    fn a_permission_failure_that_is_neither_a_folder_nor_a_file_without_execute_is_other() {
        let denied = io::Error::from_raw_os_error(13);
        let temp = tempfile::tempdir().unwrap();
        // An executable file, for instance on a drive mounted without permission to run programs.
        let file = file_with_mode(temp.path(), "browser", b"#!/bin/sh\n", 0o755);
        assert!(matches!(classify(&denied, &file, Some(Path::new(&file))), LaunchError::Other(_)));
        // A bare word that is on no PATH folder.
        assert!(matches!(classify(&denied, "nosuchbrowser", None), LaunchError::Other(_)));
        // Another error altogether.
        let other = io::Error::from_raw_os_error(5);
        assert!(matches!(classify(&other, &file, Some(Path::new(&file))), LaunchError::Other(_)));
    }

    #[test]
    fn a_bare_word_on_no_path_folder_is_not_found_even_if_the_current_folder_has_a_file_of_that_name() {
        assert!(Path::new("Cargo.toml").is_file());
        let missing = io::Error::from_raw_os_error(2);
        assert!(matches!(classify(&missing, "Cargo.toml", None), LaunchError::NotFound { .. }));
    }

    #[test]
    fn a_bare_program_word_is_checked_through_the_path() {
        let temp = tempfile::tempdir().unwrap();
        file_with_mode(temp.path(), "mybrowser", b"#!/bin/sh\n", 0o644);
        let folders = [temp.path().to_path_buf()];
        let denied = io::Error::from_raw_os_error(13);
        let file = find_on_path("mybrowser", &folders).unwrap();
        assert!(matches!(classify(&denied, "mybrowser", Some(&file)), LaunchError::NotAllowedToRun { .. }));
        assert_eq!(find_on_path("absent", &folders), None);
        assert_eq!(find_on_path("/a/b", &folders), Some(PathBuf::from("/a/b")));
    }

    #[test]
    fn the_old_messages_are_kept_for_the_log() {
        let message = || "failed to launch /x: boom".to_string();
        let (program, m) = ("/x".to_string(), message());
        for error in [
            LaunchError::NotFound { program: program.clone(), message: m.clone() },
            LaunchError::Folder { program: program.clone(), message: m.clone() },
            LaunchError::NotAllowedToRun { program: program.clone(), message: m.clone() },
            LaunchError::NotAProgram { program, message: m },
            LaunchError::Other(message()),
        ] {
            assert_eq!(error.to_string(), "failed to launch /x: boom");
        }
        assert_eq!(LaunchError::UnclosedQuote { arguments: "a".into() }.to_string(), "invalid arguments");
        assert_eq!(LaunchError::UnclosedQuoteInCommand { command: "a".into() }.to_string(), "invalid Exec line");
        assert_eq!(words(&entry("", None), None).unwrap_err().to_string(), "empty Exec line");
    }

    #[test]
    fn each_failure_classify_names_keeps_the_system_message_in_the_log() {
        let temp = tempfile::tempdir().unwrap();
        let plain = file_with_mode(temp.path(), "plain", b"#!/bin/sh\n", 0o644);
        let cases = [
            (io::Error::from(io::ErrorKind::NotFound), "/nowhere/b".to_string(), None),
            (io::Error::from(io::ErrorKind::PermissionDenied), "/".to_string(), Some(PathBuf::from("/"))),
            (io::Error::from(io::ErrorKind::PermissionDenied), plain.clone(), Some(PathBuf::from(&plain))),
            (io::Error::from_raw_os_error(ENOEXEC), "/x/b".to_string(), None),
            (io::Error::from(io::ErrorKind::PermissionDenied), "/x/b".to_string(), None),
        ];
        let kinds = ["NotFound", "Folder", "NotAllowedToRun", "NotAProgram", "Other"];
        for ((error, program, file), kind) in cases.into_iter().zip(kinds) {
            let classified = classify(&error, &program, file.as_deref());
            assert!(format!("{classified:?}").starts_with(kind), "{kind}: {classified:?}");
            assert_eq!(classified.to_string(), format!("failed to launch {program}: {error}"));
        }
    }

    #[test]
    fn a_custom_browsers_failure_has_a_message_naming_it_and_its_command() {
        let custom = BrowserEntry { display_name: "Work".into(), ..entry("/opt/My Apps/b", Some("--profile 'x")) };
        let (program, message) = ("/opt/My Apps/b".to_string(), "m".to_string());
        let text = |e: LaunchError| failure_text(&custom, &e);
        assert_eq!(
            text(LaunchError::UnclosedQuote { arguments: "--profile 'x".into() }).unwrap(),
            "The arguments for \"Work\" have a quote that isn't closed, so Silo can't tell where they end: --profile 'x\n\nClose the quote in its arguments in Silo's settings."
        );
        assert_eq!(
            text(LaunchError::UnclosedQuoteInCommand { command: "\"/opt/b".into() }).unwrap(),
            "The command for \"Work\" has a quote that isn't closed, so Silo can't tell where it ends: \"/opt/b\n\nClose the quote in its command in Silo's settings."
        );
        assert_eq!(
            text(LaunchError::NotFound { program: program.clone(), message: message.clone() }).unwrap(),
            "Silo can't find the program for \"Work\": /opt/My Apps/b\n\nCorrect its command in Silo's settings."
        );
        assert_eq!(
            text(LaunchError::NotAllowedToRun { program: program.clone(), message: message.clone() }).unwrap(),
            "Silo can't start the program for \"Work\", as the file isn't allowed to run as a program: /opt/My Apps/b\n\nAllow it to run as a program in the file's properties."
        );
        assert_eq!(
            text(LaunchError::Folder { program: program.clone(), message: message.clone() }).unwrap(),
            "The command for \"Work\" is a folder, not a program: /opt/My Apps/b\n\nCorrect its command in Silo's settings."
        );
        assert_eq!(
            text(LaunchError::NotAProgram { program, message }).unwrap(),
            "The file for \"Work\" isn't a program this computer can run: /opt/My Apps/b\n\nCorrect its command in Silo's settings."
        );
        assert_eq!(text(LaunchError::Other("x".into())), None);
    }

    #[test]
    fn a_found_browsers_failure_has_no_message_of_its_own() {
        let found = BrowserEntry { desktop_file: "firefox.desktop".into(), ..entry("firefox", None) };
        assert_eq!(failure_text(&found, &LaunchError::NotFound { program: "firefox".into(), message: "m".into() }), None);
    }

    #[test]
    fn the_check_finds_an_unclosed_quote_in_the_arguments_or_the_command() {
        assert_eq!(
            check("/opt/b", Some("--profile 'x")),
            Err(LaunchError::UnclosedQuote { arguments: "--profile 'x".into() })
        );
        assert_eq!(
            check("\"/opt/b", None),
            Err(LaunchError::UnclosedQuoteInCommand { command: "\"/opt/b".into() })
        );
        assert_eq!(check("/opt/b", Some("--profile '/a b'")), Ok(()));
        assert_eq!(check("/opt/b", None), Ok(()));
    }

    #[test]
    fn a_command_that_is_an_existing_file_is_never_a_quote_fault() {
        let temp = tempfile::tempdir().unwrap();
        let file = file_with_mode(temp.path(), "Bob's browser", b"#!/bin/sh\n", 0o755);
        assert_eq!(check(&file, None), Ok(()));
        let absent = temp.path().join("Bob's absent").to_string_lossy().into_owned();
        assert!(check(&absent, None).is_err());
    }

    #[test]
    fn a_program_that_is_not_there_is_not_found_by_the_dialog_check() {
        let temp = tempfile::tempdir().unwrap();
        let folders = [temp.path().to_path_buf()];
        assert!(program_is_missing("/nonexistent/folder/browser", &folders));
        assert!(program_is_missing("nosuchbrowser --flag", &folders));
        assert!(program_is_missing("/nonexistent/browser --flag", &folders));
    }

    #[test]
    fn a_program_on_the_path_or_at_a_path_is_found() {
        let temp = tempfile::tempdir().unwrap();
        let file = file_with_mode(temp.path(), "mybrowser", b"#!/bin/sh\n", 0o755);
        let folders = [temp.path().to_path_buf()];
        assert!(!program_is_missing(&file, &folders));
        assert!(!program_is_missing(&format!("{file} --flag"), &folders));
        assert!(!program_is_missing("mybrowser", &folders));
        assert!(!program_is_missing("mybrowser --flag", &folders));
        // a folder counts as found: the launch message tells it apart
        assert!(!program_is_missing(temp.path().to_str().unwrap(), &folders));
    }

    #[test]
    fn the_dialog_check_does_not_report_what_it_cannot_split_or_an_empty_command() {
        assert!(program_is_missing("/nonexistent/b", &[]));
        assert!(!program_is_missing("\"/nonexistent/b", &[]));
        assert!(!program_is_missing("", &[]));
    }

    fn spaced_file() -> (tempfile::TempDir, String) {
        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir(temp.path().join("My Apps")).unwrap();
        let file = file_with_mode(&temp.path().join("My Apps"), "browser", b"#!/bin/sh\n", 0o755);
        (temp, file)
    }

    #[test]
    fn a_command_that_is_a_file_with_a_space_in_its_path_is_the_program() {
        let (_temp, file) = spaced_file();
        let custom = entry(&file, Some("--new-window"));
        assert_eq!(
            words(&custom, Some("https://x.org/")).unwrap(),
            [file, "--new-window".to_string(), "https://x.org/".to_string()]
        );
    }

    #[test]
    fn a_home_folder_path_with_a_space_is_the_program() {
        let home = Path::new("/h/fake home");
        let is_file = |p: &Path| p == Path::new("/h/fake home/My Apps/browser");
        assert_eq!(
            program_words("~/My Apps/browser", home, is_file),
            Some("/h/fake home/My Apps/browser".to_string())
        );
        assert_eq!(program_words("~/My Apps/other", home, is_file), None);
    }

    #[test]
    fn a_command_that_is_not_a_file_is_split_as_before() {
        let custom = entry("flatpak run org.x.App", None);
        assert_eq!(
            words(&custom, Some("https://x.org/")).unwrap(),
            ["flatpak", "run", "org.x.App", "https://x.org/"]
        );
        assert_eq!(program_words("/opt/My Apps/absent", Path::new("/h"), |_| false), None);
    }

    #[test]
    fn a_bare_word_is_never_taken_from_the_current_folder() {
        // `Cargo.toml` is a file in the folder the tests run in
        assert!(Path::new("Cargo.toml").is_file());
        assert_eq!(program_words("Cargo.toml", Path::new("/h"), Path::is_file), None);
        assert_eq!(words(&entry("Cargo.toml --x", None), None).unwrap(), ["Cargo.toml", "--x"]);
    }

    #[test]
    fn a_found_browser_exec_is_split_as_its_desktop_entry_says() {
        let (_temp, file) = spaced_file();
        let found = BrowserEntry { desktop_file: "browser.desktop".into(), ..entry(&file, None) };
        assert_eq!(words(&found, None).unwrap()[0], file.split(' ').next().unwrap());
    }

    #[test]
    fn a_leading_tilde_is_the_home_folder() {
        let home = dirs::home_dir().unwrap();
        let home = home.to_string_lossy();
        let custom = entry("~/Apps/browser.AppImage", Some("--profile ~/ff/a --name ~x ~"));
        assert_eq!(
            words(&custom, None).unwrap(),
            [
                format!("{home}/Apps/browser.AppImage"),
                "--profile".to_string(),
                format!("{home}/ff/a"),
                "--name".to_string(),
                "~x".to_string(),
                home.to_string(),
            ]
        );
    }
}
