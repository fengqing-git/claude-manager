import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { BridgeCommand } from '../protocol';
import type { WorktreeMessage } from './worktreeProtocol';
import {
  abandonWorktreeRequests,
  askWorktree,
  type BridgePort,
  laneOf,
  receiveWorktree,
  removalsOn,
} from './worktreeRequests';

type Sent = Extract<BridgeCommand, { requestId: string }>;

function port() {
  const sent: Sent[] = [];
  const bridge: BridgePort = { send: (command) => sent.push(command as Sent), close: vi.fn() };
  return { bridge, sent, id: (index: number) => sent[index]?.requestId ?? '' };
}

const REPO = {
  type: 'repo_info',
  state: 'not_repository',
  root: null,
  branch: null,
  head: null,
  defaultBranch: null,
  isIgnored: null,
} as const;
const repo = (requestId: string): WorktreeMessage => ({ ...REPO, requestId });
const removed = (requestId: string): WorktreeMessage => ({
  type: 'worktree_removed',
  requestId,
  ok: true,
  reason: '',
  isBranchDeleted: true,
});
const REMOVE = { type: 'worktree_remove', path: '/r/x', force: false, wait: true } as const;

let ports: ReturnType<typeof port>[] = [];
const open = () => {
  const opened = port();
  ports.push(opened);
  return opened;
};

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  for (const { bridge } of ports) abandonWorktreeRequests(bridge);
  ports = [];
  vi.useRealTimers();
});

