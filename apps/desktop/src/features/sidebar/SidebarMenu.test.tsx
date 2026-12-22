import { screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { TerminalArea } from '@/features/terminal/TerminalArea';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useSidebarStore } from './sidebarStore';

vi.mock('@/features/terminal/TabContent', () => ({
  TabContent: () => <div data-testid="content" />,
}));

/** The first look at the whole area loads a lot. */
const SLOW = { timeout: 10_000 };

const connect = () => createMockConnection({ live: false, latency: 0, sampleConversations: true });

function render(connection = connect()) {
  const view = sampleInstance('work');
  const rendered = renderWithProviders(<TerminalArea view={view} />, { connection });
  const menuOn = async (row: HTMLElement | undefined) => {
    row?.focus();
    await rendered.user.keyboard('{Shift>}{F10}{/Shift}');
    return within(await screen.findByRole('menu'));
  };
  return { ...rendered, menuOn };
}

afterEach(() => {
  useSidebarStore.setState({ projects: {}, folded: {}, seen: {}, more: {}, query: {} });
  useTerminalStore.getState().closeAll();
  vi.restoreAllMocks();
});

describe('a row’s menu', () => {
  it('says why a conversation that has not started has no name or pin of its own yet', async () => {
    useTerminalStore.getState().openTab(1, 'claude', '/Users/me/Developer/app', { chat: true });
    const { menuOn, unmount } = render();
    const tree = await screen.findByRole('treegrid', { name: '對話列表' }, SLOW);
    const menu = await menuOn(await within(tree).findByRole('row', { name: /^新對話/ }));
    for (const name of [/^重新命名/, /^置頂/]) {
      const item = menu.getByRole('menuitem', { name });
      expect(item).toHaveAttribute('aria-disabled', 'true');
      expect(item).toHaveTextContent('對話開好後才能使用');
    }
    unmount();
  });

  it('goes by where the list shows a folder, while its move is still being saved', async () => {
    const connection = connect();
    const { call } = connection.client;
    vi.spyOn(connection.client, 'call').mockImplementation(((method: string, params: never) =>
      method === 'conversations.arrangeProjects'
        ? new Promise(() => {})
        : call.call(connection.client, method as never, params)) as typeof call);
    const { user, menuOn, unmount } = render(connection);
    await screen.findByRole('row', { name: /^legacy-api，/ }, SLOW);
    const folders = () => [...document.querySelectorAll<HTMLElement>('[role=row][data-project]')];
    const name = folders().at(-1)?.dataset.project;
    folders().at(-1)?.focus();
    await user.keyboard('{Alt>}{ArrowUp}{/Alt}');
    const moved = folders().at(-2);
    expect(moved?.dataset.project).toBe(name);
    const menu = await menuOn(moved);
    expect(menu.getByRole('menuitem', { name: /^下移/ })).not.toHaveAttribute('aria-disabled');
    unmount();
  });
});
