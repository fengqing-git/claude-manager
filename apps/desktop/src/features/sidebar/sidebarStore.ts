// What the sidebar remembers per account: which projects and conversations the person folded and
// when each conversation was last seen, across launches; how far each project's list is opened
// and what is searched for, only while the app runs.
import { create } from 'zustand';
import { createJSONStorage, persist } from 'zustand/middleware';
import type { InstanceId } from '@/ipc/types';

/** A change this soon after the person looked is the one they saw. */
const SEEN_SLACK_MS = 2000;
const MAX_REMEMBERED = 4000;

export interface SeenState {
  /** Everything older than this counts as seen: when the sidebar first met the account. */
  since: number;
  at: Record<string, number>;
}

interface SidebarState {
  /** Projects the person opened (true) or folded (false); the rest follow the default. */
  projects: Record<InstanceId, Record<string, boolean>>;
  /** Conversations whose sub-sessions and tasks are folded away. */
  folded: Record<InstanceId, Record<string, true>>;
  seen: Record<InstanceId, SeenState>;
  /** Accounts whose list shows conversations that ran headless (`claude -p`, scripts, tasks). */
  showHeadless: Record<InstanceId, true>;
  /** Rows shown per project, past the first page. */
  more: Record<InstanceId, Record<string, number>>;
  query: Record<InstanceId, string>;
  /** A project to bring into view, with all its conversations, once the list shows it. */
  reveal: { account: InstanceId; project: string; at: number } | null;
}

const MAX_KEY = 4096;
// biome-ignore lint/suspicious/noControlCharactersInRegex: refusing them is the point
const CONTROL = /[\u0000-\u001f\u007f]/;
const isKey = (key: string) => key.length > 0 && key.length <= MAX_KEY && !CONTROL.test(key);

function validRecord<T>(value: unknown, check: (item: unknown) => item is T): Record<string, T> {
  if (typeof value !== 'object' || value === null) return {};
  const kept: Record<string, T> = {};
  for (const [key, item] of Object.entries(value).slice(0, MAX_REMEMBERED)) {
    if (isKey(key) && check(item)) kept[key] = item;
  }
  return kept;
}

const isBoolean = (item: unknown): item is boolean => typeof item === 'boolean';
const isTrue = (item: unknown): item is true => item === true;
const isTime = (item: unknown): item is number =>
  typeof item === 'number' && Number.isFinite(item) && item >= 0;
const isRecord = (item: unknown): item is Record<string, unknown> =>
  typeof item === 'object' && item !== null;

/** Only well-formed entries are taken from storage, whatever was written there. */
function fromStorage(
  persisted: unknown,
): Pick<SidebarState, 'projects' | 'folded' | 'seen' | 'showHeadless'> {
  const stored = isRecord(persisted) ? persisted : {};
  const perAccount = <T>(value: unknown, read: (item: unknown) => T | null) => {
    const kept: Record<string, T> = {};
    if (!isRecord(value)) return kept;
    for (const [account, item] of Object.entries(value).slice(0, 64)) {
      const found = read(item);
      if (found !== null) kept[account] = found;
    }
    return kept;
  };
  return {
    projects: perAccount(stored.projects, (item) => validRecord(item, isBoolean)),
    folded: perAccount(stored.folded, (item) => validRecord(item, isTrue)),
    showHeadless: perAccount(stored.showHeadless, (item) =>
      item === true ? (true as const) : null,
    ),
    seen: perAccount(stored.seen, (item) =>
      isRecord(item) && isTime(item.since)
        ? { since: item.since, at: validRecord(item.at, isTime) }
        : null,
    ),
  };
}

export const useSidebarStore = create<SidebarState>()(
  persist(
    (): SidebarState => ({
      projects: {},
      folded: {},
      seen: {},
      showHeadless: {},
      more: {},
      query: {},
      reveal: null,
    }),
    {
      name: 'cm:sidebar',
      storage: createJSONStorage(() => localStorage),
      partialize: (state) => ({
        projects: state.projects,
        folded: state.folded,
        seen: state.seen,
        showHeadless: state.showHeadless,
      }),
      merge: (persisted, current) => ({ ...current, ...fromStorage(persisted) }),
    },
  ),
);

