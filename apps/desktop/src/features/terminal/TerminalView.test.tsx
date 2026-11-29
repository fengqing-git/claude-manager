import { act, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { startChatBridge } from '@/features/claudeChat/bridgeSession';
import type { WorktreeLaunch } from '@/features/claudeChat/worktree/worktreeModel';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { TerminalView } from './TerminalView';
import { connectTerminal, mountTerminal } from './terminalRegistry';
import { useTerminalStore } from './terminalStore';

vi.mock('./terminalRegistry', () => ({
  mountTerminal: vi.fn(),
  unmountTerminal: vi.fn(),
  configureTerminal: vi.fn(),
  connectTerminal: vi.fn(),
  fitTerminal: vi.fn(),
  focusTerminal: vi.fn(),
  disposeTerminal: vi.fn(),
  readTerminalTail: vi.fn(() => ''),
  inputTerminal: vi.fn(),
}));
vi.mock('@/features/claudeChat/bridgeSession', async (original) => ({
  ...(await original<typeof import('@/features/claudeChat/bridgeSession')>()),
  startChatBridge: vi.fn(async () => ['--settings', '{}', '--worktree']),
}));

const FOLDER = '/Users/me/Developer/app';
const view = sampleInstance('work');

/** The tab as the tab strip draws it: from the store, so what changes there reaches the view. */
function Live({ id }: { id: string }) {
  const tab = useTerminalStore((state) => state.tabs[id]);
  return tab ? <TerminalView tab={tab} view={view} /> : null;
}

function open(worktree?: WorktreeLaunch) {
  const id = useTerminalStore.getState().openTab(1, 'claude', FOLDER, {
    chat: true,
    ...(worktree ? { worktree } : {}),
  });
  return { id, ...renderWithProviders(<Live id={id} />) };
}

afterEach(() => {
  useTerminalStore.getState().closeAll();
  vi.mocked(startChatBridge).mockClear();
  vi.mocked(connectTerminal).mockClear();
  vi.mocked(mountTerminal).mockClear();
});

describe('a new Claude tab', () => {
  it('starts its `claude` in the worktree it was opened for', async () => {
    const worktree: WorktreeLaunch = {
      name: null,
      base: 'head',
      setsBase: true,
      isExisting: false,
    };
    const { id } = open(worktree);
    await waitFor(() => expect(startChatBridge).toHaveBeenCalledTimes(1));
    expect(startChatBridge).toHaveBeenCalledWith(
      id,
      expect.objectContaining({ instance: view.instance.id }),
      FOLDER,
      undefined,
      undefined,
      worktree,
      undefined,
      useTerminalStore.getState().tabs[id]?.newSession,
    );
    await waitFor(() =>
      expect(connectTerminal).toHaveBeenCalledExactlyOnceWith(id, expect.anything(), {
        kind: 'claude',
        cwd: FOLDER,
        args: ['--settings', '{}', '--worktree'],
      }),
    );
  });

  it('does not start over when the name Claude Code picked is filled in', async () => {
    const { id } = open({ name: null, base: 'fresh', setsBase: false, isExisting: false });
    await waitFor(() => expect(connectTerminal).toHaveBeenCalledTimes(1));
    expect(mountTerminal).toHaveBeenCalledTimes(1);

    act(() => useTerminalStore.getState().nameWorktree(id, 'bright-running-fox'));
    expect(useTerminalStore.getState().tabs[id]?.worktree?.name).toBe('bright-running-fox');
    expect(mountTerminal).toHaveBeenCalledTimes(1);
    expect(startChatBridge).toHaveBeenCalledTimes(1);
  });

  it('starts in its folder when no worktree was asked for', async () => {
    const { id } = open();
    await waitFor(() => expect(startChatBridge).toHaveBeenCalledTimes(1));
    expect(startChatBridge).toHaveBeenCalledWith(
      id,
      expect.anything(),
      FOLDER,
      undefined,
      undefined,
      undefined,
      undefined,
      expect.stringMatching(/^[0-9a-f-]{36}$/),
    );
  });
});
