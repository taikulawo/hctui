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
        });
        for tab in &space.tabs {
            out.push(Choice {
                label: tab.label(space),
                kind: "tab",
                hint: match &space.machine {
                    Some(machine) => format!("{machine} · {}", space.label()),
                    None => space.label(),
                },
                target: Target::Tab(tab.id.clone()),
            });
        }
    }
    let agents: Vec<&Terminal> = model.agents(ws);
    for agent in agents {
        out.push(Choice {
            label: agent.label().to_string(),
            kind: "agent",
            hint: format!("{} · {}", agent.agent, agent.address),
            target: Target::Agent(agent.address.clone()),
        });
    }
    out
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
        m.terminals.insert("t1".into(), Terminal { address: "t1".into(), live: true, agent: "claude".into(), ..Default::default() });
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
