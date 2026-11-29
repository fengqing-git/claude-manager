import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { QueuedPrompt } from './chatModel';
import { useChatStore, useOrgStatusForSlot } from './chatStore';
import { readDraft, setDraftText, useDraftStore } from './draft/draftStore';
import { EMPTY_ORG_STATUS } from './org/orgStatus';
import type { BridgeMessage, ChatEvent } from './protocol';

const READY: BridgeMessage = {
  type: 'ready',
  pluginDir: '/p',
  rendezvous: '/r.json',
  cli: '2.1.325',
  marketplace: 'installed',
};
const HELLO: BridgeMessage = {
  type: 'hello',
  protocol: 2,
  cli: '2.1.325',
  model: null,
  effort: null,
  session: null,
  plugin: '0.1.3',
  tier: 'user',
  managed: true,
  baseRef: null,
};
const event = (value: ChatEvent): BridgeMessage => ({ type: 'event', event: value });
const WAITING = event({ kind: 'attention', reason: 'question', message: 'Which?', skipped: true });

const released = vi.hoisted(() => [] as string[]);
vi.mock('./kit/imageBlobs', () => ({ releaseImage: (url: string) => released.push(url) }));

const store = () => useChatStore.getState();
const chat = (tabId: string) => store().chats[tabId];

/** A chat tab of the account in `slot`, as the workspace opens one. */
function openTab(slot: number): string {
  const tabId = useTerminalStore.getState().openTab(slot, 'claude', '/work', { chat: true });
  store().begin(tabId);
  return tabId;
}

afterEach(() => {
  useTerminalStore.getState().closeAll();
  useChatStore.setState({ chats: {}, orgBySlot: {} });
});

describe('what each account’s tabs last learned of its organization', () => {
  it('follows a tab as it hears from the bridge, the plugin, and of a skipped prompt', () => {
    const tab = openTab(3);
    expect(store().orgBySlot).toEqual({});

    store().receive(tab, READY);
    expect(store().orgBySlot).toEqual({
      3: { ...EMPTY_ORG_STATUS, marketplace: 'installed', usesPluginDir: true },
    });

    store().receive(tab, HELLO);
    expect(store().orgBySlot[3]).toMatchObject({
      pluginVersion: '0.1.3',
      tier: 'user',
      isManaged: true,
      marketplace: 'installed',
    });

    store().receive(tab, WAITING);
    expect(store().orgBySlot[3]).toMatchObject({ tier: 'user', hasSkippedPrompt: true });
    expect(store().orgBySlot[3]).toBe(chat(tab)?.org);
  });

  it('keeps each account’s to itself', () => {
    const first = openTab(1);
    const second = openTab(2);
    store().receive(first, READY);
    store().receive(second, { ...READY, pluginDir: null, marketplace: 'current' });
    expect(store().orgBySlot[1]).toMatchObject({ marketplace: 'installed', usesPluginDir: true });
    expect(store().orgBySlot[2]).toMatchObject({ marketplace: 'current', usesPluginDir: false });
  });

  it('takes the word of whichever of an account’s tabs spoke last', () => {
    const older = openTab(1);
    const newer = openTab(1);
    store().receive(older, READY);
    store().receive(older, HELLO);
    store().receive(newer, { ...READY, marketplace: 'current' });
    expect(store().orgBySlot[1]).toBe(chat(newer)?.org);
    store().receive(older, WAITING);
    expect(store().orgBySlot[1]).toBe(chat(older)?.org);
  });

  it('holds on to it when a tab starts over, and when it closes', () => {
    const tab = openTab(4);
    store().receive(tab, READY);
    store().receive(tab, HELLO);
    const known = store().orgBySlot[4];

    store().begin(tab);
    expect(chat(tab)?.org).toBe(EMPTY_ORG_STATUS);
    expect(store().orgBySlot[4]).toBe(known);

    store().remove(tab);
    useTerminalStore.getState().closeTab(tab);
    expect(store().orgBySlot[4]).toBe(known);
  });

  it('is left alone by what says nothing new of the organization', () => {
    const tab = openTab(5);
    store().receive(tab, READY);
    const known = store().orgBySlot[5];
    store().receive(tab, event({ kind: 'text', turn: 't', block: '0.0', text: 'hi' }));
    store().receive(tab, event({ kind: 'attention', reason: 'plan', message: '', skipped: false }));
    store().showPane(tab, 'terminal');
    expect(store().orgBySlot[5]).toBe(known);
  });

  it('files nothing for a tab that belongs to no account', () => {
    store().begin('stray');
    store().receive('stray', READY);
    expect(chat('stray')?.org.marketplace).toBe('installed');
    expect(store().orgBySlot).toEqual({});
  });
});

