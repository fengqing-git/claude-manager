import { act, screen, waitFor } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { SHORTCUTS, triggerShortcut } from '@/app/shortcuts';
import { useAccountActions } from '@/features/accounts/useAccountActions';
import { type ChatPane, INITIAL_CHAT } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { actAsViewer, patchChat } from '@/features/claudeChat/chatTestKit';
import { useFindStore } from '@/features/claudeChat/find/findStore';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { InstanceView } from '@/ipc/types';
import { pretendPlatform, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useOpenTab } from './useOpenTab';
import { useWorkspaceShortcuts } from './useWorkspaceShortcuts';
import { WorkspaceFindBar } from './WorkspacePage';

const FOLDER = '/Users/me/Developer/app';

/** The page's keys and its find bar, as the workspace wires them. */
function Page({ view }: { view: InstanceView }) {
  const actions = useAccountActions(view);
  const tabs = useOpenTab(view);
  const [isOpen, setIsOpen] = useState(false);
  useWorkspaceShortcuts({ view, actions, tabs, openFind: () => setIsOpen(true) });
  return (
    <WorkspaceFindBar slot={view.instance.slot} isOpen={isOpen} onClose={() => setIsOpen(false)} />
  );
}

function chatTab(pane: ChatPane = 'chat'): string {
  const store = useTerminalStore.getState();
  const id = store.openTab(1, 'claude', FOLDER, { chat: true });
  store.updateTab(id, { phase: 'ready' });
  useChatStore.setState((state) => ({
    chats: { ...state.chats, [id]: { ...INITIAL_CHAT, phase: 'active', pane } },
  }));
  return id;
}

async function pressFind() {
  await waitFor(() => expect(triggerShortcut(SHORTCUTS.find)).toBe(true));
}

beforeEach(() => {
  actAsViewer();
  pretendPlatform('mac');
  useChatStore.setState({ chats: {} });
  useFindStore.setState({ finds: {} });
});
afterEach(() => useTerminalStore.getState().closeAll());

describe('⌘F', () => {
  it('opens the chat’s bar over a chat on screen', async () => {
    chatTab();
    renderWithProviders(<Page view={sampleInstance('work')} />);
    await pressFind();
    expect(await screen.findByRole('textbox', { name: '在對話中尋找' })).toBeInTheDocument();
  });

  it('opens the terminal’s bar when the tab shows its terminal, or is a shell', async () => {
    chatTab('terminal');
    const { unmount } = renderWithProviders(<Page view={sampleInstance('work')} />);
    await pressFind();
    expect(await screen.findByRole('textbox', { name: '尋找' })).toBeInTheDocument();
    unmount();

    useTerminalStore.getState().openTab(1, 'shell', FOLDER);
    renderWithProviders(<Page view={sampleInstance('work')} />);
    await pressFind();
    expect(await screen.findByRole('textbox', { name: '尋找' })).toBeInTheDocument();
  });

  it('opens the chat’s bar over a conversation that is over, while that is on screen', async () => {
    const id = chatTab();
    act(() => {
      useTerminalStore.getState().updateTab(id, { phase: 'exited', exitCode: 0 });
      patchChat(id, {
        phase: 'unavailable',
        items: [{ kind: 'user', id: 'user-1', text: 'fix the login', images: [] }],
      });
    });
    renderWithProviders(<Page view={sampleInstance('work')} />);
    await pressFind();
    expect(await screen.findByRole('textbox', { name: '在對話中尋找' })).toBeInTheDocument();
    act(() => useChatStore.getState().showPane(id, 'terminal'));
    await waitFor(() => expect(screen.queryByRole('textbox')).toBeNull());
    await pressFind();
    expect(await screen.findByRole('textbox', { name: '尋找' })).toBeInTheDocument();
  });

  it('closes the chat’s bar when the pane changes, and its find ends', async () => {
    const id = chatTab();
    renderWithProviders(<Page view={sampleInstance('work')} />);
    await pressFind();
    await screen.findByRole('textbox', { name: '在對話中尋找' });
    expect(useFindStore.getState().finds[id]).toBeDefined();
    act(() => useChatStore.getState().showPane(id, 'terminal'));
    await waitFor(() => expect(screen.queryByRole('textbox')).toBeNull());
    expect(useFindStore.getState().finds[id]).toBeUndefined();
  });

  it('closes the chat’s bar when another tab comes to the front', async () => {
    const first = chatTab();
    const second = chatTab();
    act(() => useTerminalStore.getState().activateTab(1, first));
    renderWithProviders(<Page view={sampleInstance('work')} />);
    await pressFind();
    await screen.findByRole('textbox', { name: '在對話中尋找' });
    act(() => useTerminalStore.getState().activateTab(1, second));
    await waitFor(() => expect(screen.queryByRole('textbox')).toBeNull());
  });
});
