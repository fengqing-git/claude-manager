// Follows a running session: which worktree its directory is in, and the first row that says a
// conversation started in one. The plugin reports directories; what each one is, the bridge says.
// On a slow shared folder the bridge may take its time: it is asked again, and meanwhile a tab
// launched with `--worktree` counts as in the worktree its directory names.
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { ask } from '../chatRoute';
import { useChatStore } from '../chatStore';
import { guestFolder, guestPath } from '../fileLinks';
import type { ChatEvent } from '../protocol';
import { refreshRepo, refreshSessionWorktree } from './worktreeActions';
import {
  isInWorktree,
  launchedWorktree,
  type SessionWorktree,
  type WorktreeBase,
} from './worktreeModel';
import { ANSWER_TIMEOUT_MS } from './worktreeRequests';
import { forgetBasePick, hasPickedBase, useWorktreeStore } from './worktreeStore';

/** A directory the bridge could not tell about in time is asked about again after these. */
export const STATUS_RETRY_MS: readonly number[] = [2000, 5000, 10_000, 20_000, 40_000, 60_000];

/** The latest directory each tab reported: an answer about an earlier one is stale. */
const latest = new Map<string, number>();
/** Tabs that have shown their worktree's first row: starting one again only opens the worktree. */
const announced = new Set<string>();
let nextReport = 1;

const sleep = (milliseconds: number) =>
  new Promise((resolve) => window.setTimeout(resolve, milliseconds));

/** A tab's session is starting: its worktree state begins, or carries on from the last session. */
export function beginWorktrees(tabId: string, folder: string): void {
  useWorktreeStore.getState().begin(tabId, folder);
  latest.delete(tabId);
}

/** The plugin is up: the base starts at the session's own setting, and the repository is read. */
export function followHello(tabId: string, baseRef: WorktreeBase | null): void {
  if (!hasPickedBase(tabId)) {
    useWorktreeStore.getState().update(tabId, (worktrees) => ({
      ...worktrees,
      base: baseRef ?? 'fresh',
    }));
  }
  refreshRepo(tabId);
}

export function followSession(tabId: string, event: ChatEvent): void {
  if (event.kind === 'cwd') {
    void followDirectory(tabId, event.cwd);
  } else if (event.kind === 'agent_worktree') {
    if (event.branch === null) void nameAgentWorktree(tabId, event.agent, event.path);
  } else if (event.kind === 'user' || event.kind === 'turn_start') {
    // Something was sent from here, so what went wrong before it is no longer the news.
    const { tabs, update } = useWorktreeStore.getState();
    if (tabs[tabId]?.launchError) {
      update(tabId, (worktrees) => ({ ...worktrees, launchError: null }));
    }
  }
}

async function followDirectory(tabId: string, reported: string): Promise<void> {
  const tab = useTerminalStore.getState().tabs[tabId];
  const chat = useChatStore.getState().chats[tabId];
  if (!tab || !chat) return;
  const report = nextReport++;
  latest.set(tabId, report);
  // The bridge takes a path only in its plain form.
  const cwd = guestPath(reported, tab.cwd) ?? reported;
  const folder = guestFolder(tab.cwd);
  if (folder !== null && cwd === guestPath(folder, tab.cwd)) {
    useChatStore.getState().setWorktree(tabId, null);
    return;
  }
  if (isInWorktree(cwd, chat.worktree) && chat.worktree?.isGuessed !== true) return;
  for (const delay of [0, ...STATUS_RETRY_MS]) {
    if (delay > 0) await sleep(delay);
    if (latest.get(tabId) !== report) return;
    const answer = await ask(tabId, { type: 'worktree_status', path: cwd, detail: false });
    if (latest.get(tabId) !== report) return;
    if (answer) {
      await settleWorktree(tabId, answer.worktree);
      return;
    }
    if (delay === 0) guessWorktree(tabId, cwd, folder);
  }
}

