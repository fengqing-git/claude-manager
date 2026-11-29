import { afterEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { forgetChat } from '../bridgeSession';
import { useChatStore } from '../chatStore';
import { setWorktreeBase } from './worktreeActions';
import type { WorktreeLaunch } from './worktreeModel';
import { useWorktreePrefs } from './worktreePrefs';
import { ANSWER_TIMEOUT_MS } from './worktreeRequests';
import { STATUS_RETRY_MS } from './worktreeSession';
import { useWorktreeStore } from './worktreeStore';
import {
  openChatTab,
  openReadyChat,
  type PlayedBridge,
  playBridge,
  REPO,
  ROOT,
  sessionWorktree,
  settled,
  worktreePath,
} from './worktreeTestBridge';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  disposeTerminal: (id: string) => forgetChat(id),
  readTerminalTail: () => '',
}));

const terminal = () => useTerminalStore.getState();
const chat = (tabId: string) => {
  const found = useChatStore.getState().chats[tabId];
  if (!found) throw new Error('no chat');
  return found;
};
const LAUNCH: WorktreeLaunch = { name: null, base: 'fresh', setsBase: false, isExisting: false };
const status = (path: string, worktree: object | null) => ({
  type: 'worktree_status',
  path,
  worktree,
});
const cwd = (bridge: PlayedBridge, path: string) => bridge.event({ kind: 'cwd', cwd: path });
/** What the session's directory is: asked without counting what the worktree holds. */
const WHERE = { detail: false };
const where = (bridge: PlayedBridge) =>
  bridge.sent('worktree_status').filter((command) => command.detail === false);

afterEach(async () => {
  vi.useRealTimers();
  for (const id of Object.keys(terminal().tabs)) forgetChat(id);
  terminal().closeAll();
  useWorktreePrefs.setState({ folders: {}, askedRoots: [] });
  await settled();
});

