//! The person's own files, in the app's formats: `keys.json` (what every key
//! does) and `settings.json` (theme, zoom, the parts of the window shown).
//! Read once at start; a broken file is reported and the defaults stay, as the
//! app keeps the last good version and says why.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::command::Action;

/// Where the files live: `$XDG_CONFIG_HOME/hctui`, else `~/.config/hctui`.
pub fn home() -> Option<PathBuf> {
    home_in(&std::env::vars_os().collect::<Vec<_>>())
}

/// `home`, read from a given environment: the one the window was connected
/// with, so a test's scratch home keeps its files apart from the machine's.
pub fn home_in(env: &[(std::ffi::OsString, std::ffi::OsString)]) -> Option<PathBuf> {
    let var = |name: &str| env.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
    if let Some(dir) = var("HCTUI_HOME") {
        return Some(PathBuf::from(dir));
    }
    let base =
        var("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| var("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("hctui"))
}

/// `keys.json`: sections of `key -> action`, the way the app writes it.
/// `global` works everywhere; `terminal` only while a terminal has the keys,
/// and wins over `global` there.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Keys {
    pub global: BTreeMap<String, Binding>,
    pub terminal: BTreeMap<String, Binding>,
}

/// What a key does: a string (`"pane.split:right"`, `"send:hi"`), or the
/// app's object form `{"command": "pane.split", "args": {"direction": "right"}}`.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum Binding {
    Text(String),
    Object {
        command: String,
        #[serde(default)]
        args: BTreeMap<String, serde_json::Value>,
    },
}

impl Keys {
    /// The action a key runs, looking in the section that wins: the terminal's
    /// when it has the keys, then the global one.
    pub fn action(&self, key: &str, in_terminal: bool) -> Option<Action> {
        match self.raw(key, in_terminal)? {
            Binding::Object { command, args } => {
                // `__send` takes `text`; every other command takes its args as
                // named, as the app's object bindings write them.
                let mut action = Action::new(command);
                action.args = args.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                Some(action)
            }
            Binding::Text(text) => {
                // `send:<text>` types into the program, as the app's key file
                // does; it is not a command, so it never parses as one.
                if let Some(sent) = text.strip_prefix("send:") {
                    return Some(Action::new("__send").with("text", sent));
                }
                Some(Action::parse(text))
            }
        }
    }

    /// The binding a key has in the section that wins, if any.
    fn raw(&self, key: &str, in_terminal: bool) -> Option<&Binding> {
        if in_terminal { self.terminal.get(key).or_else(|| self.global.get(key)) } else { self.global.get(key) }
    }

    /// A key the person bound, as `ctrl-shift-p`, for the help sheet.
    pub fn bindings(&self) -> Vec<(String, String)> {
        let text = |b: &Binding| match b {
            Binding::Text(text) => text.clone(),
            Binding::Object { command, args } => {
                let mut out = command.clone();
                for (k, v) in args {
                    let v = v.as_str().map(str::to_owned).unwrap_or_else(|| v.to_string());
                    out.push_str(&format!(" {k}={v}"));
                }
                out
            }
        };
        let mut out: Vec<(String, String)> = self.global.iter().map(|(k, b)| (k.clone(), text(b))).collect();
        for (k, b) in &self.terminal {
            out.push((format!("{k} (terminal)"), text(b)));
        }
        out
    }
}

/// `settings.json`: what is about the person, never a look (the app's split).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: Option<String>,
    /// 0.5..3 in the app; the TUI has no zoom, so this is read and ignored
    /// rather than rejected.
    pub zoom: Option<f32>,
    /// Show the spaces sidebar (default true).
    pub sidebar: Option<bool>,
    /// Show the agents list under the spaces (default true).
    pub agents: Option<bool>,
    /// The sidebar's width in columns (default 30).
    pub sidebar_width: Option<u16>,
    /// Where new terminals start when no folder is given.
    pub default_folder: Option<String>,
    /// Ring the terminal bell when an agent needs you or finishes (default true).
    pub sounds: Option<bool>,
    /// Worktrees, as the app's `worktrees` object: where new ones go.
    pub worktrees: Option<Worktrees>,
    /// Built-in HTTP upload page settings (optional; used by `terminal.upload`).
    pub upload: Option<UploadConfig>,
}

/// The `worktrees` object in `settings.json`: where new worktrees go.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Worktrees {
    /// The directory; `~/.herdr/worktrees` when absent.
    pub directory: Option<String>,
}

