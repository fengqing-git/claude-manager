import { afterEach, describe, expect, it, vi } from 'vitest';
import { forgetChat } from '../chatTabs';
import {
  openChatTab,
  type PlayedBridge,
  playBridge,
  settled,
} from '../worktree/worktreeTestBridge';
import { listFiles, sessionFolder } from './fileList';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  disposeTerminal: (id: string) => forgetChat(id),
  readTerminalTail: () => '',
  inputTerminal: () => {},
}));

let TAB = '';

async function open(cwd = '/work/app'): Promise<PlayedBridge> {
  TAB = openChatTab({}, cwd);
  const bridge = playBridge(TAB);
  await bridge.hello();
  return bridge;
}

afterEach(() => {
  vi.useRealTimers();
  forgetChat(TAB);
});

describe('listFiles', () => {
  it('asks the bridge for 24 in the session’s folder and keeps the first 12 a mention can carry', async () => {
    const bridge = await open();
    const listed = listFiles(TAB, 'src/au');
    const entries = [
      { path: 'C#/', isDir: true },
      { path: 'say"hi".txt', isDir: false },
      ...Array.from({ length: 20 }, (_, index) => ({ path: `src/f${index}.rs`, isDir: false })),
    ];
    const asked = await bridge.answer('list_files', { type: 'files', entries, isPartial: true });
    expect(asked).toMatchObject({ query: 'src/au', root: '/work/app', limit: 24 });
    const files = await listed;
    expect(files?.isPartial).toBe(true);
    expect(files?.entries).toHaveLength(12);
    expect(files?.entries[0]).toEqual({ path: 'src/f0.rs', isDir: false });
  });

  it('lists the folder the session last reported once it moved', async () => {
    const bridge = await open();
    bridge.event({ kind: 'cwd', cwd: '/work/app/.claude/worktrees/fix' });
    await settled();
    expect(sessionFolder(TAB)).toBe('/work/app/.claude/worktrees/fix');
    const listed = listFiles(TAB, '');
    const asked = await bridge.answer('list_files', { type: 'files', entries: [] });
    expect(asked.root).toBe('/work/app/.claude/worktrees/fix');
    expect(await listed).toEqual({ entries: [], isPartial: false });
  });

  it('leaves the root to the bridge when the tab’s folder has no Linux path', async () => {
    const bridge = await open('\\\\server\\share\\app');
    expect(sessionFolder(TAB)).toBeNull();
    void listFiles(TAB, 'a');
    await settled();
    expect(bridge.sent('list_files')[0]).not.toHaveProperty('root');
  });

  it('is null when the bridge could not list', async () => {
    const bridge = await open();
    const listed = listFiles(TAB, 'x');
    await bridge.answer('list_files', { type: 'files_failed' });
    expect(await listed).toBeNull();
  });

  it('is null when no answer comes in 5 s', async () => {
    vi.useFakeTimers();
    await open();
    const listed = listFiles(TAB, 'x');
    await vi.advanceTimersByTimeAsync(5000);
    expect(await listed).toBeNull();
  });

  it('is null at once for a tab with no bridge', async () => {
    expect(await listFiles('no-such-tab', 'x')).toBeNull();
  });
});