describe('following the session’s directory', () => {
  it('knows the tab’s own folder without asking', async () => {
    const { tabId, bridge } = await openReadyChat();
    useChatStore.getState().setWorktree(tabId, sessionWorktree('fix-login'));
    cwd(bridge, ROOT);
    expect(chat(tabId).worktree).toBeNull();
    cwd(bridge, `${ROOT}/`);
    expect(bridge.sent('worktree_status')).toEqual([]);
  });

  it('asks the bridge what a new directory is, and shows the worktree it is in', async () => {
    const { tabId, bridge } = await openReadyChat();
    const found = sessionWorktree('fix-login', { changes: 3, ahead: 1 });
    cwd(bridge, `${worktreePath('fix-login')}/src`);
    expect(chat(tabId).worktree).toBeNull();
    const asked = await bridge.answer(
      'worktree_status',
      status(`${worktreePath('fix-login')}/src`, found),
    );
    expect(asked.path).toBe(`${worktreePath('fix-login')}/src`);
    expect(chat(tabId).worktree).toEqual(found);
  });

  it('asks in the path’s plain form', async () => {
    const { bridge } = await openReadyChat();
    cwd(bridge, `${ROOT}//.claude/./worktrees/fix-login/`);
    expect(bridge.waiting('worktree_status')).toMatchObject([{ path: worktreePath('fix-login') }]);
  });

  it('asks nothing while the session stays inside the worktree it is known to be in', async () => {
    const { tabId, bridge } = await openReadyChat();
    cwd(bridge, worktreePath('fix-login'));
    await bridge.answer(
      'worktree_status',
      status(worktreePath('fix-login'), sessionWorktree('fix-login')),
    );
    cwd(bridge, `${worktreePath('fix-login')}/src/deep`);
    cwd(bridge, worktreePath('fix-login'));
    expect(where(bridge)).toHaveLength(1);
    expect(chat(tabId).worktree?.name).toBe('fix-login');
    // A folder that only starts with the same letters is somewhere else.
    cwd(bridge, `${worktreePath('fix-login')}-2`);
    expect(where(bridge)).toHaveLength(2);
  });

  it('follows the session into another worktree, and out of all of them', async () => {
    const { tabId, bridge } = await openReadyChat();
    cwd(bridge, worktreePath('one'));
    await bridge.answer(
      'worktree_status',
      status(worktreePath('one'), sessionWorktree('one')),
      WHERE,
    );
    cwd(bridge, worktreePath('two'));
    await bridge.answer(
      'worktree_status',
      status(worktreePath('two'), sessionWorktree('two')),
      WHERE,
    );
    expect(chat(tabId).worktree?.name).toBe('two');
    cwd(bridge, ROOT);
    expect(chat(tabId).worktree).toBeNull();
    // A subfolder of the main checkout is no worktree either, but only the bridge can tell.
    cwd(bridge, `${ROOT}/packages/web`);
    await bridge.answer('worktree_status', status(`${ROOT}/packages/web`, null));
    expect(chat(tabId).worktree).toBeNull();
  });

  it('shows a worktree elsewhere on the disk as one it does not manage', async () => {
    const { tabId, bridge } = await openReadyChat({ worktree: LAUNCH });
    const linked = sessionWorktree('hotfix', { path: '/work/trees/hotfix', isManaged: false });
    cwd(bridge, '/work/trees/hotfix');
    await bridge.answer('worktree_status', status('/work/trees/hotfix', linked));
    expect(chat(tabId).worktree).toEqual(linked);
    expect(chat(tabId).items).toEqual([]);
  });

  it('claims nothing when the bridge cannot say', async () => {
    const { tabId, bridge } = await openReadyChat();
    useChatStore.getState().setWorktree(tabId, sessionWorktree('one'));
    cwd(bridge, worktreePath('two'));
    await bridge.answer('worktree_status', { type: 'worktree_failed' });
    expect(chat(tabId).worktree).toBeNull();
  });

  it('goes by the latest directory when answers come out of order', async () => {
    const { tabId, bridge } = await openReadyChat();
    cwd(bridge, worktreePath('one'));
    cwd(bridge, worktreePath('two'));
    const [first, second] = bridge.waiting('worktree_status');
    bridge.say({
      ...status(worktreePath('two'), sessionWorktree('two')),
      requestId: second?.requestId,
    });
    bridge.say({
      ...status(worktreePath('one'), sessionWorktree('one')),
      requestId: first?.requestId,
    });
    await settled();
    expect(chat(tabId).worktree?.name).toBe('two');
  });

  it('drops the answer about a directory the session has since left for its folder', async () => {
    const { tabId, bridge } = await openReadyChat();
    cwd(bridge, worktreePath('one'));
    cwd(bridge, ROOT);
    await bridge.answer('worktree_status', status(worktreePath('one'), sessionWorktree('one')));
    expect(chat(tabId).worktree).toBeNull();
  });

  it('asks what the directory is first, then what the worktree holds', async () => {
    const { tabId, bridge } = await openReadyChat();
    cwd(bridge, worktreePath('fix-login'));
    expect(bridge.waiting('worktree_status')).toMatchObject([{ detail: false }]);
    const found = sessionWorktree('fix-login', { changes: null, insertions: null, ahead: null });
    await bridge.answer('worktree_status', status(worktreePath('fix-login'), found), WHERE);
    expect(chat(tabId).worktree).toEqual(found);
    const counted = sessionWorktree('fix-login', { changes: 2, insertions: 5, ahead: 1 });
    await bridge.answer('worktree_status', status(worktreePath('fix-login'), counted), {
      detail: true,
    });
    expect(chat(tabId).worktree).toEqual(counted);
  });

  it('asks again while a slow folder keeps the bridge from telling, and takes the answer then', async () => {
    vi.useFakeTimers();
    const { tabId, bridge } = await openReadyChat();
    cwd(bridge, worktreePath('fix-login'));
    await bridge.answer('worktree_status', { type: 'worktree_failed' }, WHERE);
    // A tab not launched into a worktree claims none meanwhile.
    expect(chat(tabId).worktree).toBeNull();
    expect(bridge.waiting('worktree_status')).toEqual([]);
    await vi.advanceTimersByTimeAsync(STATUS_RETRY_MS[0] ?? 0);
    await bridge.answer('worktree_status', { type: 'worktree_failed' }, WHERE);
    await vi.advanceTimersByTimeAsync(STATUS_RETRY_MS[1] ?? 0);
    await bridge.answer(
      'worktree_status',
      status(worktreePath('fix-login'), sessionWorktree('fix-login')),
      WHERE,
    );
    expect(chat(tabId).worktree?.name).toBe('fix-login');
  });

  it('gives up asking after a while, and when the session has moved on', async () => {
    vi.useFakeTimers();
    const { bridge } = await openReadyChat();
    cwd(bridge, worktreePath('a'));
    for (const delay of STATUS_RETRY_MS) {
      await bridge.answer('worktree_status', { type: 'worktree_failed' }, WHERE);
      await vi.advanceTimersByTimeAsync(delay);
    }
    await bridge.answer('worktree_status', { type: 'worktree_failed' }, WHERE);
    await vi.advanceTimersByTimeAsync(120_000);
    expect(where(bridge)).toHaveLength(STATUS_RETRY_MS.length + 1);

    cwd(bridge, worktreePath('b'));
    await bridge.answer('worktree_status', { type: 'worktree_failed' }, WHERE);
    cwd(bridge, ROOT);
    await vi.advanceTimersByTimeAsync(120_000);
    expect(where(bridge)).toHaveLength(STATUS_RETRY_MS.length + 2);
  });

  it('waits its turn behind the two questions asked at hello', async () => {
    const tabId = openChatTab();
    const bridge = playBridge(tabId);
    bridge.hello();
    cwd(bridge, worktreePath('one'));
    expect(bridge.sent('worktree_status')).toEqual([]);
    await bridge.answer('repo_info', { type: 'repo_info', ...REPO });
    expect(bridge.sent('worktree_status')).toHaveLength(1);
  });
});

