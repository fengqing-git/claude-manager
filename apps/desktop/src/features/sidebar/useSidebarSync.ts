// What the sidebar keeps in step with what it shows: which conversations the person has seen,
// which sub-session each tab is nested as and the links the app keeps of them, and the order the
// keys that step through tabs follow.
import { useEffect, useRef } from 'react';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { followPlaces, settleLinks } from '@/features/claudeChat/subSession/subSessionPlaces';
import { noteTold, useSubSessionStore } from '@/features/claudeChat/subSession/subSessionStore';
import { sessionOf } from '@/features/terminal/conversationLabels';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { ConversationIndex, InstanceId } from '@/ipc/types';
import { markSeen, meetAccount } from './sidebarStore';
import { type SidebarTree, tabsInOrder, tabsOf } from './sidebarTree';
import type { SidebarData } from './useSidebarData';

function hasFocus(): boolean {
  return document.visibilityState === 'visible' && document.hasFocus();
}

/**
 * The conversation on screen counts as seen while the window has the focus, and as it was when
 * the person moved on from it.
 */
export function useSeenTracking(
  account: InstanceId,
  index: ConversationIndex | null,
  tree: SidebarTree,
  current: string | null,
): void {
  const session = (() => {
    const node = current ? tree.byKey.get(current) : undefined;
    if (node?.kind === 'shell') return node.tab.continues?.session ?? null;
    return node?.kind === 'conversation' ? node.session : null;
  })();
  const updatedAt = (() => {
    const node = session ? tree.byKey.get(session) : undefined;
    return node?.kind === 'conversation' && node.indexed ? Date.parse(node.indexed.updatedAt) : 0;
  })();

  useEffect(() => {
    if (index) meetAccount(account, Date.now());
  }, [account, index]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: an account just met is marked too
  useEffect(() => {
    if (!session) return;
    const look = () => {
      if (hasFocus()) markSeen(session, Math.max(Date.now(), updatedAt));
    };
    look();
    window.addEventListener('focus', look);
    document.addEventListener('visibilitychange', look);
    return () => {
      window.removeEventListener('focus', look);
      document.removeEventListener('visibilitychange', look);
      // Leaving it: what it held until now was in front of the person.
      if (hasFocus()) markSeen(session, Date.now());
    };
  }, [account, session, updatedAt]);
}

/** Links offered since the app was opened, whatever came of it. */
const offered = new Set<string>();

/** Forgets what was offered, as a new launch of the app would. Only tests use it. */
export function forgetOffers(): void {
  offered.clear();
}

/** The conversations open in tabs, of every account. */
function openSessions(): ReadonlySet<string | null> {
  const { tabs } = useTerminalStore.getState();
  const { chats } = useChatStore.getState();
  return new Set(
    Object.values(tabs).map((tab) => tab.continues?.session ?? sessionOf(tab, chats[tab.id])),
  );
}

/**
 * Whose sub-session a conversation is, the daemon says: the account's tabs, and the links the app
 * keeps of its conversations, follow the list. Links the daemon may never have heard of are offered
 * to it once ever, and it takes what it did not know. One it did not get waits for the next launch.
 */
export function useSubSessionSync(
  account: InstanceId,
  { index, tree, readAt }: Pick<SidebarData, 'index' | 'tree' | 'readAt'>,
): void {
  const client = useDaemon();
  useEffect(() => followPlaces(tree), [tree]);
  useEffect(() => {
    if (!index) return;
    const own = useSubSessionStore.getState();
    const isOpen = (session: string) => {
      const node = tree.byKey.get(session);
      return node !== undefined && tabsOf(node).length > 0;
    };
    const everywhere = openSessions();
    // Accounts that share a folder list the same ones: one open in another goes by that one's list.
    const conversations = index.conversations.filter(
      ({ session }) => isOpen(session) || !everywhere.has(session),
    );
    const { offers, ...settled } = settleLinks(own, conversations, { readAt, isOpen });
    if (settled.links !== own.links || settled.untold !== own.untold) {
      useSubSessionStore.setState(settled);
    }
    const links = offers.filter(({ session }) => !offered.has(session));
    if (links.length === 0) return;
    const children = links.map(({ session }) => session);
    for (const child of children) offered.add(child);
    void client
      .call('conversations.fillInLinks', { instance: account, links })
      .then(() => noteTold(children))
      .catch(() => {});
  }, [client, account, index, tree, readAt]);
}

const NO_TABS: readonly string[] = [];

/**
 * The keys that step through tabs (⌘1–9, ⇧⌘[ ⇧⌘]) follow the sidebar's order. An order already
 * written since the tabs last stood in the sidebar's order is not written again: a list that looks
 * at the order it writes would go round those orders for good, two of them or more.
 */
export function useTabOrderSync(slot: number, tree: SidebarTree): void {
  const arrange = useTerminalStore((state) => state.arrange);
  const stored = useTerminalStore((state) => (state.order[slot] ?? NO_TABS).join('\n'));
  const order = tabsInOrder(tree).join('\n');
  const last = useRef('');
  // What was written since the tabs last stood in the sidebar's order.
  const written = useRef<string[]>([]);
  useEffect(() => {
    if (order === stored) written.current = [];
    if (order === last.current) return;
    last.current = order;
    if (!order || written.current.includes(order)) return;
    written.current = [...written.current, order];
    arrange(slot, order.split('\n'));
  }, [arrange, slot, order, stored]);
}
