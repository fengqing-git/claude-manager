// The folder each account works in: the one last chosen in its list, or the one of the tab on
// screen, whichever came later. What opens without a folder of its own opens there. Known only
// while the app runs: after a relaunch, the conversation put back on screen says it again.
import { useMemo } from 'react';
import { create } from 'zustand';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useFolders } from '@/ipc/queries';
import type { FolderView, InstanceView } from '@/ipc/types';
import { isWithin } from '@/lib/paths';
import { isThisComputer } from './thisComputer';

/** Where what opens next in an account starts. */
export type CurrentFolder =
  | { kind: 'project'; path: string }
  /** "This computer": chosen, or all that is left once the folder chosen is gone. */
  | { kind: 'thisComputer' }
  /** Nothing chosen or opened yet: Claude starts on "This computer", a shell in the last project. */
  | { kind: 'none' };

/** Where an account worked last. */
export interface NotedFolder {
  path: string;
  /** Chosen itself in the account's list; else it is where the tab on screen runs. */
  isChosen: boolean;
}

/** Where a worktree Claude Code made begins: `<repository>/.claude/worktrees/<name>`. */
const WORKTREE_PART = /[\\/](?=\.claude[\\/]worktrees[\\/][^\\/])/g;

/**
 * The repository whose worktree `cwd` is in, the outermost one that `isAccepted`, as the daemon
 * files conversations in the list; `cwd` itself when it is in none.
 */
function repositoryOf(cwd: string, isAccepted: (repository: string) => boolean): string {
  for (const { index } of cwd.matchAll(WORKTREE_PART)) {
    const before = cwd.slice(0, index);
    // A root keeps its separator: `/`, or `C:\`.
    const repository = before === '' || before.endsWith(':') ? cwd.slice(0, index + 1) : before;
    if (isAccepted(repository)) return repository;
  }
  return cwd;
}

/**
 * What the folder last noted comes to: itself while it is shared with the account, also while it
 * can't be found or read (what opens there says why); "This computer" once it no longer is, or
 * another folder took its place, as for one only in the account's Linux. For a tab in a worktree
 * it is the repository, so nothing opens where another conversation works; the worktree itself
 * only when its folder was chosen.
 */
export function currentFolderOf(
  noted: NotedFolder | undefined,
  folders: readonly FolderView[] | undefined,
  instanceId: string,
): CurrentFolder {
  if (noted === undefined || !folders) return { kind: 'none' };
  // The innermost one: a worktree belongs to a repository only in the same shared folder.
  const [shared] = folders
    .filter(
      (folder) =>
        folder.state !== 'changed' &&
        folder.instances.includes(instanceId) &&
        isWithin(noted.path, folder.path),
    )
    .sort((a, b) => b.path.length - a.path.length);
  if (!shared) return { kind: 'thisComputer' };
  const path = noted.isChosen
    ? noted.path
    : repositoryOf(noted.path, (repository) => isWithin(repository, shared.path));
  return isThisComputer(path, folders) ? { kind: 'thisComputer' } : { kind: 'project', path };
}

/** By account slot. */
type BySlot<T> = Readonly<Record<number, T>>;

export interface FolderNotes {
  /** The folder last chosen in the account's list, or of the tab that came on screen last. */
  noted: BySlot<NotedFolder>;
  /** The tab on screen while the list has yet to bring its row into sight: one that is new there. */
  opened: BySlot<string>;
}

type Tabs = Pick<ReturnType<typeof useTerminalStore.getState>, 'tabs' | 'order' | 'active'>;

const NOTHING_NOTED: FolderNotes = { noted: {}, opened: {} };
const NO_TABS: Tabs = { tabs: {}, order: {}, active: {} };

function withNoted(noted: BySlot<NotedFolder>, slot: number, folder: NotedFolder) {
  const was = noted[slot];
  const isSame = was?.path === folder.path && was.isChosen === folder.isChosen;
  return isSame ? noted : { ...noted, [slot]: folder };
}

