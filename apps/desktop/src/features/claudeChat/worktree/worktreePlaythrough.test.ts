// Plays worktrees on the mock through the app's own flows, the way the screens drive them: a
// conversation that moves to a new worktree with its first message, a launch that fails, the
// list and what its rows do, and closing tabs whose worktree holds work. Each tab's `claude` is
// started with the arguments `startChatBridge` resolved, as a tab's terminal starts it.
import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { TerminalSession } from '@/ipc/client';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { HOME, ids } from '@/ipc/mock/fixtures';
import { WORKTREE_SESSIONS } from '@/ipc/mock/scripts/chatWorktreeHistory';
import { peekHandover, takeHandover } from '../branch/handover';
import { answerRequest, closeChatBridge, forgetChat, startChatBridge } from '../bridgeSession';
import { useChatStore } from '../chatStore';
import { sendMessage } from '../composerSend';
import {
  openWorktreeChat,
  refreshWorktrees,
  removeWorktree,
  resumeWorktree,
  setWorktreeBase,
  setWorktreeName,
  setWorktreeSwitch,
} from './worktreeActions';
import {
  answerClose,
  type CloseOutcome,
  onCloseOutcome,
  requestCloseOtherTabs,
  requestCloseTab,
  useCloseAsk,
} from './worktreeClose';
import {
  launchForSession,
  launchInWorktree,
  useIsStartingWorktree,
  waitForPrompt,
  worktreeLaunchEnded,
  worktreeToStart,
} from './worktreeLaunch';
import type { WorktreeLaunch, WorktreeRow } from './worktreeModel';
import { useWorktreePrefs } from './worktreePrefs';
import { useWorktreeStore, worktreeUsers } from './worktreeStore';

/** Each tab's terminal: what it has printed, for the registry the modules read and type into. */
const terminals = vi.hoisted(
  () => new Map<string, { output: string; write(data: string): void; close(): void }>(),
);

vi.mock('@/features/terminal/terminalRegistry', () => ({
  // As the registry: the chat goes with the tab, then its terminal session ends.
  disposeTerminal(tabId: string) {
    forgetChat(tabId);
    const entry = terminals.get(tabId);
    terminals.delete(tabId);
    entry?.close();
  },
  readTerminalTail: (tabId: string, rows: number) => tail(terminals.get(tabId)?.output, rows),
  inputTerminal: (tabId: string, data: string) => terminals.get(tabId)?.write(data),
}));

const ESC = String.fromCharCode(27);
const SLOT = 1;
const CWD = `${HOME}/Developer/app`;
const WORKTREES = `${CWD}/.claude/worktrees`;
const DRAFT = { text: '修正登入逾時', images: [new Blob(['png'], { type: 'image/png' })] };

