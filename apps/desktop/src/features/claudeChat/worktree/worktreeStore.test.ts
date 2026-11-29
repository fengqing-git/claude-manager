import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useChatStore } from '../chatStore';
import type { RepoInfo } from './worktreeModel';
import { useWorktreePrefs } from './worktreePrefs';
import {
  carryWorktreeStart,
  forgetBasePick,
  hasPickedBase,
  markBasePicked,
  NO_WORKTREES,
  useTabWorktree,
  useTabWorktrees,
  useWorktreeStore,
  useWorktreeUsers,
  worktreeUsers,
} from './worktreeStore';
import { REPO, ROOT, sessionWorktree, worktreePath } from './worktreeTestBridge';

const store = () => useWorktreeStore.getState();
const terminal = () => useTerminalStore.getState();
const chats = () => useChatStore.getState();

function openTab(options: Parameters<ReturnType<typeof terminal>['openTab']>[3] = {}): string {
  const id = terminal().openTab(1, 'claude', ROOT, { chat: true, ...options });
  terminal().updateTab(id, { phase: 'ready' });
  chats().begin(id);
  return id;
}

afterEach(() => {
  for (const id of Object.keys(store().tabs)) store().remove(id);
  for (const id of Object.keys(chats().chats)) chats().remove(id);
  terminal().closeAll();
  useWorktreePrefs.setState({ folders: {}, askedRoots: [] });
});

describe('a tab’s worktree state', () => {
  it('is nothing known and the switch off, for a tab nobody has started', () => {
    const { result } = renderHook(() => useTabWorktrees('tab-x'));
    expect(result.current).toBe(NO_WORKTREES);
    expect(NO_WORKTREES).toMatchObject({
      repo: null,
      repoState: 'idle',
      rows: [],
      listState: 'idle',
      hasDetail: false,
      isOn: false,
      name: '',
      base: 'fresh',
      segment: 'recent',
      nameFocus: 0,
      launchError: null,
      needsIgnore: false,
      removing: [],
    });
  });

  it('begins with the switch as it was last left for the folder', () => {
    store().begin('tab-a', ROOT);
    expect(store().tabs['tab-a']?.isOn).toBe(false);
    useWorktreePrefs.getState().rememberSwitch(ROOT, true);
    store().begin('tab-b', ROOT);
    store().begin('tab-c', '/work/other');
    expect(store().tabs['tab-b']?.isOn).toBe(true);
    expect(store().tabs['tab-c']?.isOn).toBe(false);
  });

  it('keeps what a tab already has when its session starts again', () => {
    store().begin('tab-a', ROOT, { isOn: true, name: 'fix-login' });
    store().begin('tab-a', ROOT);
    expect(store().tabs['tab-a']).toMatchObject({ isOn: true, name: 'fix-login' });
    store().begin('tab-a', ROOT, { segment: 'worktrees' });
    expect(store().tabs['tab-a']).toMatchObject({ name: 'fix-login', segment: 'worktrees' });
  });

  it('starts a tab it first hears of through a change with the folder’s switch', () => {
    useWorktreePrefs.getState().rememberSwitch(ROOT, true);
    const id = openTab();
    store().update(id, (worktrees) => ({ ...worktrees, name: 'x' }));
    expect(store().tabs[id]).toMatchObject({ isOn: true, name: 'x' });
  });

  it('is told by the hook as it changes', () => {
    const { result } = renderHook(() => useTabWorktrees('tab-a'));
    act(() => store().update('tab-a', (worktrees) => ({ ...worktrees, name: 'fix-login' })));
    expect(result.current.name).toBe('fix-login');
    act(() => store().remove('tab-a'));
    expect(result.current).toBe(NO_WORKTREES);
  });
});

describe('the ignore reminder', () => {
  const notIgnored = { ...REPO, isIgnored: false };
  const withRepo = (repo: RepoInfo = notIgnored, isOn = true) =>
    store().update('tab-a', (worktrees) => ({ ...worktrees, repo, repoState: 'ready', isOn }));

  it('applies with the switch on, in a repository that does not ignore its worktrees', () => {
    withRepo();
    expect(store().tabs['tab-a']?.needsIgnore).toBe(true);
  });

  it('does not apply with the switch off, when ignored, or when git could not say', () => {
    withRepo(notIgnored, false);
    expect(store().tabs['tab-a']?.needsIgnore).toBe(false);
    withRepo({ ...REPO, isIgnored: true });
    expect(store().tabs['tab-a']?.needsIgnore).toBe(false);
    withRepo({ ...REPO, isIgnored: null });
    expect(store().tabs['tab-a']?.needsIgnore).toBe(false);
    withRepo({ ...notIgnored, state: 'no_commits' });
    expect(store().tabs['tab-a']?.needsIgnore).toBe(false);
  });

  it('is not asked again for a repository once answered, in any tab', () => {
    withRepo();
    store().update('tab-b', (worktrees) => ({ ...worktrees, repo: notIgnored, isOn: true }));
    store().update('tab-c', (worktrees) => ({
      ...worktrees,
      repo: { ...notIgnored, root: '/work/other' },
      isOn: true,
    }));
    useWorktreePrefs.getState().rememberAsked(ROOT);
    store().refreshIgnore();
    expect(store().tabs['tab-a']?.needsIgnore).toBe(false);
    expect(store().tabs['tab-b']?.needsIgnore).toBe(false);
    expect(store().tabs['tab-c']?.needsIgnore).toBe(true);
  });
});

