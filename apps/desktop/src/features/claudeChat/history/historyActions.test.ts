import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { send } from '../chatRoute';
import { useChatStore } from '../chatStore';
import { addItems, patchChat, showChat } from '../chatTestKit';
import { readDraft, setDraftText, useDraftStore } from '../draft/draftStore';
import { whileUnderWay } from '../viewer/wordsUnderWay';
import { closePreview, continueSession, previewSession, tabHolding } from './historyActions';
import type { SessionSummary } from './historyProtocol';
import { forgetHistory, NO_HISTORY, useHistoryStore } from './historyStore';

vi.mock('../chatRoute', () => ({
  send: vi.fn(),
  ask: vi.fn(async () => null),
  detach: vi.fn(() => null),
}));
vi.mock('../chatActions', async (original) => ({
  ...(await original<typeof import('../chatActions')>()),
  showChatPane: vi.fn(),
}));
vi.mock('@/features/terminal/tabActions', () => ({
  closeTab: (id: string) => useTerminalStore.getState().closeTab(id),
}));

const ID = '11111111-2222-4333-8444-555555555555';
const SESSION: SessionSummary = { id: ID, title: 'Title', prompt: 'First', updatedAt: 1 };

const terminal = () => useTerminalStore.getState();
const history = (tabId: string) => useHistoryStore.getState().tabs[tabId] ?? NO_HISTORY;
const sent = () => vi.mocked(send).mock.calls.map(([, command]) => command);

function openChat(): string {
  const id = terminal().openTab(1, 'claude', '/work', { chat: true });
  terminal().updateTab(id, { phase: 'ready' });
  showChat(id, { sessionId: null });
  return id;
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.mocked(send).mockClear();
});

afterEach(() => {
  for (const id of Object.keys(terminal().tabs)) {
    forgetHistory(id);
    useChatStore.getState().remove(id);
  }
  terminal().closeAll();
  useDraftStore.setState({ drafts: {} });
  vi.useRealTimers();
});

describe('previewSession', () => {
  it('only reads: nothing is sent that would start or wake Claude', () => {
    const tab = openChat();
    previewSession(tab, SESSION);
    expect(sent()).toEqual([{ type: 'read_session', requestId: expect.any(String), id: ID }]);
    expect(history(tab).preview).toMatchObject({ session: SESSION, state: 'loading' });
    expect(Object.keys(terminal().tabs)).toEqual([tab]);
  });

  it('goes back to the conversation for the session this tab already holds', () => {
    const tab = openChat();
    patchChat(tab, { sessionId: ID });
    previewSession(tab, { ...SESSION, id: 'other' });
    previewSession(tab, SESSION);
    expect(history(tab).preview).toBeNull();
  });
});

describe('tabHolding', () => {
  it('finds a session by what the tab reports, or what it was opened to resume', () => {
    const live = openChat();
    patchChat(live, { sessionId: ID });
    expect(tabHolding(live, ID)).toBe(live);
    const other = 'aaaaaaaa-2222-4333-8444-555555555555';
    const resumed = terminal().openTab(1, 'claude', '/work', { chat: true, resume: other });
    expect(tabHolding(live, other)).toBe(resumed);
    expect(tabHolding(live, 'nobody')).toBeNull();
  });

  it('does not count a fork as holding the session it came from', () => {
    const here = openChat();
    const fork = terminal().openTab(1, 'claude', '/work', { chat: true, resume: ID, fork: true });
    expect(tabHolding(here, ID)).toBeNull();
    // Once its own `claude` says which session it is, that one is held.
    const forked = 'cccccccc-2222-4333-8444-555555555555';
    showChat(fork, { cli: '2.1.318', model: null, effort: null, sessionId: forked });
    expect(tabHolding(here, forked)).toBe(fork);
  });

  it('skips tabs that have ended, and other accounts', () => {
    const ended = openChat();
    patchChat(ended, { sessionId: ID });
    terminal().updateTab(ended, { phase: 'exited' });
    const here = openChat();
    expect(tabHolding(here, ID)).toBeNull();
    const elsewhere = terminal().openTab(2, 'claude', '/work', { chat: true, resume: ID });
    expect(elsewhere).toBeTruthy();
    expect(tabHolding(here, ID)).toBeNull();
  });
});

