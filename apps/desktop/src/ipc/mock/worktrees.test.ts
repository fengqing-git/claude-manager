import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { HOME, ids } from './fixtures';
import { createMockConnection, type MockConnection } from './index';
import { answerTo, CWD, claudeArgs, openChat, startClaude } from './scripts/chatHarness';
import { WORKTREE_SESSIONS } from './scripts/chatWorktreeHistory';

const WORKTREES = `${CWD}/.claude/worktrees`;
const WEBSITE = `${HOME}/Developer/website`;
const MINUTE = 60_000;

const READY = {
  type: 'repo_info',
  state: 'ready',
  root: CWD,
  branch: 'feature/login-timeout',
  head: '6ab2677',
  defaultBranch: 'main',
  isIgnored: true,
};
const NOT_REPOSITORY = {
  type: 'repo_info',
  state: 'not_repository',
  root: null,
  branch: null,
  head: null,
  defaultBranch: null,
  isIgnored: null,
};

const FIX_LOGIN = {
  path: `${WORKTREES}/fix-login`,
  name: 'fix-login',
  branch: 'worktree-fix-login',
  changes: 3,
  ahead: 2,
  lastActiveAt: expect.any(Number),
  session: WORKTREE_SESSIONS.fixLogin,
  isBusy: false,
  isLocked: false,
};
const BENCH_CACHE = {
  path: `${WORKTREES}/bench-cache`,
  name: 'bench-cache',
  branch: 'worktree-bench-cache',
  changes: 0,
  ahead: 2,
  lastActiveAt: expect.any(Number),
  session: WORKTREE_SESSIONS.benchCache,
  isBusy: false,
  isLocked: false,
};
const CM_WORK = {
  path: `${WORKTREES}/cm-work-12`,
  name: 'cm-work-12',
  branch: 'cm/work/12',
  changes: 0,
  ahead: 0,
  lastActiveAt: expect.any(Number),
  session: null,
  isBusy: false,
  isLocked: false,
};

const list = (...worktrees: object[]) => ({ type: 'worktree_list', isPartial: false, worktrees });
const removed = (ok: boolean, reason: string, isBranchDeleted = false) => ({
  type: 'worktree_removed',
  ok,
  reason,
  isBranchDeleted,
});

type Chat = Awaited<ReturnType<typeof openChat>>;

const repoOf = (chat: Chat) => answerTo(chat, { type: 'repo_info' });
const rowsOf = async (chat: Chat) =>
  ((await answerTo(chat, { type: 'list_worktrees', detail: true }))?.worktrees ?? []) as {
    name: string;
    lastActiveAt: number;
  }[];
const namesOf = async (chat: Chat) => (await rowsOf(chat)).map((row) => row.name);
const remove = (chat: Chat, name: string, options: object = {}, milliseconds = 1000) =>
  answerTo(
    chat,
    {
      type: 'worktree_remove',
      path: `${WORKTREES}/${name}`,
      force: false,
      wait: false,
      ...options,
    },
    milliseconds,
  );

let connection: MockConnection;

