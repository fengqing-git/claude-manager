// A tab whose conversation goes on in the account's Claude Desktop, as the host the background
// service keeps for the tab says, until the tab takes it up again and gets a host of its own.
import { useCallback, useSyncExternalStore } from 'react';
import type { OpenPlace } from '@/features/claudeChat/history/InUseDialog';
import { findOpenPlaces } from '@/features/claudeChat/history/useContinueSession';
import { chatHostOf, onHeldHostChange } from '@/features/terminal/chatHosts';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import type { DaemonClient } from '@/ipc/client';
import type { ChatHost, InstanceId } from '@/ipc/types';

/** The background service tells the tab's window about when it answers the one that asked. */
const HEARD_WITHIN_MS = 300;

function isGone(tab: TerminalTab, host: ChatHost | null): boolean {
  if (!tab.chat || tab.phase !== 'exited') return false;
  if (host?.state.kind === 'ended' && host.state.endedBy === 'claude_desktop') return true;
  return tab.held?.kind === 'ended' && tab.held.reason === 'claude_desktop';
}

export function hasGoneToDesktop(tab: TerminalTab): boolean {
  return isGone(tab, chatHostOf(tab.id));
}

/** The Claude Desktop that has the tab's conversation open, when that kept it from starting. */
export function keptByDesktop(tab: Pick<TerminalTab, 'phase' | 'error'>): OpenPlace | null {
  if (tab.phase !== 'failed' || tab.error?.code !== 'conversation_in_use') return null;
  const { place, instance, unsure } = tab.error.params ?? {};
  if (place !== 'openInDesktop' || !instance) return null;
  return { instance, busy: false, desktop: true, ...(unsure ? { isUnsure: true } : {}) };
}

/**
 * Where a conversation is open, before its tab or its row takes it up. When that can't be said,
 * one that went to Claude Desktop, or that the background service found there, may be open there
 * still; any other counts as open nowhere, unless `isWaiting`: it would start by itself, with
 * nobody there to have decided.
 */
export async function openPlacesFor(
  client: Pick<DaemonClient, 'call'>,
  instance: InstanceId,
  session: string,
  tab: TerminalTab | null,
  { isWaiting = false }: { isWaiting?: boolean } = {},
): Promise<readonly OpenPlace[]> {
  const places = await findOpenPlaces(client, session, instance);
  if (places !== null) return places;
  const there: OpenPlace = { instance, busy: false, desktop: true, isUnsure: true };
  if (tab && hasGoneToDesktop(tab)) return [there];
  const kept = tab && keptByDesktop(tab);
  if (kept) return [{ ...kept, isUnsure: true }];
  return isWaiting ? [there] : [];
}

/**
 * The background service marks the hosts a conversation ran in. A tab that could not start it, or
 * waits for its sign-in, has none that says so: it hears here that Claude Desktop has it now, and
 * neither a retry nor the sign-in starts a second Claude Code on it.
 */
export function noteTabWent(tabId: string): void {
  const { tabs, updateTab } = useTerminalStore.getState();
  const phase = tabs[tabId]?.phase;
  if (phase !== 'failed' && phase !== 'exited') return;
  updateTab(tabId, {
    phase: 'exited',
    exitCode: null,
    error: null,
    held: { kind: 'ended', reason: 'claude_desktop' },
  });
}

/** Whether the tab says that its conversation is in Claude Desktop, now or a moment later. */
export function saysItWent(tabId: string): Promise<boolean> {
  const says = () => {
    const tab = useTerminalStore.getState().tabs[tabId];
    return tab !== undefined && hasGoneToDesktop(tab);
  };
  if (says()) return Promise.resolve(true);
  return new Promise((resolve) => {
    const end = (isSaid: boolean) => {
      window.clearTimeout(timer);
      unhear();
      resolve(isSaid);
    };
    const timer = window.setTimeout(() => end(says()), HEARD_WITHIN_MS);
    const unhear = onHeldHostChange((id) => {
      if (id === tabId && says()) end(true);
    });
  });
}

export function useGoneToDesktop(tab: TerminalTab): boolean {
  const subscribe = useCallback(
    (changed: () => void) => onHeldHostChange((id) => id === tab.id && changed()),
    [tab.id],
  );
  const host = useSyncExternalStore(subscribe, () => chatHostOf(tab.id));
  return isGone(tab, host);
}
