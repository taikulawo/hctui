//! Spaces, tabs and pane trees, and the shared document the desktop app keeps
//! in herdr-core (`doc.get` / `doc.set` under `herdr-app`). A space's tabs are
//! structure every Herdr client sees, so they live in the core, not on this
//! screen; this module is the pure half: capture, replace and edit. No IO.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::layout::{Axis, Node, Pane, Size};

/// A named piece of work in a space: its panes and how they are split.
#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    pub id: String,
    /// Empty: called by its place (1, 2, ...).
    pub name: String,
    pub root: Node,
    /// The pane with the keys.
    pub focused: Option<String>,
    /// The pane shown alone, filling the tab.
    pub zoomed: Option<String>,
    /// Put away on this screen (ms since the epoch): out of the lists, still
    /// running. Comes back when shown, or when an agent in it needs you.
    pub settled: Option<u64>,
}

impl Tab {
    pub fn new(id: &str, name: &str, pane: Pane) -> Tab {
        let focused = pane.id.clone();
        Tab { id: id.into(), name: name.into(), root: Node::Pane(pane), focused: Some(focused), zoomed: None, settled: None }
    }

    /// Every pane's terminal address, in tree order.
    pub fn addresses(&self) -> Vec<String> {
        self.root.panes().iter().map(|p| p.terminal.clone()).filter(|a| !a.is_empty()).collect()
    }

    /// What it is called: its name, else its place in the space.
    pub fn label(&self, space: &Space) -> String {
        if !self.name.is_empty() {
            return self.name.clone();
        }
        (space.tabs.iter().position(|t| t.id == self.id).unwrap_or(0) + 1).to_string()
    }
}

/// A place to work, on one machine.
#[derive(Clone, Debug, PartialEq)]
pub struct Space {
    pub id: String,
    /// Empty: called after where its first terminal is.
    pub name: String,
    pub folder: String,
    /// `hc machine ls`; None: this computer.
    pub machine: Option<String>,
    pub tabs: Vec<Tab>,
    /// The tab on screen.
    pub active: Option<String>,
}

impl Space {
    pub fn new(id: &str, name: &str, folder: &str, machine: Option<String>, tab: Tab) -> Space {
        Space { id: id.into(), name: name.into(), folder: folder.into(), machine, active: Some(tab.id.clone()), tabs: vec![tab] }
    }

    pub fn tab(&self) -> Option<&Tab> {
        let active = self.active.as_deref()?;
        self.tabs.iter().find(|t| t.id == active).or_else(|| self.tabs.first())
    }

    pub fn tab_mut(&mut self) -> Option<&mut Tab> {
        let active = self.active.clone()?;
        let at = self.tabs.iter().position(|t| t.id == active).unwrap_or(0);
        self.tabs.get_mut(at)
    }

    /// What it is called: its name, else its first terminal's folder.
    pub fn label(&self) -> String {
        if !self.name.is_empty() {
            return self.name.clone();
        }
        crate::model::folder_name(&self.folder)
    }

    pub fn pane(&self, id: &str) -> Option<&Pane> {
        self.tabs.iter().find_map(|t| t.root.get_pane(id))
    }

    pub fn pane_mut(&mut self, id: &str) -> Option<&mut Pane> {
        self.tabs.iter_mut().find_map(|t| t.root.get_pane_mut(id))
    }

    /// The tab a pane lives in.
    pub fn tab_of(&self, pane: &str) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.root.get_pane(pane).is_some())
    }

    /// The pane with the keys, on screen.
    pub fn focused_pane(&self) -> Option<&Pane> {
        let tab = self.tab()?;
        let id = tab.focused.as_deref()?;
        tab.root.get_pane(id)
    }

    /// The terminal on screen, if the pane has one.
    pub fn focused_address(&self) -> Option<&str> {
        self.focused_pane().map(|p| p.terminal.as_str()).filter(|a| !a.is_empty())
    }
}

/// Every space this screen knows, on every machine, in the app's order: this
/// computer first, then each machine by name; order inside each is shared.
#[derive(Default, Debug, Clone, PartialEq)]
pub struct Workspace {
    pub spaces: Vec<Space>,
    /// The space on screen.
    pub active: Option<String>,
}

impl Workspace {
    pub fn space(&self) -> Option<&Space> {
        let active = self.active.as_deref()?;
        self.spaces.iter().find(|s| s.id == active).or_else(|| self.spaces.first())
    }

    pub fn space_mut(&mut self) -> Option<&mut Space> {
        let active = self.active.clone()?;
        let at = self.spaces.iter().position(|s| s.id == active).unwrap_or(0);
        self.spaces.get_mut(at)
    }

    pub fn space_by_id(&self, id: &str) -> Option<&Space> {
        self.spaces.iter().find(|s| s.id == id)
    }

    pub fn space_by_id_mut(&mut self, id: &str) -> Option<&mut Space> {
        self.spaces.iter_mut().find(|s| s.id == id)
    }

