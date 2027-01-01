// Antigravity's engine has no numbers before its first answer, and nothing it is asked brings any:
// the open panel says when there will be some, not that they are on their way.
import { screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useChatStore } from './chatStore';
import { showChat } from './chatTestKit';
import { UsageMeter } from './UsageMeter';

vi.mock('./chatActions', () => ({
  refreshUsage: vi.fn(),
  refreshContext: vi.fn(),
  refreshMcp: vi.fn(),
  reconnectMcp: vi.fn(),
  showChatPane: vi.fn(),
}));

let tab = '';
afterEach(() => {
  useChatStore.getState().remove(tab);
  useTerminalStore.getState().closeTab(tab);
});

describe('the usage panel of a conversation with Antigravity nothing was said in', () => {
  it('does not wait for numbers that do not come', async () => {
    tab = useTerminalStore
      .getState()
      .openTab(4, 'claude', '/work', { chat: true, provider: 'antigravity' });
    showChat(tab, { usage: null, context: null, mcpServers: null });
    renderWithProviders(<UsageMeter tabId={tab} isOpen onOpenChange={vi.fn()} />);
    const panel = await screen.findByRole('dialog');
    expect(within(panel).queryByText('正在取得用量…')).toBeNull();
    expect(within(panel).getByText(/送出訊息後/)).toBeInTheDocument();
  });
});
