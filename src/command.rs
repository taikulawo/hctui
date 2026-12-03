//! What the window can do, named the way the desktop app names it
//! (`space.new`, `pane.split`, `tab.close`, ...), with its arguments. Keys,
//! the palette and dialogs all run the same commands, and a command's shape
//! is data, so the list tests without a window.
//!
//! The commands that change the core (starting a terminal, killing one) are
//! the window's: this module only says what they are and what arguments they
//! take. `app.rs` carries them out.

use serde_json::{Map, Value};

/// One command the window knows: its name, what it does, its arguments.
#[derive(Clone, Copy, Debug)]
pub struct Command {
    pub name: &'static str,
    pub about: &'static str,
    /// (name, required, what it means)
    pub args: &'static [(&'static str, bool, &'static str)],
}

/// Every command, in the app's groups.
pub const COMMANDS: &[Command] = &[
    cmd(
        "space.new",
        "Make a space: a folder on a machine, with its first tab.",
        &[
            ("name", false, "What to call it; empty: after its first terminal's folder"),
            ("folder", false, "Where its terminals start; empty: the focused terminal's"),
            ("machine", false, "`hc machine ls`; empty: this computer"),
            ("tab", false, "Its first tab's name"),
            ("argv", false, "A program to start in it, as a JSON array"),
            ("task", false, "A first message for that agent"),
            ("focus", false, "false keeps the shown space and tab"),
        ],
    ),
    cmd(
        "space.close",
        "Close a space and end its terminals; asks first unless confirmed.",
        &[("id", false, "Default: the shown one"), ("confirmed", false, "true skips the question")],
    ),
    cmd(
        "space.reopen",
        "Open a space closed this session again.",
        &[("folder", false, "Default: the newest one closed"), ("machine", false, "")],
    ),
    cmd(
        "space.rename",
        "Rename a space; empty goes back to its folder's name.",
        &[("id", false, "Default: the shown one"), ("name", false, "The new name")],
    ),
    cmd(
        "space.select",
        "Show a space by position (1 = first) or id.",
        &[("index", false, "1 = first"), ("id", false, "Its id")],
    ),
    cmd("space.next", "Show the next space.", &[]),
    cmd("space.prev", "Show the previous space.", &[]),
    cmd("space.move", "Move a space within its machine (1 = first).", &[("id", true, ""), ("index", true, "")]),
    cmd(
        "tab.new",
        "Make a tab in a space, with a terminal in a folder.",
        &[
            ("name", false, "Empty: called by its number"),
            ("space", false, "Default: the shown one"),
            ("folder", false, "Empty: the focused terminal's"),
            ("argv", false, "A program to start, as a JSON array"),
            ("task", false, "A first message for that agent"),
            ("focus", false, "false adds it last and keeps what is shown"),
        ],
    ),
    cmd(
        "tab.close",
        "Close a tab and end its terminals.",
        &[("id", false, "Default: the shown one"), ("confirmed", false, "true skips the question")],
    ),
    cmd(
        "tab.rename",
        "Rename a tab; empty goes back to its number.",
        &[("id", false, "Default: the shown one"), ("name", false, "The new name")],
    ),
    cmd(
        "tab.select",
        "Show a tab by position in its space (1 = first) or id.",
        &[("index", false, "1 = first"), ("id", false, "Its id")],
    ),
    cmd("tab.next", "Show the next tab.", &[]),
    cmd("tab.prev", "Show the previous tab.", &[]),
    cmd(
        "tab.move",
        "Move a tab to a position (1 = first), or by one place.",
        &[("id", false, "Default: the shown one"), ("index", false, "1 = first"), ("by", false, "-1 left, 1 right")],
    ),
    cmd("tab.settle", "Put a tab away on this screen: out of the lists, still running.", &[("id", false, "")]),
    cmd("tab.unsettle", "Bring a settled tab back to the lists.", &[("id", false, "")]),
    cmd(
        "pane.split",
        "Split a pane right or down with a new terminal.",
        &[
            ("direction", true, "right or down"),
            ("pane", false, "Default: the focused one"),
            ("argv", false, "A program to start, as a JSON array"),
            ("folder", false, "Empty: the split pane's folder"),
        ],
    ),
    cmd("pane.close", "Close a pane and end its terminal.", &[("pane", false, "")]),
    cmd("pane.focus", "Focus a pane, or the pane showing a terminal.", &[("pane", false, ""), ("terminal", false, "")]),
    cmd("pane.go", "Focus the pane left, right, up or down.", &[("direction", true, "")]),
    cmd("pane.zoom", "Show only this pane of its tab, or all again.", &[("pane", false, "")]),
    cmd("pane.rename", "Name a pane; empty makes it unnamed again.", &[("pane", false, ""), ("name", false, "")]),
    cmd(
        "pane.resize",
        "Move the border of a pane left, right, up or down.",
        &[("direction", true, ""), ("pane", false, ""), ("px", false, "Default: a tenth of the pair")],
    ),
    cmd(
        "pane.swap",
        "Swap a pane with its neighbor in a direction, or with another pane.",
        &[
            ("pane", false, ""),
            ("direction", false, "left, right, up or down"),
            ("target", false, "Another pane of the same tab"),
        ],
    ),
    cmd(
        "terminal.open",
        "Start a terminal as a new tab, or right or down of the focused pane.",
        &[
            ("argv", false, "A program, as a JSON array; empty: a shell"),
            ("folder", false, ""),
            ("place", false, "tab (default), right or down"),
            ("name", false, ""),
        ],
    ),
    cmd("terminal.kill", "End a terminal and its sub-agents.", &[("terminal", true, "")]),
    cmd(
        "terminal.keep",
        "Give a running terminal without a pane a pane: a new tab, or right or down.",
        &[("terminal", true, ""), ("place", false, "tab (default), right or down")],
    ),
    cmd("terminal.peek", "Show a running terminal over the tab, without a pane of its own.", &[("terminal", true, "")]),
    cmd(
        "terminal.scroll",
        "Scroll a terminal's view of its history, not the program.",
        &[
            ("lines", false, "Negative goes up, toward history"),
            ("pages", false, "One page is the terminal's rows"),
            ("to", false, "top or bottom"),
            ("terminal", false, ""),
        ],
    ),
    cmd(
        "terminal.select_all",
        "Select a terminal's whole screen and scrollback, ready to copy.",
        &[("terminal", false, "")],
    ),
    cmd(
        "terminal.select",
        "Start a terminal selection, at the cursor or at a cell.",
        &[
            ("terminal", false, ""),
            ("at", false, "cursor (default), or {row, col}"),
            ("to", false, "{row, col}"),
            ("mode", false, "cell, word or line"),
        ],
    ),
    cmd(
        "terminal.adjust_selection",
        "Move a selection's moving end.",
        &[
            ("terminal", false, ""),
            ("direction", true, "left, right, up, down, page_up, page_down, home, end, line_start, line_end"),
        ],
    ),
    cmd("terminal.clear_selection", "Clear a terminal's selection.", &[("terminal", false, "")]),
    cmd("terminal.park", "Take a terminal's pane away; it keeps running.", &[("terminal", true, "")]),
    cmd("terminal.show", "Show a terminal in a pane for now.", &[("terminal", false, ""), ("pane", false, "")]),
    cmd(
        "terminal.right_click",
        "Where right-clicks go when the program takes the mouse.",
        &[("to", true, "program or menu"), ("terminal", false, "")],
    ),
    cmd("terminal.copy", "Copy the focused terminal's selection.", &[]),
    cmd("terminal.paste", "Paste into the focused terminal.", &[]),
    cmd(
        "terminal.paste_image",
        "Paste a clipboard image to a remote terminal (else send Ctrl+V).",
        &[],
    ),
    cmd(
        "terminal.put",
        "Send a local file to a terminal's machine and paste its path.",
        &[("path", false, "Local file path; empty asks for one"), ("terminal", false, "")],
    ),
    cmd(
        "terminal.upload",
        "Open a browser upload page to paste screenshots or drop files into the focused terminal.",
        &[
            ("stop", false, "true stops the upload server"),
            ("port", false, "Port to listen on (0 = any free port)"),
            ("bind", false, "Address to bind (default 0.0.0.0)"),
        ],
    ),
    cmd("terminal.search", "Search the focused terminal's screen and scrollback.", &[]),
    cmd(
        "terminal.send_key",
        "Send one key in keys.json syntax, such as ctrl-b, to a terminal.",
        &[("keys", true, ""), ("terminal", false, "")],
    ),
    cmd(
        "terminal.pin",
        "Pin an agent to the top of the agent lists, or unpin it.",
        &[("terminal", true, ""), ("pinned", true, "")],
    ),
    cmd(
        "terminal.goal",
        "Set or clear a terminal's task note / goal (`hctui.goal` label, synced across clients).",
        &[
            ("terminal", false, "Default: the focused terminal"),
            ("goal", false, "Short task note; empty clears it; omitted opens a prompt"),
        ],
    ),
    cmd("agent.next", "Show the next agent, in the order the agents list shows them.", &[]),
    cmd("agent.prev", "Show the previous agent.", &[]),
    cmd("agent.select", "Show an agent by position (1 = first).", &[("index", true, "")]),
    cmd("agent.focus", "Show an agent.", &[("terminal", true, "")]),
    cmd(
        "worktree.new",
        "Make a worktree of the focused folder's repo on a branch, and open it as a space.",
        &[
            ("branch", false, "The branch; a new one starts from HEAD, an existing one is checked out"),
            ("folder", false, "Default: the focused terminal's folder"),
        ],
    ),
    cmd(
        "worktree.open",
        "List the focused folder's repo worktrees, and open one as a space.",
        &[("folder", false, "Default: the focused terminal's folder")],
    ),
    cmd(
        "worktree.remove",
        "Remove the shown space's worktree (asks first); the branch stays.",
        &[
            ("space", false, "Default: the shown space"),
            ("confirmed", false, "true skips the question and forces the removal"),
        ],
    ),
    cmd(
        "machine.add",
        "Add a machine reached over ssh.",
        &[
            ("target", true, "user@host[:port], or a Host from ~/.ssh/config"),
            ("name", false, ""),
            ("session", false, ""),
        ],
    ),
    cmd("machine.connect", "Dial a machine now and report its line.", &[("machine", true, "")]),
    cmd(
        "machine.mosh",
        "Open a mosh terminal to a machine or ssh target.",
        &[
            ("target", false, "Machine name, user@host[:port], or a Host from ~/.ssh/config"),
            ("place", false, "tab (default), right, or down"),
            ("args", false, "Extra mosh options, as a JSON array or space-separated flags"),
            ("argv", false, "Optional remote command to run under mosh"),
        ],
    ),
    cmd("machine.rename", "Give a machine a new name here.", &[("machine", true, ""), ("new_name", true, "")]),
    cmd(
        "machine.rm",
        "Forget a machine; its terminals keep running there.",
        &[("machine", true, ""), ("confirmed", false, "true skips the question")],
    ),
    cmd("app.help", "Show every key and mouse gesture.", &[]),
    cmd("app.palette", "Every command by name, with its key.", &[]),
    cmd("app.picker", "Go to a space, tab or agent by name.", &[]),
    cmd("app.quit", "Quit; every program keeps running in the core.", &[]),
    cmd("app.settings", "Where the settings and keys files are.", &[("section", false, "look, alerts, machines")]),
    cmd("app.reload_config", "Read keys.json and settings.json again, without restarting.", &[]),
    cmd("app.detach", "Leave the core running and close this window.", &[]),
    cmd("window.close", "Close the window: here that quits, and the core keeps the programs.", &[]),
    cmd("window.minimize", "Minimize the window (your terminal's).", &[]),
    cmd("window.maximize", "Maximize the window (your terminal's).", &[]),
    cmd("app.reset", "Back to the default screen: the sidebar, the theme, no overlay.", &[]),
    cmd("overlay.close", "Close the top dialog or menu.", &[]),
    cmd("layout.focus_sidebar", "Put the keyboard on the sidebar.", &[]),
    cmd("panel.files", "Show or hide the focused pane's folder.", &[]),
    cmd("panel.changes", "Show or hide the focused folder's git changes.", &[]),
    cmd("panel.refresh", "Read the shown panel again.", &[]),
    cmd("panel.close", "Close the shown panel.", &[]),
    cmd(
        "panel.commit",
        "Commit the Changes panel's folder: `git add -A` then a commit message.",
        &[("message", false, "The commit message; empty asks for one")],
    ),
    cmd("app.theme", "Use a theme by name.", &[("name", true, "graphite, ink, moss, paper, atom-one-dark")]),
    cmd("app.zoom_in", "Make everything bigger.", &[]),
    cmd("app.zoom_out", "Make everything smaller.", &[]),
    cmd("app.zoom_reset", "Back to the normal size.", &[]),
    cmd("layout.toggle", "Hide or show a part of the window: sidebar, agents.", &[("id", true, "sidebar or agents")]),
    cmd("layout.show", "Show a part of the window: panel, sidebar.", &[("id", true, "panel or sidebar")]),
    cmd("layout.hide", "Hide a part of the window: panel, sidebar.", &[("id", true, "panel or sidebar")]),
    cmd(
        "layout.select",
        "Show a child of a stack: panel-body's files or changes.",
        &[("stack", true, "panel-body"), ("child", true, "files or changes")],
    ),
    cmd("layout.resize", "Size a part of the window.", &[("id", true, "sidebar or agents"), ("px", false, "")]),
];

