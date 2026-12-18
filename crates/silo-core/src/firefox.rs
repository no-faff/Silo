//! Finding the profiles of Firefox and the browsers built on it.
//!
//! A profile comes from one of two places: a section of `profiles.ini`, or,
//! for profiles made in the browser's own profile manager, a row in the
//! database of the group that one of those sections belongs to.

use configparser::ini::Ini;
use std::path::{Component, Path, PathBuf};

/// One profile that can be opened.
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub name: String,
    /// The profile folder as the browser itself sees it.
    pub dir: PathBuf,
    /// The `-P <name>` args that Silo 1.2 saved for this profile.
    pub old_args: Vec<String>,
    /// Whether this is the profile the browser opens when not told which.
    pub is_default: bool,
    /// Set when the browser's profiles could not all be read.
    pub partial: bool,
}

impl Profile {
    /// The args that open this profile. `-P <name>` cannot reach a profile
    /// made in the profile manager, so the folder is given instead.
    pub fn launch_args(&self) -> String {
        let dir = self.dir.to_string_lossy();
        format!("--profile {}", quote(&dir))
    }
}

fn quote(s: &str) -> std::borrow::Cow<'_, str> {
    shlex::try_quote(s).unwrap_or(std::borrow::Cow::Borrowed(s))
}

/// How a browser was installed, which decides where its files are.
#[derive(Debug, Clone, PartialEq)]
pub enum Install {
    Native,
    Flatpak(String),
    Snap(String),
}

/// The folders to look in.
pub struct Places<'a> {
    pub home: &'a Path,
    pub config_home: &'a Path,
    /// Firefox's `MOZ_LEGACY_HOME=1`.
    pub legacy_home: bool,
}

pub fn install_of(exec: &str) -> Install {
    let tokens = shlex::split(exec).unwrap_or_default();

    // the launcher Flatpak puts on the PATH is named after the app
    if let Some(app) = tokens
        .iter()
        .find(|t| t.contains("/flatpak/exports/bin/"))
        .and_then(|t| Path::new(t).file_name())
    {
        return Install::Flatpak(app.to_string_lossy().into_owned());
    }

    let flatpak = tokens
        .iter()
        .position(|t| Path::new(t).file_name().is_some_and(|n| n == "flatpak"));
    if let Some(at) = flatpak {
        let rest: Vec<&String> = tokens[at + 1..].iter().skip_while(|t| *t != "run").skip(1).collect();
        // an app ID has dots, which tells it from the value of `--command <name>`
        let app = rest
            .iter()
            .find(|t| !t.starts_with('-') && t.matches('.').count() >= 2)
            .or_else(|| rest.iter().find(|t| !t.starts_with('-')));
        if let Some(app) = app {
            return Install::Flatpak((*app).clone());
        }
    }

    // /snap/bin, or /var/lib/snapd/snap/bin on Fedora, Arch and others. The
    // command there is the snap's name, or name.app, and may be one word of a
    // shell command that is itself one token, where a PATH setting can name
    // the folder before the command does
    let snap = tokens.iter().find_map(|t| {
        t.match_indices("/snap/bin/").find_map(|(at, folder)| {
            let after = &t[at + folder.len()..];
            let end = after
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
                .unwrap_or(after.len());
            let (name, rest) = after.split_at(end);
            // a folder in a PATH setting is followed by the `:` before the next
            // one, and a folder under /snap/bin by a `/`. A command's name can
            // be followed by its app's name or anything a shell puts after it
            let folder = rest.starts_with([':', '/']);
            (!name.is_empty() && !folder).then_some(name)
        })
    });
    if let Some(name) = snap {
        return Install::Snap(name.to_string());
    }

    Install::Native
}

/// Where a browser keeps `profiles.ini`: the folder under the home directory
/// it has always used and, if it has since moved, the one under the config
/// directory.
struct Folders {
    old: &'static str,
    new: Option<&'static str>,
    /// What makes the browser stay with the old folder.
    old_marker: &'static str,
}