/** What the bridge said the directory is; what the worktree holds is counted after. */
async function settleWorktree(tabId: string, worktree: SessionWorktree | null): Promise<void> {
  useChatStore.getState().setWorktree(tabId, worktree);
  if (!worktree) return;
  void refreshSessionWorktree(tabId);
  if (worktree.isManaged) await announce(tabId);
}

/**
 * No answer in time. Nothing is claimed for a directory the tab was not launched into: a tab that
 * shows no worktree never removes one. A tab launched with `--worktree` whose directory is in the
 * CLI's folder is in that worktree, so closing it still asks and still frees the CLI's lock.
 */
function guessWorktree(tabId: string, cwd: string, folder: string | null): void {
  const launch = useTerminalStore.getState().tabs[tabId]?.worktree;
  const found = launch && folder !== null ? launchedWorktree(cwd, folder, launch.name) : null;
  if (!found) {
    useChatStore.getState().setWorktree(tabId, null);
    return;
  }
  const worktree: SessionWorktree = {
    ...found,
    branch: null,
    isManaged: true,
    isGuessed: true,
    changes: null,
    insertions: null,
    deletions: null,
    ahead: null,
  };
  useChatStore.getState().setWorktree(tabId, worktree);
  void announce(tabId);
}

/** Resolves once the tab's repository has answered or failed: the row names its default branch. */
function repoSettled(tabId: string): Promise<void> {
  const isSettled = () => useWorktreeStore.getState().tabs[tabId]?.repoState !== 'loading';
  if (isSettled()) return Promise.resolve();
  return new Promise((resolve) => {
    const done = () => {
      window.clearTimeout(timer);
      unsubscribe();
      resolve();
    };
    const unsubscribe = useWorktreeStore.subscribe(() => {
      if (isSettled()) done();
    });
    const timer = window.setTimeout(done, ANSWER_TIMEOUT_MS);
  });
}

/** The first row, with what is known of the session's worktree by the time the repository answered. */
async function announce(tabId: string): Promise<void> {
  const isDue = () =>
    useTerminalStore.getState().tabs[tabId]?.worktree !== undefined &&
    useChatStore.getState().chats[tabId]?.hasAnnouncedWorktree === false;
  if (!isDue()) return;
  await repoSettled(tabId);
  const launch = useTerminalStore.getState().tabs[tabId]?.worktree;
  const chat = useChatStore.getState().chats[tabId];
  const worktree = chat?.worktree;
  if (!launch || !chat || !worktree?.isManaged || !isDue()) return;
  const isCreated = !launch.isExisting && !announced.has(tabId);
  announced.add(tabId);
  useChatStore.getState().announceWorktree(tabId, {
    change: isCreated ? 'created' : 'opened',
    name: worktree.name,
    branch: worktree.branch,
    base: isCreated ? (chat.baseRef ?? launch.base) : null,
    defaultBranch: useWorktreeStore.getState().tabs[tabId]?.repo?.defaultBranch ?? null,
  });
  useTerminalStore.getState().nameWorktree(tabId, worktree.name);
}

/** The worktree the conversation itself is in: a subagent working there has none of its own. */
function conversationWorktree(tabId: string): SessionWorktree | null {
  return useChatStore.getState().chats[tabId]?.worktree ?? null;
}

/** A subagent's directory came without its branch: the bridge knows which worktree that is. */
async function nameAgentWorktree(tabId: string, agent: string, path: string): Promise<void> {
  if (isInWorktree(path, conversationWorktree(tabId))) return;
  const answer = await ask(tabId, { type: 'worktree_status', path, detail: false });
  const worktree = answer?.worktree;
  if (!worktree || worktree.path === conversationWorktree(tabId)?.path) return;
  useChatStore.getState().setTaskBranch(tabId, agent, worktree.branch ?? worktree.name);
}

export function forgetWorktrees(tabId: string): void {
  latest.delete(tabId);
  announced.delete(tabId);
  forgetBasePick(tabId);
  useWorktreeStore.getState().remove(tabId);
}