const set = useSidebarStore.setState;

function withEntry<T>(
  all: Record<InstanceId, Record<string, T>>,
  account: InstanceId,
  key: string,
  value: T | undefined,
): Record<InstanceId, Record<string, T>> {
  const { [key]: _old, ...rest } = all[account] ?? {};
  return { ...all, [account]: value === undefined ? rest : { ...rest, [key]: value } };
}

export function setProjectOpen(account: InstanceId, project: string, isOpen: boolean): void {
  set((state) => ({ projects: withEntry(state.projects, account, project, isOpen) }));
}

export function setFolded(account: InstanceId, key: string, isFolded: boolean): void {
  set((state) => ({
    folded: withEntry(state.folded, account, key, isFolded ? (true as const) : undefined),
  }));
}

export function showMore(account: InstanceId, project: string, count: number): void {
  set((state) => ({ more: withEntry(state.more, account, project, count) }));
}

/** Opens a project with every conversation of it shown, and has the list scroll to it. */
export function revealProject(account: InstanceId, project: string): void {
  set((state) => ({
    projects: withEntry(state.projects, account, project, true),
    more: withEntry(state.more, account, project, Number.MAX_SAFE_INTEGER),
    query: { ...state.query, [account]: '' },
    reveal: { account, project, at: Date.now() },
  }));
}

export function clearReveal(): void {
  set({ reveal: null });
}

/** Shows or hides, for the account, the conversations that ran headless. */
export function setShowHeadless(account: InstanceId, isShown: boolean): void {
  set((state) => {
    const { [account]: _was, ...others } = state.showHeadless;
    return { showHeadless: isShown ? { ...others, [account]: true as const } : others };
  });
}

/** Whether the account's lists show conversations that ran headless. */
export function useShowHeadless(account: InstanceId | null | undefined): boolean {
  return useSidebarStore((state) => (account ? state.showHeadless[account] === true : false));
}

export function setQuery(account: InstanceId, query: string): void {
  set((state) => ({ query: { ...state.query, [account]: query } }));
}

/** Starts counting what is new for the account, once. */
export function meetAccount(account: InstanceId, now: number): void {
  set((state) =>
    state.seen[account] ? state : { seen: { ...state.seen, [account]: { since: now, at: {} } } },
  );
}

/** The person saw these conversations as they were at `at`. */
export function markSeen(account: InstanceId, sessions: readonly string[], at: number): void {
  set((state) => {
    const seen = state.seen[account];
    if (!seen) return state;
    const changed = sessions.filter((session) => (seen.at[session] ?? 0) < at);
    if (changed.length === 0) return state;
    const marks = { ...seen.at };
    for (const session of changed) marks[session] = at;
    return { seen: { ...state.seen, [account]: { ...seen, at: marks } } };
  });
}

/** Forgets what was seen of conversations that are gone. */
export function keepSeen(account: InstanceId, sessions: ReadonlySet<string>): void {
  set((state) => {
    const seen = state.seen[account];
    if (!seen) return state;
    const kept = Object.entries(seen.at).filter(([session]) => sessions.has(session));
    if (kept.length === Object.keys(seen.at).length) return state;
    const newest = kept.sort(([, a], [, b]) => b - a).slice(0, MAX_REMEMBERED);
    return {
      seen: { ...state.seen, [account]: { ...seen, at: Object.fromEntries(newest) } },
    };
  });
}

/** Whether the conversation changed after the person last looked at it. */
export function isUnseen(seen: SeenState | undefined, session: string, updatedAt: number): boolean {
  if (!seen) return false;
  return updatedAt > (seen.at[session] ?? seen.since) + SEEN_SLACK_MS;
}
