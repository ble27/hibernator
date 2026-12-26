//! Parse and validate hibernator settings.

use std::collections::{BTreeMap, HashSet};
use std::fmt;

use serde::Deserialize;
use toml::Spanned;
use toml::Value;

use crate::limits::{
    DEFAULT_IDLE_MINUTES_CRITICAL, DEFAULT_IDLE_MINUTES_HIGH, DEFAULT_IDLE_MINUTES_TIGHT,
    MIN_IDLE_MINUTES,
};

/// Default settings file, with every app commented out.
pub const DEFAULT_CONFIG_TOML: &str = include_str!("../assets/default-config.toml");

const LATER_KEYS: &[&str] = &[
    "ask_with",
    "slow",
    "quit",
    "restores_session",
    "freeze",
    "sync_every",
    "sync_for",
];

const IDLE_KEYS: &[&str] = &["tight", "high", "critical"];

const APP_KEYS: &[&str] = &[
    "id",
    "name",
    "idle_minutes",
    "idle_terminal",
    "ignore_programs",
];

/// Bundle IDs that must not be listed.
const FORBIDDEN_APP_IDS: &[&str] = &[
    "com.apple.finder",
    "com.apple.dock",
    "com.apple.loginwindow",
    "com.apple.controlcenter",
    "com.apple.systempreferences",
    "com.apple.ActivityMonitor",
    "com.apple.Terminal",
    "com.googlecode.iterm2",
    "net.kovidgoyal.kitty",
    "org.alacritty",
    "io.alacritty",
    "co.zeit.hyper",
    "com.github.wez.wezterm",
    "dev.warp.Warp-Stable",
    "com.mitchellh.ghostty",
];

/// One settings mistake, with the line it is on.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConfigError {
    /// 1-based line number in the settings file.
    pub line: usize,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

/// The only mode in this version.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    DryRun,
}

/// How long an app must be idle at each memory level, in minutes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IdleMinutes {
    pub tight: u32,
    pub high: u32,
    pub critical: u32,
}

impl Default for IdleMinutes {
    fn default() -> Self {
        Self {
            tight: DEFAULT_IDLE_MINUTES_TIGHT,
            high: DEFAULT_IDLE_MINUTES_HIGH,
            critical: DEFAULT_IDLE_MINUTES_CRITICAL,
        }
    }
}

/// Whether an idle terminal keeps VS Code awake.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum IdleTerminal {
    #[default]
    Keep,
    Allow,
}

/// One listed app.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppConfig {
    pub id: String,
    pub name: String,
    /// Resolved idle times: global values with any per-app override applied.
    pub idle_minutes: IdleMinutes,
    pub idle_terminal: IdleTerminal,
    pub ignore_programs: Vec<String>,
}

/// Validated settings.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Config {
    pub mode: Mode,
    pub idle_minutes: IdleMinutes,
    pub apps: Vec<AppConfig>,
}

impl Config {
    /// Parse and validate a settings file. Collects every mistake it can.
    pub fn parse(source: &str) -> Result<Self, Vec<ConfigError>> {
        let raw: RawConfig = match toml::from_str(source) {
            Ok(raw) => raw,
            Err(err) => {
                let line = err
                    .span()
                    .map(|span| line_at(source, span.start))
                    .unwrap_or(1);
                return Err(vec![ConfigError {
                    line,
                    message: err.message().to_string(),
                }]);
            }
        };

        let mut errors = Vec::new();
        let config = validate(source, raw, &mut errors);
        if errors.is_empty() {
            Ok(config)
        } else {
            Err(errors)
        }
    }
}

#[derive(Debug, Deserialize)]
struct RawConfig {
    mode: Option<Spanned<Value>>,
    idle_minutes: Option<Spanned<Value>>,
    #[serde(rename = "app")]
    apps: Option<Spanned<Value>>,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}

fn validate(source: &str, raw: RawConfig, errors: &mut Vec<ConfigError>) -> Config {
    reject_unknown_and_later(source, &raw.extra, errors);

    let mode = match raw.mode {
        None => Mode::DryRun,
        Some(value) => parse_mode(source, &value, errors),
    };

    let idle_minutes = match raw.idle_minutes {
        None => IdleMinutes::default(),
        Some(value) => {
            let span = table_section_span(source, "[idle_minutes]").unwrap_or_else(|| value.span());
            let spanned = Spanned::new(span, value.get_ref().clone());
            parse_idle_minutes(source, &spanned, IdleMinutes::default(), false, errors)
        }
    };

    let apps = match raw.apps {
        None => Vec::new(),
        Some(value) => parse_apps(source, &value, idle_minutes, errors),
    };

    Config {
        mode,
        idle_minutes,
        apps,
    }
}

