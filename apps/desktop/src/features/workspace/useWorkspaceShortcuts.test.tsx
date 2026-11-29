import { act, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { SHORTCUTS, triggerShortcut } from '@/app/shortcuts';
import { useAccountActions } from '@/features/accounts/useAccountActions';
import { requestCloseTab } from '@/features/claudeChat/worktree/worktreeClose';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { InstanceView } from '@/ipc/types';
import { pretendPlatform, sampleInstance } from '@/test/fixtures';
import { pressChord } from '@/test/keys';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useOpenTab } from './useOpenTab';
import { useWorkspaceShortcuts } from './useWorkspaceShortcuts';

vi.mock('@/features/claudeChat/worktree/worktreeClose', async (original) => ({
  ...(await original<typeof import('@/features/claudeChat/worktree/worktreeClose')>()),
  requestCloseTab: vi.fn(),
}));

function Workspace({ view }: { view: InstanceView }) {
  const actions = useAccountActions(view);
  const tabs = useOpenTab(view);
  useWorkspaceShortcuts({ view, actions, tabs, openFind: () => {} });
  return null;
}

const press = (chord: string) =>
  act(() => {
    window.dispatchEvent(new KeyboardEvent('keydown', { cancelable: true, ...pressChord(chord) }));
  });

afterEach(() => {
  useTerminalStore.getState().closeAll();
  vi.mocked(requestCloseTab).mockClear();
});

describe('⌘W', () => {
  it('asks to close the tab on screen, so a worktree that holds work can speak up', async () => {
    pretendPlatform('mac');
    const store = useTerminalStore.getState();
    const first = store.openTab(1, 'claude', '/Users/me/Developer/app', { chat: true });
    const second = store.openTab(1, 'shell', '/Users/me/Developer/app');
    renderWithProviders(<Workspace view={sampleInstance('work')} />);
    // The page's keys are bound once it has drawn.
    await waitFor(() => expect(triggerShortcut(SHORTCUTS.closeTab)).toBe(true));
    expect(requestCloseTab).toHaveBeenLastCalledWith(second);
    vi.mocked(requestCloseTab).mockClear();

    act(() => useTerminalStore.getState().activateTab(1, first));
    await press('⌘W');
    expect(requestCloseTab).toHaveBeenCalledExactlyOnceWith(first);
    // Whether it closes is the queue's to say: the tab is still there.
    expect(useTerminalStore.getState().tabs[first]).toBeDefined();
  });

  it('does nothing when the account has no tab', async () => {
    pretendPlatform('mac');
    renderWithProviders(<Workspace view={sampleInstance('work')} />);
    await waitFor(() => expect(triggerShortcut(SHORTCUTS.closeTab)).toBe(true));
    await press('⌘W');
    expect(requestCloseTab).not.toHaveBeenCalled();
  });
});