beforeEach(() => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

describe('the mock’s repository', () => {
  it('is every shared folder: on a branch, with a default branch, the worktrees folder ignored', async () => {
    expect(await repoOf(await openChat(connection))).toEqual(READY);
    const website = await openChat(connection, ids.work, { cwd: WEBSITE });
    expect(await repoOf(website)).toEqual({ ...READY, root: WEBSITE });
  });

  it('is the shared folder a subfolder belongs to', async () => {
    const chat = await openChat(connection, ids.work, { cwd: `${CWD}/packages/web` });
    expect(await repoOf(chat)).toEqual(READY);
    expect(await namesOf(chat)).toEqual(['fix-login', 'bench-cache', 'cm-work-12']);
  });

  it('starts with three worktrees in 「app」, and none anywhere else', async () => {
    const chat = await openChat(connection);
    expect(await answerTo(chat, { type: 'list_worktrees', detail: true })).toEqual(
      list(FIX_LOGIN, BENCH_CACHE, CM_WORK),
    );
    const website = await openChat(connection, ids.work, { cwd: WEBSITE });
    expect(await answerTo(website, { type: 'list_worktrees', detail: true })).toEqual(list());
  });

  it('last saw work in them two minutes, a day and three days ago', async () => {
    const rows = await rowsOf(await openChat(connection));
    const minutesAgo = rows.map((row) => Math.round((Date.now() - row.lastActiveAt) / MINUTE));
    expect(minutesAgo).toEqual([2, 24 * 60, 3 * 24 * 60]);
  });

  it('leaves the counts out of a list that was not asked for them', async () => {
    const chat = await openChat(connection);
    const quick = { changes: null, ahead: null };
    const expected = list(
      { ...FIX_LOGIN, ...quick },
      { ...BENCH_CACHE, ...quick },
      { ...CM_WORK, ...quick },
    );
    expect(await answerTo(chat, { type: 'list_worktrees', detail: false })).toEqual(expected);
    expect(await answerTo(chat, { type: 'list_worktrees' })).toEqual(expected);
    expect(await answerTo(chat, { type: 'list_worktrees', detail: 'yes' })).toEqual(expected);
  });

  it('says which worktree a directory is in, and what work that holds', async () => {
    const chat = await openChat(connection);
    const inside = `${WORKTREES}/fix-login/src`;
    const fixLogin = {
      path: `${WORKTREES}/fix-login`,
      name: 'fix-login',
      branch: 'worktree-fix-login',
      isManaged: true,
    };
    expect(await answerTo(chat, { type: 'worktree_status', path: inside, detail: true })).toEqual({
      type: 'worktree_status',
      path: inside,
      worktree: { ...fixLogin, changes: 3, insertions: 42, deletions: 7, ahead: 2 },
    });
    // Without detail only where the directory is, as the bridge answers it.
    const unknown = { changes: null, insertions: null, deletions: null, ahead: null };
    expect(await answerTo(chat, { type: 'worktree_status', path: inside })).toEqual({
      type: 'worktree_status',
      path: inside,
      worktree: { ...fixLogin, ...unknown },
    });
    for (const path of [CWD, `${CWD}/src`, `${WORKTREES}/nothing-here`, WORKTREES]) {
      expect(await answerTo(chat, { type: 'worktree_status', path })).toEqual({
        type: 'worktree_status',
        path,
        worktree: null,
      });
    }
  });

  it('leaves out its own checkout when the tab’s folder is a worktree', async () => {
    const chat = await openChat(connection, ids.work, { cwd: `${WORKTREES}/fix-login` });
    expect(await repoOf(chat)).toEqual(READY);
    expect(await namesOf(chat)).toEqual(['bench-cache', 'cm-work-12']);
    const own = `${WORKTREES}/fix-login/src`;
    expect(await answerTo(chat, { type: 'worktree_status', path: own })).toEqual({
      type: 'worktree_status',
      path: own,
      worktree: null,
    });
    expect(await answerTo(chat, { type: 'worktree_status', path: BENCH_CACHE.path })).toEqual({
      type: 'worktree_status',
      path: BENCH_CACHE.path,
      worktree: expect.objectContaining({ name: 'bench-cache', isManaged: true }),
    });
    expect(await remove(chat, 'fix-login', { force: true })).toEqual(removed(false, 'refused'));
  });

  it('cannot run a command whose path is no path, and says nothing without an id to answer', async () => {
    const chat = await openChat(connection);
    for (const path of [undefined, 7, 'relative/dir', `${CWD}/../app`, `${CWD}//src`, `${CWD}/`]) {
      expect(await answerTo(chat, { type: 'worktree_status', path })).toEqual({
        type: 'worktree_failed',
      });
    }
    chat.send({ type: 'repo_info' });
    chat.send({ type: 'repo_info', requestId: 'Not An Id' });
    expect(await chat.take(1000)).toEqual([]);
  });

  it('runs two commands at a time in each lane and refuses a third, as the bridge does', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'repo_info', requestId: 'a-1' });
    chat.send({ type: 'list_worktrees', requestId: 'a-2' });
    chat.send({ type: 'worktree_status', requestId: 'a-3', path: CWD });
    // Counting what a worktree holds runs beside them.
    chat.send({ type: 'worktree_status', requestId: 'a-4', path: CWD, detail: true });
    expect(await chat.take()).toEqual([{ type: 'worktree_failed', requestId: 'a-3' }]);
    const answers = (await chat.take(1000)) as { requestId: string }[];
    expect(answers.map((answer) => answer.requestId).sort()).toEqual(['a-1', 'a-2', 'a-4']);

    expect(await answerTo(chat, { type: 'worktree_status', path: CWD })).toMatchObject({
      type: 'worktree_status',
    });
  });

  it('adds the worktrees folder to the ignore list of one repository', async () => {
    connection.scenarios.worktreeFolder('notIgnored');
    const chat = await openChat(connection);
    const website = await openChat(connection, ids.work, { cwd: WEBSITE });
    expect(await repoOf(chat)).toEqual({ ...READY, isIgnored: false });

    expect(await answerTo(chat, { type: 'worktree_ignore' })).toEqual({
      type: 'worktree_ignored',
      ok: true,
    });
    expect(await repoOf(chat)).toEqual(READY);
    expect(await repoOf(website)).toEqual({ ...READY, root: WEBSITE, isIgnored: false });
  });
});