fn parse_mode(source: &str, value: &Spanned<Value>, errors: &mut Vec<ConfigError>) -> Mode {
    let line = line_at(source, value.span().start);
    match value.get_ref().as_str() {
        Some("dry-run") => Mode::DryRun,
        Some("active") => {
            errors.push(ConfigError {
                line,
                message: "not available in this version".to_string(),
            });
            Mode::DryRun
        }
        Some(other) => {
            errors.push(ConfigError {
                line,
                message: format!("bad value for mode: {other:?}; the only value is \"dry-run\""),
            });
            Mode::DryRun
        }
        None => {
            errors.push(ConfigError {
                line,
                message: "mode must be a string".to_string(),
            });
            Mode::DryRun
        }
    }
}

fn parse_idle_minutes(
    source: &str,
    value: &Spanned<Value>,
    base: IdleMinutes,
    partial: bool,
    errors: &mut Vec<ConfigError>,
) -> IdleMinutes {
    let line = line_at(source, value.span().start);
    let Some(table) = value.get_ref().as_table() else {
        errors.push(ConfigError {
            line,
            message: "idle_minutes must be a table".to_string(),
        });
        return base;
    };

    let mut idle = base;
    for (key, item) in table {
        let item_line = find_key_line(source, key, &value.span()).unwrap_or(line);
        if LATER_KEYS.contains(&key.as_str()) {
            errors.push(ConfigError {
                line: item_line,
                message: "not available in this version".to_string(),
            });
            continue;
        }
        if !IDLE_KEYS.contains(&key.as_str()) {
            errors.push(ConfigError {
                line: item_line,
                message: format!("unknown key `{key}`"),
            });
            continue;
        }
        match parse_idle_value(item) {
            Ok(minutes) => match key.as_str() {
                "tight" => idle.tight = minutes,
                "high" => idle.high = minutes,
                "critical" => idle.critical = minutes,
                _ => {}
            },
            Err(message) => errors.push(ConfigError {
                line: item_line,
                message,
            }),
        }
    }

    if !partial {
        for key in IDLE_KEYS {
            if !table.contains_key(*key) {
                errors.push(ConfigError {
                    line,
                    message: format!("idle_minutes is missing `{key}`"),
                });
            }
        }
    }

    idle
}

fn parse_idle_value(value: &Value) -> Result<u32, String> {
    match value.as_integer() {
        Some(n) => match u32::try_from(n) {
            Ok(minutes) if minutes >= MIN_IDLE_MINUTES => Ok(minutes),
            _ => Err(format!(
                "idle minutes must be an integer of at least {MIN_IDLE_MINUTES}, got {n}"
            )),
        },
        None => Err("idle minutes must be an integer".to_string()),
    }
}

fn parse_apps(
    source: &str,
    value: &Spanned<Value>,
    global_idle: IdleMinutes,
    errors: &mut Vec<ConfigError>,
) -> Vec<AppConfig> {
    let line = line_at(source, value.span().start);
    let Some(array) = value.get_ref().as_array() else {
        errors.push(ConfigError {
            line,
            message: "app must be a list of tables".to_string(),
        });
        return Vec::new();
    };

    let mut apps = Vec::new();
    let mut names = HashSet::new();
    let mut ids = HashSet::new();

    for (index, item) in array.iter().enumerate() {
        let app_span = app_span(source, index, value.span());
        let app_line = line_at(source, app_span.start);
        let Some(table) = item.as_table() else {
            errors.push(ConfigError {
                line: app_line,
                message: "each app must be a table".to_string(),
            });
            continue;
        };

        reject_table_keys(source, table, APP_KEYS, &app_span, errors);

        let id = required_string(source, table, "id", &app_span, app_line, errors);
        let name = required_string(source, table, "name", &app_span, app_line, errors);

        if let Some(id) = id.as_deref() {
            if FORBIDDEN_APP_IDS.contains(&id) {
                let id_line = find_key_line(source, "id", &app_span).unwrap_or(app_line);
                errors.push(ConfigError {
                    line: id_line,
                    message: format!("this app can't be listed: {id}"),
                });
            }
            if !ids.insert(id.to_string()) {
                let id_line = find_key_line(source, "id", &app_span).unwrap_or(app_line);
                errors.push(ConfigError {
                    line: id_line,
                    message: format!("duplicate app id `{id}`"),
                });
            }
        }

        if let Some(name) = name.as_deref() {
            if name.is_empty() {
                let name_line = find_key_line(source, "name", &app_span).unwrap_or(app_line);
                errors.push(ConfigError {
                    line: name_line,
                    message: "name must not be empty".to_string(),
                });
            } else if !names.insert(name.to_string()) {
                let name_line = find_key_line(source, "name", &app_span).unwrap_or(app_line);
                errors.push(ConfigError {
                    line: name_line,
                    message: format!("duplicate name `{name}`"),
                });
            }
        }

        let idle_minutes = match table.get("idle_minutes") {
            None => global_idle,
            Some(idle_value) => {
                let spanned = Spanned::new(app_span.clone(), idle_value.clone());
                parse_idle_minutes(source, &spanned, global_idle, true, errors)
            }
        };

        let idle_terminal = match table.get("idle_terminal") {
            None => IdleTerminal::Keep,
            Some(term) => parse_idle_terminal(source, term, &app_span, app_line, errors),
        };

        let ignore_programs = match table.get("ignore_programs") {
            None => Vec::new(),
            Some(list) => parse_ignore_programs(source, list, &app_span, app_line, errors),
        };

        if let (Some(id), Some(name)) = (id, name) {
            apps.push(AppConfig {
                id,
                name,
                idle_minutes,
                idle_terminal,
                ignore_programs,
            });
        }
    }

    apps
}

