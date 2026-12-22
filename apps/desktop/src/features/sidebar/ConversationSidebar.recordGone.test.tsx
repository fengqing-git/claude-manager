// The row of a conversation whose record Claude Code could not find: its tab says so.
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { holdChatHost, resetChatHosts } from '@/features/terminal/chatHosts';
import { fakeClient, liveHost } from '@/features/terminal/heldTestKit';
import { TerminalArea } from '@/features/terminal/TerminalArea';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { apiError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import type { ChatHostRoleState } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';

vi.mock('@/features/terminal/TabContent', () => ({
  TabContent: () => <div data-testid="content" />,
}));

const APP = '/Users/me/Developer/app';
const SPEED = '0192f7a0-0006-7000-8001-000000000005';

/** Its ended tab, behind another one, its host's terminal as given; the row pressed. */
async function pressRow(state: ChatHostRoleState) {
  const store = useTerminalStore.getState();
  const id = store.openTab(1, 'claude', APP, { chat: true, resume: SPEED });
  store.updateTab(id, { phase: 'exited', exitCode: 1 });
  store.openTab(1, 'shell', APP);
  const terminal = { state, first: 0, next: 0, size: null, hasViewer: false };
  const host = liveHost(
    { id },
    { state: { kind: 'ended', endedBy: 'exited' }, engine: 'daemon', terminal },
  );
  act(() => holdChatHost(id, host, fakeClient().client));
  const connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
  const rendered = renderWithProviders(<TerminalArea view={sampleInstance('work')} />, {
    connection,
  });
  const tree = await screen.findByRole('treegrid', { name: '對話列表' });
  await rendered.user.click(await within(tree).findByText('首頁載入速度'));
  return { id, unmount: rendered.unmount };
}

afterEach(() => {
  useTerminalStore.getState().closeAll();
  resetChatHosts();
  useChatStore.setState({ chats: {} });
});

describe('the row of a conversation without a record', () => {
  it('shows the tab that says so, and does not try again by itself', async () => {
    const { id, unmount } = await pressRow({
      kind: 'failed',
      error: apiError('not_found', 'gone', { what: 'conversation', reference: SPEED }),
    });
    expect(useTerminalStore.getState().active[1]).toBe(id);
    expect(useTerminalStore.getState().tabs[id]?.phase).toBe('exited');
    unmount();
  });

  it('shows the one whose folder is not connected yet, too', async () => {
    const { id, unmount } = await pressRow({
      kind: 'failed',
      error: apiError('conversations_not_mounted', 'not mounted'),
    });
    expect(useTerminalStore.getState().active[1]).toBe(id);
    expect(useTerminalStore.getState().tabs[id]?.phase).toBe('exited');
    unmount();
  });

  it('takes one that ended otherwise up again, as before', async () => {
    const { id, unmount } = await pressRow({ kind: 'exited', status: { code: 1 } });
    await waitFor(() => expect(useTerminalStore.getState().tabs[id]).toBeUndefined());
    const { tabs, active } = useTerminalStore.getState();
    expect(tabs[active[1] ?? '']).toMatchObject({ resume: SPEED });
    unmount();
  });
});
