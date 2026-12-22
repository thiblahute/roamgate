//! The layout in the core, in the Herdr app's format: the per-machine
//! document `herdr-app` (herdr-app's mirror.rs and layout.rs), read and
//! written with `doc.get` and `doc.set`.
//!
//! ```text
//! { spaces: [{ id, name, folder, tabs: [{ id, name, root: Node, ... }], ... }] }
//! Node = { id, type: "block", content: {terminal} | {mod, props} | {tab, pane} | {agent} }
//!      | { id, type: "row" | "column", children: [Node] }
//!      | { id, type: "stack", children: [Node], active?, header? }
//! ```
//!
//! A Roamgate workspace is a space, a tab a tab, a split a row or column
//! and a pane a terminal block. Everything Roamgate does not read (a
//! node's look, a tab's floating panes, a space's color, a newer app's
//! fields) is kept as it came, so neither client drops the other's data.
//! The document holds this machine's ids; another machine's are shown
//! qualified, `machine/id` ([`qualify`], [`local`]). View state (the active
//! space and tab, focus, zoom) is not in it: each device keeps its own.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value, json};

/// The document's name.
pub const DOC: &str = "herdr-app";

/// The whole document.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Document {
    #[serde(default)]
    pub spaces: Vec<Space>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// A space: a Roamgate workspace.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Space {
    pub id: String,
    pub name: String,
    pub folder: String,
    pub tabs: Vec<Tab>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// A tab: its panes as `root` arranges them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tab {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "empty_root")]
    pub root: Node,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

fn empty_root() -> Node {
    Node::container("", Axis::Row, Vec::new())
}

/// Along which axis a split lays its panes out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    /// Side by side.
    Row,
    /// One above the other.
    Column,
}

/// What a node is.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// A block, its content as it came (`{terminal}`, `{mod, props}`,
    /// `{tab, pane}`, `{agent}`).
    Block {
        content: Value,
    },
    Row {
        children: Vec<Node>,
    },
    Column {
        children: Vec<Node>,
    },
    /// Tabbed children; `active` names the shown one (in `rest`).
    Stack {
        children: Vec<Node>,
    },
    /// A type this Roamgate does not know, kept whole in `rest`.
    Other {
        kind: String,
    },
}

/// One node of a tab's tree.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub id: String,
    pub kind: Kind,
    /// `{weight}` or `{px}`, as the app writes it.
    pub size: Option<Value>,
    /// Every other field, as it came.
    pub rest: Map<String, Value>,
}

