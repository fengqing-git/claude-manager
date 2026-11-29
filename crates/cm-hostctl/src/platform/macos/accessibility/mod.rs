//! The interface tree through the Accessibility API (`AXUIElement`).

mod actions;
mod element;
mod node;
mod roots;
mod traverse;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::super::{
    ELEMENT_CAPACITY, ElementCache, ElementRef, Permission, PlatformError, TreeLimits, UiAction,
    UiNode, UiQuery, UiTarget,
};
use super::system;
use element::{AxFailure, Element};
use node::{Matcher, NodeInfo, NodeReader};
use traverse::{Expansion, Visited};

pub(super) use roots::{bring_to_front, minimized_windows, owner_at};

/// Most nodes one tree may hold, so its own elements never push each other out of the cache.
const MAX_TREE_NODES: usize = ELEMENT_CAPACITY / 2;
/// How much of an app a search looks through before giving up.
const SEARCH_NODES: usize = 5000;
const SEARCH_DEPTH: u32 = 64;
const MAX_FIND_RESULTS: usize = 500;
/// A walk returns what it has after this long, so a huge or slow app cannot stall a call.
const WALK_DEADLINE: Duration = Duration::from_secs(5);

type Walked = Visited<(Element, NodeInfo)>;

pub(super) struct Accessibility {
    elements: ElementCache<Element>,
    reader: NodeReader,
}

impl Accessibility {
    pub(super) fn new() -> Self {
        element::set_global_timeout();
        Self {
            elements: ElementCache::new(ELEMENT_CAPACITY),
            reader: NodeReader::new(),
        }
    }

    pub(super) fn tree(
        &mut self,
        target: &UiTarget,
        limits: TreeLimits,
    ) -> Result<Vec<UiNode>, PlatformError> {
        system::require_accessibility()?;
        let root = self.read_root(target, true)?;
        let max_nodes = limits.max_nodes.min(MAX_TREE_NODES);
        let visited = self.walk(root, limits.max_depth, max_nodes, true, |_| false);
        Ok(visited
            .into_iter()
            .fold(Published::default(), |mut published, node| {
                published.add(&mut self.elements, node);
                published
            })
            .nodes)
    }

    pub(super) fn find(
        &mut self,
        target: &UiTarget,
        query: &UiQuery,
        limit: usize,
    ) -> Result<Vec<UiNode>, PlatformError> {
        system::require_accessibility()?;
        let limit = limit.clamp(1, MAX_FIND_RESULTS);
        let matcher = Matcher::new(query);
        let root = self.read_root(target, false)?;
        let mut found = usize::from(matcher.matches(&root.1));
        let visited = self.walk(root, SEARCH_DEPTH, SEARCH_NODES, false, |children| {
            found += children
                .iter()
                .filter(|(_, info)| matcher.matches(info))
                .count();
            found >= limit
        });
        Ok(self.publish_matches(visited, &matcher, limit))
    }

    pub(super) fn act(
        &mut self,
        element: ElementRef,
        action: &UiAction,
    ) -> Result<(), PlatformError> {
        system::require_accessibility()?;
        let handle = self
            .elements
            .get(element)
            .cloned()
            .ok_or(PlatformError::ElementGone(element.0))?;
        let result = match actions::perform(&handle, element.0, action) {
            // Whatever went wrong, an element whose app has quit is simply gone.
            Err(_) if !handle.is_app_alive() => Err(PlatformError::ElementGone(element.0)),
            result => result,
        };
        if let Err(PlatformError::ElementGone(_)) = result {
            self.elements.remove(element);
        }
        result
    }

    fn read_root(
        &self,
        target: &UiTarget,
        include_actions: bool,
    ) -> Result<(Element, NodeInfo), PlatformError> {
        let root = roots::root(target)?;
        match self.reader.read(&root, include_actions) {
            Ok(info) => Ok((root, info)),
            Err(AxFailure::Disabled) => {
                Err(PlatformError::PermissionDenied(Permission::Accessibility))
            }
            Err(AxFailure::NotResponding) => Err(PlatformError::Failed(
                "the app is not responding to Accessibility requests".to_owned(),
            )),
            Err(_) => Err(PlatformError::NotFound(
                "that app or window in the Accessibility tree".to_owned(),
            )),
        }
    }

