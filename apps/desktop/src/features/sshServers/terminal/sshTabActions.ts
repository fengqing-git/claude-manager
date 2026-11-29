import { requestTerminalFocus } from '@/features/terminal/terminalFocus';
import type { SshServer } from '@/ipc/types';
import { useSshTerminalStore } from './sshTerminalStore';

/** Opens a shell on `server` in a new tab and hands it the keyboard. */
export function openSshTerminal(server: Pick<SshServer, 'id' | 'name'>): string {
  const origin = document.activeElement;
  const id = useSshTerminalStore.getState().openTab(server.id, server.name);
  requestTerminalFocus(id, origin);
  return id;
}

// The registry brings in xterm.js; it is loaded whenever a terminal exists.
function disposeTerminal(id: string): void {
  void import('@/features/terminal/terminalRegistry').then((registry) =>
    registry.disposeTerminal(id),
  );
}

/** Closes a tab and ends its shell. */
export function closeSshTab(id: string): void {
  disposeTerminal(id);
  useSshTerminalStore.getState().closeTab(id);
}

export function closeOtherSshTabs(keep: string): void {
  for (const id of [...useSshTerminalStore.getState().order]) if (id !== keep) closeSshTab(id);
}
