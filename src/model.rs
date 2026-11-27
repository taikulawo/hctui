//! The window's world: spaces, each with tabs, each tab with panes; plus the
//! agents list Herdr rolls up from every space. Pure data, so the rules test
//! without a core or a terminal.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// One terminal as the core describes it (the fields this client draws).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Terminal {
    pub address: String,
    pub name: String,
    /// The program's own word from OSC 7501: working, blocked, done, idle...
    pub state: String,
    pub live: bool,
    /// The app that reports status (`claude`, `codex`), else the program.
    pub agent: String,
    pub title: String,
    pub cwd: String,
    /// When the status last changed, ms since the epoch.
    pub status_ms: u64,
    pub created_ms: u64,
    /// The turn counter: goes up each time it stops working.
    pub turn: u64,
    pub exit_code: Option<i64>,
    pub reason: Option<String>,
    /// Children it started, from the parent field.
    pub parent: Option<String>,
}

impl Terminal {
    pub fn from_record(v: &Value) -> Terminal {
        let program = v["argv"][0].as_str().unwrap_or_default();
        let agent = v["status"]["app"]
            .as_str()
            .filter(|a| !a.is_empty())
            .unwrap_or_else(|| program.rsplit('/').next().unwrap_or_default());
        Terminal {
            address: v["address"].as_str().unwrap_or_default().into(),
            name: v["name"].as_str().unwrap_or_default().into(),
            state: v["status"]["state"].as_str().unwrap_or_default().into(),
            live: v["state"] == "live",
            agent: agent.into(),
            title: v["title"].as_str().unwrap_or_default().into(),
            cwd: v["foreground"]["cwd"].as_str().or(v["cwd"].as_str()).unwrap_or_default().into(),
            status_ms: v["status_ms"].as_u64().unwrap_or(0),
            created_ms: v["created_ms"].as_u64().unwrap_or(0),
            turn: v["turn"].as_u64().unwrap_or(0),
            exit_code: v["exit_code"].as_i64(),
            reason: v["reason"].as_str().map(Into::into),
            parent: v["parent"].as_str().map(Into::into),
        }
    }

    /// Herdr's attention priority: blocked > done > working > idle.
    pub fn priority(&self) -> u8 {
        match self.state.as_str() {
            "blocked" | "error" => 4,
            "done" => 3,
            "working" => 2,
            "idle" => 1,
            _ => 0,
        }
    }

    /// The word the sidebar shows.
    pub fn word(&self) -> &str {
        if !self.live {
            return "ended";
        }
        match self.state.as_str() {
            "" => "running",
            other => other,
        }
    }

    /// What the agents list says in words, as the app's sidebar does: "needs
    /// you" for a block, the agent's own word otherwise.
    pub fn saying(&self) -> &'static str {
        match self.word() {
            "blocked" | "error" => "needs you",
            "running" => "running",
            "working" => "working",
            "done" => "done",
            "idle" => "idle",
            _ => "ended",
        }
    }

    /// The machine it runs on: `vps` in `vps/t7`, None here.
    pub fn machine(&self) -> Option<&str> {
        machine_of(&self.address)
    }

    /// Its own address here: `t7` for `vps/t7`.
    pub fn local(&self) -> &str {
        self.address.rsplit('/').next().unwrap_or(&self.address)
    }

    /// How long since it last changed: `5m`, `2h`, `1d`.
    pub fn since(&self, now_ms: u64) -> String {
        let at = self.status_ms.max(self.created_ms);
        let ms = now_ms.saturating_sub(at);
        let minutes = ms / 60_000;
        match minutes {
            0 => "now".into(),
            1..=59 => format!("{minutes}m"),
            60..=1439 => format!("{}h", minutes / 60),
            _ => format!("{}d", minutes / 1440),
        }
    }

    /// What to call it: its name, else its address.
    pub fn label(&self) -> &str {
        if self.name.is_empty() { &self.address } else { &self.name }
    }
}