/** The last rows of a terminal's output with its escape sequences taken out, as xterm shows it. */
function tail(output = '', rows = 1): string {
  const plain = output
    .split(ESC)
    .map((part, index) => (index === 0 ? part : part.replace(/^\[[0-9;?]*[A-Za-z]/, '')))
    .join('')
    .replaceAll('\r', '');
  const lines = plain.split('\n');
  while (lines.length > 0 && lines.at(-1)?.trim() === '') lines.pop();
  return lines.slice(-rows).join('\n');
}

let connection: MockConnection;
let outcomes: CloseOutcome[] = [];
let stopListening = () => {};

const terminal = () => useTerminalStore.getState();
const tabIds = () => terminal().order[SLOT] ?? [];
/** Lets the mock's clock run, and the import through which a closed tab's terminal goes land. */
async function pass(milliseconds: number): Promise<void> {
  await vi.advanceTimersByTimeAsync(milliseconds);
  await vi.dynamicImportSettled();
}
const chat = (tabId: string) => {
  const found = useChatStore.getState().chats[tabId];
  if (!found) throw new Error(`no chat for ${tabId}`);
  return found;
};
const worktrees = (tabId: string) => {
  const found = useWorktreeStore.getState().tabs[tabId];
  if (!found) throw new Error(`no worktree state for ${tabId}`);
  return found;
};
const rowNamed = (tabId: string, name: string): WorktreeRow => {
  const found = worktrees(tabId).rows.find((row) => row.name === name);
  if (!found) throw new Error(`no worktree ${name}`);
  return found;
};

/** Lets the mock's clock run until `promise` settles. */
async function settle<T>(promise: Promise<T>): Promise<T> {
  let result: { value: T } | null = null;
  void promise.then((value) => {
    result = { value };
  });
  for (let waited = 0; result === null && waited < 120_000; waited += 50) await pass(50);
  if (result === null) throw new Error('never settled');
  return (result as { value: T }).value;
}

/**
 * Starts a tab the way its terminal view does: the bridge first, then `claude` with the
 * arguments the bridge resolved, its events handled as the terminal registry handles them.
 */
async function connect(tabId: string): Promise<string[]> {
  const tab = terminal().tabs[tabId];
  if (!tab) throw new Error(`no tab ${tabId}`);
  const args = await settle(
    startChatBridge(
      tabId,
      { client: connection.client, instance: ids.work },
      tab.cwd,
      tab.resume,
      tab.mode,
      tab.worktree,
    ),
  );
  const decoder = new TextDecoder();
  const entry = {
    output: '',
    write: (data: string) => session.write(data),
    close: () => session.close(),
  };
  terminals.set(tabId, entry);
  const session: TerminalSession = connection.client.attachTerminal(
    {
      instance: ids.work,
      program: { claude: { args } },
      cwd: tab.cwd,
      tty: { cols: 100, rows: 30, term: 'xterm-256color' },
      env: { colorterm: 'truecolor', termProgram: 'ClaudeManager', termProgramVersion: '0.0.0' },
      origin: 'Claude Manager',
      clipboard: true,
    },
    {
      onData: (data) => {
        entry.output += decoder.decode(data);
      },
      onEvent: (event) => {
        const { updateTab } = terminal();
        if ('ready' in event) updateTab(tabId, { phase: 'ready' });
        else if ('exit' in event) {
          updateTab(tabId, {
            phase: 'exited',
            exitCode: 'code' in event.exit ? event.exit.code : 1,
          });
          closeChatBridge(tabId);
          worktreeLaunchEnded(tabId);
        } else if ('error' in event) {
          updateTab(tabId, { phase: 'failed', error: event.error });
          closeChatBridge(tabId);
        }
      },
    },
  );
  await pass(1500);
  return args;
}

async function open(options: { worktree?: WorktreeLaunch } = {}): Promise<string> {
  const tabId = terminal().openTab(SLOT, 'claude', CWD, { chat: true, ...options });
  await connect(tabId);
  return tabId;
}

/** Allows the command the mock's turn asks about, so the turn ends. */
async function finishTurn(tabId: string) {
  await pass(1000);
  const request = chat(tabId).items.findLast((item) => item.kind === 'request');
  if (request) answerRequest(tabId, request.id, 'allow');
  await pass(1000);
}

/** What the composer does on send: a worktree launch when the switch asks for one. */
async function sendFrom(tabId: string, draft = DRAFT): Promise<string> {
  const start = await settle(worktreeToStart(tabId));
  if (!start || !('launch' in start)) throw new Error('not a worktree launch');
  const before = new Set(tabIds());
  expect(launchInWorktree(tabId, start.launch, draft)).toBe(true);
  const opened = tabIds().find((id) => !before.has(id));
  if (!opened) throw new Error('no tab was opened');
  return opened;
}

/** What the chat view and the composer do with a handover that is to be sent. */
async function deliverHandover(tabId: string): Promise<boolean> {
  const handover = takeHandover(tabId);
  if (!handover?.send) return false;
  const isReady = await settle(waitForPrompt(tabId));
  return isReady && (await settle(sendMessage(tabId, handover.text.trim(), [])));
}

/** A conversation started in a new worktree whose first turn left work there. */
async function startWithWork(name: string): Promise<string> {
  const first = await open();
  setWorktreeSwitch(first, true);
  setWorktreeName(first, name);
  const tabId = await sendFrom(first, { text: '登入失敗', images: [] });
  await connect(tabId);
  expect(await deliverHandover(tabId)).toBe(true);
  await finishTurn(tabId);
  return tabId;
}

beforeEach(() => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
  outcomes = [];
  stopListening = onCloseOutcome((outcome) => outcomes.push(outcome));
});

afterEach(async () => {
  stopListening();
  for (const tabId of Object.keys(terminal().tabs)) {
    takeHandover(tabId);
    forgetChat(tabId);
    terminals.get(tabId)?.close();
  }
  terminals.clear();
  terminal().closeAll();
  await pass(100);
  connection.dispose();
  useWorktreePrefs.setState({ folders: {}, askedRoots: [] });
  vi.useRealTimers();
});