fn folders(desktop_id: &str) -> Option<Folders> {
    let id = desktop_id.to_lowercase();
    let folders = |old, new, old_marker| Some(Folders { old, new, old_marker });
    if id.contains("firefox") {
        folders(".mozilla/firefox", Some("mozilla/firefox"), "")
    } else if id.contains("librewolf") {
        folders(".librewolf", Some("librewolf/librewolf"), "profiles.ini")
    } else if id.contains("waterfox") {
        folders(".waterfox", None, "")
    } else if id.contains("floorp") {
        folders(".floorp", Some("floorp"), "")
    } else if id.contains("zen") {
        folders(".zen", Some("zen"), "")
    } else if id.contains("mullvad") {
        folders(".mullvad-browser/.mullvad/mullvadbrowser", None, "")
    } else {
        None
    }
}

/// The folder holding `profiles.ini`, chosen the way the browser chooses it.
pub fn profile_root(desktop_id: &str, install: &Install, places: &Places) -> Option<PathBuf> {
    let folders = folders(desktop_id)?;

    let (home, config_home, legacy_home) = match install {
        Install::Native => (
            places.home.to_path_buf(),
            places.config_home.to_path_buf(),
            places.legacy_home,
        ),
        Install::Flatpak(app) => {
            let home = places.home.join(".var/app").join(app);
            let config_home = home.join("config");
            (home, config_home, false)
        }
        // Mozilla's snap, named firefox, sets HOME to its common folder and
        // MOZ_LEGACY_HOME itself. A second copy of a snap is named name_key
        Install::Snap(name) if name.split('_').next() == Some("firefox") => {
            let home = places.home.join("snap").join(name).join("common");
            let config_home = home.join(".config");
            (home, config_home, true)
        }
        // any other snap has the HOME snapd gives it
        Install::Snap(name) => {
            let home = places.home.join("snap").join(name).join("current");
            let config_home = home.join(".config");
            (home, config_home, false)
        }
    };

    let old = home.join(folders.old);
    match folders.new {
        Some(new) if !legacy_home && !old.join(folders.old_marker).exists() => {
            Some(config_home.join(new))
        }
        _ => Some(old),
    }
}

/// Resolves `..` without touching the disk, as the browser does for the paths
/// it stores.
fn tidy(path: PathBuf) -> PathBuf {
    let mut tidied = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                tidied.pop();
            }
            Component::CurDir => {}
            other => tidied.push(other),
        }
    }
    tidied
}

/// A Flatpak sandbox shows the app's saved dot folders directly under the home
/// directory, and the browser only recognises its running profile by that path.
fn inside_sandbox(dir: PathBuf, install: &Install, home: &Path) -> PathBuf {
    if let Install::Flatpak(app) = install
        && let Ok(rest) = dir.strip_prefix(home.join(".var/app").join(app))
        && rest.to_string_lossy().starts_with('.')
    {
        return home.join(rest);
    }
    dir
}

struct IniProfile {
    name: String,
    dir: PathBuf,
    store_id: Option<String>,
    marked_default: bool,
}

fn read_ini(path: &Path) -> Option<Ini> {
    let mut ini = Ini::new();
    // `#` and `;` are ordinary characters in profile names and folders
    ini.set_inline_comment_symbols(Some(&[]));
    ini.load(path).ok()?;
    Some(ini)
}

/// The `[Profile<n>]` sections, in the order of their numbers.
fn ini_profiles(ini: &Ini, root: &Path) -> Vec<IniProfile> {
    let mut sections: Vec<(u32, String)> = ini
        .sections()
        .into_iter()
        .filter_map(|s| Some((s.strip_prefix("profile")?.parse().ok()?, s)))
        .collect();
    sections.sort();

    sections
        .into_iter()
        .filter_map(|(_, section)| {
            let name = ini.get(&section, "name")?;
            let path = ini.get(&section, "path")?;
            let dir = if ini.get(&section, "isrelative").as_deref() == Some("0") {
                PathBuf::from(path)
            } else {
                root.join(path)
            };
            Some(IniProfile {
                name,
                dir: tidy(dir),
                store_id: ini.get(&section, "storeid"),
                marked_default: ini.get(&section, "default").as_deref() == Some("1"),
            })
        })
        .collect()
}

