// The account's current folder in the list: the row that stands for it, and what just opened there.
import { useEffect, useRef } from 'react';
import {
  type CurrentFolder,
  forgetOpenedTab,
  useOpenedTab,
} from '@/features/workspace/currentFolder';
import { projectKey } from './projectPaths';
import { descendants, isTaskRow, type SidebarTree, tabsOf } from './sidebarTree';
import type { SidebarExpansion } from './useSidebarExpansion';

/**
 * The project whose row stands for the account's current folder: the one new conversations open
 * in. A key no row has when the list does not show that folder.
 */
export function currentProjectKey(
  folder: CurrentFolder,
  tree: SidebarTree,
  /** The row on screen. */
  current: string | null,
  /** The account's "This computer" folder, once it has one. */
  thisComputer: string | null,
): string | null {
  if (folder.kind !== 'project') return thisComputer && projectKey(thisComputer);
  const key = projectKey(folder.path);
  if (tree.projects.some((project) => project.key === key)) return key;
  // The index may file the conversation on screen under another spelling of its folder.
  const onScreen = current === null ? undefined : tree.byKey.get(current);
  const isOnScreen =
    onScreen !== undefined &&
    !isTaskRow(onScreen) &&
    tabsOf(onScreen).some((tab) => projectKey(tab.cwd) === key);
  return isOnScreen ? onScreen.project : key;
}

/**
 * The project a conversation or shell just opened in unfolds, and what it is nested under, for its
 * row to come into sight (`useCurrentInSight`). Once only: folding them again is up to the person.
 */
export function useOpenedInSight({
  slot,
  tree,
  current,
  expansion,
}: {
  slot: number;
  tree: SidebarTree;
  current: string | null;
  expansion: SidebarExpansion;
}): void {
  const opened = useOpenedTab(slot);
  const node = opened === null || current === null ? undefined : tree.byKey.get(current);
  const isListed = node !== undefined && !isTaskRow(node) && node.tab?.id === opened;
  const latest = useRef({ tree, expansion });
  latest.current = { tree, expansion };

  useEffect(() => {
    if (!isListed || current === null) return;
    const { tree, expansion } = latest.current;
    // None for a pinned one, whose row is with the pinned.
    const project = tree.projects.find(({ roots }) =>
      roots.some((root) => [root, ...descendants(root)].some((row) => row.key === current)),
    );
    const above: string[] = [];
    for (let at = tree.parentOf.get(current); at !== undefined; at = tree.parentOf.get(at)) {
      above.push(at);
    }
    expansion.unfold(project?.key ?? null, above);
    forgetOpenedTab(slot);
  }, [isListed, current, slot]);
}