describe('a tab launched into a worktree the bridge cannot tell of in time', () => {
  it('counts as in the worktree its directory names, so closing it still asks', async () => {
    vi.useFakeTimers();
    const { tabId, bridge } = await openReadyChat({ worktree: LAUNCH });
    cwd(bridge, `${worktreePath('big-check')}/src`);
    await bridge.answer('worktree_status', { type: 'worktree_failed' }, WHERE);
    expect(chat(tabId).worktree).toEqual({
      path: worktreePath('big-check'),
      name: 'big-check',
      branch: null,
      isManaged: true,
      isGuessed: true,
      changes: null,
      insertions: null,
      deletions: null,
      ahead: null,
    });
    await settled();
    expect(chat(tabId).items[0]).toMatchObject({
      change: 'created',
      name: 'big-check',
      branch: null,
    });
    expect(terminal().tabs[tabId]?.worktree?.name).toBe('big-check');
    // The bridge is asked again, and its word takes the guess's place.
    await vi.advanceTimersByTimeAsync(STATUS_RETRY_MS[0] ?? 0);
    const found = sessionWorktree('big-check', { changes: null, insertions: null, ahead: null });
    await bridge.answer('worktree_status', status(worktreePath('big-check'), found), WHERE);
    expect(chat(tabId).worktree).toEqual(found);
  });

  it('takes its directory for no other worktree than the launch’s, in the folder’s repository', async () => {
    const named = { ...LAUNCH, name: 'fix-login' };
    const { tabId, bridge } = await openReadyChat({ worktree: named });
    for (const path of [
      worktreePath('other'),
      '/elsewhere/.claude/worktrees/fix-login',
      `${ROOT}/sub`,
    ]) {
      cwd(bridge, path);
      await bridge.answer('worktree_status', { type: 'worktree_failed' }, WHERE);
      expect(chat(tabId).worktree, path).toBeNull();
    }
    cwd(bridge, worktreePath('fix-login'));
    await bridge.answer('worktree_status', { type: 'worktree_failed' }, WHERE);
    expect(chat(tabId).worktree).toMatchObject({ name: 'fix-login', isGuessed: true });
  });

  it('is not guessed for a tab that was not launched into one', async () => {
    const { tabId, bridge } = await openReadyChat();
    cwd(bridge, worktreePath('fix-login'));
    await bridge.answer('worktree_status', { type: 'worktree_failed' }, WHERE);
    expect(chat(tabId).worktree).toBeNull();
  });
});