    pub fn tab(&self, id: &str) -> Option<&Tab> {
        self.spaces.iter().find_map(|s| s.tabs.iter().find(|t| t.id == id))
    }

    pub fn tab_mut(&mut self, id: &str) -> Option<&mut Tab> {
        self.spaces.iter_mut().find_map(|s| s.tabs.iter_mut().find(|t| t.id == id))
    }

    /// The space a terminal is shown in, if it has a pane anywhere.
    pub fn space_of_address(&self, address: &str) -> Option<&Space> {
        self.spaces.iter().find(|s| s.tabs.iter().any(|t| t.root.has_terminal(address)))
    }

    pub fn space_of_tab(&self, tab: &str) -> Option<&Space> {
        self.spaces.iter().find(|s| s.tabs.iter().any(|t| t.id == tab))
    }

    /// The space a pane lives in.
    pub fn space_of_pane(&self, pane: &str) -> Option<&Space> {
        self.spaces.iter().find(|s| s.tabs.iter().any(|t| t.root.get_pane(pane).is_some()))
    }

    /// The pane with the keys, on screen.
    pub fn focused(&self) -> Option<&Pane> {
        self.space()?.focused_pane()
    }

    pub fn focused_address(&self) -> Option<&str> {
        self.space()?.focused_address()
    }

    /// Where each terminal is shown: its address and its pane.
    pub fn pane_of(&self, address: &str) -> Option<&Pane> {
        self.spaces.iter().flat_map(|s| s.tabs.iter()).flat_map(|t| t.root.panes()).find(|p| p.terminal == address)
    }

    /// A pane by its id, for its name.
    pub fn pane_of_id(&self, id: &str) -> Option<&Pane> {
        self.spaces.iter().flat_map(|s| s.tabs.iter()).flat_map(|t| t.root.panes()).find(|p| p.id == id)
    }

    /// Display name for a terminal from its pane or tab name, when either is set.
    pub fn terminal_name(&self, address: &str) -> Option<&str> {
        for space in &self.spaces {
            for tab in &space.tabs {
                let mut found: Option<Option<&str>> = None;
                tab.root.for_each_pane(&mut |pane| {
                    if found.is_none() && pane.terminal == address {
                        let name = (!pane.name.is_empty())
                            .then_some(pane.name.as_str())
                            .or_else(|| (!tab.name.is_empty()).then_some(tab.name.as_str()));
                        found = Some(name);
                    }
                });
                if let Some(name) = found {
                    return name;
                }
            }
        }
        None
    }

    /// Every tab, in space order.
    pub fn tabs(&self) -> impl Iterator<Item = &Tab> {
        self.spaces.iter().flat_map(|s| s.tabs.iter())
    }

    /// Every terminal on screen, in space then tab order.
    pub fn addresses(&self) -> Vec<String> {
        self.spaces.iter().flat_map(|s| s.tabs.iter()).flat_map(Tab::addresses).collect()
    }

    /// Shows the space and tab a terminal is in, and gives its pane the keys.
    pub fn focus_address(&mut self, address: &str) -> bool {
        for space in &mut self.spaces {
            for tab in &mut space.tabs {
                if let Some(pane) = tab.root.panes().into_iter().find(|p| p.terminal == address) {
                    let (space_id, tab_id, pane_id) = (space.id.clone(), tab.id.clone(), pane.id.clone());
                    let space = self.space_by_id_mut(&space_id).expect("just found");
                    space.active = Some(tab_id.clone());
                    let tab = space.tabs.iter_mut().find(|t| t.id == tab_id).expect("just found");
                    tab.focused = Some(pane_id);
                    tab.settled = None;
                    self.active = Some(space_id);
                    return true;
                }
            }
        }
        false
    }

