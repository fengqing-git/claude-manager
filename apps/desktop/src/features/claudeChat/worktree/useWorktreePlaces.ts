import { useMemo } from 'react';
import { openTerminalTab } from '@/features/terminal/tabActions';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useHost } from '@/ipc/DaemonProvider';
import { tildePath } from '@/lib/paths';
import { hostPath } from '../fileLinks';
import { useMessageLinks } from '../useMessageLinks';

export interface WorktreePlaces {
  /** A worktree's folder as this computer shows it. */
  shown(path: string): string;
  openShell(path: string): void;
  openEditor(path: string): void;
  copyPath(path: string): Promise<void>;
}

/**
 * Where a tab can take a worktree's folder: a Shell tab there, this computer's editor, the
 * clipboard. Paths come as Linux has them and leave as this computer names them.
 */
export function useWorktreePlaces(tabId: string): WorktreePlaces {
  const host = useHost();
  const { openPath } = useMessageLinks(tabId);
  const slot = useTerminalStore((state) => state.tabs[tabId]?.slot);
  const cwd = useTerminalStore((state) => state.tabs[tabId]?.cwd ?? '');
  return useMemo(
    () => ({
      shown: (path) => tildePath(hostPath(path, cwd)),
      openShell(path) {
        if (slot !== undefined) openTerminalTab(slot, 'shell', hostPath(path, cwd));
      },
      openEditor: (path) => openPath({ path }),
      copyPath: (path) => host.copyText(hostPath(path, cwd)),
    }),
    [host, openPath, slot, cwd],
  );
}
