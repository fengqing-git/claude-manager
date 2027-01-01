// Where the conversation of a chat tab is whose agent has it open in one place at a time
// (docs/agy.md〈同一段對話只開在一個地方〉): here, or in a terminal. The background service says so
// of the tab's host, in every window and after the app came back; the tab waits until that is
// over, and then takes it up again by itself.
import { useCallback, useSyncExternalStore } from 'react';
import { create } from 'zustand';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { sharesConversations } from '@/features/claudeChat/provider';
import { isLiveTab } from '@/features/sidebar/sidebarTree';
import type { ChatHost } from '@/ipc/types';
import { chatHostOf, onHeldHostChange } from '../chatHosts';
import { sessionOf } from '../conversationLabels';
import { terminalOf } from '../conversationSides';
import { type TerminalTab, useTerminalStore } from '../terminalStore';

/** `asked`: the person wants it back. `over`: the terminal ended by itself. */
export type Return = 'asked' | 'over';

const useReturns = create<{ tabs: Readonly<Record<string, Return>> }>(() => ({ tabs: {} }));

function setReturn(tabId: string, how: Return | null): void {
  const { tabs } = useReturns.getState();
  if ((tabs[tabId] ?? null) === how) return;
  const { [tabId]: _was, ...rest } = tabs;
  useReturns.setState({ tabs: how ? { ...rest, [tabId]: how } : rest });
}

/** Chat tabs whose host said that their conversation is in a terminal. */
const away = new Set<string>();

const isInTerminal = ({ state }: ChatHost) =>
  state.kind === 'ended' && state.endedBy === 'terminal';

onHeldHostChange((tabId, host) => {
  if (isInTerminal(host)) {
    away.add(tabId);
  } else if (host.state.kind === 'live') {
    away.delete(tabId);
    setReturn(tabId, null);
  } else if (away.delete(tabId) && !useReturns.getState().tabs[tabId]) {
    setReturn(tabId, 'over');
  }
});

/** The person goes back to the chat: it takes its conversation up once the terminal let go of it. */
export function askBack(tabId: string): void {
  setReturn(tabId, 'asked');
}

export function useReturn(tabId: string): Return | null {
  return useReturns((state) => state.tabs[tabId] ?? null);
}

/** The tab takes it up, or the person will say when. */
export function endReturn(tabId: string): void {
  setReturn(tabId, null);
}

/** This window's terminal that has the tab's conversation open; null when none here has. */
export function useOwnTerminal(tab: TerminalTab): TerminalTab | null {
  const session = useChatStore((state) => sessionOf(tab, state.chats[tab.id]));
  return useTerminalStore(() => {
    if (sharesConversations(tab.provider) || !session) return null;
    const terminal = terminalOf(tab.slot, session);
    return terminal && isLiveTab(terminal) ? terminal : null;
  });
}

/** Whether the conversation of a tab that is over goes on in a terminal, here or anywhere else. */
export function useIsInTerminal(tab: TerminalTab): boolean {
  const subscribe = useCallback(
    (changed: () => void) => onHeldHostChange((id) => id === tab.id && changed()),
    [tab.id],
  );
  const host = useSyncExternalStore(subscribe, () => chatHostOf(tab.id));
  const isHere = useOwnTerminal(tab) !== null;
  return isHere || (host !== null && isInTerminal(host));
}
