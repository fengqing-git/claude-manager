import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { peekHandover, takeHandover } from '../branch/handover';
import { DEFAULT_EFFORT, forgetChat } from '../bridgeSession';
import { useChatStore } from '../chatStore';
import { relaunch } from '../relaunch';
import { setWorktreeBase, setWorktreeName, setWorktreeSwitch } from './worktreeActions';
import {
  failureReason,
  launchForSession,
  launchInWorktree,
  useCanStartInWorktree,
  useIsStartingWorktree,
  waitForPrompt,
  worktreeLaunchEnded,
  worktreeToStart,
} from './worktreeLaunch';
import type { WorktreeLaunch } from './worktreeModel';
import { useWorktreePrefs } from './worktreePrefs';
import { hasPickedBase, useWorktreeStore } from './worktreeStore';
import {
  openChatTab,
  openReadyChat,
  playBridge,
  REPO,
  ROOT,
  row,
  SESSION_ID,
  sessionWorktree,
  settled,
} from './worktreeTestBridge';

const screen = vi.hoisted(() => ({ text: '' }));

vi.mock('@/features/terminal/terminalRegistry', () => ({
  disposeTerminal: (id: string) => forgetChat(id),
  readTerminalTail: () => screen.text,
}));

const RULE = '─'.repeat(40);
const PROMPT = [RULE, '❯ ', RULE, '  ? for shortcuts'].join('\n');
const LAUNCH: WorktreeLaunch = {
  name: 'fix-login',
  base: 'fresh',
  setsBase: false,
  isExisting: false,
};
const DRAFT = { text: '修正登入逾時', images: [new Blob(['png'], { type: 'image/png' })] };

const terminal = () => useTerminalStore.getState();
const chats = () => useChatStore.getState();

/** The CLI says the tab's session thinks at `level`. */
function thinkAt(tabId: string, level: 'low' | 'max' | 'auto') {
  chats().receive(tabId, {
    type: 'event',
    event: { kind: 'effort', requestId: null, level, text: '' },
  });
}

/** The CLI says the tab's session runs on `model`. */
function runOn(tabId: string, model: string) {
  chats().receive(tabId, {
    type: 'event',
    event: { kind: 'model', requestId: null, model, text: '' },
  });
}
const tabIds = () => terminal().order[1] ?? [];
const worktrees = (tabId: string) => useWorktreeStore.getState().tabs[tabId];

/** A chat that is up, in a repository, with the switch on. */
async function openSwitched(rows = [row('fix-login')]) {
  const opened = await openReadyChat({}, rows);
  setWorktreeSwitch(opened.tabId, true);
  return opened;
}

afterEach(async () => {
  vi.useRealTimers();
  screen.text = '';
  for (const id of Object.keys(terminal().tabs)) {
    takeHandover(id);
    forgetChat(id);
  }
  terminal().closeAll();
  useWorktreePrefs.setState({ folders: {}, askedRoots: [] });
  await settled();
});

describe('whether a tab can still start in a worktree', () => {
  const can = (tabId: string) => renderHook(() => useCanStartInWorktree(tabId));

  it('can, while nothing was said in a tab that started in its folder', async () => {
    const { tabId } = await openReadyChat();
    expect(can(tabId).result.current).toBe(true);
  });

  it('cannot once a message is in the conversation', async () => {
    const { tabId } = await openReadyChat();
    const { result } = can(tabId);
    act(() => chats().addPrompt(tabId, 'hello'));
    expect(result.current).toBe(false);
  });

  it('cannot in a tab that resumed a session, started in a worktree, or is in one', async () => {
    const resumed = await openReadyChat({ resume: SESSION_ID });
    expect(can(resumed.tabId).result.current).toBe(false);
    const launched = await openReadyChat({ worktree: LAUNCH });
    expect(can(launched.tabId).result.current).toBe(false);
    const entered = await openReadyChat();
    const { result } = can(entered.tabId);
    act(() => chats().setWorktree(entered.tabId, sessionWorktree('x')));
    expect(result.current).toBe(false);
    expect(can('tab-nowhere').result.current).toBe(false);
  });

  it('still can after only worktree rows and notices', async () => {
    const { tabId, bridge } = await openReadyChat();
    bridge.event({ kind: 'tool_start', id: 'e', tool: 'EnterWorktree', input: { name: 'x' } });
    bridge.event({ kind: 'tool_end', id: 'e', isError: true, text: 'no' });
    expect(can(tabId).result.current).toBe(true);
  });
});

