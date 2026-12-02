//! The agents list: every live agent, grouped the way the app's `agents` mod
//! groups them. Pure data, so the ordering, the sections and the sub-agent
//! trees test without a window.
//!
//! The app's rules, kept here: pinned agents first; then either sections by
//! what the agent needs (blocked > done > working > idle) or one group per
//! space; a parent takes its most urgent sub-agent's place; a sub-agent is
//! never "done"; a kept sub-agent (one with a pane) shows once, in its
//! parent's tree, unless it is pinned.
//!
//! The list is every live agent the core knows, not only those with a pane in
//! a space: an agent whose pane was closed still reports, and the app's panel
//! still lists it.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::model::{Model, Terminal};
use crate::workspace::{Space, Workspace};

/// Idle agents active or viewed within this window also appear under `Recently`.
pub const RECENT_WINDOW_MS: u64 = 2 * 60 * 60 * 1000;

/// How the list groups its rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Sort {
    /// Sections by what the agent needs: Needs you, Done, Working, Recently, Idle.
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
        /// True when this row is the duplicate entry under `Recently`.
        recent: bool,
        /// Number of live descendants under this agent (precomputed for fold badge).
        descendants: usize,
        /// Highest urgency rank among live descendants (for folded badge tint).
        descendant_priority: u8,
        /// The label of the space holding this agent, if any.
        space_label: Option<String>,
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

/// Precomputed parent -> live children index (already in sorted address order
/// because `model.terminals` is a `BTreeMap`).
type ChildrenMap<'a> = HashMap<&'a str, Vec<&'a Terminal>>;

/// Recursively computes `(descendant_count, max_kid_priority)` for `addr`,
/// marking every descendant in `nested` and caching results in `stats`.
fn compute_descendants<'a>(
    addr: &'a str,
    children: &ChildrenMap<'a>,
    nested: &mut HashSet<&'a str>,
    stats: &mut HashMap<&'a str, (usize, u8)>,
    visiting: &mut HashSet<&'a str>,
) -> (usize, u8) {
    if let Some(&cached) = stats.get(addr) {
        return cached;
    }
    if !visiting.insert(addr) {
        return (0, 0);
    }
    let mut count = 0usize;
    let mut max_prio = 0u8;
    if let Some(kids) = children.get(addr) {
        for kid in kids {
            nested.insert(kid.address.as_str());
            let (sub_count, sub_prio) = compute_descendants(&kid.address, children, nested, stats, visiting);
            count += 1 + sub_count;
            max_prio = max_prio.max(kid.kid_priority()).max(sub_prio);
        }
    }
    visiting.remove(addr);
    stats.insert(addr, (count, max_prio));
    (count, max_prio)
}

/// Pushes an agent's tree under its row, unless it is folded away.
#[allow(clippy::too_many_arguments)]
fn push_tree<'a>(
    lines: &mut Vec<Line>,
    children: &ChildrenMap<'a>,
    stats: &HashMap<&'a str, (usize, u8)>,
    space_of: &HashMap<&'a str, &'a Space>,
    agent: &'a Terminal,
    depth: usize,
    recent: bool,
    folded: &BTreeSet<String>,
) {
    if folded.contains(&agent.address) {
        return;
    }
    let Some(kids) = children.get(agent.address.as_str()) else { return };
    for (i, kid) in kids.iter().enumerate() {
        let (descendants, descendant_priority) = stats.get(kid.address.as_str()).copied().unwrap_or((0, 0));
        lines.push(Line::Agent {
            address: kid.address.clone(),
            depth,
            last: i + 1 == kids.len(),
            pinned: kid.pinned(),
            recent,
            descendants,
            descendant_priority,
            space_label: space_of.get(kid.address.as_str()).map(|s| s.label()),
        });
        push_tree(lines, children, stats, space_of, kid, depth + 1, recent, folded);
    }
}

/// An agent and the space it is in.
type Placed<'a> = (&'a Terminal, Option<&'a Space>);

/// Most recent timestamp for an agent: its latest status/creation time or when
/// it was last viewed in this window.
fn recency_ms(t: &Terminal, viewed_ms: &HashMap<String, u64>) -> u64 {
    let base = t.status_ms.max(t.created_ms);
    let viewed = viewed_ms.get(&t.address).copied().unwrap_or(0);
    base.max(viewed)
}

