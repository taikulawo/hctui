//! What a typed query keeps: the commands the palette offers, and the spaces,
//! tabs and agents the app's picker lists. Pure data, so the matching tests
//! without a core.

use crate::command::{COMMANDS, Command};
use crate::model::{Model, Terminal};
use crate::workspace::Workspace;

/// A command the palette keeps, with how well its name matches.
#[derive(Clone, Copy, Debug)]
pub struct Found {
    pub command: &'static Command,
    pub score: i32,
}

/// Every command whose name or description holds the query's letters, best
/// first. An empty query keeps them all, in the app's order.
pub fn commands(query: &str) -> Vec<&'static Command> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return COMMANDS.iter().collect();
    }
    let mut scored: Vec<(i32, usize, &'static Command)> = Vec::new();
    for (i, cmd) in COMMANDS.iter().enumerate() {
        let hay = format!("{} {}", cmd.name, cmd.about).to_lowercase();
        if let Some(score) = fuzzy(&hay, &query) {
            scored.push((score, i, cmd));
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, c)| c).collect()
}

/// What a choice opens.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Space(String),
    /// A tab, in its space.
    Tab(String),
    Agent(String),
}

/// One row of the picker.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub label: String,
    /// What it is: `space`, `tab`, `agent`.
    pub kind: &'static str,
    /// Where it is, or how it stands.
    pub hint: String,
    pub target: Target,
    /// The most urgent agent in it (spaces and tabs), for "needs you" first.
    pub status: Option<&'static str>,
}

/// Every space, tab and agent, in the order the sidebar shows them.
pub fn choices(model: &Model, ws: &Workspace) -> Vec<Choice> {
    let mut out = Vec::new();
    for space in &ws.spaces {
        out.push(Choice {
            label: space.label(),
            kind: "space",
            hint: match &space.machine {
                Some(machine) => format!("{machine} · {}", space.folder),
                None => space.folder.clone(),
            },
            target: Target::Space(space.id.clone()),
            status: None,
        });
        for tab in &space.tabs {
            // A tab's status is its most urgent agent across its panes.
            let status = tab
                .addresses()
                .iter()
                .filter_map(|a| model.terminals.get(a))
                .map(|t| t.priority())
                .max()
                .map(|p| match p {
                    4 => "blocked",
                    3 => "done",
                    2 => "working",
                    _ => "idle",
                });
            out.push(Choice {
                label: tab.label(space),
                kind: "tab",
                hint: match &space.machine {
                    Some(machine) => format!("{machine} · {}", space.label()),
                    None => space.label(),
                },
                target: Target::Tab(tab.id.clone()),
                status,
            });
        }
    }
    let agents: Vec<&Terminal> = model.agents(ws);
    for agent in agents {
        out.push(Choice {
            label: ws.terminal_name(&agent.address).unwrap_or_else(|| agent.label()).to_string(),
            kind: "agent",
            hint: format!("{} · {}", agent.agent, agent.address),
            target: Target::Agent(agent.address.clone()),
            status: Some(agent.attention()),
        });
    }
    out
}

