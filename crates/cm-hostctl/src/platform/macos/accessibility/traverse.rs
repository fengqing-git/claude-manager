//! Which part of an element tree a request covers.
//!
//! The walk is breadth first, so a node budget shows the top of every branch instead of the
//! depths of the first one, and the result comes back in pre-order (each parent followed by
//! its subtree) so it reads like an outline.

/// A node the walk kept, with its parent's position in the same result.
#[derive(Debug)]
pub(super) struct Visited<N> {
    pub(super) node: N,
    pub(super) parent: Option<usize>,
    pub(super) depth: u32,
}

/// What expanding one node produced.
pub(super) struct Expansion<N> {
    pub(super) children: Vec<N>,
    /// Keep these children but expand nothing more.
    pub(super) is_last: bool,
}

impl<N> Expansion<N> {
    pub(super) fn children(children: Vec<N>) -> Self {
        Self {
            children,
            is_last: false,
        }
    }
}

/// Walks from `root` down to `max_depth` (the root is depth 0), keeping at most `max_nodes`.
/// `expand` gets a node, its depth and how many more nodes fit.
pub(super) fn walk<N>(
    root: N,
    max_depth: u32,
    max_nodes: usize,
    mut expand: impl FnMut(&N, u32, usize) -> Expansion<N>,
) -> Vec<Visited<N>> {
    let max_nodes = max_nodes.max(1);
    let mut visited = vec![Visited {
        node: root,
        parent: None,
        depth: 0,
    }];
    let mut next = 0;
    while next < visited.len() && visited.len() < max_nodes {
        let depth = visited[next].depth;
        if depth < max_depth {
            let room = max_nodes - visited.len();
            let expansion = expand(&visited[next].node, depth, room);
            for child in expansion.children.into_iter().take(room) {
                visited.push(Visited {
                    node: child,
                    parent: Some(next),
                    depth: depth + 1,
                });
            }
            if expansion.is_last {
                break;
            }
        }
        next += 1;
    }
    pre_order(visited)
}

fn pre_order<N>(visited: Vec<Visited<N>>) -> Vec<Visited<N>> {
    let mut children: Vec<Vec<usize>> = (0..visited.len()).map(|_| Vec::new()).collect();
    for (index, node) in visited.iter().enumerate() {
        if let Some(parent) = node.parent {
            children[parent].push(index);
        }
    }
    let mut order = Vec::with_capacity(visited.len());
    let mut stack = vec![0];
    while let Some(index) = stack.pop() {
        order.push(index);
        stack.extend(children[index].iter().rev());
    }
    let mut position = vec![0; visited.len()];
    for (new, &old) in order.iter().enumerate() {
        position[old] = new;
    }
    let mut slots: Vec<Option<Visited<N>>> = visited.into_iter().map(Some).collect();
    order
        .iter()
        .filter_map(|&old| slots[old].take())
        .map(|mut node| {
            node.parent = node.parent.map(|parent| position[parent]);
            node
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1 ─┬─ 2 ─┬─ 4
    ///    │     └─ 5 ── 7
    ///    └─ 3 ─── 6
    fn children_of(node: u32) -> Vec<u32> {
        match node {
            1 => vec![2, 3],
            2 => vec![4, 5],
            3 => vec![6],
            5 => vec![7],
            _ => Vec::new(),
        }
    }

    fn walk_tree(max_depth: u32, max_nodes: usize) -> Vec<(u32, Option<u32>, u32)> {
        let visited = walk(1, max_depth, max_nodes, |&node, _, _| {
            Expansion::children(children_of(node))
        });
        visited
            .iter()
            .map(|node| {
                let parent = node.parent.map(|index| visited[index].node);
                (node.node, parent, node.depth)
            })
            .collect()
    }

    #[test]
    fn lists_the_whole_tree_in_pre_order() {
        assert_eq!(
            walk_tree(10, 100),
            [
                (1, None, 0),
                (2, Some(1), 1),
                (4, Some(2), 2),
                (5, Some(2), 2),
                (7, Some(5), 3),
                (3, Some(1), 1),
                (6, Some(3), 2),
            ]
        );
    }

    #[test]
    fn spends_a_node_budget_breadth_first() {
        let nodes: Vec<u32> = walk_tree(10, 5).iter().map(|node| node.0).collect();
        assert_eq!(nodes, [1, 2, 4, 5, 3]);
    }

    #[test]
    fn stops_at_the_depth_limit() {
        let nodes: Vec<u32> = walk_tree(1, 100).iter().map(|node| node.0).collect();
        assert_eq!(nodes, [1, 2, 3]);
        assert_eq!(walk_tree(0, 100), [(1, None, 0)]);
    }

    #[test]
    fn keeps_the_children_of_the_last_expansion() {
        let visited = walk(1, 10, 100, |&node, _, _| Expansion {
            children: children_of(node),
            is_last: node == 2,
        });
        let nodes: Vec<u32> = visited.iter().map(|node| node.node).collect();
        assert_eq!(nodes, [1, 2, 4, 5, 3]);
    }
}
