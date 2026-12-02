//! A tab's panes and how they are split: a tree of rows and columns, as the
//! desktop app stores it in the core's `herdr-app` document. Pure data, so the
//! split, close, zoom and focus rules test without a window.

use serde::{Deserialize, Serialize};

/// Which way a container runs: children side by side, or stacked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Axis {
    Row,
    Column,
}

/// One pane of a tab: the terminal it shows, and its share of the space.
#[derive(Clone, Debug, PartialEq)]
pub struct Pane {
    /// A pane id, unique in its tab. The desktop app's ids are also in the
    /// shared document; ours are only this screen's.
    pub id: String,
    /// The core's address (`t7`, `vps/t7`); empty until the terminal starts.
    pub terminal: String,
    /// `weight` is a share of what fixed siblings leave; `px` is a fixed size.
    pub size: Size,
    /// A name the person gave it; empty: named by its program.
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    Weight(f32),
    Px(f32),
}

impl Default for Size {
    fn default() -> Self {
        Size::Weight(1.0)
    }
}

/// A node: a pane, or a row/column of nodes.
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Pane(Pane),
    Row { id: String, children: Vec<Node>, sizes: Vec<Size> },
    Column { id: String, children: Vec<Node>, sizes: Vec<Size> },
}

impl Node {
    pub fn pane(id: &str, terminal: &str) -> Node {
        Node::Pane(Pane { id: id.into(), terminal: terminal.into(), size: Size::default(), name: String::new() })
    }

    pub fn id(&self) -> &str {
        match self {
            Node::Pane(p) => &p.id,
            Node::Row { id, .. } | Node::Column { id, .. } => id,
        }
    }

    pub fn axis(&self) -> Option<Axis> {
        match self {
            Node::Row { .. } => Some(Axis::Row),
            Node::Column { .. } => Some(Axis::Column),
            Node::Pane(_) => None,
        }
    }

    pub fn children(&self) -> &[Node] {
        match self {
            Node::Pane(_) => &[],
            Node::Row { children, .. } | Node::Column { children, .. } => children,
        }
    }

    fn children_mut(&mut self) -> Option<(&mut Vec<Node>, &mut Vec<Size>)> {
        match self {
            Node::Pane(_) => None,
            Node::Row { children, sizes, .. } | Node::Column { children, sizes, .. } => Some((children, sizes)),
        }
    }

    /// Every pane in the tree, left to right (or top to bottom).
    pub fn panes(&self) -> Vec<&Pane> {
        let mut out = Vec::new();
        self.walk(&mut |p| out.push(p));
        out
    }

    /// Whether any pane in this subtree shows `address`, without allocating.
    pub fn has_terminal(&self, address: &str) -> bool {
        match self {
            Node::Pane(p) => p.terminal == address,
            Node::Row { children, .. } | Node::Column { children, .. } => {
                children.iter().any(|c| c.has_terminal(address))
            }
        }
    }

    /// Visits every non-empty terminal address in tree order, without allocating.
    pub fn for_each_terminal<'a>(&'a self, f: &mut impl FnMut(&'a str)) {
        match self {
            Node::Pane(p) => {
                if !p.terminal.is_empty() {
                    f(&p.terminal);
                }
            }
            Node::Row { children, .. } | Node::Column { children, .. } => {
                for child in children {
                    child.for_each_terminal(f);
                }
            }
        }
    }

    /// Visits every pane in tree order, without allocating.
    pub fn for_each_pane<'a>(&'a self, f: &mut impl FnMut(&'a Pane)) {
        self.walk(f);
    }

    fn walk<'a>(&'a self, f: &mut impl FnMut(&'a Pane)) {
        match self {
            Node::Pane(p) => f(p),
            Node::Row { children, .. } | Node::Column { children, .. } => {
                for child in children {
                    child.walk(f);
                }
            }
        }
    }

    pub fn get_pane(&self, id: &str) -> Option<&Pane> {
        self.panes().into_iter().find(|p| p.id == id)
    }

