//! Walking the control view, one cross-process call per parent.

#![allow(unsafe_code)]

use std::time::Instant;

use windows::Win32::UI::Accessibility::{IUIAutomationElement, TreeScope_Children};

use super::{Client, failure};
use crate::platform::PlatformError;

pub(super) struct Visit {
    pub(super) element: IUIAutomationElement,
    /// Index of the parent in the visit list.
    pub(super) parent: Option<usize>,
    pub(super) depth: u32,
}

/// How far a walk may go.
pub(super) struct Bounds {
    pub(super) max_depth: u32,
    pub(super) max_visits: usize,
    pub(super) deadline: Instant,
}

/// Breadth-first from `roots`, so a visit limit keeps the top of every branch instead of
/// one deep corner. Calls `on_visit` for each element in that order and stops when it
/// returns false. Each parent's children (with their properties) come in one call.
pub(super) fn breadth_first(
    client: &Client,
    roots: Vec<IUIAutomationElement>,
    bounds: &Bounds,
    mut on_visit: impl FnMut(&Visit) -> bool,
) -> Result<Vec<Visit>, PlatformError> {
    // Visits are appended in breadth-first order, so the list doubles as the queue.
    let mut visits: Vec<Visit> = Vec::new();
    let mut add = |visits: &mut Vec<Visit>, visit: Visit| {
        let keep_going = on_visit(&visit);
        visits.push(visit);
        keep_going && visits.len() < bounds.max_visits
    };
    for root in roots {
        let visit = Visit {
            element: root,
            parent: None,
            depth: 0,
        };
        if !add(&mut visits, visit) {
            return Ok(visits);
        }
    }
    let mut index = 0;
    while index < visits.len() {
        let depth = visits[index].depth;
        let parent = index;
        index += 1;
        if depth >= bounds.max_depth {
            continue;
        }
        if Instant::now() >= bounds.deadline {
            return Err(PlatformError::Failed(
                "reading the interface took too long; ask for a smaller depth or a single \
                 window"
                    .to_owned(),
            ));
        }
        for child in children(client, &visits[parent].element)? {
            let visit = Visit {
                element: child,
                parent: Some(parent),
                depth: depth + 1,
            };
            if !add(&mut visits, visit) {
                return Ok(visits);
            }
        }
    }
    Ok(visits)
}

fn children(
    client: &Client,
    parent: &IUIAutomationElement,
) -> Result<Vec<IUIAutomationElement>, PlatformError> {
    // SAFETY: COM calls on live interfaces owned by this thread.
    let found =
        unsafe { parent.FindAllBuildCache(TreeScope_Children, &client.condition, &client.request) };
    let array = match found {
        Ok(array) => array,
        // A part of the interface that vanished meanwhile has no children to show.
        Err(error) if failure::is_gone(&error) => return Ok(Vec::new()),
        Err(error) => return Err(failure::from_com("reading the interface", &error, None)),
    };
    // SAFETY: as above.
    let length = unsafe { array.Length() }
        .map_err(|error| failure::from_com("reading the interface", &error, None))?;
    // SAFETY: indices are within the array's length.
    Ok((0..length)
        .filter_map(|index| unsafe { array.GetElement(index) }.ok())
        .collect())
}

/// Visit indices reordered depth-first (parents before children, siblings in order), the
/// order an indented tree reads in. `parents` comes from a breadth-first walk.
pub(super) fn depth_first_order(parents: &[Option<usize>]) -> Vec<usize> {
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); parents.len()];
    let mut roots = Vec::new();
    for (index, parent) in parents.iter().enumerate() {
        match parent {
            Some(parent) => children[*parent].push(index),
            None => roots.push(index),
        }
    }
    let mut order = Vec::with_capacity(parents.len());
    let mut stack: Vec<usize> = roots.into_iter().rev().collect();
    while let Some(index) = stack.pop() {
        order.push(index);
        stack.extend(children[index].iter().rev());
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reorders_breadth_first_visits_depth_first() {
        // Breadth-first: 0 root, 1 and 2 its children, 3 child of 1, 4 child of 2,
        // 5 child of 1, 6 a second root.
        let parents = [None, Some(0), Some(0), Some(1), Some(2), Some(1), None];
        assert_eq!(depth_first_order(&parents), [0, 1, 3, 5, 2, 4, 6]);
        assert!(depth_first_order(&[]).is_empty());
    }
}
