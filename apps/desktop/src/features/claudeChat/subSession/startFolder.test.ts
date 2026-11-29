import { afterEach, describe, expect, it } from 'vitest';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import { useChatStore } from '../chatStore';
import { setAccountFolders } from './accountFolders';
import { folderFor } from './startFolder';
import type { StartRequest } from './subSessionModel';

const SLOT = 3;
const REQUEST: StartRequest = {
  title: 'Docs',
  prompt: 'Write the docs.',
  context: '',
  worktree: false,
  folder: null,
  isAsked: false,
};

function parentIn(cwd: string, sessionCwd?: string): TerminalTab {
  const store = useTerminalStore.getState();
  const id = store.openTab(SLOT, 'claude', cwd, { chat: true });
  if (sessionCwd) {
    useChatStore.getState().begin(id);
    useChatStore.getState().receive(id, { type: 'event', event: { kind: 'cwd', cwd: sessionCwd } });
  }
  const tab = useTerminalStore.getState().tabs[id];
  if (!tab) throw new Error('no tab');
  return tab;
}

afterEach(() => {
  for (const id of Object.keys(useTerminalStore.getState().tabs)) {
    useChatStore.getState().remove(id);
  }
  useTerminalStore.getState().closeAll();
  setAccountFolders(SLOT, null);
});

describe('where a sub-session works', () => {
  it('is where the parent works now, such as a worktree it moved into', () => {
    expect(folderFor(parentIn('/Users/me/app'), REQUEST)).toBe('/Users/me/app');
    const moved = parentIn('/Users/me/app', '/Users/me/app/.claude/worktrees/fix/');
    expect(folderFor(moved, REQUEST)).toBe('/Users/me/app/.claude/worktrees/fix');
    const windows = parentIn(
      'C:\\Users\\me\\app',
      '/mnt/cm-host/c/Users/me/app/.claude/worktrees/x',
    );
    expect(folderFor(windows, REQUEST)).toBe('C:\\Users\\me\\app\\.claude\\worktrees\\x');
  });

  it('is refused when the parent reports a folder it may not start one in', () => {
    expect(folderFor(parentIn('/Users/me/app', '/etc'), REQUEST)).toBeNull();
  });

  it('may be a folder shared with the account, and no other', () => {
    setAccountFolders(SLOT, ['/Users/me/shared']);
    const parent = parentIn('/Users/me/app');
    expect(folderFor(parent, { ...REQUEST, folder: '/Users/me/shared/lib' })).toBe(
      '/Users/me/shared/lib',
    );
    expect(folderFor(parent, { ...REQUEST, folder: '/Users/me/other' })).toBeNull();
  });

  it('never climbs out of a Windows folder through a Linux name with backslashes', () => {
    setAccountFolders(SLOT, ['C:\\Users\\me\\shared']);
    const parent = parentIn('C:\\Users\\me\\app');
    for (const folder of [
      '/mnt/cm-host/c/Users/me/app/..\\..\\..\\Windows',
      '/mnt/cm-host/c/Users/me/shared/..\\..\\me\\.ssh',
      '/mnt/cm-host/c/Users/me/app\\..\\other',
    ]) {
      expect(folderFor(parent, { ...REQUEST, folder })).toBeNull();
    }
    expect(folderFor(parent, { ...REQUEST, folder: '/mnt/cm-host/c/Users/me/app/src\\lib' })).toBe(
      'C:\\Users\\me\\app\\src\\lib',
    );
  });
});