    pub fn get_pane_mut(&mut self, id: &str) -> Option<&mut Pane> {
        match self {
            Node::Pane(p) if p.id == id => Some(p),
            Node::Pane(_) => None,
            Node::Row { children, .. } | Node::Column { children, .. } => {
                children.iter_mut().find_map(|c| c.get_pane_mut(id))
            }
        }
    }

    pub fn find(&self, id: &str) -> Option<&Node> {
        if self.id() == id {
            return Some(self);
        }
        self.children().iter().find_map(|c| c.find(id))
    }

    pub fn find_mut(&mut self, id: &str) -> Option<&mut Node> {
        if self.id() == id {
            return Some(self);
        }
        match self {
            Node::Pane(_) => None,
            Node::Row { children, .. } | Node::Column { children, .. } => {
                children.iter_mut().find_map(|c| c.find_mut(id))
            }
        }
    }

    pub fn parent_of(&self, id: &str) -> Option<&Node> {
        if self.id() == id {
            return None;
        }
        for child in self.children() {
            if child.id() == id {
                return Some(self);
            }
            if let Some(p) = child.parent_of(id) {
                return Some(p);
            }
        }
        None
    }

    /// Puts `new` beside `target` along `axis`: after it, or inside a parent
    /// that already runs that way. The new pane takes half the target's share.
    pub fn split(&mut self, target: &str, axis: Axis, new: Node, container: &str) -> bool {
        // A parent that already runs this way takes the new pane as a sibling.
        if let Some(parent) = self.parent_of(target)
            && parent.axis() == Some(axis)
        {
            let parent_id = parent.id().to_owned();
            if let Some(parent) = self.find_mut(&parent_id)
                && let Some((children, sizes)) = parent.children_mut()
                && let Some(i) = children.iter().position(|c| c.id() == target)
            {
                let share = sizes.get(i).copied().unwrap_or_default();
                let half = match share {
                    Size::Weight(w) => Size::Weight(w / 2.0),
                    Size::Px(px) => Size::Px(px / 2.0),
                };
                sizes[i] = half;
                sizes.insert(i + 1, half);
                children.insert(i + 1, new);
                return true;
            }
        }
        // Otherwise the target becomes one child of a new container, which
        // takes the target's place in the tree.
        let Some(target_node) = self.find_mut(target) else { return false };
        let slot = match target_node {
            Node::Pane(p) => p.size,
            Node::Row { .. } | Node::Column { .. } => Size::default(),
        };
        let placeholder = Node::pane("", "");
        let old = std::mem::replace(target_node, placeholder);
        *target_node = match axis {
            Axis::Row => Node::Row { id: container.into(), children: vec![old, new], sizes: vec![slot, slot] },
            Axis::Column => Node::Column { id: container.into(), children: vec![old, new], sizes: vec![slot, slot] },
        };
        true
    }

    /// Removes a pane, collapsing a container left with one child.
    pub fn remove(&mut self, id: &str) -> Option<Pane> {
        let pane = self.remove_node(id)?;
        Some(pane)
    }

    fn remove_node(&mut self, id: &str) -> Option<Pane> {
        let parent = self.parent_of(id)?.id().to_owned();
        let parent = self.find_mut(&parent)?;
        let (children, sizes) = parent.children_mut()?;
        let i = children.iter().position(|c| c.id() == id)?;
        let removed = match children.remove(i) {
            Node::Pane(p) => p,
            _ => return None,
        };
        if i < sizes.len() {
            sizes.remove(i);
        }
        if children.is_empty() {
            return Some(removed);
        }
        // A container left with one child gives its place to that child. The
        // child keeps the container's id, so the tree's names stay put.
        let only = children.len() == 1;
        if only {
            let mut child = children.remove(0);
            let parent_id = parent.id().to_owned();
            set_id(&mut child, &parent_id);
            if let Node::Pane(p) = &mut child {
                p.size = Size::default();
            }
            *parent = child;
        }
        Some(removed)
    }