describe('worktreeToStart', () => {
  it('is an ordinary send while the switch is off', async () => {
    const { tabId } = await openReadyChat();
    await expect(worktreeToStart(tabId)).resolves.toBeNull();
  });

  it('starts a worktree the CLI names, from the session’s own base', async () => {
    const { tabId } = await openSwitched();
    await expect(worktreeToStart(tabId)).resolves.toEqual({
      launch: { name: null, base: 'fresh', setsBase: false, isExisting: false },
    });
  });

  it('takes the name trimmed, and knows one that is already a worktree', async () => {
    const { tabId } = await openSwitched();
    setWorktreeName(tabId, '  new-idea ');
    await expect(worktreeToStart(tabId)).resolves.toMatchObject({
      launch: { name: 'new-idea', isExisting: false },
    });
    setWorktreeName(tabId, 'fix-login');
    await expect(worktreeToStart(tabId)).resolves.toMatchObject({
      launch: { name: 'fix-login', isExisting: true },
    });
    setWorktreeName(tabId, '   ');
    await expect(worktreeToStart(tabId)).resolves.toMatchObject({ launch: { name: null } });
  });

  it('says what is wrong with the name instead of starting', async () => {
    const { tabId } = await openSwitched();
    setWorktreeName(tabId, 'fix login');
    await expect(worktreeToStart(tabId)).resolves.toEqual({ problem: 'invalid' });
    setWorktreeName(tabId, 'fix..login');
    await expect(worktreeToStart(tabId)).resolves.toEqual({ problem: 'dots' });
  });

  it('passes the base only when it is not what the session’s settings already say', async () => {
    const tabId = openChatTab();
    const bridge = playBridge(tabId);
    bridge.hello({ baseRef: 'head' });
    await bridge.answer('repo_info', { type: 'repo_info', ...REPO });
    setWorktreeSwitch(tabId, true);
    await expect(worktreeToStart(tabId)).resolves.toMatchObject({
      launch: { base: 'head', setsBase: false },
    });
    setWorktreeBase(tabId, 'fresh');
    await expect(worktreeToStart(tabId)).resolves.toMatchObject({
      launch: { base: 'fresh', setsBase: true },
    });

    const { tabId: unset } = await openSwitched();
    setWorktreeBase(unset, 'head');
    await expect(worktreeToStart(unset)).resolves.toMatchObject({
      launch: { base: 'head', setsBase: true },
    });
  });

  it('is an ordinary send where no worktree can be made', async () => {
    for (const state of ['not_repository', 'no_commits', 'no_git'] as const) {
      const { tabId } = await openReadyChat({}, [], { ...REPO, state, root: null });
      setWorktreeSwitch(tabId, true);
      await expect(worktreeToStart(tabId), state).resolves.toBeNull();
    }
  });

  it('is an ordinary send when the tab can no longer start in a worktree', async () => {
    const said = await openSwitched();
    chats().addPrompt(said.tabId, 'hello');
    await expect(worktreeToStart(said.tabId)).resolves.toBeNull();
    const running = await openSwitched();
    running.bridge.event({ kind: 'turn_start', turn: 't' });
    await expect(worktreeToStart(running.tabId)).resolves.toBeNull();
    const resumed = await openReadyChat({ resume: SESSION_ID });
    setWorktreeSwitch(resumed.tabId, true);
    await expect(worktreeToStart(resumed.tabId)).resolves.toBeNull();
    await expect(worktreeToStart('tab-nowhere')).resolves.toBeNull();
  });

  it('is an ordinary send before the chat is up', async () => {
    const tabId = openChatTab();
    playBridge(tabId);
    setWorktreeSwitch(tabId, true);
    await expect(worktreeToStart(tabId)).resolves.toBeNull();
  });

  it('waits up to three seconds for the repository’s answer', async () => {
    vi.useFakeTimers();
    const tabId = openChatTab();
    const bridge = playBridge(tabId);
    bridge.hello();
    setWorktreeSwitch(tabId, true);
    const answered = worktreeToStart(tabId);
    await vi.advanceTimersByTimeAsync(1000);
    await bridge.answer('repo_info', { type: 'repo_info', ...REPO });
    await vi.advanceTimersByTimeAsync(200);
    await expect(answered).resolves.toMatchObject({ launch: { name: null } });

    // Git still silent after that (a slow shared folder): the switch holds, the CLI decides.
    const late = openChatTab();
    playBridge(late).hello();
    setWorktreeSwitch(late, true);
    const unanswered = worktreeToStart(late);
    await vi.advanceTimersByTimeAsync(3100);
    await expect(unanswered).resolves.toMatchObject({ launch: { name: null, base: 'fresh' } });
  });
});

