//! The `^K` palette: everything the window can open, and what a typed query
//! keeps. Pure data, so the matching tests without a core.

use crate::model::{Model, Terminal};

/// What a choice opens.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Space(usize),
    /// A tab, in its space.
    Tab(usize, usize),
    Agent(String),
}

/// One row of the palette.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub label: String,
    /// What it is: `space`, `tab`, `agent`.
    pub kind: &'static str,
    /// Where it is, or how it stands: `vps`, `needs you`, the folder.
    pub hint: String,
    pub target: Target,
}

/// Every space, tab and agent, in the order the sidebar shows them.
pub fn choices(model: &Model) -> Vec<Choice> {
    let mut out = Vec::new();
    for (i, space) in model.spaces.iter().enumerate() {
        let name = if space.name.is_empty() { space.folder.clone() } else { space.name.clone() };
        out.push(Choice {
            label: name,
            kind: "space",
            hint: match &space.machine {
                Some(machine) => format!("{machine} · {}", space.folder),
                None => space.folder.clone(),
            },
            target: Target::Space(i),
        });
        for (j, tab) in space.tabs.iter().enumerate() {
            out.push(Choice {
                label: tab.name.clone(),
                kind: "tab",
                hint: match &space.machine {
                    Some(machine) => format!("{machine} · {}", space.name),
                    None => space.name.clone(),
                },
                target: Target::Tab(i, j),
            });
        }
    }
    let agents: Vec<&Terminal> = model.agents();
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
    // Better matches first; among equals, the order the sidebar has.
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
    // A shorter thing that holds the query is a tighter match.
    Some(score - (hay.len() as i32 / 8))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Model;

    fn model() -> Model {
        let mut m = Model::default();
        m.place("t1", "api", "/repo");
        m.place("vps/t1", "remote-api", "/srv");
        m
    }

    #[test]
    fn every_space_tab_and_agent_is_a_choice() {
        let all = choices(&model());
        let labels: Vec<&str> = all.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, vec!["repo", "api", "srv", "remote-api"]);
        assert_eq!(all[0].kind, "space");
        assert_eq!(all[1].kind, "tab");
        assert_eq!(all[2].hint, "vps · /srv", "a remote space says its machine");
    }

    #[test]
    fn a_query_keeps_the_things_that_hold_its_letters() {
        let all = choices(&model());
        let found = rank(&all, "vps");
        assert!(found.iter().all(|c| c.hint.contains("vps")), "only the remote ones");
        assert_eq!(found.len(), 2, "its space and its tab");
        assert!(rank(&all, "").len() == all.len(), "an empty query keeps all");
        assert!(rank(&all, "zzz").is_empty());
    }

    #[test]
    fn a_word_start_beats_letters_found_late() {
        let all = vec![
            Choice { label: "xapi".into(), kind: "tab", hint: String::new(), target: Target::Space(0) },
            Choice { label: "api".into(), kind: "tab", hint: String::new(), target: Target::Space(1) },
        ];
        assert_eq!(rank(&all, "api")[0].label, "api");
    }
}