fn parse_idle_terminal(
    source: &str,
    value: &Value,
    app_span: &std::ops::Range<usize>,
    app_line: usize,
    errors: &mut Vec<ConfigError>,
) -> IdleTerminal {
    let line = find_key_line(source, "idle_terminal", app_span).unwrap_or(app_line);
    match value.as_str() {
        Some("keep") => IdleTerminal::Keep,
        Some("allow") => IdleTerminal::Allow,
        Some(other) => {
            errors.push(ConfigError {
                line,
                message: format!(
                    "bad value for idle_terminal: {other:?}; use \"keep\" or \"allow\""
                ),
            });
            IdleTerminal::Keep
        }
        None => {
            errors.push(ConfigError {
                line,
                message: "idle_terminal must be a string".to_string(),
            });
            IdleTerminal::Keep
        }
    }
}

fn parse_ignore_programs(
    source: &str,
    value: &Value,
    app_span: &std::ops::Range<usize>,
    app_line: usize,
    errors: &mut Vec<ConfigError>,
) -> Vec<String> {
    let line = find_key_line(source, "ignore_programs", app_span).unwrap_or(app_line);
    let Some(array) = value.as_array() else {
        errors.push(ConfigError {
            line,
            message: "ignore_programs must be a list of strings".to_string(),
        });
        return Vec::new();
    };

    let mut programs = Vec::new();
    for item in array {
        match item.as_str() {
            Some(name) if !name.is_empty() => programs.push(name.to_string()),
            Some(_) => errors.push(ConfigError {
                line,
                message: "ignore_programs entries must not be empty".to_string(),
            }),
            None => errors.push(ConfigError {
                line,
                message: "ignore_programs must be a list of strings".to_string(),
            }),
        }
    }
    programs
}

fn required_string(
    source: &str,
    table: &toml::map::Map<String, Value>,
    key: &str,
    app_span: &std::ops::Range<usize>,
    app_line: usize,
    errors: &mut Vec<ConfigError>,
) -> Option<String> {
    match table.get(key) {
        None => {
            errors.push(ConfigError {
                line: app_line,
                message: format!("app is missing `{key}`"),
            });
            None
        }
        Some(value) => match value.as_str() {
            Some(text) if !text.is_empty() || key == "name" => Some(text.to_string()),
            Some(_) => {
                let line = find_key_line(source, key, app_span).unwrap_or(app_line);
                errors.push(ConfigError {
                    line,
                    message: format!("{key} must not be empty"),
                });
                None
            }
            None => {
                let line = find_key_line(source, key, app_span).unwrap_or(app_line);
                errors.push(ConfigError {
                    line,
                    message: format!("{key} must be a string"),
                });
                None
            }
        },
    }
}

fn reject_unknown_and_later(
    source: &str,
    extra: &BTreeMap<String, Value>,
    errors: &mut Vec<ConfigError>,
) {
    let whole = 0..source.len();
    for key in extra.keys() {
        let line = find_key_line(source, key, &whole).unwrap_or(1);
        if LATER_KEYS.contains(&key.as_str()) {
            errors.push(ConfigError {
                line,
                message: "not available in this version".to_string(),
            });
        } else {
            errors.push(ConfigError {
                line,
                message: format!("unknown key `{key}`"),
            });
        }
    }
}