describe('the row that says a conversation started in a worktree', () => {
  const started = (name: string, over = {}) =>
    status(worktreePath(name), sessionWorktree(name, over));

  it('is added once the session reports its worktree, and fills in the name the CLI picked', async () => {
    const { tabId, bridge } = await openReadyChat({ worktree: LAUNCH });
    cwd(bridge, worktreePath('bright-running-fox'));
    await bridge.answer('worktree_status', started('bright-running-fox'));
    expect(chat(tabId).items).toEqual([
      {
        kind: 'worktree',
        id: 'worktree-start',
        change: 'created',
        name: 'bright-running-fox',
        branch: 'worktree-bright-running-fox',
        base: 'fresh',
        defaultBranch: 'main',
      },
    ]);
    expect(terminal().tabs[tabId]?.worktree).toEqual({ ...LAUNCH, name: 'bright-running-fox' });
  });

  it('says the worktree was opened when its name was a listed one’s', async () => {
    const launch = { ...LAUNCH, name: 'fix-login', isExisting: true };
    const { tabId, bridge } = await openReadyChat({ worktree: launch });
    cwd(bridge, worktreePath('fix-login'));
    await bridge.answer('worktree_status', started('fix-login'));
    expect(chat(tabId).items[0]).toMatchObject({ change: 'opened', name: 'fix-login', base: null });
    expect(terminal().tabs[tabId]?.worktree).toEqual(launch);
  });

  it('takes the base from the session’s hello, else from the launch', async () => {
    const head = openChatTab({ worktree: { ...LAUNCH, base: 'head', setsBase: true } });
    const bridge = playBridge(head);
    bridge.hello({ baseRef: 'fresh' });
    await bridge.answer('repo_info', { type: 'repo_info', ...REPO, defaultBranch: null });
    cwd(bridge, worktreePath('a'));
    await bridge.answer('worktree_status', started('a'));
    expect(chat(head).items[0]).toMatchObject({
      change: 'created',
      base: 'fresh',
      defaultBranch: null,
    });

    const silent = openChatTab({ worktree: { ...LAUNCH, base: 'head', setsBase: true } });
    const quiet = playBridge(silent);
    quiet.hello();
    await quiet.answer('repo_info', { type: 'repo_info', ...REPO });
    cwd(quiet, worktreePath('b'));
    await quiet.answer('worktree_status', started('b'));
    expect(chat(silent).items[0]).toMatchObject({ base: 'head', defaultBranch: 'main' });
  });

  it('waits for the repository to answer, for the default branch’s name', async () => {
    const tabId = openChatTab({ worktree: LAUNCH });
    const bridge = playBridge(tabId);
    bridge.hello();
    cwd(bridge, worktreePath('a'));
    await bridge.answer('list_worktrees', {
      type: 'worktree_list',
      isPartial: false,
      worktrees: [],
    });
    await bridge.answer('worktree_status', started('a'));
    expect(chat(tabId).worktree?.name).toBe('a');
    expect(chat(tabId).items).toEqual([]);
    await bridge.answer('repo_info', { type: 'repo_info', ...REPO, defaultBranch: 'trunk' });
    expect(chat(tabId).items[0]).toMatchObject({ change: 'created', defaultBranch: 'trunk' });
  });

  it('is added without a default branch when the repository has not answered in half a minute', async () => {
    vi.useFakeTimers();
    const tabId = openChatTab({ worktree: LAUNCH });
    const bridge = playBridge(tabId);
    bridge.hello();
    await bridge.answer('repo_info', { type: 'worktree_failed' });
    cwd(bridge, worktreePath('a'));
    await bridge.answer('worktree_status', started('a'));
    expect(chat(tabId).items).toEqual([]);
    await vi.advanceTimersByTimeAsync(ANSWER_TIMEOUT_MS);
    expect(chat(tabId).items[0]).toMatchObject({ change: 'created', defaultBranch: null });
  });

  it('is added once, however the session moves afterwards', async () => {
    const { tabId, bridge } = await openReadyChat({ worktree: LAUNCH });
    cwd(bridge, worktreePath('a'));
    await bridge.answer('worktree_status', started('a'));
    cwd(bridge, ROOT);
    cwd(bridge, worktreePath('b'));
    await bridge.answer('worktree_status', started('b'));
    expect(chat(tabId).items.map((item) => item.kind)).toEqual(['worktree']);
    expect(chat(tabId).items[0]).toMatchObject({ name: 'a' });
    expect(terminal().tabs[tabId]?.worktree?.name).toBe('a');
  });

  it('is not added to a tab that did not start in a worktree', async () => {
    const { tabId, bridge } = await openReadyChat();
    cwd(bridge, worktreePath('a'));
    await bridge.answer('worktree_status', started('a'));
    expect(chat(tabId).worktree?.name).toBe('a');
    expect(chat(tabId).items).toEqual([]);
    expect(terminal().tabs[tabId]).not.toHaveProperty('worktree');
  });

  it('says “opened” when the same tab’s session starts again', async () => {
    const { tabId, bridge } = await openReadyChat({ worktree: LAUNCH });
    cwd(bridge, worktreePath('a'));
    await bridge.answer('worktree_status', started('a'));
    bridge.end();
    const again = playBridge(tabId);
    expect(chat(tabId).items).toEqual([]);
    await expect(again.args).resolves.toEqual(expect.arrayContaining(['--worktree', 'a']));
    again.hello();
    await again.answer('repo_info', { type: 'repo_info', ...REPO });
    cwd(again, worktreePath('a'));
    await again.answer('worktree_status', started('a'));
    expect(chat(tabId).items[0]).toMatchObject({ change: 'opened', name: 'a', base: null });
  });

  it('keeps a name that could not be typed out of the tab’s launch', async () => {
    const { tabId, bridge } = await openReadyChat({ worktree: LAUNCH });
    cwd(bridge, worktreePath('feature/login'));
    await bridge.answer('worktree_status', started('feature/login'));
    expect(chat(tabId).items[0]).toMatchObject({ name: 'feature/login' });
    expect(terminal().tabs[tabId]?.worktree?.name).toBeNull();
  });
});

