// A chat tab whose Claude Code has no record of the conversation it was to take up. The daemon
// says so in its host's terminal, once `claude` itself did about that very conversation; a start
// that failed any other way is never taken for one. Kept per tab until a newer `claude` of it
// starts.
import { create } from 'zustand';
import { onHeldHostChange } from '@/features/terminal/chatHosts';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import type { ApiError } from '@/ipc/types';

type EndedTab = Pick<TerminalTab, 'id' | 'phase' | 'error'>;

const useGoneRecords = create<{ tabs: Readonly<Record<string, true>> }>()(() => ({ tabs: {} }));

/** It names the conversation: one the daemon itself does not know of is `?`. */
function saysGone(error: ApiError | null): boolean {
  const reference = error?.params?.reference ?? '?';
  return error?.code === 'not_found' && error.params?.what === 'conversation' && reference !== '?';
}

function isGone({ phase, error }: EndedTab, isTold: boolean): boolean {
  return phase === 'failed' ? saysGone(error) : phase === 'exited' && isTold;
}

export function isRecordGone(tab: EndedTab): boolean {
  return isGone(tab, useGoneRecords.getState().tabs[tab.id] === true);
}

/** Whether the tab stopped because its conversation has no record any more. */
export function useRecordGone(tab: EndedTab): boolean {
  return isGone(
    tab,
    useGoneRecords((state) => state.tabs[tab.id] === true),
  );
}

function forget(isOver: (tabId: string) => boolean): void {
  useGoneRecords.setState((state) => {
    const told = Object.entries(state.tabs);
    const kept = told.filter(([tabId]) => !isOver(tabId));
    return kept.length === told.length ? state : { tabs: Object.fromEntries(kept) };
  });
}

onHeldHostChange((tabId, { terminal }) => {
  // The host of the next try says nothing until its `claude` starts: the tab goes on saying so.
  if (terminal === null) return;
  if (terminal.state.kind === 'failed' && saysGone(terminal.state.error)) {
    useGoneRecords.setState(({ tabs }) => ({ tabs: { ...tabs, [tabId]: true } }));
  } else forget((other) => other === tabId);
});

useTerminalStore.subscribe((state, previous) => {
  if (state.tabs !== previous.tabs) forget((tabId) => !state.tabs[tabId]);
});