describe('removing a worktree in the mock', () => {
  it('removes a clean one, and keeps a branch that is not the worktree’s own', async () => {
    const chat = await openChat(connection);
    expect(await remove(chat, 'cm-work-12')).toEqual(removed(true, '', false));
    expect(await namesOf(chat)).toEqual(['fix-login', 'bench-cache']);
  });

  it('refuses one that holds changes or commits, until it is forced', async () => {
    const chat = await openChat(connection);
    expect(await remove(chat, 'fix-login')).toEqual(removed(false, 'dirty'));
    expect(await remove(chat, 'bench-cache')).toEqual(removed(false, 'dirty'));
    expect(await namesOf(chat)).toEqual(['fix-login', 'bench-cache', 'cm-work-12']);

    expect(await remove(chat, 'fix-login', { force: true })).toEqual(removed(true, '', true));
    // Only JSON true forces.
    expect(await remove(chat, 'bench-cache', { force: 'true' })).toEqual(removed(false, 'dirty'));
    expect(await namesOf(chat)).toEqual(['bench-cache', 'cm-work-12']);
  });

  it('finds one that git does not list already gone, and deletes nothing', async () => {
    const chat = await openChat(connection);
    expect(await remove(chat, 'never-made')).toEqual(removed(true, 'gone'));
    expect(await remove(chat, 'fix-login/src')).toEqual(removed(true, 'gone'));
    expect(await namesOf(chat)).toEqual(['fix-login', 'bench-cache', 'cm-work-12']);
  });

  it('refuses a path that is no managed worktree of this repository', async () => {
    const chat = await openChat(connection);
    for (const path of [CWD, WORKTREES, `${WEBSITE}/.claude/worktrees/fix-login`, 'fix-login', 7]) {
      expect(await answerTo(chat, { type: 'worktree_remove', path, force: true })).toEqual(
        removed(false, 'refused'),
      );
    }
    const website = await openChat(connection, ids.work, { cwd: WEBSITE });
    expect(await remove(website, 'fix-login', { force: true })).toEqual(removed(false, 'refused'));
  });

  it('leaves one a claude runs in, and removes it once that claude is gone', async () => {
    const chat = await openChat(connection);
    const other = await openChat(connection, ids.work, { claude: ['--worktree', 'cm-work-12'] });
    expect(await rowsOf(chat)).toContainEqual({ ...CM_WORK, isBusy: true });
    expect(await remove(chat, 'cm-work-12')).toEqual(removed(false, 'busy'));

    other.claude?.close();
    expect(await remove(chat, 'cm-work-12')).toEqual(removed(true, ''));
  });

  it('leaves one a shell is open in', async () => {
    const chat = await openChat(connection);
    const shell = connection.client.attachTerminal(
      {
        instance: ids.work,
        program: { shell: { argv: null } },
        cwd: `${WORKTREES}/cm-work-12`,
        tty: { cols: 80, rows: 24, term: 'xterm-256color' },
        env: { colorterm: null, termProgram: null, termProgramVersion: null },
        origin: 'Claude Manager',
        clipboard: false,
      },
      { onEvent: () => {}, onData: () => {} },
    );
    expect(await remove(chat, 'cm-work-12')).toEqual(removed(false, 'busy'));
    shell.close();
    expect(await remove(chat, 'cm-work-12')).toEqual(removed(true, ''));
  });

  it('waits for the tab’s own claude to be gone when asked to', async () => {
    const chat = await openChat(connection, ids.work, { claude: ['--worktree', 'cm-work-12'] });
    chat.send({
      type: 'worktree_remove',
      requestId: 'r-1',
      path: CM_WORK.path,
      force: false,
      wait: true,
    });
    expect(await chat.take(600)).toEqual([]);
    chat.claude?.close();
    expect(await chat.take(400)).toEqual([{ ...removed(true, ''), requestId: 'r-1' }]);
  });

  it('gives up waiting after ten seconds, and removes nothing', async () => {
    const chat = await openChat(connection, ids.work, { claude: ['--worktree', 'cm-work-12'] });
    chat.send({
      type: 'worktree_remove',
      requestId: 'r-1',
      path: CM_WORK.path,
      force: true,
      wait: true,
    });
    expect(await chat.take(10_800)).toEqual([]);
    expect(await chat.take(200)).toEqual([{ ...removed(false, 'busy'), requestId: 'r-1' }]);
    expect(await namesOf(chat)).toContain('cm-work-12');
  });

  it('counts only the programs inside the worktree when it does not wait', async () => {
    const chat = await openChat(connection, ids.work, { claude: [] });
    expect(await remove(chat, 'cm-work-12')).toEqual(removed(true, ''));
  });
});