const fn cmd(name: &'static str, about: &'static str, args: &'static [(&'static str, bool, &'static str)]) -> Command {
    Command { name, about, args }
}

impl Command {
    /// The command with this name, if the window knows it.
    pub fn find(name: &str) -> Option<&'static Command> {
        COMMANDS.iter().find(|c| c.name == name)
    }

    /// Whether `name` takes an argument called `arg`.
    pub fn has_arg(&self, arg: &str) -> bool {
        self.args.iter().any(|(name, _, _)| *name == arg)
    }

    /// The arguments this command needs that `args` leaves out.
    pub fn missing(&self, args: &Map<String, Value>) -> Vec<&'static str> {
        self.args
            .iter()
            .filter(|(name, required, _)| *required && !args.contains_key(*name))
            .map(|(name, _, _)| *name)
            .collect()
    }
}

/// A command with its arguments, as the palette, a key binding or a dialog
/// hands it to the window.
#[derive(Clone, Debug, PartialEq)]
pub struct Action {
    pub name: String,
    pub args: Map<String, Value>,
}

impl Action {
    pub fn new(name: &str) -> Action {
        Action { name: name.into(), args: Map::new() }
    }

    /// `pane.split:right` binds `pane.split` with `direction: right`, the way
    /// the app's key files write the first argument.
    pub fn parse(text: &str) -> Action {
        match text.split_once(':') {
            Some((name, value)) => {
                let mut action = Action::new(name);
                if let Some(cmd) = Command::find(name)
                    && let Some((first, _, _)) = cmd.args.first()
                {
                    action.args.insert((*first).into(), Value::String(value.into()));
                }
                action
            }
            None => Action::new(text),
        }
    }