fn reject_table_keys(
    source: &str,
    table: &toml::map::Map<String, Value>,
    known: &[&str],
    span: &std::ops::Range<usize>,
    errors: &mut Vec<ConfigError>,
) {
    for key in table.keys() {
        if known.contains(&key.as_str()) {
            continue;
        }
        let line = find_key_line(source, key, span).unwrap_or_else(|| line_at(source, span.start));
        if LATER_KEYS.contains(&key.as_str()) {
            errors.push(ConfigError {
                line,
                message: "not available in this version".to_string(),
            });
        } else {
            errors.push(ConfigError {
                line,
                message: format!("unknown key `{key}`"),
            });
        }
    }
}

fn table_section_span(source: &str, header: &str) -> Option<std::ops::Range<usize>> {
    let mut start = None;
    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        let trimmed = strip_comment(line).trim();
        if start.is_some() && trimmed.starts_with('[') {
            return start.map(|s| s..offset);
        }
        if trimmed == header {
            start = Some(offset);
        }
        offset += line.len();
    }
    start.map(|s| s..source.len())
}

fn app_span(
    source: &str,
    index: usize,
    fallback: std::ops::Range<usize>,
) -> std::ops::Range<usize> {
    let mut found = 0;
    let mut start = None;
    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        let trimmed = strip_comment(line).trim();
        if trimmed == "[[app]]" {
            if let Some(prev) = start
                && found == index
            {
                return prev..offset;
            }
            if found == index {
                start = Some(offset);
            }
            found += 1;
        }
        offset += line.len();
    }
    if let Some(prev) = start
        && found == index + 1
    {
        return prev..source.len();
    }
    fallback
}

fn find_key_line(source: &str, key: &str, span: &std::ops::Range<usize>) -> Option<usize> {
    let start = span.start.min(source.len());
    let end = span.end.min(source.len());
    let region = source.get(start..end).unwrap_or("");
    let mut offset = start;
    for line in region.split_inclusive('\n') {
        let trimmed = strip_comment(line).trim();
        if key_assigned(trimmed, key) {
            return Some(line_at(source, offset));
        }
        offset += line.len();
    }
    None
}

fn key_assigned(trimmed: &str, key: &str) -> bool {
    let Some(rest) = trimmed.strip_prefix(key) else {
        return false;
    };
    let rest = rest.trim_start();
    rest.starts_with('=')
}

fn strip_comment(line: &str) -> &str {
    let mut in_string = false;
    let mut quote = '\0';
    for (i, ch) in line.char_indices() {
        if in_string {
            if ch == quote {
                in_string = false;
            }
            continue;
        }
        if ch == '"' || ch == '\'' {
            in_string = true;
            quote = ch;
            continue;
        }
        if ch == '#' {
            return &line[..i];
        }
    }
    line
}

