// While the person is at the list, with the pointer or the keyboard, its rows stay where they are;
// what they say goes on changing, and the list is in order again once they leave.
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { TerminalArea } from '@/features/terminal/TerminalArea';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import { queryKeys } from '@/ipc/queryKeys';
import type { IndexedConversation } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useSidebarStore } from './sidebarStore';
import { forgetGivenOrders } from './useProjectOrder';

vi.mock('@/features/terminal/TabContent', () => ({
  TabContent: () => <button type="button">訊息</button>,
}));
vi.mock('@/features/terminal/BackgroundSessions', () => ({ BackgroundSessions: () => null }));

const APP = '/Users/me/Developer/app';
const WEBSITE = '/Users/me/Developer/website';
const session = (n: number) => `00000000-0000-4000-8000-${String(n).padStart(12, '0')}`;
const store = () => useTerminalStore.getState();

/** Conversation `n`, `minutes` ago. */
function one(n: number, project: string, minutes: number, title = `對話 ${n}`) {
  const at = new Date(Date.now() - minutes * 60_000).toISOString();
  const conversation: IndexedConversation = {
    session: session(n),
    project,
    cwd: project,
    title,
    isTitleCustom: false,
    isPasteOnly: false,
    createdAt: at,
    updatedAt: at,
    isOpen: false,
    isHeadless: false,
  };
  return conversation;
}

/** The first three in one folder, the newest first, and the last in another, older one. */
const AT_FIRST = [one(1, APP, 1), one(2, APP, 20), one(3, APP, 30), one(4, WEBSITE, 50)];
/** The third and then the fourth went on, and a fifth was started. */
const LATER = [
  one(5, APP, 2),
  one(4, WEBSITE, 0),
  one(3, APP, 1, '對話 3 改了名'),
  one(1, APP, 5),
  one(2, APP, 20),
];

async function show(first = AT_FIRST) {
  let listed = first;
  const connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
  const call = connection.client.call.bind(connection.client);
  vi.spyOn(connection.client, 'call').mockImplementation(async (method, params) => {
    const answer = await call(method, params as never);
    if (method !== 'conversations.index') return answer;
    const latest = (path: string) =>
      listed
        .filter((item) => item.project === path)
        .map((item) => item.updatedAt)
        .sort()
        .at(-1) ?? '';
    const projects = [APP, WEBSITE]
      .sort((a, b) => latest(b).localeCompare(latest(a)))
      .map((path) => ({ path, isLinuxOnly: false, updatedAt: latest(path), conversations: 1 }));
    return { ...(answer as object), projects, conversations: listed } as never;
  });
  const page = renderWithProviders(<TerminalArea view={sampleInstance('work')} />, { connection });
  const list = await screen.findByRole('treegrid', { name: '對話列表' });
  const row = (n: number) =>
    waitFor(() => {
      const found = list.querySelector<HTMLElement>(`[data-key="${session(n)}"]`);
      if (!found) throw new Error(`no row of ${n}`);
      return found;
    });
  await row(4);
  return {
    ...page,
    list,
    row,
    /** What the list has, from the top: folders by name, conversations by number. */
    rows: () =>
      [...list.querySelectorAll<HTMLElement>('[role="row"][data-key]')].map((found) => {
        const key = found.dataset.key ?? '';
        return key.startsWith('project:') ? (key.split('/').at(-1) ?? '') : Number(key.slice(-3));
      }),
    /** The daemon reads the conversations again and finds these. */
    read: async (next: IndexedConversation[]) => {
      listed = next;
      await act(async () => {
        await page.queryClient.invalidateQueries({
          queryKey: queryKeys.conversationIndex(ids.work),
        });
      });
    },
  };
}

const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 20)));
const elsewhere = () => screen.getByRole('button', { name: '訊息' });

beforeEach(() => {
  vi.spyOn(document, 'hasFocus').mockReturnValue(true);
  for (const n of [1, 3]) {
    const id = store().openTab(1, 'claude', APP, { chat: true, resume: session(n) });
    store().updateTab(id, { phase: 'ready' });
  }
});

afterEach(() => {
  useSidebarStore.setState({ projects: {}, folded: {}, seen: {}, more: {}, query: {} });
  useChatStore.setState({ chats: {} });
  store().closeAll();
  forgetGivenOrders();
  vi.restoreAllMocks();
});