impl Node {
    /// A terminal pane.
    pub fn pane(id: impl Into<String>, terminal: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            kind: Kind::Block {
                content: json!({ "terminal": terminal.into() }),
            },
            size: None,
            rest: Map::new(),
        }
    }

    pub fn container(id: impl Into<String>, axis: Axis, children: Vec<Node>) -> Self {
        Self {
            id: id.into(),
            kind: match axis {
                Axis::Row => Kind::Row { children },
                Axis::Column => Kind::Column { children },
            },
            size: None,
            rest: Map::new(),
        }
    }

    /// The terminal a block shows.
    pub fn terminal(&self) -> Option<&str> {
        match &self.kind {
            Kind::Block { content } => content.get("terminal")?.as_str(),
            _ => None,
        }
    }

    /// Whether it is a pane: a block showing a terminal or an agent.
    pub fn is_pane(&self) -> bool {
        match &self.kind {
            Kind::Block { content } => {
                content.get("terminal").is_some() || content.get("agent").is_some()
            }
            _ => false,
        }
    }

    pub fn axis(&self) -> Option<Axis> {
        match self.kind {
            Kind::Row { .. } => Some(Axis::Row),
            Kind::Column { .. } => Some(Axis::Column),
            _ => None,
        }
    }

    pub fn children(&self) -> &[Node] {
        match &self.kind {
            Kind::Row { children } | Kind::Column { children } | Kind::Stack { children } => {
                children
            }
            _ => &[],
        }
    }

    pub fn children_mut(&mut self) -> Option<&mut Vec<Node>> {
        match &mut self.kind {
            Kind::Row { children } | Kind::Column { children } | Kind::Stack { children } => {
                Some(children)
            }
            _ => None,
        }
    }

    /// Every node, depth first, this one first.
    pub fn walk(&self) -> Vec<&Node> {
        let mut nodes = vec![self];
        for child in self.children() {
            nodes.extend(child.walk());
        }
        nodes
    }

    pub fn panes(&self) -> Vec<&Node> {
        self.walk()
            .into_iter()
            .filter(|node| node.is_pane())
            .collect()
    }

    /// The terminals shown, in order (floating panes included).
    pub fn terminals(&self) -> Vec<String> {
        let mut terminals: Vec<String> = self
            .walk()
            .into_iter()
            .filter_map(|node| node.terminal().map(str::to_owned))
            .collect();
        for node in self.walk() {
            for float in node
                .rest
                .get("floating")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if let Some(terminal) = float.pointer("/content/terminal").and_then(Value::as_str) {
                    terminals.push(terminal.to_owned());
                }
            }
        }
        terminals
    }

    pub fn find(&self, id: &str) -> Option<&Node> {
        if self.id == id {
            return Some(self);
        }
        self.children().iter().find_map(|child| child.find(id))
    }

    pub fn find_mut(&mut self, id: &str) -> Option<&mut Node> {
        if self.id == id {
            return Some(self);
        }
        self.children_mut()?
            .iter_mut()
            .find_map(|child| child.find_mut(id))
    }

    fn parent_of(&self, id: &str) -> Option<&Node> {
        if self.children().iter().any(|child| child.id == id) {
            return Some(self);
        }
        self.children().iter().find_map(|child| child.parent_of(id))
    }

    /// Puts `new` beside `target` along `axis`, after it: in the parent when
    /// it already runs along that axis (halving the target's weight), else
    /// in a new container `container_id` that takes the target's slot.
    pub fn split(&mut self, target: &str, axis: Axis, mut new: Node, container_id: String) -> bool {
        if let Some(parent) = self.parent_of(target).map(|parent| parent.id.clone())
            && let Some(parent) = self.find_mut(&parent)
            && parent.axis() == Some(axis)
        {
            let children = parent.children_mut().expect("a container");
            let at = children
                .iter()
                .position(|node| node.id == target)
                .expect("the target");
            let px = children[at]
                .size
                .as_ref()
                .is_some_and(|size| size.get("px").is_some());
            let share = children[at]
                .size
                .as_ref()
                .and_then(|size| size.get("weight"))
                .and_then(Value::as_f64)
                .unwrap_or(1.0);
            if !px {
                children[at].size = Some(json!({ "weight": share / 2.0 }));
            }
            new.size = Some(json!({ "weight": share / 2.0 }));
            children.insert(at + 1, new);
            return true;
        }
        let Some(slot) = self.find_mut(target) else {
            return false;
        };
        let mut old = std::mem::replace(slot, Node::container(container_id, axis, Vec::new()));
        slot.size = old.size.take();
        slot.children_mut().expect("a container").extend([old, new]);
        true
    }

    /// Removes the node `id`. A row or column left with one child gives way
    /// to it (which takes its slot's size); one left empty goes; stacks
    /// stay, even empty.
    pub fn remove(&mut self, id: &str) -> Option<Node> {
        let removed = remove_inner(self, id)?;
        collapse(self);
        Some(removed)
    }
}

fn remove_inner(node: &mut Node, id: &str) -> Option<Node> {
    let children = node.children_mut()?;
    if let Some(at) = children.iter().position(|child| child.id == id) {
        return Some(children.remove(at));
    }
    children
        .iter_mut()
        .find_map(|child| remove_inner(child, id))
}

fn collapse(node: &mut Node) {
    let in_stack = matches!(node.kind, Kind::Stack { .. });
    let Some(children) = node.children_mut() else {
        return;
    };
    for child in children.iter_mut() {
        collapse(child);
    }
    if in_stack {
        return;
    }
    children.retain(|child| child.axis().is_none() || !child.children().is_empty());
    for child in children.iter_mut() {
        if child.axis().is_some() && child.children().len() == 1 {
            let size = child.size.take();
            let mut only = child.children_mut().expect("a container").remove(0);
            only.size = size;
            *child = only;
        }
    }
}

