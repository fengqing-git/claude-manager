import { act, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { holdChatHost, resetChatHosts } from '@/features/terminal/chatHosts';
import { liveHost } from '@/features/terminal/heldTestKit';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import { queryKeys } from '@/ipc/queryKeys';
import { pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { QuitDialog, requestQuit } from './QuitDialog';

/** The dialog, once it knows which accounts run and what the person prefers. */
async function renderDialog() {
  const connection = createMockConnection({ live: false, latency: 0 });
  const quit = vi.spyOn(connection.host, 'quit');
  const view = renderWithProviders(<QuitDialog />, { connection });
  await waitFor(() => {
    expect(view.queryClient.getQueryData(queryKeys.instances)).toBeDefined();
    expect(view.queryClient.getQueryData(queryKeys.preferences)).toBeDefined();
  });
  return { ...view, quit };
}

describe('QuitDialog', () => {
  it('asks on Ctrl+Shift+Q on Windows, where the menu bar only shows those keys', async () => {
    pretendPlatform('windows');
    const { user, quit, unmount } = await renderDialog();
    await user.keyboard('{Control>}{Shift>}q{/Shift}{/Control}');
    expect(await screen.findByRole('alertdialog', { name: /在背景繼續執行/ })).toBeVisible();
    expect(quit).not.toHaveBeenCalled();
    unmount();
  });

  it('says the conversations it holds go on, and how many messages wait to be sent', async () => {
    const { unmount } = await renderDialog();
    const terminal = useTerminalStore.getState();
    const chatTab = terminal.openTab(1, 'claude', '/work', { chat: true });
    terminal.openTab(1, 'shell', '/work');
    holdChatHost(chatTab, liveHost({ id: chatTab }), { call: vi.fn() });
    useChatStore.getState().begin(chatTab);
    useChatStore.getState().updateWaiting(chatTab, () => [
      { id: 'w1', text: '再跑一次測試', images: [], state: 'waiting' },
      { id: 'w2', text: '然後提交', images: [], state: 'waiting' },
    ]);
    act(() => requestQuit());
    const dialog = await screen.findByRole('alertdialog', { name: /在背景繼續執行/ });
    expect(dialog).toHaveTextContent('對話也會繼續；這個視窗的其他分頁會關閉。');
    expect(dialog).toHaveTextContent('有 2 則訊息等著送出。');
    unmount();
    useChatStore.getState().remove(chatTab);
    terminal.closeAll();
    resetChatHosts();
  });

  it('leaves quitting by keyboard to the menu bar on macOS', async () => {
    pretendPlatform('mac');
    const { user, quit, unmount } = await renderDialog();
    await user.keyboard('{Control>}{Shift>}q{/Shift}{/Control}');
    expect(screen.queryByRole('alertdialog')).toBeNull();
    expect(quit).not.toHaveBeenCalled();
    unmount();
  });
});