    /// Shows a tab (bringing it back if it was put away) and its space.
    pub fn select_tab(&mut self, tab_id: &str) -> bool {
        let Some(space) = self.spaces.iter().position(|s| s.tabs.iter().any(|t| t.id == tab_id)) else {
            return false;
        };
        let space_id = self.spaces[space].id.clone();
        self.spaces[space].active = Some(tab_id.to_owned());
        if let Some(tab) = self.spaces[space].tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.settled = None;
        }
        self.active = Some(space_id);
        true
    }

    /// Puts a tab away: out of the lists, still running.
    pub fn settle(&mut self, tab_id: &str, at: u64) -> bool {
        let Some(tab) = self.tab_mut(tab_id) else { return false };
        tab.settled = Some(at);
        // The shown tab hands over to the next one still out, as the app does.
        let Some(space) = self.spaces.iter_mut().find(|s| s.tabs.iter().any(|t| t.id == tab_id)) else {
            return true;
        };
        if space.active.as_deref() != Some(tab_id) {
            return true;
        }
        let i = space.tabs.iter().position(|t| t.id == tab_id).unwrap_or(0);
        let n = space.tabs.len();
        let next = (1..n).map(|k| &space.tabs[(i + k) % n]).find(|t| t.settled.is_none());
        if let Some(next) = next {
            space.active = Some(next.id.clone());
        }
        true
    }

    pub fn unsettle(&mut self, tab_id: &str) -> bool {
        let Some(tab) = self.tab_mut(tab_id) else { return false };
        tab.settled = None;
        true
    }

    /// Keeps the spaces ordered the way the app has them: this computer
    /// first, then each machine by name. The active space follows its id.
    pub fn order_spaces(&mut self) {
        // Each machine's block, with a worktree's space just after the main
        // checkout it belongs to, as the app nests them.
        self.spaces.sort_by(|a, b| a.machine.cmp(&b.machine));
        // The main checkout a worktree's folder belongs to: its `.git` file
        // names it (a `.git` folder is a checkout's own, not a link).
        let main_of: std::collections::BTreeMap<String, String> = self
            .spaces
            .iter()
            .filter_map(|s| {
                let git = std::fs::read_to_string(std::path::Path::new(&s.folder).join(".git")).ok()?;
                crate::worktree::main_checkout_of(&git).map(|main| (s.id.clone(), main))
            })
            .collect();
        if main_of.is_empty() {
            return;
        }
        let mut out: Vec<Space> = Vec::with_capacity(self.spaces.len());
        let mut placed: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for space in self.spaces.iter() {
            if placed.contains(&space.id) {
                continue;
            }
            out.push(space.clone());
            placed.insert(space.id.clone());
            // Its worktrees, in their order.
            for other in self.spaces.iter() {
                if placed.contains(&other.id) {
                    continue;
                }
                if main_of.get(&other.id).is_some_and(|main| main == &space.folder) {
                    out.push(other.clone());
                    placed.insert(other.id.clone());
                }
            }
        }
        // A worktree whose main checkout isn't shown keeps its place.
        for space in self.spaces.iter() {
            if !placed.contains(&space.id) {
                out.push(space.clone());
            }
        }
        self.spaces = out;
    }

    /// Adds a space at the end of its machine's block.
    pub fn add_space(&mut self, space: Space) {
        self.spaces.push(space);
        self.order_spaces();
    }

    /// Removes a space and every tab in it. Returns whether the active space
    /// had to move.
    pub fn remove_space(&mut self, id: &str) -> bool {
        let Some(at) = self.spaces.iter().position(|s| s.id == id) else { return false };
        self.spaces.remove(at);
        if self.active.as_deref() == Some(id) {
            self.active = self.spaces.get(at.min(self.spaces.len().saturating_sub(1))).map(|s| s.id.clone());
            return true;
        }
        false
    }

    /// Removes a tab; the space's active tab moves if it was the one. A space
    /// with no tabs left goes too. Returns the space removed, if any.
    pub fn remove_tab(&mut self, id: &str) -> Option<String> {
        let space = self.spaces.iter_mut().find(|s| s.tabs.iter().any(|t| t.id == id))?;
        let at = space.tabs.iter().position(|t| t.id == id)?;
        space.tabs.remove(at);
        if space.tabs.is_empty() {
            let id = space.id.clone();
            self.spaces.retain(|s| s.id != id);
            if self.active.as_deref() == Some(&id) {
                self.active = self.spaces.first().map(|s| s.id.clone());
            }
            return Some(id);
        }
        if space.active.as_deref() == Some(id) {
            space.active = Some(space.tabs[at.min(space.tabs.len() - 1)].id.clone());
        }
        None
    }

    /// Removes a pane; an empty tab and then an empty space go with it. A
    /// pane that is its tab's whole tree (the root) takes the tab with it:
    /// a root has no parent to splice it out of.
    pub fn remove_pane(&mut self, pane: &str) -> bool {
        let Some(space_at) = self.spaces.iter().position(|s| s.tabs.iter().any(|t| t.root.get_pane(pane).is_some())) else {
            return false;
        };
        let space = &mut self.spaces[space_at];
        let tab_at = space.tabs.iter().position(|t| t.root.get_pane(pane).is_some()).expect("just found");
        let tab = &mut space.tabs[tab_at];
        let focused = tab.focused.as_deref() == Some(pane);
        // A lone pane is the tree's root, which `remove` cannot splice out.
        if tab.root.id() == pane {
            let tab_id = tab.id.clone();
            self.remove_tab(&tab_id);
            return true;
        }
        tab.root.remove(pane);
        if tab.root.panes().is_empty() {
            let tab_id = tab.id.clone();
            self.remove_tab(&tab_id);
        } else if focused {
            let next = tab.root.panes().first().map(|p| p.id.clone());
            tab.focused = next;
        }
        true
    }

    /// The next tab on screen, skipping put-away ones, wrapping.
    pub fn next_tab(&self, step: isize) -> Option<&Tab> {
        let space = self.space()?;
        let open: Vec<&Tab> = space.tabs.iter().filter(|t| t.settled.is_none()).collect();
        if open.is_empty() {
            return None;
        }
        let at = space.active.as_deref().and_then(|a| open.iter().position(|t| t.id == a)).unwrap_or(0);
        let n = open.len() as isize;
        Some(open[((at as isize + step).rem_euclid(n)) as usize])
    }

    /// The next space, wrapping.
    pub fn next_space(&self, step: isize) -> Option<&Space> {
        if self.spaces.is_empty() {
            return None;
        }
        let at = self.active.as_deref().and_then(|a| self.spaces.iter().position(|s| s.id == a)).unwrap_or(0);
        let n = self.spaces.len() as isize;
        Some(&self.spaces[((at as isize + step).rem_euclid(n)) as usize])
    }
}