/// The profile folders the installed copies of the browser start with.
fn install_defaults(ini: &Ini, root: &Path) -> Vec<PathBuf> {
    let installs = read_ini(&root.join("installs.ini"));
    let mut found: Vec<PathBuf> = Vec::new();

    let in_profiles_ini = ini.sections().into_iter().filter(|s| s.starts_with("install"));
    let mut sections: Vec<(&Ini, String)> = in_profiles_ini.map(|s| (ini, s)).collect();
    if let Some(ref installs) = installs {
        sections.extend(installs.sections().into_iter().map(|s| (installs, s)));
    }
    sections.sort_by(|a, b| a.1.cmp(&b.1));

    for (file, section) in sections {
        if let Some(path) = file.get(&section, "default") {
            let dir = tidy(root.join(path));
            if !found.contains(&dir) {
                found.push(dir);
            }
        }
    }
    found
}

/// Which `profiles.ini` profile the browser opens when not told which.
fn default_profile(desktop_id: &str, profiles: &[IniProfile], installs: &[PathBuf]) -> Option<usize> {
    // the name each release channel gives the profile it makes for itself
    let id = desktop_id.to_lowercase();
    let channel = if id.contains("developer") || id.contains("devedition") {
        "dev-edition-default"
    } else if id.contains("nightly") {
        "default-nightly"
    } else if id.contains("beta") {
        "default-beta"
    } else if id.contains("esr") {
        "default-esr"
    } else {
        "default-release"
    };

    let installed: Vec<usize> = installs
        .iter()
        .filter_map(|dir| profiles.iter().position(|p| &p.dir == dir))
        .collect();

    installed
        .iter()
        .copied()
        .find(|&i| profiles[i].name == channel)
        .or_else(|| installed.first().copied())
        .or_else(|| profiles.iter().position(|p| p.marked_default))
        .or_else(|| (!profiles.is_empty()).then_some(0))
}

/// The args Silo 1.2 may have saved for the profile called `name`. It took `#`
/// and `;` to start a comment, so it saved such names cut off there.
fn old_args(name: &str, all: &[IniProfile]) -> Vec<String> {
    let mut args = vec![format!("-P {}", quote(name))];
    let cut = name.split(['#', ';']).next().unwrap_or_default().trim_end();
    if cut != name && !cut.is_empty() && all.iter().all(|p| p.name != cut) {
        args.push(format!("-P {}", quote(cut)));
    }
    args
}

