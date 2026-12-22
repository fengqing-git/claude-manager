// What the person saw stays seen: with the list put away, in every account that lists it, and
// however short the list comes back.
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { setUiPreferences } from '@/app/uiPreferences';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { TerminalArea } from '@/features/terminal/TerminalArea';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { isUnseen, meetAccount, useSidebarStore } from './sidebarStore';

vi.mock('@/features/terminal/TabContent', () => ({
  TabContent: () => <div data-testid="content" />,
}));
vi.mock('@/features/terminal/BackgroundSessions', () => ({ BackgroundSessions: () => null }));

const APP = '/Users/me/Developer/app';
const SPEED = '0192f7a0-0006-7000-8001-000000000005';
const work = sampleInstance('work');
const ACCOUNT = work.instance.id;

const marks = (account = ACCOUNT) => useSidebarStore.getState().seen[account];

function connect() {
  return createMockConnection({ live: false, latency: 0, sampleConversations: true });
}

beforeEach(() => {
  vi.spyOn(document, 'hasFocus').mockReturnValue(true);
  const id = useTerminalStore.getState().openTab(1, 'claude', APP, { chat: true, resume: SPEED });
  useTerminalStore.getState().updateTab(id, { phase: 'ready' });
});

afterEach(() => {
  setUiPreferences({ conversationsCollapsed: false, conversationsWidth: null });
  useSidebarStore.setState({ projects: {}, folded: {}, seen: {}, more: {}, query: {} });
  useChatStore.setState({ chats: {} });
  useTerminalStore.getState().closeAll();
  vi.restoreAllMocks();
});

describe('a conversation the person looked at', () => {
  it('counts as seen with the list put away', async () => {
    setUiPreferences({ conversationsCollapsed: true });
    const { unmount } = renderWithProviders(<TerminalArea view={work} />, {
      connection: connect(),
    });
    await screen.findByRole('button', { name: '顯示對話列表' });
    expect(screen.queryByRole('treegrid')).toBeNull();
    await waitFor(() => expect(marks()?.at[SPEED]).toBeGreaterThan(0));
    unmount();
  });

  it('counts as seen in another account that lists it from a folder both share', async () => {
    const later = Date.now() - 1000;
    meetAccount('another', 0);
    expect(isUnseen(marks('another'), SPEED, later)).toBe(true);
    const { unmount } = renderWithProviders(<TerminalArea view={work} />, {
      connection: connect(),
    });
    await screen.findByRole('treegrid', { name: '對話列表' });
    await waitFor(() => expect(isUnseen(marks('another'), SPEED, later)).toBe(false));
    unmount();
  });

  it('stays seen though the list leaves it out for now', async () => {
    const connection = connect();
    const call = connection.client.call.bind(connection.client);
    const index = vi.spyOn(connection.client, 'call').mockImplementation(async (method, params) => {
      const answer = await call(method, params as never);
      const cut = { conversations: [], projects: [], isPartial: true };
      return (
        method === 'conversations.index' ? { ...(answer as object), ...cut } : answer
      ) as never;
    });
    useSidebarStore.setState({ seen: { [ACCOUNT]: { since: 1, at: { elsewhere: 5000 } } } });
    const { unmount } = renderWithProviders(<TerminalArea view={work} />, { connection });
    const tree = await screen.findByRole('treegrid', { name: '對話列表' });
    await within(tree).findAllByRole('row');
    await waitFor(() =>
      expect(index.mock.calls.some(([method]) => method === 'conversations.index')).toBe(true),
    );
    await act(() => new Promise((resolve) => setTimeout(resolve, 30)));
    expect(marks()?.at).toMatchObject({ elsewhere: 5000 });
    unmount();
  });
});
