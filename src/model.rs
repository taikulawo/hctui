//! Terminals and machines as the core reports them, plus the attention rules
//! every Herdr client shares through labels (docs/labels.md): which agent needs
//! you, which one you have seen, and which are pinned. Pure data, so the rules
//! test without a core.
//!
//! Spaces, tabs and panes live in `workspace.rs`; this only knows terminals.

use serde_json::Value;
use std::collections::BTreeMap;

use crate::workspace::Workspace;

/// Shared terminal label keys for agent task context (`hc label <t> k=v`),
/// synced automatically across every Herdr client through `terminal.label`.
pub const LABEL_GOAL: &str = "hctui.goal";
pub const LABEL_SUMMARY: &str = "hctui.summary";

/// The foreground process group running inside a terminal, as reported by the core.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Foreground {
    pub pid: i32,
    pub name: String,
    pub argv: Vec<String>,
    pub cwd: String,
}

impl Foreground {
    pub fn from_value(v: &Value) -> Option<Foreground> {
        let obj = v.as_object()?;
        let pid = obj.get("pid").and_then(Value::as_i64).unwrap_or(0) as i32;
        let name = obj.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
        let argv = obj
            .get("argv")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|a| a.as_str().map(str::to_owned))
            .collect();
        let cwd = obj.get("cwd").and_then(Value::as_str).unwrap_or_default().to_string();
        Some(Foreground { pid, name, argv, cwd })
    }
}

/// One terminal as the core describes it (the fields this client draws).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Terminal {
    pub address: String,
    pub name: String,
    /// The program's own word from OSC 7501: working, blocked, done, idle...
    pub state: String,
    /// What the program says it is doing, in its own words (`msg`).
    pub message: String,
    /// `permission`, `question` or `auth`, when it is blocked for that reason.
    pub blocked_for: Option<String>,
    /// 0..100, when the program says how far it is.
    pub progress: Option<u8>,
    pub live: bool,
    /// The app that reports status (`claude`, `codex`), else the program.
    pub agent: String,
    pub title: String,
    pub cwd: String,
    /// The terminal's root process id, when the core reports one.
    pub pid: Option<u32>,
    /// The command that started the terminal.
    pub argv: Vec<String>,
    /// The foreground process currently running in the terminal.
    pub foreground: Option<Foreground>,
    /// When the foreground process last changed, ms since the epoch.
    pub foreground_ms: u64,
    /// When the status last changed, ms since the epoch.
    pub status_ms: u64,
    pub created_ms: u64,
    /// Goes up each time the status leaves `working`.
    pub turn: u64,
    pub exit_code: Option<i64>,
    pub reason: Option<String>,
    /// The terminal that started it, from the parent field.
    pub parent: Option<String>,
    /// The terminal's labels, free-form `key=value`.
    pub labels: BTreeMap<String, String>,
    /// It restarts as a shell after loss (the core's keep).
    pub keep: bool,
}