function withOpened(opened: BySlot<string>, slot: number, tab: string | null): BySlot<string> {
  if ((opened[slot] ?? null) === tab) return opened;
  const { [slot]: _was, ...others } = opened;
  return tab === null ? others : { ...others, [slot]: tab };
}

/** What is noted after the window's tabs changed: the folder of each one that came on screen. */
export function notesAfter(notes: FolderNotes, state: Tabs, previous: Tabs): FolderNotes {
  // The window let go of every tab.
  if (state.order !== previous.order && Object.keys(state.order).length === 0) return NOTHING_NOTED;
  if (state.active === previous.active) return notes;
  let { noted, opened } = notes;
  for (const key of Object.keys({ ...previous.active, ...state.active })) {
    const slot = Number(key);
    const id = state.active[slot] ?? null;
    if (id === (previous.active[slot] ?? null)) continue;
    // With its last tab closed, the account stays in that folder.
    const tab = id === null ? undefined : state.tabs[id];
    if (tab) noted = withNoted(noted, slot, { path: tab.cwd, isChosen: false });
    // A tab put back after a relaunch is where the person left it.
    const isNew = tab !== undefined && !previous.tabs[tab.id] && !tab.held;
    opened = withOpened(opened, slot, isNew ? tab.id : null);
  }
  return { noted, opened };
}

// Tabs may be on screen before this is loaded: they count as they are, none of them new.
const useFolderNotes = create<FolderNotes>(() => ({
  noted: notesAfter(NOTHING_NOTED, useTerminalStore.getState(), NO_TABS).noted,
  opened: {},
}));

useTerminalStore.subscribe((state, previous) =>
  useFolderNotes.setState((notes) => notesAfter(notes, state, previous)),
);

/** The person chose this folder in the account's list. */
export function noteFolder(slot: number, path: string): void {
  useFolderNotes.setState(({ noted }) => ({
    noted: withNoted(noted, slot, { path, isChosen: true }),
  }));
}

/** The person chose the tab on screen in the account's list: its folder counts again. */
export function noteTabOnScreen(slot: number): void {
  const { tabs, active } = useTerminalStore.getState();
  const tab = tabs[active[slot] ?? ''];
  if (!tab) return;
  useFolderNotes.setState(({ noted }) => ({
    noted: withNoted(noted, slot, { path: tab.cwd, isChosen: false }),
  }));
}

/** Forgets the folders of accounts that are gone: a new account may take the slot. */
export function keepFolderNotes(slots: ReadonlySet<number>): void {
  const kept = ([slot]: [string, unknown]) => slots.has(Number(slot));
  useFolderNotes.setState(({ noted, opened }) => ({
    noted: Object.fromEntries(Object.entries(noted).filter(kept)),
    opened: Object.fromEntries(Object.entries(opened).filter(kept)),
  }));
}

/** The account's tab on screen, from when it opened until the list has shown where it is. */
export function useOpenedTab(slot: number): string | null {
  return useFolderNotes((state) => state.opened[slot] ?? null);
}

/** Brings a tab on screen and the list down to its row, as for one that just opened. */
export function showInList(slot: number, tab: string): void {
  useTerminalStore.getState().activateTab(slot, tab);
  useFolderNotes.setState((state) => ({ opened: withOpened(state.opened, slot, tab) }));
}

export function forgetOpenedTab(slot: number): void {
  useFolderNotes.setState((state) => ({ opened: withOpened(state.opened, slot, null) }));
}

/** Where what opens next in the account starts, as long as it names no folder itself. */
export function useCurrentFolder(view: InstanceView): CurrentFolder {
  const { id, slot } = view.instance;
  const noted = useFolderNotes((state) => state.noted[slot]);
  const { data: folders } = useFolders();
  return useMemo(() => currentFolderOf(noted, folders, id), [noted, folders, id]);
}