// ---- the shared document -------------------------------------------------

/// The core's hard JSON size limit for `doc.set` (herdr-core's `api/doc.rs`).
pub const MAX_DOC_BYTES: usize = 1024 * 1024;

/// The structure every Herdr client sees, as `doc.get` gives it: one entry per
/// space, each with its tabs and their pane trees. Fields this build doesn't
/// read are kept and written back.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Document {
    #[serde(default)]
    pub spaces: Vec<DocSpace>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DocSpace {
    pub id: String,
    pub name: String,
    pub folder: String,
    pub tabs: Vec<DocTab>,
    #[serde(flatten)]
    pub rest: serde_json::Map<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DocTab {
    pub id: String,
    pub name: String,
    pub root: Value,
    #[serde(flatten)]
    pub rest: serde_json::Map<String, Value>,
}

impl Document {
    /// What a space looks like in the document: ids local to its machine, as
    /// the app writes them (every `<machine>/` prefix stripped).
    pub fn capture_space(space: &Space) -> DocSpace {
        Self::capture_space_on(space, space.machine.as_deref())
    }

    /// Captures `space` for `machine`'s document, stripping `machine/` from
    /// space, tab, node, and terminal ids so every stored id is machine-local.
    pub fn capture_space_on(space: &Space, machine: Option<&str>) -> DocSpace {
        DocSpace {
            id: local_id(&space.id, machine).into(),
            name: space.name.clone(),
            folder: space.folder.clone(),
            tabs: space
                .tabs
                .iter()
                .map(|t| DocTab {
                    id: local_id(&t.id, machine).into(),
                    name: t.name.clone(),
                    root: node_to_json_on(&t.root, machine),
                    rest: Default::default(),
                })
                .collect(),
            rest: Default::default(),
        }
    }

    /// Whether an earlier bug left repeated space or tab ids in the document
    /// (`spaces_on` drops the repeats when it reads them). Only this kind of
    /// damage is worth writing back over another screen's copy: a difference
    /// in what a screen *shows* is not corruption.
    pub fn has_duplicate_ids(&self, machine: Option<&str>) -> bool {
        let mut spaces = std::collections::HashSet::new();
        for space in &self.spaces {
            let id = local_id(&space.id, machine);
            if !id.is_empty() && !spaces.insert(id.to_owned()) {
                return true;
            }
            let mut tabs = std::collections::HashSet::new();
            for tab in &space.tabs {
                let id = local_id(&tab.id, machine);
                if !id.is_empty() && !tabs.insert(id.to_owned()) {
                    return true;
                }
            }
        }
        false
    }

    /// Captures one machine's spaces from `ws` in workspace order, stripping
    /// `<machine>/` prefixes, deduplicating by local id, dropping closed spaces,
    /// and preserving unknown `rest` fields from `previous`.
    pub fn capture(ws: &Workspace, machine: Option<&str>, previous: Option<&Document>) -> Document {
        let mut seen = std::collections::HashSet::new();
        let mut spaces = Vec::new();
        for space in ws.spaces.iter().filter(|s| s.machine.as_deref() == machine) {
            let local = local_id(&space.id, machine).to_string();
            if !seen.insert(local.clone()) {
                continue;
            }
            let mut fresh = Self::capture_space_on(space, machine);
            if let Some(prev_space) =
                previous.and_then(|d| d.spaces.iter().find(|s| local_id(&s.id, machine) == local))
            {
                fresh.rest = prev_space.rest.clone();
                for tab in &mut fresh.tabs {
                    if let Some(prev_tab) = prev_space.tabs.iter().find(|t| local_id(&t.id, machine) == tab.id) {
                        tab.rest = prev_tab.rest.clone();
                    }
                }
            }
            spaces.push(fresh);
        }
        Document { spaces }
    }

    /// Serialized JSON size in bytes, matching what `herdr-core` measures.
    pub fn json_len(&self) -> usize {
        serde_json::to_vec(self).map_or(usize::MAX, |b| b.len())
    }

    /// Clears unknown `rest` metadata across all spaces and tabs.
    pub fn strip_rest(&mut self) {
        for space in &mut self.spaces {
            space.rest.clear();
            for tab in &mut space.tabs {
                tab.rest.clear();
            }
        }
    }

    /// Ensures this document fits under `MAX_DOC_BYTES`. Drops empty spaces and
    /// foreign `rest` fields only if the serialized JSON would otherwise exceed
    /// the core's 1 MiB limit.
    pub fn fit_limit(&mut self) -> Result<(), usize> {
        if self.json_len() <= MAX_DOC_BYTES {
            return Ok(());
        }
        // Step 1: drop spaces with no live terminal references.
        self.spaces.retain(|s| s.tabs.iter().any(|t| is_terminal_bearing(&t.root)));
        if self.json_len() <= MAX_DOC_BYTES {
            return Ok(());
        }
        // Step 2: drop unknown `rest` metadata (e.g. huge foreign fields).
        self.strip_rest();
        let len = self.json_len();
        if len <= MAX_DOC_BYTES { Ok(()) } else { Err(len) }
    }

    /// One machine's spaces from the document. `machine` qualifies their ids.
    /// Deduplicates repeated space/tab ids (healing documents corrupted by
    /// earlier buggy writes that stored qualified ids in remote documents).
    pub fn spaces_on(&self, machine: Option<&str>) -> Vec<Space> {
        let mut seen_spaces = std::collections::HashSet::new();
        let mut out = Vec::new();
        for s in &self.spaces {
            let local_space = local_id(&s.id, machine);
            if !local_space.is_empty() && !seen_spaces.insert(local_space.to_owned()) {
                continue;
            }
            let mut seen_tabs = std::collections::HashSet::new();
            let mut tabs = Vec::new();
            for t in &s.tabs {
                let local_tab = local_id(&t.id, machine);
                if !local_tab.is_empty() && !seen_tabs.insert(local_tab.to_owned()) {
                    continue;
                }
                let root = node_from_json(&t.root, machine);
                let focused = root.panes().first().map(|p| p.id.clone());
                tabs.push(Tab {
                    id: qualify(local_tab, machine),
                    name: t.name.clone(),
                    root,
                    focused,
                    zoomed: None,
                    settled: None,
                });
            }
            let active = tabs.first().map(|t| t.id.clone());
            out.push(Space {
                id: qualify(local_space, machine),
                name: s.name.clone(),
                folder: s.folder.clone(),
                machine: machine.map(str::to_owned),
                tabs,
                active,
            });
        }
        out
    }

    /// Replaces this document with `after`'s spaces for `machine`, preserving
    /// unknown fields from surviving spaces/tabs and dropping removed ones.
    pub fn apply(&mut self, machine: Option<&str>, _before: &Workspace, after: &Workspace) {
        *self = Self::capture(after, machine, Some(self));
    }

    /// Every space, on every machine, as this screen's workspace. The local
    /// document holds this computer's spaces; each machine's comes from its
    /// own `doc.get`.
    pub fn workspace(&self, machines: &[(&str, Document)]) -> Workspace {
        let mut out = Workspace::default();
        out.spaces.extend(self.spaces_on(None));
        for (name, doc) in machines {
            out.spaces.extend(doc.spaces_on(Some(name)));
        }
        out.order_spaces();
        // The first space is shown until a screen's own choice says otherwise.
        out.active = out.spaces.first().map(|s| s.id.clone());
        out
    }
}

/// `vps/t7` stays; a local id gets no prefix.
pub fn qualify(id: &str, machine: Option<&str>) -> String {
    match machine {
        Some(m) if !id.contains('/') => format!("{m}/{id}"),
        _ => id.to_owned(),
    }
}

/// The part of an id after its machine's name.
pub fn local_id<'a>(id: &'a str, machine: Option<&str>) -> &'a str {
    match machine {
        Some(m) => id.strip_prefix(m).and_then(|s| s.strip_prefix('/')).unwrap_or(id),
        None => id,
    }
}