/// Another computer this core runs programs on (`hc machine add`). Its
/// terminals are addressed `name/t7`; this computer's are plain `t7`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Machine {
    pub name: String,
    /// connecting, connected, needs_login, needs_update or unreachable.
    pub state: String,
    pub host: String,
    pub version: String,
    /// The target ssh reaches it at.
    pub target: String,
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

/// The machine part of a terminal address: `vps` in `vps/t7`, none here.
pub fn machine_of(address: &str) -> Option<&str> {
    address.split_once('/').map(|(m, _)| m)
}

/// A tab's terminals and how they are split. TUI: one row of panes.
#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    pub name: String,
    /// Left to right; the first is shown until a pane is focused.
    pub panes: Vec<String>,
    pub focused: usize,
}

impl Tab {
    pub fn new(name: &str, address: &str) -> Tab {
        Tab { name: name.into(), panes: vec![address.into()], focused: 0 }
    }

    pub fn current(&self) -> Option<&str> {
        self.panes.get(self.focused).map(String::as_str)
    }
}

/// A place to work: a folder on one machine, its tabs, its agents.
#[derive(Clone, Debug, PartialEq)]
pub struct Space {
    pub name: String,
    pub folder: String,
    /// `hc machine ls`; None: this computer.
    pub machine: Option<String>,
    pub tabs: Vec<Tab>,
    pub active: usize,
}

impl Space {
    pub fn tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }

    /// The terminal on screen.
    pub fn focused(&self) -> Option<&str> {
        self.tab()?.current()
    }
}

/// Where each terminal lives, so events can find its space.
#[derive(Default, Debug)]
pub struct Model {
    pub spaces: Vec<Space>,
    pub active: usize,
    pub terminals: BTreeMap<String, Terminal>,
    /// The other computers this core reaches, by name.
    pub machines: BTreeMap<String, Machine>,
}

impl Model {
    /// The space on screen.
    pub fn space(&self) -> Option<&Space> {
        self.spaces.get(self.active)
    }

    pub fn space_mut(&mut self) -> Option<&mut Space> {
        self.spaces.get_mut(self.active)
    }

    /// The terminal on screen, if any.
    pub fn focused(&self) -> Option<&Terminal> {
        self.terminals.get(self.space()?.focused()?)
    }

    pub fn focused_address(&self) -> Option<String> {
        self.space()?.focused().map(Into::into)
    }

    /// The spaces grouped by machine, this computer first: what the sidebar
    /// draws as one section per machine.
    #[allow(clippy::type_complexity)]
    pub fn by_machine(&self) -> Vec<(Option<String>, Vec<(usize, &Space)>)> {
        let mut out = Vec::new();
        for name in self.machine_names() {
            let spaces: Vec<(usize, &Space)> =
                self.spaces.iter().enumerate().filter(|(_, s)| s.machine == name).collect();
            out.push((name, spaces));
        }
        out
    }