/// The profiles of one group, oldest first.
fn read_group(database: &Path, root: &Path) -> Result<Vec<(String, PathBuf)>, rusqlite::Error> {
    use rusqlite::{Connection, OpenFlags};

    // the browser may be running and writing to this
    let db = Connection::open_with_flags(
        database,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.busy_timeout(std::time::Duration::from_secs(1))?;

    let mut query = db.prepare("SELECT name, path FROM Profiles ORDER BY id")?;
    let rows = query.query_map([], |row| {
        let name: String = row.get(0)?;
        let path: String = row.get(1)?;
        Ok((name, tidy(root.join(path))))
    })?;
    rows.collect()
}

/// Every profile of one browser. Empty if none can be found.
pub fn detect(desktop_id: &str, exec: &str, places: &Places) -> Vec<Profile> {
    let install = install_of(exec);
    let Some(root) = profile_root(desktop_id, &install, places) else {
        return Vec::new();
    };
    let Some(ini) = read_ini(&root.join("profiles.ini")) else {
        return Vec::new();
    };

    let in_ini = ini_profiles(&ini, &root);
    let default = default_profile(desktop_id, &in_ini, &install_defaults(&ini, &root));

    let saved: Vec<Vec<String>> = in_ini.iter().map(|p| old_args(&p.name, &in_ini)).collect();

    let mut found: Vec<Profile> = Vec::new();
    let mut groups_read = Vec::new();
    let mut group_failed = false;

    for (index, (profile, saved)) in in_ini.into_iter().zip(saved).enumerate() {
        let is_default = default == Some(index);

        if let Some(ref id) = profile.store_id {
            // a group already listed: this section only adds its old name
            if let Some(&(_, first)) = groups_read.iter().find(|(read, _)| read == id) {
                let first: &mut Profile = &mut found[first];
                first.old_args.extend(saved);
                first.is_default |= is_default;
                continue;
            }

            let database = root.join("Profile Groups").join(format!("{id}.sqlite"));
            match read_group(&database, &root) {
                Ok(rows) if !rows.is_empty() => {
                    // where the group's first row is listed, now or already.
                    // The saved `-P` names and the default flag go to that
                    // row, the group's original profile, and not to the row
                    // the section's Path names now: Firefox moves Path to
                    // whichever profile of the group was used last, so it is
                    // not a stable key.
                    let mut first = None;
                    for (name, dir) in rows {
                        let at = found.iter().position(|p| p.dir == dir).unwrap_or_else(|| {
                            found.push(Profile { name, dir, old_args: Vec::new(), is_default: false, partial: false });
                            found.len() - 1
                        });
                        first.get_or_insert(at);
                    }
                    if let Some(at) = first {
                        groups_read.push((id.clone(), at));
                        found[at].old_args.extend(saved);
                        found[at].is_default |= is_default;
                    }
                    continue;
                }
                result => {
                    let why = match result {
                        Err(e) => e.to_string(),
                        Ok(_) => "it lists no profiles".to_string(),
                    };
                    eprintln!(
                        "silo: could not read the profiles in {}: {why}",
                        database.display()
                    );
                    group_failed = true;
                }
            }
        }

        match found.iter_mut().find(|p| p.dir == profile.dir) {
            Some(listed) => {
                listed.old_args.extend(saved);
                listed.is_default |= is_default;
            }
            None => found.push(Profile {
                name: profile.name,
                dir: profile.dir,
                old_args: saved,
                is_default,
                partial: false,
            }),
        }
    }

    for profile in &mut found {
        profile.dir = inside_sandbox(std::mem::take(&mut profile.dir), &install, places.home);
        // with part of the list missing, saved settings must be left alone
        profile.partial = group_failed;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    const NATIVE: &str = "/usr/bin/firefox %u";
    const ID: &str = "org.mozilla.firefox.desktop";

    struct Home {
        dir: TempDir,
        config: PathBuf,
    }

    impl Home {
        fn new() -> Home {
            let dir = TempDir::new().unwrap();
            let config = dir.path().join(".config");
            Home { dir, config }
        }
        fn path(&self) -> &Path {
            self.dir.path()
        }
        fn places(&self) -> Places<'_> {
            Places { home: self.path(), config_home: &self.config, legacy_home: false }
        }
        fn write(&self, rel: &str, content: &str) {
            let path = self.path().join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
    }

    const ROOT: &str = ".config/mozilla/firefox";

    /// The layout on a machine with profile-manager profiles.
    const GROUPED_INI: &str = "\
[Profile1]
Name=default
IsRelative=1
Path=zz.default
Default=1

[Profile0]
Name=default-release
IsRelative=1
Path=aa.default-release
StoreID=c91b9e16

[General]
Version=2

[Install11457493C5A56847]
Default=aa.default-release
Locked=1
";

    fn group_db(path: &Path, rows: &[(i64, &str, &str)]) -> rusqlite::Connection {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let db = rusqlite::Connection::open(path).unwrap();
        let mode: String = db
            .query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
        db.execute_batch(
            "CREATE TABLE Profiles (id INTEGER NOT NULL, path TEXT NOT NULL UNIQUE,
             name TEXT NOT NULL, avatar TEXT NOT NULL DEFAULT '', PRIMARY KEY(id))",
        )
        .unwrap();
        for (id, dir, name) in rows {
            db.execute(
                "INSERT INTO Profiles (id, path, name) VALUES (?1, ?2, ?3)",
                rusqlite::params![id, dir, name],
            )
            .unwrap();
        }
        db
    }

    const ROWS: &[(i64, &str, &str)] = &[
        (2, "bb.Profile 1", "Fox2"),
        (1, "aa.default-release", "Original profile"),
        (3, "cc.Profile 2", "CFE"),
    ];

    fn names(profiles: &[Profile]) -> Vec<&str> {
        profiles.iter().map(|p| p.name.as_str()).collect()
    }

    fn grouped_home() -> Home {
        let home = Home::new();
        home.write(&format!("{ROOT}/profiles.ini"), GROUPED_INI);
        home
    }

    fn db_path(home: &Home) -> PathBuf {
        home.path().join(ROOT).join("Profile Groups/c91b9e16.sqlite")
    }

    #[test]
    fn group_rows_replace_the_ini_profile_that_started_the_group() {
        let home = grouped_home();
        drop(group_db(&db_path(&home), ROWS));

        let found = detect(ID, NATIVE, &home.places());

        assert_eq!(names(&found), ["Original profile", "Fox2", "CFE", "default"]);
        assert_eq!(found[1].dir, home.path().join(ROOT).join("bb.Profile 1"));
        assert_eq!(found[3].dir, home.path().join(ROOT).join("zz.default"));
    }

    #[test]
    fn group_is_read_while_the_browser_holds_it_open() {
        let home = grouped_home();
        // the rows are still in the write-ahead log while this is open
        let _open = group_db(&db_path(&home), ROWS);

        let found = detect(ID, NATIVE, &home.places());

        assert_eq!(names(&found), ["Original profile", "Fox2", "CFE", "default"]);
    }

    #[test]
    fn first_group_profile_takes_over_the_old_args_and_the_default() {
        let home = grouped_home();
        drop(group_db(&db_path(&home), ROWS));

        let found = detect(ID, NATIVE, &home.places());

        let old: Vec<String> = found.iter().map(|p| p.old_args.join("|")).collect();
        assert_eq!(old, ["-P default-release", "", "", "-P default"]);
        let defaults: Vec<bool> = found.iter().map(|p| p.is_default).collect();
        assert_eq!(defaults, [true, false, false, false]);
    }

    #[test]
    fn missing_database_lists_the_ini_profile_which_still_answers_to_its_old_args() {
        let home = grouped_home();

        let found = detect(ID, NATIVE, &home.places());

        assert_eq!(names(&found), ["default-release", "default"]);
        assert!(found.iter().all(|p| p.partial));
        assert_eq!(found[0].old_args, ["-P default-release"]);
        assert!(found[0].is_default);
    }

    #[test]
    fn unreadable_database_lists_the_ini_profile() {
        let home = grouped_home();
        home.write(&format!("{ROOT}/Profile Groups/c91b9e16.sqlite"), "not a database");

        let found = detect(ID, NATIVE, &home.places());

        assert_eq!(names(&found), ["default-release", "default"]);
        assert!(found.iter().all(|p| p.partial));
    }

    #[test]
    fn database_paths_may_be_absolute() {
        let home = grouped_home();
        drop(group_db(&db_path(&home), &[(1, "/srv/ff/one", "One")]));

        let found = detect(ID, NATIVE, &home.places());

        assert_eq!(found[0].dir, PathBuf::from("/srv/ff/one"));
    }

    #[test]
    fn ini_paths_may_be_relative_or_absolute_and_follow_section_order() {
        let home = Home::new();
        home.write(
            &format!("{ROOT}/profiles.ini"),
            "[Profile10]\nName=ten\nIsRelative=1\nPath=t.ten\n\n\
             [Profile2]\nName=two\nIsRelative=0\nPath=/srv/ff/two\n\n\
             [Profile0]\nName=zero\nIsRelative=1\nPath=../zero\n",
        );

        let found = detect(ID, NATIVE, &home.places());

        assert_eq!(names(&found), ["zero", "two", "ten"]);
        assert_eq!(found[0].dir, home.path().join(".config/mozilla/zero"));
        assert_eq!(found[1].dir, PathBuf::from("/srv/ff/two"));
        assert_eq!(found[2].dir, home.path().join(ROOT).join("t.ten"));
    }

    #[test]
    fn hash_and_semicolon_belong_to_names_and_paths() {
        let home = Home::new();
        home.write(
            &format!("{ROOT}/profiles.ini"),
            "[Profile0]\nName=Work #2; old\nIsRelative=1\nPath=x.Work #2; old\n",
        );

        let found = detect(ID, NATIVE, &home.places());

        assert_eq!(names(&found), ["Work #2; old"]);
        assert_eq!(found[0].dir, home.path().join(ROOT).join("x.Work #2; old"));
    }

    #[test]
    fn names_that_silo_1_2_cut_short_still_find_their_profile() {
        let home = Home::new();
        home.write(
            &format!("{ROOT}/profiles.ini"),
            "[Profile0]\nName=Work #2\nIsRelative=1\nPath=a.a\n\n\
             [Profile1]\nName=Home;old\nIsRelative=1\nPath=b.b\n\n\
             [Profile2]\nName=Home\nIsRelative=1\nPath=c.c\n",
        );

        let found = detect(ID, NATIVE, &home.places());

        assert_eq!(found[0].old_args, ["-P 'Work #2'", "-P Work"]);
        // a profile really called that keeps it
        assert_eq!(found[1].old_args, ["-P 'Home;old'"]);
        assert_eq!(found[2].old_args, ["-P Home"]);
    }

    #[test]
    fn launch_args_quote_the_folder() {
        let profile = Profile {
            name: "a".into(),
            dir: PathBuf::from("/home/t/ff/aa.Profile 1"),
            old_args: Vec::new(),
            is_default: false,
            partial: false,
        };
        assert_eq!(
            shlex::split(&profile.launch_args()).unwrap(),
            ["--profile", "/home/t/ff/aa.Profile 1"]
        );
    }

    #[test]
    fn default_follows_the_install_section_for_the_release_channel() {
        let home = Home::new();
        home.write(
            &format!("{ROOT}/profiles.ini"),
            "[Profile0]\nName=dev-edition-default\nIsRelative=1\nPath=d.dev\n\n\
             [Profile1]\nName=default-release\nIsRelative=1\nPath=r.rel\n\n\
             [InstallAAAA]\nDefault=d.dev\n\n[InstallBBBB]\nDefault=r.rel\n",
        );

        let release = detect(ID, NATIVE, &home.places());
        assert!(release[1].is_default && !release[0].is_default);

        let dev = detect("firefox-developer-edition.desktop", "firefox-dev %u", &home.places());
        assert!(dev[0].is_default && !dev[1].is_default);
    }

    #[test]
    fn default_is_read_from_installs_ini_when_profiles_ini_has_none() {
        let home = Home::new();
        home.write(
            &format!("{ROOT}/profiles.ini"),
            "[Profile0]\nName=a\nIsRelative=1\nPath=a.a\nDefault=1\n\n\
             [Profile1]\nName=b\nIsRelative=1\nPath=b.b\n",
        );
        home.write(&format!("{ROOT}/installs.ini"), "[CCCC]\nDefault=b.b\n");

        let found = detect(ID, NATIVE, &home.places());

        assert!(found[1].is_default && !found[0].is_default);
    }

    #[test]
    fn old_firefox_folder_wins_when_it_exists_even_without_profiles() {
        let home = grouped_home();
        let places = home.places();
        assert_eq!(
            profile_root(ID, &Install::Native, &places),
            Some(home.path().join(".config/mozilla/firefox"))
        );

        fs::create_dir_all(home.path().join(".mozilla/native-messaging-hosts")).unwrap();
        assert_eq!(
            profile_root(ID, &Install::Native, &places),
            Some(home.path().join(".config/mozilla/firefox"))
        );

        fs::create_dir_all(home.path().join(".mozilla/firefox")).unwrap();
        assert_eq!(
            profile_root(ID, &Install::Native, &places),
            Some(home.path().join(".mozilla/firefox"))
        );
    }

    #[test]
    fn legacy_home_variable_forces_the_old_folder() {
        let home = Home::new();
        let places = Places { legacy_home: true, ..home.places() };
        assert_eq!(
            profile_root(ID, &Install::Native, &places),
            Some(home.path().join(".mozilla/firefox"))
        );
    }

    #[test]
    fn forks_use_their_own_old_and_new_folders() {
        let home = Home::new();
        let places = home.places();
        let root = |id| profile_root(id, &Install::Native, &places).unwrap();
        let rel = |r: &str| home.path().join(r);

        assert_eq!(root("librewolf.desktop"), rel(".config/librewolf/librewolf"));
        assert_eq!(root("floorp.desktop"), rel(".config/floorp"));
        assert_eq!(root("zen.desktop"), rel(".config/zen"));
        assert_eq!(root("waterfox.desktop"), rel(".waterfox"));
        // Mullvad's launcher makes ~/.mullvad-browser the browser's home
        assert_eq!(
            root("mullvad-browser.desktop"),
            rel(".mullvad-browser/.mullvad/mullvadbrowser")
        );

        // LibreWolf only stays in the old folder if a profiles.ini is in it
        fs::create_dir_all(rel(".librewolf")).unwrap();
        fs::create_dir_all(rel(".floorp")).unwrap();
        fs::create_dir_all(rel(".zen")).unwrap();
        assert_eq!(root("librewolf.desktop"), rel(".config/librewolf/librewolf"));
        assert_eq!(root("floorp.desktop"), rel(".floorp"));
        assert_eq!(root("zen.desktop"), rel(".zen"));

        home.write(".librewolf/profiles.ini", "");
        assert_eq!(root("librewolf.desktop"), rel(".librewolf"));
    }

    #[test]
    fn install_kind_comes_from_the_exec_line() {
        assert_eq!(install_of(NATIVE), Install::Native);
        assert_eq!(install_of("firefox %u"), Install::Native);
        assert_eq!(
            install_of(
                "/usr/bin/flatpak run --branch=stable --command=floorp --file-forwarding one.ablaze.floorp @@u %u @@"
            ),
            Install::Flatpak("one.ablaze.floorp".into())
        );
        assert_eq!(
            install_of(
                "env BAMF_DESKTOP_FILE_HINT=/var/lib/snapd/desktop/applications/firefox_firefox.desktop /snap/bin/firefox %u"
            ),
            Install::Snap("firefox".into())
        );
    }

    #[test]
    fn a_snaps_name_is_read_from_inside_a_shell_command() {
        for exec in [
            "sh -c \"/snap/bin/firefox %u\"",
            "sh -c \"exec '/snap/bin/firefox' \\\"$@\\\"\"",
            "sh -c \"PATH=/snap/bin/:$PATH exec /snap/bin/firefox %u\"",
            "sh -c \"/snap/bin/firefox %u;true\"",
            "bash -c \"/snap/bin/firefox&&exit\"",
            "sh -c \"(/snap/bin/firefox)\"",
            "sh -c \"/snap/bin/firefox>/dev/null\"",
            "sh -c \"{ /snap/bin/firefox;}\"",
        ] {
            assert_eq!(install_of(exec), Install::Snap("firefox".into()), "{exec}");
        }
    }

    #[test]
    fn a_path_setting_that_names_snaps_folder_is_not_a_snap() {
        let exec = "env PATH=/snap/bin/:/usr/bin brave %U";
        assert_eq!(install_of(exec), Install::Native);
        let exec = "env PATH=/snap/bin/brave:/usr/bin brave %U";
        assert_eq!(install_of(exec), Install::Native);
        let exec = "env PATH=/snap/bin/:/usr/bin /snap/bin/brave %U";
        assert_eq!(install_of(exec), Install::Snap("brave".into()));
    }

    #[test]
    fn snap_and_flatpak_are_recognised_by_their_other_commands() {
        // where Fedora, Arch and others put snaps
        assert_eq!(
            install_of("/var/lib/snapd/snap/bin/firefox %u"),
            Install::Snap("firefox".into())
        );
        for exec in [
            "/var/lib/flatpak/exports/bin/org.mozilla.firefox %u",
            "/home/t/.local/share/flatpak/exports/bin/org.mozilla.firefox %u",
        ] {
            assert_eq!(install_of(exec), Install::Flatpak("org.mozilla.firefox".into()));
        }
    }

    #[test]
    fn flatpak_looks_only_in_its_own_folder_and_hands_over_the_inside_path() {
        let home = Home::new();
        let exec = "flatpak run --file-forwarding one.ablaze.floorp @@u %u @@";
        // a native Floorp's files must not be taken for the Flatpak's
        home.write(".floorp/profiles.ini", "[Profile0]\nName=native\nPath=n.n\nIsRelative=1\n");
        home.write(
            ".var/app/one.ablaze.floorp/.floorp/profiles.ini",
            "[Profile0]\nName=default\nPath=ds.default\nIsRelative=1\n",
        );

        let found = detect("one.ablaze.floorp.desktop", exec, &home.places());

        assert_eq!(names(&found), ["default"]);
        assert_eq!(found[0].dir, home.path().join(".floorp/ds.default"));
    }

    #[test]
    fn flatpak_config_folder_keeps_its_path() {
        let home = Home::new();
        home.write(
            ".var/app/org.mozilla.firefox/config/mozilla/firefox/profiles.ini",
            "[Profile0]\nName=a\nPath=a.a\nIsRelative=1\n",
        );

        let found = detect(ID, "flatpak run org.mozilla.firefox %u", &home.places());

        assert_eq!(
            found[0].dir,
            home.path().join(".var/app/org.mozilla.firefox/config/mozilla/firefox/a.a")
        );
    }

    #[test]
    fn mullvad_flatpak_hands_over_the_inside_path() {
        let home = Home::new();
        home.write(
            ".var/app/net.mullvad.MullvadBrowser/.mullvad-browser/.mullvad/mullvadbrowser/profiles.ini",
            "[Profile0]\nName=default-release\nPath=a.a\nIsRelative=1\n",
        );

        let found = detect(
            "net.mullvad.MullvadBrowser.desktop",
            "flatpak run net.mullvad.MullvadBrowser %u",
            &home.places(),
        );

        assert_eq!(
            found[0].dir,
            home.path().join(".mullvad-browser/.mullvad/mullvadbrowser/a.a")
        );
    }

    #[test]
    fn snap_firefox_uses_its_common_folder() {
        let home = Home::new();
        home.write(
            "snap/firefox/common/.mozilla/firefox/profiles.ini",
            "[Profile0]\nName=a\nPath=a.a\nIsRelative=1\n",
        );

        let found = detect(
            "firefox_firefox.desktop",
            "/snap/bin/firefox %u",
            &home.places(),
        );

        assert_eq!(
            found[0].dir,
            home.path().join("snap/firefox/common/.mozilla/firefox/a.a")
        );
    }

    #[test]
    fn a_third_partys_snap_uses_the_home_snapd_gives_it() {
        let home = Home::new();
        home.write(
            "snap/floorp/current/.floorp/profiles.ini",
            "[Profile0]\nName=a\nPath=a.a\nIsRelative=1\n",
        );

        let found = detect("floorp_floorp.desktop", "/snap/bin/floorp %u", &home.places());

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].dir, home.path().join("snap/floorp/current/.floorp/a.a"));
    }

    #[test]
    fn a_third_partys_snap_has_nothing_in_common() {
        let home = Home::new();
        home.write(
            "snap/floorp/common/.floorp/profiles.ini",
            "[Profile0]\nName=a\nPath=a.a\nIsRelative=1\n",
        );

        let found = detect("floorp_floorp.desktop", "/snap/bin/floorp %u", &home.places());

        assert!(found.is_empty(), "{}", found[0].dir.display());
    }

    #[test]
    fn a_second_copy_of_mozillas_snap_uses_its_own_common_folder() {
        let home = Home::new();
        home.write(
            "snap/firefox_work/common/.mozilla/firefox/profiles.ini",
            "[Profile0]\nName=a\nPath=a.a\nIsRelative=1\n",
        );

        let found = detect("firefox_work_firefox.desktop", "/snap/bin/firefox_work %u", &home.places());

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].dir, home.path().join("snap/firefox_work/common/.mozilla/firefox/a.a"));
    }
}