/// A pane tree as the app's layout JSON: `{"type":"block","content":{"terminal":"t7"}}`
/// and `{"type":"row","children":[...]}`.
pub fn node_to_json(node: &Node) -> Value {
    node_to_json_on(node, None)
}

/// `node_to_json`, stripping `machine/` from every node id and terminal address.
pub fn node_to_json_on(node: &Node, machine: Option<&str>) -> Value {
    match node {
        Node::Pane(p) => {
            let id = local_id(&p.id, machine);
            let terminal = local_id(&p.terminal, machine);
            let mut v = serde_json::json!({"id": id, "type": "block", "content": {"terminal": terminal}});
            if !p.name.is_empty() {
                v["name"] = serde_json::json!(p.name);
            }
            add_size(&mut v, p.size);
            v
        }
        Node::Row { id, children, sizes } | Node::Column { id, children, sizes } => {
            let kind = if matches!(node, Node::Row { .. }) { "row" } else { "column" };
            let kids: Vec<Value> = children
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let mut v = node_to_json_on(c, machine);
                    if let Some(size) = sizes.get(i) {
                        add_size(&mut v, *size);
                    }
                    v
                })
                .collect();
            serde_json::json!({"id": local_id(id, machine), "type": kind, "children": kids})
        }
    }
}