/// The picker's rows as the app's `picker` mod lays them out: spaces with
/// something that needs you first (blocked first), then quiet spaces folded
/// under "earlier: N quiet spaces" (shown when `show_earlier` or a query is
/// typed), then a new tab and a new space on each connected machine.
///
/// `quiet` is whether a space has no agent that needs anyone. The returned
/// rows are in the order ↑↓ walk.
pub fn picker(model: &Model, ws: &Workspace, query: &str, show_earlier: bool) -> Vec<PickerRow> {
    let q = query.trim().to_lowercase();
    let has = |text: &str| q.is_empty() || text.to_lowercase().contains(&q);
    // A tab matches by its name, its goal/title, or any of its agents' names/context.
    let tab_matches = |space: &crate::workspace::Space, tab: &crate::workspace::Tab| {
        has(&model.tab_display(tab, space))
            || has(&tab.label(space))
            || tab.addresses().iter().filter_map(|a| model.terminals.get(a)).any(|t| {
                has(t.label())
                    || has(&t.agent)
                    || t.goal().is_some_and(has)
                    || t.context_summary().is_some_and(has)
            })
    };
    let mut busy: Vec<(usize, &crate::workspace::Space)> = Vec::new();
    let mut quiet: Vec<(usize, &crate::workspace::Space)> = Vec::new();
    for space in &ws.spaces {
        // A space matches by its name, or because a tab in it does.
        if !has(&space.label()) && !space.tabs.iter().any(|t| tab_matches(space, t)) {
            continue;
        }
        let needs = space.tabs.iter().flat_map(|t| t.addresses()).filter_map(|a| model.terminals.get(&a)).any(|t| t.attention() == "blocked");
        let working = space.tabs.iter().flat_map(|t| t.addresses()).filter_map(|a| model.terminals.get(&a)).any(|t| t.attention() != "idle");
        if needs || working {
            busy.push((needs as usize, space));
        } else {
            quiet.push((0, space));
        }
    }
    // Blocked spaces first, then working ones, each keeping the app's order.
    busy.sort_by_key(|(needs, _)| std::cmp::Reverse(*needs));
    let mut rows = Vec::new();
    let show_quiet = show_earlier || !q.is_empty();
    let tabs_of = |space: &crate::workspace::Space| -> Vec<PickerRow> {
        let mut out = Vec::new();
        for tab in &space.tabs {
            if tab.settled.is_some() {
                continue;
            }
            // With a query, only the tabs that match it (a space matched by
            // name keeps all of them).
            if !q.is_empty() && !has(&space.label()) && !tab_matches(space, tab) {
                continue;
            }
            let status = tab
                .addresses()
                .iter()
                .filter_map(|a| model.terminals.get(a))
                .map(|t| t.attention())
                .max_by_key(|w| match *w {
                    "blocked" => 4,
                    "done" => 3,
                    "working" => 2,
                    _ => 1,
                });
            out.push(PickerRow::Tab {
                tab: tab.id.clone(),
                space: space.id.clone(),
                label: model.tab_display(tab, space),
                status,
            });
        }
        out
    };
    for (needs, space) in busy {
        rows.push(PickerRow::Space { space: space.id.clone(), label: space.label(), needs: needs > 0 });
        rows.extend(tabs_of(space));
    }
    if !quiet.is_empty() {
        rows.push(PickerRow::Earlier { count: quiet.len(), shown: show_quiet });
        if show_quiet {
            for (_, space) in quiet {
                rows.push(PickerRow::Space { space: space.id.clone(), label: space.label(), needs: false });
                rows.extend(tabs_of(space));
            }
        }
    }
    rows.push(PickerRow::NewTab);
    for machine in model.machines.values().filter(|m| !m.temporary) {
        rows.push(PickerRow::NewSpace { machine: Some(machine.name.clone()) });
    }
    if !model.machines.values().any(|m| !m.temporary) {
        rows.push(PickerRow::NewSpace { machine: None });
    }
    rows
}

/// The row the picker opens on: the shown tab if it is listed, else the first
/// tab, else the first row. The app opens on where you are.
pub fn default_pick(rows: &[PickerRow], ws: &Workspace) -> usize {
    let active = ws.space().and_then(|s| s.active.clone());
    if let Some(at) = active.as_deref().and_then(|id| {
        rows.iter().position(|r| matches!(r, PickerRow::Tab { tab, .. } if tab == id))
    }) {
        return at;
    }
    if let Some(at) = rows.iter().position(|r| matches!(r, PickerRow::Tab { .. })) {
        return at;
    }
    0
}

