import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatItem } from '../chatModel';
import { send } from '../chatRoute';
import { useChatStore } from '../chatStore';
import { patchChat, setRunning, showChat } from '../chatTestKit';
import { forgetHistory, receiveHistory } from '../history/historyStore';
import { branch, pointAfter } from './branchActions';
import { joinDraft, takeHandover } from './handover';

vi.mock('../chatRoute', async (original) => ({
  ...(await original<typeof import('../chatRoute')>()),
  send: vi.fn(),
}));
vi.mock('../chatActions', async (original) => ({
  ...(await original<typeof import('../chatActions')>()),
  showChatPane: vi.fn(),
}));
vi.mock('@/features/terminal/tabActions', () => ({
  closeTab: (id: string) => useTerminalStore.getState().closeTab(id),
}));

const SESSION = '11111111-2222-4333-8444-555555555555';
const COPY = '22222222-2222-4333-8444-555555555555';
const PROMPT = '33333333-2222-4333-8444-555555555555';

const terminal = () => useTerminalStore.getState();
const lastCommand = () => vi.mocked(send).mock.calls.at(-1)?.[1] as { requestId: string };

function openChat(): string {
  const before = terminal().openTab(1, 'claude', '/work', { chat: true });
  const id = terminal().openTab(1, 'claude', '/work', { chat: true });
  const after = terminal().openTab(1, 'claude', '/work', { chat: true });
  terminal().activateTab(1, id);
  showChat(id, { cli: '2.1.325', model: null, effort: null, sessionId: SESSION });
  return [before, id, after][1] as string;
}

function answer(tabId: string, id: string | null, images = 0) {
  receiveHistory(tabId, {
    type: 'session_copied',
    requestId: lastCommand().requestId,
    id,
    prompt: 'fix the login',
    images,
  });
}

beforeEach(() => {
  vi.mocked(send).mockClear();
});

afterEach(() => {
  for (const id of Object.keys(terminal().tabs)) {
    terminal().closeTab(id);
    forgetHistory(id);
    useChatStore.getState().remove(id);
  }
});