fn line_at(source: &str, byte: usize) -> usize {
    let end = byte.min(source.len());
    source[..end].bytes().filter(|&b| b == b'\n').count() + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPEC_EXAMPLE: &str = r#"
mode = "dry-run"            # the only value in this version

[idle_minutes]
tight = 10
high = 5                    # provisional
critical = 2                # provisional

[[app]]
id = "com.google.Chrome"
name = "chrome"

[[app]]
id = "com.microsoft.VSCode"
name = "vscode"
idle_terminal = "keep"      # "keep" (default) or "allow"
ignore_programs = []        # for example ["gopls"]

[[app]]
id = "com.apple.Safari"
name = "safari"
"#;

    fn parse_ok(source: &str) -> Config {
        Config::parse(source).unwrap_or_else(|errors| {
            panic!("expected valid settings, got {errors:?}");
        })
    }

    fn parse_err(source: &str) -> Vec<ConfigError> {
        Config::parse(source).expect_err("expected settings errors")
    }

    fn assert_error_on_line(source: &str, line: usize, needle: &str) {
        let errors = parse_err(source);
        assert!(
            errors
                .iter()
                .any(|error| error.line == line && error.message.contains(needle)),
            "expected line {line} to mention {needle:?}, got {errors:?}"
        );
    }

    #[test]
    fn config_parses_spec_example() {
        let config = parse_ok(SPEC_EXAMPLE);
        assert_eq!(config.mode, Mode::DryRun);
        assert_eq!(
            config.idle_minutes,
            IdleMinutes {
                tight: 10,
                high: 5,
                critical: 2
            }
        );
        assert_eq!(config.apps.len(), 3);
        assert_eq!(config.apps[0].id, "com.google.Chrome");
        assert_eq!(config.apps[0].name, "chrome");
        assert_eq!(config.apps[1].name, "vscode");
        assert_eq!(config.apps[1].idle_terminal, IdleTerminal::Keep);
        assert!(config.apps[1].ignore_programs.is_empty());
        assert_eq!(config.apps[2].id, "com.apple.Safari");
        assert_eq!(config.apps[2].name, "safari");
    }

    #[test]
    fn config_default_file_passes() {
        let config = parse_ok(DEFAULT_CONFIG_TOML);
        assert!(config.apps.is_empty());
        assert_eq!(config.mode, Mode::DryRun);
        assert_eq!(config.idle_minutes, IdleMinutes::default());
        assert!(
            DEFAULT_CONFIG_TOML.contains("# [[app]]"),
            "default file must keep every app commented out"
        );
        assert!(DEFAULT_CONFIG_TOML.contains("com.google.Chrome"));
        assert!(DEFAULT_CONFIG_TOML.contains("com.microsoft.VSCode"));
        assert!(DEFAULT_CONFIG_TOML.contains("com.apple.Safari"));
    }

    #[test]
    fn config_empty_app_list() {
        let source = r#"
mode = "dry-run"

[idle_minutes]
tight = 10
high = 5
critical = 2
"#;
        let config = parse_ok(source);
        assert!(config.apps.is_empty());
    }

    #[test]
    fn config_per_app_idle_minutes_override() {
        let source = r#"
mode = "dry-run"

[idle_minutes]
tight = 10
high = 5
critical = 2

[[app]]
id = "com.google.Chrome"
name = "chrome"

[app.idle_minutes]
tight = 3
high = 2
"#;
        let config = parse_ok(source);
        assert_eq!(
            config.apps[0].idle_minutes,
            IdleMinutes {
                tight: 3,
                high: 2,
                critical: 2
            }
        );
        assert_eq!(config.idle_minutes.tight, 10);
    }

    #[test]
    fn config_error_syntax_has_line() {
        let source = "mode = \"dry-run\"\nidle_minutes = [\n";
        let errors = parse_err(source);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].line >= 2, "got {errors:?}");
    }

    #[test]
    fn config_error_unknown_key_has_line() {
        let source = "mode = \"dry-run\"\nfoo = 1\n";
        assert_error_on_line(source, 2, "unknown key `foo`");
    }

    #[test]
    fn config_error_later_key_has_line() {
        let source = "mode = \"dry-run\"\nask_with = \"terminal\"\n";
        assert_error_on_line(source, 2, "not available in this version");
    }

    #[test]
    fn config_error_mode_active_has_line() {
        let source = "mode = \"active\"\n";
        assert_error_on_line(source, 1, "not available in this version");
    }

    #[test]
    fn config_error_bad_mode_has_line() {
        let source = "mode = \"sleep\"\n";
        assert_error_on_line(source, 1, "bad value for mode");
    }

    #[test]
    fn config_error_bad_idle_minutes_has_line() {
        let source = "mode = \"dry-run\"\n\n[idle_minutes]\ntight = 0\nhigh = 5\ncritical = 2\n";
        assert_error_on_line(source, 4, "idle minutes must be an integer of at least");
    }

    #[test]
    fn config_error_duplicate_name_has_line() {
        let source = r#"
mode = "dry-run"

[[app]]
id = "com.google.Chrome"
name = "chrome"

[[app]]
id = "com.apple.Safari"
name = "chrome"
"#;
        assert_error_on_line(source, 10, "duplicate name `chrome`");
    }

    #[test]
    fn config_error_forbidden_app_has_line() {
        let source = r#"
mode = "dry-run"

[[app]]
id = "com.apple.finder"
name = "finder"
"#;
        assert_error_on_line(source, 5, "this app can't be listed");
    }

    #[test]
    fn config_error_later_app_key_has_line() {
        let source = r#"
mode = "dry-run"

[[app]]
id = "com.google.Chrome"
name = "chrome"
quit = "ask"
"#;
        assert_error_on_line(source, 7, "not available in this version");
    }

    #[test]
    fn config_error_bad_idle_terminal_has_line() {
        let source = r#"
mode = "dry-run"

[[app]]
id = "com.microsoft.VSCode"
name = "vscode"
idle_terminal = "maybe"
"#;
        assert_error_on_line(source, 7, "bad value for idle_terminal");
    }

    #[test]
    fn config_error_missing_name_has_line() {
        let source = r#"
mode = "dry-run"

[[app]]
id = "com.google.Chrome"
"#;
        assert_error_on_line(source, 4, "missing `name`");
    }
}