describe('the list under the pointer', () => {
  it('keeps its order, shows what changed and what is new, and is put in order once left', async () => {
    const { user, row, rows, read, unmount } = await show();
    expect(rows()).toEqual(['app', 1, 2, 3, 'website', 4]);
    await user.hover(await row(2));
    await read(LATER);
    expect(await row(5)).toBeInTheDocument();
    // The new one comes after the one it follows in the order there will be.
    expect(rows()).toEqual(['app', 1, 2, 3, 5, 'website', 4]);
    expect(await row(3)).toHaveTextContent('對話 3 改了名');
    // The keys that step through the open ones go by what is on screen.
    const open = () => (store().order[1] ?? []).map((id) => store().tabs[id]?.resume);
    expect(open()).toEqual([session(1), session(3)]);

    await user.hover(elsewhere());
    await waitFor(() => expect(rows()).toEqual(['website', 4, 'app', 3, 5, 1, 2]));
    expect(open()).toEqual([session(3), session(1)]);
    unmount();
  });

  it('is put in order at once when the window is not the one in use', async () => {
    const { user, row, rows, read, unmount } = await show();
    await user.hover(await row(2));
    await read(LATER);
    expect(rows()[0]).toBe('app');
    vi.mocked(document.hasFocus).mockReturnValue(false);
    act(() => void window.dispatchEvent(new Event('blur')));
    await waitFor(() => expect(rows()[0]).toBe('website'));
    unmount();
  });

  it('waits under the menu of a row, and once that closed until the row is left too', async () => {
    const { user, row, rows, read, unmount } = await show();
    const second = await row(2);
    await user.pointer({ target: second, keys: '[MouseRight]' });
    await user.hover(await screen.findByRole('menuitem', { name: /^重新命名/ }));
    await read(LATER);
    await settle();
    expect(rows()[0]).toBe('app');
    await user.keyboard('{Escape}');
    await waitFor(() => expect(second).toHaveFocus());
    await settle();
    expect(rows()[0]).toBe('app');
    await user.click(elsewhere());
    await waitFor(() => expect(rows()[0]).toBe('website'));
    unmount();
  });

  it('keeps the row on screen in sight as it is put in order', async () => {
    const box = (top: number, bottom: number) => ({ top, bottom, height: bottom - top }) as DOMRect;
    const { user, row, read, unmount } = await show();
    const shown = await row(3);
    const scrolled = vi.spyOn(Element.prototype, 'scrollIntoView').mockImplementation(() => {});
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (
      this: HTMLElement,
    ) {
      return this.dataset.key ? box(100, 130) : box(0, 600);
    });
    await user.hover(await row(2));
    await read(LATER);
    await settle();
    scrolled.mockClear();
    await user.hover(elsewhere());
    await waitFor(() => expect(scrolled.mock.contexts).toEqual([shown]));
    unmount();
  });
});

describe('the list under the keyboard', () => {
  it('keeps its order until the keyboard leaves it, from row to row and in the search', async () => {
    const { user, row, rows, read, unmount } = await show();
    const first = await row(1);
    act(() => first.focus());
    await user.keyboard('{ArrowDown}');
    expect(await row(2)).toHaveFocus();
    await read(LATER);
    await settle();
    expect(rows()[0]).toBe('app');
    await user.keyboard('{ArrowDown}');
    expect(await row(3)).toHaveFocus();
    await settle();
    expect(rows()[0]).toBe('app');
    act(() => screen.getByRole('searchbox', { name: '搜尋對話' }).focus());
    await settle();
    expect(rows()[0]).toBe('app');
    act(() => elsewhere().focus());
    await waitFor(() => expect(rows()[0]).toBe('website'));
    unmount();
  });

  it('is not held by a folder the pointer pressed, once the pointer has left', async () => {
    const { user, list, rows, read, unmount } = await show();
    await user.click(within(list).getByRole('row', { name: /^website，/ }));
    expect(list).toContainElement(document.activeElement as HTMLElement);
    await user.hover(elsewhere());
    await read(LATER);
    await waitFor(() => expect(rows()[0]).toBe('website'));
    unmount();
  });
});

describe('what the person arranges', () => {
  it('shows at once under the pointer, and stays once it is saved', async () => {
    const connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
    const page = renderWithProviders(<TerminalArea view={sampleInstance('work')} />, {
      connection,
    });
    const list = await screen.findByRole('treegrid', { name: '對話列表' });
    const app = await within(list).findByRole('row', { name: /^app，Developer，/ });
    const folders = () =>
      [...list.querySelectorAll<HTMLElement>('[data-project]')].map((row) => row.dataset.project);
    const [first, second, ...rest] = folders();
    const reads = () =>
      page.queryClient.getQueryState(queryKeys.conversationIndex(ids.work))?.dataUpdateCount ?? 0;
    await page.user.hover(app);
    const before = reads();
    act(() => app.focus());
    await page.user.keyboard('{Alt>}{ArrowDown}{/Alt}');
    expect(folders()).toEqual([second, first, ...rest]);
    await waitFor(() => expect(reads()).toBeGreaterThan(before));
    await settle();
    expect(folders()).toEqual([second, first, ...rest]);
    page.unmount();
  });
});