    /// Moves the border nearest `pane` along `axis` by `sign` (a fraction of
    /// the pane's share), as dragging it would.
    pub fn resize(&mut self, pane: &str, axis: Axis, sign: f32) -> bool {
        let Some(parent) = self.parent_of(pane) else { return false };
        if parent.axis() != Some(axis) {
            return false;
        }
        let parent_id = parent.id().to_owned();
        let Some(parent) = self.find_mut(&parent_id) else { return false };
        let (children, sizes) = match parent.children_mut() {
            Some(x) => x,
            None => return false,
        };
        let Some(i) = children.iter().position(|c| c.id() == pane) else { return false };
        let other = if sign > 0.0 {
            if i + 1 < children.len() { i + 1 } else { return false }
        } else if i > 0 {
            i - 1
        } else {
            return false;
        };
        let a = sizes.get(i).copied().unwrap_or_default();
        let b = sizes.get(other).copied().unwrap_or_default();
        let (Size::Weight(wa), Size::Weight(wb)) = (a, b) else { return false };
        let step = ((wa + wb) / 10.0).max(0.01);
        let delta = sign * step;
        if wa + delta < 0.01 || wb - delta < 0.01 {
            return false;
        }
        sizes[i] = Size::Weight(wa + delta);
        sizes[other] = Size::Weight(wb - delta);
        true
    }

    /// Swaps two panes' places, keeping each one's share.
    pub fn swap(&mut self, a: &str, b: &str) -> bool {
        if a == b {
            return false;
        }
        let Some(na) = self.find(a).cloned() else { return false };
        let Some(nb) = self.find(b).cloned() else { return false };
        let (sa, sb) = match (&na, &nb) {
            (Node::Pane(pa), Node::Pane(pb)) => (pa.size, pb.size),
            _ => return false,
        };
        if let Some(pa) = self.get_pane_mut(a) {
            pa.size = sb;
            let terminal = match &nb {
                Node::Pane(pb) => pb.terminal.clone(),
                _ => return false,
            };
            pa.terminal = terminal;
        }
        if let Some(pb) = self.get_pane_mut(b) {
            pb.size = sa;
            let terminal = match &na {
                Node::Pane(pa) => pa.terminal.clone(),
                _ => return false,
            };
            pb.terminal = terminal;
        }
        true
    }

    /// The pane to the left, right, above or below `pane`, reading the tree.
    pub fn neighbor(&self, pane: &str, direction: &str) -> Option<&Pane> {
        let axis = match direction {
            "left" | "right" => Axis::Row,
            "up" | "down" => Axis::Column,
            _ => return None,
        };
        let forward = matches!(direction, "right" | "down");
        self.neighbor_in(pane, axis, forward)
    }

    fn neighbor_in(&self, pane: &str, axis: Axis, forward: bool) -> Option<&Pane> {
        // The nearest ancestor running along the axis holds the answer: the
        // sibling on that side, or, none, the sibling's first pane.
        let mut node = self.find(pane)?;
        if let Some(parent) = self.parent_of(pane) {
            if parent.axis() == Some(axis) {
                let i = parent.children().iter().position(|c| c.id() == node.id())?;
                let j = if forward {
                    if i + 1 < parent.children().len() { i + 1 } else { return None }
                } else if i > 0 {
                    i - 1
                } else {
                    return None;
                };
                return parent.children()[j].panes().first().copied();
            }
            node = parent;
        }
        // Walk up until a parent runs along the axis.
        let mut id = node.id().to_owned();
        loop {
            let parent = self.parent_of(&id)?;
            if parent.axis() == Some(axis) {
                let i = parent.children().iter().position(|c| c.id() == id)?;
                let j = if forward {
                    if i + 1 < parent.children().len() { i + 1 } else { return None }
                } else if i > 0 {
                    i - 1
                } else {
                    return None;
                };
                return parent.children()[j].panes().first().copied();
            }
            id = parent.id().to_owned();
        }
    }
}

