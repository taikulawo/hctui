//! The order the sidebar lists agents in, and that `agent.next`/`prev` and
//! `agent.select` walk: pinned first, then by what needs you, then by when it
//! last changed. Pure data, so it tests without a window.
//!
//! The app's rules, kept here: a parent takes its most urgent sub-agent's
//! place; a sub-agent shown under its parent gets no place of its own unless
//! it is pinned.

use std::collections::BTreeSet;

use crate::model::{Model, Terminal};
use crate::workspace::Workspace;

/// A parent's urgency: its own, or its most urgent sub-agent's.
fn urgency(model: &Model, t: &Terminal) -> u8 {
    model.children(&t.address).iter().map(|(k, _)| k.kid_priority()).fold(t.priority(), u8::max)
}

/// The agents with a pane, in the order the sidebar numbers them.
pub fn order(model: &Model, ws: &Workspace) -> Vec<String> {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut top: Vec<&Terminal> = Vec::new();
    for space in &ws.spaces {
        for tab in &space.tabs {
            for address in tab.addresses() {
                if !seen.insert(address.clone()) {
                    continue;
                }
                if let Some(t) = model.terminals.get(&address).filter(|t| t.is_agent() && t.live) {
                    top.push(t);
                }
            }
        }
    }
    // A sub-agent drawn in a parent's tree gets no place of its own, unless
    // it is pinned.
    let nested: BTreeSet<String> =
        top.iter().flat_map(|t| model.children(&t.address).into_iter().map(|(k, _)| k.address.clone())).collect();
    let mut agents: Vec<&Terminal> = top.into_iter().filter(|t| t.pinned() || !nested.contains(&t.address)).collect();
    agents.sort_by_key(|t| (!t.pinned(), std::cmp::Reverse(urgency(model, t)), std::cmp::Reverse(t.status_ms.max(t.created_ms))));
    agents.into_iter().map(|t| t.address.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Pane;
    use crate::workspace::{Space, Tab};

    fn agent(address: &str, state: &str) -> Terminal {
        Terminal { address: address.into(), state: state.into(), live: true, agent: "claude".into(), turn: 1, ..Terminal::default() }
    }

    fn ws(spaces: &[(&str, &[&str])]) -> Workspace {
        let mut ws = Workspace::default();
        for (id, addresses) in spaces {
            let mut tabs = Vec::new();
            for (i, address) in addresses.iter().enumerate() {
                let pane = Pane { id: format!("{id}p{i}"), terminal: (*address).into(), size: Default::default(), name: String::new() };
                tabs.push(Tab::new(&format!("{id}t{i}"), "", pane));
            }
            let mut space = Space::new(id, id, "/repo", None, tabs.remove(0));
            space.tabs.extend(tabs);
            ws.add_space(space);
        }
        ws.active = ws.spaces.first().map(|s| s.id.clone());
        ws
    }

    fn model(terminals: &[Terminal]) -> Model {
        let mut m = Model::default();
        for t in terminals {
            m.terminals.insert(t.address.clone(), t.clone());
        }
        m
    }

    #[test]
    fn needs_you_comes_before_done_working_and_idle() {
        let m = model(&[agent("t1", "idle"), agent("t2", "working"), agent("t3", "done"), agent("t4", "blocked")]);
        assert_eq!(order(&m, &ws(&[("sp1", &["t1", "t2", "t3", "t4"])])), ["t4", "t3", "t2", "t1"]);
    }

    #[test]
    fn a_pinned_agent_comes_first_and_keeps_its_own_place() {
        let mut pinned = agent("t1", "idle");
        pinned.labels.insert("herdr.pinned".into(), "1".into());
        let m = model(&[pinned, agent("t2", "blocked")]);
        assert_eq!(order(&m, &ws(&[("sp1", &["t1", "t2"])])), ["t1", "t2"]);
    }

    #[test]
    fn a_parent_takes_its_most_urgent_sub_agents_place() {
        let mut parent = agent("t1", "idle");
        parent.parent = None;
        let mut kid = agent("t2", "blocked");
        kid.parent = Some("t1".into());
        let m = model(&[parent, kid, agent("t3", "working")]);
        // The child has no pane, so only the parent and t3 are placed; the
        // parent ranks by its child's block and comes first.
        assert_eq!(order(&m, &ws(&[("sp1", &["t1", "t3"])])), ["t1", "t3"]);
    }

    #[test]
    fn a_kept_sub_agent_shows_once_under_its_parent_unless_pinned() {
        let parent = agent("t1", "idle");
        let mut kept = agent("t2", "working");
        kept.parent = Some("t1".into());
        let m = model(&[parent, kept.clone()]);
        assert_eq!(order(&m, &ws(&[("sp1", &["t1", "t2"])])), ["t1"], "under its parent");
        let mut pinned = kept.clone();
        pinned.labels.insert("herdr.pinned".into(), "1".into());
        let m = model(&[agent("t1", "idle"), pinned]);
        assert_eq!(order(&m, &ws(&[("sp1", &["t1", "t2"])])), ["t2", "t1"], "pinned, so its own place");
    }

    #[test]
    fn a_shell_is_not_listed() {
        let mut shell = agent("t1", "");
        shell.agent.clear();
        let m = model(&[shell]);
        assert!(order(&m, &ws(&[("sp1", &["t1"])])).is_empty());
    }

    #[test]
    fn each_agent_is_listed_once_even_in_two_tabs() {
        let m = model(&[agent("t1", "working")]);
        assert_eq!(order(&m, &ws(&[("sp1", &["t1", "t1"])])), ["t1"]);
    }
}