describe('launchInWorktree', () => {
  it('opens a tab right after this one that starts in the worktree, and closes this one', async () => {
    const before = openChatTab();
    const { tabId } = await openSwitched();
    const after = openChatTab();
    chats().setMode(tabId, 'acceptEdits');
    expect(launchInWorktree(tabId, LAUNCH, DRAFT)).toBe(true);
    await settled();
    const [, opened] = tabIds();
    expect(tabIds()).toEqual([before, opened, after]);
    expect(terminal().tabs[opened ?? '']).toMatchObject({
      kind: 'claude',
      cwd: ROOT,
      chat: true,
      mode: 'acceptEdits',
      worktree: LAUNCH,
    });
    expect(terminal().active[1]).toBe(opened);
    expect(chats().chats[tabId]).toBeUndefined();
  });

  it('hands the draft to the new tab to be sent, images and all', async () => {
    const { tabId } = await openSwitched();
    launchInWorktree(tabId, LAUNCH, DRAFT);
    const [opened] = tabIds().filter((id) => id !== tabId);
    expect(peekHandover(opened ?? '')).toEqual({
      text: DRAFT.text,
      saved: null,
      waiting: DRAFT.images,
      send: true,
    });
    expect(peekHandover(opened ?? '')).not.toBeNull();
    expect(takeHandover(opened ?? '')).toMatchObject({ send: true });
    expect(peekHandover(opened ?? '')).toBeNull();
  });

  it('starts the new tab’s `claude` with the worktree last and the base in its settings', async () => {
    const { tabId } = await openSwitched();
    launchInWorktree(tabId, { ...LAUNCH, base: 'head', setsBase: true }, DRAFT);
    const [opened] = tabIds().filter((id) => id !== tabId);
    const args = await playBridge(opened ?? '').args;
    expect(args).toEqual([
      '--plugin-dir',
      '/p',
      '--settings',
      JSON.stringify({ worktree: { baseRef: 'head' }, env: { CM_RENDEZVOUS: '/r.json' } }),
      '--effort',
      'xhigh',
      '--permission-mode',
      'default',
      '--worktree',
      'fix-login',
    ]);
  });

  it('starts the new tab on the model picked here, as spelled, and at the effort run here', async () => {
    const { tabId } = await openSwitched();
    chats().setPickedModel(tabId, 'opus[1m]');
    // The answer to the view's own `/model` names the model in the CLI's spelling, without `[1m]`.
    chats().receive(tabId, {
      type: 'event',
      event: { kind: 'model', requestId: 'm-1', model: 'claude-opus-5-5', text: '' },
    });
    thinkAt(tabId, 'low');
    launchInWorktree(tabId, LAUNCH, DRAFT);
    const [opened] = tabIds().filter((id) => id !== tabId);
    const bridge = playBridge(opened ?? '');
    expect(await bridge.args).toEqual(
      expect.arrayContaining(['--model', 'opus[1m]', '--effort', 'low']),
    );
    bridge.hello();
    expect(chats().chats[opened ?? '']).toMatchObject({ effort: 'low', pickedModel: 'opus[1m]' });
    expect(bridge.sent('switch_model')).toEqual([]);
    expect(bridge.sent('switch_effort')).toEqual([]);
  });

  it('leaves a model the CLI chose or moved by itself to the CLI’s default', async () => {
    const { tabId } = await openSwitched();
    chats().setPickedModel(tabId, 'sonnet');
    // Typed in the terminal: the CLI reports it in its own spelling and keeps it as the default.
    runOn(tabId, 'claude-opus-5-5');
    expect(chats().chats[tabId]?.pickedModel).toBeNull();
    launchInWorktree(tabId, LAUNCH, DRAFT);
    const [opened] = tabIds().filter((id) => id !== tabId);
    const bridge = playBridge(opened ?? '');
    expect(await bridge.args).not.toContain('--model');
  });

  it('leaves a tab whose effort was left to the model the default effort', async () => {
    const { tabId } = await openSwitched();
    thinkAt(tabId, 'auto');
    launchInWorktree(tabId, LAUNCH, DRAFT);
    const [opened] = tabIds().filter((id) => id !== tabId);
    const bridge = playBridge(opened ?? '');
    expect(await bridge.args).toEqual(expect.arrayContaining(['--effort', DEFAULT_EFFORT]));
    bridge.hello();
    expect(chats().chats[opened ?? '']).toMatchObject({ effort: DEFAULT_EFFORT });
  });

  it('does nothing for a tab that is gone', () => {
    expect(launchInWorktree('tab-nowhere', LAUNCH, DRAFT)).toBe(false);
    expect(tabIds()).toEqual([]);
  });
});