describe('questions to a bridge', () => {
  it('go out with an id the bridge takes, and resolve to the answer that names it', async () => {
    const { bridge, sent, id } = open();
    const answer = askWorktree(bridge, { type: 'repo_info' });
    expect(sent).toEqual([
      { type: 'repo_info', requestId: expect.stringMatching(/^w-[0-9a-z]{6}-[0-9a-z]+$/) },
    ]);
    receiveWorktree(bridge, repo(id(0)));
    await expect(answer).resolves.toEqual(repo(id(0)));
  });

  it('carry what was asked', () => {
    const { bridge, sent } = open();
    void askWorktree(bridge, { type: 'list_worktrees', detail: true });
    void askWorktree(bridge, REMOVE);
    expect(sent).toMatchObject([{ type: 'list_worktrees', detail: true }, REMOVE]);
  });

  it('wait their turn: the bridge runs two at a time in a lane', async () => {
    const { bridge, sent, id } = open();
    const first = askWorktree(bridge, { type: 'repo_info' });
    void askWorktree(bridge, { type: 'list_worktrees', detail: false });
    const third = askWorktree(bridge, { type: 'worktree_status', path: '/r/x', detail: false });
    const fourth = askWorktree(bridge, { type: 'worktree_ignore' });
    expect(sent.map((command) => command.type)).toEqual(['repo_info', 'list_worktrees']);
    receiveWorktree(bridge, repo(id(0)));
    await first;
    expect(sent.map((command) => command.type)).toEqual([
      'repo_info',
      'list_worktrees',
      'worktree_status',
    ]);
    receiveWorktree(bridge, {
      type: 'worktree_status',
      requestId: id(2),
      path: '/r/x',
      worktree: null,
    });
    await expect(third).resolves.toMatchObject({ worktree: null });
    expect(sent.map((command) => command.type).at(-1)).toBe('worktree_ignore');
    receiveWorktree(bridge, { type: 'worktree_ignored', requestId: id(3), ok: true });
    await expect(fourth).resolves.toMatchObject({ ok: true });
  });

  it('that tell a tab where it is never wait behind counting or a removal', async () => {
    const { bridge, sent, id } = open();
    void askWorktree(bridge, { type: 'list_worktrees', detail: true });
    void askWorktree(bridge, { type: 'worktree_status', path: '/r/x', detail: true });
    void askWorktree(bridge, REMOVE);
    void askWorktree(bridge, { type: 'worktree_release', path: '/r/y', wait: true });
    const counting = askWorktree(bridge, { type: 'list_worktrees', detail: true });
    const removal = askWorktree(bridge, { ...REMOVE, path: '/r/z' });
    const where = askWorktree(bridge, { type: 'worktree_status', path: '/r/x', detail: false });
    const repoAnswer = askWorktree(bridge, { type: 'repo_info' });
    expect(sent.map((command) => command.type)).toEqual([
      'list_worktrees',
      'worktree_status',
      'worktree_remove',
      'worktree_release',
      'worktree_status',
      'repo_info',
    ]);
    expect(sent[4]).toMatchObject({ detail: false });
    receiveWorktree(bridge, repo(id(5)));
    await expect(repoAnswer).resolves.toEqual(repo(id(5)));
    receiveWorktree(bridge, {
      type: 'worktree_status',
      requestId: id(4),
      path: '/r/x',
      worktree: null,
    });
    await expect(where).resolves.toMatchObject({ worktree: null });
    // Each lane lets its own next one through as its place frees up.
    receiveWorktree(bridge, removed(id(2)));
    expect(sent.at(-1)).toMatchObject({ type: 'worktree_remove', path: '/r/z' });
    receiveWorktree(bridge, {
      type: 'worktree_list',
      requestId: id(0),
      isPartial: false,
      worktrees: [],
    });
    expect(sent.at(-1)).toMatchObject({ type: 'list_worktrees', detail: true });
    expect(sent).toHaveLength(8);
    void counting;
    void removal;
  });

  it('keep each bridge’s two to itself', () => {
    const one = open();
    const other = open();
    for (const { bridge } of [one, one, one, other])
      void askWorktree(bridge, { type: 'repo_info' });
    expect(one.sent).toHaveLength(2);
    expect(other.sent).toHaveLength(1);
  });

  it('take a bridge that could not run the command, or answered another question, for no answer', async () => {
    const { bridge, id } = open();
    const failed = askWorktree(bridge, { type: 'repo_info' });
    const mixedUp = askWorktree(bridge, { type: 'list_worktrees', detail: false });
    receiveWorktree(bridge, { type: 'worktree_failed', requestId: id(0) });
    receiveWorktree(bridge, repo(id(1)));
    await expect(failed).resolves.toBeNull();
    await expect(mixedUp).resolves.toBeNull();
  });

  it('give up on a bridge that says nothing, which keeps its place until it answers', async () => {
    const { bridge, sent, id } = open();
    const quiet = askWorktree(bridge, { type: 'repo_info' });
    const quick = askWorktree(
      bridge,
      { type: 'worktree_status', path: '/r/x', detail: false },
      3000,
    );
    const waiting = askWorktree(bridge, { type: 'worktree_ignore' });
    await vi.advanceTimersByTimeAsync(3000);
    await expect(quick).resolves.toBeNull();
    // The bridge still runs the one given up on: a third would be one more than it runs.
    expect(sent.map((command) => command.type)).toEqual(['repo_info', 'worktree_status']);
    // An answer that comes after all is nobody's, and lets the next question through.
    receiveWorktree(bridge, {
      type: 'worktree_status',
      requestId: id(1),
      path: '/r/x',
      worktree: null,
    });
    expect(sent.map((command) => command.type).at(-1)).toBe('worktree_ignore');
    receiveWorktree(bridge, { type: 'worktree_ignored', requestId: id(2), ok: true });
    await expect(waiting).resolves.toMatchObject({ ok: true });
    await vi.advanceTimersByTimeAsync(27_000);
    await expect(quiet).resolves.toBeNull();
    receiveWorktree(bridge, repo(id(0)));
  });

  it('let the next question through once one given up on has had a minute more', async () => {
    const { bridge, sent } = open();
    void askWorktree(bridge, { type: 'repo_info' }, 1000);
    void askWorktree(bridge, { type: 'repo_info' }, 1000);
    void askWorktree(bridge, { type: 'worktree_ignore' }, 120_000);
    await vi.advanceTimersByTimeAsync(1000);
    expect(sent).toHaveLength(2);
    await vi.advanceTimersByTimeAsync(60_000);
    expect(sent.map((command) => command.type).at(-1)).toBe('worktree_ignore');
  });

  it('count the time from the asking, also for a question still waiting its turn', async () => {
    const { bridge, sent } = open();
    void askWorktree(bridge, { type: 'repo_info' });
    void askWorktree(bridge, { type: 'repo_info' });
    const late = askWorktree(
      bridge,
      { type: 'worktree_status', path: '/r/x', detail: false },
      3000,
    );
    await vi.advanceTimersByTimeAsync(3000);
    await expect(late).resolves.toBeNull();
    expect(sent.map((command) => command.type)).toEqual(['repo_info', 'repo_info']);
  });

  it('take an answer only from the bridge that was asked', async () => {
    const asked = open();
    const other = open();
    const answer = askWorktree(asked.bridge, { type: 'repo_info' });
    receiveWorktree(other.bridge, repo(asked.id(0)));
    receiveWorktree(asked.bridge, repo('w-0'));
    let isSettled = false;
    void answer.then(() => {
      isSettled = true;
    });
    await vi.advanceTimersByTimeAsync(0);
    expect(isSettled).toBe(false);
    receiveWorktree(asked.bridge, repo(asked.id(0)));
    await expect(answer).resolves.not.toBeNull();
  });

  it('answer nothing more once the bridge is gone', async () => {
    const { bridge, sent } = open();
    const answers = [
      askWorktree(bridge, { type: 'repo_info' }),
      askWorktree(bridge, REMOVE),
      askWorktree(bridge, { type: 'worktree_ignore' }),
    ];
    abandonWorktreeRequests(bridge);
    await expect(Promise.all(answers)).resolves.toEqual([null, null, null]);
    expect(sent).toHaveLength(3);
    expect(removalsOn(bridge)).toBeNull();
  });
});

