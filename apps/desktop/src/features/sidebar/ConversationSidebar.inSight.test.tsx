// The list keeps up with the screen: the row on screen, one just opened and those that run are
// where the person can see them, and a list over a narrow card goes once it has done its part.
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { openSubSession } from '@/features/claudeChat/subSession/SessionRecord';
import { TerminalArea } from '@/features/terminal/TerminalArea';
import { closeTab } from '@/features/terminal/tabActions';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import type { IndexedConversation } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useSidebarStore } from './sidebarStore';

vi.mock('@/features/terminal/TabContent', () => ({
  TabContent: () => <div data-testid="content" />,
}));
vi.mock('@/features/terminal/BackgroundSessions', () => ({ BackgroundSessions: () => null }));

const APP = '/Users/me/Developer/app';
const WEBSITE = '/Users/me/Developer/website';
const SPEED = '0192f7a0-0006-7000-8001-000000000005';
const SITE = '0192f7a0-0006-7000-8001-000000000011';
/** Sub-sessions the index has not seen. */
const DOCS = '0192f7a0-0006-7000-8001-0000000000d1';
const GUIDE = '0192f7a0-0006-7000-8001-0000000000d2';
const work = sampleInstance('work');

const store = () => useTerminalStore.getState();
const list = () => screen.findByRole('treegrid', { name: '對話列表' });
const search = () => screen.getByRole('searchbox', { name: '搜尋對話' });

/** The rows the list moved to, by key. */
let scrolled: (string | undefined)[] = [];

function connect() {
  return createMockConnection({ live: false, latency: 0, sampleConversations: true });
}

function render(connection = connect()) {
  return renderWithProviders(<TerminalArea view={work} />, { connection });
}

function openConversation(cwd: string, resume: string): string {
  const id = store().openTab(1, 'claude', cwd, { chat: true, resume });
  store().updateTab(id, { phase: 'ready' });
  return id;
}

/** `count` conversations of one folder, the newest first, by their number. */
function conversations(count: number, change: (n: number) => Partial<IndexedConversation>) {
  return Array.from({ length: count }, (_, index): IndexedConversation => {
    const n = index + 1;
    const at = new Date(Date.UTC(2026, 10, 1) - n * 3_600_000).toISOString();
    return {
      session: `00000000-0000-4000-8000-${String(n).padStart(12, '0')}`,
      project: APP,
      cwd: APP,
      title: `對話 ${n}`,
      isTitleCustom: false,
      isPasteOnly: false,
      createdAt: at,
      updatedAt: at,
      isOpen: false,
      isHeadless: false,
      ...change(n),
    };
  });
}

function listing(items: readonly IndexedConversation[]) {
  const connection = connect();
  const call = connection.client.call.bind(connection.client);
  vi.spyOn(connection.client, 'call').mockImplementation(async (method, params) => {
    const answer = await call(method, params as never);
    if (method !== 'conversations.index') return answer;
    const updatedAt = items[0]?.updatedAt;
    const projects = [{ path: APP, isLinuxOnly: false, updatedAt, conversations: items.length }];
    return { ...(answer as object), projects, conversations: items } as never;
  });
  return connection;
}

beforeEach(() => {
  scrolled = [];
  vi.spyOn(Element.prototype, 'scrollIntoView').mockImplementation(function (this: Element) {
    scrolled.push((this as HTMLElement).dataset.key);
  });
});

afterEach(() => {
  useSidebarStore.setState({ projects: {}, folded: {}, seen: {}, more: {}, query: {} });
  useChatStore.setState({ chats: {} });
  store().closeAll();
  vi.restoreAllMocks();
});

