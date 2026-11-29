import { expect, type Plugin, test } from 'claude-code/testing';
import { bridge } from './bridge.ts';

/** An organization's plugin that sends every classic event past the person's plugins. */
const ORG_CLASSIC: Plugin = {
  name: 'org',
  tier: 'prepend',
  register(on) {
    on('classic.*', (_$, e, next) => next.to(e, 'append'));
  },
};

/** An organization's plugin that keeps the session's directory from the person's plugins. */
const ORG_NO_CWD: Plugin = {
  name: 'org',
  tier: 'prepend',
  register(on) {
    on('session.cwd', () => ({ deny: 'Not for this plugin.' }));
  },
};

/** `$.tool.call` by any name: `Task`, the Agent tool's earlier name, is in no table here. */
type CallAny = (input: Record<string, unknown>) => Promise<unknown>;

const REPO = '/home/dev/app';
const WORKTREE = `${REPO}/.claude/worktrees/fix-login`;
const BRANCH = 'worktree-fix-login';
/** Where a subagent isolated in a worktree of its own works. */
const OWN_WORKTREE = `${REPO}/.claude/worktrees/agent-a1`;
/** How the result of a worktree tool, and of a subagent that ran in one, names the worktree. */
const NAMED = { worktreePath: WORKTREE, worktreeBranch: BRANCH };
const TOLD = { path: WORKTREE, branch: BRANCH };

test('the directory is told after hello, and again only once it is another', async ($, on) => {
  const view = bridge(on, { cwd: REPO });
  on('turn.start', (_, e) => ({ turnId: e.turnId }));
  on('classic.CwdChanged', () => ({}));

  await view.open($);
  expect(view.hello()).toBeDefined();
  expect(await view.sent('cwd')).toEqual([{ kind: 'cwd', cwd: REPO }]);

  await $.turn.start({ text: 'Hello.', turnId: 't1' });
  view.move(WORKTREE);
  await $.classic.CwdChanged({ old_cwd: REPO, new_cwd: WORKTREE });
  await $.classic.CwdChanged({ old_cwd: REPO, new_cwd: WORKTREE });
  await $.turn.start({ text: 'Go on.', turnId: 't2' });
  view.move(REPO);
  await $.classic.CwdChanged({ old_cwd: WORKTREE, new_cwd: REPO });

  expect(await view.sent('cwd')).toEqual([
    { kind: 'cwd', cwd: REPO },
    { kind: 'cwd', cwd: WORKTREE },
    { kind: 'cwd', cwd: REPO },
  ]);
  await view.close();
});

test(
  'a move whose event was sent past the plugin is read as the next turn starts',
  { plugins: [ORG_CLASSIC] },
  async ($, on) => {
    const view = bridge(on, { cwd: REPO });
    on('turn.start', (_, e) => ({ turnId: e.turnId }));
    on('classic.CwdChanged', () => ({}));

    await view.open($);
    view.move(WORKTREE);
    await $.classic.CwdChanged({ old_cwd: REPO, new_cwd: WORKTREE });
    expect(await view.sent('cwd')).toEqual([{ kind: 'cwd', cwd: REPO }]);
    await $.turn.start({ text: 'Hello.', turnId: 't1' });

    expect(await view.sent('cwd')).toEqual([
      { kind: 'cwd', cwd: REPO },
      { kind: 'cwd', cwd: WORKTREE },
    ]);
    await view.close();
  },
);

test(
  'a directory that cannot be read is not told, and the session is mirrored all the same',
  { plugins: [ORG_NO_CWD] },
  async ($, on) => {
    const view = bridge(on, { cwd: REPO });
    on('turn.start', (_, e) => ({ turnId: e.turnId }));
    on('tool.call', () => ({ result: NAMED }));
    on('classic.CwdChanged', () => ({}));

    await view.open($);
    await $.turn.start({ text: 'Hello.', turnId: 't1' });
    await $.tool.call({ tool: 'Bash', command: 'ls', agentId: 'a1' });
    await $.tool.call({ tool: 'EnterWorktree', name: 'fix-login' });
    expect(await view.sent('cwd', 'agent_worktree')).toEqual([]);
    expect(await view.sent('turn_start')).toHaveLength(1);
    expect((await view.sent('tool_end')).map((event) => event.worktree)).toEqual([undefined, TOLD]);
    // A change's event names the directory itself.
    await $.classic.CwdChanged({ old_cwd: REPO, new_cwd: WORKTREE });

    expect(await view.sent('cwd')).toEqual([{ kind: 'cwd', cwd: WORKTREE }]);
    await view.close();
  },
);