    /// Every machine the core knows, this computer's spaces first.
    pub fn machine_names(&self) -> Vec<Option<String>> {
        let mut names: Vec<Option<String>> = self.machines_in_use();
        for name in self.machines.keys() {
            let name = Some(name.clone());
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    /// Every terminal, in space then tab order.
    pub fn ordered(&self) -> Vec<&Terminal> {
        self.spaces
            .iter()
            .flat_map(|s| s.tabs.iter())
            .flat_map(|t| t.panes.iter())
            .filter_map(|a| self.terminals.get(a))
            .collect()
    }

    /// The agents sidebar: every terminal with a program, most urgent first.
    pub fn agents(&self) -> Vec<&Terminal> {
        let mut agents: Vec<&Terminal> = self.ordered().into_iter().filter(|t| !t.agent.is_empty()).collect();
        agents.sort_by_key(|t| (std::cmp::Reverse(t.priority()), std::cmp::Reverse(t.status_ms.max(t.created_ms))));
        agents
    }

    /// Which space a terminal lives in.
    pub fn space_of(&self, address: &str) -> Option<usize> {
        self.spaces.iter().position(|s| s.tabs.iter().any(|t| t.panes.iter().any(|p| p == address)))
    }

    /// Moves focus to `address`, switching space and tab as needed.
    pub fn focus(&mut self, address: &str) -> bool {
        let Some(space) = self.space_of(address) else {
            return false;
        };
        self.active = space;
        let space = &mut self.spaces[space];
        for (i, tab) in space.tabs.iter_mut().enumerate() {
            if let Some(pane) = tab.panes.iter().position(|p| p == address) {
                space.active = i;
                space.tabs[i].focused = pane;
                return true;
            }
        }
        false
    }

    /// Adds a terminal as a tab of the space for its folder, making that space
    /// when the folder has none yet, and shows it.
    pub fn place(&mut self, address: &str, name: &str, folder: &str) {
        self.terminals
            .entry(address.into())
            .or_insert_with(|| Terminal { address: address.into(), ..Default::default() });
        let title = if name.is_empty() { folder_name(folder) } else { name.into() };
        let machine = machine_of(address).map(str::to_owned);
        // A folder on two machines is two places: the same path there is not this one.
        match self.spaces.iter().position(|s| s.folder == folder && s.machine == machine) {
            Some(at) => {
                let space = &mut self.spaces[at];
                space.tabs.push(Tab::new(&title, address));
                space.active = space.tabs.len() - 1;
                self.active = at;
            }
            None => {
                self.spaces.push(Space {
                    name: folder_name(folder),
                    folder: folder.into(),
                    machine,
                    tabs: vec![Tab::new(&title, address)],
                    active: 0,
                });
                // Kept in machine order, this computer first, so a new remote
                // space doesn't jump above the ones already shown.
                self.sort_spaces();
                self.active = self.spaces.len() - 1;
            }
        }
    }

    /// This computer's spaces first, then each machine's, each in the order
    /// they were made.
    fn sort_spaces(&mut self) {
        let active = self.space().cloned();
        self.spaces.sort_by(|a, b| a.machine.cmp(&b.machine));
        if let Some(space) = active {
            self.active = self.spaces.iter().position(|s| *s == space).unwrap_or(self.active);
        }
    }

    /// The spaces of one machine, this computer (`None`) first.
    pub fn machines_in_use(&self) -> Vec<Option<String>> {
        let mut out: Vec<Option<String>> = Vec::new();
        for space in &self.spaces {
            if !out.contains(&space.machine) {
                out.push(space.machine.clone());
            }
        }
        out.sort();
        out
    }

    /// Drops a terminal from every tab; empty tabs go, then empty spaces.
    pub fn remove(&mut self, address: &str) {
        self.terminals.remove(address);
        for space in &mut self.spaces {
            for tab in &mut space.tabs {
                if let Some(i) = tab.panes.iter().position(|p| p == address) {
                    tab.panes.remove(i);
                    tab.focused = tab.focused.min(tab.panes.len().saturating_sub(1));
                }
            }
            space.tabs.retain(|t| !t.panes.is_empty());
            space.active = space.active.min(space.tabs.len().saturating_sub(1));
        }
        self.spaces.retain(|s| !s.tabs.is_empty());
        self.active = self.active.min(self.spaces.len().saturating_sub(1));
    }
}

/// The last part of a folder, `~` for home.
pub fn folder_name(path: &str) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    if !home.is_empty() && path.trim_end_matches('/') == home.trim_end_matches('/') {
        return "~".into();
    }
    path.trim_end_matches('/').rsplit('/').next().filter(|f| !f.is_empty()).unwrap_or(path).into()
}

/// The saved layout: spaces and their tabs, so a restart lands where you were.
#[derive(Serialize, Deserialize, Default)]
pub struct Saved {
    pub spaces: Vec<SavedSpace>,
    pub active: usize,
}

#[derive(Serialize, Deserialize)]
pub struct SavedSpace {
    pub name: String,
    pub folder: String,
    #[serde(default)]
    pub machine: Option<String>,
    pub tabs: Vec<SavedTab>,
    pub active: usize,
}

#[derive(Serialize, Deserialize)]
pub struct SavedTab {
    pub name: String,
    pub panes: Vec<String>,
    pub focused: usize,
}

impl Model {
    pub fn saved(&self) -> Saved {
        Saved {
            spaces: self
                .spaces
                .iter()
                .map(|s| SavedSpace {
                    name: s.name.clone(),
                    folder: s.folder.clone(),
                    machine: s.machine.clone(),
                    active: s.active,
                    tabs: s
                        .tabs
                        .iter()
                        .map(|t| SavedTab { name: t.name.clone(), panes: t.panes.clone(), focused: t.focused })
                        .collect(),
                })
                .collect(),
            active: self.active,
        }
    }