describe('starting a conversation in a worktree', () => {
  it('moves the first message to a tab that starts in the worktree, and sends it there', async () => {
    const first = await open();
    expect(chat(first).phase).toBe('active');
    expect(worktrees(first)).toMatchObject({
      repoState: 'ready',
      repo: { state: 'ready', root: CWD, defaultBranch: 'main', isIgnored: true },
      listState: 'ready',
      base: 'fresh',
    });
    useChatStore.getState().receive(first, {
      type: 'event',
      event: { kind: 'effort', requestId: null, level: 'max', text: '' },
    });
    setWorktreeSwitch(first, true);
    setWorktreeName(first, ' fix-timeout ');

    const second = await sendFrom(first);
    expect(tabIds()).toEqual([second]);
    expect(terminal().tabs[second]).toMatchObject({
      kind: 'claude',
      cwd: CWD,
      chat: true,
      worktree: { name: 'fix-timeout', base: 'fresh', setsBase: false, isExisting: false },
    });
    const starting = renderHook(() => useIsStartingWorktree(second));
    expect(starting.result.current).toBe(true);
    expect(peekHandover(second)).toEqual({
      text: DRAFT.text,
      saved: null,
      waiting: DRAFT.images,
      send: true,
    });

    const args = await connect(second);
    expect(args.slice(-2)).toEqual(['--worktree', 'fix-timeout']);
    expect(JSON.parse(args[args.indexOf('--settings') + 1] ?? '{}')).not.toHaveProperty('worktree');
    expect(args).toEqual(expect.arrayContaining(['--effort', 'max']));
    expect(chat(second)).toMatchObject({ phase: 'active', effort: 'max', baseRef: 'fresh' });
    expect(chat(second).worktree).toMatchObject({
      path: `${WORKTREES}/fix-timeout`,
      name: 'fix-timeout',
      branch: 'worktree-fix-timeout',
      isManaged: true,
    });
    expect(chat(second).items).toEqual([
      {
        kind: 'worktree',
        id: 'worktree-start',
        change: 'created',
        name: 'fix-timeout',
        branch: 'worktree-fix-timeout',
        base: 'fresh',
        defaultBranch: 'main',
      },
    ]);
    expect(starting.result.current).toBe(true);

    await act(async () => {
      expect(await deliverHandover(second)).toBe(true);
      await pass(500);
    });
    expect(chat(second).items).toContainEqual(
      expect.objectContaining({ kind: 'user', text: DRAFT.text }),
    );
    expect(starting.result.current).toBe(false);
    // The row was added once; the conversation can no longer move to another worktree.
    expect(chat(second).items.filter((item) => item.kind === 'worktree')).toHaveLength(1);
    expect(await settle(worktreeToStart(second))).toBeNull();
  });

  it('passes a base the person picked, and keeps the name the CLI chose for the tab', async () => {
    const first = await open();
    setWorktreeSwitch(first, true);
    setWorktreeBase(first, 'head');
    const second = await sendFrom(first);
    expect(terminal().tabs[second]?.worktree).toEqual({
      name: null,
      base: 'head',
      setsBase: true,
      isExisting: false,
    });

    const args = await connect(second);
    expect(args.at(-1)).toBe('--worktree');
    expect(JSON.parse(args[args.indexOf('--settings') + 1] ?? '{}')).toMatchObject({
      worktree: { baseRef: 'head' },
    });
    expect(chat(second).items[0]).toMatchObject({
      change: 'created',
      name: 'bright-running-fox',
      base: 'head',
    });
    // Starting the tab's conversation again, before anything was said, opens the same worktree.
    expect(terminal().tabs[second]?.worktree?.name).toBe('bright-running-fox');
    expect(launchForSession(second)).toEqual({
      worktree: { name: 'bright-running-fox', base: 'fresh', setsBase: false, isExisting: true },
    });
  });

  it('gives the message back in a plain tab, with the CLI’s reason, when the worktree cannot be made', async () => {
    connection.scenarios.failNextWorktree();
    const first = await open();
    setWorktreeSwitch(first, true);
    setWorktreeName(first, 'fix-timeout');
    const failed = await sendFrom(first);

    await connect(failed);
    expect(terminal().tabs[failed]).toBeUndefined();
    const [plain = ''] = tabIds();
    expect(tabIds()).toEqual([plain]);
    expect(terminal().tabs[plain]).toMatchObject({ kind: 'claude', cwd: CWD, chat: true });
    expect(terminal().tabs[plain]).not.toHaveProperty('worktree');
    expect(worktrees(plain)).toMatchObject({ isOn: true, name: 'fix-timeout' });
    expect(worktrees(plain).launchError?.reason).toMatch(/^Error creating worktree: \S/);
    expect(peekHandover(plain)).toEqual({ text: DRAFT.text, saved: null, waiting: DRAFT.images });

    // The plain tab's own session starts as usual, and sending tries the worktree again.
    await connect(plain);
    expect(chat(plain)).toMatchObject({ phase: 'active', worktree: null });
    expect(worktrees(plain).launchError).not.toBeNull();
    expect(await settle(worktreeToStart(plain))).toEqual({
      launch: { name: 'fix-timeout', base: 'fresh', setsBase: false, isExisting: false },
    });
  });
});

