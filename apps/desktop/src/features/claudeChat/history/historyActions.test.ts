import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { send } from '../bridgeSession';
import { useChatStore } from '../chatStore';
import { closePreview, continueSession, previewSession, tabHolding } from './historyActions';
import type { SessionSummary } from './historyProtocol';
import { forgetHistory, NO_HISTORY, useHistoryStore } from './historyStore';

vi.mock('../bridgeSession', () => ({ send: vi.fn(), showChatPane: vi.fn() }));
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
  useChatStore.getState().begin(id);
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
    useChatStore.getState().activate(tab, '2.1.325', null, null, ID);
    previewSession(tab, { ...SESSION, id: 'other' });
    previewSession(tab, SESSION);
    expect(history(tab).preview).toBeNull();
  });
});

describe('tabHolding', () => {
  it('finds a session by what the tab reports, or what it was opened to resume', () => {
    const live = openChat();
    useChatStore.getState().activate(live, '2.1.325', null, null, ID);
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
    useChatStore.getState().begin(fork);
    useChatStore.getState().activate(fork, '2.1.318', null, null, forked);
    expect(tabHolding(here, forked)).toBe(fork);
  });

  it('skips tabs that have ended, and other accounts', () => {
    const ended = openChat();
    useChatStore.getState().activate(ended, '2.1.325', null, null, ID);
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
    useChatStore.getState().activate(tab, '2.1.325', null, null, null);
    previewSession(tab, SESSION);
    continueSession(tab, SESSION);
    const tabs = Object.values(terminal().tabs);
    expect(tabs).toHaveLength(1);
    expect(tabs[0]).toMatchObject({ resume: ID, chat: true, cwd: '/work', slot: 1 });
    expect(terminal().active[1]).toBe(tabs[0]?.id);
  });

  it('leaves a tab that has a conversation, or a draft, in place', () => {
    const talking = openChat();
    useChatStore.getState().addPrompt(talking, 'hello');
    continueSession(talking, SESSION);
    expect(terminal().tabs[talking]).toBeDefined();

    const drafting = openChat();
    useChatStore.getState().setHasDraft(drafting, true);
    continueSession(drafting, { ...SESSION, id: 'bbbbbbbb-2222-4333-8444-555555555555' });
    expect(terminal().tabs[drafting]).toBeDefined();
    expect(Object.keys(terminal().tabs)).toHaveLength(4);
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

  it('forks into a new tab even when another tab holds the session', () => {
    const holder = terminal().openTab(1, 'claude', '/work', { chat: true, resume: ID });
    terminal().updateTab(holder, { phase: 'ready' });
    const tab = openChat();
    useChatStore.getState().addPrompt(tab, 'hello');
    continueSession(tab, SESSION, { fork: true });
    const opened = Object.values(terminal().tabs).find(
      (candidate) => candidate.id !== holder && candidate.id !== tab,
    );
    expect(opened).toMatchObject({ resume: ID, fork: true, chat: true, slot: 1 });
    expect(terminal().active[1]).toBe(opened?.id);
  });

  it('closes the preview it came from', () => {
    const tab = openChat();
    useChatStore.getState().addPrompt(tab, 'hello');
    previewSession(tab, SESSION);
    continueSession(tab, SESSION);
    expect(history(tab)).toMatchObject({ preview: null });
    closePreview(tab);
  });
});