/// The `upload` object in `settings.json`: options for the built-in HTTP
/// upload page (`terminal.upload`).
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct UploadConfig {
    /// Address the upload server binds to (default `0.0.0.0`).
    pub bind: Option<String>,
    /// Port to listen on (default `0`, any free port).
    pub port: Option<u16>,
    /// Hostname or IP printed in the upload URL (auto-detected when absent).
    pub host: Option<String>,
    /// Fixed URL token (a random 128-bit hex token is generated when absent).
    pub token: Option<String>,
}

/// What the window read, and why a file didn't load.
#[derive(Debug, Default)]
pub struct Config {
    pub keys: Keys,
    pub settings: Settings,
    pub errors: Vec<String>,
}

impl Config {
    /// Reads both files from `dir`; a missing file is the default, a broken
    /// one is an error and leaves the default in its place.
    pub fn load_from(dir: &Path) -> Config {
        let mut config = Config::default();
        let keys = dir.join("keys.json");
        if let Ok(bytes) = std::fs::read(&keys) {
            match serde_json::from_slice::<Keys>(&bytes) {
                Ok(keys) => config.keys = keys,
                Err(e) => config.errors.push(format!("keys.json: {e}")),
            }
        }
        let settings = dir.join("settings.json");
        if let Ok(bytes) = std::fs::read(&settings) {
            match serde_json::from_slice::<Settings>(&bytes) {
                Ok(settings) => config.settings = settings,
                Err(e) => config.errors.push(format!("settings.json: {e}")),
            }
        }
        config
    }

    /// Reads from the home folder, if there is one.
    pub fn load() -> Config {
        match home() {
            Some(dir) => Config::load_from(&dir),
            None => Config::default(),
        }
    }

    /// Whether `file` (`keys.json`, `settings.json`) read cleanly. A broken
    /// file is named by its error, and what was in force stays.
    pub fn loaded(&self, file: &str) -> bool {
        !self.errors.iter().any(|e| e.starts_with(file))
    }

    /// Writes a default `keys.json` and `settings.json` when there are none,
    /// so a person can find and change them, as the app installs its own.
    pub fn install_if_missing(dir: &Path) {
        let _ = std::fs::create_dir_all(dir);
        let keys = dir.join("keys.json");
        if !keys.exists() {
            let _ = std::fs::write(&keys, DEFAULT_KEYS);
        }
        let settings = dir.join("settings.json");
        if !settings.exists() {
            let _ = std::fs::write(&settings, DEFAULT_SETTINGS);
        }
    }
}

/// The window's own chords, as the app's shipped key file writes them.
pub const DEFAULT_KEYS: &str = r#"{
  "global": {
    "ctrl-p": "app.palette",
    "ctrl-k": "app.picker",
    "ctrl-n": "pane.split:right",
    "ctrl-b": "layout.focus_sidebar",
    "ctrl-shift-t": "tab.new",
    "ctrl-shift-w": "tab.close",
    "ctrl-shift-x": "pane.close",
    "ctrl-shift-z": "pane.zoom",
    "ctrl-shift-o": "pane.split:right",
    "ctrl-shift-e": "pane.split:down",
    "ctrl-shift-n": "space.new",
    "ctrl-shift-b": "layout.toggle:sidebar",
    "ctrl-shift-f": "terminal.search",
    "ctrl-shift-p": "app.palette",
    "ctrl-,": "app.settings",
    "ctrl-shift-r": "app.reload_config",
    "ctrl-pageup": "tab.prev",
    "ctrl-pagedown": "tab.next",
    "ctrl-shift-pageup": "space.prev",
    "ctrl-shift-pagedown": "space.next",
    "alt-up": "agent.prev",
    "alt-down": "agent.next",
    "alt-1": "space.select:1",
    "alt-2": "space.select:2",
    "alt-3": "space.select:3",
    "alt-h": "pane.go:left",
    "alt-l": "pane.go:right",
    "alt-k": "pane.go:up",
    "alt-j": "pane.go:down",
    "alt-shift-h": "pane.swap:left",
    "alt-shift-l": "pane.swap:right",
    "alt-shift-k": "pane.swap:up",
    "alt-shift-j": "pane.swap:down",
    "alt-]": "tab.next",
    "alt-[": "tab.prev",
    "ctrl-1": "tab.select:1",
    "ctrl-2": "tab.select:2",
    "ctrl-3": "tab.select:3",
    "ctrl-4": "tab.select:4",
    "ctrl-5": "tab.select:5",
    "ctrl-6": "tab.select:6",
    "ctrl-7": "tab.select:7",
    "ctrl-8": "tab.select:8",
    "ctrl-9": "tab.select:9",
    "ctrl-alt-shift-escape": "app.reset",
    "f2": "tab.rename",
    "shift-f2": "space.rename"
  },
  "terminal": {
    "ctrl-shift-c": "terminal.copy",
    "ctrl-shift-v": "terminal.paste",
    "ctrl-v": "terminal.paste_image",
    "super-v": "terminal.paste",
    "shift-insert": "terminal.paste",
    "ctrl-insert": "terminal.copy",
    "ctrl-backspace": "send:ctrl-w",
    "ctrl-left": "send:alt-b",
    "ctrl-right": "send:alt-f"
  }
}
"#;