    pub fn with(mut self, key: &str, value: impl Into<Value>) -> Action {
        self.args.insert(key.into(), value.into());
        self
    }

    pub fn str(&self, key: &str) -> Option<&str> {
        self.args.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
    }

    pub fn bool(&self, key: &str) -> Option<bool> {
        self.args.get(key).and_then(Value::as_bool)
    }

    pub fn num(&self, key: &str) -> Option<i64> {
        self.args.get(key).and_then(Value::as_i64)
    }

    /// A program to start: a JSON array of strings, or a shell line's words.
    pub fn argv(&self) -> Vec<String> {
        self.words("argv")
    }

    /// A list of words from `key`: either a JSON array of strings or a
    /// whitespace-separated string.
    pub fn words(&self, key: &str) -> Vec<String> {
        match self.args.get(key) {
            Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
            Some(Value::String(line)) => line.split_whitespace().map(str::to_owned).collect(),
            _ => Vec::new(),
        }
    }

    /// The program with its first message as its last argument, as the app's
    /// `task` does for an agent started from a dialog.
    pub fn argv_task(&self) -> Vec<String> {
        let mut argv = self.argv();
        if let Some(task) = self.str("task").map(str::trim).filter(|t| !t.is_empty()) {
            argv.push(task.to_string());
        }
        argv
    }
}

