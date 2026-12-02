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

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::model::{Model, Terminal};
use crate::workspace::{Space, Workspace};

/// Idle agents active within this window appear under `Recently` before aging
/// out into `Idle`.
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
        /// Display name shown in the Agents panel: pane name, tab name, else terminal label.
        label: String,
        /// How deep in its parent's tree (0: a top-level agent).
        depth: usize,
        /// The last of its siblings: the tree draws └ rather than ├.
        last: bool,
        pinned: bool,
        /// True when this top-level row is shown in `Recently` and can be dismissed to `Idle`.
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
    /// Earliest ms-since-epoch at which a `Recently` entry expires into `Idle`.
    pub next_recent_expiry_ms: Option<u64>,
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

/// A terminal's placement in the workspace: its space and any explicit pane/tab name.
type Place<'a> = (&'a Space, Option<&'a str>);

/// Pushes an agent's tree under its row, unless it is folded away.
#[allow(clippy::too_many_arguments)]
fn push_tree<'a>(
    lines: &mut Vec<Line>,
    children: &ChildrenMap<'a>,
    stats: &HashMap<&'a str, (usize, u8)>,
    place_of: &HashMap<&'a str, Place<'a>>,
    agent: &'a Terminal,
    depth: usize,
    folded: &BTreeSet<String>,
) {
    if folded.contains(&agent.address) {
        return;
    }
    let Some(kids) = children.get(agent.address.as_str()) else { return };
    for (i, kid) in kids.iter().enumerate() {
        let (descendants, descendant_priority) = stats.get(kid.address.as_str()).copied().unwrap_or((0, 0));
        let place = place_of.get(kid.address.as_str()).copied();
        let label = row_label(kid, place.and_then(|(_, name)| name)).to_string();
        lines.push(Line::Agent {
            address: kid.address.clone(),
            label,
            depth,
            last: i + 1 == kids.len(),
            pinned: kid.pinned(),
            recent: false,
            descendants,
            descendant_priority,
            space_label: place.map(|(s, _)| s.label()),
        });
        push_tree(lines, children, stats, place_of, kid, depth + 1, folded);
    }
}

/// An agent and the space it is in.
type Placed<'a> = (&'a Terminal, Option<&'a Space>);

/// What an agent row is called: an explicit pane or tab name, else the
/// terminal's name, its live title, or its address.
fn row_label<'a>(t: &'a Terminal, explicit: Option<&'a str>) -> &'a str {
    if let Some(name) = explicit {
        return name;
    }
    if !t.name.is_empty() {
        return &t.name;
    }
    t.live_title().unwrap_or(&t.address)
}

/// Most recent activity timestamp for an agent: its latest status or creation time.
pub(crate) fn activity_ms(t: &Terminal) -> u64 {
    t.status_ms.max(t.created_ms)
}

