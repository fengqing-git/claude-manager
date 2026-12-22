import { useMemo } from 'react';
import { useBothSides } from '@/features/accounts/startChoice/useBothSides';
import { openWorktreeTab, showWorktreeList } from '@/features/claudeChat/worktree/worktreeActions';
import { projectKey, projectNames } from '@/features/sidebar/projectPaths';
import { openTerminalTab } from '@/features/terminal/tabActions';
import { defaultFolderFor, useTerminalStore } from '@/features/terminal/terminalStore';
import { useFolders } from '@/ipc/queries';
import type { InstanceView, SessionKind } from '@/ipc/types';
import { baseName, isWithin } from '@/lib/paths';
import { useCurrentFolder } from './currentFolder';
import { useThisComputer } from './thisComputer';
import { useFolderPick } from './useFolderPick';

/**
 * Opening tabs for an account. What names no folder opens in the current one (`currentFolder.ts`):
 * a project, or "This computer", which needs none. A worktree needs a project: on "This computer"
 * it goes to the last one used, or one the person chooses, and so does a shell while nothing was
 * chosen or opened yet. The first tab beside an open 桌面版 asks first (`useBothSides`).
 */
export function useOpenTab(view: InstanceView) {
  const sides = useBothSides(view);
  const pickFolder = useFolderPick(view);
  const thisComputer = useThisComputer(view);
  const current = useCurrentFolder(view);
  const { data: folders } = useFolders();
  const recentFolders = useTerminalStore((state) => state.recentFolders);
  const { id, slot } = view.instance;

  return useMemo(() => {
    // Projects only: "This computer" has its own place in every menu.
    const shared = (folders ?? [])
      .filter(
        (folder) => folder.instances.includes(id) && folder.state === 'ok' && !folder.workspaceOf,
      )
      .map((folder) => folder.path);
    const visibleRecent = recentFolders.filter((path) =>
      shared.some((folder) => isWithin(path, folder)),
    );
    const defaultFolder =
      current.kind === 'project' ? current.path : defaultFolderFor(shared, recentFolders);

    // One path per folder: spelled two ways, it is not told apart from itself.
    const byKey = new Map(
      [...shared, ...visibleRecent, ...(defaultFolder ? [defaultFolder] : [])].map((path) => [
        projectKey(path),
        path,
      ]),
    );
    const names = projectNames([...byKey.values()]);

    const openIn = (kind: SessionKind, cwd: string) => openTerminalTab(slot, kind, cwd);

    /** Asks for a folder, shares it with this account if needed, and goes on there. */
    const inChosenFolder = async (open: (path: string) => void) => {
      const path = await pickFolder();
      if (path) open(path);
    };

    const chooseFolder = (kind: SessionKind = 'claude') =>
      inChosenFolder((path) => openIn(kind, path));

    /** In the current project, or the last one used; with none yet, the person chooses one. */
    const inDefaultFolder = (open: (path: string) => void) => {
      if (defaultFolder) open(defaultFolder);
      else void inChosenFolder(open);
    };

    const openThisComputer = async (kind: SessionKind) => {
      const path = await thisComputer();
      if (path) openIn(kind, path);
    };

    const openDefault = (kind: SessionKind) => {
      const isInProject =
        current.kind === 'project' || (current.kind === 'none' && kind === 'shell');
      if (isInProject) inDefaultFolder((path) => openIn(kind, path));
      else void openThisComputer(kind);
    };

    // The reminder comes before any folder is asked for.
    const gate = (open: () => void) => sides.beforeTab(open);

    return {
      /** False until shared folders are known, so nothing is offered that may change. */
      isReady: folders !== undefined,
      /** Where a new tab opens when nothing says otherwise. */
      current,
      /** The project a worktree is made in, and a shell opens in while nothing is current. */
      defaultFolder,
      recentFolders: visibleRecent,
      /** A folder's name, with the folder it is in when another the account has shares it. */
      nameOf: (path: string) => {
        const known = byKey.get(projectKey(path));
        const { name, hint } = (known && names.get(known)) || { name: baseName(path), hint: null };
        return hint ? `${name} · ${hint}` : name;
      },
      openIn: (kind: SessionKind, cwd: string) => gate(() => openIn(kind, cwd)),
      openDefault: (kind: SessionKind) => gate(() => openDefault(kind)),
      openThisComputer: () => gate(() => void openThisComputer('claude')),
      /** The account's "This computer" folder, made and shared if it has none yet. */
      thisComputer,
      chooseFolder: (kind: SessionKind = 'claude') => gate(() => void chooseFolder(kind)),
      /** A Claude tab whose conversation starts in a worktree of its own. */
      openWorktree: () => gate(() => inDefaultFolder((path) => openWorktreeTab(slot, path))),
      /** The worktrees of the default folder's repository, on a new chat's first page. */
      showWorktrees: () => gate(() => inDefaultFolder((path) => showWorktreeList(slot, path))),
    };
  }, [folders, recentFolders, current, pickFolder, thisComputer, id, slot, sides]);
}