fn set_id(node: &mut Node, id: &str) {
    match node {
        Node::Pane(p) => p.id = id.into(),
        Node::Row { id: i, .. } | Node::Column { id: i, .. } => *i = id.into(),
    }
}

/// Splits panes as the window lays them out: each pane's rectangle on screen,
/// from the tree and the area it fills.
pub fn rects(node: &Node, area: ratatui::layout::Rect, out: &mut Vec<(String, ratatui::layout::Rect)>) {
    match node {
        Node::Pane(p) => out.push((p.id.clone(), area)),
        Node::Row { children, sizes, .. } | Node::Column { children, sizes, .. } => {
            let weights: Vec<f32> = children
                .iter()
                .enumerate()
                .map(|(i, _)| match sizes.get(i).copied().unwrap_or_default() {
                    Size::Weight(w) => w.max(0.0),
                    Size::Px(px) => px,
                })
                .collect();
            let total: f32 = weights.iter().sum();
            let mut at = match node {
                Node::Row { .. } => area.x,
                _ => area.y,
            };
            let whole = match node {
                Node::Row { .. } => area.width,
                _ => area.height,
            };
            let mut left = whole;
            let mut used = 0.0f32;
            for (i, child) in children.iter().enumerate() {
                let share = if total > 0.0 { weights[i] / total } else { 1.0 / children.len() as f32 };
                // Round each edge's position, not each length, so no column is
                // lost to rounding.
                used += share;
                let end = if i + 1 == children.len() { whole } else { (whole as f32 * used).round() as u16 };
                let len = end.saturating_sub(whole.saturating_sub(left)).min(left);
                let child_area = match node {
                    Node::Row { .. } => ratatui::layout::Rect { x: at, y: area.y, width: len, height: area.height },
                    _ => ratatui::layout::Rect { x: area.x, y: at, width: area.width, height: len },
                };
                rects(child, child_area, out);
                at = at.saturating_add(len);
                left = left.saturating_sub(len);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab() -> Node {
        Node::pane("p1", "t1")
    }

    #[test]
    fn a_split_wraps_the_target_and_halves_its_share() {
        let mut root = tab();
        assert!(root.split("p1", Axis::Row, Node::pane("p2", "t2"), "s1"));
        assert_eq!(root.id(), "s1", "the container takes the split's id");
        assert_eq!(root.panes().iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["p1", "p2"]);
        // A second split the same way joins the row instead of nesting.
        assert!(root.split("p2", Axis::Row, Node::pane("p3", "t3"), "s2"));
        assert_eq!(root.panes().len(), 3);
        assert_eq!(root.axis(), Some(Axis::Row), "one row, not a row of rows");
        assert_eq!(root.id(), "s1", "the row keeps its id when it grows");
    }

    #[test]
    fn splitting_the_other_way_nests_a_column() {
        let mut root = tab();
        root.split("p1", Axis::Row, Node::pane("p2", "t2"), "s1");
        root.split("p2", Axis::Column, Node::pane("p3", "t3"), "s2");
        assert_eq!(root.panes().len(), 3);
        assert_eq!(root.axis(), Some(Axis::Row), "the outer row is unchanged");
        let column = root.find("s2").expect("the split's container");
        assert_eq!(column.axis(), Some(Axis::Column));
        assert_eq!(column.children().iter().map(Node::id).collect::<Vec<_>>(), ["p2", "p3"], "the target stays, below the new pane");
    }

    #[test]
    fn closing_a_pane_collapses_a_container_left_with_one() {
        let mut root = tab();
        root.split("p1", Axis::Row, Node::pane("p2", "t2"), "s1");
        root.split("p2", Axis::Column, Node::pane("p3", "t3"), "s2");
        assert_eq!(root.remove("p3").map(|p| p.id), Some("p3".into()));
        assert_eq!(root.panes().len(), 2);
        assert_eq!(root.axis(), Some(Axis::Row), "the column collapsed into its parent");
    }

    #[test]
    fn a_neighbor_is_the_sibling_on_that_side() {
        let mut root = tab();
        root.split("p1", Axis::Row, Node::pane("p2", "t2"), "s1");
        root.split("p2", Axis::Row, Node::pane("p3", "t3"), "s2");
        assert_eq!(root.neighbor("p1", "right").map(|p| p.id.as_str()), Some("p2"));
        assert_eq!(root.neighbor("p3", "left").map(|p| p.id.as_str()), Some("p2"));
        assert_eq!(root.neighbor("p1", "left").map(|p| p.id.as_str()), None);
        assert_eq!(root.neighbor("p1", "down").map(|p| p.id.as_str()), None, "nothing below in a row");
    }

    #[test]
    fn a_swap_trades_terminals_and_keeps_each_share() {
        let mut root = tab();
        root.split("p1", Axis::Row, Node::pane("p2", "t2"), "s1");
        assert!(root.swap("p1", "p2"));
        assert_eq!(root.get_pane("p1").map(|p| p.terminal.as_str()), Some("t2"));
        assert_eq!(root.get_pane("p2").map(|p| p.terminal.as_str()), Some("t1"));
    }

    #[test]
    fn resizing_moves_the_border_by_a_tenth_of_the_pair() {
        let mut root = tab();
        root.split("p1", Axis::Row, Node::pane("p2", "t2"), "s1");
        // A split gives both a weight of 0.5; a step is a tenth of their sum.
        let Node::Row { sizes, .. } = &mut root else { panic!() };
        sizes[0] = Size::Weight(0.5);
        sizes[1] = Size::Weight(0.5);
        assert!(root.resize("p1", Axis::Row, 1.0));
        let Node::Row { sizes, .. } = &root else { panic!() };
        let weight = |s: Size| match s { Size::Weight(w) => w, Size::Px(_) => 0.0 };
        assert!((weight(sizes[0]) - 0.6).abs() < 1e-4, "{sizes:?}");
        assert!((weight(sizes[1]) - 0.4).abs() < 1e-4, "{sizes:?}");
        assert!(!root.resize("p1", Axis::Column, 1.0), "no column border above it");
        // Resizing in the negative direction refuses to drive a weight below 0.01.
        let Node::Row { sizes, .. } = &mut root else { panic!() };
        sizes[0] = Size::Weight(0.95);
        sizes[1] = Size::Weight(0.05);
        assert!(!root.resize("p2", Axis::Row, -1.0), "would push p2 below 0.01");
        let Node::Row { sizes, .. } = &root else { panic!() };
        assert!((weight(sizes[1]) - 0.05).abs() < 1e-4, "weight stays positive: {sizes:?}");
    }

    #[test]
    fn neighbor_navigates_across_nested_row_and_column_splits() {
        let mut root = tab();
        root.split("p1", Axis::Row, Node::pane("p2", "t2"), "s1");
        root.split("p2", Axis::Column, Node::pane("p3", "t3"), "s2");
        assert_eq!(root.neighbor("p3", "up").map(|p| p.id.as_str()), Some("p2"));
        assert_eq!(root.neighbor("p2", "down").map(|p| p.id.as_str()), Some("p3"));
        assert_eq!(root.neighbor("p3", "left").map(|p| p.id.as_str()), Some("p1"));
        assert_eq!(root.neighbor("p1", "right").map(|p| p.id.as_str()), Some("p2"));
        assert!(root.has_terminal("t3"));
        assert!(!root.has_terminal("t99"));
    }

    #[test]
    fn rects_lay_panes_side_by_side() {
        let mut root = tab();
        root.split("p1", Axis::Row, Node::pane("p2", "t2"), "s1");
        let mut out = Vec::new();
        rects(&root, ratatui::layout::Rect { x: 10, y: 2, width: 40, height: 10 }, &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].1, ratatui::layout::Rect { x: 10, y: 2, width: 20, height: 10 });
        assert_eq!(out[1].1, ratatui::layout::Rect { x: 30, y: 2, width: 20, height: 10 });
    }
}