    /// Walks below `root`. `is_enough` sees each batch of children and ends the walk early.
    fn walk(
        &self,
        root: (Element, NodeInfo),
        max_depth: u32,
        max_nodes: usize,
        is_tree: bool,
        mut is_enough: impl FnMut(&[(Element, NodeInfo)]) -> bool,
    ) -> Vec<Walked> {
        let deadline = Instant::now() + WALK_DEADLINE;
        traverse::walk(root, max_depth, max_nodes, |(element, info), _, room| {
            if Instant::now() >= deadline {
                tracing::debug!("interface walk hit its deadline");
                return Expansion {
                    children: Vec::new(),
                    is_last: true,
                };
            }
            if is_tree && is_closed_menu(info) {
                return Expansion::children(Vec::new());
            }
            let (children, is_stalled) = self.children(element, info, room, is_tree);
            let is_last = is_stalled || is_enough(&children);
            Expansion { children, is_last }
        })
    }

    /// Readable children of an element, and whether the app stopped answering.
    fn children(
        &self,
        element: &Element,
        info: &NodeInfo,
        room: usize,
        include_actions: bool,
    ) -> (Vec<(Element, NodeInfo)>, bool) {
        let handles = match element.elements("AXChildren", room) {
            Ok(handles) => handles,
            Err(AxFailure::NotResponding) => return (Vec::new(), true),
            Err(_) => return (Vec::new(), false),
        };
        let mut children = Vec::with_capacity(handles.len());
        for child in handles {
            match self.reader.read(&child, include_actions) {
                Ok(child_info) => children.push((child, child_info)),
                Err(AxFailure::NotResponding) => return (children, true),
                Err(_) => {}
            }
        }
        if info.role == "AXApplication" {
            // Menu bar extras (status items) are not among the children; menu bar apps
            // live there.
            if let Ok(Some(extras)) = element
                .attribute("AXExtrasMenuBar")
                .map(|value| value.as_deref().and_then(Element::from_value))
                && let Ok(extras_info) = self.reader.read(&extras, include_actions)
            {
                children.push((extras, extras_info));
            }
            // Windows before the menu bars, so a node budget goes to what is on screen.
            children.sort_by_key(|(_, child)| child.role == "AXMenuBar");
        }
        (children, false)
    }

    fn publish_matches(
        &mut self,
        visited: Vec<Walked>,
        matcher: &Matcher,
        limit: usize,
    ) -> Vec<UiNode> {
        let mut parents: HashMap<usize, ElementRef> = HashMap::new();
        let mut nodes = Vec::new();
        for index in 0..visited.len() {
            if nodes.len() >= limit {
                break;
            }
            let (handle, info) = &visited[index].node;
            if !matcher.matches(info) {
                continue;
            }
            let parent = visited[index].parent.map(|parent_index| {
                *parents
                    .entry(parent_index)
                    .or_insert_with(|| self.elements.insert(visited[parent_index].node.0.clone()))
            });
            let mut info = info.clone();
            info.actions = handle.actions().unwrap_or_default();
            let element = self.elements.insert(handle.clone());
            nodes.push(ui_node(element, parent, visited[index].depth, info));
        }
        nodes
    }
}

/// Menus are part of the tree only while open; closed ones would fill a tree with every
/// menu item of the app. Searches still look inside them.
fn is_closed_menu(info: &NodeInfo) -> bool {
    matches!(info.role.as_str(), "AXMenuBarItem" | "AXMenuItem") && !info.is_selected
}

/// Turns walked nodes into tool nodes, caching each element. Parents come before children.
#[derive(Default)]
struct Published {
    refs: Vec<ElementRef>,
    nodes: Vec<UiNode>,
}

impl Published {
    fn add(&mut self, elements: &mut ElementCache<Element>, visited: Walked) {
        let (handle, info) = visited.node;
        let element = elements.insert(handle);
        let parent = visited
            .parent
            .and_then(|index| self.refs.get(index).copied());
        self.refs.push(element);
        self.nodes
            .push(ui_node(element, parent, visited.depth, info));
    }
}

fn ui_node(element: ElementRef, parent: Option<ElementRef>, depth: u32, info: NodeInfo) -> UiNode {
    UiNode {
        element,
        parent,
        depth,
        role: info.role,
        name: info.name,
        value: info.value,
        description: info.description,
        bounds: info.bounds,
        is_enabled: info.is_enabled,
        is_focused: info.is_focused,
        is_selected: info.is_selected,
        actions: info.actions,
    }
}
