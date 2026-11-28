//! The agents list: every agent with a pane, across every space, grouped the
//! way the app's `agents` mod groups them. Pure data, so the ordering, the
//! sections and the sub-agent trees test without a window.
//!
//! The app's rules, kept here: pinned agents first; then either sections by
//! what the agent needs (blocked > done > working > idle) or one group per
//! space; a parent takes its most urgent sub-agent's place; a sub-agent is
//! never "done"; a kept sub-agent (one with a pane) shows once, in its
//! parent's tree, unless it is pinned.

use std::collections::BTreeSet;

use crate::model::{Model, Terminal};
use crate::workspace::{Space, Workspace};

/// How the list groups its rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Sort {
    /// Sections by what the agent needs: Needs you, Done, Working, Idle.
    #[default]
    Priority,
    /// One group per space.
    Grouped,
}

impl Sort {
    pub fn name(self) -> &'static str {
        match self {
            Sort::Priority => "Priority",
            Sort::Grouped => "Grouped by space",
        }
    }

    /// The sort the button cycles to.
    pub fn next(self) -> Sort {
        match self {
            Sort::Priority => Sort::Grouped,
            Sort::Grouped => Sort::Priority,
        }
    }

    /// The word `settings.json` keeps.
    pub fn id(self) -> &'static str {
        match self {
            Sort::Priority => "priority",
            Sort::Grouped => "grouped",
        }
    }

    pub fn from_id(id: &str) -> Option<Sort> {
        match id {
            "priority" => Some(Sort::Priority),
            "grouped" => Some(Sort::Grouped),
            _ => None,
        }
    }
}

/// One line of the list: a group's header, or an agent.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    Header {
        /// What the fold remembers it by (`sec-4`, `sp-sp1`, `pinned`).
        key: String,
        label: String,
        count: usize,
        /// The most urgent status in the group, for its color.
        status: Option<&'static str>,
        folded: bool,
    },
    Agent {
        address: String,
        /// How deep in its parent's tree (0: a top-level agent).
        depth: usize,
        /// The last of its siblings: the tree draws └ rather than ├.
        last: bool,
        pinned: bool,
    },
}

/// The list and the order `agent.next`, `agent.prev` and `agent.select` walk.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct List {
    pub lines: Vec<Line>,
    /// The top-level agents in the app's navigation order.
    pub order: Vec<String>,
}

impl List {
    /// Every agent address drawn, top-level or nested, in screen order.
    pub fn addresses(&self) -> Vec<String> {
        self.lines
            .iter()
            .filter_map(|line| match line {
                Line::Agent { address, .. } => Some(address.clone()),
                Line::Header { .. } => None,
            })
            .collect()
    }
}

/// The section title for an urgency rank, as the app names it.
pub fn section(rank: u8) -> &'static str {
    match rank {
        4 => "Needs you",
        3 => "Done",
        2 => "Working",
        _ => "Idle",
    }
}

/// The status word a section's color comes from.
fn section_status(rank: u8) -> Option<&'static str> {
    match rank {
        4 => Some("blocked"),
        3 => Some("done"),
        2 => Some("working"),
        _ => None,
    }
}

/// Every agent with a pane, and the space it is in.
fn top_level<'a>(model: &'a Model, ws: &'a Workspace) -> Vec<(&'a Terminal, &'a Space)> {
    let mut out: Vec<(&Terminal, &Space)> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for space in &ws.spaces {
        for tab in &space.tabs {
            for address in tab.addresses() {
                if !seen.insert(address.clone()) {
                    continue;
                }
                if let Some(t) = model.terminals.get(&address).filter(|t| t.is_agent() && t.live) {
                    out.push((t, space));
                }
            }
        }
    }
    out
}

/// A parent's urgency: its own, or its most urgent sub-agent's.
fn urgency(model: &Model, t: &Terminal) -> u8 {
    model.children(&t.address).iter().map(|(k, _)| k.kid_priority()).fold(t.priority(), u8::max)
}

/// The live sub-agents of `parent`, by address.
fn kids<'a>(model: &'a Model, parent: &str) -> Vec<&'a Terminal> {
    let mut out: Vec<&Terminal> =
        model.terminals.values().filter(|t| t.live && t.parent.as_deref() == Some(parent)).collect();
    out.sort_by_key(|t| t.address.clone());
    out
}

/// Pushes an agent's tree under its row, unless it is folded away.
fn push_tree(lines: &mut Vec<Line>, model: &Model, agent: &Terminal, depth: usize, folded: &BTreeSet<String>) {
    if folded.contains(&agent.address) {
        return;
    }
    let children = kids(model, &agent.address);
    for (i, kid) in children.iter().enumerate() {
        lines.push(Line::Agent {
            address: kid.address.clone(),
            depth,
            last: i + 1 == children.len(),
            pinned: kid.pinned(),
        });
        push_tree(lines, model, kid, depth + 1, folded);
    }
}