describe('the worktree list', () => {
  it('lists the worktrees newest first, resumes one, and goes to the tab that has it', async () => {
    const tabId = await open();
    expect(worktrees(tabId).hasDetail).toBe(false);
    refreshWorktrees(tabId, true);
    await pass(500);
    expect(worktrees(tabId)).toMatchObject({ listState: 'ready', hasDetail: true });
    expect(worktrees(tabId).rows.map((row) => row.name)).toEqual([
      'fix-login',
      'bench-cache',
      'cm-work-12',
    ]);
    const fixLogin = rowNamed(tabId, 'fix-login');
    expect(fixLogin).toMatchObject({
      path: `${WORKTREES}/fix-login`,
      branch: 'worktree-fix-login',
      changes: 3,
      ahead: 2,
      session: WORKTREE_SESSIONS.fixLogin,
      isBusy: false,
    });

    // An unused tab gives its place to the resumed conversation.
    resumeWorktree(tabId, fixLogin);
    const [resumed = ''] = tabIds();
    expect(resumed).not.toBe(tabId);
    expect(tabIds()).toEqual([resumed]);
    expect(terminal().tabs[resumed]).toMatchObject({ resume: WORKTREE_SESSIONS.fixLogin });
    expect(terminal().tabs[resumed]).not.toHaveProperty('worktree');
    const args = await connect(resumed);
    expect(args.slice(-2)).toEqual(['--resume', WORKTREE_SESSIONS.fixLogin]);
    expect(chat(resumed).worktree).toMatchObject({ name: 'fix-login', isManaged: true });
    expect(chat(resumed).items.some((item) => item.id === 'worktree-start')).toBe(false);
    expect(worktreeUsers().get(fixLogin.path)).toBe(resumed);

    const other = await open();
    expect(terminal().active[SLOT]).toBe(other);
    resumeWorktree(other, fixLogin);
    expect(terminal().active[SLOT]).toBe(resumed);
    expect(tabIds()).toEqual([resumed, other]);
  });

  it('starts a new conversation in a worktree that is there, and shows it as opened', async () => {
    const tabId = await open();
    refreshWorktrees(tabId, true);
    await pass(500);
    openWorktreeChat(tabId, rowNamed(tabId, 'bench-cache'));
    const [opened = ''] = tabIds();
    expect(opened).not.toBe(tabId);
    expect(terminal().tabs[opened]?.worktree).toEqual({
      name: 'bench-cache',
      base: 'fresh',
      setsBase: false,
      isExisting: true,
    });
    const args = await connect(opened);
    expect(args.slice(-2)).toEqual(['--worktree', 'bench-cache']);
    expect(chat(opened).items[0]).toMatchObject({
      kind: 'worktree',
      change: 'opened',
      name: 'bench-cache',
      base: null,
    });
  });

  it('removes a clean worktree at once, refuses one with work unless forced, and leaves one in use', async () => {
    const tabId = await open();
    refreshWorktrees(tabId, true);
    await pass(500);

    const removal = removeWorktree(tabId, rowNamed(tabId, 'cm-work-12'), false);
    expect(worktrees(tabId).removing).toEqual([`${WORKTREES}/cm-work-12`]);
    expect(await settle(removal)).toEqual({ ok: true, reason: '', isBranchDeleted: false });
    await pass(500);
    expect(worktrees(tabId).removing).toEqual([]);
    expect(worktrees(tabId).rows.map((row) => row.name)).toEqual(['fix-login', 'bench-cache']);

    const fixLogin = rowNamed(tabId, 'fix-login');
    expect(await settle(removeWorktree(tabId, fixLogin, false))).toMatchObject({
      ok: false,
      reason: 'dirty',
    });
    await pass(500);
    expect(worktrees(tabId).rows.map((row) => row.name)).toContain('fix-login');
    expect(await settle(removeWorktree(tabId, fixLogin, true))).toEqual({
      ok: true,
      reason: '',
      isBranchDeleted: true,
    });
    await pass(500);
    expect(worktrees(tabId).rows.map((row) => row.name)).toEqual(['bench-cache']);

    const holder = await open({
      worktree: { name: 'bench-cache', base: 'fresh', setsBase: false, isExisting: true },
    });
    expect(chat(holder).worktree?.name).toBe('bench-cache');
    expect(await settle(removeWorktree(tabId, rowNamed(tabId, 'bench-cache'), true))).toEqual({
      ok: false,
      reason: 'busy',
      isBranchDeleted: false,
    });
    refreshWorktrees(tabId, true);
    await pass(500);
    expect(worktrees(tabId).rows.map((row) => row.name)).toEqual(['bench-cache']);
  });
});