describe('releasing a kept worktree in the mock', () => {
  const released = (ok: boolean) => ({ type: 'worktree_released', ok });
  const release = (chat: Chat, path: unknown) =>
    answerTo(chat, { type: 'worktree_release', path, wait: true });

  it('waits for the tab’s own claude to be gone, and leaves the worktree as it is', async () => {
    const chat = await openChat(connection, ids.work, { claude: ['--worktree', 'cm-work-12'] });
    chat.send({ type: 'worktree_release', requestId: 'r-1', path: CM_WORK.path, wait: true });
    expect(await chat.take(600)).toEqual([]);
    chat.claude?.close();
    expect(await chat.take(400)).toEqual([{ ...released(true), requestId: 'r-1' }]);
    expect(await rowsOf(chat)).toContainEqual(CM_WORK);
  });

  it('refuses a path that is no managed worktree, and has nothing to do for one git does not list', async () => {
    const chat = await openChat(connection);
    for (const path of [CWD, WORKTREES, `${WEBSITE}/.claude/worktrees/fix-login`, 'fix-login', 7]) {
      expect(await release(chat, path), String(path)).toEqual(released(false));
    }
    expect(await release(chat, `${WORKTREES}/never-made`)).toEqual(released(true));
    expect(await release(chat, FIX_LOGIN.path)).toEqual(released(true));
    expect(await namesOf(chat)).toEqual(['fix-login', 'bench-cache', 'cm-work-12']);
  });
});

