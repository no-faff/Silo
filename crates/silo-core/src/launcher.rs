use crate::browser::BrowserEntry;
use std::process::Command;

/// The program and arguments that open `url` in the browser, in the order they
/// are run, with a leading `~` in a word taken as the home folder. Without a
/// link, the same words with the link left out.
pub fn words(entry: &BrowserEntry, url: Option<&str>) -> Result<Vec<String>, String> {
    let parts = shlex::split(&entry.exec).ok_or("invalid Exec line")?;
    if parts.is_empty() {
        return Err("empty Exec line".to_string());
    }

    let mut words = vec![expand_home(&parts[0])];

    for part in &parts[1..] {
        match part.as_str() {
            "%u" | "%U" => words.extend(url.map(String::from)),
            "%f" | "%F" | "%i" | "%c" | "%k" => continue,
            other => words.push(expand_home(other)),
        }
    }

    if let Some(ref args) = entry.profile_args {
        let parsed = shlex::split(args).ok_or("invalid arguments")?;
        words.extend(parsed.iter().map(|word| expand_home(word)));
    }

    if !entry.exec.contains("%u") && !entry.exec.contains("%U") {
        words.extend(url.map(String::from));
    }

    Ok(words)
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

pub fn launch(entry: &BrowserEntry, url: &str) -> Result<(), String> {
    let words = words(entry, Some(url))?;
    let executable = &words[0];

    let mut cmd = Command::new(executable);
    cmd.args(&words[1..]);

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }

    cmd.spawn()
        .map_err(|e| format!("failed to launch {executable}: {e}"))?;

    Ok(())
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
    fn a_line_with_nothing_or_bad_quoting_is_refused() {
        assert!(words(&entry("", None), None).is_err());
        assert!(words(&entry("browser 'unclosed", None), None).is_err());
        assert!(words(&entry("browser", Some("--profile 'unclosed")), None).is_err());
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