/// The keys the window binds to commands, as the app's default `keys.json`
/// has them (the ones this window implements). Keys the program needs are
/// left to it: plain ctrl+letters and ctrl+[.
pub const BINDINGS: &[(&str, &str)] = &[
    ("ctrl-shift-p", "app.palette"),
    ("ctrl-shift-n", "space.new"),
    ("ctrl-shift-t", "tab.new"),
    ("ctrl-shift-w", "tab.close"),
    ("ctrl-shift-o", "pane.split:right"),
    ("ctrl-shift-e", "pane.split:down"),
    ("ctrl-shift-x", "pane.close"),
    ("ctrl-shift-z", "pane.zoom"),
    ("ctrl-pageup", "tab.prev"),
    ("ctrl-pagedown", "tab.next"),
    ("ctrl-tab", "tab.next"),
    ("ctrl-shift-tab", "tab.prev"),
    ("ctrl-shift-pageup", "space.prev"),
    ("ctrl-shift-pagedown", "space.next"),
    ("alt-up", "agent.prev"),
    ("alt-down", "agent.next"),
    ("alt-shift-h", "pane.swap:left"),
    ("alt-shift-j", "pane.swap:down"),
    ("alt-shift-k", "pane.swap:up"),
    ("alt-shift-l", "pane.swap:right"),
    ("alt-[", "tab.prev"),
    ("alt-]", "tab.next"),
    ("ctrl-1", "tab.select:1"),
    ("ctrl-2", "tab.select:2"),
    ("ctrl-3", "tab.select:3"),
    ("ctrl-4", "tab.select:4"),
    ("ctrl-5", "tab.select:5"),
    ("ctrl-6", "tab.select:6"),
    ("ctrl-7", "tab.select:7"),
    ("ctrl-8", "tab.select:8"),
    ("ctrl-9", "tab.select:9"),
    ("ctrl-?", "app.help"),
    ("ctrl-,", "app.settings"),
    ("f2", "tab.rename"),
    ("shift-f2", "space.rename"),
    ("ctrl-alt-shift-escape", "app.reset"),
];

