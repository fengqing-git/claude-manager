// Plays the mock's worktree situations through the app's own bridge session and stores: what the
// developer page's switches and the scripted prompts lead to is what the screens are drawn from.
// Messages are entered in the box of each tab's `claude`, as the composer sends them.
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { answerRequest, forgetChat, startChatBridge } from '@/features/claudeChat/bridgeSession';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { sendMessage } from '@/features/claudeChat/composerSend';
import { refreshWorktrees } from '@/features/claudeChat/worktree/worktreeActions';
import {
  answerClose,
  type CloseOutcome,
  onCloseOutcome,
  requestCloseTab,
} from '@/features/claudeChat/worktree/worktreeClose';
import type { WorktreeLaunch } from '@/features/claudeChat/worktree/worktreeModel';
import { useWorktreeStore } from '@/features/claudeChat/worktree/worktreeStore';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { ids } from './fixtures';
import { createMockConnection, type MockConnection } from './index';
import { CWD, startClaude } from './scripts/chatHarness';
import { WORKTREE_SESSIONS } from './scripts/chatWorktreeHistory';

/** Each tab's `claude`, which the terminal registry types into. */
const claudes = vi.hoisted(() => new Map<string, { write(text: string): void }>());

vi.mock('@/features/terminal/terminalRegistry', async (original) => ({
  ...(await original<typeof import('@/features/terminal/terminalRegistry')>()),
  inputTerminal: (tabId: string, data: string) => claudes.get(tabId)?.write(data),
  readTerminalTail: () => '',
}));

const WORKTREES = `${CWD}/.claude/worktrees`;
const SLOT = 1;
const NEW: WorktreeLaunch = {
  name: 'fix-timeout',
  base: 'fresh',
  setsBase: false,
  isExisting: false,
};

let connection: MockConnection;
const opened: string[] = [];
let outcomes: CloseOutcome[] = [];
let stopListening = () => {};

const chatOf = (tabId: string) => {
  const chat = useChatStore.getState().chats[tabId];
  if (!chat) throw new Error('no chat');
  return chat;
};
const worktreesOf = (tabId: string) => {
  const worktrees = useWorktreeStore.getState().tabs[tabId];
  if (!worktrees) throw new Error('no worktree state');
  return worktrees;
};
const pass = (milliseconds: number) => vi.advanceTimersByTimeAsync(milliseconds);

/** Opens a chat tab the way the app does: the bridge first, then `claude` with its arguments. */
async function openTab(options: { worktree?: WorktreeLaunch; resume?: string } = {}) {
  const tabId = useTerminalStore
    .getState()
    .openTab(SLOT, 'claude', CWD, { chat: true, ...options });
  opened.push(tabId);
  const args = startChatBridge(
    tabId,
    { client: connection.client, instance: ids.work },
    CWD,
    options.resume,
    undefined,
    options.worktree,
  );
  await pass(100);
  const claude = startClaude(connection, await args);
  claudes.set(tabId, claude);
  await pass(1500);
  // As the tab's terminal does once its session is up.
  if (claude.exitCode() === null) useTerminalStore.getState().updateTab(tabId, { phase: 'ready' });
  return { tabId, claude };
}

/** The names in the worktree list of a tab, read again with what each holds. */
async function listedIn(tabId: string) {
  refreshWorktrees(tabId, true);
  await pass(500);
  return worktreesOf(tabId).rows.map((row) => row.name);
}

const isOpen = (tabId: string) => useTerminalStore.getState().tabs[tabId] !== undefined;

const say = (tabId: string, text: string) => void sendMessage(tabId, text, []);

/** Sends a default prompt and allows the command it works up to. */
async function talk(tabId: string, prompt: string) {
  say(tabId, prompt);
  await pass(1200);
  const request = chatOf(tabId).items.findLast((item) => item.kind === 'request');
  if (request) answerRequest(tabId, request.id, 'allow');
  await pass(1000);
}

beforeEach(() => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
  outcomes = [];
  stopListening = onCloseOutcome((outcome) => outcomes.push(outcome));
});

afterEach(() => {
  stopListening();
  claudes.clear();
  for (const tabId of opened.splice(0)) {
    forgetChat(tabId);
    useTerminalStore.getState().closeTab(tabId);
  }
  connection.dispose();
  vi.useRealTimers();
});

