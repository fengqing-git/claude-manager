// An account's tabs as the list nests them: a sub-session sits under the conversation it was
// started from. The store keeps one flat order per account, each subtree right after its root,
// so walking the order visits the tree depth first.

export interface Linked {
  id: string;
  parent?: string;
}

export interface TreeNode<T extends Linked> {
  tab: T;
  /** 1 for a conversation at the top of the list. */
  level: number;
  children: TreeNode<T>[];
}

/** The parent a tab hangs under in this list: none when it names one that is not here. */
export function parentIn<T extends Linked>(tab: T, byId: ReadonlyMap<string, T>): string | null {
  return tab.parent !== undefined && tab.parent !== tab.id && byId.has(tab.parent)
    ? tab.parent
    : null;
}

/** The tabs in order, nested. A link that would make a loop counts as none. */
export function buildTree<T extends Linked>(tabs: readonly T[]): TreeNode<T>[] {
  const byId = new Map(tabs.map((tab) => [tab.id, tab]));
  const nodes = new Map<string, TreeNode<T>>();
  for (const tab of tabs) nodes.set(tab.id, { tab, level: 1, children: [] });
  const roots: TreeNode<T>[] = [];
  for (const tab of tabs) {
    const node = nodes.get(tab.id) as TreeNode<T>;
    const parent = parentIn(tab, byId);
    const parentNode =
      parent !== null && !isAncestor(tab.id, parent, byId) ? nodes.get(parent) : null;
    if (parentNode) parentNode.children.push(node);
    else roots.push(node);
  }
  const setLevels = (list: TreeNode<T>[], level: number) => {
    for (const node of list) {
      node.level = level;
      setLevels(node.children, level + 1);
    }
  };
  setLevels(roots, 1);
  return roots;
}

/** Whether `ancestor` is `id` or one of the tabs `id` hangs under. */
export function isAncestor<T extends Linked>(
  ancestor: string,
  id: string,
  byId: ReadonlyMap<string, T>,
): boolean {
  const seen = new Set<string>();
  let current: string | null = id;
  while (current !== null && !seen.has(current)) {
    if (current === ancestor) return true;
    seen.add(current);
    const tab = byId.get(current);
    current = tab ? parentIn(tab, byId) : null;
  }
  return false;
}

/** Every tab under `id`, at any depth, in the list's order. */
export function descendantsOf<T extends Linked>(tabs: readonly T[], id: string): T[] {
  const byId = new Map(tabs.map((tab) => [tab.id, tab]));
  return tabs.filter((tab) => tab.id !== id && isAncestor(id, tab.id, byId));
}

/** How many levels down a tab sits: 1 at the top. */
export function depthOf<T extends Linked>(tabs: readonly T[], id: string): number {
  const byId = new Map(tabs.map((tab) => [tab.id, tab]));
  const seen = new Set<string>();
  let depth = 0;
  let current: string | null = byId.has(id) ? id : null;
  while (current !== null && !seen.has(current)) {
    seen.add(current);
    depth += 1;
    const tab = byId.get(current);
    current = tab ? parentIn(tab, byId) : null;
  }
  return depth;
}