describe('while a launched worktree starts', () => {
  async function launch() {
    const { tabId } = await openSwitched();
    launchInWorktree(tabId, LAUNCH, DRAFT);
    const [opened = ''] = tabIds().filter((id) => id !== tabId);
    terminal().updateTab(opened, { phase: 'ready' });
    return opened;
  }

  it('says so until the draft got through', async () => {
    const opened = await launch();
    const { result } = renderHook(() => useIsStartingWorktree(opened));
    expect(result.current).toBe(true);
    const bridge = playBridge(opened);
    act(() => bridge.hello());
    act(() => bridge.event({ kind: 'cwd', cwd: ROOT }));
    act(() => bridge.event({ kind: 'usage' }));
    expect(result.current).toBe(true);
    act(() => bridge.event({ kind: 'turn_start', turn: 't' }));
    expect(result.current).toBe(false);
  });

  it('takes the person’s own message or command for the draft having got through', async () => {
    for (const event of [
      { kind: 'user', text: 'hi', origin: 'terminal', images: 0 },
      { kind: 'command_output', name: 'status', args: '', text: 'ok' },
    ]) {
      const opened = await launch();
      const { result } = renderHook(() => useIsStartingWorktree(opened));
      const bridge = playBridge(opened);
      act(() => bridge.hello());
      act(() => bridge.event(event));
      expect(result.current, event.kind).toBe(false);
    }
  });

  it('stops saying so after a minute', async () => {
    vi.useFakeTimers();
    const opened = await launch();
    const { result } = renderHook(() => useIsStartingWorktree(opened));
    await act(() => vi.advanceTimersByTimeAsync(59_000));
    expect(result.current).toBe(true);
    await act(() => vi.advanceTimersByTimeAsync(1000));
    expect(result.current).toBe(false);
  });

  it('is not said of any other tab', async () => {
    const { tabId } = await openReadyChat();
    expect(renderHook(() => useIsStartingWorktree(tabId)).result.current).toBe(false);
  });
});