it('shows a conversation started in a new worktree: the first row, the session’s worktree, its work', async () => {
  const { tabId } = await openTab({ worktree: NEW });
  expect(chatOf(tabId).phase).toBe('active');
  expect(chatOf(tabId).baseRef).toBe('fresh');
  expect(chatOf(tabId).worktree).toEqual({
    path: `${WORKTREES}/fix-timeout`,
    name: 'fix-timeout',
    branch: 'worktree-fix-timeout',
    isManaged: true,
    changes: 0,
    insertions: 0,
    deletions: 0,
    ahead: 0,
  });
  expect(chatOf(tabId).items).toEqual([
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
  expect(worktreesOf(tabId).repo).toMatchObject({ state: 'ready', root: CWD, isIgnored: true });
  expect(worktreesOf(tabId).rows.map((row) => row.name)).toEqual([
    'fix-timeout',
    'fix-login',
    'bench-cache',
    'cm-work-12',
  ]);

  await talk(tabId, '登入失敗');
  refreshWorktrees(tabId, true);
  await pass(500);
  expect(worktreesOf(tabId).rows[0]).toMatchObject({
    name: 'fix-timeout',
    changes: 3,
    ahead: 2,
    session: chatOf(tabId).sessionId,
    isBusy: true,
  });
});

it('shows the base the person chose, and a worktree the CLI named', async () => {
  const launch: WorktreeLaunch = { name: null, base: 'head', setsBase: true, isExisting: false };
  const { tabId } = await openTab({ worktree: launch });
  expect(chatOf(tabId).baseRef).toBe('head');
  expect(chatOf(tabId).items[0]).toMatchObject({
    change: 'created',
    name: 'bright-running-fox',
    branch: 'worktree-bright-running-fox',
    base: 'head',
  });
  expect(useTerminalStore.getState().tabs[tabId]?.worktree?.name).toBe('bright-running-fox');
});

it('shows a worktree that was there as opened, and a resumed session back in its worktree', async () => {
  const existing = await openTab({
    worktree: { name: 'fix-login', base: 'fresh', setsBase: false, isExisting: true },
  });
  expect(chatOf(existing.tabId).items[0]).toMatchObject({
    change: 'opened',
    name: 'fix-login',
    base: null,
  });

  const resumed = await openTab({ resume: WORKTREE_SESSIONS.benchCache });
  expect(chatOf(resumed.tabId).sessionId).toBe(WORKTREE_SESSIONS.benchCache);
  expect(chatOf(resumed.tabId).worktree).toMatchObject({ name: 'bench-cache', ahead: 2 });
  // Its past shows Claude entering the worktree, leaving it, and going back in.
  const moves = chatOf(resumed.tabId).items.flatMap((item) =>
    item.kind === 'worktree' ? [`${item.change} ${item.name}`] : [],
  );
  expect(moves).toEqual(['entered bench-cache', 'left ', 'entered bench-cache']);
});

it('leaves no chat and prints the CLI’s reason when the worktree cannot be made', async () => {
  connection.scenarios.failNextWorktree();
  const { tabId, claude } = await openTab({ worktree: NEW });
  expect(claude.exitCode()).toBe(1);
  expect(claude.screen()).toContain('Error creating worktree: ');
  expect(chatOf(tabId).phase).not.toBe('active');
  expect(chatOf(tabId).worktree).toBeNull();
});

it('follows Claude into a worktree and out again, with a row for each', async () => {
  const { tabId } = await openTab();
  expect(chatOf(tabId).worktree).toBeNull();

  say(tabId, '進入 worktree 再開始');
  await pass(500);
  expect(chatOf(tabId).items.at(-1)).toMatchObject({ kind: 'tool', tool: 'EnterWorktree' });
  await pass(1000);
  expect(chatOf(tabId).worktree).toMatchObject({ name: 'bright-running-fox', isManaged: true });
  expect(chatOf(tabId).items).toContainEqual({
    kind: 'worktree',
    id: 'tool-enter-mock-turn-1',
    change: 'entered',
    name: 'bright-running-fox',
    branch: 'worktree-bright-running-fox',
    base: null,
    defaultBranch: null,
  });
  // No row says the conversation started there: it did not.
  expect(chatOf(tabId).items.some((item) => item.id === 'worktree-start')).toBe(false);

  // The mock's terminal takes the next Enter once it has printed its own answer.
  await pass(1000);
  say(tabId, '離開 worktree');
  await pass(1500);
  expect(chatOf(tabId).worktree).toBeNull();
  expect(chatOf(tabId).items).toContainEqual({
    kind: 'worktree',
    id: 'tool-exit-mock-turn-2',
    change: 'left',
    name: 'bright-running-fox',
    branch: 'worktree-bright-running-fox',
    base: null,
    defaultBranch: null,
  });
  expect(chatOf(tabId).isRunning).toBe(false);
});

it('marks the command kept out of the main folder as blocked by the worktree, not as failed', async () => {
  const { tabId } = await openTab({ worktree: NEW });
  say(tabId, '看一下主要資料夾');
  await pass(1500);
  const calls = chatOf(tabId).items.flatMap((item) => (item.kind === 'tool' ? [item] : []));
  expect(calls.find((call) => call.id === 'tool-main-mock-turn-1')).toMatchObject({
    state: 'error',
    blocked: 'worktree',
    output: expect.stringContaining('is isolated in the worktree'),
  });
  expect(calls.find((call) => call.id === 'tool-here-mock-turn-1')).toMatchObject({
    state: 'done',
  });
});

it('names the branch of the subagent that works in a worktree of its own', async () => {
  const { tabId } = await openTab();
  say(tabId, '放到背景去做');
  await pass(1500);
  const branches = chatOf(tabId).tasks.map((task) => [task.title, task.branch]);
  expect(branches).toContainEqual([
    '補上 token 更新的測試',
    expect.stringMatching(/^worktree-agent-/),
  ]);
  expect(branches).toContainEqual(['找出所有 token 用法', null]);
});

it('removes a clean worktree with its tab, without a question', async () => {
  connection.scenarios.worktreeWork(false);
  const other = await openTab();
  const { tabId, claude } = await openTab({ worktree: NEW });
  await talk(tabId, '登入失敗');
  expect(await listedIn(other.tabId)).toContain('fix-timeout');

  requestCloseTab(tabId);
  await pass(200);
  expect(isOpen(tabId)).toBe(false);
  // The tab's terminal session ends with the tab; the bridge waits for that before it removes.
  claude.close();
  await pass(1000);
  expect(outcomes).toEqual([{ kind: 'removed', name: 'fix-timeout', reason: '' }]);
  expect(await listedIn(other.tabId)).not.toContain('fix-timeout');
});

it('asks about a worktree that holds work, and keeps it when the person says so', async () => {
  const other = await openTab();
  const { tabId, claude } = await openTab({ worktree: NEW });
  await talk(tabId, '登入失敗');

  requestCloseTab(tabId);
  await pass(200);
  expect(isOpen(tabId)).toBe(true);
  expect(outcomes).toEqual([]);

  answerClose(tabId, 'keep');
  claude.close();
  await pass(1000);
  expect(isOpen(tabId)).toBe(false);
  expect(outcomes).toEqual([{ kind: 'kept', name: 'fix-timeout', reason: '' }]);
  expect(await listedIn(other.tabId)).toContain('fix-timeout');
  expect(worktreesOf(other.tabId).rows[0]).toMatchObject({
    name: 'fix-timeout',
    changes: 3,
    ahead: 2,
    isBusy: false,
  });
});

it('removes that worktree and its work when the person says so', async () => {
  const other = await openTab();
  const { tabId, claude } = await openTab({ worktree: NEW });
  await talk(tabId, '登入失敗');
  requestCloseTab(tabId);
  await pass(200);

  answerClose(tabId, 'remove');
  claude.close();
  await pass(1000);
  expect(isOpen(tabId)).toBe(false);
  expect(outcomes).toEqual([{ kind: 'removed', name: 'fix-timeout', reason: '' }]);
  expect(await listedIn(other.tabId)).not.toContain('fix-timeout');
});

it('says why a removal failed, and leaves the worktree', async () => {
  const other = await openTab();
  const { tabId, claude } = await openTab({ worktree: NEW });
  await talk(tabId, '登入失敗');
  requestCloseTab(tabId);
  await pass(200);

  connection.scenarios.failNextWorktreeRemoval();
  answerClose(tabId, 'remove');
  claude.close();
  await pass(1000);
  expect(outcomes).toEqual([{ kind: 'failed', name: 'fix-timeout', reason: 'busy' }]);
  expect(await listedIn(other.tabId)).toContain('fix-timeout');
});