/// The list for the window's state: the sort, the folded groups, the agents
/// whose sub-agent trees are folded away, and the clock / view timestamps used
/// to populate the `Recently` (last 2 hours) section.
pub fn build(
    model: &Model,
    ws: &Workspace,
    sort: Sort,
    folded: &BTreeSet<String>,
    folded_agents: &BTreeSet<String>,
    now_ms: u64,
    viewed_ms: &HashMap<String, u64>,
) -> List {
    // O(S) map of terminal address -> space, with zero String allocations.
    let mut space_of: HashMap<&str, &Space> = HashMap::new();
    for space in &ws.spaces {
        for tab in &space.tabs {
            tab.root.for_each_terminal(&mut |addr| {
                space_of.entry(addr).or_insert(space);
            });
        }
    }

    // Single O(N) pass over `model.terminals` (already sorted by address):
    // collect live agents and build parent -> children adjacency list.
    let mut children: ChildrenMap = HashMap::new();
    let mut top: Vec<Placed> = Vec::new();
    for t in model.terminals.values() {
        if !t.live {
            continue;
        }
        if let Some(parent) = t.parent.as_deref() {
            children.entry(parent).or_default().push(t);
        }
        if t.is_agent() {
            top.push((t, space_of.get(t.address.as_str()).copied()));
        }
    }

    // Precompute descendants & max urgency once in O(N).
    let mut nested: HashSet<&str> = HashSet::new();
    let mut stats: HashMap<&str, (usize, u8)> = HashMap::with_capacity(top.len());
    let mut visiting: HashSet<&str> = HashSet::new();
    for &(t, _) in &top {
        compute_descendants(&t.address, &children, &mut nested, &mut stats, &mut visiting);
    }
    let urgency_of = |t: &Terminal| -> u8 {
        let kid_prio = stats.get(t.address.as_str()).map_or(0, |&(_, p)| p);
        t.priority().max(kid_prio)
    };

    // A sub-agent drawn in a parent's tree gets no row of its own, unless pinned.
    let mut base: Vec<Placed> =
        top.into_iter().filter(|(t, _)| t.pinned() || !nested.contains(t.address.as_str())).collect();
    base.sort_by_key(|(t, _)| {
        (!t.pinned(), std::cmp::Reverse(urgency_of(t)), std::cmp::Reverse(t.status_ms.max(t.created_ms)))
    });
    let order: Vec<String> = base.iter().map(|(t, _)| t.address.clone()).collect();
    let (pinned, rest): (Vec<Placed>, Vec<Placed>) = base.into_iter().partition(|(t, _)| t.pinned());

    let mut lines = Vec::new();
    let group = |lines: &mut Vec<Line>,
                 key: String,
                 label: String,
                 status: Option<&'static str>,
                 recent: bool,
                 members: &[Placed]| {
        if members.is_empty() {
            return;
        }
        let is_folded = folded.contains(&key);
        lines.push(Line::Header { key: key.clone(), label, count: members.len(), status, folded: is_folded });
        if is_folded {
            return;
        }
        for &(t, space) in members {
            let (descendants, descendant_priority) = stats.get(t.address.as_str()).copied().unwrap_or((0, 0));
            lines.push(Line::Agent {
                address: t.address.clone(),
                depth: 0,
                last: false,
                pinned: t.pinned(),
                recent,
                descendants,
                descendant_priority,
                space_label: space.map(Space::label),
            });
            push_tree(lines, &children, &stats, &space_of, t, 1, recent, folded_agents);
        }
    };

    group(&mut lines, "pinned".into(), "Pinned".into(), None, false, &pinned);
    match sort {
        Sort::Priority => {
            // Buckets 4..1; a rank of 0 (no word) falls into idle, as the app does.
            let mut sections: [Vec<Placed>; 5] = Default::default();
            for &(t, space) in &rest {
                let rank = urgency_of(t).clamp(1, 4) as usize;
                sections[rank].push((t, space));
            }
            for rank in (2..=4).rev() {
                group(
                    &mut lines,
                    format!("sec-{rank}"),
                    section(rank as u8).to_string(),
                    section_status(rank as u8),
                    false,
                    &sections[rank],
                );
            }
            // Idle agents active or viewed within the last 2 hours also appear
            // under `Recently` (newest first) while staying in `Idle`.
            let mut recent: Vec<Placed> = sections[1]
                .iter()
                .copied()
                .filter(|(t, _)| {
                    let at = recency_ms(t, viewed_ms);
                    at > 0 && now_ms.saturating_sub(at) <= RECENT_WINDOW_MS
                })
                .collect();
            recent.sort_by_key(|(t, _)| std::cmp::Reverse(recency_ms(t, viewed_ms)));
            group(&mut lines, "sec-recent".into(), "Recently".into(), Some("recent"), true, &recent);
            group(&mut lines, "sec-1".into(), section(1).to_string(), section_status(1), false, &sections[1]);
        }
        Sort::Grouped => {
            // Agents with no space go under one group of their own, after the
            // spaces, so a pane closed by hand still shows somewhere.
            for space in &ws.spaces {
                let members: Vec<Placed> =
                    rest.iter().copied().filter(|(_, s)| s.is_some_and(|s| s.id == space.id)).collect();
                let status = members.iter().map(|(t, _)| urgency_of(t)).max().and_then(section_status);
                group(&mut lines, format!("sp-{}", space.id), space.label(), status, false, &members);
            }
            let loose: Vec<Placed> = rest.iter().copied().filter(|(_, s)| s.is_none()).collect();
            let status = loose.iter().map(|(t, _)| urgency_of(t)).max().and_then(section_status);
            group(&mut lines, "sp-none".into(), "No space".into(), status, false, &loose);
        }
    }
    List { lines, order }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Pane;
    use crate::workspace::{Space, Tab};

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

    fn build_list(m: &Model, w: &Workspace, sort: Sort) -> List {
        build(m, w, sort, &BTreeSet::new(), &BTreeSet::new(), 0, &HashMap::new())
    }

    #[test]
    fn needs_you_comes_before_done_working_and_idle() {
        let m = model(&[agent("t1", "idle"), agent("t2", "working"), agent("t3", "done"), agent("t4", "blocked")]);
        assert_eq!(build_list(&m, &ws(&[("sp1", &["t1", "t2", "t3", "t4"])]), Sort::Priority).order, ["t4", "t3", "t2", "t1"]);
    }

    #[test]
    fn a_pinned_agent_comes_first_and_keeps_its_own_place() {
        let mut pinned = agent("t1", "idle");
        pinned.labels.insert("herdr.pinned".into(), "1".into());
        let m = model(&[pinned, agent("t2", "blocked")]);
        let list = build_list(&m, &ws(&[("sp1", &["t1", "t2"])]), Sort::Priority);
        assert_eq!(list.order, ["t1", "t2"]);
    }

    #[test]
    fn a_parent_takes_its_most_urgent_sub_agents_place() {
        let mut parent = agent("t1", "idle");
        parent.parent = None;
        let mut kid = agent("t2", "blocked");
        kid.parent = Some("t1".into());
        let m = model(&[parent, kid, agent("t3", "working")]);
        let list = build_list(&m, &ws(&[("sp1", &["t1", "t3"])]), Sort::Priority);
        assert_eq!(list.order, ["t1", "t3"]);
    }

    #[test]
    fn a_kept_sub_agent_shows_once_under_its_parent_unless_pinned() {
        let parent = agent("t1", "idle");
        let mut kept = agent("t2", "working");
        kept.parent = Some("t1".into());
        let m = model(&[parent, kept.clone()]);
        let list = build_list(&m, &ws(&[("sp1", &["t1", "t2"])]), Sort::Priority);
        assert_eq!(list.order, ["t1"], "under its parent");
        let mut pinned = kept.clone();
        pinned.labels.insert("herdr.pinned".into(), "1".into());
        let m = model(&[agent("t1", "idle"), pinned]);
        let list = build_list(&m, &ws(&[("sp1", &["t1", "t2"])]), Sort::Priority);
        assert_eq!(list.order, ["t2", "t1"], "pinned, so its own place");
    }

    #[test]
    fn a_shell_is_not_listed() {
        let mut shell = agent("t1", "");
        shell.agent = "sh".into();
        let m = model(&[shell]);
        assert!(build_list(&m, &ws(&[("sp1", &["t1"])]), Sort::Priority).order.is_empty());
    }

    #[test]
    fn each_agent_is_listed_once_even_in_two_tabs() {
        let m = model(&[agent("t1", "working")]);
        let list = build_list(&m, &ws(&[("sp1", &["t1", "t1"])]), Sort::Priority);
        assert_eq!(list.order, ["t1"]);
    }

    #[test]
    fn an_agent_with_no_space_is_still_listed() {
        // The app's panel lists every agent the core reports; a pane closed by
        // hand leaves an agent with no space, and it still shows.
        let m = model(&[agent("t1", "working"), agent("t2", "done")]);
        let list = build_list(&m, &ws(&[("sp1", &["t1"])]), Sort::Priority);
        assert_eq!(list.order, ["t2", "t1"], "both, urgency first");
        // Grouped by space, the one with no space goes under its own group.
        let list = build_list(&m, &ws(&[("sp1", &["t1"])]), Sort::Grouped);
        let headers: Vec<&str> = list
            .lines
            .iter()
            .filter_map(|l| match l {
                Line::Header { label, .. } => Some(label.as_str()),
                _ => None,
            })
            .collect();
        assert!(headers.contains(&"No space"), "a group for the loose ones: {headers:?}");
        assert!(headers.contains(&"sp1"), "and the space's own: {headers:?}");
    }

    #[test]
    fn recently_duplicates_idle_agents_within_two_hours_between_working_and_idle() {
        let now = 10 * 60 * 60 * 1000;
        let mut working = agent("t-work", "working");
        working.status_ms = now - 60_000;
        let mut recent_active = agent("t-rec", "idle");
        recent_active.status_ms = now - 30 * 60 * 1000; // 30m ago
        let mut exact_edge = agent("t-edge", "idle");
        exact_edge.status_ms = now - RECENT_WINDOW_MS; // exactly 2h ago
        let mut old_viewed = agent("t-view", "idle");
        old_viewed.status_ms = now - 5 * 60 * 60 * 1000; // 5h ago, but viewed 5m ago
        let mut old_unseen = agent("t-old", "idle");
        old_unseen.status_ms = now - RECENT_WINDOW_MS - 1; // just past 2h
        let mut pinned = agent("t-pin", "idle");
        pinned.status_ms = now - 60_000;
        pinned.labels.insert("herdr.pinned".into(), "1".into());

        let m = model(&[working, recent_active, exact_edge, old_viewed, old_unseen, pinned]);
        let w = ws(&[("sp1", &["t-work", "t-rec", "t-edge", "t-view", "t-old", "t-pin"])]);
        let mut viewed = HashMap::new();
        viewed.insert("t-view".into(), now - 5 * 60 * 1000);

        let list = build(&m, &w, Sort::Priority, &BTreeSet::new(), &BTreeSet::new(), now, &viewed);

        // `order` keeps every top-level agent unique (no duplicate counting).
        assert_eq!(list.order.len(), 6);
        assert_eq!(list.order.iter().collect::<HashSet<_>>().len(), 6);

        let headers: Vec<&str> = list
            .lines
            .iter()
            .filter_map(|l| match l {
                Line::Header { label, .. } => Some(label.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(headers, ["Pinned", "Working", "Recently", "Idle"]);

        let recent_rows: Vec<&str> = list
            .lines
            .iter()
            .filter_map(|l| match l {
                Line::Agent { address, recent: true, .. } => Some(address.as_str()),
                _ => None,
            })
            .collect();
        // Ordered by most recently viewed/active first: t-view (5m), t-rec (30m), t-edge (2h).
        assert_eq!(recent_rows, ["t-view", "t-rec", "t-edge"]);

        let idle_start = list
            .lines
            .iter()
            .position(|l| matches!(l, Line::Header { key, .. } if key == "sec-1"))
            .unwrap();
        let idle_rows: Vec<&str> = list.lines[idle_start + 1..]
            .iter()
            .filter_map(|l| match l {
                Line::Agent { address, recent: false, .. } => Some(address.as_str()),
                _ => None,
            })
            .collect();
        // All 4 non-pinned idle agents remain in Idle (including the 3 shown in Recently).
        assert_eq!(idle_rows, ["t-rec", "t-edge", "t-old", "t-view"]);

        // Folding Recently hides only its rows, leaving Idle intact.
        let mut folded = BTreeSet::new();
        folded.insert("sec-recent".into());
        let folded_list = build(&m, &w, Sort::Priority, &folded, &BTreeSet::new(), now, &viewed);
        assert!(!folded_list.lines.iter().any(|l| matches!(l, Line::Agent { recent: true, .. })));
        assert_eq!(
            folded_list
                .lines
                .iter()
                .filter(|l| matches!(l, Line::Agent { address, recent: false, .. } if address == "t-rec"))
                .count(),
            1
        );
    }
}
