import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { isIsolationRefusal } from '@/features/claudeChat/worktree/worktreeModel';
import { ids } from '../fixtures';
import { createMockConnection, type MockConnection } from '../index';
import {
  answerTo,
  CWD,
  claudeArgs,
  event,
  inFolder,
  openChat,
  parsed,
  permissionRequest,
  startClaude,
  turnEnd,
  working,
} from './chatHarness';
import { WORKTREE_SESSIONS } from './chatWorktreeHistory';

const WORKTREES = `${CWD}/.claude/worktrees`;
const HELLO = {
  type: 'hello',
  protocol: 2,
  cli: '2.1.325',
  model: 'claude-opus-5-5',
  effort: 'xhigh',
  session: expect.any(String),
  plugin: '0.1.6',
  tier: 'user',
  managed: false,
  baseRef: 'fresh',
};

type Chat = Awaited<ReturnType<typeof openChat>>;
interface Row {
  path: string;
  name: string;
  branch: string | null;
  changes: number | null;
  ahead: number | null;
  session: string | null;
  isBusy: boolean;
  isLocked: boolean;
}

const rowsOf = async (chat: Chat) =>
  ((await answerTo(chat, { type: 'list_worktrees', detail: true }))?.worktrees ?? []) as Row[];
const rowOf = async (chat: Chat, name: string) =>
  (await rowsOf(chat)).find((row) => row.name === name);
const statusOf = async (chat: Chat, path: string) =>
  (await answerTo(chat, { type: 'worktree_status', path, detail: true }))?.worktree;
const sessionOf = (chat: Chat) => (chat.started[1] as { session: string }).session;

const turn = (number: number) => `mock-turn-${number}`;
const starting = (number: number) => [
  event({ kind: 'turn_start', turn: turn(number) }),
  event({ kind: 'step', model: 'claude-opus-5-5', effort: 'xhigh' }),
];
const said = (prompt: string) => event({ kind: 'user_ref', ref: expect.any(String), text: prompt });
const saying = (number: number, block: string) =>
  event({ kind: 'text', turn: turn(number), block, text: expect.any(String) });
const ending = (number: number) => turnEnd(turn(number));
const calling = (id: string, tool: string, input: object) =>
  event({ kind: 'tool_start', id, tool, input, agent: null });

/** Plays a default prompt to its end: the command it asks about is allowed. */
async function talk(chat: Chat, prompt: string, number: number) {
  chat.send({ type: 'submit', text: prompt });
  await chat.take(1000);
  chat.send({ type: 'answer', id: String(number), decision: 'allow' });
  await chat.take(1000);
}

let connection: MockConnection;

