import { useEffect, useMemo, useState } from 'react';
import type { Key } from 'react-aria-components';
import type { InstanceId } from '@/ipc/types';
import { setFolded, setProjectOpen, useSidebarStore } from './sidebarStore';
import { projectRowKey, type SidebarNode, type SidebarTree } from './sidebarTree';

/** Projects open until the person says otherwise: the most recently used few. */
export const OPEN_BY_DEFAULT = 5;

/** Projects that came open by themselves, by account, while the app runs. */
const openedByAccount = new Map<InstanceId, Set<string>>();

/** For tests: as when the app opens. */
export function forgetOpenedProjects(): void {
  openedByAccount.clear();
}

const NO_CHOICES: Readonly<Record<string, boolean>> = {};
const NO_FOLDS: Readonly<Record<string, true>> = {};
const NO_SEARCH_FOLDS: ReadonlySet<string> = new Set();

export interface SidebarExpansion {
  expandedKeys: ReadonlySet<Key>;
  onExpandedChange(keys: Set<Key>): void;
  isProjectOpen(project: string): boolean;
  isOpen(key: string): boolean;
  toggleProject(project: string): void;
  /** Opens the project and these rows in it, folded for good or in this search. */
  unfold(project: string | null, rows: readonly string[]): void;
}

function holds(node: SidebarNode, key: string | null): boolean {
  return key !== null && (node.key === key || node.children.some((child) => holds(child, key)));
}

/**
 * Which projects and conversations show what is in them. The person's choice is kept; a project
 * they never chose for opens when it is among the most recent or holds the conversation on screen,
 * and stays open while the app runs, so the rows under it never shift by themselves. While
 * searching, everything that matched is out in the open, and what the person folds then lasts only
 * as long as that search: the folds they keep are left as they were.
 */
export function useSidebarExpansion(
  account: InstanceId,
  tree: SidebarTree,
  current: string | null,
  query: string,
): SidebarExpansion {
  const choices = useSidebarStore((state) => state.projects[account] ?? NO_CHOICES);
  const folds = useSidebarStore((state) => state.folded[account] ?? NO_FOLDS);
  const isSearching = query.trim() !== '';
  const [searchFolds, setSearchFolds] = useState<{ query: string; keys: ReadonlySet<string> }>({
    query: '',
    keys: new Set(),
  });
  const folded = searchFolds.query === query ? searchFolds.keys : NO_SEARCH_FOLDS;
  const foldInSearch = (key: string, isFolded: boolean) => {
    const keys = new Set(folded);
    if (isFolded) keys.add(key);
    else keys.delete(key);
    setSearchFolds({ query, keys });
  };

  const openProjects = useMemo(() => {
    const opened = openedByAccount.get(account);
    const open = new Set<string>();
    tree.projects.forEach((project, index) => {
      const chosen = choices[project.key];
      const isOpen = isSearching
        ? !folded.has(projectRowKey(project.key))
        : (chosen ??
          (index < OPEN_BY_DEFAULT ||
            opened?.has(project.key) ||
            project.roots.some((node) => holds(node, current))));
      if (isOpen) open.add(project.key);
    });
    return open;
  }, [account, tree.projects, choices, current, isSearching, folded]);

  // Until the daemon's list is in, any folder with a tab passes for a recent one.
  const isListed = tree.projects.some((project) => project.updatedAt > 0);

  useEffect(() => {
    if (isSearching || !isListed) return;
    const opened = openedByAccount.get(account) ?? new Set<string>();
    openedByAccount.set(account, opened);
    for (const project of openProjects) {
      if (choices[project] === undefined) opened.add(project);
    }
  }, [account, choices, openProjects, isSearching, isListed]);

  const expandedKeys = useMemo(() => {
    const keys = new Set<Key>();
    for (const project of openProjects) keys.add(projectRowKey(project));
    for (const node of tree.byKey.values()) {
      if (node.children.length === 0) continue;
      const isOpen = isSearching ? !folded.has(node.key) : !folds[node.key];
      if (isOpen) keys.add(node.key);
    }
    return keys;
  }, [openProjects, tree.byKey, folds, isSearching, folded]);

  const setOpen = (key: string, isOpen: boolean, save: () => void) => {
    if (isSearching) foldInSearch(key, !isOpen);
    else save();
  };

  return {
    expandedKeys,
    onExpandedChange: (keys) => {
      for (const project of tree.projects) {
        const key = projectRowKey(project.key);
        if (keys.has(key) !== expandedKeys.has(key)) {
          setOpen(key, keys.has(key), () => setProjectOpen(account, project.key, keys.has(key)));
        }
      }
      for (const node of tree.byKey.values()) {
        if (node.children.length === 0) continue;
        if (keys.has(node.key) !== expandedKeys.has(node.key)) {
          const isOpen = keys.has(node.key);
          setOpen(node.key, isOpen, () => setFolded(account, node.key, !isOpen));
        }
      }
    },
    isProjectOpen: (project) => openProjects.has(project),
    isOpen: (key) => expandedKeys.has(key),
    toggleProject: (project) => {
      const isOpen = !openProjects.has(project);
      setOpen(projectRowKey(project), isOpen, () => setProjectOpen(account, project, isOpen));
    },
    unfold: (project, rows) => {
      if (project !== null && choices[project] === false) setProjectOpen(account, project, true);
      for (const key of rows) if (folds[key]) setFolded(account, key, false);
      const shown = new Set(project === null ? rows : [projectRowKey(project), ...rows]);
      const keys = new Set([...folded].filter((key) => !shown.has(key)));
      if (keys.size < folded.size) setSearchFolds({ query, keys });
    },
  };
}