describe('what else the follower takes from the session', () => {
  it('starts the base at the session’s own setting, unless the person picked one', async () => {
    const tabId = openChatTab();
    const bridge = playBridge(tabId);
    bridge.hello({ baseRef: 'head' });
    expect(useWorktreeStore.getState().tabs[tabId]?.base).toBe('head');
    setWorktreeBase(tabId, 'fresh');
    bridge.hello({ baseRef: 'head' });
    expect(useWorktreeStore.getState().tabs[tabId]?.base).toBe('fresh');

    const unset = openChatTab();
    playBridge(unset).hello();
    expect(useWorktreeStore.getState().tabs[unset]?.base).toBe('fresh');
  });

  it('asks the bridge for the branch of a subagent’s worktree the plugin could not name', async () => {
    const { tabId, bridge } = await openReadyChat();
    bridge.event({ kind: 'tool_start', id: 'call', tool: 'Agent', input: { description: 'Look' } });
    bridge.event({
      kind: 'agent_start',
      tool: 'call',
      agent: 'a1',
      description: 'Look',
      type: 'x',
    });
    bridge.event({
      kind: 'agent_worktree',
      agent: 'a1',
      path: worktreePath('agent-a1'),
      branch: null,
    });
    const asked = await bridge.answer(
      'worktree_status',
      status(
        worktreePath('agent-a1'),
        sessionWorktree('agent-a1', { branch: 'worktree-agent-a1' }),
      ),
    );
    expect(asked.path).toBe(worktreePath('agent-a1'));
    expect(chat(tabId).tasks[0]?.branch).toBe('worktree-agent-a1');
    expect(chat(tabId).worktree).toBeNull();
  });

  it('labels the subagent with the folder’s name when the worktree has no branch', async () => {
    const { tabId, bridge } = await openReadyChat();
    bridge.event({ kind: 'tool_start', id: 'call', tool: 'Agent', input: {} });
    bridge.event({ kind: 'agent_start', tool: 'call', agent: 'a1', description: '', type: '' });
    bridge.event({
      kind: 'agent_worktree',
      agent: 'a1',
      path: worktreePath('detached'),
      branch: null,
    });
    await bridge.answer(
      'worktree_status',
      status(worktreePath('detached'), sessionWorktree('detached', { branch: null })),
    );
    expect(chat(tabId).tasks[0]?.branch).toBe('detached');
  });

  it('leaves a subagent unlabelled when its directory is no worktree, and asks nothing when told', async () => {
    const { tabId, bridge } = await openReadyChat();
    bridge.event({ kind: 'tool_start', id: 'call', tool: 'Agent', input: {} });
    bridge.event({ kind: 'agent_start', tool: 'call', agent: 'a1', description: '', type: '' });
    bridge.event({ kind: 'agent_worktree', agent: 'a1', path: `${ROOT}/sub`, branch: null });
    await bridge.answer('worktree_status', status(`${ROOT}/sub`, null));
    expect(chat(tabId).tasks[0]?.branch).toBeNull();
    bridge.event({ kind: 'agent_worktree', agent: 'a1', path: worktreePath('x'), branch: 'told' });
    expect(bridge.sent('worktree_status')).toHaveLength(1);
    expect(chat(tabId).tasks[0]?.branch).toBe('told');
  });

  it('leaves a subagent unlabelled when it works in the conversation’s own worktree', async () => {
    const { tabId, bridge } = await openReadyChat();
    useChatStore.getState().setWorktree(tabId, sessionWorktree('fix-login'));
    bridge.event({ kind: 'tool_start', id: 'call', tool: 'Agent', input: {} });
    bridge.event({ kind: 'agent_start', tool: 'call', agent: 'a1', description: '', type: '' });
    bridge.event({
      kind: 'agent_worktree',
      agent: 'a1',
      path: `${worktreePath('fix-login')}/src`,
      branch: null,
    });
    await settled();
    expect(bridge.sent('worktree_status')).toEqual([]);

    // A path that only the bridge can tell lies in the same worktree.
    bridge.event({ kind: 'agent_worktree', agent: 'a1', path: '/srv/link', branch: null });
    await bridge.answer('worktree_status', status('/srv/link', sessionWorktree('fix-login')));
    expect(chat(tabId).tasks[0]?.branch).toBeNull();
  });

  it('clears what went wrong with a launch once something is sent from the tab', async () => {
    const { tabId, bridge } = await openReadyChat();
    const { update } = useWorktreeStore.getState();
    update(tabId, (state) => ({ ...state, launchError: { reason: 'x' } }));
    bridge.event({ kind: 'usage' });
    expect(useWorktreeStore.getState().tabs[tabId]?.launchError).toEqual({ reason: 'x' });
    bridge.event({ kind: 'turn_start', turn: 't' });
    expect(useWorktreeStore.getState().tabs[tabId]?.launchError).toBeNull();
  });

  it('forgets a tab that closed: its state goes, and a late answer finds nobody', async () => {
    const { tabId, bridge } = await openReadyChat();
    cwd(bridge, worktreePath('a'));
    forgetChat(tabId);
    await bridge.answer('worktree_status', status(worktreePath('a'), sessionWorktree('a')));
    expect(useWorktreeStore.getState().tabs[tabId]).toBeUndefined();
    expect(useChatStore.getState().chats[tabId]).toBeUndefined();
  });
});