describe('continueSession', () => {
  it('replaces a tab where nothing has been said', () => {
    const tab = openChat();
    patchChat(tab, { sessionId: null });
    previewSession(tab, SESSION);
    continueSession(tab, SESSION);
    const tabs = Object.values(terminal().tabs);
    expect(tabs).toHaveLength(1);
    expect(tabs[0]).toMatchObject({ resume: ID, chat: true, cwd: '/work', slot: 1 });
    expect(terminal().active[1]).toBe(tabs[0]?.id);
  });

  it('leaves a tab that has a conversation, or a draft, in place', () => {
    const talking = openChat();
    addItems(talking, { kind: 'user', id: 'user-1', text: 'hello', images: [] });
    continueSession(talking, SESSION);
    expect(terminal().tabs[talking]).toBeDefined();

    const drafting = openChat();
    setDraftText(drafting, 'half a thought');
    continueSession(drafting, { ...SESSION, id: 'bbbbbbbb-2222-4333-8444-555555555555' });
    expect(terminal().tabs[drafting]).toBeDefined();
    expect(Object.keys(terminal().tabs)).toHaveLength(4);
  });

  it('leaves a tab whose first message has yet to reach Claude in place, message and all', async () => {
    const waiting = openChat();
    const message = { id: 'q1', text: 'fix the login', images: [], state: 'waiting' as const };
    patchChat(waiting, { waiting: [message] });
    continueSession(waiting, SESSION);
    expect(terminal().tabs[waiting]).toBeDefined();

    const going = openChat();
    patchChat(going, { awaitingTurn: true });
    continueSession(going, { ...SESSION, id: 'bbbbbbbb-2222-4333-8444-555555555555' });
    expect(terminal().tabs[going]).toBeDefined();

    // Out of the box, and the daemon has not said yet that it has it.
    const leaving = openChat();
    let answer = () => {};
    const sending = whileUnderWay(leaving, new Promise<void>((resolve) => (answer = resolve)));
    continueSession(leaving, { ...SESSION, id: 'cccccccc-2222-4333-8444-555555555555' });
    expect(terminal().tabs[leaving]).toBeDefined();
    answer();
    await sending;
    continueSession(leaving, { ...SESSION, id: 'dddddddd-2222-4333-8444-555555555555' });
    expect(terminal().tabs[leaving]).toBeUndefined();
  });

  it('goes to the tab that has it rather than opening a second', () => {
    const holder = terminal().openTab(1, 'claude', '/work', { chat: true, resume: ID });
    terminal().updateTab(holder, { phase: 'ready' });
    const tab = openChat();
    previewSession(tab, SESSION);
    continueSession(tab, SESSION);
    expect(terminal().active[1]).toBe(holder);
    expect(Object.keys(terminal().tabs)).toHaveLength(2);
    expect(history(tab).preview).toBeNull();
  });

  it('takes the session up where a tab of it ended, its box and all, rather than opening a second', () => {
    const before = terminal().openTab(1, 'claude', '/work', { chat: true });
    const ended = terminal().openTab(1, 'claude', '/work', { chat: true, resume: ID });
    terminal().updateTab(ended, { phase: 'exited' });
    setDraftText(ended, 'Left unsent when it ended');
    const tab = openChat();
    previewSession(tab, SESSION);
    continueSession(tab, SESSION);
    const order = terminal().order[1] ?? [];
    expect(order).toHaveLength(3);
    expect(order[0]).toBe(before);
    expect(order[2]).toBe(tab);
    expect(terminal().tabs[ended]).toBeUndefined();
    const taken = order[1] ?? '';
    expect(terminal().tabs[taken]).toMatchObject({ resume: ID, chat: true, phase: 'connecting' });
    expect(readDraft(taken).text).toBe('Left unsent when it ended');
    expect(terminal().active[1]).toBe(taken);
    expect(history(tab).preview).toBeNull();
  });

  it('takes it up in the ended tab used last when several held it', () => {
    const first = terminal().openTab(1, 'claude', '/work', { chat: true, resume: ID });
    const second = terminal().openTab(1, 'claude', '/work', { chat: true, resume: ID });
    for (const id of [first, second]) terminal().updateTab(id, { phase: 'failed' });
    const tab = openChat();
    vi.advanceTimersByTime(1000);
    terminal().activateTab(1, first);
    vi.advanceTimersByTime(1000);
    terminal().activateTab(1, tab);
    continueSession(tab, SESSION);
    expect(terminal().tabs[first]).toBeUndefined();
    expect(terminal().tabs[second]).toBeDefined();
    expect(Object.keys(terminal().tabs)).toHaveLength(3);
  });

  it('still opens a new tab when the tabs that ended held other sessions, or for a fork', () => {
    const ended = terminal().openTab(1, 'claude', '/work', {
      chat: true,
      resume: 'dddddddd-2222-4333-8444-555555555555',
    });
    terminal().updateTab(ended, { phase: 'exited' });
    const tab = openChat();
    addItems(tab, { kind: 'user', id: 'user-1', text: 'hello', images: [] });
    continueSession(tab, SESSION);
    expect(Object.keys(terminal().tabs)).toHaveLength(3);
    expect(terminal().tabs[ended]).toBeDefined();

    terminal().updateTab(terminal().active[1] ?? '', { phase: 'exited' });
    continueSession(tab, SESSION, { fork: true });
    expect(Object.keys(terminal().tabs)).toHaveLength(4);
  });

  it('forks into a new tab even when another tab holds the session', () => {
    const holder = terminal().openTab(1, 'claude', '/work', { chat: true, resume: ID });
    terminal().updateTab(holder, { phase: 'ready' });
    const tab = openChat();
    addItems(tab, { kind: 'user', id: 'user-1', text: 'hello', images: [] });
    continueSession(tab, SESSION, { fork: true });
    const opened = Object.values(terminal().tabs).find(
      (candidate) => candidate.id !== holder && candidate.id !== tab,
    );
    expect(opened).toMatchObject({ resume: ID, fork: true, chat: true, slot: 1 });
    expect(terminal().active[1]).toBe(opened?.id);
  });

  it('starts what the person took over saying so, in a new tab or an ended one', () => {
    const tab = openChat();
    addItems(tab, { kind: 'user', id: 'user-1', text: 'hello', images: [] });
    const started = () => terminal().tabs[terminal().active[1] ?? ''];
    continueSession(tab, SESSION, { takesOver: true });
    expect(started()).toMatchObject({ resume: ID, takesOver: true });

    terminal().updateTab(started()?.id ?? '', { phase: 'exited' });
    continueSession(tab, SESSION, { takesOver: true });
    expect(started()).toMatchObject({ resume: ID, takesOver: true, phase: 'connecting' });

    // Once only: the next one is asked about again.
    terminal().updateTab(started()?.id ?? '', { phase: 'exited' });
    continueSession(tab, SESSION);
    expect(started()).toMatchObject({ resume: ID, phase: 'connecting' });
    expect(started()).not.toHaveProperty('takesOver');
  });

  it('closes the preview it came from', () => {
    const tab = openChat();
    addItems(tab, { kind: 'user', id: 'user-1', text: 'hello', images: [] });
    previewSession(tab, SESSION);
    continueSession(tab, SESSION);
    expect(history(tab)).toMatchObject({ preview: null });
    closePreview(tab);
  });
});