describe('the row on screen', () => {
  it('comes into sight whenever another conversation comes on screen', async () => {
    const speed = openConversation(APP, SPEED);
    openConversation(WEBSITE, SITE);
    const { unmount } = render();
    await list();
    // As the app or the account comes back.
    await waitFor(() => expect(scrolled.at(-1)).toBe(SITE));
    // By a key, a notification or anything else that is not the list.
    act(() => store().activateTab(1, speed));
    await waitFor(() => expect(scrolled.at(-1)).toBe(SPEED));
    unmount();
  });

  it('comes into sight once as it opens, out of a folder the person folded', async () => {
    useSidebarStore.setState({ projects: { [work.instance.id]: { [APP]: false } } });
    const { unmount } = render();
    const app = await within(await list()).findByRole('row', { name: /^app，Developer，/ });
    expect(app).toHaveAttribute('aria-expanded', 'false');
    scrolled = [];
    act(() => {
      openConversation(APP, SPEED);
    });
    await waitFor(() => expect(scrolled).toContain(SPEED));
    expect(app).toHaveAttribute('aria-expanded', 'true');
    await act(() => new Promise((resolve) => setTimeout(resolve, 30)));
    expect(scrolled).toEqual([SPEED]);
    unmount();
  });

  it('comes into sight out of the conversations folded above it, opened from a card', async () => {
    const under = (parent: string, resume: string) =>
      store().openTab(1, 'claude', APP, { chat: true, parent, isBackground: true, resume });
    const docs = under(openConversation(APP, SPEED), DOCS);
    const guide = under(docs, GUIDE);
    const { id } = work.instance;
    useSidebarStore.setState({
      projects: { [id]: { [APP]: false } },
      folded: { [id]: { [SPEED]: true, [DOCS]: true } },
    });
    const { unmount } = render();
    const tree = await list();
    await within(tree).findByRole('row', { name: /^app，Developer，/ });
    expect(tree.querySelector(`[data-key="${GUIDE}"]`)).toBeNull();
    // Another way on screen leaves what the person folded.
    act(() => store().activateTab(1, docs));
    expect(tree.querySelector(`[data-key="${DOCS}"]`)).toBeNull();
    act(() => openSubSession(guide));
    await waitFor(() => expect(scrolled.at(-1)).toBe(GUIDE));
    expect(tree.querySelector(`[data-key="${GUIDE}"]`)).toHaveAttribute('data-current', 'true');
    expect(useSidebarStore.getState().folded[id]).toEqual({});
    unmount();
  });

  it('comes into sight when the one on screen closes, unless that was done in the list', async () => {
    const speed = openConversation(APP, SPEED);
    const site = openConversation(WEBSITE, SITE);
    store().activateTab(1, speed);
    store().activateTab(1, site);
    const { user, unmount } = render();
    const tree = await list();
    await waitFor(() => expect(scrolled.at(-1)).toBe(SITE));
    act(() => closeTab(site));
    await waitFor(() => expect(scrolled.at(-1)).toBe(SPEED));
    // Closing one row after another there, the person's place in the list stays.
    const again = openConversation(WEBSITE, SITE);
    await waitFor(() => expect(scrolled.at(-1)).toBe(SITE));
    scrolled = [];
    await user.click(await within(tree).findByRole('row', { name: /^修正 RSS 的日期格式/ }));
    act(() =>
      within(tree)
        .getByRole('row', { name: /^修正 RSS 的日期格式/ })
        .focus(),
    );
    act(() => closeTab(again));
    await act(() => new Promise((resolve) => setTimeout(resolve, 30)));
    expect(store().active[1]).toBe(speed);
    expect(scrolled).not.toContain(SPEED);
    unmount();
  });
});

describe('searching', () => {
  it('goes from the search to the first conversation found, not to its folder', async () => {
    const { user, unmount } = render();
    const tree = await list();
    await user.type(search(), 'RSS');
    await waitFor(() => expect(within(tree).queryByText('首頁載入速度')).toBeNull());
    await user.keyboard('{ArrowDown}');
    expect(document.activeElement).toBe(
      within(tree).getByRole('row', { name: /^修正 RSS 的日期格式/ }),
    );
    unmount();
  });

  it('ends once a conversation it leaves out was opened, not when one open before is chosen', async () => {
    openConversation(APP, SPEED);
    const site = openConversation(WEBSITE, SITE);
    const { user, unmount } = render();
    const tree = await list();
    await user.type(search(), '首頁');
    await waitFor(() => expect(within(tree).queryByText('修正 RSS 的日期格式')).toBeNull());
    act(() => store().activateTab(1, site));
    expect(search()).toHaveValue('首頁');
    act(() => {
      store().openTab(1, 'claude', APP, { chat: true });
    });
    expect(search()).toHaveValue('');
    expect(await within(tree).findByRole('row', { name: /^新對話/ })).toBeInTheDocument();
    unmount();
  });
});

describe('a long folder', () => {
  it('keeps what runs in sight, wherever it runs', async () => {
    const { unmount } = render(listing(conversations(12, (n) => ({ isOpen: n === 11 }))));
    const tree = await list();
    expect(await within(tree).findByRole('row', { name: /^對話 11，/ })).toBeInTheDocument();
    expect(within(tree).queryByRole('row', { name: /^對話 10，/ })).toBeNull();
    unmount();
  });

  it('shows less at the first press, with everything past the page running', async () => {
    const items = conversations(30, (n) => ({ isOpen: n > 28 }));
    const { user, unmount } = render(listing(items));
    const tree = await list();
    await user.click(await within(tree).findByText('顯示更多（20）'));
    await user.click(await within(tree).findByText('顯示較少'));
    await waitFor(() => expect(within(tree).queryByRole('row', { name: /^對話 9，/ })).toBeNull());
    expect(within(tree).getByRole('row', { name: /^對話 30，/ })).toBeInTheDocument();
    unmount();
  });
});

describe('a list over a narrow card', () => {
  it('goes once another conversation comes on screen, and stays as one closes', async () => {
    vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(520);
    const speed = openConversation(APP, SPEED);
    const site = openConversation(WEBSITE, SITE);
    const { user, unmount } = render();
    const toggle = await screen.findByRole('button', { name: '顯示對話列表' });
    await user.click(toggle);
    await list();
    act(() => closeTab(site));
    expect(store().active[1]).toBe(speed);
    expect(screen.queryByRole('treegrid')).not.toBeNull();
    act(() => {
      store().openTab(1, 'claude', APP, { chat: true });
    });
    await waitFor(() => expect(screen.queryByRole('treegrid')).toBeNull());
    unmount();
  });
});