    pub fn restore(&mut self, saved: Saved) {
        self.spaces = saved
            .spaces
            .into_iter()
            .map(|s| Space {
                name: s.name,
                folder: s.folder,
                machine: s.machine,
                active: s.active,
                tabs: s.tabs.into_iter().map(|t| Tab { name: t.name, panes: t.panes, focused: t.focused }).collect(),
            })
            .collect();
        self.active = saved.active.min(self.spaces.len().saturating_sub(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> Model {
        let mut m = Model::default();
        m.place("t1", "build", "/repo/a");
        m.place("t2", "tests", "/repo/a");
        m.place("t3", "docs", "/repo/b");
        m
    }

    #[test]
    fn a_space_holds_the_tabs_of_one_folder() {
        let m = model();
        assert_eq!(m.spaces.len(), 2);
        assert_eq!(m.spaces[0].name, "a");
        assert_eq!(m.spaces[0].tabs.len(), 2, "the folder's second terminal is a tab");
        assert_eq!(m.spaces[1].tabs.len(), 1, "another folder gets its own space");
        assert_eq!(m.active, 1, "the newest one is shown");
        assert_eq!(m.focused_address().as_deref(), Some("t3"));
    }

    #[test]
    fn the_same_folder_on_two_machines_is_two_spaces() {
        let mut m = Model::default();
        m.place("t1", "", "/repo");
        m.place("vps/t1", "", "/repo");
        m.place("vps/t2", "", "/repo");
        assert_eq!(m.spaces.len(), 2, "a path on a machine is not the path here");
        assert_eq!(m.spaces[1].machine.as_deref(), Some("vps"));
        assert_eq!(m.spaces[1].tabs.len(), 2, "its own tabs");
        assert_eq!(
            m.by_machine(),
            vec![(None, vec![(0, &m.spaces[0])]), (Some("vps".into()), vec![(1, &m.spaces[1])]),]
        );
    }

    #[test]
    fn focus_finds_a_terminal_in_any_space() {
        let mut m = model();
        assert!(m.focus("t1"));
        assert_eq!(m.active, 0);
        assert_eq!(m.spaces[0].active, 0);
        assert_eq!(m.focused_address().as_deref(), Some("t1"));
        assert!(m.focus("t2"));
        assert_eq!(m.spaces[0].active, 1);
    }

    #[test]
    fn removing_a_terminal_closes_its_tab_then_its_space() {
        let mut m = model();
        m.remove("t1");
        assert_eq!(m.spaces[0].tabs.len(), 1);
        m.remove("t2");
        assert_eq!(m.spaces.len(), 1, "the emptied space is gone");
        m.remove("t3");
        assert!(m.spaces.is_empty());
    }

    #[test]
    fn agents_put_blocked_before_done_before_working() {
        let mut m = model();
        let mut t = |a: &str, agent: &str, state: &str| {
            let record = serde_json::json!({"address": a, "state": "live", "argv": [agent], "status": {"state": state, "app": agent}});
            m.terminals.insert(a.into(), Terminal::from_record(&record));
        };
        t("t1", "claude", "working");
        t("t2", "codex", "blocked");
        t("t3", "pi", "done");
        let order: Vec<_> = m.agents().iter().map(|a| a.address.as_str()).collect();
        assert_eq!(order, ["t2", "t3", "t1"]);
    }

    #[test]
    fn a_saved_layout_comes_back_the_way_it_was() {
        let mut m = model();
        m.focus("t2");
        let saved = m.saved();
        let mut back = Model::default();
        back.restore(saved);
        assert_eq!(back.spaces, m.spaces);
        assert_eq!(back.active, m.active);
    }
}