impl Terminal {
    pub fn from_record(v: &Value) -> Terminal {
        let argv: Vec<String> = v["argv"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| a.as_str().map(str::to_owned))
            .collect();
        let program = crate::programs::unwrap_launch_argv(&argv)
            .unwrap_or_else(|| argv.first().map(String::as_str).unwrap_or_default());
        let agent = v["status"]["app"]
            .as_str()
            .filter(|a| !a.is_empty())
            .unwrap_or_else(|| program.rsplit('/').next().unwrap_or_default())
            .to_string();
        let labels = v["labels"]
            .as_object()
            .map(|m| m.iter().filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string()))).collect())
            .unwrap_or_default();
        let foreground = Foreground::from_value(&v["foreground"]);
        let cwd = foreground
            .as_ref()
            .filter(|fg| !fg.cwd.is_empty())
            .map(|fg| fg.cwd.clone())
            .or_else(|| v["cwd"].as_str().map(str::to_owned))
            .unwrap_or_default();
        Terminal {
            address: v["address"].as_str().unwrap_or_default().into(),
            name: v["name"].as_str().unwrap_or_default().into(),
            state: v["status"]["state"].as_str().unwrap_or_default().into(),
            message: v["status"]["msg"].as_str().unwrap_or_default().into(),
            blocked_for: v["status"]["kind"].as_str().filter(|s| !s.is_empty()).map(Into::into),
            progress: v["status"]["progress"].as_u64().map(|p| p.min(255) as u8),
            live: v["state"] == "live",
            agent,
            title: v["title"].as_str().unwrap_or_default().into(),
            cwd,
            pid: v["pid"].as_u64().map(|p| p as u32),
            argv,
            foreground,
            foreground_ms: 0,
            status_ms: v["status_ms"].as_u64().unwrap_or(0),
            created_ms: v["created_ms"].as_u64().unwrap_or(0),
            turn: v["turn"].as_u64().unwrap_or(0),
            exit_code: v["exit_code"].as_i64(),
            reason: v["reason"].as_str().map(Into::into),
            parent: v["parent"].as_str().map(Into::into),
            labels,
            keep: v["keep"].as_bool().unwrap_or(false),
        }
    }

    /// The turn a person has seen, from `herdr.seen`; None when no client
    /// shares one yet (a missing label is not 0).
    pub fn seen_turn(&self) -> Option<u64> {
        self.labels.get("herdr.seen")?.parse().ok()
    }

    /// Pinned to the top of the agent lists (`herdr.pinned`, non-empty).
    pub fn pinned(&self) -> bool {
        self.labels.get("herdr.pinned").is_some_and(|v| !v.is_empty())
    }

    /// Short task goal / note from `hctui.goal` (trimmed, empty treated as None).
    pub fn goal(&self) -> Option<&str> {
        self.labels.get(LABEL_GOAL).map(String::as_str).map(str::trim).filter(|s| !s.is_empty())
    }

    /// Latest completion conclusion or waiting question from `hctui.summary`.
    pub fn summary(&self) -> Option<&str> {
        self.labels.get(LABEL_SUMMARY).map(String::as_str).map(str::trim).filter(|s| !s.is_empty())
    }

    /// Best observed progress / conclusion text: `hctui.summary`, falling back
    /// to the program's own OSC 7501 status message (`message`).
    pub fn context_summary(&self) -> Option<&str> {
        self.summary().or_else(|| {
            let msg = self.message.trim();
            (!msg.is_empty()).then_some(msg)
        })
    }

    /// Whether this terminal carries any task context worth previewing
    /// (`hctui.goal`, `hctui.summary`, or OSC 7501 `message`).
    pub fn has_context(&self) -> bool {
        self.goal().is_some() || self.context_summary().is_some()
    }

    /// Preferred short title for this terminal: manual name first, then
    /// `hctui.goal`, then meaningful `live_title`, then program, then address.
    pub fn task_title(&self) -> &str {
        if !self.name.is_empty() {
            return &self.name;
        }
        if let Some(goal) = self.goal() {
            return goal;
        }
        if let Some(title) = self.live_title() {
            return title;
        }
        if !self.agent.is_empty() {
            return &self.agent;
        }
        &self.address
    }

    /// The word every Herdr client shows, from the program's report and the
    /// shared seen label (docs/labels.md): blocked and error need you, working
    /// is busy, and everything else is done when its turn is newer than what a
    /// person has seen, else idle.
    pub fn attention(&self) -> &'static str {
        match self.state.as_str() {
            "blocked" | "error" => "blocked",
            "working" => "working",
            _ => match self.seen_turn() {
                Some(seen) if self.turn > seen => "done",
                Some(_) => "idle",
                // No client has shared a seen turn: a done the program reported
                // stays done until this client looks at it.
                None if self.state == "done" => "done",
                None => "idle",
            },
        }
    }

    /// A sub-agent's word in the tree: it reports to its parent, not to the
    /// person, so it is never done (`done` reads idle); an error needs you,
    /// as a block does.
    pub fn kid_word(&self) -> &'static str {
        match self.state.as_str() {
            "blocked" | "error" => "blocked",
            "working" => "working",
            _ => "idle",
        }
    }

    /// A sub-agent's rank, from `kid_word`.
    pub fn kid_priority(&self) -> u8 {
        match self.kid_word() {
            "blocked" => 4,
            "working" => 2,
            _ => 1,
        }
    }

    /// The priority the agents list sorts by: blocked > done > working > idle.
    pub fn priority(&self) -> u8 {
        match self.attention() {
            "blocked" => 4,
            "done" => 3,
            "working" => 2,
            "idle" => 1,
            _ => 0,
        }
    }

    /// The word the sidebar shows for a live terminal.
    pub fn word(&self) -> &str {
        if !self.live {
            return "ended";
        }
        match self.state.as_str() {
            "" => "running",
            _ => self.attention(),
        }
    }

    /// Whether it is an agent: a program that reports a status (OSC 7501).
    /// A shell reports none, so it is not one, as the app's agents list has
    /// it (`model.status` needs the program's own word).
    pub fn is_agent(&self) -> bool {
        !self.agent.is_empty() && !self.state.is_empty()
    }

    /// Whether a live non-agent terminal is actively running a command (not
    /// sitting idle at an interactive shell prompt).
    pub fn is_working_terminal(&self) -> bool {
        if !self.live || self.is_agent() {
            return false;
        }
        if let Some(fg) = &self.foreground {
            let same_root = self.pid.is_none_or(|p| fg.pid > 0 && fg.pid as u32 == p);
            if same_root && is_interactive_shell(&fg.name, &fg.argv) {
                return false;
            }
            return !fg.name.is_empty() || !fg.argv.is_empty();
        }
        if !self.argv.is_empty() {
            return !is_interactive_shell("", &self.argv);
        }
        !self.agent.is_empty() && !is_interactive_shell(&self.agent, &[])
    }

    /// Human-readable command label for a working non-agent terminal, from its
    /// foreground process or launch argv (e.g. `cargo test`, `nvim src/ui.rs`).
    pub fn working_command(&self) -> Option<String> {
        let format_cmd = |name: &str, argv: &[String]| -> Option<String> {
            if !argv.is_empty() {
                let head = argv[0].rsplit('/').next().unwrap_or(&argv[0]);
                let head = head.strip_prefix('-').unwrap_or(head);
                if argv.len() == 1 {
                    return (!head.is_empty()).then(|| head.to_string());
                }
                let rest = argv[1..].join(" ");
                return Some(format!("{head} {rest}"));
            }
            (!name.is_empty()).then(|| name.to_string())
        };
        if let Some(fg) = &self.foreground
            && let Some(cmd) = format_cmd(&fg.name, &fg.argv)
        {
            return Some(cmd);
        }
        if let Some(unwrapped) = crate::programs::unwrap_launch_argv(&self.argv) {
            return Some(unwrapped.to_string());
        }
        format_cmd(&self.agent, &self.argv)
    }

    /// The machine it runs on: `vps` in `vps/t7`, None here.
    pub fn machine(&self) -> Option<&str> {
        machine_of(&self.address)
    }

    /// How long since it last changed: `now`, `5m`, `2h`, `1d`.
    pub fn since(&self, now_ms: u64) -> String {
        format_since(self.status_ms.max(self.created_ms), now_ms)
    }

    /// How long a non-agent terminal's foreground command has been running.
    pub fn since_working(&self, now_ms: u64) -> String {
        format_since(self.foreground_ms.max(self.created_ms), now_ms)
    }

    /// What to call it: its name, else its address.
    pub fn label(&self) -> &str {
        if self.name.is_empty() { &self.address } else { &self.name }
    }

    /// What it runs, as the pane header names it: its name, its status title,
    /// its program, its title, or its address.
    pub fn display(&self) -> &str {
        if !self.name.is_empty() {
            return &self.name;
        }
        if !self.title.is_empty() {
            return &self.title;
        }
        if !self.agent.is_empty() {
            return &self.agent;
        }
        &self.address
    }

    /// The program's live title, when it says more than its agent name or
    /// address. The tab bar and the sidebar both show this for an unnamed
    /// agent, as the app does.
    pub fn live_title(&self) -> Option<&str> {
        (!self.title.is_empty() && self.title != self.agent && self.title != self.address)
            .then_some(self.title.as_str())
    }
}