describe('useOrgStatusForSlot', () => {
  it('is null until a tab of the account has reported, then follows it', () => {
    const tab = openTab(6);
    const { result } = renderHook(() => useOrgStatusForSlot('6'));
    expect(result.current).toBeNull();
    act(() => store().receive(tab, READY));
    expect(result.current).toMatchObject({ marketplace: 'installed', tier: null });
    act(() => store().receive(tab, HELLO));
    expect(result.current).toBe(chat(tab)?.org);
  });

  it('takes the slot as the account has it, a number, or as text', () => {
    const tab = openTab(7);
    store().receive(tab, READY);
    expect(renderHook(() => useOrgStatusForSlot(7)).result.current).toBe(chat(tab)?.org);
    expect(renderHook(() => useOrgStatusForSlot('7')).result.current).toBe(chat(tab)?.org);
    expect(renderHook(() => useOrgStatusForSlot(8)).result.current).toBeNull();
  });
});

describe('what waits in the terminal', () => {
  function waitingTab(): string {
    const tab = openTab(1);
    store().activate(tab, '2.1.325', null, null);
    store().receive(tab, WAITING);
    expect(chat(tab)?.attention).toEqual({ reason: 'question', message: 'Which?' });
    return tab;
  }

  it('is taken as seen once the terminal is shown, and stays while the chat is', () => {
    const tab = waitingTab();
    store().showPane(tab, 'chat');
    expect(chat(tab)).toMatchObject({ pane: 'chat', attention: { reason: 'question' } });
    store().showPane(tab, 'terminal');
    expect(chat(tab)).toMatchObject({ pane: 'terminal', attention: null });
  });

  it('can be cleared outright, which leaves the rest of the chat as it was', () => {
    const tab = waitingTab();
    const before = chat(tab);
    store().clearAttention(tab);
    expect(chat(tab)).toEqual({ ...before, attention: null });
    const cleared = chat(tab);
    store().clearAttention(tab);
    expect(chat(tab)).toBe(cleared);
  });

  it('is gone with the session', () => {
    const tab = waitingTab();
    store().fallBack(tab, 'bridge_ended');
    expect(chat(tab)).toMatchObject({ phase: 'unavailable', attention: null });
    expect(chat(tab)?.org.hasSkippedPrompt).toBe(true);
  });
});

describe('the session’s worktree', () => {
  const WORKTREE = {
    path: '/repo/.claude/worktrees/fix-login',
    name: 'fix-login',
    branch: 'worktree-fix-login',
    isManaged: true,
    changes: 0,
    insertions: 0,
    deletions: 0,
    ahead: 0,
  };
  const ROW = {
    change: 'created',
    name: 'fix-login',
    branch: 'worktree-fix-login',
    base: 'fresh',
    defaultBranch: 'main',
  } as const;

  it('is set and cleared, and the chat is left untouched when nothing changes', () => {
    const tab = openTab(1);
    store().setWorktree(tab, WORKTREE);
    expect(chat(tab)?.worktree).toBe(WORKTREE);
    const before = chat(tab);
    store().setWorktree(tab, WORKTREE);
    expect(chat(tab)).toBe(before);
    store().setWorktree(tab, null);
    expect(chat(tab)?.worktree).toBeNull();
  });

  it('gets its first row once', () => {
    const tab = openTab(1);
    store().announceWorktree(tab, ROW);
    store().announceWorktree(tab, { ...ROW, change: 'opened' });
    expect(chat(tab)?.items).toEqual([{ kind: 'worktree', id: 'worktree-start', ...ROW }]);
    expect(chat(tab)?.hasAnnouncedWorktree).toBe(true);
  });

  it('starts over with the tab’s next session', () => {
    const tab = openTab(1);
    store().setWorktree(tab, WORKTREE);
    store().announceWorktree(tab, ROW);
    store().begin(tab);
    expect(chat(tab)).toMatchObject({ worktree: null, hasAnnouncedWorktree: false, items: [] });
  });

  it('labels the subagent the bridge named a branch for, and nobody else', () => {
    const tab = openTab(1);
    store().receive(
      tab,
      event({ kind: 'tool_start', id: 'call', tool: 'Agent', input: {}, agent: null }),
    );
    store().receive(
      tab,
      event({
        kind: 'agent_start',
        tool: 'call',
        agent: 'a1',
        description: '',
        type: '',
        isBackground: false,
      }),
    );
    const before = chat(tab);
    store().setTaskBranch(tab, 'someone-else', 'worktree-x');
    expect(chat(tab)).toBe(before);
    store().setTaskBranch(tab, 'a1', 'worktree-x');
    expect(chat(tab)?.tasks[0]?.branch).toBe('worktree-x');
  });

  it('is nobody’s once the tab is gone', () => {
    store().setWorktree('tab-nowhere', WORKTREE);
    store().announceWorktree('tab-nowhere', ROW);
    store().setTaskBranch('tab-nowhere', 'a1', 'x');
    expect(chat('tab-nowhere')).toBeUndefined();
  });
});