/// One row of the go-to picker.
#[derive(Clone, Debug, PartialEq)]
pub enum PickerRow {
    /// A space's header: it folds its tabs.
    Space { space: String, label: String, needs: bool },
    Tab { tab: String, space: String, label: String, status: Option<&'static str> },
    /// The quiet spaces' fold: `count` spaces, `shown` whether they are out.
    Earlier { count: usize, shown: bool },
    NewTab,
    /// A new space, on `machine` (None: this computer).
    NewSpace { machine: Option<String> },
}

/// What a query keeps, best match first. An empty query keeps everything.
pub fn rank(all: &[Choice], query: &str) -> Vec<Choice> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return all.to_vec();
    }
    let mut scored: Vec<(i32, usize, &Choice)> = Vec::new();
    for (i, choice) in all.iter().enumerate() {
        let hay = format!("{} {} {}", choice.label, choice.hint, choice.kind).to_lowercase();
        if let Some(score) = fuzzy(&hay, &query) {
            scored.push((score, i, choice));
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, c)| c.clone()).collect()
}

/// A subsequence match's score: higher when the letters sit close together
/// and at a word's start; None when they aren't all there.
fn fuzzy(hay: &str, needle: &str) -> Option<i32> {
    let hay: Vec<char> = hay.chars().collect();
    let mut at = 0usize;
    let mut score = 0i32;
    let mut last: Option<usize> = None;
    for want in needle.chars() {
        let found = hay[at..].iter().position(|c| *c == want)? + at;
        score += 2;
        if last == Some(found.saturating_sub(1)) {
            score += 3;
        }
        if found == 0 || !hay[found - 1].is_alphanumeric() {
            score += 4;
        }
        last = Some(found);
        at = found + 1;
    }
    Some(score - (hay.len() as i32 / 8))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Pane;
    use crate::workspace::{Space, Tab};

    fn model() -> (Model, Workspace) {
        let mut ws = Workspace::default();
        let mut space = Space::new(
            "sp1",
            "api",
            "/repo",
            None,
            Tab::new("tb1", "", Pane { id: "p1".into(), terminal: "t1".into(), size: Default::default(), name: String::new() }),
        );
        space.tabs.push(Tab::new("tb2", "tests", Pane { id: "p2".into(), terminal: "vps/t1".into(), size: Default::default(), name: String::new() }));
        ws.add_space(space);
        ws.active = Some("sp1".into());
        let mut m = Model::default();
        m.terminals.insert(
            "t1".into(),
            Terminal { address: "t1".into(), live: true, agent: "claude".into(), state: "working".into(), ..Default::default() },
        );
        (m, ws)
    }

    #[test]
    fn every_space_tab_and_agent_is_a_choice() {
        let (m, ws) = model();
        let all = choices(&m, &ws);
        let labels: Vec<&str> = all.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, vec!["api", "1", "tests", "t1"]);
        assert_eq!(all[0].kind, "space");
        assert_eq!(all[1].kind, "tab");
    }

    #[test]
    fn a_query_keeps_the_things_that_hold_its_letters() {
        let (m, ws) = model();
        let all = choices(&m, &ws);
        let found = rank(&all, "vps");
        assert!(found.iter().all(|c| c.hint.contains("vps")), "only the remote ones");
        assert!(rank(&all, "").len() == all.len(), "an empty query keeps all");
        assert!(rank(&all, "zzz").is_empty());
    }

    fn busy_model() -> (Model, Workspace) {
        let mut ws = Workspace::default();
        let mut busy = Space::new(
            "sp1",
            "busy",
            "/repo",
            None,
            Tab::new("tb1", "", Pane { id: "p1".into(), terminal: "t1".into(), size: Default::default(), name: String::new() }),
        );
        busy.tabs.push(Tab::new("tb2", "", Pane { id: "p2".into(), terminal: "t2".into(), size: Default::default(), name: String::new() }));
        ws.add_space(busy);
        let quiet = Space::new(
            "sp2",
            "quiet",
            "/other",
            None,
            Tab::new("tb3", "", Pane { id: "p3".into(), terminal: "t3".into(), size: Default::default(), name: String::new() }),
        );
        ws.add_space(quiet);
        ws.active = Some("sp1".into());
        let mut m = Model::default();
        let mut blocked = Terminal { address: "t1".into(), live: true, agent: "claude".into(), state: "blocked".into(), ..Default::default() };
        blocked.turn = 1;
        m.terminals.insert("t1".into(), blocked);
        m.terminals.insert("t2".into(), Terminal { address: "t2".into(), live: true, agent: "codex".into(), state: "working".into(), ..Default::default() });
        m.terminals.insert("t3".into(), Terminal { address: "t3".into(), live: true, agent: "claude".into(), ..Default::default() });
        (m, ws)
    }

    #[test]
    fn the_picker_puts_a_space_that_needs_you_first() {
        let (m, ws) = busy_model();
        let rows = picker(&m, &ws, "", false);
        // The busy space's header comes before the quiet one's.
        let busy_at = rows.iter().position(|r| matches!(r, PickerRow::Space { label, .. } if label == "busy")).unwrap();
        let quiet_at = rows.iter().position(|r| matches!(r, PickerRow::Earlier { .. })).unwrap();
        assert!(busy_at < quiet_at, "a space that needs you is above the quiet fold");
        assert!(matches!(&rows[busy_at], PickerRow::Space { needs, .. } if *needs));
    }

    #[test]
    fn the_picker_folds_quiet_spaces_until_asked() {
        let (m, ws) = busy_model();
        let folded = picker(&m, &ws, "", false);
        assert!(
            folded.iter().any(|r| matches!(r, PickerRow::Earlier { shown: false, .. })),
            "quiet spaces are folded by default"
        );
        assert!(
            !folded.iter().any(|r| matches!(r, PickerRow::Tab { space, .. } if space == "sp2")),
            "their tabs are not listed"
        );
        let open = picker(&m, &ws, "", true);
        assert!(
            open.iter().any(|r| matches!(r, PickerRow::Tab { space, .. } if space == "sp2")),
            "showing earlier lists the quiet space's tabs"
        );
    }

    #[test]
    fn the_picker_ends_with_new_work() {
        let (m, ws) = busy_model();
        let rows = picker(&m, &ws, "", false);
        assert_eq!(rows.last(), Some(&PickerRow::NewSpace { machine: None }));
        assert!(rows.contains(&PickerRow::NewTab));
    }

    #[test]
    fn a_tabs_status_is_its_most_urgent_agent() {
        let (m, ws) = busy_model();
        let all = choices(&m, &ws);
        let tab = all.iter().find(|c| c.target == Target::Tab("tb1".into())).unwrap();
        assert_eq!(tab.status, Some("blocked"));
        let working = all.iter().find(|c| c.target == Target::Tab("tb2".into())).unwrap();
        assert_eq!(working.status, Some("working"));
    }

    #[test]
    fn the_picker_opens_on_the_shown_tab() {
        let (m, ws) = busy_model();
        let rows = picker(&m, &ws, "", false);
        let at = default_pick(&rows, &ws);
        assert!(
            matches!(&rows[at], PickerRow::Tab { tab, .. } if tab == "tb1"),
            "it opens on the shown space's shown tab"
        );
    }

    #[test]
    fn the_palette_finds_commands_by_name_and_by_what_they_do() {
        let all = commands("");
        assert!(all.iter().any(|c| c.name == "pane.split"));
        let found = commands("split");
        assert!(found.iter().take(3).any(|c| c.name == "pane.split"), "the closest first: {:?}", found.iter().map(|c| c.name).take(3).collect::<Vec<_>>());
        assert!(commands("pane.split").iter().any(|c| c.name == "pane.split"));
        assert!(commands("zzzz").is_empty());
        // What they do matches too: "rename" names the rename commands.
        assert!(commands("rename").iter().any(|c| c.name == "tab.rename"));
    }
}
