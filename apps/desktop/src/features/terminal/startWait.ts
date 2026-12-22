// What a chat tab's `claude` waits for before it goes on with its conversation, as its host says:
// the account's conversations on their way to this computer, or the folder they are in. Kept per
// tab, with when this window first heard of it, until the wait is over.
import { useEffect, useState } from 'react';
import { create } from 'zustand';
import type { ChatHost, ChatHostWait } from '@/ipc/types';
import { chatHostOf, heldTabIds, onHeldHostChange } from './chatHosts';
import { useTerminalStore } from './terminalStore';

/** Most waits are over sooner: until then the tab only says that it connects. */
const SAID_AFTER_MS = 10_000;

interface StartWait {
  kind: ChatHostWait;
  /** When this window first heard that the tab waits, for this or for something before it. */
  since: number;
}

export const useStartWaits = create<{ tabs: Readonly<Record<string, StartWait>> }>(() => ({
  tabs: {},
}));

function waitOf({ terminal, bridge }: ChatHost): ChatHostWait | null {
  for (const role of [terminal, bridge]) {
    if (role?.state.kind === 'starting' && role.waitsFor) return role.waitsFor;
  }
  return null;
}

function forget(isOver: (tabId: string) => boolean): void {
  useStartWaits.setState((state) => {
    const waits = Object.entries(state.tabs);
    const kept = waits.filter(([tabId]) => !isOver(tabId));
    return kept.length === waits.length ? state : { tabs: Object.fromEntries(kept) };
  });
}

function hear(tabId: string, host: ChatHost): void {
  const kind = waitOf(host);
  if (kind === null) {
    forget((other) => other === tabId);
    return;
  }
  const { tabs } = useStartWaits.getState();
  const known = tabs[tabId];
  if (known?.kind === kind) return;
  const since = known?.since ?? Date.now();
  useStartWaits.setState({ tabs: { ...tabs, [tabId]: { kind, since } } });
}

onHeldHostChange(hear);
// A relaunch finds its hosts again before the page that shows their tabs has loaded.
for (const tabId of heldTabIds()) {
  const host = chatHostOf(tabId);
  if (host) hear(tabId, host);
}

// Only a tab that ends just now: tried again, it may hear of the next wait before it connects.
useTerminalStore.subscribe((state, previous) => {
  if (state.tabs === previous.tabs) return;
  forget((tabId) => {
    const phase = state.tabs[tabId]?.phase;
    if (phase === undefined) return true;
    return (phase === 'exited' || phase === 'failed') && phase !== previous.tabs[tabId]?.phase;
  });
});

const leftOf = (since: number) => Math.max(0, since + SAID_AFTER_MS - Date.now());

/** What the tab's `claude` waits for, once that has taken long enough to say so; else null. */
export function useStartWait(tabId: string): ChatHostWait | null {
  const wait = useStartWaits((state) => state.tabs[tabId] ?? null);
  const since = wait?.since ?? null;
  // The start of the wait whose time is up: the next one counts anew.
  const [overdue, setOverdue] = useState(() =>
    since !== null && leftOf(since) === 0 ? since : null,
  );
  useEffect(() => {
    if (since === null) return;
    const timer = window.setTimeout(() => setOverdue(since), leftOf(since));
    return () => window.clearTimeout(timer);
  }, [since]);
  return wait !== null && overdue === since ? wait.kind : null;
}