beforeEach(() => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

describe('a mock claude started in a worktree', () => {
  it('makes the worktree, and its plugin reports the directory right after the hello', async () => {
    const chat = await openChat(connection, ids.work, { claude: ['--worktree', 'fix-timeout'] });
    const path = `${WORKTREES}/fix-timeout`;
    expect(chat.started).toEqual([
      {
        type: 'ready',
        pluginDir: '/mock/plugin',
        rendezvous: '/mock/rendezvous-1.json',
        cli: '2.1.325',
        marketplace: 'installed',
      },
      HELLO,
      inFolder(path),
    ]);
    expect(parsed(chat.started[1])).toMatchObject({ type: 'hello', baseRef: 'fresh' });
    expect(parsed(chat.started[2])).toEqual({ type: 'event', event: { kind: 'cwd', cwd: path } });
    expect(chat.claude?.screen()).toContain('worktrees/fix-timeout');
    expect(chat.claude?.exitCode()).toBeNull();

    expect(await rowOf(chat, 'fix-timeout')).toEqual({
      path,
      name: 'fix-timeout',
      branch: 'worktree-fix-timeout',
      changes: 0,
      ahead: 0,
      lastActiveAt: expect.any(Number),
      session: null,
      isBusy: true,
      isLocked: false,
    });
    expect(await statusOf(chat, path)).toEqual({
      path,
      name: 'fix-timeout',
      branch: 'worktree-fix-timeout',
      isManaged: true,
      changes: 0,
      insertions: 0,
      deletions: 0,
      ahead: 0,
    });
  });

  it('is named by the CLI when nobody named it, differently each time', async () => {
    const first = await openChat(connection, ids.work, { claude: ['--worktree'] });
    const second = await openChat(connection, ids.work, { claude: ['--worktree'] });
    expect(first.started[2]).toEqual(inFolder(`${WORKTREES}/bright-running-fox`));
    expect(second.started[2]).toEqual(inFolder(`${WORKTREES}/calm-drifting-otter`));
    expect(await rowOf(first, 'bright-running-fox')).toMatchObject({
      branch: 'worktree-bright-running-fox',
    });
  });

  it('opens the worktree of that name when there is one', async () => {
    const chat = await openChat(connection, ids.work, { claude: ['--worktree', 'fix-login'] });
    expect(chat.started[2]).toEqual(inFolder(`${WORKTREES}/fix-login`));
    expect((await rowsOf(chat)).map((row) => row.name)).toEqual([
      'fix-login',
      'bench-cache',
      'cm-work-12',
    ]);
    expect(await rowOf(chat, 'fix-login')).toMatchObject({ changes: 3, ahead: 2, isBusy: true });
  });

  it('starts from a subfolder in a worktree of the repository above', async () => {
    const chat = await openChat(connection, ids.work, {
      cwd: `${CWD}/packages/web`,
      claude: ['--worktree', 'web-fix'],
    });
    expect(chat.started[2]).toEqual(inFolder(`${WORKTREES}/web-fix`));
  });

  it('says in its hello which base the launch’s settings chose', async () => {
    const chat = await openChat(connection, ids.work, {
      claude: ['--worktree', 'from-head'],
      settings: { worktree: { baseRef: 'head' } },
    });
    expect(chat.started[1]).toEqual({ ...HELLO, baseRef: 'head' });
    expect(parsed(chat.started[1])).toMatchObject({ baseRef: 'head' });
  });

  it('reports the worktree when it is started after the plugin’s hello', async () => {
    const chat = await openChat(connection);
    expect(chat.started.slice(1)).toEqual([HELLO, inFolder()]);
    startClaude(connection, claudeArgs(chat.rendezvous, ['--worktree', 'late']));
    expect(await chat.take()).toEqual([inFolder(`${WORKTREES}/late`)]);
  });

  it('stays in the folder without the flag, and reports that once', async () => {
    const chat = await openChat(connection, ids.work, { claude: [] });
    expect(chat.started.slice(1)).toEqual([HELLO, inFolder()]);
    expect(await chat.take(60_000)).toEqual([]);
  });

  it('works on the worktree’s files in the turns that follow', async () => {
    const chat = await openChat(connection, ids.work, { claude: ['--worktree', 'fix-login'] });
    chat.send({ type: 'submit', text: '登入失敗' });
    const events = await chat.take(1000);
    expect(events).toContainEqual(
      calling('tool-read', 'Read', { file_path: `${WORKTREES}/fix-login/src/auth.rs` }),
    );
    expect(events.at(-1)).toEqual(permissionRequest(1));
  });
});

describe('work in the mock’s worktrees', () => {
  it('is left by a turn that ends in a new worktree: changes, commits, and a session', async () => {
    const chat = await openChat(connection, ids.work, { claude: ['--worktree', 'fix-timeout'] });
    await talk(chat, '登入失敗', 1);
    expect(await rowOf(chat, 'fix-timeout')).toMatchObject({
      changes: 3,
      ahead: 2,
      session: sessionOf(chat),
    });
    expect(await statusOf(chat, `${WORKTREES}/fix-timeout`)).toMatchObject({
      changes: 3,
      insertions: 42,
      deletions: 7,
      ahead: 2,
    });
  });

  it('is not left when new worktrees stay clean, until they no longer do', async () => {
    connection.scenarios.worktreeWork(false);
    const chat = await openChat(connection, ids.work, { claude: ['--worktree', 'fix-timeout'] });
    await talk(chat, '登入失敗', 1);
    expect(await rowOf(chat, 'fix-timeout')).toMatchObject({
      changes: 0,
      ahead: 0,
      session: sessionOf(chat),
    });

    connection.scenarios.worktreeWork(true);
    await talk(chat, '再試一次', 2);
    expect(await rowOf(chat, 'fix-timeout')).toMatchObject({ changes: 3, ahead: 2 });
  });

  it('stays as it was in a worktree that was there before', async () => {
    const chat = await openChat(connection, ids.work, { claude: ['--worktree', 'cm-work-12'] });
    await talk(chat, '登入失敗', 1);
    expect(await rowOf(chat, 'cm-work-12')).toMatchObject({
      changes: 0,
      ahead: 0,
      session: sessionOf(chat),
    });
  });

  it('can be read back and resumed: the session returns to its worktree', async () => {
    const chat = await openChat(connection, ids.work, { claude: ['--worktree', 'fix-timeout'] });
    await talk(chat, '登入失敗', 1);
    chat.claude?.close();
    chat.close();

    const resumed = await openChat(connection, ids.work, {
      claude: ['--resume', sessionOf(chat)],
    });
    expect(resumed.started.slice(1)).toEqual([
      { ...HELLO, session: sessionOf(chat) },
      inFolder(`${WORKTREES}/fix-timeout`),
    ]);
    resumed.send({ type: 'read_session', requestId: 'h-1', id: sessionOf(chat) });
    expect(await resumed.take(1000)).toEqual([
      {
        type: 'history_chunk',
        requestId: 'h-1',
        items: [
          { k: 'user', text: '登入失敗', images: 0, ref: expect.any(String) },
          { k: 'text', text: expect.any(String) },
        ],
      },
      { type: 'history_end', requestId: 'h-1', chunks: 1, isPartial: false },
    ]);

    await talk(resumed, '再試一次', 1);
    resumed.send({ type: 'read_session', requestId: 'h-2', id: sessionOf(chat) });
    const [chunk] = (await resumed.take(1000)) as { items: { text: string }[] }[];
    expect(chunk?.items.map((item) => item.text)).toEqual([
      '登入失敗',
      expect.any(String),
      '再試一次',
      expect.any(String),
    ]);
  });

  it('resumes the saved session of a worktree that was there before', async () => {
    const chat = await openChat(connection, ids.work, {
      claude: ['--resume', WORKTREE_SESSIONS.benchCache],
    });
    expect(chat.started.slice(1)).toEqual([
      { ...HELLO, session: WORKTREE_SESSIONS.benchCache },
      inFolder(`${WORKTREES}/bench-cache`),
    ]);
    for (const id of Object.values(WORKTREE_SESSIONS)) {
      chat.send({ type: 'read_session', requestId: 'h-1', id });
      const answers = await chat.take(1000);
      expect(answers.map((answer) => (answer as { type: string }).type)).toEqual([
        'history_chunk',
        'history_end',
      ]);
      expect(answers.map(parsed)).not.toContain(null);
    }
    // A worktree's sessions are kept under its own directory: the folder does not list them.
    chat.send({ type: 'list_sessions', requestId: 'h-2' });
    const [sessions] = (await chat.take(1000)) as { sessions: { id: string }[] }[];
    const listed = sessions?.sessions.map((session) => session.id) ?? [];
    expect(listed).not.toHaveLength(0);
    expect(listed).not.toContain(WORKTREE_SESSIONS.benchCache);
  });

  it('keeps a copy made to fork or rewind beside its session: it resumes in the same place', async () => {
    const copyOf = async (chat: Chat) => {
      chat.send({ type: 'copy_session', requestId: 'c-1', at: null });
      const [copied] = (await chat.take(1000)) as { id: string }[];
      expect(parsed(copied)).toMatchObject({ type: 'session_copied', id: expect.any(String) });
      return copied?.id ?? '';
    };
    const inWorktree = await openChat(connection, ids.work, {
      claude: ['--worktree', 'fix-timeout'],
    });
    await talk(inWorktree, '登入失敗', 1);
    const fork = await copyOf(inWorktree);
    const forked = await openChat(connection, ids.work, { claude: ['--resume', fork] });
    expect(forked.started.slice(1)).toEqual([
      { ...HELLO, session: fork },
      inFolder(`${WORKTREES}/fix-timeout`),
    ]);

    const inFolderOnly = await openChat(connection, ids.work, { claude: [] });
    await talk(inFolderOnly, '登入失敗', 1);
    const plain = await copyOf(inFolderOnly);
    const resumed = await openChat(connection, ids.work, { claude: ['--resume', plain] });
    expect(resumed.started.slice(1)).toEqual([{ ...HELLO, session: plain }, inFolder()]);
  });

  it('resumes in the folder when the session’s worktree is gone, or it had none', async () => {
    connection.scenarios.worktreeFolder('empty');
    const gone = await openChat(connection, ids.work, {
      claude: ['--resume', WORKTREE_SESSIONS.fixLogin],
    });
    expect(gone.started.slice(1)).toEqual([
      { ...HELLO, session: WORKTREE_SESSIONS.fixLogin },
      inFolder(),
    ]);
    const plain = '00000000-0000-4000-8000-000000000001';
    const other = await openChat(connection, ids.work, { claude: ['--resume', plain] });
    expect(other.started.slice(1)).toEqual([{ ...HELLO, session: plain }, inFolder()]);
  });
});

describe('the mock’s turns about worktrees', () => {
  it('enters a new worktree: the call, the worktree it made, then the new directory', async () => {
    const chat = await openChat(connection, ids.work, { claude: [] });
    const path = `${WORKTREES}/bright-running-fox`;
    const worktree = { path, branch: 'worktree-bright-running-fox' };
    chat.send({ type: 'submit', text: '請進入 worktree 再動手' });
    expect(await chat.take(899)).toEqual([
      ...starting(1),
      saying(1, '0.0'),
      calling('tool-enter-mock-turn-1', 'EnterWorktree', {}),
      said('請進入 worktree 再動手'),
    ]);
    const rest = await chat.take(1);
    expect(rest).toEqual([
      event({
        kind: 'tool_end',
        id: 'tool-enter-mock-turn-1',
        isError: false,
        text: `Created worktree at ${path} on branch worktree-bright-running-fox.`,
        agent: null,
        worktree,
      }),
      inFolder(path),
      saying(1, '1.0'),
      ending(1),
    ]);
    expect(parsed(rest[0])).toMatchObject({
      event: { kind: 'tool_end', isError: false, worktree },
    });
    expect(parsed(rest[1])).toEqual({ type: 'event', event: { kind: 'cwd', cwd: path } });

    // The turn ended in the new worktree, and the tab's claude is in it now.
    expect(await rowOf(chat, 'bright-running-fox')).toMatchObject({
      changes: 3,
      ahead: 2,
      isBusy: true,
    });
  });

  it('leaves it again and keeps it: the worktree it left, then the folder', async () => {
    const chat = await openChat(connection, ids.work, { claude: [] });
    chat.send({ type: 'submit', text: '進入 worktree' });
    await chat.take(1000);
    const path = `${WORKTREES}/bright-running-fox`;
    const worktree = { path, branch: 'worktree-bright-running-fox' };

    chat.send({ type: 'submit', text: '可以離開 worktree 了' });
    const events = await chat.take(1000);
    expect(events).toEqual([
      ...starting(2),
      calling('tool-exit-mock-turn-2', 'ExitWorktree', { action: 'keep' }),
      said('可以離開 worktree 了'),
      event({
        kind: 'tool_end',
        id: 'tool-exit-mock-turn-2',
        isError: false,
        text: `Exited worktree. Your work is preserved at ${path} on branch worktree-bright-running-fox.`,
        agent: null,
        worktree,
      }),
      inFolder(),
      saying(2, '1.0'),
      ending(2),
    ]);
    expect(parsed(events[4])).toMatchObject({ event: { kind: 'tool_end', worktree } });

    // The worktree stays, nobody is in it, and its transcript went back to the folder.
    expect(await rowOf(chat, 'bright-running-fox')).toMatchObject({
      changes: 3,
      ahead: 2,
      isBusy: false,
      session: null,
    });
  });

  it('switches by path to a worktree the prompt names, and makes one of a new name', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '進入 worktree bench-cache' });
    const switched = await chat.take(1000);
    const benchCache = `${WORKTREES}/bench-cache`;
    expect(switched).toContainEqual(
      calling('tool-enter-mock-turn-1', 'EnterWorktree', { path: benchCache }),
    );
    expect(switched).toContainEqual(
      event({
        kind: 'tool_end',
        id: 'tool-enter-mock-turn-1',
        isError: false,
        text: `Switched to worktree ${benchCache} on branch worktree-bench-cache.`,
        agent: null,
        worktree: { path: benchCache, branch: 'worktree-bench-cache' },
      }),
    );
    expect(switched).toContainEqual(inFolder(benchCache));

    // From inside a worktree the CLI switches to another one that exists.
    chat.send({ type: 'submit', text: '進入 worktree fix-login' });
    expect(await chat.take(1000)).toContainEqual(inFolder(`${WORKTREES}/fix-login`));

    const fresh = await openChat(connection);
    fresh.send({ type: 'submit', text: '進入 worktree try-cache，量一下' });
    const made = await fresh.take(1000);
    expect(made).toContainEqual(
      calling('tool-enter-mock-turn-1', 'EnterWorktree', { name: 'try-cache' }),
    );
    expect(made).toContainEqual(inFolder(`${WORKTREES}/try-cache`));
  });

  it('fails the call, as an ordinary error, when it cannot enter or has nothing to leave', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '離開 worktree' });
    expect(await chat.take(1000)).toEqual([
      ...starting(1),
      calling('tool-exit-mock-turn-1', 'ExitWorktree', { action: 'keep' }),
      said('離開 worktree'),
      event({
        kind: 'tool_end',
        id: 'tool-exit-mock-turn-1',
        isError: true,
        text: 'No active worktree session to exit.',
        agent: null,
      }),
      saying(1, '1.0'),
      ending(1),
    ]);

    chat.send({ type: 'submit', text: '進入 worktree fix-login' });
    await chat.take(1000);
    chat.send({ type: 'submit', text: '再進入 worktree' });
    const inside = await chat.take(1000);
    expect(inside).toContainEqual(
      event({
        kind: 'tool_end',
        id: 'tool-enter-mock-turn-3',
        isError: true,
        text: expect.stringContaining('only the `path` form is available'),
        agent: null,
      }),
    );
    expect(inside.filter((message) => parsed(message) === null)).toEqual([]);
    expect(inside).not.toContainEqual(event({ kind: 'cwd', cwd: expect.any(String) }));

    connection.scenarios.worktreeFolder('notRepository');
    const plain = await openChat(connection);
    plain.send({ type: 'submit', text: '進入 worktree' });
    const refused = await plain.take(1000);
    expect(refused).toContainEqual(
      event({
        kind: 'tool_end',
        id: 'tool-enter-mock-turn-1',
        isError: true,
        text: expect.stringContaining('git repository'),
        agent: null,
      }),
    );
    expect(refused).not.toContainEqual(event({ kind: 'cwd', cwd: expect.any(String) }));
  });

  it('is kept out of the main folder in the words the CLI documents', async () => {
    const chat = await openChat(connection, ids.work, { claude: ['--worktree', 'fix-login'] });
    const path = `${WORKTREES}/fix-login`;
    chat.send({ type: 'submit', text: '順便看一下主要資料夾' });
    const events = await chat.take(1000);
    const refusal = `This session is isolated in the worktree ${path}, but this command points git at the shared checkout ${CWD} with -C. Refusing to run it — a worktree-isolated session's git operations must target its own worktree. Run it from ${path} instead.`;
    expect(events).toEqual([
      ...starting(1),
      saying(1, '0.0'),
      calling('tool-main-mock-turn-1', 'Bash', {
        command: `git -C ${CWD} status --short`,
        description: 'Check the main folder',
      }),
      said('順便看一下主要資料夾'),
      event({
        kind: 'tool_end',
        id: 'tool-main-mock-turn-1',
        isError: true,
        text: refusal,
        agent: null,
      }),
      calling('tool-here-mock-turn-1', 'Bash', {
        command: 'git status --short',
        description: 'Check this worktree',
      }),
      event({
        kind: 'tool_end',
        id: 'tool-here-mock-turn-1',
        isError: false,
        text: expect.stringContaining('src/auth.rs'),
        agent: null,
      }),
      saying(1, '1.0'),
      ending(1),
    ]);
    expect(isIsolationRefusal(refusal)).toBe(true);
    expect(parsed(events[5])).toMatchObject({
      event: { kind: 'tool_end', isError: true, text: refusal, worktree: null },
    });
  });

  it('takes the same words as any other prompt outside a worktree', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '看一下主要資料夾' });
    expect(await chat.take(1000)).toEqual([
      ...working(1, '看一下主要資料夾'),
      permissionRequest(1),
    ]);
  });
});

