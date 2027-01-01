// The two sides of a conversation whose agent has no terminal view of its own
// (`claudeChat/provider.ts`): the tab with its chat and, once the person went on in a terminal,
// the tab beside it with the agent's own program (`besideChat.ts`). They are one conversation to
// the person, as the two views of any other: one row in the list, one stop for the keys, one to
// close. Any other tab is the one side it has.
import { useChatStore } from '@/features/claudeChat/chatStore';
import { holdsBefore } from '@/features/sidebar/sidebarTree';
import { sessionOf } from './conversationLabels';
import { lastInFront } from './tabRecency';
import { type TerminalTab, useTerminalStore } from './terminalStore';

function tabsOfAccount(slot: number): TerminalTab[] {
  const { tabs, order } = useTerminalStore.getState();
  return (order[slot] ?? []).flatMap((id) => tabs[id] ?? []);
}

/** Of several tabs with the same conversation open, the one its row in the list has. */
const ownerOf = (tabs: readonly TerminalTab[]): TerminalTab | null =>
  tabs.reduce<TerminalTab | null>(
    (found, tab) => (!found || holdsBefore(tab, found) ? tab : found),
    null,
  );

/** The tab in which the conversation goes on as a terminal. */
export const terminalOf = (slot: number, session: string): TerminalTab | null =>
  ownerOf(tabsOfAccount(slot).filter((tab) => tab.continues?.session === session));

/** The chat of the conversation a terminal goes on with: a tab that runs, else one that ended. */
export function chatOf({ slot, continues }: Pick<TerminalTab, 'slot' | 'continues'>) {
  if (!continues) return null;
  const { chats } = useChatStore.getState();
  return ownerOf(
    tabsOfAccount(slot).filter(
      (tab) => tab.chat && sessionOf(tab, chats[tab.id]) === continues.session,
    ),
  );
}

/** The tabs of the conversation the tab is a side of, its chat first; none for a tab that is gone. */
export function sidesOf(tabId: string): readonly TerminalTab[] {
  const tab = useTerminalStore.getState().tabs[tabId];
  if (!tab) return [];
  const session = tab.chat ? sessionOf(tab, useChatStore.getState().chats[tabId]) : null;
  const terminal = terminalOf(tab.slot, tab.continues?.session ?? session ?? '');
  const chat = terminal && chatOf(terminal);
  const isEither = tabId === chat?.id || tabId === terminal?.id;
  return chat && isEither ? [chat, terminal] : [tab];
}

/** The tab that stands for the conversation: its chat, or its terminal while no tab has the chat. */
export const mainSide = (tabId: string): string => sidesOf(tabId)[0]?.id ?? tabId;

/**
 * The side of the conversation the person looked at last, which is what going to it brings up. A
 * terminal that is over is none to go back to while there is the chat.
 */
export function lastSide(tabId: string): string {
  const sides = sidesOf(tabId);
  const open = sides.filter(({ continues, phase }) => !(continues && phase === 'exited'));
  return lastInFront(open.length > 0 ? open : sides)?.id ?? tabId;
}

/** The account's open conversations and shells in the list's order, each by its `mainSide`. */
export function openInOrder(slot: number): string[] {
  return tabsOfAccount(slot).flatMap(({ id }) => (mainSide(id) === id ? [id] : []));
}

/** Brings the one at `index` in the list's order on screen; there may be none. */
export function showOpenAt(slot: number, index: number): void {
  const id = openInOrder(slot)[index];
  if (id) useTerminalStore.getState().activateTab(slot, lastSide(id));
}

/** Moves to the open conversation or shell `offset` places away, wrapping around. */
export function stepThroughOpen(slot: number, offset: number): void {
  const ids = openInOrder(slot);
  if (ids.length === 0) return;
  const shown = useTerminalStore.getState().active[slot];
  const at = Math.max(0, shown ? ids.indexOf(mainSide(shown)) : 0);
  showOpenAt(slot, (at + offset + ids.length) % ids.length);
}