fn add_size(v: &mut Value, size: Size) {
    match size {
        Size::Weight(w) if (w - 1.0).abs() < 1e-6 => {}
        Size::Weight(w) => v["size"] = serde_json::json!({"weight": w}),
        Size::Px(px) => v["size"] = serde_json::json!({"px": px}),
    }
}

fn size_of(v: &Value) -> Size {
    if let Some(w) = v["size"]["weight"].as_f64() {
        Size::Weight(w as f32)
    } else if let Some(px) = v["size"]["px"].as_f64() {
        Size::Px(px as f32)
    } else {
        Size::default()
    }
}

/// A layout node back into a pane tree. An unknown node (a mod pane, a stack)
/// becomes its first pane, so a tab the desktop app made still opens here.
pub fn node_from_json(v: &Value, machine: Option<&str>) -> Node {
    let id = v["id"].as_str().unwrap_or_default();
    let terminal = v["content"]["terminal"].as_str().unwrap_or_default();
    if !terminal.is_empty() || v["type"] == "block" {
        return Node::Pane(Pane {
            id: qualify(id, machine),
            terminal: if terminal.is_empty() { String::new() } else { qualify(terminal, machine) },
            size: size_of(v),
            name: v["name"].as_str().unwrap_or_default().into(),
        });
    }
    let children: Vec<Node> = v["children"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| is_terminal_bearing(c))
        .map(|c| node_from_json(c, machine))
        .collect();
    let sizes: Vec<Size> = v["children"].as_array().into_iter().flatten().filter(|c| is_terminal_bearing(c)).map(size_of).collect();
    match children.len() {
        0 => Node::Pane(Pane { id: qualify(id, machine), terminal: String::new(), size: size_of(v), name: String::new() }),
        1 => children.into_iter().next().expect("one"),
        _ => {
            let id = qualify(id, machine);
            match v["type"].as_str() {
                Some("column") => Node::Column { id, children, sizes },
                _ => Node::Row { id, children, sizes },
            }
        }
    }
}

/// Whether a layout node holds a terminal anywhere (a mod pane doesn't).
fn is_terminal_bearing(v: &Value) -> bool {
    if v["type"] == "block" {
        return v["content"]["terminal"].as_str().is_some_and(|t| !t.is_empty());
    }
    v["children"].as_array().is_some_and(|c| c.iter().any(is_terminal_bearing))
}

/// A pane's tree, read for its terminal addresses, without a workspace.
pub fn addresses_in(root: &Value, machine: Option<&str>) -> Vec<String> {
    node_from_json(root, machine).panes().iter().map(|p| p.terminal.clone()).filter(|a| !a.is_empty()).collect()
}