impl Serialize for Node {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = Map::new();
        map.insert("id".into(), self.id.clone().into());
        match &self.kind {
            Kind::Block { content } => {
                map.insert("type".into(), "block".into());
                map.insert("content".into(), content.clone());
            }
            Kind::Row { children } | Kind::Column { children } | Kind::Stack { children } => {
                let kind = match self.kind {
                    Kind::Row { .. } => "row",
                    Kind::Column { .. } => "column",
                    _ => "stack",
                };
                map.insert("type".into(), kind.into());
                map.insert(
                    "children".into(),
                    serde_json::to_value(children).map_err(serde::ser::Error::custom)?,
                );
            }
            Kind::Other { kind } => {
                map.insert("type".into(), kind.clone().into());
            }
        }
        if let Some(size) = &self.size {
            map.insert("size".into(), size.clone());
        }
        for (key, value) in &self.rest {
            map.entry(key.clone()).or_insert_with(|| value.clone());
        }
        map.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Node {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut rest = Map::deserialize(deserializer)?;
        let id = match rest.remove("id") {
            Some(Value::String(id)) => id,
            Some(other) => {
                rest.insert("id".into(), other);
                String::new()
            }
            None => String::new(),
        };
        let size = rest.remove("size");
        let kind_name = rest
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let children = |rest: &mut Map<String, Value>| -> Result<Vec<Node>, D::Error> {
            match rest.remove("children") {
                Some(children) => {
                    serde_json::from_value(children).map_err(serde::de::Error::custom)
                }
                None => Ok(Vec::new()),
            }
        };
        let kind = match kind_name.as_str() {
            "block" if rest.get("content").is_some_and(Value::is_object) => {
                rest.remove("type");
                Kind::Block {
                    content: rest.remove("content").expect("content"),
                }
            }
            "row" => {
                rest.remove("type");
                Kind::Row {
                    children: children(&mut rest)?,
                }
            }
            "column" => {
                rest.remove("type");
                Kind::Column {
                    children: children(&mut rest)?,
                }
            }
            "stack" => {
                rest.remove("type");
                Kind::Stack {
                    children: children(&mut rest)?,
                }
            }
            // Unknown, or a block without content: kept whole.
            _ => Kind::Other {
                kind: rest
                    .remove("type")
                    .and_then(|kind| kind.as_str().map(str::to_owned))
                    .unwrap_or_default(),
            },
        };
        Ok(Self {
            id,
            kind,
            size,
            rest,
        })
    }
}

/// `id` as seen from here: `machine/id` for another machine's.
pub fn qualify(id: &str, machine: Option<&str>) -> String {
    machine.map_or_else(|| id.to_owned(), |machine| format!("{machine}/{id}"))
}

/// `id` as its machine's document writes it.
pub fn local<'a>(id: &'a str, machine: Option<&str>) -> &'a str {
    machine
        .and_then(|machine| {
            id.strip_prefix(machine)
                .and_then(|rest| rest.strip_prefix('/'))
        })
        .unwrap_or(id)
}

fn map_node(node: &mut Node, map: &impl Fn(&str) -> String) {
    node.id = map(&node.id);
    match &mut node.kind {
        Kind::Block { content } => {
            if let Some(Value::String(terminal)) = content.get_mut("terminal") {
                *terminal = map(terminal);
            }
        }
        Kind::Stack { .. } => {
            if let Some(Value::String(active)) = node.rest.get_mut("active") {
                *active = map(active);
            }
        }
        _ => {}
    }
    if let Some(Value::Array(floats)) = node.rest.get_mut("floating") {
        for float in floats {
            if let Some(Value::String(id)) = float.get_mut("id") {
                *id = map(id);
            }
            if let Some(Value::String(terminal)) = float.pointer_mut("/content/terminal") {
                *terminal = map(terminal);
            }
        }
    }
    if let Some(children) = node.children_mut() {
        for child in children {
            map_node(child, map);
        }
    }
}

/// Why an edit can't be made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    NotFound(String),
    /// Moves stay inside their tab.
    OtherTab,
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound(id) => write!(f, "no {id} in the layout"),
            Self::OtherTab => write!(f, "panes move only inside their tab"),
        }
    }
}

/// Which side of a pane another goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

/// What a close removed: the terminals to end, and whether the tab and
/// the space went with it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Closed {
    pub terminals: Vec<String>,
    pub tab: bool,
    pub space: bool,
}

impl Document {
    /// The document as another machine's view, its ids qualified.
    pub fn qualified(&self, machine: Option<&str>) -> Self {
        self.mapped(&|id: &str| qualify(id, machine))
    }

    /// A qualified view back in its machine's own ids.
    pub fn localized(&self, machine: Option<&str>) -> Self {
        self.mapped(&|id: &str| local(id, machine).to_owned())
    }

    fn mapped(&self, map: &impl Fn(&str) -> String) -> Self {
        let mut document = self.clone();
        for space in &mut document.spaces {
            space.id = map(&space.id);
            for tab in &mut space.tabs {
                tab.id = map(&tab.id);
                map_node(&mut tab.root, map);
            }
        }
        document
    }

    pub fn space(&self, id: &str) -> Option<&Space> {
        self.spaces.iter().find(|space| space.id == id)
    }