/// Another computer this core runs programs on (`hc machine add`). Its
/// terminals are addressed `name/t7`; this computer's are plain `t7`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Machine {
    pub name: String,
    /// connecting, connected, needs_login or unreachable.
    pub state: String,
    pub host: String,
    pub version: String,
    /// The target ssh reaches it at.
    pub target: String,
    /// True when `target` is a custom `--via` command rather than an ssh target.
    pub via: bool,
    /// A sandbox for a task, not one that stays.
    pub temporary: bool,
    /// False when its programs end at logout (null: unknown, or not applicable).
    pub keeps_running_after_logout: Option<bool>,
    pub why: Option<String>,
}

impl Machine {
    pub fn from_record(v: &Value) -> Machine {
        Machine {
            name: v["name"].as_str().unwrap_or_default().into(),
            state: v["state"].as_str().unwrap_or_default().into(),
            host: v["host"].as_str().unwrap_or_default().into(),
            version: v["version"].as_str().unwrap_or_default().into(),
            target: v["target"].as_str().unwrap_or_default().into(),
            via: v["via"].as_bool().unwrap_or(false),
            temporary: v["temporary"].as_bool().unwrap_or(false),
            keeps_running_after_logout: v["keeps_running_after_logout"].as_bool(),
            why: v["why"].as_str().map(Into::into),
        }
    }

    pub fn connected(&self) -> bool {
        matches!(self.state.as_str(), "connected" | "connecting" | "")
    }

    /// What the sidebar says after the name: a state, when it isn't usable.
    pub fn note(&self) -> &str {
        match self.state.as_str() {
            "connected" | "connecting" | "" => "",
            other => other,
        }
    }
}

/// What a status change asks of the person, as the app's `model::Alert` does:
/// needing you always alerts; finishing alerts only if the person wasn't
/// looking at it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alert {
    Blocked,
    Done,
}

/// The alert a change from `prev` to `new` raises, if any, given whether the
/// person is looking at the terminal.
pub fn alert(prev: Option<&str>, new: Option<&str>, looking: bool) -> Option<Alert> {
    let blocked = |w: Option<&str>| matches!(w, Some("blocked" | "error"));
    let busy = |w: Option<&str>| matches!(w, Some("working" | "blocked" | "error"));
    if blocked(new) && !blocked(prev) {
        Some(Alert::Blocked)
    } else if busy(prev) && new.is_some() && !busy(new) && !looking {
        Some(Alert::Done)
    } else {
        None
    }
}

/// Whether a process is an interactive shell sitting at its prompt (not `-c` / script).
fn is_interactive_shell(program: &str, argv: &[String]) -> bool {
    if argv.iter().skip(1).any(|arg| {
        (!arg.starts_with('-') && !arg.starts_with('+'))
            || matches!(arg.split('=').next(), Some("--command" | "--commands"))
            || (arg.starts_with('-') && !arg.starts_with("--") && arg[1..].contains('c'))
    }) {
        return false;
    }
    let name = if program.is_empty() { argv.first().map(String::as_str).unwrap_or_default() } else { program };
    let base = name.rsplit('/').next().unwrap_or(name);
    let base = base.strip_prefix('-').unwrap_or(base);
    matches!(base, "sh" | "bash" | "zsh" | "fish" | "nu" | "dash" | "ksh" | "tcsh" | "csh" | "pwsh" | "cmd.exe")
}

fn format_since(at: u64, now_ms: u64) -> String {
    let ms = now_ms.saturating_sub(at);
    let minutes = ms / 60_000;
    match minutes {
        0 => "now".into(),
        1..=59 => format!("{minutes}m"),
        60..=1439 => format!("{}h", minutes / 60),
        _ => format!("{}d", minutes / 1440),
    }
}

