// Return in the search opens the first conversation found, as pressing its row does, and the
// keyboard goes along to it.
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { TerminalArea } from '@/features/terminal/TerminalArea';
import { requestTerminalFocus } from '@/features/terminal/terminalFocus';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import { workConversation } from '@/ipc/mock/conversationIndex';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useSidebarStore } from './sidebarStore';

const list = vi.hoisted(() => ({ isBehind: false }));

vi.mock('react', async (original) => {
  const react = await original<typeof import('react')>();
  return {
    ...react,
    /** Held back, the list has not followed what was typed yet, as with a great many of them. */
    useDeferredValue: <T,>(value: T): T => {
      const last = react.useRef(value);
      if (!list.isBehind) last.current = value;
      return last.current;
    },
  };
});
vi.mock('@/features/terminal/TabContent', () => ({
  TabContent: () => <div data-testid="content" />,
}));
vi.mock('@/features/terminal/BackgroundSessions', () => ({ BackgroundSessions: () => null }));
vi.mock('@/features/terminal/terminalFocus', async (original) => ({
  ...(await original<typeof import('@/features/terminal/terminalFocus')>()),
  requestTerminalFocus: vi.fn(),
}));

const APP = '/Users/me/Developer/app';
const WEBSITE = '/Users/me/Developer/website';
const SPEED = workConversation(5);
const RSS = workConversation(11);

const store = () => useTerminalStore.getState();
const onScreen = () => store().tabs[store().active[1] ?? ''];

async function show() {
  const connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
  const view = renderWithProviders(<TerminalArea view={sampleInstance('work')} />, { connection });
  const tree = await screen.findByRole('treegrid', { name: '對話列表' });
  await within(tree).findByRole('row', { name: /^首頁載入速度/ });
  const field = screen.getByRole('searchbox', { name: '搜尋對話' });
  return { ...view, tree, field };
}

afterEach(() => {
  list.isBehind = false;
  useSidebarStore.setState({ projects: {}, folded: {}, seen: {}, more: {}, query: {} });
  useChatStore.setState({ chats: {} });
  store().closeAll();
  vi.mocked(requestTerminalFocus).mockClear();
});

describe('Return in the search', () => {
  it('opens the first conversation found, and hands it the keyboard', async () => {
    const { user, field, unmount } = await show();
    await user.type(field, 'RSS{Enter}');
    await waitFor(() => expect(onScreen()?.resume).toBe(RSS));
    expect(store().order[1]).toHaveLength(1);
    expect(requestTerminalFocus).toHaveBeenLastCalledWith(store().active[1], expect.anything());
    expect(field).not.toHaveFocus();
    unmount();
  });

  it('goes to the tab of one that is open, and hands it the keyboard too', async () => {
    const open = (cwd: string, resume: string) => {
      const id = store().openTab(1, 'claude', cwd, { chat: true, resume });
      store().updateTab(id, { phase: 'ready' });
      return id;
    };
    const rss = open(WEBSITE, RSS);
    open(APP, SPEED);
    const { user, field, unmount } = await show();
    await user.type(field, 'RSS{Enter}');
    expect(store().active[1]).toBe(rss);
    expect(store().order[1]).toHaveLength(2);
    expect(requestTerminalFocus).toHaveBeenLastCalledWith(rss);
    unmount();
  });

  it('goes by what is typed now, though the list has not followed yet', async () => {
    const { user, tree, field, unmount } = await show();
    list.isBehind = true;
    await user.type(field, 'RSS{Enter}');
    expect(within(tree).getByRole('row', { name: /^首頁載入速度/ })).toBeInTheDocument();
    await waitFor(() => expect(onScreen()?.resume).toBe(RSS));
    unmount();
  });

  it('does nothing when nothing was found or searched for', async () => {
    const { user, field, unmount } = await show();
    await user.type(field, '{Enter}');
    await user.type(field, 'zzz{Enter}');
    await act(() => new Promise((resolve) => setTimeout(resolve, 30)));
    expect(store().order[1] ?? []).toEqual([]);
    expect(field).toHaveFocus();
    unmount();
  });

  it('leaves out what is folded away in the search', async () => {
    const { user, tree, field, unmount } = await show();
    await user.type(field, 'app');
    const folder = await within(tree).findByRole('row', { name: /^app，Developer，/ });
    const [first] = await waitFor(() => {
      const found = [...tree.querySelectorAll<HTMLElement>('[role="row"][data-key]')];
      const at = found.indexOf(within(tree).getByRole('row', { name: /^app，acme，/ }));
      expect(at).toBeGreaterThan(0);
      return found.slice(at + 1);
    });
    await user.click(within(folder).getByText('app'));
    await waitFor(() => expect(folder).toHaveAttribute('aria-expanded', 'false'));
    field.focus();
    await user.keyboard('{Enter}');
    await waitFor(() => expect(onScreen()?.resume).toBe(first?.dataset.key));
    unmount();
  });
});
