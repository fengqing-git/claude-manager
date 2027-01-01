// Why the daemon would not start a chat tab's `claude`, when it is the sign-in it would work with
// (docs/engines.md): the host's terminal failed with it. Kept per tab until the tab goes on in a
// host whose terminal did not.
import { create } from 'zustand';
import { refusedEngine } from '@/features/engines/engineRefusal';
import type { ApiError, ChatHost, ErrorCode } from '@/ipc/types';
import { onHeldHostChange } from './chatHosts';
import { type TerminalTab, useTerminalStore } from './terminalStore';

export const useHostRefusals = create<{ tabs: Readonly<Record<string, ApiError>> }>(() => ({
  tabs: {},
}));

function refusalOf({ terminal }: ChatHost): ApiError | null {
  if (terminal?.state.kind !== 'failed') return null;
  return refusedEngine(terminal.state.error) ? terminal.state.error : null;
}

onHeldHostChange((tabId, host) => {
  const { tabs } = useHostRefusals.getState();
  const refusal = refusalOf(host);
  if (refusal) {
    useHostRefusals.setState({ tabs: { ...tabs, [tabId]: refusal } });
  } else if (tabs[tabId]) {
    const { [tabId]: _over, ...rest } = tabs;
    useHostRefusals.setState({ tabs: rest });
  }
});

/** The sign-in a chat tab waits for: what its start was refused with; null when it waits for none. */
export function useEngineRefusal(
  tab: Pick<TerminalTab, 'id' | 'kind' | 'phase' | 'error'> | null,
): ApiError | null {
  const told = useHostRefusals((state) => (tab ? (state.tabs[tab.id] ?? null) : null));
  if (tab?.kind !== 'claude') return null;
  if (tab.phase === 'failed' && refusedEngine(tab.error)) return tab.error;
  // Started again, it waits for the new host's answer.
  return tab.phase === 'exited' || tab.phase === 'failed' ? told : null;
}

/** What only the person can put right, or say yes to, where the tab's own page asks for it. */
const ASKED_OF_PERSON: readonly ErrorCode[] = [
  'codex_signed_out',
  'provider_signed_out',
  'provider_key_refused',
  'provider_folder_not_trusted',
];

/**
 * Whether the tab could not start for something its page asks of the person, such as signing in to
 * its agent. That is none of the refusals above, which Claude's panel answers.
 */
export function waitsForPerson(tab: Pick<TerminalTab, 'phase' | 'error'> | null): boolean {
  if (tab?.phase !== 'failed' || !tab.error) return false;
  return ASKED_OF_PERSON.includes(tab.error.code);
}

/** Forgets what was told of tabs that are gone. */
useTerminalStore.subscribe((state, previous) => {
  if (state.tabs === previous.tabs) return;
  const { tabs } = useHostRefusals.getState();
  const gone = Object.keys(tabs).filter((id) => !state.tabs[id]);
  if (gone.length === 0) return;
  useHostRefusals.setState({
    tabs: Object.fromEntries(Object.entries(tabs).filter(([id]) => !gone.includes(id))),
  });
});