describe('branch', () => {
  it('rewinds in place: the copy takes the tab’s spot, with the prompt and the draft in its box', async () => {
    const tabId = openChat();
    const order = terminal().order[1] ?? [];
    const files = [{ id: 'f-1', name: 'notes.pdf', file: new Blob(['pdf']) }];
    const done = branch(tabId, { at: PROMPT, mode: 'before' }, 'rewind', 'prompt', {
      text: 'half written',
      images: [],
      files,
    });
    expect(vi.mocked(send).mock.calls.at(-1)?.[1]).toMatchObject({
      type: 'copy_session',
      id: SESSION,
      at: PROMPT,
      mode: 'before',
    });
    answer(tabId, COPY, 2);
    expect(await done).toBe('done');
    const now = terminal().order[1] ?? [];
    expect(now).toHaveLength(order.length);
    expect(now.indexOf(tabId)).toBe(-1);
    const opened = now[order.indexOf(tabId)] as string;
    expect(terminal().tabs[opened]).toMatchObject({ chat: true, resume: COPY, cwd: '/work' });
    expect(terminal().active[1]).toBe(opened);
    expect(takeHandover(opened)).toEqual({
      text: 'fix the login\n\nhalf written',
      saved: { session: SESSION, ref: PROMPT, count: 2 },
      waiting: [],
      files,
    });
    expect(takeHandover(opened)).toBeNull();
  });

  it('forks beside the tab and leaves it as it was', async () => {
    const tabId = openChat();
    const done = branch(tabId, { at: null, mode: 'all' }, 'fork', 'reply', null);
    answer(tabId, COPY);
    expect(await done).toBe('done');
    const order = terminal().order[1] ?? [];
    expect(order[order.indexOf(tabId) + 1]).toSatisfy(
      (id: string) => terminal().tabs[id]?.resume === COPY,
    );
    expect(terminal().tabs[tabId]).toBeDefined();
    // A fork from a reply carries on after it: nothing to put back in the box.
    expect(takeHandover(order[order.indexOf(tabId) + 1] as string)).toBeNull();
  });

  it('starts afresh when nothing came before the prompt', async () => {
    const tabId = openChat();
    const done = branch(tabId, { at: PROMPT, mode: 'before' }, 'rewind', 'prompt', null);
    answer(tabId, null);
    expect(await done).toBe('done');
    const opened = terminal().active[1] as string;
    expect(terminal().tabs[opened]?.resume).toBeUndefined();
    expect(takeHandover(opened)?.text).toBe('fix the login');
  });

  it('starts afresh in the managed worktree the session is in, and resumes a copy as it is', async () => {
    const tabId = openChat();
    patchChat(tabId, {
      worktree: {
        path: '/work/.claude/worktrees/fix-login',
        name: 'fix-login',
        branch: 'worktree-fix-login',
        isManaged: true,
        changes: 0,
        insertions: 0,
        deletions: 0,
        ahead: 0,
      },
    });
    const fresh = branch(tabId, { at: PROMPT, mode: 'before' }, 'fork', 'prompt', null);
    answer(tabId, null);
    expect(await fresh).toBe('done');
    expect(terminal().tabs[terminal().active[1] as string]?.worktree).toEqual({
      name: 'fix-login',
      base: 'fresh',
      setsBase: false,
      isExisting: true,
    });

    const copied = branch(tabId, { at: PROMPT, mode: 'before' }, 'fork', 'prompt', null);
    answer(tabId, COPY);
    expect(await copied).toBe('done');
    // `claude --resume` takes the copy back to its worktree by itself.
    expect(terminal().tabs[terminal().active[1] as string]).toMatchObject({ resume: COPY });
    expect(terminal().tabs[terminal().active[1] as string]).not.toHaveProperty('worktree');
  });

  it('leaves the box empty when forking from a reply, though the copy stops at the next prompt', async () => {
    const tabId = openChat();
    const done = branch(tabId, { at: PROMPT, mode: 'before' }, 'fork', 'reply', null);
    answer(tabId, COPY);
    expect(await done).toBe('done');
    expect(takeHandover(terminal().active[1] as string)).toBeNull();
  });

  it('changes nothing when the copy fails', async () => {
    const tabId = openChat();
    const order = [...(terminal().order[1] ?? [])];
    const done = branch(tabId, { at: PROMPT, mode: 'before' }, 'rewind', 'prompt', null);
    receiveHistory(tabId, { type: 'history_failed', requestId: lastCommand().requestId });
    expect(await done).toBe('failed');
    expect(terminal().order[1]).toEqual(order);
  });

  it('does nothing while a turn runs, or twice at once', async () => {
    const tabId = openChat();
    const first = branch(tabId, { at: PROMPT, mode: 'before' }, 'fork', 'prompt', null);
    expect(await branch(tabId, { at: PROMPT, mode: 'before' }, 'fork', 'prompt', null)).toBe(
      'busy',
    );
    answer(tabId, COPY);
    await first;
    setRunning(tabId, true);
    vi.mocked(send).mockClear();
    expect(await branch(tabId, { at: PROMPT, mode: 'before' }, 'fork', 'prompt', null)).toBe(
      'failed',
    );
    expect(send).not.toHaveBeenCalled();
  });

  it('does nothing while a prompt handed over waits for its turn', async () => {
    const tabId = openChat();
    patchChat(tabId, { awaitingTurn: true });
    expect(await branch(tabId, { at: PROMPT, mode: 'before' }, 'rewind', 'prompt', null)).toBe(
      'failed',
    );
    expect(send).not.toHaveBeenCalled();
  });
});

describe('pointAfter', () => {
  const user = (id: string, ref?: string): ChatItem => ({
    kind: 'user',
    id,
    text: id,
    images: [],
    ...(ref ? { ref } : {}),
  });
  const reply = (id: string): ChatItem => ({ kind: 'assistant', id, text: id });

  it('forks from a reply up to the next prompt', () => {
    expect(pointAfter([user('a', 'r1'), reply('b'), user('c', 'r2')], 'b')).toEqual({
      at: 'r2',
      mode: 'before',
    });
  });

  it('takes everything after the last reply', () => {
    expect(pointAfter([user('a', 'r1'), reply('b')], 'b')).toEqual({ at: null, mode: 'all' });
  });

  it('waits while the next prompt has no place in the file yet', () => {
    expect(pointAfter([reply('b'), user('c')], 'b')).toBeNull();
    expect(pointAfter([reply('b')], 'gone')).toBeNull();
  });
});

describe('joinDraft', () => {
  it('puts what was waiting in the box after the prompt, and nothing for nothing', () => {
    expect(joinDraft('prompt', 'draft')).toBe('prompt\n\ndraft');
    expect(joinDraft('prompt', '  ')).toBe('prompt');
    expect(joinDraft('', 'draft')).toBe('draft');
  });
});
