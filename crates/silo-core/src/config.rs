use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BrowserRef {
    pub desktop_file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub args: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Rule {
    /// Domain pattern, optionally with path. e.g. "github.com", "*.corp.com",
    /// "github.com/gist", "github.com/gist/*"
    #[serde(alias = "domain")]
    pub pattern: String,
    /// None = exception rule (always show picker for this pattern).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser: Option<BrowserRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CustomBrowser {
    pub name: String,
    pub command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BrowserOverride {
    pub desktop_file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_args: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default)]
    pub hidden: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WindowSize {
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[derive(Default)]
pub struct Config {
    #[serde(default)]
    pub always_ask: bool,
    pub fallback_browser: Option<BrowserRef>,
    pub previous_default_browser: Option<String>,
    #[serde(default)]
    pub rules: Vec<Rule>,
    #[serde(default)]
    pub rules_suspended: bool,
    #[serde(default)]
    pub custom_browsers: Vec<CustomBrowser>,
    #[serde(default)]
    pub browser_overrides: Vec<BrowserOverride>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub browser_order: Vec<BrowserRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picker_size: Option<WindowSize>,
}


/// $XDG_CONFIG_HOME/silo/config.json
pub fn config_path() -> PathBuf {
    dirs::config_dir()
        .expect("could not determine XDG_CONFIG_HOME")
        .join("silo")
        .join("config.json")
}

pub fn exists() -> bool {
    config_path().exists()
}

pub fn load() -> Config {
    load_from(&config_path())
}

/// Tries to load a config file, returning an error if the file is missing
/// or contains invalid JSON. Use this for import validation.
pub fn try_load_from(path: &std::path::Path) -> Result<Config, String> {
    let contents = std::fs::read_to_string(path)
        .map_err(|e| format!("could not read file: {e}"))?;
    serde_json::from_str(&contents)
        .map_err(|e| format!("invalid config: {e}"))
}

/// Why the config file cannot be read as a config, if it is there, has
/// something in it and cannot. The reason names the line and column.
pub fn problem() -> Option<String> {
    problem_in(&config_path())
}

fn problem_in(path: &std::path::Path) -> Option<String> {
    match std::fs::read_to_string(path) {
        Ok(contents) if contents.trim().is_empty() => None,
        Ok(contents) => serde_json::from_str::<Config>(&contents).err().map(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => Some(e.to_string()),
    }
}

/// Returns default config if the file is missing or corrupt. A corrupt file
/// still gives its `previous_default_browser`, which uninstalling needs to
/// hand links back.
pub fn load_from(path: &std::path::Path) -> Config {
    match std::fs::read_to_string(path) {
        Ok(contents) => serde_json::from_str(&contents).unwrap_or_else(|e| {
            eprintln!("silo: failed to parse config: {e}");
            Config { previous_default_browser: previous_default_in(&contents), ..Config::default() }
        }),
        Err(_) => Config::default(),
    }
}

/// The value of `previous_default_browser` in text that is not valid JSON.
fn previous_default_in(text: &str) -> Option<String> {
    text.match_indices("\"previous_default_browser\"").find_map(|(at, key)| {
        let rest = text[at + key.len()..].trim_start().strip_prefix(':')?;
        let (value, _) = rest.trim_start().strip_prefix('"')?.split_once('"')?;
        (!value.is_empty()).then(|| value.to_string())
    })
}

pub fn save(config: &Config) -> Result<(), std::io::Error> {
    save_to(config, &config_path())
}

/// Atomic write: writes to .tmp then renames.
///
/// A config file that is there but cannot be read as a config is never
/// written over, as it holds what the user wrote and loading it gave only the
/// defaults. That fails with `ErrorKind::InvalidData` and says why. An empty
/// file is written over, as a missing one is.
pub fn save_to(config: &Config, path: &std::path::Path) -> Result<(), std::io::Error> {
    match std::fs::read_to_string(path) {
        // a file with nothing in it holds nothing to lose
        Ok(contents) if contents.trim().is_empty() => {}
        Ok(contents) => {
            if let Err(e) = serde_json::from_str::<Config>(&contents) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("invalid config: {e}"),
                ));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        // one that cannot be read cannot be told from a broken one
        Err(e) => return Err(e),
    }

    write_to(config, path)
}

/// Saves a config over the one in the config folder, even one that cannot be
/// read. For importing a file the user chose to replace their settings with.
pub fn replace(config: &Config) -> Result<(), std::io::Error> {
    replace_at(config, &config_path())
}

fn replace_at(config: &Config, path: &std::path::Path) -> Result<(), std::io::Error> {
    write_to(config, path)
}

fn write_to(config: &Config, path: &std::path::Path) -> Result<(), std::io::Error> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let json = serde_json::to_string_pretty(config)
        .map_err(std::io::Error::other)?;

    let tmp_path = path.with_extension("json.tmp");
    std::fs::write(&tmp_path, &json)?;
    std::fs::rename(&tmp_path, path)?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn default_config_serialises_to_valid_json() {
        let config = Config::default();
        let json = serde_json::to_string_pretty(&config).unwrap();
        let parsed: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(config, parsed);
    }

    #[test]
    fn config_with_rules_round_trips() {
        let config = Config {
            always_ask: true,
            fallback_browser: Some(BrowserRef {
                desktop_file: "firefox.desktop".to_string(),
                args: Some("-P default".to_string()),
            }),
            previous_default_browser: Some("chromium.desktop".to_string()),
            rules: vec![Rule {
                pattern: "github.com".to_string(),
                browser: Some(BrowserRef {
                    desktop_file: "vivaldi-stable.desktop".to_string(),
                    args: Some("--profile-directory=Profile 1".to_string()),
                }),
            }],
            ..Config::default()
        };
        let json = serde_json::to_string_pretty(&config).unwrap();
        let parsed: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(config, parsed);
    }

    #[test]
    fn args_none_omitted_from_json() {
        let browser = BrowserRef {
            desktop_file: "firefox.desktop".to_string(),
            args: None,
        };
        let json = serde_json::to_string(&browser).unwrap();
        assert!(!json.contains("args"));
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");

        let config = Config {
            always_ask: true,
            fallback_browser: None,
            previous_default_browser: None,
            rules: vec![Rule {
                pattern: "example.com".to_string(),
                browser: Some(BrowserRef {
                    desktop_file: "firefox.desktop".to_string(),
                    args: None,
                }),
            }],
            ..Config::default()
        };

        save_to(&config, &path).unwrap();
        let loaded = load_from(&path);
        assert_eq!(config, loaded);
    }

    #[test]
    fn load_missing_file_returns_default() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("nonexistent.json");
        let config = load_from(&path);
        assert_eq!(config, Config::default());
    }

    #[test]
    fn save_creates_parent_directories() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("nested").join("dir").join("config.json");
        save_to(&Config::default(), &path).unwrap();
        assert!(path.exists());
    }

    #[test]
    fn save_is_atomic() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");

        save_to(&Config::default(), &path).unwrap();
        let config2 = Config {
            always_ask: true,
            ..Config::default()
        };
        save_to(&config2, &path).unwrap();

        let loaded = load_from(&path);
        assert!(loaded.always_ask);

        // no .tmp left behind
        assert!(!dir.path().join("config.json.tmp").exists());
    }

    #[test]
    fn a_config_that_cannot_be_read_is_not_written_over() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        let broken = r#"{"rules": ["#;
        std::fs::write(&path, broken).unwrap();

        // what every handler does: load (the defaults), change, save
        let mut config = load_from(&path);
        config.always_ask = true;
        let refused = save_to(&config, &path).unwrap_err();

        assert_eq!(refused.kind(), std::io::ErrorKind::InvalidData);
        assert!(refused.to_string().contains("invalid config"), "{refused}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
        assert!(!dir.path().join("config.json.tmp").exists());
    }

    #[test]
    fn replacing_writes_over_a_config_that_cannot_be_read() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        std::fs::write(&path, "{ half").unwrap();
        let config = Config { always_ask: true, ..Config::default() };

        replace_at(&config, &path).unwrap();

        assert_eq!(load_from(&path), config);
    }

    #[test]
    fn an_empty_config_file_is_written_over_like_a_missing_one() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        let config = Config { always_ask: true, ..Config::default() };

        for empty in ["", " \n\t\n"] {
            std::fs::write(&path, empty).unwrap();
            assert_eq!(problem_in(&path), None);
            save_to(&config, &path).unwrap();
            assert_eq!(load_from(&path), config);
        }
    }

    #[test]
    fn the_problem_with_a_config_file_names_the_place() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        assert_eq!(problem_in(&path), None);

        std::fs::write(&path, "{\"rules\": [").unwrap();
        let why = problem_in(&path).unwrap();
        assert!(why.contains("line 1 column 11"), "{why}");

        save_to(&Config::default(), &dir.path().join("other.json")).unwrap();
        assert_eq!(problem_in(&dir.path().join("other.json")), None);
    }

    #[test]
    fn a_config_that_is_fixed_saves_again() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        std::fs::write(&path, "{ half").unwrap();
        assert!(save_to(&Config::default(), &path).is_err());

        std::fs::write(&path, "{}").unwrap();
        let config = Config { always_ask: true, ..Config::default() };
        save_to(&config, &path).unwrap();

        assert_eq!(load_from(&path), config);
    }

    #[test]
    fn the_earlier_default_is_read_from_a_file_with_a_mistake_in_it() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        let loaded = |text: &str| {
            std::fs::write(&path, text).unwrap();
            load_from(&path).previous_default_browser
        };

        // a comma too many
        let found = loaded("{\"previous_default_browser\": \"x.desktop\", \"rules\": [],}");
        assert_eq!(found.as_deref(), Some("x.desktop"));
        let found = loaded("{ half\n  \"previous_default_browser\" :\n \"y.desktop\"");
        assert_eq!(found.as_deref(), Some("y.desktop"));

        assert_eq!(loaded("{\"previous_default_browser\": null,}"), None);
        assert_eq!(loaded("{\"previous_default_browser\": \"\",}"), None);
        assert_eq!(loaded("{\"previous_default_browser\": \"cut.off"), None);
        assert_eq!(loaded("{ half"), None);
    }

    #[test]
    fn old_config_with_domain_field_loads() {
        let json = r#"{
            "always_ask": false,
            "remember_choice": true,
            "fallback_browser": null,
            "previous_default_browser": null,
            "rules": [{
                "domain": "github.com",
                "browser": {
                    "desktop_file": "firefox.desktop"
                }
            }]
        }"#;
        let config: Config = serde_json::from_str(json).unwrap();
        assert_eq!(config.rules[0].pattern, "github.com");
        assert!(config.rules[0].browser.is_some());
    }

    #[test]
    fn exception_rule_has_null_browser() {
        let rule = Rule {
            pattern: "example.com".to_string(),
            browser: None,
        };
        let json = serde_json::to_string(&rule).unwrap();
        assert!(!json.contains("browser"));
        let parsed: Rule = serde_json::from_str(&json).unwrap();
        assert!(parsed.browser.is_none());
    }
}