    pub fn tab(&self, id: &str) -> Option<&Tab> {
        self.spaces
            .iter()
            .flat_map(|space| &space.tabs)
            .find(|tab| tab.id == id)
    }

    fn tab_mut(&mut self, id: &str) -> Option<&mut Tab> {
        self.spaces
            .iter_mut()
            .flat_map(|space| &mut space.tabs)
            .find(|tab| tab.id == id)
    }

    /// The tab holding node `id`.
    pub fn tab_of(&self, id: &str) -> Option<&Tab> {
        self.spaces
            .iter()
            .flat_map(|space| &space.tabs)
            .find(|tab| tab.root.find(id).is_some())
    }

    fn tab_of_mut(&mut self, id: &str) -> Option<&mut Tab> {
        self.spaces
            .iter_mut()
            .flat_map(|space| &mut space.tabs)
            .find(|tab| tab.root.find(id).is_some())
    }

    /// The pane showing `terminal`.
    pub fn pane_of(&self, terminal: &str) -> Option<&Node> {
        self.spaces
            .iter()
            .flat_map(|space| &space.tabs)
            .flat_map(|tab| tab.root.panes())
            .find(|pane| pane.terminal() == Some(terminal))
    }

    /// A new space with one tab showing one terminal, after the others.
    pub fn add_space(&mut self, space: Space) {
        self.spaces.push(space);
    }

    /// A tab added to space `space`, after its others.
    pub fn add_tab(&mut self, space: &str, tab: Tab) -> Result<(), EditError> {
        let space = self
            .spaces
            .iter_mut()
            .find(|candidate| candidate.id == space)
            .ok_or_else(|| EditError::NotFound(space.to_owned()))?;
        space.tabs.push(tab);
        Ok(())
    }

    /// Splits pane `target` with `new`.
    pub fn split(
        &mut self,
        target: &str,
        axis: Axis,
        new: Node,
        container_id: String,
    ) -> Result<(), EditError> {
        let tab = self
            .tab_of_mut(target)
            .ok_or_else(|| EditError::NotFound(target.to_owned()))?;
        tab.root
            .split(target, axis, new, container_id)
            .then_some(())
            .ok_or_else(|| EditError::NotFound(target.to_owned()))
    }

    /// Closes pane `id`: its tab closes with its last pane, the space with
    /// its last tab.
    pub fn close_pane(&mut self, id: &str) -> Result<Closed, EditError> {
        let tab = self
            .tab_of_mut(id)
            .ok_or_else(|| EditError::NotFound(id.to_owned()))?;
        let removed = tab
            .root
            .remove(id)
            .ok_or_else(|| EditError::NotFound(id.to_owned()))?;
        let terminals = removed.terminals();
        if !tab.root.panes().is_empty() {
            return Ok(Closed {
                terminals,
                ..Closed::default()
            });
        }
        let tab_id = tab.id.clone();
        let mut closed = self.close_tab(&tab_id)?;
        closed.terminals.splice(0..0, terminals);
        Ok(closed)
    }

    /// Closes tab `id` and its terminals; the space closes with its last tab.
    pub fn close_tab(&mut self, id: &str) -> Result<Closed, EditError> {
        let at = self
            .spaces
            .iter()
            .position(|space| space.tabs.iter().any(|tab| tab.id == id))
            .ok_or_else(|| EditError::NotFound(id.to_owned()))?;
        let space = &mut self.spaces[at];
        let index = space
            .tabs
            .iter()
            .position(|tab| tab.id == id)
            .expect("the tab");
        let removed = space.tabs.remove(index);
        let empty = space.tabs.is_empty();
        if empty {
            self.spaces.remove(at);
        }
        Ok(Closed {
            terminals: removed.root.terminals(),
            tab: true,
            space: empty,
        })
    }

    /// Closes space `id` and every terminal of its tabs.
    pub fn close_space(&mut self, id: &str) -> Result<Closed, EditError> {
        let at = self
            .spaces
            .iter()
            .position(|space| space.id == id)
            .ok_or_else(|| EditError::NotFound(id.to_owned()))?;
        let removed = self.spaces.remove(at);
        Ok(Closed {
            terminals: removed
                .tabs
                .iter()
                .flat_map(|tab| tab.root.terminals())
                .collect(),
            tab: !removed.tabs.is_empty(),
            space: true,
        })
    }

