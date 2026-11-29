// What the app keeps of sub-sessions. Tabs are window state and end with the window, so the link
// from a sub-session to the conversation it was started from is also kept by the CLI's session
// ids, across launches: when both are open again (taken up from history), the list nests them
// again. The rest lasts as long as the tabs.
import { create } from 'zustand';
import { createJSONStorage, persist } from 'zustand/middleware';
import type { TerminalTab } from '@/features/terminal/terminalStore';
import type { Refusal } from './subSessionModel';

/** Links kept across launches, the newest first; older ones are forgotten. */
const MAX_LINKS = 300;
// Before the store: it reads storage while it is created, and checks ids with this.
const SESSION_ID = /^[\w-]{1,128}$/;

export interface SessionLink {
  /** The CLI session id of the conversation it was started from. */
  parent: string;
  title: string;
  at: number;
  /**
   * The id Claude knows the sub-session by, when it is not this session's own: the session it was
   * started under, before a `/clear` in its tab moved it to this one.
   */
  id?: string;
}

/** What became of a start card: the tab it opened, or why it did not. */
export interface StartRecord {
  child: string | null;
  refusal: Refusal | null;
}

interface SubSessionState {
  /** By the sub-session's CLI session id. */
  links: Record<string, SessionLink>;
  /** The title each sub-session was started with, by tab. */
  titles: Record<string, string>;
  /** By `<parent tab>/<card item id>`. */
  records: Record<string, StartRecord>;
}

export const useSubSessionStore = create<SubSessionState>()(
  persist(() => ({ links: {}, titles: {}, records: {} }), {
    name: 'cm:sub-sessions',
    storage: createJSONStorage(() => localStorage),
    partialize: (state) => ({ links: state.links }),
    merge: (persisted, current) => ({ ...current, links: validLinks(persisted) }),
  }),
);

/** Only well-formed links are taken from storage, whatever was written there. */
function validLinks(persisted: unknown): Record<string, SessionLink> {
  const links = (persisted as { links?: unknown } | null)?.links;
  if (typeof links !== 'object' || links === null) return {};
  const kept: Record<string, SessionLink> = {};
  for (const [child, link] of Object.entries(links).slice(0, MAX_LINKS)) {
    const { parent, title, at, id } = (link ?? {}) as Partial<SessionLink>;
    if (!SESSION_ID.test(child) || typeof parent !== 'string' || !SESSION_ID.test(parent)) continue;
    if (typeof title !== 'string' || typeof at !== 'number') continue;
    const isAlias = typeof id === 'string' && SESSION_ID.test(id) && id !== child;
    kept[child] = { parent, title: title.slice(0, 200), at, ...(isAlias ? { id } : {}) };
  }
  return kept;
}

export const recordKey = (tabId: string, itemId: string) => `${tabId}/${itemId}`;

export function keepRecord(tabId: string, itemId: string, record: StartRecord): void {
  useSubSessionStore.setState((state) => ({
    records: { ...state.records, [recordKey(tabId, itemId)]: record },
  }));
}

export function useStartRecord(tabId: string, itemId: string): StartRecord | null {
  return useSubSessionStore((state) => state.records[recordKey(tabId, itemId)] ?? null);
}

export function nameSubSession(tabId: string, title: string): void {
  useSubSessionStore.setState((state) => ({ titles: { ...state.titles, [tabId]: title } }));
}

/** Whether a tab is a sub-session: one Claude started, or one nested again from history. */
export function isSubSessionTab(tab: Pick<TerminalTab, 'id' | 'parent'>): boolean {
  return tab.parent !== undefined || tab.id in useSubSessionStore.getState().titles;
}

/** The title a sub-session was started with; null for any other tab. */
export function useSubSessionTitle(tabId: string): string | null {
  return useSubSessionStore((state) => state.titles[tabId] ?? null);
}

/**
 * Keeps the link of a sub-session's session to its parent's, the newest first. The id Claude
 * knows it by stays as it was kept; a link without one keeps the session's own.
 */
export function keepLink(child: string, link: SessionLink): void {
  if (!SESSION_ID.test(child) || !SESSION_ID.test(link.parent) || child === link.parent) return;
  useSubSessionStore.setState((state) => {
    const known = state.links[child];
    const given = known?.id ?? link.id;
    const id = given !== undefined && SESSION_ID.test(given) && given !== child ? given : undefined;
    if (known?.parent === link.parent && known.title === link.title && known.id === id) {
      return state;
    }
    const { [child]: _old, ...others } = state.links;
    const kept = Object.entries(others)
      .sort(([, a], [, b]) => b.at - a.at)
      .slice(0, MAX_LINKS - 1);
    const { id: _asked, ...rest } = link;
    return { links: { [child]: { ...rest, ...(id ? { id } : {}) }, ...Object.fromEntries(kept) } };
  });
}

/** Forgets what a closed tab had: its title and its cards' records. Links stay. */
export function forgetSubSessionTab(tabId: string): void {
  useSubSessionStore.setState((state) => {
    const { [tabId]: _title, ...titles } = state.titles;
    const prefix = `${tabId}/`;
    const records = Object.fromEntries(
      Object.entries(state.records).filter(([key]) => !key.startsWith(prefix)),
    );
    return { titles, records };
  });
}

/** Forgets every link to or from a session that no longer exists. */
export function forgetSessionLinks(session: string): void {
  useSubSessionStore.setState((state) => {
    const kept = Object.entries(state.links).filter(
      ([child, link]) => child !== session && link.parent !== session,
    );
    return kept.length === Object.keys(state.links).length
      ? state
      : { links: Object.fromEntries(kept) };
  });
}