describe('closing a tab whose session is in a worktree', () => {
  it('removes a clean worktree with its tab, without a question', async () => {
    connection.scenarios.worktreeWork(false);
    const watcher = await open();
    const tabId = await startWithWork('fix-timeout');
    requestCloseTab(tabId);
    await pass(2000);
    expect(terminal().tabs[tabId]).toBeUndefined();
    expect(outcomes).toEqual([{ kind: 'removed', name: 'fix-timeout', reason: '' }]);
    refreshWorktrees(watcher, true);
    await pass(500);
    expect(worktrees(watcher).rows.map((row) => row.name)).not.toContain('fix-timeout');
  });

  it('asks about one that holds work: cancel leaves it, remove takes it with the tab', async () => {
    const watcher = await open();
    const tabId = await startWithWork('fix-timeout');
    const ask = renderHook(() => useCloseAsk(SLOT));
    await act(async () => {
      requestCloseTab(tabId);
      await pass(200);
    });
    expect(ask.result.current).toMatchObject({
      tabId,
      name: 'fix-timeout',
      branch: 'worktree-fix-timeout',
      changes: 3,
      ahead: 2,
    });
    expect(terminal().tabs[tabId]?.phase).toBe('ready');
    expect(chat(tabId).phase).toBe('active');

    act(() => answerClose(tabId, 'cancel'));
    expect(ask.result.current).toBeNull();
    expect(terminal().tabs[tabId]).toBeDefined();

    await act(async () => {
      requestCloseTab(tabId);
      await pass(200);
    });
    expect(ask.result.current?.tabId).toBe(tabId);
    await act(async () => {
      answerClose(tabId, 'remove');
      await pass(2000);
    });
    expect(terminal().tabs[tabId]).toBeUndefined();
    expect(outcomes).toEqual([{ kind: 'removed', name: 'fix-timeout', reason: '' }]);
    refreshWorktrees(watcher, true);
    await pass(500);
    expect(worktrees(watcher).rows.map((row) => row.name)).not.toContain('fix-timeout');
  });

  it('closes the other tabs in order, asking about each worktree with work in turn', async () => {
    const kept = await open();
    const first = await startWithWork('fix-timeout');
    const plain = await open();
    const second = await startWithWork('bench-run');
    expect(tabIds()).toEqual([kept, first, plain, second]);
    const ask = renderHook(() => useCloseAsk(SLOT));

    await act(async () => {
      requestCloseOtherTabs(SLOT, kept);
      await pass(500);
    });
    expect(tabIds()).toEqual([kept, first, second]);
    expect(ask.result.current?.name).toBe('fix-timeout');

    await act(async () => {
      answerClose(first, 'keep');
      await pass(500);
    });
    expect(ask.result.current?.name).toBe('bench-run');
    await act(async () => {
      answerClose(second, 'keep');
      await pass(500);
    });
    expect(ask.result.current).toBeNull();
    expect(tabIds()).toEqual([kept]);
    expect(outcomes).toEqual([
      { kind: 'kept', name: 'fix-timeout', reason: '' },
      { kind: 'kept', name: 'bench-run', reason: '' },
    ]);
    refreshWorktrees(kept, true);
    await pass(500);
    expect(worktrees(kept).rows.slice(0, 2)).toMatchObject([
      { name: 'bench-run', changes: 3, ahead: 2, isBusy: false },
      { name: 'fix-timeout', changes: 3, ahead: 2, isBusy: false },
    ]);
  });
});
