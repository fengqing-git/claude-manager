//! The pages a list goes out in, each within [`limits::LIST_PAGE_BYTES`] as JSON: `list.get`'s
//! projects then rows, in order, cut wherever a page fills, and `list.rows`' top-level
//! conversations of one project with what hangs under each.

use cm_remote::api::{AccountList, ListRows, limits};

use super::build::Built;

/// What a page's envelope holds beside its items: the account, the summary and the cursor.
const ENVELOPE_BYTES: usize = 1024;

/// One thing `list.get` gives, in its order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Item {
    Project(usize),
    Row(usize),
}

/// Everything `list.get` gives of `built`, in order: the projects, the pinned conversations
/// with what hangs under them, then each project's first `rows` top-level conversations with
/// theirs.
pub(crate) fn items(built: &Built, rows: u32) -> Vec<Item> {
    let mut items: Vec<Item> = (0..built.projects.len()).map(Item::Project).collect();
    for pinned in &built.pinned {
        items.extend(built.subtree(*pinned).into_iter().map(Item::Row));
    }
    let rows = usize::try_from(rows).unwrap_or(usize::MAX);
    for project in &built.projects {
        let Some(roots) = built.roots.get(&project.id) else {
            continue;
        };
        for root in roots.iter().take(rows) {
            items.extend(built.subtree(*root).into_iter().map(Item::Row));
        }
    }
    items
}

fn size_of<T: serde::Serialize>(value: &T) -> usize {
    serde_json::to_vec(value).map_or(usize::MAX, |bytes| bytes.len() + 1)
}

/// The page of `items` from `from`, and where the next starts; the first page carries the
/// summary.
pub(crate) fn page(built: &Built, items: &[Item], from: usize) -> (AccountList, Option<usize>) {
    let mut page = AccountList {
        account: built.account,
        background: built.background,
        revision: built.revision,
        summary: (from == 0).then(|| built.summary.clone()),
        projects: Vec::new(),
        rows: Vec::new(),
        next: None,
    };
    let mut used = ENVELOPE_BYTES;
    let mut at = from;
    while let Some(item) = items.get(at) {
        let size = match item {
            Item::Project(index) => size_of(&built.projects[*index]),
            Item::Row(index) => size_of(&built.rows[*index]),
        };
        let is_empty = page.projects.is_empty() && page.rows.is_empty();
        if !is_empty && used.saturating_add(size) > limits::LIST_PAGE_BYTES {
            break;
        }
        used = used.saturating_add(size);
        match item {
            Item::Project(index) => page.projects.push(built.projects[*index].clone()),
            Item::Row(index) => page.rows.push(built.rows[*index].clone()),
        }
        at += 1;
    }
    let next = (at < items.len()).then_some(at);
    (page, next)
}

/// `list.rows` of `project`: top-level conversations from `offset`, at most `limit`, each with
/// what hangs under it; fewer when the answer would not fit, and of one conversation with more
/// sub-sessions than an answer holds, the first.
pub(crate) fn rows(built: &Built, project: &str, offset: u32, limit: u32) -> ListRows {
    let roots = built.roots.get(project).map(Vec::as_slice).unwrap_or(&[]);
    let offset = usize::try_from(offset).unwrap_or(usize::MAX);
    let limit = usize::try_from(limit).unwrap_or(usize::MAX);
    let mut answer = ListRows {
        project: project.to_owned(),
        revision: built.revision,
        rows: Vec::new(),
        next: None,
    };
    let mut used = ENVELOPE_BYTES;
    let mut at = offset;
    'roots: while at < roots.len() && at < offset.saturating_add(limit) {
        let subtree = built.subtree(roots[at]);
        let size: usize = subtree.iter().map(|row| size_of(&built.rows[*row])).sum();
        if at > offset && used.saturating_add(size) > limits::LIST_PAGE_BYTES {
            break;
        }
        for row in subtree {
            let size = size_of(&built.rows[row]);
            if used.saturating_add(size) > limits::LIST_PAGE_BYTES {
                at += 1;
                break 'roots;
            }
            used = used.saturating_add(size);
            answer.rows.push(built.rows[row].clone());
        }
        at += 1;
    }
    answer.next = (at < roots.len()).then(|| u32::try_from(at).ok()).flatten();
    answer
}