describe('a launch that fails', () => {
  async function launchAndExit(launch = LAUNCH, endedByStop = false) {
    const first = openChatTab();
    const { tabId } = await openSwitched();
    chats().setMode(tabId, 'plan');
    chats().setPickedModel(tabId, 'claude-opus-4-8');
    thinkAt(tabId, 'max');
    launchInWorktree(tabId, launch, DRAFT);
    const [, failed = ''] = tabIds();
    vi.useFakeTimers();
    await vi.advanceTimersByTimeAsync(0);
    terminal().updateTab(failed, { phase: 'exited', exitCode: 1, endedByStop });
    worktreeLaunchEnded(failed);
    return { first, failed };
  }

  it('gives way to a plain tab with the switch on, the name tried and the draft back in the box', async () => {
    screen.text = [
      'Error creating worktree: fatal: a branch named',
      '',
      "  'worktree-fix-login' already exists ",
      'Run `git worktree prune` and try again.',
    ].join('\n');
    const { first, failed } = await launchAndExit({ ...LAUNCH, base: 'head', setsBase: true });
    expect(tabIds()).toEqual([first, failed]);
    await vi.advanceTimersByTimeAsync(200);
    const [, plain = ''] = tabIds();
    expect(tabIds()).toEqual([first, plain]);
    expect(plain).not.toBe(failed);
    expect(terminal().tabs[plain]).toMatchObject({
      kind: 'claude',
      cwd: ROOT,
      chat: true,
      mode: 'plan',
    });
    expect(terminal().tabs[plain]).not.toHaveProperty('worktree');
    expect(worktrees(plain)).toMatchObject({
      isOn: true,
      name: 'fix-login',
      base: 'head',
      launchError: {
        reason:
          "Error creating worktree: fatal: a branch named 'worktree-fix-login' already exists Run `git worktree prune` and try again.",
      },
    });
    expect(hasPickedBase(plain)).toBe(true);
    expect(peekHandover(plain)).toEqual({ text: DRAFT.text, saved: null, waiting: DRAFT.images });
    expect(peekHandover(failed)).toBeNull();
    expect(renderHook(() => useIsStartingWorktree(failed)).result.current).toBe(false);
  });

  it('keeps the base and the model the person chose for the tab that takes its place', async () => {
    const { failed } = await launchAndExit();
    await vi.advanceTimersByTimeAsync(200);
    const [, plain = ''] = tabIds();
    expect(plain).not.toBe(failed);
    const bridge = playBridge(plain);
    expect(await bridge.args).toEqual(
      expect.arrayContaining(['--model', 'claude-opus-4-8', '--effort', 'max']),
    );
    bridge.hello({ baseRef: 'head' });
    expect(worktrees(plain)).toMatchObject({ isOn: true, base: 'fresh' });
    expect(chats().chats[plain]).toMatchObject({ effort: 'max' });
  });

  it('says so when the CLI gave no reason, and leaves the name empty when it had none', async () => {
    await launchAndExit({ ...LAUNCH, name: null });
    await vi.advanceTimersByTimeAsync(200);
    const [, plain = ''] = tabIds();
    expect(worktrees(plain)).toMatchObject({ isOn: true, name: '', launchError: { reason: '' } });
  });

  it('is the same when the plugin had said hello but the draft never went out', async () => {
    const first = openChatTab();
    const { tabId } = await openSwitched();
    launchInWorktree(tabId, LAUNCH, DRAFT);
    const [, failed = ''] = tabIds();
    const bridge = playBridge(failed);
    bridge.hello();
    bridge.event({ kind: 'cwd', cwd: ROOT });
    vi.useFakeTimers();
    terminal().updateTab(failed, { phase: 'exited', exitCode: 1 });
    worktreeLaunchEnded(failed);
    await vi.advanceTimersByTimeAsync(200);
    expect(tabIds()).toHaveLength(2);
    expect(tabIds()[0]).toBe(first);
    expect(tabIds()[1]).not.toBe(failed);
    expect(peekHandover(tabIds()[1] ?? '')).toMatchObject({ text: DRAFT.text });
  });

  it('leaves alone a tab whose draft got through before its `claude` ended', async () => {
    const { tabId } = await openSwitched();
    launchInWorktree(tabId, LAUNCH, DRAFT);
    const [failed = ''] = tabIds().filter((id) => id !== tabId);
    const bridge = playBridge(failed);
    bridge.hello();
    bridge.event({ kind: 'turn_start', turn: 't' });
    vi.useFakeTimers();
    terminal().updateTab(failed, { phase: 'exited', exitCode: 0 });
    worktreeLaunchEnded(failed);
    await vi.advanceTimersByTimeAsync(1000);
    expect(tabIds()).toContain(failed);
  });

  it('leaves alone a tab that ended because its account stopped', async () => {
    const { first, failed } = await launchAndExit(LAUNCH, true);
    await vi.advanceTimersByTimeAsync(1000);
    expect(tabIds()).toEqual([first, failed]);
    expect(peekHandover(failed)).toMatchObject({ send: true });
  });

  it('leaves alone a tab that was started again or closed before the screen was read', async () => {
    const { first, failed } = await launchAndExit();
    terminal().updateTab(failed, { phase: 'connecting' });
    await vi.advanceTimersByTimeAsync(1000);
    expect(tabIds()).toEqual([first, failed]);

    terminal().updateTab(failed, { phase: 'exited' });
    worktreeLaunchEnded(failed);
    forgetChat(failed);
    terminal().closeTab(failed);
    await vi.advanceTimersByTimeAsync(1000);
    expect(tabIds()).toEqual([first]);
  });

  it('does nothing for a tab that was not launched into a worktree', async () => {
    const { tabId } = await openReadyChat();
    vi.useFakeTimers();
    terminal().updateTab(tabId, { phase: 'exited', exitCode: 1 });
    worktreeLaunchEnded(tabId);
    await vi.advanceTimersByTimeAsync(1000);
    expect(tabIds()).toEqual([tabId]);
  });
});