/// An agent and the space it is in.
type Placed<'a> = (&'a Terminal, &'a Space);

/// The list for the window's state: the sort, the folded groups and agents.
pub fn build(model: &Model, ws: &Workspace, sort: Sort, folded: &BTreeSet<String>) -> List {
    let top = top_level(model, ws);
    // A sub-agent drawn in a parent's tree gets no row of its own, unless pinned.
    let nested: BTreeSet<String> =
        top.iter().flat_map(|(t, _)| model.children(&t.address).into_iter().map(|(k, _)| k.address.clone())).collect();
    let mut base: Vec<Placed> =
        top.into_iter().filter(|(t, _)| t.pinned() || !nested.contains(&t.address)).collect();
    base.sort_by_key(|(t, _)| {
        (!t.pinned(), std::cmp::Reverse(urgency(model, t)), std::cmp::Reverse(t.status_ms.max(t.created_ms)))
    });
    let order: Vec<String> = base.iter().map(|(t, _)| t.address.clone()).collect();
    let (pinned, rest): (Vec<Placed>, Vec<Placed>) =
        base.into_iter().partition(|(t, _)| t.pinned());

    let mut lines = Vec::new();
    let group = |lines: &mut Vec<Line>, key: String, label: String, status: Option<&'static str>, members: &[Placed]| {
        if members.is_empty() {
            return;
        }
        let is_folded = folded.contains(&key);
        lines.push(Line::Header { key: key.clone(), label, count: members.len(), status, folded: is_folded });
        if is_folded {
            return;
        }
        for (t, _) in members {
            lines.push(Line::Agent { address: t.address.clone(), depth: 0, last: false, pinned: t.pinned() });
            push_tree(lines, model, t, 1, folded);
        }
    };

    group(&mut lines, "pinned".into(), "Pinned".into(), None, &pinned);
    match sort {
        Sort::Priority => {
            // Buckets 4..1; a rank of 0 (no word) falls into idle, as the app does.
            let mut sections: [Vec<Placed>; 5] = Default::default();
            for (t, space) in &rest {
                let rank = urgency(model, t).clamp(1, 4) as usize;
                sections[rank].push((*t, *space));
            }
            for rank in (1..=4).rev() {
                group(
                    &mut lines,
                    format!("sec-{rank}"),
                    section(rank as u8).to_string(),
                    section_status(rank as u8),
                    &sections[rank],
                );
            }
        }
        Sort::Grouped => {
            for space in &ws.spaces {
                let members: Vec<Placed> = rest.iter().copied().filter(|(_, s)| s.id == space.id).collect();
                let status = members.iter().map(|(t, _)| urgency(model, t)).max().and_then(section_status);
                group(&mut lines, format!("sp-{}", space.id), space.label(), status, &members);
            }
        }
    }
    List { lines, order }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Pane;
    use crate::workspace::Tab;

    fn agent(address: &str, state: &str) -> Terminal {
        Terminal {
            address: address.into(),
            state: state.into(),
            live: true,
            agent: "claude".into(),
            turn: 1,
            ..Terminal::default()
        }
    }

    /// A workspace with one space per list of addresses; each in its own tab.
    fn ws(spaces: &[(&str, &[&str])]) -> Workspace {
        let mut ws = Workspace::default();
        for (id, addresses) in spaces {
            let mut tabs = Vec::new();
            for (i, address) in addresses.iter().enumerate() {
                let pane = Pane {
                    id: format!("{id}p{i}"),
                    terminal: (*address).into(),
                    size: Default::default(),
                    name: String::new(),
                };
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

    fn labels(list: &List) -> Vec<String> {
        list.lines
            .iter()
            .map(|l| match l {
                Line::Header { label, .. } => format!("[{label}]"),
                Line::Agent { address, .. } => address.clone(),
            })
            .collect()
    }

    #[test]
    fn priority_puts_needs_you_before_done_before_working_before_idle() {
        let m = model(&[agent("t1", "idle"), agent("t2", "working"), agent("t3", "done"), agent("t4", "blocked")]);
        let list = build(&m, &ws(&[("sp1", &["t1", "t2", "t3", "t4"])]), Sort::Priority, &BTreeSet::new());
        assert_eq!(labels(&list), ["[Needs you]", "t4", "[Done]", "t3", "[Working]", "t2", "[Idle]", "t1"]);
        assert_eq!(list.order, ["t4", "t3", "t2", "t1"], "navigation follows the sections");
    }

    #[test]
    fn a_pinned_agent_is_its_own_group_and_leaves_its_section() {
        let mut pinned = agent("t2", "working");
        pinned.labels.insert("herdr.pinned".into(), "1".into());
        let m = model(&[agent("t1", "blocked"), pinned]);
        let list = build(&m, &ws(&[("sp1", &["t1", "t2"])]), Sort::Priority, &BTreeSet::new());
        assert_eq!(labels(&list), ["[Pinned]", "t2", "[Needs you]", "t1"]);
        assert_eq!(list.order, ["t2", "t1"], "pinned first in navigation too");
    }

    #[test]
    fn grouped_gives_each_space_a_header() {
        let m = model(&[agent("t1", "working"), agent("t2", "blocked"), agent("t3", "idle")]);
        let list = build(&m, &ws(&[("sp1", &["t1"]), ("sp2", &["t2", "t3"])]), Sort::Grouped, &BTreeSet::new());
        assert_eq!(labels(&list), ["[sp1]", "t1", "[sp2]", "t2", "t3"]);
    }

    #[test]
    fn a_parent_takes_its_most_urgent_sub_agents_place() {
        // The parent is working, but its child is blocked: the parent sits in
        // "Needs you", with the child under it.
        let mut kid = agent("t2", "blocked");
        kid.parent = Some("t1".into());
        let m = model(&[agent("t1", "working"), kid]);
        let list = build(&m, &ws(&[("sp1", &["t1"])]), Sort::Priority, &BTreeSet::new());
        assert_eq!(labels(&list), ["[Needs you]", "t1", "t2"]);
        let Line::Agent { depth, .. } = list.lines[2] else { panic!("the child's row") };
        assert_eq!(depth, 1, "the child is indented under its parent");
    }

    #[test]
    fn folding_a_parent_hides_its_tree() {
        let mut kid = agent("t2", "working");
        kid.parent = Some("t1".into());
        let m = model(&[agent("t1", "working"), kid]);
        let folded: BTreeSet<String> = ["t1".to_string()].into();
        let list = build(&m, &ws(&[("sp1", &["t1"])]), Sort::Priority, &folded);
        assert_eq!(labels(&list), ["[Working]", "t1"], "the child is folded away");
        assert_eq!(list.order, ["t1"], "but it stays in the navigation order");
    }

    #[test]
    fn folding_a_section_hides_its_agents() {
        let m = model(&[agent("t1", "working"), agent("t2", "blocked")]);
        let folded: BTreeSet<String> = ["sec-4".to_string()].into();
        let list = build(&m, &ws(&[("sp1", &["t1", "t2"])]), Sort::Priority, &folded);
        assert_eq!(labels(&list), ["[Needs you]", "[Working]", "t1"]);
        let Line::Header { folded, count, .. } = &list.lines[0] else { panic!("a header") };
        assert!(folded);
        assert_eq!(*count, 1);
    }

    #[test]
    fn a_sub_agent_is_never_done_and_its_error_needs_you() {
        let mut done = agent("t2", "done");
        done.parent = Some("t1".into());
        let mut error = agent("t3", "error");
        error.parent = Some("t1".into());
        let m = model(&[agent("t1", "idle"), done, error]);
        let list = build(&m, &ws(&[("sp1", &["t1"])]), Sort::Priority, &BTreeSet::new());
        // The parent sits in "Needs you" because the erroring child does.
        assert_eq!(labels(&list), ["[Needs you]", "t1", "t2", "t3"]);
    }

    #[test]
    fn a_kept_sub_agent_shows_once_under_its_parent_unless_pinned() {
        let mut kid = agent("t2", "working");
        kid.parent = Some("t1".into());
        // The child has a pane of its own, so it is a top-level agent too.
        let m = model(&[agent("t1", "working"), kid.clone()]);
        let list = build(&m, &ws(&[("sp1", &["t1", "t2"])]), Sort::Priority, &BTreeSet::new());
        assert_eq!(labels(&list), ["[Working]", "t1", "t2"], "one row, under its parent");
        // Pinned, it gets a row of its own as well.
        let mut pinned = kid;
        pinned.labels.insert("herdr.pinned".into(), "1".into());
        let m = model(&[agent("t1", "working"), pinned]);
        let list = build(&m, &ws(&[("sp1", &["t1", "t2"])]), Sort::Priority, &BTreeSet::new());
        assert_eq!(labels(&list), ["[Pinned]", "t2", "[Working]", "t1", "t2"]);
    }

    #[test]
    fn a_shell_is_not_listed() {
        let mut shell = agent("t1", "");
        shell.agent.clear();
        let m = model(&[shell]);
        let list = build(&m, &ws(&[("sp1", &["t1"])]), Sort::Priority, &BTreeSet::new());
        assert!(list.lines.is_empty());
        assert!(list.order.is_empty());
    }

    #[test]
    fn the_sort_cycles_and_round_trips_through_settings() {
        assert_eq!(Sort::Priority.next(), Sort::Grouped);
        assert_eq!(Sort::Grouped.next(), Sort::Priority);
        for sort in [Sort::Priority, Sort::Grouped] {
            assert_eq!(Sort::from_id(sort.id()), Some(sort));
            assert!(!sort.name().is_empty());
        }
        assert_eq!(Sort::from_id("nonsense"), None);
    }
}