/// The key the window binds to a command by default, as `ctrl-shift-t`, for
/// the palette and the help sheet. None when no default key names it.
pub fn key_for(name: &str) -> Option<&'static str> {
    BINDINGS.iter().find(|(_, action)| Action::parse(action).name == name).map(|(key, _)| *key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_has_a_name_that_parses_and_no_duplicate() {
        for (i, c) in COMMANDS.iter().enumerate() {
            assert!(!c.name.is_empty());
            assert!(!c.about.is_empty(), "{} says what it does", c.name);
            assert!(Command::find(c.name).is_some());
            for other in &COMMANDS[i + 1..] {
                assert_ne!(c.name, other.name, "one command per name");
            }
        }
    }

    #[test]
    fn a_task_rides_on_the_argv_as_its_last_argument() {
        let action =
            Action::new("tab.new").with("argv", serde_json::json!(["claude"])).with("task", "review src/main.rs");
        assert_eq!(action.argv_task(), ["claude", "review src/main.rs"]);
        assert_eq!(Action::new("tab.new").argv_task(), Vec::<String>::new(), "no task, no argv");
        assert_eq!(
            Action::new("tab.new").with("argv", serde_json::json!(["codex"])).with("task", "  ").argv_task(),
            ["codex"],
            "a blank task adds nothing"
        );
    }

    #[test]
    fn a_command_names_its_required_arguments() {
        let split = Command::find("pane.split").unwrap();
        assert_eq!(split.missing(&Map::new()), vec!["direction"]);
        let mut args = Map::new();
        args.insert("direction".into(), Value::String("right".into()));
        assert!(split.missing(&args).is_empty());
        assert!(split.has_arg("pane"));
        assert!(!split.has_arg("nonsense"));
    }

    #[test]
    fn a_binding_fills_the_commands_first_argument() {
        let action = Action::parse("pane.split:right");
        assert_eq!(action.name, "pane.split");
        assert_eq!(action.str("direction"), Some("right"));
        let plain = Action::parse("tab.new");
        assert_eq!(plain.name, "tab.new");
        assert!(plain.args.is_empty());
    }

    #[test]
    fn an_argv_argument_takes_a_json_array_or_a_line() {
        let mut action = Action::new("terminal.open");
        action.args.insert("argv".into(), serde_json::json!(["claude", "--resume"]));
        assert_eq!(action.argv(), ["claude", "--resume"]);
        let mut line = Action::new("terminal.open");
        line.args.insert("argv".into(), Value::String("make test".into()));
        assert_eq!(line.argv(), ["make", "test"]);
    }

    #[test]
    fn a_command_finds_its_default_key() {
        assert_eq!(key_for("tab.new"), Some("ctrl-shift-t"));
        assert_eq!(key_for("app.reset"), Some("ctrl-alt-shift-escape"));
        assert_eq!(key_for("pane.split"), Some("ctrl-shift-o"), "the first binding that names it");
        assert_eq!(key_for("space.new"), Some("ctrl-shift-n"));
        assert_eq!(key_for("no.such.command"), None);
    }

    #[test]
    fn every_default_binding_names_a_command_that_exists() {
        for (key, action) in BINDINGS {
            let parsed = Action::parse(action);
            assert!(Command::find(&parsed.name).is_some(), "{key} runs {action}, which is not a command");
        }
    }
}
