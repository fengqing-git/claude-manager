import { useMemo } from 'react';
import { useBothSides } from '@/features/accounts/startChoice/useBothSides';
import { openWorktreeTab, showWorktreeList } from '@/features/claudeChat/worktree/worktreeActions';
import { openTerminalTab } from '@/features/terminal/tabActions';
import { defaultFolderFor, useTerminalStore } from '@/features/terminal/terminalStore';
import { useFolders } from '@/ipc/queries';
import type { InstanceView, SessionKind } from '@/ipc/types';
import { isWithin } from '@/lib/paths';
import { useThisComputer } from './thisComputer';
import { useFolderPick } from './useFolderPick';

/**
 * Opening tabs for an account. A new Claude conversation starts on "This computer", which needs
 * no project; a shell, a worktree or a chosen folder goes to a project: the last one, a recent
 * one, or a newly chosen one. The first tab beside an open 桌面版 asks first (`useBothSides`).
 */
export function useOpenTab(view: InstanceView) {
  const sides = useBothSides(view);
  const pickFolder = useFolderPick(view);
  const thisComputer = useThisComputer(view);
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
    const defaultFolder = defaultFolderFor(shared, recentFolders);

    const openIn = (kind: SessionKind, cwd: string) => openTerminalTab(slot, kind, cwd);

    /** Asks for a folder, shares it with this account if needed, and goes on there. */
    const inChosenFolder = async (open: (path: string) => void) => {
      const path = await pickFolder();
      if (path) open(path);
    };

    const chooseFolder = (kind: SessionKind = 'claude') =>
      inChosenFolder((path) => openIn(kind, path));

    /** In the project a new tab would open in; with none yet, the person chooses one. */
    const inDefaultFolder = (open: (path: string) => void) => {
      if (defaultFolder) open(defaultFolder);
      else void inChosenFolder(open);
    };

    const openThisComputer = async () => {
      const path = await thisComputer();
      if (path) openIn('claude', path);
    };

    const openDefault = (kind: SessionKind) => {
      if (kind === 'claude') void openThisComputer();
      else inDefaultFolder((path) => openIn(kind, path));
    };

    // The reminder comes before any folder is asked for.
    const gate = (open: () => void) => sides.beforeTab(open);

    return {
      /** False until shared folders are known, so nothing is offered that may change. */
      isReady: folders !== undefined,
      /** The project a new shell or worktree opens in. */
      defaultFolder,
      recentFolders: visibleRecent,
      openIn: (kind: SessionKind, cwd: string) => gate(() => openIn(kind, cwd)),
      openDefault: (kind: SessionKind) => gate(() => openDefault(kind)),
      openThisComputer: () => gate(() => void openThisComputer()),
      /** The account's "This computer" folder, made and shared if it has none yet. */
      thisComputer,
      chooseFolder: (kind: SessionKind = 'claude') => gate(() => void chooseFolder(kind)),
      /** A Claude tab whose conversation starts in a worktree of its own. */
      openWorktree: () => gate(() => inDefaultFolder((path) => openWorktreeTab(slot, path))),
      /** The worktrees of the default folder's repository, on a new chat's first page. */
      showWorktrees: () => gate(() => inDefaultFolder((path) => showWorktreeList(slot, path))),
    };
  }, [folders, recentFolders, pickFolder, thisComputer, id, slot, sides]);
}
