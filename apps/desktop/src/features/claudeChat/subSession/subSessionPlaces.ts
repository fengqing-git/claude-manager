// Whose sub-session each conversation is, the daemon says (`conversations.index`), and the latest
// change counts, wherever it was made. What this window has of it follows: the tabs the open ones
// are nested under, and the links it keeps by itself.
import { descendants, type SidebarNode, type SidebarTree } from '@/features/sidebar/sidebarTree';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import type { FillInLinks, IndexedConversation } from '@/ipc/types';
import { useChatStore } from '../chatStore';
import {
  nameSubSession,
  type SessionLink,
  useSubSessionStore,
  type WentOn,
} from './subSessionStore';

/** What changed here so soon before a list was read, the list may not say yet. */
const HEARD_WITHIN_MS = 1000;
const NOWHERE: ReadonlyMap<string, string> = new Map();

/**
 * The tab each session went on in a moment ago, for a list read at `readAt`. One read later says
 * by itself which sub-sessions went along, and which stayed with the earlier session.
 */
export function recentlyWentOn(
  wentOn: Readonly<Record<string, WentOn>>,
  readAt: number,
): ReadonlyMap<string, string> {
  const recent = Object.entries(wentOn).filter(([, { at }]) => readAt < at + HEARD_WITHIN_MS);
  return recent.length > 0 ? new Map(recent.map(([from, { tab }]) => [from, tab])) : NOWHERE;
}

/** Its start is still to tell the daemon whose sub-session it is: a rewind's copy, say. */
function isToStart(tab: TerminalTab): boolean {
  return tab.chat && tab.phase !== 'exited' && !useChatStore.getState().chats[tab.id]?.sessionId;
}

function nest(tabId: string, parent: string | null, title: string | undefined): void {
  const { tabs, order, setParent, arrange } = useTerminalStore.getState();
  const tab = tabs[tabId];
  if (!tab || (tab.parent ?? null) === parent) return;
  if (parent === null && isToStart(tab)) return;
  setParent(tabId, parent);
  // Which place it takes among the tabs is the list's to say (`useTabOrderSync`).
  arrange(tab.slot, order[tab.slot] ?? []);
  const { titles } = useSubSessionStore.getState();
  if (parent !== null && title && !titles[tabId]) nameSubSession(tabId, title);
}

const tabOf = (node: SidebarNode | undefined) =>
  node?.kind === 'conversation' ? (node.tab?.id ?? null) : null;

/**
 * Nests the open tabs as the list has them, for every conversation the daemon lists; one it has
 * yet to list stays where it was opened.
 */
export function followPlaces(tree: SidebarTree): void {
  const roots = [...tree.pinned, ...tree.projects.flatMap((project) => project.roots)];
  // From the top down, so that two that changed places are not in each other's way.
  for (const node of roots.flatMap((root) => [root, ...descendants(root)])) {
    const tabId = tabOf(node);
    if (node.kind !== 'conversation' || !tabId) continue;
    // A second tab of a conversation has a row of its own, without what the list says of it.
    const listed = tree.byKey.get(node.session ?? '');
    if (listed?.kind !== 'conversation' || !listed.indexed) continue;
    const above = tree.byKey.get(tree.parentOf.get(node.key) ?? '');
    nest(tabId, tabOf(above), listed.indexed.givenTitle);
  }
}

export interface OwnLinks {
  links: Record<string, SessionLink>;
  /** Of `links`, those the daemon was not offered yet. */
  untold: readonly string[];
}

export interface SettledLinks extends OwnLinks {
  /** The untold ones the daemon may learn something from. */
  offers: FillInLinks['links'];
}

/** The window as the list finds it. */
export interface ListReading {
  /** When the list was read, by this window's clock. */
  readAt: number;
  /** Whether a tab holds the conversation. */
  isOpen(session: string): boolean;
}

/** Whether the list lacks what the link says: whose sub-session it is, or its title. */
function isNews(link: SessionLink, { parent, givenTitle }: IndexedConversation): boolean {
  return !parent || (parent === link.parent && !givenTitle && link.title !== '');
}

/**
 * The window's own links as the daemon's list leaves them: each as the list has it, and gone where
 * the list has it under none, open or not: a rewind's copy goes by them, and would bring back what
 * was taken out. One kept here a moment before the list was read stays: the daemon may have heard
 * of it since. An open conversation without a link gets the list's. One the daemon was not offered
 * yet is offered first. What did not change comes back as it was.
 */
export function settleLinks(
  own: OwnLinks,
  conversations: readonly IndexedConversation[],
  { readAt, isOpen }: ListReading,
): SettledLinks {
  const links = new Map(Object.entries(own.links));
  const untold = new Set(own.untold);
  const offers: FillInLinks['links'] = [];
  let isChanged = false;
  for (const conversation of conversations) {
    const { session, parent, givenTitle } = conversation;
    const link = links.get(session);
    if (link && untold.has(session) && isNews(link, conversation)) {
      offers.push({ session, parent: link.parent, title: link.title || null });
    } else if (parent) {
      untold.delete(session);
      if (!link && !isOpen(session)) continue;
      const title = givenTitle || link?.title || '';
      // The daemon has it: a list that lacks it after this one, however soon, took it out.
      const at = Math.min(link?.at ?? readAt, readAt - HEARD_WITHIN_MS);
      if (link?.parent === parent && link.title === title && link.at === at) continue;
      links.set(session, { parent, title, at });
      isChanged = true;
    } else if (link && readAt >= link.at + HEARD_WITHIN_MS) {
      links.delete(session);
      isChanged = true;
    }
  }
  return {
    links: isChanged ? Object.fromEntries(links) : own.links,
    untold: untold.size < own.untold.length ? [...untold] : own.untold,
    offers,
  };
}
