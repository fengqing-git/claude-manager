// Test support for the worktree modules: a chat tab whose bridge is played by hand, so a test
// can read what the app asked and answer it as `guest/claude-gui/worktrees.py` would.
import { vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { TerminalHandlers } from '@/ipc/client';
import { startChatBridge } from '../bridgeSession';
import type { RepoInfo, SessionWorktree, WorktreeRow } from './worktreeModel';

export const ROOT = '/work/app';
export const SESSION_ID = '11111111-2222-4333-8444-555555555555';

export const REPO: RepoInfo = {
  state: 'ready',
  root: ROOT,
  branch: 'feature/x',
  head: '6ab2677',
  defaultBranch: 'main',
  isIgnored: true,
};

export function worktreePath(name: string): string {
  return `${ROOT}/.claude/worktrees/${name}`;
}

export function row(name: string, over: Partial<WorktreeRow> = {}): WorktreeRow {
  return {
    path: worktreePath(name),
    name,
    branch: `worktree-${name}`,
    changes: null,
    ahead: null,
    lastActiveAt: null,
    session: null,
    isBusy: false,
    isLocked: false,
    ...over,
  };
}

export function sessionWorktree(
  name: string,
  over: Partial<SessionWorktree> = {},
): SessionWorktree {
  return {
    path: worktreePath(name),
    name,
    branch: `worktree-${name}`,
    isManaged: true,
    changes: 0,
    insertions: 0,
    deletions: 0,
    ahead: 0,
    ...over,
  };
}

interface Asked {
  type: string;
  requestId: string;
  [field: string]: unknown;
}

/** Lets every answer already given, and every tab already closed, reach the code that waits for it. */
export async function settled(): Promise<void> {
  if (vi.isFakeTimers()) await vi.advanceTimersByTimeAsync(0);
  else await new Promise((resolve) => window.setTimeout(resolve, 0));
}

/** Whether a command carries every field `where` names, as given. */
function isLike(command: Asked, where: Record<string, unknown>): boolean {
  return Object.entries(where).every(([field, value]) => command[field] === value);
}

/**
 * Starts the tab's bridge on a session this test plays, as far as `ready`. `hello` brings the
 * chat up; `answer` gives the oldest unanswered command of a kind (and with the fields of
 * `where`, such as `{ detail: true }`) its answer.
 */
export function playBridge(tabId: string) {
  let handlers: TerminalHandlers | undefined;
  const written: string[] = [];
  const answered = new Set<string>();
  const close = vi.fn();
  const client = {
    attachTerminal(_params: unknown, taken: TerminalHandlers) {
      handlers = taken;
      return {
        write: (data: string | Uint8Array) => written.push(String(data)),
        pasteImage: async () => {},
        captureClipboardImage: async () => null,
        resize() {},
        ack() {},
        close,
      };
    },
  };
  const tab = useTerminalStore.getState().tabs[tabId];
  const args = startChatBridge(
    tabId,
    { client, instance: 'account' },
    tab?.cwd ?? ROOT,
    tab?.resume,
    tab?.mode,
    tab?.worktree,
  );
  const say = (message: unknown) =>
    handlers?.onData(new TextEncoder().encode(`${JSON.stringify(message)}\n`));
  const sent = (type?: string): Asked[] =>
    written
      .map((line) => JSON.parse(line) as Asked)
      .filter((command) => type === undefined || command.type === type);
  say({ type: 'ready', pluginDir: '/p', rendezvous: '/r.json', cli: '2.1.325' });

  return {
    args,
    say,
    sent,
    close,
    hello: (fields: object = {}) => say({ type: 'hello', protocol: 2, cli: '2.1.325', ...fields }),
    event: (event: object) => say({ type: 'event', event }),
    /** The commands of a kind that went out and have no answer yet. */
    waiting: (type: string, where: Record<string, unknown> = {}) =>
      sent(type).filter((command) => !answered.has(command.requestId) && isLike(command, where)),
    async answer(
      type: string,
      answer: object,
      where: Record<string, unknown> = {},
    ): Promise<Asked> {
      const command = sent(type).find(
        (asked) => !answered.has(asked.requestId) && isLike(asked, where),
      );
      if (!command) throw new Error(`no ${type} is waiting for an answer`);
      answered.add(command.requestId);
      say({ ...answer, requestId: command.requestId });
      await settled();
      return command;
    },
    /** The bridge's own session ends, as when the account stops. */
    end: () => handlers?.onEvent({ exit: { code: 0 } }),
  };
}

export type PlayedBridge = ReturnType<typeof playBridge>;

/** A Claude tab with the chat view, already running, in the repository's folder. */
export function openChatTab(
  options: Parameters<ReturnType<typeof useTerminalStore.getState>['openTab']>[3] = {},
  cwd = ROOT,
): string {
  const terminal = useTerminalStore.getState();
  const id = terminal.openTab(1, 'claude', cwd, { chat: true, ...options });
  terminal.updateTab(id, { phase: 'ready' });
  return id;
}

/** A tab whose chat is up and whose repository and worktrees have answered. */
export async function openReadyChat(
  options: Parameters<typeof openChatTab>[0] = {},
  rows: readonly WorktreeRow[] = [],
  repo: RepoInfo = REPO,
) {
  const tabId = openChatTab(options);
  const bridge = playBridge(tabId);
  bridge.hello();
  await bridge.answer('repo_info', { type: 'repo_info', ...repo });
  await bridge.answer('list_worktrees', {
    type: 'worktree_list',
    isPartial: false,
    worktrees: rows,
  });
  return { tabId, bridge };
}