describe('failureReason', () => {
  it('is the last three lines with something on them, as one line', () => {
    expect(failureReason('one\n\n  two  \nthree\n   \nfour\n')).toBe('two three four');
    expect(failureReason('only')).toBe('only');
  });

  it('is cut to 300 characters, and empty when the screen is', () => {
    expect(failureReason(`${'x'.repeat(400)}\n${'y'.repeat(400)}`)).toHaveLength(300);
    expect(failureReason('')).toBe('');
    expect(failureReason(' \n\t\n')).toBe('');
  });
});

describe('waitForPrompt', () => {
  it('is true as soon as the CLI’s prompt can be read', async () => {
    vi.useFakeTimers();
    const tabId = openChatTab();
    const waiting = waitForPrompt(tabId);
    await vi.advanceTimersByTimeAsync(2000);
    screen.text = PROMPT;
    await vi.advanceTimersByTimeAsync(100);
    await expect(waiting).resolves.toBe(true);
    await expect(waitForPrompt(tabId)).resolves.toBe(true);
  });

  it('gives up after a minute, or after the time it was given', async () => {
    vi.useFakeTimers();
    const tabId = openChatTab();
    screen.text = 'Do you trust the files in this folder?';
    const waiting = waitForPrompt(tabId);
    const brief = waitForPrompt(tabId, 500);
    await vi.advanceTimersByTimeAsync(600);
    await expect(brief).resolves.toBe(false);
    await vi.advanceTimersByTimeAsync(59_500);
    await expect(waiting).resolves.toBe(false);
  });

  it('is false once the session has ended, and for a tab that is gone', async () => {
    vi.useFakeTimers();
    const tabId = openChatTab();
    const waiting = waitForPrompt(tabId);
    terminal().updateTab(tabId, { phase: 'exited', exitCode: 1 });
    await vi.advanceTimersByTimeAsync(100);
    await expect(waiting).resolves.toBe(false);
    screen.text = PROMPT;
    await expect(waitForPrompt(tabId)).resolves.toBe(false);
    await expect(waitForPrompt('tab-nowhere')).resolves.toBe(false);
  });
});