/// The machine part of a terminal address: `vps` in `vps/t7`, none here.
pub fn machine_of(address: &str) -> Option<&str> {
    address.split_once('/').map(|(m, _)| m)
}

/// Every terminal and machine the core reports, and the agent list rolled up
/// from them.
#[derive(Default, Debug, Clone, PartialEq)]
pub struct Model {
    pub terminals: BTreeMap<String, Terminal>,
    /// The other computers this core reaches, by name.
    pub machines: BTreeMap<String, Machine>,
}

impl Model {
    /// One space per folder on each machine, one tab per terminal, in the
    /// order the core lists them: where a screen lands when it has no shared
    /// document yet.
    pub fn group_by_folder(&self) -> Workspace {
        let mut ws = Workspace::default();
        let mut order: Vec<(Option<String>, String)> = Vec::new();
        let mut terminals: Vec<&Terminal> = self.terminals.values().filter(|t| t.live).collect();
        terminals.sort_by_key(|t| t.address.clone());
        for t in &terminals {
            let key = (machine_of(&t.address).map(str::to_owned), t.cwd.clone());
            if !order.contains(&key) {
                order.push(key);
            }
        }
        order.sort();
        for (machine, folder) in order {
            let space_id = fresh_id("sp");
            let mut space = crate::workspace::Space {
                id: space_id.clone(),
                name: String::new(),
                folder: folder.clone(),
                machine: machine.clone(),
                tabs: Vec::new(),
                active: None,
            };
            for t in terminals.iter().filter(|t| {
                t.cwd == folder && machine_of(&t.address).map(str::to_owned) == machine
            }) {
                let pane_id = fresh_id("p");
                let tab_id = fresh_id("tb");
                let pane = crate::layout::Pane {
                    id: pane_id,
                    terminal: t.address.clone(),
                    size: crate::layout::Size::default(),
                    name: String::new(),
                };
                space.tabs.push(crate::workspace::Tab::new(&tab_id, "", pane));
            }
            if let Some(first) = space.tabs.first() {
                space.active = Some(first.id.clone());
            }
            ws.add_space(space);
        }
        ws.active = ws.spaces.first().map(|s| s.id.clone());
        ws
    }

    /// The agents sidebar: every terminal with a program, pinned first, then
    /// most urgent, then most recently changed.
    pub fn agents(&self, ws: &Workspace) -> Vec<&Terminal> {
        let mut agents: Vec<&Terminal> = ws
            .addresses()
            .iter()
            .filter_map(|a| self.terminals.get(a))
            .filter(|t| t.is_agent())
            .collect();
        agents.sort_by_key(|t| {
            (
                !t.pinned(),
                std::cmp::Reverse(t.priority()),
                std::cmp::Reverse(t.status_ms.max(t.created_ms)),
            )
        });
        agents
    }

    /// Every agent in the core, shown or not (a sub-agent may have no pane).
    pub fn all_agents(&self) -> Vec<&Terminal> {
        let mut agents: Vec<&Terminal> = self.terminals.values().filter(|t| t.is_agent() && t.live).collect();
        agents.sort_by_key(|t| {
            (!t.pinned(), std::cmp::Reverse(t.priority()), std::cmp::Reverse(t.status_ms.max(t.created_ms)))
        });
        agents
    }

    /// The live children of `address`, depth first, each with its depth so a
    /// tree draws them under their parent.
    pub fn children(&self, address: &str) -> Vec<(&Terminal, usize)> {
        fn walk<'a>(model: &'a Model, parent: &str, depth: usize, out: &mut Vec<(&'a Terminal, usize)>) {
            let mut kids: Vec<&Terminal> =
                model.terminals.values().filter(|t| t.live && t.parent.as_deref() == Some(parent)).collect();
            kids.sort_by_key(|t| t.address.clone());
            for kid in kids {
                out.push((kid, depth));
                walk(model, &kid.address, depth + 1, out);
            }
        }
        let mut out = Vec::new();
        walk(self, address, 1, &mut out);
        out
    }

    /// Whether an agent is shown under a parent in the sidebar: it has a
    /// parent, and no pane of its own (`ws.pane_of` says none).
    pub fn is_sub_agent(&self, ws: &Workspace, terminal: &Terminal) -> bool {
        terminal.parent.is_some() && ws.pane_of(&terminal.address).is_none()
    }

    /// A tab's most urgent agent status, across all its panes: blocked > done >
    /// working > idle, as the app's tab bar shows it. None when it has none.
    pub fn tab_status(&self, tab: &crate::workspace::Tab) -> Option<&'static str> {
        let mut best: Option<(&'static str, u8)> = None;
        tab.root.for_each_terminal(&mut |a| {
            if let Some(t) = self.terminals.get(a)
                && t.is_agent()
                && t.live
            {
                let word = t.attention();
                let rank = match word {
                    "blocked" => 4,
                    "done" => 3,
                    "working" => 2,
                    _ => 1,
                };
                if best.is_none_or(|(_, r)| rank > r) {
                    best = Some((word, rank));
                }
            }
        });
        best.map(|(w, _)| w)
    }