/// The list for the window's state: the sort, the folded groups, the agents
/// whose sub-agent trees are folded away, idle agents manually dismissed from
/// `Recently`, and the clock used to split recent (last 2 hours) idle agents
/// into `Recently`.
pub fn build(
    model: &Model,
    ws: &Workspace,
    sort: Sort,
    folded: &BTreeSet<String>,
    folded_agents: &BTreeSet<String>,
    dismissed_recent: &BTreeMap<String, u64>,
    now_ms: u64,
) -> List {
    // O(S) map of terminal address -> (space, pane/tab name), with zero String allocations.
    let mut place_of: HashMap<&str, Place> = HashMap::new();
    for space in &ws.spaces {
        for tab in &space.tabs {
            tab.root.for_each_pane(&mut |pane| {
                if !pane.terminal.is_empty() {
                    let name = (!pane.name.is_empty())
                        .then_some(pane.name.as_str())
                        .or_else(|| (!tab.name.is_empty()).then_some(tab.name.as_str()));
                    place_of.entry(pane.terminal.as_str()).or_insert((space, name));
                }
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
            top.push((t, place_of.get(t.address.as_str()).map(|&(s, _)| s)));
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
    let mut order: Vec<String> = base.iter().map(|(t, _)| t.address.clone()).collect();
    let (pinned, rest): (Vec<Placed>, Vec<Placed>) = base.into_iter().partition(|(t, _)| t.pinned());

    let mut lines = Vec::new();
    let group = |lines: &mut Vec<Line>,
                 key: String,
                 label: String,
                 status: Option<&'static str>,
                 members: &[Placed]| {
        if members.is_empty() {
            return;
        }
        let is_folded = folded.contains(&key);
        lines.push(Line::Header { key: key.clone(), label, count: members.len(), status, folded: is_folded });
        if is_folded {
            return;
        }
        let is_recent = key == "sec-recent";
        for &(t, space) in members {
            let (descendants, descendant_priority) = stats.get(t.address.as_str()).copied().unwrap_or((0, 0));
            let label = row_label(t, place_of.get(t.address.as_str()).and_then(|&(_, name)| name)).to_string();
            lines.push(Line::Agent {
                address: t.address.clone(),
                label,
                depth: 0,
                last: false,
                pinned: t.pinned(),
                recent: is_recent,
                descendants,
                descendant_priority,
                space_label: space.map(Space::label),
            });
            push_tree(lines, &children, &stats, &place_of, t, 1, folded_agents);
        }
    };

    let mut next_recent_expiry_ms = None;
    group(&mut lines, "pinned".into(), "Pinned".into(), None, &pinned);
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
                    &sections[rank],
                );
            }
            // Idle agents active within the last 2 hours live under `Recently`
            // (already ordered newest-first by activity time); once past 2 hours
            // or manually dismissed, they move to `Idle`.
            let (recent, idle): (Vec<Placed>, Vec<Placed>) = sections[1].iter().copied().partition(|(t, _)| {
                let at = activity_ms(t);
                let dismissed = dismissed_recent.get(&t.address).is_some_and(|&until| at <= until);
                at > 0 && !dismissed && now_ms.saturating_sub(at) <= RECENT_WINDOW_MS
            });
            next_recent_expiry_ms = recent
                .iter()
                .map(|(t, _)| activity_ms(t).saturating_add(RECENT_WINDOW_MS).saturating_add(1))
                .min();
            group(&mut lines, "sec-recent".into(), "Recently".into(), Some("recent"), &recent);
            group(&mut lines, "sec-1".into(), section(1).to_string(), section_status(1), &idle);

            // Keep navigation order aligned with the top-to-bottom priority sections.
            order.clear();
            order.extend(pinned.iter().map(|(t, _)| t.address.clone()));
            for rank in (2..=4).rev() {
                order.extend(sections[rank].iter().map(|(t, _)| t.address.clone()));
            }
            order.extend(recent.iter().map(|(t, _)| t.address.clone()));
            order.extend(idle.iter().map(|(t, _)| t.address.clone()));
        }
        Sort::Grouped => {
            // Agents with no space go under one group of their own, after the
            // spaces, so a pane closed by hand still shows somewhere.
            for space in &ws.spaces {
                let members: Vec<Placed> =
                    rest.iter().copied().filter(|(_, s)| s.is_some_and(|s| s.id == space.id)).collect();
                let status = members.iter().map(|(t, _)| urgency_of(t)).max().and_then(section_status);
                group(&mut lines, format!("sp-{}", space.id), space.label(), status, &members);
            }
            let loose: Vec<Placed> = rest.iter().copied().filter(|(_, s)| s.is_none()).collect();
            let status = loose.iter().map(|(t, _)| urgency_of(t)).max().and_then(section_status);
            group(&mut lines, "sp-none".into(), "No space".into(), status, &loose);
        }
    }
    List { lines, order, next_recent_expiry_ms }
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
        build(m, w, sort, &BTreeSet::new(), &BTreeSet::new(), &BTreeMap::new(), 0)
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
    fn recently_holds_two_hour_idle_agents_exclusively_and_moves_expired_ones_to_idle() {
        let now = 10 * 60 * 60 * 1000;
        let mut done = agent("t-done", "done");
        done.status_ms = now - 30_000;
        let mut working = agent("t-work", "working");
        working.status_ms = now - 60_000;
        let mut fresher = agent("t-fresh", "idle");
        fresher.status_ms = now - 5 * 60 * 1000; // 5m ago
        let mut recent_active = agent("t-rec", "idle");
        recent_active.status_ms = now - 30 * 60 * 1000; // 30m ago
        let mut exact_edge = agent("t-edge", "idle");
        exact_edge.status_ms = now - RECENT_WINDOW_MS; // exactly 2h ago
        let mut old_idle = agent("t-old", "idle");
        old_idle.status_ms = now - RECENT_WINDOW_MS - 1; // just past 2h
        let mut pinned = agent("t-pin", "idle");
        pinned.status_ms = now - 60_000;
        pinned.labels.insert("herdr.pinned".into(), "1".into());

        let m = model(&[done, working, fresher, recent_active, exact_edge, old_idle, pinned]);
        let w = ws(&[("sp1", &["t-done", "t-work", "t-fresh", "t-rec", "t-edge", "t-old", "t-pin"])]);

        let list = build(&m, &w, Sort::Priority, &BTreeSet::new(), &BTreeSet::new(), &BTreeMap::new(), now);

        let headers: Vec<&str> = list
            .lines
            .iter()
            .filter_map(|l| match l {
                Line::Header { label, .. } => Some(label.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(headers, ["Pinned", "Done", "Working", "Recently", "Idle"]);

        let section_rows = |list: &List, header_key: &str| -> Vec<String> {
            let Some(start) = list.lines.iter().position(|l| matches!(l, Line::Header { key, .. } if key == header_key))
            else {
                return Vec::new();
            };
            list.lines[start + 1..]
                .iter()
                .take_while(|l| !matches!(l, Line::Header { .. }))
                .filter_map(|l| match l {
                    Line::Agent { address, .. } => Some(address.clone()),
                    _ => None,
                })
                .collect()
        };

        // Recently contains the 3 idle agents within 2h, ordered by activity time; none appear in Idle.
        assert_eq!(section_rows(&list, "sec-recent"), ["t-fresh", "t-rec", "t-edge"]);
        assert_eq!(section_rows(&list, "sec-1"), ["t-old"]);
        // Top-to-bottom navigation order matches the sections with no duplicates.
        assert_eq!(list.order, ["t-pin", "t-done", "t-work", "t-fresh", "t-rec", "t-edge", "t-old"]);
        // Next expiry points to the exact millisecond t-edge ages out of Recently.
        assert_eq!(list.next_recent_expiry_ms, Some(now + 1));

        // 1ms later, t-edge expires and automatically moves from Recently into Idle.
        let later = build(&m, &w, Sort::Priority, &BTreeSet::new(), &BTreeSet::new(), &BTreeMap::new(), now + 1);
        assert_eq!(section_rows(&later, "sec-recent"), ["t-fresh", "t-rec"]);
        assert_eq!(section_rows(&later, "sec-1"), ["t-edge", "t-old"]);
        assert_eq!(later.next_recent_expiry_ms, Some((now - 30 * 60 * 1000) + RECENT_WINDOW_MS + 1));

        // Dismissing t-fresh moves it from Recently to Idle until it has newer activity.
        let mut dismissed = BTreeMap::new();
        dismissed.insert("t-fresh".into(), activity_ms(&m.terminals["t-fresh"]));
        let after_dismiss = build(&m, &w, Sort::Priority, &BTreeSet::new(), &BTreeSet::new(), &dismissed, now + 1);
        assert_eq!(section_rows(&after_dismiss, "sec-recent"), ["t-rec"]);
        assert_eq!(section_rows(&after_dismiss, "sec-1"), ["t-fresh", "t-edge", "t-old"]);
        assert!(after_dismiss.lines.iter().any(|l| matches!(l, Line::Agent { address, recent: true, .. } if address == "t-rec")));
        assert!(after_dismiss.lines.iter().any(|l| matches!(l, Line::Agent { address, recent: false, .. } if address == "t-fresh")));

        // Newer activity on t-fresh brings it back into Recently.
        let mut m_updated = m.clone();
        m_updated.terminals.get_mut("t-fresh").unwrap().status_ms = now + 2;
        let restored = build(&m_updated, &w, Sort::Priority, &BTreeSet::new(), &BTreeSet::new(), &dismissed, now + 2);
        assert_eq!(section_rows(&restored, "sec-recent"), ["t-fresh", "t-rec"]);
        assert_eq!(section_rows(&restored, "sec-1"), ["t-edge", "t-old"]);
    }

    #[test]
    fn agent_row_label_follows_tab_name_and_pane_name() {
        let m = model(&[agent("t1", "working"), agent("t2", "working")]);
        let mut w = ws(&[("sp1", &["t1", "t2"])]);

        // Unnamed tab falls back to terminal label ("t1").
        let list = build_list(&m, &w, Sort::Priority);
        let label_of = |list: &List, addr: &str| -> String {
            list.lines
                .iter()
                .find_map(|l| match l {
                    Line::Agent { address, label, .. } if address == addr => Some(label.clone()),
                    _ => None,
                })
                .unwrap()
        };
        assert_eq!(label_of(&list, "t1"), "t1");

        // Renaming the tab updates the agent's label in the Agents panel.
        w.tab_mut("sp1t0").unwrap().name = "简历优化".into();
        let renamed = build_list(&m, &w, Sort::Priority);
        assert_eq!(label_of(&renamed, "t1"), "简历优化");
        assert_eq!(label_of(&renamed, "t2"), "t2");

        // An explicit pane name takes precedence over tab name.
        w.tab_mut("sp1t0").unwrap().root.get_pane_mut("sp1p0").unwrap().name = "pane-custom".into();
        let pane_named = build_list(&m, &w, Sort::Priority);
        assert_eq!(label_of(&pane_named, "t1"), "pane-custom");

        // Clearing both falls back to terminal label again.
        w.tab_mut("sp1t0").unwrap().root.get_pane_mut("sp1p0").unwrap().name.clear();
        w.tab_mut("sp1t0").unwrap().name.clear();
        let cleared = build_list(&m, &w, Sort::Priority);
        assert_eq!(label_of(&cleared, "t1"), "t1");
    }

    #[test]
    fn an_unnamed_agent_row_follows_its_live_title() {
        let mut titled = agent("t1", "working");
        titled.title = "Reply to greeting".into();
        let m = model(&[titled]);
        let mut w = ws(&[("sp1", &["t1"])]);
        let label_of = |list: &List, addr: &str| -> String {
            list.lines
                .iter()
                .find_map(|l| match l {
                    Line::Agent { address, label, .. } if address == addr => Some(label.clone()),
                    _ => None,
                })
                .unwrap()
        };
        let list = build_list(&m, &w, Sort::Priority);
        assert_eq!(label_of(&list, "t1"), "Reply to greeting");

        // A name the person gave the tab still wins over the live title.
        w.tab_mut("sp1t0").unwrap().name = "api".into();
        let named = build_list(&m, &w, Sort::Priority);
        assert_eq!(label_of(&named, "t1"), "api");
    }
}
