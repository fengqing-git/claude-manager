// The list keeps its order while the person is at it, so that what they are about to choose does
// not move away under the pointer or the keyboard. Only the order waits: what is said of each row
// is as it is now, a conversation new since comes in where it belongs, one gone is gone.
import { useEffect, useMemo, useReducer, useRef } from 'react';
import type { ConversationIndex } from '@/ipc/types';
import { isAtList, onListLeft } from './atList';
import { isTaskRow, type ProjectGroup, type SidebarNode, type SidebarTree } from './sidebarTree';

/** `now` as `before` had them; one that was not there comes after the one it follows in `now`. */
function asBefore<T>(now: readonly T[], placeOf: (item: T) => number | undefined): T[] {
  const places = new Map(now.map((item) => [item, placeOf(item)]));
  const kept = now
    .filter((item) => places.get(item) !== undefined)
    .sort((one, other) => (places.get(one) ?? 0) - (places.get(other) ?? 0));
  if (kept.length === 0) return [...now];
  now.forEach((item, at) => {
    if (places.get(item) !== undefined) return;
    const previous = now[at - 1];
    kept.splice(previous === undefined ? 0 : kept.indexOf(previous) + 1, 0, item);
  });
  return kept;
}

const isSame = <T>(one: readonly T[], other: readonly T[]) =>
  one.every((item, at) => item === other[at]);

const tabOf = (node: SidebarNode) => (isTaskRow(node) ? null : (node.tab?.id ?? null));

/** A new conversation's row goes by its session once it has one; its tab stays the same. */
function rootsAsBefore(now: ProjectGroup, before: ProjectGroup | undefined): ProjectGroup {
  if (!before) return now;
  const listed = new Set(now.roots.map((node) => node.key));
  const places = new Map<string, number>();
  before.roots.forEach((node, at) => {
    const tab = tabOf(node);
    if (listed.has(node.key)) places.set(node.key, at);
    else if (tab) places.set(tab, at);
  });
  const roots = asBefore(
    now.roots,
    (node) => places.get(node.key) ?? places.get(tabOf(node) ?? ''),
  );
  return isSame(roots, now.roots) ? now : { ...now, roots };
}

/**
 * `now` with every row where `before` had it: the folders, unless `keepsFolders` is false, and the
 * conversations at the top of each. `now` itself when that is its own order.
 */
export function inOrderOf(
  now: SidebarTree,
  before: SidebarTree,
  { keepsFolders }: { keepsFolders: boolean },
): SidebarTree {
  const was = new Map(before.projects.map((project, at) => [project.key, { project, at }]));
  const settled = now.projects.map((project) =>
    rootsAsBefore(project, was.get(project.key)?.project),
  );
  const projects = keepsFolders
    ? asBefore(settled, (project) => was.get(project.key)?.at)
    : settled;
  return isSame(projects, now.projects) ? now : { ...now, projects };
}

export interface HeldOrder {
  tree: SidebarTree;
  /** The order waits for the person to leave the list. */
  isHeld: boolean;
}

/** The tree for the list to show: in the order it stands in while the person is at it. */
export function useHeldOrder(now: SidebarTree, index: ConversationIndex | null): HeldOrder {
  const shown = useRef<{ tree: SidebarTree; isArranged: boolean } | null>(null);
  const [left, leave] = useReducer((times: number) => times + 1, 0);
  // Folders the person arranged move only when they move them, which shows at once.
  const isArranged = index?.isArranged === true;

  // biome-ignore lint/correctness/useExhaustiveDependencies: looked at again once the person left
  const tree = useMemo(() => {
    const before = shown.current;
    if (!before || !isAtList()) return now;
    return inOrderOf(now, before.tree, { keepsFolders: !isArranged && !before.isArranged });
  }, [now, isArranged, left]);

  // Before the list was read there is no order to keep.
  useEffect(() => {
    shown.current = index ? { tree, isArranged } : null;
  }, [tree, isArranged, index]);

  const isHeld = tree !== now;
  useEffect(() => (isHeld ? onListLeft(leave) : undefined), [isHeld]);
  return { tree, isHeld };
}