describe('the waiting list in the store', () => {
  const photo = (id: string) => ({
    id,
    ext: 'png',
    preview: `blob:${id}`,
    file: new Blob([id], { type: 'image/png' }),
  });
  const entry = (id: string, text: string, images = [photo(id)]): QueuedPrompt => ({
    id,
    text,
    images,
    state: 'waiting',
  });

  afterEach(() => {
    released.length = 0;
    useDraftStore.setState({ drafts: {} });
  });

  it('goes back to the box when the chat falls back or starts again', () => {
    const tab = openTab(1);
    store().updateWaiting(tab, () => [entry('a', 'one')]);
    setDraftText(tab, 'typed');
    store().fallBack(tab, 'bridge_ended');
    expect(chat(tab)?.waiting).toEqual([]);
    expect(readDraft(tab)).toMatchObject({ text: 'one\n\ntyped' });
    expect(readDraft(tab).images.map((image) => image.id)).toEqual(['a']);

    store().begin(tab);
    store().updateWaiting(tab, () => [entry('b', 'two', [])]);
    store().begin(tab, 'acceptEdits');
    expect(chat(tab)).toMatchObject({ waiting: [], mode: 'acceptEdits', modeBeforePlan: null });
    expect(readDraft(tab).text).toBe('two\n\none\n\ntyped');
    expect(released).toEqual([]);
  });

  it('releases what was waiting when the tab goes', () => {
    const tab = openTab(1);
    store().updateWaiting(tab, () => [entry('a', 'one'), entry('b', 'two')]);
    store().remove(tab);
    expect(released).toEqual(['blob:a', 'blob:b']);
  });

  it('keeps the plan’s mode on its request, and the rewind still to finish', () => {
    const tab = openTab(1);
    store().receive(tab, {
      type: 'permission',
      id: '7',
      kind: 'plan',
      tool: 'ExitPlanMode',
      input: {},
      canRemember: false,
    });
    store().setPlanMode(tab, 'request-7', 'auto');
    expect(chat(tab)?.items[0]).toMatchObject({ planMode: 'auto' });
    const point = { promptId: 'user-1', ref: 'r', text: 'x' };
    store().setPendingRewind(tab, point);
    expect(chat(tab)?.pendingRewind).toBe(point);
    store().setAwaitingTurn(tab, true);
    expect(chat(tab)?.awaitingTurn).toBe(true);
  });

  it('hands a batch over busy and marked as the list’s, and forgets that when it is free again', () => {
    const tab = openTab(1);
    store().handOverQueued(tab);
    expect(chat(tab)).toMatchObject({ awaitingTurn: true, isQueuedHandover: true });
    // The Enter after the words notes the hand-over again; the mark stays.
    store().setAwaitingTurn(tab, true);
    expect(chat(tab)?.isQueuedHandover).toBe(true);
    store().setAwaitingTurn(tab, false);
    expect(chat(tab)).toMatchObject({ awaitingTurn: false, isQueuedHandover: false });
    const free = chat(tab);
    store().setAwaitingTurn(tab, false);
    expect(chat(tab)).toBe(free);
  });
});
