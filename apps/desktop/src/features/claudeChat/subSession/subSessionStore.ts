// What the app keeps of sub-sessions. Whose sub-session a conversation is, the daemon says
// (`conversations.index`), and what is kept here follows it (`subSessionPlaces.ts`). Two things are
// kept across launches, by the CLI's session ids: the link from a sub-session to the conversation
// it was started from, which nests one the daemon has yet to list, and what conversations went by
// before, as their parents know them (`subSessionIds.ts`). The rest lasts as long as the tabs.
import { create } from 'zustand';
import { createJSONStorage, persist } from 'zustand/middleware';
import type { TerminalTab } from '@/features/terminal/terminalStore';

/** Links kept across launches, the newest first; older ones are forgotten. */
const MAX_LINKS = 300;
/** Former ids kept the same way: more, as every conversation leaves one at each `/clear`. */
const MAX_FORMER = 1000;
// Before the store: it reads storage while it is created, and checks ids with this.
const SESSION_ID = /^[\w-]{1,128}$/;

export interface SessionLink {
  /** The CLI session id of the conversation it was started from. */
  parent: string;
  title: string;
  /** When it was kept. */
  at: number;
}

/** The tab a conversation went on in, in a new session (`/clear`), and when. */
export interface WentOn {
  tab: string;
  at: number;
}

interface SubSessionState {
  /** By the sub-session's CLI session id. */
  links: Record<string, SessionLink>;
  /**
   * Of `links`, those the daemon may never have heard of and was not offered yet: what an earlier
   * version kept to itself, and a rewind's copy.
   */
  untold: readonly string[];
  /**
   * What conversations went by before, each with what it goes by since: the stand-in it had until
   * its agent named it, the session before a `/clear`, the one a rewind's copy took over from. The
   * newest first, and apart from the links: one that was taken out is still known by them.
   */
  former: Readonly<Record<string, string>>;
  /** The title each sub-session was started with, by tab. */
  titles: Record<string, string>;
  /** Sessions a tab is being opened for here, as their start card said they started. */
  adopting: Record<string, true>;
  /** By the session each went on from; only while the app runs. */
  wentOn: Record<string, WentOn>;
}

const NOTHING: SubSessionState = {
  links: {},
  untold: [],
  former: {},
  titles: {},
  adopting: {},
  wentOn: {},
};

export const useSubSessionStore = create<SubSessionState>()(
  persist(() => NOTHING, {
    name: 'cm:sub-sessions',
    storage: createJSONStorage(() => localStorage),
    partialize: ({ links, untold, former }) => ({ links, untold, former }),
    merge: (persisted, current) => {
      const links = validLinks(persisted);
      const untold = untoldOf(persisted, links);
      return { ...current, links, untold, former: formerOf(persisted) };
    },
  }),
);

/** Only well-formed links are taken from storage, whatever was written there. */
function validLinks(persisted: unknown): Record<string, SessionLink> {
  const links = (persisted as { links?: unknown } | null)?.links;
  if (typeof links !== 'object' || links === null) return {};
  const kept: Record<string, SessionLink> = {};
  for (const [child, link] of Object.entries(links).slice(0, MAX_LINKS)) {
    const { parent, title, at } = (link ?? {}) as Partial<SessionLink>;
    if (!SESSION_ID.test(child) || typeof parent !== 'string' || !SESSION_ID.test(parent)) continue;
    if (typeof title !== 'string' || typeof at !== 'number') continue;
    kept[child] = { parent, title: title.slice(0, 200), at };
  }
  return kept;
}

/**
 * What conversations went by, as far as it is well-formed. An earlier version kept one such id with
 * each link, as `id`: of several links with the same one the first counts, which is the newest.
 */
function formerOf(persisted: unknown): Record<string, string> {
  const { former, links } = (persisted ?? {}) as {
    former?: Record<string, unknown>;
    links?: Record<string, { id?: unknown } | null>;
  };
  const stored: [unknown, unknown][] = former
    ? Object.entries(former)
    : Object.entries(links ?? {}).map(([child, link]) => [link?.id, child]);
  const kept: Record<string, string> = {};
  for (const [before, session] of stored.slice(0, MAX_FORMER)) {
    if (typeof before !== 'string' || typeof session !== 'string') continue;
    if (!SESSION_ID.test(before) || !SESSION_ID.test(session) || before === session) continue;
    kept[before] ??= session;
  }
  return kept;
}

/** An earlier version wrote nothing of it: the daemon was offered none of its links. */
function untoldOf(persisted: unknown, links: Record<string, SessionLink>): string[] {
  const untold = (persisted as { untold?: unknown } | null | undefined)?.untold;
  const children = Object.keys(links);
  return Array.isArray(untold) ? children.filter((child) => untold.includes(child)) : children;
}

/** `links` in place of those kept, and of `untold` what is still among them. */
function withLinks(
  links: Record<string, SessionLink>,
  untold: readonly string[],
): Pick<SubSessionState, 'links' | 'untold'> {
  const kept = untold.filter((child) => links[child]);
  return { links, untold: kept.length === untold.length ? untold : kept };
}

/**
 * The daemon has just heard of these: they are offered no more, and a list from before that says
 * nothing against them.
 */