    /// Moves pane `source` beside `target` on `edge`, or swaps the two
    /// without one. Both stay in their tab.
    pub fn move_pane(
        &mut self,
        source: &str,
        target: &str,
        edge: Option<Edge>,
        container_id: String,
    ) -> Result<(), EditError> {
        if source == target {
            return Ok(());
        }
        let tab = self
            .tab_of_mut(source)
            .ok_or_else(|| EditError::NotFound(source.to_owned()))?;
        let root = &mut tab.root;
        if !root.find(source).is_some_and(Node::is_pane) {
            return Err(EditError::NotFound(source.to_owned()));
        }
        if !root.find(target).is_some_and(Node::is_pane) {
            return Err(EditError::OtherTab);
        }
        let Some(edge) = edge else {
            // Each takes the other's place; slots keep their sizes.
            let a = root.find(source).expect("source").clone();
            let b = root.find(target).expect("target").clone();
            const SWAPPING: &str = "\u{0}swapping";
            root.find_mut(source).expect("source").id = SWAPPING.into();
            *root.find_mut(target).expect("target") = Node {
                size: b.size.clone(),
                ..a.clone()
            };
            *root.find_mut(SWAPPING).expect("the source's slot") = Node { size: a.size, ..b };
            return Ok(());
        };
        let moved = root.remove(source).expect("source");
        let (axis, after) = match edge {
            Edge::Left => (Axis::Row, false),
            Edge::Right => (Axis::Row, true),
            Edge::Top => (Axis::Column, false),
            Edge::Bottom => (Axis::Column, true),
        };
        let mut moved = moved;
        moved.size = None;
        root.split(target, axis, moved, container_id);
        if !after {
            // split puts it after the target: swap the two siblings.
            if let Some(parent) = root.parent_of(source).map(|parent| parent.id.clone())
                && let Some(children) = root.find_mut(&parent).and_then(Node::children_mut)
                && let Some(at) = children.iter().position(|child| child.id == source)
                && at > 0
            {
                children.swap(at, at - 1);
            }
        }
        Ok(())
    }

    /// Moves tab `id` to `index` (0 first) in its space.
    pub fn move_tab(&mut self, id: &str, index: usize) -> Result<(), EditError> {
        let space = self
            .spaces
            .iter_mut()
            .find(|space| space.tabs.iter().any(|tab| tab.id == id))
            .ok_or_else(|| EditError::NotFound(id.to_owned()))?;
        let from = space
            .tabs
            .iter()
            .position(|tab| tab.id == id)
            .expect("the tab");
        let tab = space.tabs.remove(from);
        let to = index.min(space.tabs.len());
        space.tabs.insert(to, tab);
        Ok(())
    }

    /// Moves space `id` to `index` (0 first).
    pub fn move_space(&mut self, id: &str, index: usize) -> Result<(), EditError> {
        let from = self
            .spaces
            .iter()
            .position(|space| space.id == id)
            .ok_or_else(|| EditError::NotFound(id.to_owned()))?;
        let space = self.spaces.remove(from);
        let to = index.min(self.spaces.len());
        self.spaces.insert(to, space);
        Ok(())
    }

    /// Renames a space or a tab.
    pub fn rename(&mut self, id: &str, name: &str) -> Result<(), EditError> {
        if let Some(space) = self.spaces.iter_mut().find(|space| space.id == id) {
            space.name = name.to_owned();
            return Ok(());
        }
        let tab = self
            .tab_mut(id)
            .ok_or_else(|| EditError::NotFound(id.to_owned()))?;
        tab.name = name.to_owned();
        Ok(())
    }
}

impl Space {
    /// A space with one tab of one pane, as the app makes one.
    pub fn new(id: &str, name: &str, folder: &str, tab: Tab) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            folder: folder.to_owned(),
            tabs: vec![tab],
            rest: Map::new(),
        }
    }
}

impl Tab {
    /// A tab of one pane: its root a row named like the tab, as the app's
    /// `Tab::new`.
    pub fn new(id: &str, name: &str, pane: &str, terminal: &str) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            root: Node::container(id, Axis::Row, vec![Node::pane(pane, terminal)]),
            rest: Map::new(),
        }
    }
}

/// A fresh id, as the app makes them: `prefix` and 32 random hex digits,
/// never a per-screen counter. Prefixes: `p` a pane, `s` a split, `t` a
/// tab, `w` a space.
pub fn fresh_id(prefix: &str) -> String {
    use std::hash::{BuildHasher, Hasher};
    let random = || {
        std::collections::hash_map::RandomState::new()
            .build_hasher()
            .finish()
    };
    format!("{prefix}{:016x}{:016x}", random(), random())
}

pub mod actor;