describe('the mock’s subagent with a worktree of its own', () => {
  const AGENT = 'agent-tests-1';

  it('is started with isolation, and says where it works at its first call', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '放到背景去做' });
    const launched = await chat.take(599);
    expect(launched).toContainEqual(
      calling(`tool-${AGENT}`, 'Agent', {
        description: '補上 token 更新的測試',
        prompt: '…',
        run_in_background: true,
        isolation: 'worktree',
      }),
    );
    expect(launched).toContainEqual(
      calling('tool-agent-bg-1', 'Agent', {
        description: '找出所有 token 用法',
        prompt: '…',
        run_in_background: true,
      }),
    );
    expect(launched).not.toContainEqual(event(expect.objectContaining({ kind: 'agent_worktree' })));

    const [first, write, written] = (await chat.take(1)) as { event: { path: string } }[];
    const path = first?.event.path ?? '';
    expect(path).toMatch(new RegExp(`^${WORKTREES}/agent-[0-9a-f]{8}$`));
    expect(first).toEqual(event({ kind: 'agent_worktree', agent: AGENT, path, branch: null }));
    expect(parsed(first)).toEqual(first);
    expect(write).toEqual(
      event({
        kind: 'tool_start',
        id: `${AGENT}-write`,
        tool: 'Write',
        input: { file_path: `${path}/tests/token_refresh.rs`, content: expect.any(String) },
        agent: AGENT,
      }),
    );
    expect(written).toMatchObject({ event: { kind: 'tool_end', id: `${AGENT}-write` } });

    // The bridge names its branch, and git holds it locked while the subagent runs.
    const name = path.slice(WORKTREES.length + 1);
    expect(await statusOf(chat, path)).toMatchObject({ name, branch: `worktree-${name}` });
    expect(await rowOf(chat, name)).toMatchObject({ isLocked: true, changes: 0 });
    expect(
      await answerTo(chat, { type: 'worktree_remove', path, force: true, wait: false }),
    ).toEqual({ type: 'worktree_removed', ok: false, reason: 'locked', isBranchDeleted: false });

    await chat.take(3000);
    expect(await rowOf(chat, name)).toMatchObject({ isLocked: false, changes: 1, ahead: 0 });
  });

  it('lets go of the worktree when the tab closes before the subagent is done', async () => {
    const chat = await openChat(connection);
    const other = await openChat(connection);
    chat.send({ type: 'submit', text: '放到背景去做' });
    await chat.take(1000);
    const [held] = (await rowsOf(other)).filter((row) => row.isLocked);
    expect(held).toBeDefined();

    chat.close();
    expect((await rowsOf(other)).filter((row) => row.isLocked)).toEqual([]);
  });

  it('works in the folder like the others where there is no repository', async () => {
    connection.scenarios.worktreeFolder('notRepository');
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '放到背景去做' });
    const events = await chat.take(10_000);
    expect(events).not.toContainEqual(event(expect.objectContaining({ kind: 'agent_worktree' })));
    expect(events).toContainEqual(
      event({ kind: 'agent_end', agent: AGENT, reason: 'error', answer: '' }),
    );
  });
});