test('a worktree tool ends with the worktree it names, and the directory follows', async ($, on) => {
  const view = bridge(on, { cwd: REPO });
  on('tool.call', (_, e) => {
    view.move(e.tool === 'EnterWorktree' ? WORKTREE : REPO);
    return { result: NAMED };
  });

  await view.open($);
  await $.tool.call({ tool: 'EnterWorktree', name: 'fix-login' });
  await $.tool.call({ tool: 'ExitWorktree', action: 'keep' });

  const told = (await view.sent('tool_end', 'cwd')).map((event) => event.worktree ?? event.cwd);
  expect(told).toEqual([REPO, TOLD, WORKTREE, TOLD, REPO]);
  await view.close();
});

test('the end of a call names a worktree for the four tools whose result names one', async ($, on) => {
  const view = bridge(on, { cwd: REPO });
  let answer: { result: unknown; isError?: true } = { result: NAMED };
  on('tool.call', () => answer);
  const call = $.tool.call as unknown as CallAny;

  await view.open($);
  for (const tool of ['EnterWorktree', 'ExitWorktree', 'Agent', 'Task']) await call({ tool });
  // No other tool's result is read, and not every result of the four names a worktree: a call
  // that failed, a subagent left running in the background.
  await call({ tool: 'Bash', command: 'git worktree list' });
  answer = { result: 'Not in a git repository.', isError: true };
  await call({ tool: 'EnterWorktree' });
  answer = { result: { status: 'async_launched', agentId: 'a1' } };
  await call({ tool: 'Agent' });
  answer = { result: { worktreePath: WORKTREE } };
  await call({ tool: 'Agent' });

  const ends = await view.sent('tool_end');
  expect(ends.slice(0, 4).map((event) => event.worktree)).toEqual([TOLD, TOLD, TOLD, TOLD]);
  expect(ends.slice(4, 7).some((event) => 'worktree' in event)).toBe(false);
  expect(ends[7]?.worktree).toEqual({ path: WORKTREE, branch: null });
  expect(ends).toHaveLength(8);
  await view.close();
});

test('a path or a branch outside the bounds of the wire is left out', async ($, on) => {
  const view = bridge(on, { cwd: REPO });
  let result: unknown = {};
  on('tool.call', () => ({ result }));
  on('classic.CwdChanged', () => ({}));
  const longest = `/${'x'.repeat(4095)}`;
  const refused = ['relative/dir', `${REPO}/../elsewhere`, `${REPO}/a\nb`, `${longest}x`];

  await view.open($);
  for (const path of [...refused, longest]) {
    view.move(path);
    result = { worktreePath: path, worktreeBranch: BRANCH };
    await $.tool.call({ tool: 'EnterWorktree' });
    await $.classic.CwdChanged({ old_cwd: REPO, new_cwd: path });
  }
  view.move(WORKTREE);
  for (const branch of ['x'.repeat(257), 'a\u0007b', '', 'x'.repeat(256)]) {
    result = { worktreePath: WORKTREE, worktreeBranch: branch };
    await $.tool.call({ tool: 'EnterWorktree' });
  }

  const ends = await view.sent('tool_end');
  expect(ends.slice(0, 4).some((event) => 'worktree' in event)).toBe(false);
  expect(ends.slice(4).map((event) => event.worktree)).toEqual([
    { path: longest, branch: BRANCH },
    { path: WORKTREE, branch: null },
    { path: WORKTREE, branch: null },
    { path: WORKTREE, branch: null },
    { path: WORKTREE, branch: 'x'.repeat(256) },
  ]);
  expect(await view.sent('cwd')).toEqual([
    { kind: 'cwd', cwd: REPO },
    { kind: 'cwd', cwd: longest },
    { kind: 'cwd', cwd: WORKTREE },
  ]);
  await view.close();
});