describe('the mock’s worktree switches', () => {
  it('empties every repository of worktrees', async () => {
    const chat = await openChat(connection);
    connection.scenarios.worktreeFolder('empty');
    expect(await repoOf(chat)).toEqual(READY);
    expect(await answerTo(chat, { type: 'list_worktrees', detail: true })).toEqual(list());
  });

  it('shows the worktrees folder as not ignored yet', async () => {
    connection.scenarios.worktreeFolder('notIgnored');
    const chat = await openChat(connection);
    expect(await repoOf(chat)).toEqual({ ...READY, isIgnored: false });
    expect(await namesOf(chat)).toEqual(['fix-login', 'bench-cache', 'cm-work-12']);
  });

  it('makes every folder a plain folder, to tabs that are open too', async () => {
    const chat = await openChat(connection);
    connection.scenarios.worktreeFolder('notRepository');
    expect(await repoOf(chat)).toEqual(NOT_REPOSITORY);
    expect(await answerTo(chat, { type: 'list_worktrees', detail: true })).toEqual(list());
    expect(await answerTo(chat, { type: 'worktree_status', path: FIX_LOGIN.path })).toEqual({
      type: 'worktree_status',
      path: FIX_LOGIN.path,
      worktree: null,
    });
    expect(await answerTo(chat, { type: 'worktree_ignore' })).toEqual({
      type: 'worktree_ignored',
      ok: false,
    });
    expect(await remove(chat, 'fix-login', { force: true })).toEqual(removed(false, 'refused'));
  });

  it('refuses to start a worktree in a plain folder, in the CLI’s words', async () => {
    connection.scenarios.worktreeFolder('notRepository');
    const chat = await openChat(connection, ids.work, { claude: ['--worktree', 'fix-login'] });
    expect(chat.claude?.screen()).toBe('Can only use --worktree in a git repository\r\n');
    expect(chat.claude?.exitCode()).toBe(1);
    expect(chat.started.map((message) => (message as { type: string }).type)).toEqual(['ready']);
  });

  it('puts the three worktrees back, and forgets what was ignored', async () => {
    connection.scenarios.worktreeFolder('notIgnored');
    const chat = await openChat(connection);
    await answerTo(chat, { type: 'worktree_ignore' });
    await remove(chat, 'cm-work-12');
    expect(await namesOf(chat)).toEqual(['fix-login', 'bench-cache']);

    connection.scenarios.worktreeFolder('repository');
    expect(await repoOf(chat)).toEqual(READY);
    expect(await answerTo(chat, { type: 'list_worktrees', detail: true })).toEqual(
      list(FIX_LOGIN, BENCH_CACHE, CM_WORK),
    );
    connection.scenarios.worktreeFolder('notIgnored');
    expect(await repoOf(chat)).toEqual({ ...READY, isIgnored: false });
  });

  it('fails the next removal as busy, and only that one', async () => {
    const chat = await openChat(connection);
    connection.scenarios.failNextWorktreeRemoval();
    // A removal that has nothing to remove does not use the failure up.
    expect(await remove(chat, 'never-made')).toEqual(removed(true, 'gone'));
    expect(await remove(chat, 'cm-work-12')).toEqual(removed(false, 'busy'));
    expect(await remove(chat, 'cm-work-12')).toEqual(removed(true, ''));
  });

  it('fails a removal that waits soon after the wait began', async () => {
    const chat = await openChat(connection);
    connection.scenarios.failNextWorktreeRemoval();
    chat.send({ type: 'worktree_remove', requestId: 'r-1', path: CM_WORK.path, wait: true });
    expect(await chat.take(800)).toEqual([]);
    expect(await chat.take(100)).toEqual([{ ...removed(false, 'busy'), requestId: 'r-1' }]);
  });

  it('fails the next claude that starts in a worktree, before its plugin says hello', async () => {
    connection.scenarios.failNextWorktree();
    const plain = await openChat(connection, ids.work, { claude: [] });
    expect(plain.claude?.exitCode()).toBeNull();
    expect(plain.started).toHaveLength(3);

    const failed = await openChat(connection, ids.work, { claude: ['--worktree', 'try-this'] });
    expect(failed.claude?.screen()).toMatch(/^Error creating worktree: .+\r\n$/);
    expect(failed.claude?.exitCode()).toBe(1);
    expect(failed.started.map((message) => (message as { type: string }).type)).toEqual(['ready']);
    expect(await failed.take(60_000)).toEqual([]);
    expect(await namesOf(plain)).not.toContain('try-this');

    const next = await openChat(connection, ids.work, { claude: ['--worktree', 'try-this'] });
    expect(next.claude?.exitCode()).toBeNull();
    expect(next.started).toHaveLength(3);
    expect(await namesOf(plain)).toContain('try-this');
  });

  it('refuses a name the CLI would not take, and makes nothing', async () => {
    const chat = await openChat(connection, ids.work, { claude: ['--worktree', '../outside'] });
    expect(chat.claude?.screen()).toBe('Error creating worktree: invalid worktree name\r\n');
    expect(chat.claude?.exitCode()).toBe(1);
    const other = await openChat(connection);
    expect(await namesOf(other)).toEqual(['fix-login', 'bench-cache', 'cm-work-12']);

    const nested = await openChat(connection, ids.work, { claude: ['--worktree', 'team/fix'] });
    expect(nested.claude?.exitCode()).toBeNull();
    expect(await rowsOf(other)).toContainEqual(
      expect.objectContaining({
        path: `${WORKTREES}/team/fix`,
        name: 'team/fix',
        branch: 'worktree-team/fix',
      }),
    );
  });

  it('lets a failed claude that was started late change nothing', async () => {
    const chat = await openChat(connection);
    connection.scenarios.failNextWorktree();
    const claude = startClaude(connection, claudeArgs(chat.rendezvous, ['--worktree', 'late']));
    expect(await chat.take(1000)).toEqual([]);
    expect(claude.exitCode()).toBe(1);
  });
});