pub const DEFAULT_SETTINGS: &str = r#"{
  "theme": "graphite",
  "sidebar": true,
  "agents": true,
  "sidebar_width": 30
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hctui-config-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_key_file_binds_commands_in_the_apps_format() {
        let dir = temp("keys");
        std::fs::write(
            dir.join("keys.json"),
            r#"{"global":{"ctrl-shift-l":"tab.new"},"terminal":{"ctrl-shift-l":"pane.split:right"}}"#,
        )
        .unwrap();
        let config = Config::load_from(&dir);
        assert!(config.errors.is_empty());
        // In a terminal the terminal section wins.
        let action = config.keys.action("ctrl-shift-l", true).expect("bound");
        assert_eq!(action.name, "pane.split");
        assert_eq!(action.str("direction"), Some("right"));
        // Elsewhere the global one does.
        assert_eq!(config.keys.action("ctrl-shift-l", false).map(|a| a.name), Some("tab.new".into()));
        assert!(config.keys.action("ctrl-shift-y", false).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_object_binding_names_the_command_and_its_args() {
        let dir = temp("objects");
        std::fs::write(
            dir.join("keys.json"),
            r#"{"global":{"ctrl-shift-l":{"command":"pane.split","args":{"direction":"right"}},"ctrl-shift-m":{"command":"__send","args":{"text":"hi there"}}}}"#,
        )
        .unwrap();
        let config = Config::load_from(&dir);
        assert!(config.errors.is_empty(), "{:?}", config.errors);
        let action = config.keys.action("ctrl-shift-l", false).expect("bound");
        assert_eq!(action.name, "pane.split");
        assert_eq!(action.str("direction"), Some("right"));
        let send = config.keys.action("ctrl-shift-m", false).expect("bound");
        assert_eq!(send.name, "__send");
        assert_eq!(send.str("text"), Some("hi there"));
        // The help sheet shows it in words.
        assert!(config.keys.bindings().iter().any(|(k, v)| k == "ctrl-shift-l" && v.contains("direction=right")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_broken_file_is_reported_and_the_defaults_stay() {
        let dir = temp("broken");
        std::fs::write(dir.join("settings.json"), "{not json").unwrap();
        let config = Config::load_from(&dir);
        assert_eq!(config.errors.len(), 1);
        assert!(config.errors[0].starts_with("settings.json:"));
        assert!(config.settings.theme.is_none(), "the defaults stay");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_defaults_parse_and_install_once() {
        let dir = temp("install");
        Config::install_if_missing(&dir);
        let config = Config::load_from(&dir);
        assert!(config.errors.is_empty(), "{:?}", config.errors);
        assert!(!config.keys.global.is_empty());
        assert_eq!(config.settings.theme.as_deref(), Some("graphite"));
        // A second install leaves the person's file alone.
        std::fs::write(dir.join("keys.json"), "{}").unwrap();
        Config::install_if_missing(&dir);
        assert_eq!(std::fs::read_to_string(dir.join("keys.json")).unwrap(), "{}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn every_default_binding_names_a_command_the_window_has() {
        let keys: Keys = serde_json::from_str(DEFAULT_KEYS).unwrap();
        for (key, binding) in keys.global.iter().chain(keys.terminal.iter()) {
            let Binding::Text(action) = binding else {
                panic!("{key} is an object binding; the shipped file uses strings");
            };
            // `send:<text>` types into the program, not a command.
            if let Some(sent) = action.strip_prefix("send:") {
                assert!(crate::keys::encode_named(sent).is_some(), "{key} sends a key it can encode");
                continue;
            }
            let action = Action::parse(action);
            assert!(
                crate::command::Command::find(&action.name).is_some(),
                "{key} runs {}, which is not a command",
                action.name
            );
        }
    }
}