describe('a bridge whose tab closed while it still runs', () => {
  it('stops answering, but what it runs keeps its place until it has answered', async () => {
    const { bridge, sent, id } = open();
    const running = askWorktree(bridge, { type: 'repo_info' });
    const alsoRunning = askWorktree(bridge, { type: 'worktree_ignore' });
    const waiting = askWorktree(bridge, { type: 'list_worktrees', detail: false });
    abandonWorktreeRequests(bridge, true);
    await expect(Promise.all([running, alsoRunning, waiting])).resolves.toEqual([null, null, null]);

    // A question asked now must not reach the bridge as a third in its lane.
    const next = askWorktree(bridge, { type: 'repo_info' });
    expect(sent).toHaveLength(2);
    // A removal has a lane of its own.
    const removal = askWorktree(bridge, REMOVE);
    expect(sent.map((command) => command.type)).toEqual([
      'repo_info',
      'worktree_ignore',
      'worktree_remove',
    ]);
    receiveWorktree(bridge, repo(id(0)));
    expect(sent.at(-1)).toMatchObject({ type: 'repo_info' });
    receiveWorktree(bridge, repo(id(3)));
    await expect(next).resolves.toMatchObject({ type: 'repo_info' });
    receiveWorktree(bridge, removed(id(2)));
    await expect(removal).resolves.toMatchObject({ ok: true });
  });

  it('lets a removal run on to its answer, sent or still waiting', async () => {
    const { bridge, sent, id } = open();
    void askWorktree(bridge, { type: 'repo_info' });
    const sentRemoval = askWorktree(bridge, REMOVE);
    const queuedRemoval = askWorktree(bridge, { ...REMOVE, path: '/r/y' });
    abandonWorktreeRequests(bridge, true);
    const done = removalsOn(bridge);
    expect(done).not.toBeNull();
    let isDone = false;
    void done?.then(() => {
      isDone = true;
    });
    receiveWorktree(bridge, removed(id(1)));
    await expect(sentRemoval).resolves.toMatchObject({ ok: true });
    await vi.advanceTimersByTimeAsync(0);
    expect(isDone).toBe(false);
    expect(sent.at(-1)).toMatchObject({ type: 'worktree_remove', path: '/r/y' });
    receiveWorktree(bridge, removed(id(2)));
    await expect(queuedRemoval).resolves.toMatchObject({ ok: true });
    await vi.advanceTimersByTimeAsync(0);
    expect(isDone).toBe(true);
    expect(removalsOn(bridge)).toBeNull();
  });

  it('stops waiting for a removal that never answers', async () => {
    const { bridge } = open();
    const removal = askWorktree(bridge, REMOVE, 90_000);
    abandonWorktreeRequests(bridge, true);
    const done = removalsOn(bridge);
    await vi.advanceTimersByTimeAsync(90_000);
    await expect(removal).resolves.toBeNull();
    await expect(done).resolves.toBeUndefined();
  });
});

describe('the lane of a question', () => {
  it('is the one the bridge runs it in', () => {
    expect(laneOf({ type: 'repo_info' })).toBe('quick');
    expect(laneOf({ type: 'worktree_ignore' })).toBe('quick');
    expect(laneOf({ type: 'list_worktrees', detail: false })).toBe('quick');
    expect(laneOf({ type: 'worktree_status', path: '/r/x', detail: false })).toBe('quick');
    expect(laneOf({ type: 'list_worktrees', detail: true })).toBe('detail');
    expect(laneOf({ type: 'worktree_status', path: '/r/x', detail: true })).toBe('detail');
    expect(laneOf(REMOVE)).toBe('change');
    expect(laneOf({ type: 'worktree_release', path: '/r/x', wait: true })).toBe('change');
  });
});