describe('starting a tab’s conversation again', () => {
  const managed: WorktreeLaunch = {
    name: 'fix-login',
    base: 'fresh',
    setsBase: false,
    isExisting: true,
  };

  it('starts in the folder for a session that is in no worktree', async () => {
    const { tabId } = await openReadyChat();
    expect(launchForSession(tabId)).toEqual({});
    expect(launchForSession('tab-nowhere')).toEqual({});
  });

  it('opens the managed worktree the session lives in', async () => {
    const { tabId } = await openReadyChat();
    chats().setWorktree(tabId, sessionWorktree('fix-login'));
    expect(launchForSession(tabId)).toEqual({ worktree: managed });
  });

  it('cannot open a worktree the CLI does not manage, or one whose name is no name', async () => {
    const { tabId } = await openReadyChat();
    chats().setWorktree(
      tabId,
      sessionWorktree('hotfix', { path: '/trees/hotfix', isManaged: false }),
    );
    expect(launchForSession(tabId)).toEqual({});
    chats().setWorktree(tabId, sessionWorktree('feature/login'));
    expect(launchForSession(tabId)).toEqual({});
  });

  it('repeats the launch of a tab whose session has not reported its worktree yet', async () => {
    const { tabId } = await openReadyChat({ worktree: LAUNCH });
    expect(launchForSession(tabId)).toEqual({ worktree: LAUNCH });
    chats().announceWorktree(tabId, {
      change: 'created',
      name: 'fix-login',
      branch: null,
      base: 'fresh',
      defaultBranch: null,
    });
    // Announced and since left: the session is back in the folder.
    expect(launchForSession(tabId)).toEqual({});
  });

  it('relaunches an unsent conversation in the same worktree', async () => {
    const { tabId } = await openReadyChat();
    chats().setWorktree(tabId, sessionWorktree('fix-login'));
    expect(relaunch(tabId, 'bypass', null)).toBe(true);
    await settled();
    const [opened = ''] = tabIds();
    expect(terminal().tabs[opened]).toMatchObject({ mode: 'bypass', worktree: managed });
    expect(terminal().tabs[opened]).not.toHaveProperty('resume');
  });

  it('relaunches a conversation with something said by resuming it, which finds the worktree itself', async () => {
    const { tabId, bridge } = await openReadyChat();
    bridge.event({ kind: 'turn_start', turn: 't', session: SESSION_ID });
    bridge.event({ kind: 'turn_end', turn: 't', reason: 'answer', detail: '' });
    chats().addPrompt(tabId, 'hello');
    chats().setWorktree(tabId, sessionWorktree('fix-login'));
    expect(relaunch(tabId, 'bypass', null)).toBe(true);
    await settled();
    const [opened = ''] = tabIds();
    expect(terminal().tabs[opened]).toMatchObject({ mode: 'bypass', resume: SESSION_ID });
    expect(terminal().tabs[opened]).not.toHaveProperty('worktree');
  });

  it('takes the start row’s fields along when a tab with nothing said starts again', async () => {
    const { tabId } = await openSwitched();
    setWorktreeName(tabId, 'new-idea');
    setWorktreeBase(tabId, 'head');
    relaunch(tabId, 'bypass', null);
    await settled();
    const [opened = ''] = tabIds();
    expect(worktrees(opened)).toMatchObject({ isOn: true, name: 'new-idea', base: 'head' });
    expect(hasPickedBase(opened)).toBe(true);
  });
});
