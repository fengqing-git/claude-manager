// A chat tab whose Claude Code did not take up its conversation because it could not read the
// record: there is none any more, or this computer has it in a folder the account's Linux is not
// connected to yet. The daemon says so in its host's terminal, the first only once `claude` itself
// did about that very conversation; a start that failed any other way is never taken for one. Kept
// per tab until a newer `claude` of it starts.
import { create } from 'zustand';
import { chatHostOf, heldTabIds, onHeldHostChange } from '@/features/terminal/chatHosts';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import type { ApiError, ChatHost } from '@/ipc/types';

/** `away`: the record is there, its folder is not connected yet. */
export type RecordRefusal = 'gone' | 'away';

type EndedTab = Pick<TerminalTab, 'id' | 'phase' | 'error'>;

const useRecordRefusals = create<{ tabs: Readonly<Record<string, RecordRefusal>> }>()(() => ({
  tabs: {},
}));

/** A record that is gone is named: a conversation the daemon itself does not know of is `?`. */
function refusalIn(error: ApiError | null): RecordRefusal | null {
  if (error?.code === 'conversations_not_mounted') return 'away';
  const reference = error?.params?.reference ?? '?';
  const isNamed = error?.params?.what === 'conversation' && reference !== '?';
  return error?.code === 'not_found' && isNamed ? 'gone' : null;
}

function refusalOf({ phase, error }: EndedTab, told: RecordRefusal | null): RecordRefusal | null {
  if (phase === 'failed') return refusalIn(error);
  return phase === 'exited' ? told : null;
}

export function recordRefusalOf(tab: EndedTab): RecordRefusal | null {
  return refusalOf(tab, useRecordRefusals.getState().tabs[tab.id] ?? null);
}

/** What was wrong with its conversation's record when the tab stopped over that; else null. */
export function useRecordRefusal(tab: EndedTab): RecordRefusal | null {
  const told = useRecordRefusals((state) => state.tabs[tab.id] ?? null);
  return refusalOf(tab, told);
}

export function isRecordGone(tab: EndedTab): boolean {
  return recordRefusalOf(tab) === 'gone';
}

/** Whether the tab stopped because its conversation has no record any more. */
export function useRecordGone(tab: EndedTab): boolean {
  return useRecordRefusal(tab) === 'gone';
}

function forget(isOver: (tabId: string) => boolean): void {
  useRecordRefusals.setState((state) => {
    const told = Object.entries(state.tabs);
    const kept = told.filter(([tabId]) => !isOver(tabId));
    return kept.length === told.length ? state : { tabs: Object.fromEntries(kept) };
  });
}

function hear(tabId: string, { terminal }: ChatHost): void {
  // The host of the next try says nothing until its `claude` starts: the tab goes on saying so.
  if (terminal === null) return;
  const refusal = terminal.state.kind === 'failed' ? refusalIn(terminal.state.error) : null;
  if (refusal) useRecordRefusals.setState(({ tabs }) => ({ tabs: { ...tabs, [tabId]: refusal } }));
  else forget((other) => other === tabId);
}

onHeldHostChange(hear);
// A relaunch finds its hosts again before the page that shows their tabs has loaded.
for (const tabId of heldTabIds()) {
  const host = chatHostOf(tabId);
  if (host) hear(tabId, host);
}

useTerminalStore.subscribe((state, previous) => {
  if (state.tabs !== previous.tabs) forget((tabId) => !state.tabs[tabId]);
});