describe('a base the person picked', () => {
  it('is remembered for the tab, and goes along to the tab that takes its place', () => {
    store().begin('tab-a', ROOT, {
      isOn: true,
      name: 'fix',
      base: 'head',
      launchError: { reason: 'x' },
    });
    markBasePicked('tab-a');
    carryWorktreeStart('tab-a', 'tab-b', ROOT);
    expect(store().tabs['tab-b']).toMatchObject({
      isOn: true,
      name: 'fix',
      base: 'head',
      launchError: null,
    });
    expect(hasPickedBase('tab-b')).toBe(true);
    forgetBasePick('tab-a');
    forgetBasePick('tab-b');
    expect(hasPickedBase('tab-a')).toBe(false);
    carryWorktreeStart('tab-nowhere', 'tab-c', ROOT);
    expect(store().tabs['tab-c']).toBeUndefined();
  });
});

describe('useTabWorktree', () => {
  it('is nothing for a tab that is in no worktree', () => {
    const id = openTab();
    expect(renderHook(() => useTabWorktree(id)).result.current).toBeNull();
  });

  it('is the session’s worktree', () => {
    const id = openTab();
    const { result } = renderHook(() => useTabWorktree(id));
    act(() => chats().setWorktree(id, sessionWorktree('fix-login')));
    expect(result.current).toEqual({
      name: 'fix-login',
      branch: 'worktree-fix-login',
      path: worktreePath('fix-login'),
    });
    const before = result.current;
    act(() => chats().notify(id, 'turn_stopped', ''));
    expect(result.current).toBe(before);
  });

  it('is the name the tab was launched with, until the session has said where it is', () => {
    const launch = { name: 'typed', base: 'fresh', setsBase: false, isExisting: false } as const;
    const id = openTab({ worktree: launch });
    const { result } = renderHook(() => useTabWorktree(id));
    expect(result.current).toEqual({ name: 'typed', branch: null, path: null });
    act(() => {
      chats().setWorktree(id, sessionWorktree('typed'));
      chats().announceWorktree(id, {
        change: 'created',
        name: 'typed',
        branch: 'worktree-typed',
        base: 'fresh',
        defaultBranch: 'main',
      });
    });
    expect(result.current?.path).toBe(worktreePath('typed'));
    // Claude left the worktree: the name it started with no longer says where the session is.
    act(() => chats().setWorktree(id, null));
    expect(result.current).toBeNull();
  });

  it('is nothing for a launch that left the name to the CLI, until the session reports', () => {
    const id = openTab({
      worktree: { name: null, base: 'fresh', setsBase: false, isExisting: false },
    });
    expect(renderHook(() => useTabWorktree(id)).result.current).toBeNull();
  });
});

describe('who is in which worktree', () => {
  it('maps each worktree to a live tab whose session is in it, across accounts', () => {
    const one = openTab();
    const other = terminal().openTab(2, 'claude', ROOT, { chat: true });
    chats().begin(other);
    const idle = openTab();
    chats().setWorktree(one, sessionWorktree('fix-login'));
    chats().setWorktree(other, sessionWorktree('bench'));
    expect([...worktreeUsers()]).toEqual([
      [worktreePath('fix-login'), one],
      [worktreePath('bench'), other],
    ]);
    expect(worktreeUsers().has(idle)).toBe(false);
  });

  it('leaves out a tab whose session has ended, and one that is gone', () => {
    const ended = openTab();
    const closed = openTab();
    chats().setWorktree(ended, sessionWorktree('fix-login'));
    chats().setWorktree(closed, sessionWorktree('bench'));
    terminal().updateTab(ended, { phase: 'exited' });
    terminal().closeTab(closed);
    expect(worktreeUsers().size).toBe(0);
  });

  it('redraws only when the pairs change', () => {
    const id = openTab();
    const { result } = renderHook(() => useWorktreeUsers());
    const empty = result.current;
    act(() => chats().notify(id, 'turn_stopped', ''));
    expect(result.current).toBe(empty);
    act(() => chats().setWorktree(id, sessionWorktree('fix-login')));
    expect(result.current.get(worktreePath('fix-login'))).toBe(id);
    const paired = result.current;
    act(() => chats().setWorktree(id, sessionWorktree('fix-login', { changes: 9 })));
    expect(result.current).toBe(paired);
    act(() => terminal().updateTab(id, { phase: 'exited' }));
    expect(result.current.size).toBe(0);
  });
});