test("a subagent's change of directory is not the session's, and each change is passed on as it came", async ($, on) => {
  const view = bridge(on, { cwd: REPO });
  const passed: unknown[] = [];
  on('classic.CwdChanged', (_, e) => {
    passed.push(e);
    return { stopReason: `change ${passed.length}` };
  });
  on('turn.start', (_, e) => ({ turnId: e.turnId }));
  const envelope = { session_id: 'session-1', transcript_path: '', cwd: REPO };
  const inAgent = { ...envelope, old_cwd: REPO, new_cwd: OWN_WORKTREE, agent_id: 'a1' };
  const inSession = { ...envelope, old_cwd: REPO, new_cwd: WORKTREE };

  await view.open($);
  view.move(OWN_WORKTREE);
  const first = await $.classic.CwdChanged(inAgent);
  await $.turn.start({ text: 'Look around.', turnId: 't1', agentId: 'a1' });
  expect(await view.sent('cwd')).toEqual([{ kind: 'cwd', cwd: REPO }]);
  view.move(WORKTREE);
  const second = await $.classic.CwdChanged(inSession);

  expect(passed).toEqual([
    { hook_event_name: 'CwdChanged', ...inAgent },
    { hook_event_name: 'CwdChanged', ...inSession },
  ]);
  expect([first.stopReason, second.stopReason]).toEqual(['change 1', 'change 2']);
  expect(await view.sent('cwd')).toEqual([
    { kind: 'cwd', cwd: REPO },
    { kind: 'cwd', cwd: WORKTREE },
  ]);
  await view.close();
});

test('a subagent that works in a directory of its own is told once, as its first call starts', async ($, on) => {
  const view = bridge(on, { cwd: REPO });
  on('tool.call', async (_, e) => {
    if (e.tool === 'Bash' && e.command === 'sleep 60') await view.clock.sleep(60_000);
    return { result: {} };
  });
  const own = (agent: string) => ({
    kind: 'agent_worktree',
    agent,
    path: OWN_WORKTREE,
    branch: null,
  });

  await view.open($);
  // In a subagent's hooks `$.session.cwd()` answers the subagent's directory.
  view.move(OWN_WORKTREE);
  const running = $.tool.call({ tool: 'Bash', command: 'sleep 60', agentId: 'a1' });
  expect(await view.sent('agent_worktree')).toEqual([own('a1')]);
  await view.clock.advance(60_000);
  await running;
  await $.tool.call({ tool: 'Bash', command: 'git status', agentId: 'a1' });
  await $.tool.call({ tool: 'EnterWorktree', name: 'deeper', agentId: 'a1' });
  await $.tool.call({ tool: 'TodoWrite', todos: [], agentId: 'a2' });
  // One that works where the session does is not told, wherever it goes afterwards.
  view.move(REPO);
  await $.tool.call({ tool: 'Bash', command: 'ls', agentId: 'a3' });
  view.move(OWN_WORKTREE);
  await $.tool.call({ tool: 'Bash', command: 'ls', agentId: 'a3' });

  expect(await view.sent('agent_worktree')).toEqual([own('a1'), own('a2')]);
  expect(await view.sent('cwd')).toEqual([{ kind: 'cwd', cwd: REPO }]);
  await view.close();
});

test('the subagents looked at are remembered up to 256, the oldest forgotten first', async ($, on) => {
  const view = bridge(on, { cwd: REPO });
  on('tool.call', () => ({ result: {} }));

  await view.open($);
  for (let index = 0; index <= 256; index += 1) {
    await $.tool.call({ tool: 'Bash', command: 'ls', agentId: `a${index}` });
  }
  view.move(OWN_WORKTREE);
  await $.tool.call({ tool: 'Bash', command: 'ls', agentId: 'a256' });
  await $.tool.call({ tool: 'Bash', command: 'ls', agentId: 'a0' });

  expect(await view.sent('agent_worktree')).toEqual([
    { kind: 'agent_worktree', agent: 'a0', path: OWN_WORKTREE, branch: null },
  ]);
  await view.close();
});