/// A new axis for a split: right is a row, down a column.
pub fn axis_of(direction: &str) -> Option<Axis> {
    match direction {
        "right" | "left" => Some(Axis::Row),
        "down" | "up" => Some(Axis::Column),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn space() -> Space {
        let mut s = Space::new("sp1", "", "/repo", None, Tab::new("tb1", "", Pane { id: "p1".into(), terminal: "t1".into(), size: Size::default(), name: String::new() }));
        s.tabs.push(Tab::new("tb2", "tests", Pane { id: "p2".into(), terminal: "t2".into(), size: Size::default(), name: String::new() }));
        s
    }

    #[test]
    fn a_worktrees_space_sits_after_its_main_checkout() {
        // Real folders, since the nesting reads each checkout's `.git`.
        let root = std::env::temp_dir().join(format!("hctui-nest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (main, other, tree) = (root.join("api"), root.join("other"), root.join("wt/fix"));
        for dir in [&main, &other, &tree] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(main.join(".git"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(tree.join(".git"), format!("gitdir: {}/.git/worktrees/fix\n", main.display())).unwrap();
        let (main, other, tree) = (main.display().to_string(), other.display().to_string(), tree.display().to_string());
        let mut ws = Workspace::default();
        for (id, folder) in [("sp1", main.as_str()), ("sp2", other.as_str()), ("sp3", tree.as_str())] {
            ws.add_space(Space::new(id, "", folder, None, Tab::new("tb1", "", Pane { id: "p1".into(), terminal: "t1".into(), size: Size::default(), name: String::new() })));
        }
        ws.order_spaces();
        // A checkout of /src/api (its `.git` file says so) follows it, ahead
        // of the unrelated space.
        assert_eq!(ws.spaces.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["sp1", "sp3", "sp2"]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_space_without_a_name_is_called_after_its_folder() {
        assert_eq!(space().label(), "repo");
        let mut named = space();
        named.name = "api".into();
        assert_eq!(named.label(), "api");
    }

    #[test]
    fn an_unnamed_tab_is_called_by_its_place() {
        let s = space();
        assert_eq!(s.tabs[0].label(&s), "1");
        assert_eq!(s.tabs[1].label(&s), "tests");
    }

    #[test]
    fn the_document_round_trips_a_space_and_its_tabs() {
        let s = space();
        let doc = Document { spaces: vec![Document::capture_space(&s)] };
        let json = serde_json::to_value(&doc).unwrap();
        assert_eq!(json["spaces"][0]["tabs"][0]["root"]["type"], "block");
        assert_eq!(json["spaces"][0]["tabs"][0]["root"]["content"]["terminal"], "t1");
        let back: Document = serde_json::from_value(json).unwrap();
        assert_eq!(back.spaces[0].tabs.len(), 2);
        let spaces = back.spaces_on(None);
        assert_eq!(spaces[0].focused_address(), Some("t1"));
        assert_eq!(spaces[0].tabs[1].name, "tests");
    }

    #[test]
    fn a_machines_ids_are_qualified_on_read_and_local_in_the_document() {
        let doc: Document = serde_json::from_value(serde_json::json!({
            "spaces": [{"id": "sp1", "name": "", "folder": "/srv", "tabs": [
                {"id": "tb1", "name": "", "root": {"id": "p1", "type": "block", "content": {"terminal": "t7"}}}
            ]}]
        }))
        .unwrap();
        let spaces = doc.spaces_on(Some("vps"));
        assert_eq!(spaces[0].id, "vps/sp1");
        assert_eq!(spaces[0].focused_address(), Some("vps/t7"));
        let written = Document::capture_space(&spaces[0]);
        assert_eq!(written.id, "sp1", "a machine's id is local in its own document");
        assert_eq!(written.tabs[0].id, "tb1");
        assert_eq!(written.tabs[0].root["id"], "p1");
        assert_eq!(written.tabs[0].root["content"]["terminal"], "t7");
    }

    #[test]
    fn repeated_remote_captures_never_duplicate_spaces_and_drop_closed_spaces() {
        let initial: Document = serde_json::from_value(serde_json::json!({
            "spaces": [
                {"id": "sp1", "name": "one", "folder": "/a", "color": "teal", "tabs": [
                    {"id": "tb1", "name": "", "extra": 42, "root": {"id": "p1", "type": "block", "content": {"terminal": "t1"}}}
                ]},
                {"id": "sp2", "name": "two", "folder": "/b", "tabs": [
                    {"id": "tb2", "name": "", "root": {"id": "p2", "type": "block", "content": {"terminal": "t2"}}}
                ]}
            ]
        }))
        .unwrap();
        let mut ws = Workspace { spaces: initial.spaces_on(Some("vps")), active: Some("vps/sp1".into()) };
        let mut doc = initial;
        // Repeated saves on a remote machine must stay identical (no exponential growth).
        for _ in 0..20 {
            doc = Document::capture(&ws, Some("vps"), Some(&doc));
            assert_eq!(doc.spaces.len(), 2);
            assert_eq!(doc.spaces[0].id, "sp1");
            assert_eq!(doc.spaces[0].rest.get("color").and_then(Value::as_str), Some("teal"));
            assert_eq!(doc.spaces[0].tabs[0].rest.get("extra").and_then(Value::as_i64), Some(42));
            ws.spaces = doc.spaces_on(Some("vps"));
        }
        // Closing a space removes it from the captured document.
        ws.remove_space("vps/sp2");
        doc = Document::capture(&ws, Some("vps"), Some(&doc));
        assert_eq!(doc.spaces.len(), 1);
        assert_eq!(doc.spaces[0].id, "sp1");
    }

    #[test]
    fn corrupted_bloated_document_deduplicates_on_read_and_fits_limit() {
        // Simulate a document corrupted by the old bug: repeated "vps/sp1" and "sp1".
        let mut spaces = Vec::new();
        for i in 0..200 {
            let id = if i % 2 == 0 { "vps/sp1" } else { "sp1" };
            spaces.push(serde_json::json!({
                "id": id, "name": "dup", "folder": "/srv",
                "tabs": [{"id": "vps/tb1", "name": "", "root": {"id": "vps/p1", "type": "block", "content": {"terminal": "vps/t7"}}}]
            }));
        }
        let bloated: Document = serde_json::from_value(serde_json::json!({"spaces": spaces})).unwrap();
        let clean_spaces = bloated.spaces_on(Some("vps"));
        assert_eq!(clean_spaces.len(), 1, "duplicates collapsed on read");
        assert_eq!(clean_spaces[0].id, "vps/sp1");
        assert_eq!(clean_spaces[0].focused_address(), Some("vps/t7"));
        let ws = Workspace { spaces: clean_spaces, active: Some("vps/sp1".into()) };
        let healed = Document::capture(&ws, Some("vps"), Some(&bloated));
        assert_eq!(healed.spaces.len(), 1);
        assert_eq!(healed.spaces[0].id, "sp1");
        assert!(healed.json_len() < 512, "healed doc is compact: {} bytes", healed.json_len());

        // A document pushed past 1 MiB by huge unknown `rest` metadata strips `rest` to fit.
        let mut huge = healed.clone();
        huge.spaces[0].rest.insert("blob".into(), serde_json::json!("x".repeat(MAX_DOC_BYTES + 1024)));
        assert!(huge.json_len() > MAX_DOC_BYTES);
        assert!(huge.fit_limit().is_ok(), "stripping oversized rest makes it fit");
        assert!(huge.json_len() <= MAX_DOC_BYTES);
        assert!(huge.spaces[0].rest.is_empty());
    }

    #[test]
    fn a_nested_tree_round_trips() {
        let mut root = Node::pane("p1", "t1");
        root.split("p1", Axis::Row, Node::pane("p2", "t2"), "s1");
        root.split("p2", Axis::Column, Node::pane("p3", "t3"), "s2");
        let json = node_to_json(&root);
        assert_eq!(json["type"], "row");
        let back = node_from_json(&json, None);
        assert_eq!(back.panes().iter().map(|p| p.terminal.as_str()).collect::<Vec<_>>(), ["t1", "t2", "t3"]);
    }

    #[test]
    fn a_mod_pane_is_skipped_but_its_sibling_stays() {
        let v = serde_json::json!({
            "id": "s1", "type": "row", "children": [
                {"id": "p1", "type": "block", "content": {"terminal": "t1"}},
                {"id": "m1", "type": "block", "content": {"mod": "files"}}
            ]
        });
        let node = node_from_json(&v, None);
        assert_eq!(node.panes().len(), 1, "the mod pane has no terminal to show");
        assert_eq!(node.panes()[0].terminal, "t1");
    }

    #[test]
    fn the_next_tab_skips_a_settled_one() {
        let mut ws = Workspace { spaces: vec![space()], active: Some("sp1".into()) };
        assert_eq!(ws.next_tab(1).map(|t| t.id.as_str()), Some("tb2"));
        ws.settle("tb2", 1);
        assert_eq!(ws.next_tab(1).map(|t| t.id.as_str()), Some("tb1"), "settled tabs are out of the walk");
        assert_eq!(ws.next_tab(-1).map(|t| t.id.as_str()), Some("tb1"), "one open tab wraps to itself");
    }

    #[test]
    fn settling_the_shown_tab_hands_over_to_the_next_open_one() {
        let mut ws = Workspace { spaces: vec![space()], active: Some("sp1".into()) };
        ws.spaces[0].active = Some("tb1".into());
        assert!(ws.settle("tb1", 1));
        assert_eq!(ws.space().and_then(|s| s.active.as_deref()), Some("tb2"), "the next open tab is shown");
        // The last open one stays shown, settled, as the app leaves it.
        assert!(ws.settle("tb2", 2));
        assert_eq!(ws.space().and_then(|s| s.active.as_deref()), Some("tb2"));
        // Showing a settled tab brings it back.
        assert!(ws.select_tab("tb1"));
        assert_eq!(ws.tab("tb1").and_then(|t| t.settled), None);
    }

    #[test]
    fn closing_the_last_tab_closes_the_space() {
        let mut ws = Workspace { spaces: vec![space()], active: Some("sp1".into()) };
        assert_eq!(ws.remove_tab("tb2"), None);
        assert_eq!(ws.remove_tab("tb1"), Some("sp1".into()));
        assert!(ws.spaces.is_empty());
        assert!(ws.active.is_none());
    }

    #[test]
    fn closing_a_pane_gives_the_keys_to_another_in_its_tab() {
        let mut s = space();
        s.tabs[0].root.split("p1", Axis::Row, Node::pane("p3", "t3"), "s1");
        s.tabs[0].focused = Some("p3".into());
        let mut ws = Workspace { spaces: vec![s], active: Some("sp1".into()) };
        assert!(ws.remove_pane("p3"));
        // The container the split made collapses into its one remaining pane.
        assert_eq!(ws.focused().map(|p| p.terminal.as_str()), Some("t1"));
    }

    #[test]
    fn removing_a_tabs_only_pane_takes_its_tab() {
        // A lone pane is the tab's root, which `Node::remove` cannot splice
        // out: the pane goes with its tab (and, here, the space).
        let mut ws = Workspace { spaces: vec![space()], active: Some("sp1".into()) };
        assert!(ws.remove_pane("p2"), "the second tab's only pane");
        assert_eq!(ws.space().map(|s| s.tabs.len()), Some(1), "that tab went");
        assert!(ws.remove_pane("p1"), "the last pane of the last tab");
        assert!(ws.spaces.is_empty(), "and with it the space");
    }
}
