import { CHAT_BY_DEFAULT } from '@/features/claudeChat/featureFlag';
import type { WorktreeLaunch } from '@/features/claudeChat/worktree/worktreeModel';
import type { SessionKind } from '@/ipc/types';
import { endChatHost } from './hostEnd';
import { requestTerminalFocus } from './terminalFocus';
import { useTerminalStore } from './terminalStore';

/**
 * Opens a new tab and hands it the keyboard. Whether a Claude tab shows the chat view is
 * decided here, so every button, menu and shortcut opens it the same way.
 */
export function openTerminalTab(
  slot: number,
  kind: SessionKind,
  cwd: string,
  options?: { worktree?: WorktreeLaunch; chat?: boolean; resume?: string },
): string {
  const origin = document.activeElement;
  const isClaude = kind === 'claude';
  const worktree = isClaude ? options?.worktree : undefined;
  const resume = isClaude ? options?.resume : undefined;
  const id = useTerminalStore.getState().openTab(slot, kind, cwd, {
    // A worktree is started and followed through the chat view's bridge.
    chat: isClaude && (options?.chat === true || CHAT_BY_DEFAULT || worktree !== undefined),
    ...(worktree ? { worktree } : {}),
    ...(resume ? { resume } : {}),
  });
  requestTerminalFocus(id, origin);
  return id;
}

// The registry brings in xterm.js. It is already loaded whenever a terminal exists, so
// importing it here on demand costs nothing and keeps it out of the startup bundle.
function disposeTerminal(id: string): void {
  void import('./terminalRegistry').then((registry) => registry.disposeTerminal(id));
}

/** Closes a tab and ends its session; a chat tab's host ends with it. */
export function closeTab(id: string): void {
  disposeTerminal(id);
  endChatHost(id);
  useTerminalStore.getState().closeTab(id);
}

/** Closes every tab of an account except `keep`. */
export function closeOtherTabs(slot: number, keep: string): void {
  const ids = useTerminalStore.getState().order[slot] ?? [];
  for (const id of ids) if (id !== keep) closeTab(id);
}

/** Closes all of an account's tabs, as when it is deleted. */
export function closeAccountTabs(slot: number): void {
  const ids = [...(useTerminalStore.getState().order[slot] ?? [])];
  for (const id of ids) {
    disposeTerminal(id);
    endChatHost(id);
  }
  useTerminalStore.getState().closeAll(slot);
}