export function noteTold(children: readonly string[]): void {
  useSubSessionStore.setState((state) => {
    const told = state.untold.filter((child) => children.includes(child));
    if (told.length === 0) return state;
    const links = { ...state.links };
    for (const child of told) {
      const link = links[child];
      if (link) links[child] = { ...link, at: Date.now() };
    }
    return { links, untold: state.untold.filter((child) => !told.includes(child)) };
  });
}

/** What went by `before` goes by `session` from now on, and is found by either. */
export function noteFormer(before: string, session: string): void {
  if (!SESSION_ID.test(before) || !SESSION_ID.test(session) || before === session) return;
  useSubSessionStore.setState((state) => {
    // It may have gone by `session` once already: what that went on as then is over.
    const { [before]: known, [session]: over, ...others } = state.former;
    if (known === session && over === undefined) return state;
    const kept = Object.entries(others).slice(0, MAX_FORMER - 1);
    return { former: { [before]: session, ...Object.fromEntries(kept) } };
  });
}

/** The tab's conversation went on from `session` in another one just now. */
export function noteWentOn(session: string, tab: string): void {
  useSubSessionStore.setState((state) => ({
    wentOn: { ...state.wentOn, [session]: { tab, at: Date.now() } },
  }));
}

export function nameSubSession(tabId: string, title: string): void {
  useSubSessionStore.setState((state) => ({ titles: { ...state.titles, [tabId]: title } }));
}

/** Whether a tab is a sub-session: one Claude started, or one the list nests. */
export function isSubSessionTab(tab: Pick<TerminalTab, 'id' | 'parent'>): boolean {
  return tab.parent !== undefined || tab.id in useSubSessionStore.getState().titles;
}

/** The title a sub-session was started with; null for any other tab. */
export function useSubSessionTitle(tabId: string): string | null {
  return useSubSessionStore((state) => state.titles[tabId] ?? null);
}

/** Keeps the link of a sub-session's session to its parent's, the newest first. */
export function keepLink(child: string, link: SessionLink): void {
  if (!SESSION_ID.test(child) || !SESSION_ID.test(link.parent) || child === link.parent) return;
  useSubSessionStore.setState((state) => {
    const known = state.links[child];
    if (known?.parent === link.parent && known.title === link.title) return state;
    const { [child]: _old, ...others } = state.links;
    const kept = Object.entries(others)
      .sort(([, a], [, b]) => b.at - a.at)
      .slice(0, MAX_LINKS - 1);
    return withLinks({ [child]: link, ...Object.fromEntries(kept) }, state.untold);
  });
}

/** Keeps a link the daemon hears of from here alone: it is offered once the list has `child`. */
export function keepNewLink(child: string, link: SessionLink): void {
  keepLink(child, link);
  useSubSessionStore.setState(({ links, untold }) =>
    withLinks(links, [...untold.filter((other) => other !== child), child]),
  );
}

/** What is left for tabs whose conversation goes on from another's (`before`), by tab. */
const leftLinks = new Map<string, { before: string; link?: SessionLink }>();

/** The tab's conversation gets this with the first session it goes by. */
export function leaveLink(tabId: string, before: string, link?: SessionLink): void {
  leftLinks.set(tabId, { before, link });
}

/** What was left for the tab, which now goes by `session`. */
export function takeLeftLink(tabId: string, session: string): void {
  const left = leftLinks.get(tabId);
  if (!left) return;
  leftLinks.delete(tabId);
  noteFormer(left.before, session);
  if (left.link) keepNewLink(session, left.link);
}

/** A sub-session went by `standIn` until its agent named it `session`: its link goes along. */
export function moveLink(standIn: string, session: string): void {
  const link = useSubSessionStore.getState().links[standIn];
  if (!link) return;
  keepLink(session, { ...link, at: Date.now() });
  useSubSessionStore.setState((state) => {
    const { [standIn]: _gone, ...links } = state.links;
    const untold = state.untold.map((child) => (child === standIn ? session : child));
    return withLinks(links, untold);
  });
}

/** Forgets what a closed tab had: its title. Links stay. */
export function forgetSubSessionTab(tabId: string): void {
  leftLinks.delete(tabId);
  useSubSessionStore.setState((state) => {
    if (!(tabId in state.titles)) return state;
    const { [tabId]: _title, ...titles } = state.titles;
    return { titles };
  });
}

/** A tab is being opened here for `session`, or no longer is. */
export function noteAdopting(session: string, isAdopting: boolean): void {
  useSubSessionStore.setState((state) => {
    if ((state.adopting[session] === true) === isAdopting) return state;
    const { [session]: _was, ...others } = state.adopting;
    return { adopting: isAdopting ? { ...others, [session]: true } : others };
  });
}

export function useIsAdopting(session: string | null): boolean {
  return useSubSessionStore((state) => session !== null && state.adopting[session] === true);
}

/** Forgets every link to or from a session that no longer exists. */
export function forgetSessionLinks(session: string): void {
  useSubSessionStore.setState((state) => {
    const kept = Object.entries(state.links).filter(
      ([child, link]) => child !== session && link.parent !== session,
    );
    return kept.length === Object.keys(state.links).length
      ? state
      : withLinks(Object.fromEntries(kept), state.untold);
  });
}