    /// Counts `(agents_in_workspace, blocked_agents_in_workspace)` without
    /// allocating a `Vec`.
    pub fn agent_counts(&self, ws: &Workspace) -> (usize, usize) {
        let mut total = 0usize;
        let mut blocked = 0usize;
        for space in &ws.spaces {
            for tab in &space.tabs {
                tab.root.for_each_terminal(&mut |a| {
                    if let Some(t) = self.terminals.get(a)
                        && t.is_agent()
                    {
                        total += 1;
                        if t.attention() == "blocked" {
                            blocked += 1;
                        }
                    }
                });
            }
        }
        (total, blocked)
    }

    /// A space's status: its most urgent agent across its tabs, or None when
    /// nothing in it is worth a mark. As the app's sidebar shows it, only
    /// what needs you is drawn, so a working or idle space has no mark.
    pub fn space_status(&self, space: &crate::workspace::Space) -> Option<&'static str> {
        let word = space
            .tabs
            .iter()
            .filter_map(|tab| self.tab_status(tab))
            .max_by_key(|w| match *w {
                "blocked" => 4,
                "done" => 3,
                "working" => 2,
                _ => 1,
            })?;
        match word {
            "blocked" | "done" => Some(word),
            _ => None,
        }
    }

    /// What a tab is called: a name the person gave (tab or single-pane name)
    /// stays; an unnamed tab prefers its lead terminal's manual name (when a
    /// goal is present), then `hctui.goal`, then its lead agent's live title.
    pub fn tab_display(&self, tab: &crate::workspace::Tab, space: &crate::workspace::Space) -> String {
        if !tab.name.is_empty() {
            return tab.name.clone();
        }
        let panes = tab.root.panes();
        if panes.len() == 1 && !panes[0].name.is_empty() {
            return panes[0].name.clone();
        }
        let lead = tab.addresses().iter().find_map(|a| self.terminals.get(a));
        if let Some(t) = lead {
            if let Some(goal) = t.goal() {
                return if !t.name.is_empty() { t.name.clone() } else { goal.to_string() };
            }
            if t.is_agent()
                && let Some(title) = t.live_title()
            {
                return title.to_string();
            }
        }
        tab.label(space)
    }

    /// A machine's record, or this computer's when None.
    pub fn machine(&self, name: Option<&str>) -> Option<&Machine> {
        name.and_then(|n| self.machines.get(n))
    }
}

/// Cached `$HOME` so drawing and labels don't lock the process env mutex per call.
pub(crate) fn home_dir() -> &'static str {
    static HOME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HOME.get_or_init(|| std::env::var("HOME").unwrap_or_default()).as_str()
}

/// This computer's hostname, for the git identity a commit falls back to.
/// Read once: it does not change while the window runs.
pub(crate) fn hostname() -> &'static str {
    static HOST: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HOST.get_or_init(|| {
        std::process::Command::new("hostname")
            .output()
            .ok()
            .and_then(|out| String::from_utf8(out.stdout).ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "localhost".into())
    })
    .as_str()
}

/// The last part of a folder, `~` for home.
pub fn folder_name(path: &str) -> String {
    let home = home_dir();
    if !home.is_empty() && path.trim_end_matches('/') == home.trim_end_matches('/') {
        return "~".into();
    }
    path.trim_end_matches('/').rsplit('/').next().filter(|f| !f.is_empty()).unwrap_or(path).into()
}

/// A fresh id for a pane, tab or space: random, as the app makes them, so two
/// screens never hand out the same one.
pub fn fresh_id(prefix: &str) -> String {
    use std::hash::{BuildHasher, Hasher};
    let random = || std::collections::hash_map::RandomState::new().build_hasher().finish();
    format!("{prefix}{:016x}{:016x}", random(), random())
}

/// The layout this screen keeps for itself (the app's `view.json`): which
/// space and tab are shown, the focus, settled tabs, and what has been seen.
/// Structure comes from the core's document; this is what is local to a screen.
#[derive(serde::Serialize, serde::Deserialize, Default, Debug, Clone)]
pub struct Saved {
    #[serde(default)]
    pub active_space: Option<String>,
    #[serde(default)]
    pub active_tabs: BTreeMap<String, String>,
    #[serde(default)]
    pub focused_panes: BTreeMap<String, String>,
    #[serde(default)]
    pub zoomed: BTreeMap<String, String>,
    #[serde(default)]
    pub settled: BTreeMap<String, u64>,
    /// Where each machine's shared document was when this screen read it.
    #[serde(default)]
    pub versions: BTreeMap<String, u64>,
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default)]
    pub sidebar: Option<bool>,
    #[serde(default)]
    pub agents: Option<bool>,
    /// The agents list's sort (`priority` or `grouped`).
    #[serde(default)]
    pub agents_sort: Option<String>,
    #[serde(default)]
    pub sidebar_width: Option<u16>,
    /// The panel each space had open (`files` or `changes`), by space id.
    #[serde(default)]
    pub panels: BTreeMap<String, String>,
    /// Idle agents manually moved from `Recently` to `Idle`, keyed by address
    /// with the `activity_ms` they had when dismissed.
    #[serde(default)]
    pub recent_dismissed: BTreeMap<String, u64>,
}

impl Saved {
    /// This screen's choices, read back onto a workspace built from documents.
    pub fn apply(&self, ws: &mut Workspace) {
        for space in &mut ws.spaces {
            if let Some(tab) = self.active_tabs.get(&space.id)
                && space.tabs.iter().any(|t| t.id == *tab)
            {
                space.active = Some(tab.clone());
            }
            for tab in &mut space.tabs {
                if let Some(pane) = self.focused_panes.get(&tab.id)
                    && tab.root.get_pane(pane).is_some()
                {
                    tab.focused = Some(pane.clone());
                }
                if let Some(pane) = self.zoomed.get(&tab.id)
                    && tab.root.get_pane(pane).is_some()
                {
                    tab.zoomed = Some(pane.clone());
                }
                tab.settled = self.settled.get(&tab.id).copied();
            }
        }
        if let Some(active) = &self.active_space
            && ws.spaces.iter().any(|s| s.id == *active)
        {
            ws.active = Some(active.clone());
        }
    }

    /// This screen's choices, as they stand now.
    pub fn capture(ws: &Workspace) -> Saved {
        Saved {
            active_space: ws.active.clone(),
            active_tabs: ws.spaces.iter().filter_map(|s| s.active.clone().map(|t| (s.id.clone(), t))).collect(),
            focused_panes: ws
                .spaces
                .iter()
                .flat_map(|s| s.tabs.iter())
                .filter_map(|t| t.focused.clone().map(|p| (t.id.clone(), p)))
                .collect(),
            zoomed: ws
                .spaces
                .iter()
                .flat_map(|s| s.tabs.iter())
                .filter_map(|t| t.zoomed.clone().map(|p| (t.id.clone(), p)))
                .collect(),
            settled: ws
                .spaces
                .iter()
                .flat_map(|s| s.tabs.iter())
                .filter_map(|t| t.settled.map(|at| (t.id.clone(), at)))
                .collect(),
            ..Saved::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Pane;
    use crate::workspace::{Space, Tab};

    fn terminal(address: &str, state: &str, turn: u64) -> Terminal {
        Terminal {
            address: address.into(),
            state: state.into(),
            live: true,
            agent: "claude".into(),
            turn,
            labels: BTreeMap::new(),
            ..Terminal::default()
        }
    }

    fn ws_with(addresses: &[&str]) -> Workspace {
        let mut ws = Workspace::default();
        let mut space = Space::new(
            "sp1",
            "",
            "/repo",
            None,
            Tab::new("tb1", "", Pane { id: "p1".into(), terminal: addresses[0].into(), size: Default::default(), name: String::new() }),
        );
        for (i, address) in addresses.iter().enumerate().skip(1) {
            let tab_id = format!("tb{}", i + 1);
            let pane = Pane { id: format!("p{}", i + 1), terminal: (*address).into(), size: Default::default(), name: String::new() };
            space.tabs.push(Tab::new(&tab_id, "", pane));
        }
        ws.add_space(space);
        ws.active = Some("sp1".into());
        ws
    }

    #[test]
    fn needing_you_alerts_and_finishing_alerts_only_when_unseen() {
        // Becoming blocked always alerts, seen or not.
        assert_eq!(alert(Some("working"), Some("blocked"), true), Some(Alert::Blocked));
        assert_eq!(alert(Some("working"), Some("blocked"), false), Some(Alert::Blocked));
        // Finishing alerts only when the person wasn't looking.
        assert_eq!(alert(Some("working"), Some("done"), false), Some(Alert::Done));
        assert_eq!(alert(Some("working"), Some("idle"), false), Some(Alert::Done));
        assert_eq!(alert(Some("working"), Some("done"), true), None);
        // A blocked that stays blocked, or a shell that never worked, is quiet.
        assert_eq!(alert(Some("blocked"), Some("blocked"), false), None);
        assert_eq!(alert(None, Some("idle"), false), None);
    }

    #[test]
    fn a_tabs_status_is_its_most_urgent_agent() {
        let mut m = Model::default();
        m.terminals.insert("t1".into(), terminal("t1", "working", 1));
        m.terminals.insert("t2".into(), terminal("t2", "blocked", 1));
        let mut tab = Tab::new(
            "tb1",
            "",
            Pane { id: "p1".into(), terminal: "t1".into(), size: Default::default(), name: String::new() },
        );
        assert_eq!(m.tab_status(&tab), Some("working"));
        tab.root.split("p1", crate::layout::Axis::Row, crate::layout::Node::pane("p2", "t2"), "s1");
        assert_eq!(m.tab_status(&tab), Some("blocked"), "the most urgent of its panes wins");
    }

    #[test]
    fn a_space_says_it_needs_you_only_when_something_does() {
        let mut m = Model::default();
        m.terminals.insert("t1".into(), terminal("t1", "working", 1));
        let ws = ws_with(&["t1"]);
        let space = &ws.spaces[0];
        assert_eq!(m.space_status(space), None, "working is not a mark");
        // A done the person has not seen needs you; once seen, it doesn't.
        m.terminals.insert("t1".into(), terminal("t1", "done", 2));
        assert_eq!(m.space_status(space), Some("done"));
        m.terminals.get_mut("t1").unwrap().labels.insert("herdr.seen".into(), "2".into());
        assert_eq!(m.space_status(space), None, "seen, so it is quiet");
        // A blocked agent wins over anything quieter in the same space.
        m.terminals.insert("t2".into(), terminal("t2", "blocked", 1));
        let ws = ws_with(&["t1", "t2"]);
        assert_eq!(m.space_status(&ws.spaces[0]), Some("blocked"));
    }

    #[test]
    fn an_unnamed_tab_follows_its_agents_live_title() {
        let mut m = Model::default();
        let mut t = terminal("t1", "working", 1);
        t.title = "fixing the login".into();
        m.terminals.insert("t1".into(), t);
        let space = Space::new(
            "sp1",
            "",
            "/repo",
            None,
            Tab::new("tb1", "", Pane { id: "p1".into(), terminal: "t1".into(), size: Default::default(), name: String::new() }),
        );
        let tab = &space.tabs[0];
        assert_eq!(m.tab_display(tab, &space), "fixing the login");
        // A name the person gave stays.
        let mut named = tab.clone();
        named.name = "api".into();
        assert_eq!(m.tab_display(&named, &space), "api");
    }

    #[test]
    fn the_shared_seen_turn_turns_done_into_idle() {
        let mut t = terminal("t1", "done", 3);
        // No client has shared a seen turn: the program's done stays done.
        assert_eq!(t.attention(), "done");
        t.labels.insert("herdr.seen".into(), "3".into());
        assert_eq!(t.attention(), "idle", "a person has seen turn 3");
        t.turn = 4;
        assert_eq!(t.attention(), "done", "a newer turn is unseen");
        // A missing label is not 0: with the label gone, seen falls back.
        t.labels.remove("herdr.seen");
        assert_eq!(t.seen_turn(), None);
    }

    #[test]
    fn blocked_and_working_do_not_depend_on_seen() {
        let mut t = terminal("t1", "blocked", 2);
        t.labels.insert("herdr.seen".into(), "5".into());
        assert_eq!(t.attention(), "blocked");
        t.state = "working".into();
        assert_eq!(t.attention(), "working");
    }

    #[test]
    fn a_pinned_agent_comes_first_in_the_list() {
        let mut a = terminal("t1", "working", 1);
        a.status_ms = 10;
        let mut b = terminal("t2", "idle", 1);
        b.status_ms = 20;
        b.labels.insert("herdr.pinned".into(), "1".into());
        let mut m = Model::default();
        m.terminals.insert("t1".into(), a);
        m.terminals.insert("t2".into(), b);
        let ws = ws_with(&["t1", "t2"]);
        let order: Vec<&str> = m.agents(&ws).iter().map(|t| t.address.as_str()).collect();
        assert_eq!(order, ["t2", "t1"], "pinned first, though t1 is working");
    }

    #[test]
    fn agents_put_blocked_before_done_before_working() {
        let mut m = Model::default();
        for (address, state) in [("t1", "working"), ("t2", "blocked"), ("t3", "done")] {
            m.terminals.insert(address.into(), terminal(address, state, 1));
        }
        let ws = ws_with(&["t1", "t2", "t3"]);
        let order: Vec<&str> = m.agents(&ws).iter().map(|t| t.address.as_str()).collect();
        assert_eq!(order, ["t2", "t3", "t1"]);
    }

    #[test]
    fn a_shell_is_not_an_agent() {
        // A shell is named by its program but reports no status.
        let mut shell = terminal("t1", "", 0);
        shell.agent = "sh".into();
        let mut m = Model::default();
        m.terminals.insert("t1".into(), shell);
        let ws = ws_with(&["t1"]);
        assert!(m.agents(&ws).is_empty());
    }

    #[test]
    fn a_sub_agent_is_found_under_its_parent() {
        let mut kid = terminal("t2", "working", 1);
        kid.parent = Some("t1".into());
        let mut m = Model::default();
        m.terminals.insert("t1".into(), terminal("t1", "working", 1));
        m.terminals.insert("t2".into(), kid);
        assert_eq!(m.children("t1").iter().map(|(t, _)| t.address.as_str()).collect::<Vec<_>>(), ["t2"]);
    }

    #[test]
    fn a_sub_agents_tree_is_depth_first_with_its_depth() {
        let mut kid = terminal("t2", "working", 1);
        kid.parent = Some("t1".into());
        let mut grandchild = terminal("t3", "working", 1);
        grandchild.parent = Some("t2".into());
        let mut m = Model::default();
        m.terminals.insert("t1".into(), terminal("t1", "working", 1));
        m.terminals.insert("t2".into(), kid);
        m.terminals.insert("t3".into(), grandchild);
        let tree: Vec<(&str, usize)> = m.children("t1").iter().map(|(t, d)| (t.address.as_str(), *d)).collect();
        assert_eq!(tree, [("t2", 1), ("t3", 2)], "a child, then its child, each one deeper");
    }

    #[test]
    fn a_sub_agent_is_never_done() {
        // It reports to its parent: a done reads idle in the tree, an error
        // needs you as a block does.
        let mut done = terminal("t2", "done", 1);
        done.parent = Some("t1".into());
        assert_eq!(done.attention(), "done", "on its own, a done is done");
        assert_eq!(done.kid_word(), "idle", "under its parent, it isn't");
        let mut error = terminal("t3", "error", 1);
        error.parent = Some("t1".into());
        assert_eq!(error.kid_word(), "blocked");
        assert!(error.kid_priority() > done.kid_priority());
    }

    #[test]
    fn a_sub_agent_with_a_pane_is_not_shown_under_its_parent() {
        let mut kid = terminal("t2", "working", 1);
        kid.parent = Some("t1".into());
        let mut m = Model::default();
        m.terminals.insert("t1".into(), terminal("t1", "working", 1));
        m.terminals.insert("t2".into(), kid.clone());
        let mut ws = ws_with(&["t1", "t2"]);
        assert!(!m.is_sub_agent(&ws, &kid), "it has a pane of its own");
        ws = ws_with(&["t1"]);
        assert!(m.is_sub_agent(&ws, &kid), "with no pane, it shows under its parent");
    }

    #[test]
    fn a_working_terminal_distinguishes_active_commands_from_idle_shells() {
        // Idle interactive shell at prompt is not a working terminal.
        let idle_shell = Terminal::from_record(&serde_json::json!({
            "address": "t1",
            "state": "live",
            "pid": 100,
            "argv": ["/usr/bin/fish", "-li"],
            "foreground": {"pid": 100, "name": "fish", "argv": ["-fish", "-li"], "cwd": "/repo"}
        }));
        assert!(!idle_shell.is_agent());
        assert!(!idle_shell.is_working_terminal());

        // Running a foreground command inside the shell makes it a working terminal.
        let mut busy_shell = idle_shell.clone();
        busy_shell.foreground = Some(Foreground {
            pid: 205,
            name: "cargo".into(),
            argv: vec!["/usr/bin/cargo".into(), "test".into(), "--lib".into()],
            cwd: "/repo".into(),
        });
        assert!(busy_shell.is_working_terminal());
        assert_eq!(busy_shell.working_command().as_deref(), Some("cargo test --lib"));

        // A shell started with `-c` is running a command, not sitting idle.
        let sh_cmd = Terminal::from_record(&serde_json::json!({
            "address": "t2",
            "state": "live",
            "pid": 300,
            "argv": ["sh", "-c", "sleep 60"]
        }));
        assert!(sh_cmd.is_working_terminal());

        // An agent is handled as an agent, not a plain working terminal.
        let agent = terminal("t3", "working", 1);
        assert!(!agent.is_working_terminal());
    }

    #[test]
    fn the_saved_view_keeps_the_shown_tab_and_the_settled_ones() {
        let mut ws = ws_with(&["t1", "t2"]);
        ws.settle("tb2", 42);
        let saved = Saved::capture(&ws);
        assert_eq!(saved.settled.get("tb2"), Some(&42));
        let mut back = ws.clone();
        for tab in back.spaces.iter_mut().flat_map(|s| s.tabs.iter_mut()) {
            tab.settled = None;
            tab.focused = None;
        }
        saved.apply(&mut back);
        assert_eq!(back.space().and_then(|s| s.tabs.iter().find(|t| t.id == "tb2")).and_then(|t| t.settled), Some(42));
    }

    #[test]
    fn terminal_context_labels_and_title_priority() {
        let mut t = terminal("t1", "done", 2);
        assert!(!t.has_context());
        assert_eq!(t.goal(), None);
        assert_eq!(t.summary(), None);
        assert_eq!(t.context_summary(), None);
        assert_eq!(t.task_title(), "claude");

        // Whitespace-only labels are ignored; OSC message acts as summary fallback.
        t.labels.insert(LABEL_GOAL.into(), "   ".into());
        t.labels.insert(LABEL_SUMMARY.into(), "\t\n".into());
        t.message = "Waiting for approval".into();
        assert_eq!(t.goal(), None);
        assert_eq!(t.summary(), None);
        assert_eq!(t.context_summary(), Some("Waiting for approval"));
        assert!(t.has_context());

        // `hctui.summary` takes precedence over OSC message; `hctui.goal` beats `live_title`.
        t.title = "OSC live title".into();
        assert_eq!(t.task_title(), "OSC live title");
        t.labels.insert(LABEL_GOAL.into(), " 修复拖拽重排误触发 ".into());
        t.labels.insert(LABEL_SUMMARY.into(), " 311 项单测全过 ".into());
        assert_eq!(t.goal(), Some("修复拖拽重排误触发"));
        assert_eq!(t.summary(), Some("311 项单测全过"));
        assert_eq!(t.context_summary(), Some("311 项单测全过"));
        assert_eq!(t.task_title(), "修复拖拽重排误触发");

        // Manual terminal name always beats `hctui.goal`.
        t.name = "manual-agent".into();
        assert_eq!(t.task_title(), "manual-agent");

        // Tab display priority: manual tab name > manual pane name > manual terminal name > goal > live_title.
        let mut m = Model::default();
        let mut unnamed_term = terminal("t2", "working", 1);
        unnamed_term.title = "osc-title".into();
        unnamed_term.labels.insert(LABEL_GOAL.into(), "优化预览卡".into());
        m.terminals.insert("t2".into(), unnamed_term);
        let mut space = Space::new(
            "sp1",
            "repo",
            "/repo",
            None,
            Tab::new("tb1", "", Pane { id: "p1".into(), terminal: "t2".into(), size: Default::default(), name: String::new() }),
        );
        assert_eq!(m.tab_display(&space.tabs[0], &space), "优化预览卡");
        m.terminals.get_mut("t2").unwrap().name = "term-manual".into();
        assert_eq!(m.tab_display(&space.tabs[0], &space), "term-manual");
        space.tabs[0].root.get_pane_mut("p1").unwrap().name = "pane-manual".into();
        assert_eq!(m.tab_display(&space.tabs[0], &space), "pane-manual");
        space.tabs[0].name = "tab-manual".into();
        assert_eq!(m.tab_display(&space.tabs[0], &space), "tab-manual");
    }
}
