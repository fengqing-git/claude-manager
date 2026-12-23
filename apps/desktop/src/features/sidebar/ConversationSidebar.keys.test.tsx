// The keyboard keeps its place in the list: it moves on to the row beside one that goes, comes
// back from a menu or a dialog, and goes a page at a time.
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { isBrowsingConversations } from '@/features/terminal/listFocus';
import { TerminalArea } from '@/features/terminal/TerminalArea';
import { closeTab } from '@/features/terminal/tabActions';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { useSidebarStore } from './sidebarStore';
import { rowBeside } from './useRowFocus';

vi.mock('@/features/terminal/TabContent', () => ({
  TabContent: () => <div data-testid="content" />,
}));
vi.mock('@/features/terminal/BackgroundSessions', () => ({ BackgroundSessions: () => null }));

const WEBSITE = '/Users/me/Developer/website';
const store = () => useTerminalStore.getState();

async function show() {
  const connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
  const rendered = renderWithProviders(<TerminalArea view={sampleInstance('work')} />, {
    connection,
  });
  const tree = await screen.findByRole('treegrid', { name: '對話列表' }, { timeout: 5000 });
  const row = (name: RegExp) => within(tree).findByRole('row', { name });
  return { ...rendered, tree, row };
}

type Shown = Awaited<ReturnType<typeof show>>;

/** Puts the keyboard on the row, as the arrows do. */
async function goTo({ user, row }: Shown, name: RegExp): Promise<HTMLElement> {
  const found = await row(name);
  await user.keyboard('{Shift}');
  act(() => found.focus());
  return found;
}

/** The row's menu, then its last item, all from the keyboard. */
async function askToDelete({ user }: Shown): Promise<HTMLElement> {
  await user.keyboard('{Shift>}{F10}{/Shift}');
  const item = await screen.findByRole('menuitem', { name: '刪除對話…' });
  act(() => item.focus());
  await user.keyboard('{Enter}');
  return screen.findByRole('alertdialog');
}

afterEach(() => {
  useSidebarStore.setState({ projects: {}, folded: {}, seen: {}, more: {}, query: {} });
  useChatStore.setState({ chats: {} });
  store().closeAll();
  toastQueue.clear();
  vi.restoreAllMocks();
});

describe('the keyboard on a row that goes', () => {
  it('goes on at the next one once a conversation is deleted, and comes back when it is not', async () => {
    const shown = await show();
    const { user, tree, row, unmount } = shown;
    const rss = await goTo(shown, /^修正 RSS 的日期格式/);
    const asked = await askToDelete(shown);
    await user.click(within(asked).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(rss).toHaveFocus());

    const again = await askToDelete(shown);
    act(() => within(again).getByRole('button', { name: '刪除' }).focus());
    await user.keyboard('{Enter}');
    await waitFor(() => expect(tree).not.toContainElement(rss));
    expect(again).not.toBeInTheDocument();
    const font = await row(/^換成新的字型/);
    await waitFor(() => expect(font).toHaveFocus());
    unmount();
  });

  it('stays in the list as a new conversation closes under it, whatever comes on screen', async () => {
    const first = store().openTab(1, 'claude', WEBSITE, { chat: true });
    const second = store().openTab(1, 'claude', WEBSITE, { chat: true });
    for (const id of [first, second]) store().updateTab(id, { phase: 'ready' });
    const shown = await show();
    const { tree, unmount } = shown;
    await shown.row(/^修正 RSS 的日期格式/);
    const rowOf = (tab: string) => tree.querySelector<HTMLElement>(`[data-tab="${tab}"]`);
    await shown.user.keyboard('{Shift}');
    act(() => rowOf(second)?.focus());
    act(() => closeTab(second));
    // A message box that comes up now asks this before it takes the keyboard.
    expect(isBrowsingConversations()).toBe(true);
    expect(rowOf(second)).toBeNull();
    expect(store().active[1]).toBe(first);
    await waitFor(() => expect(document.activeElement).toHaveAttribute('data-key'));
    expect(tree).toContainElement(document.activeElement as HTMLElement);
    unmount();
  });

  it('is let go by a click beside the rows, and by a list that goes itself', async () => {
    const shown = await show();
    const { unmount } = shown;
    const rss = await goTo(shown, /^修正 RSS 的日期格式/);
    // jsdom says the window has the keyboard only while one of its elements does.
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    act(() => rss.blur());
    await act(() => new Promise((resolve) => setTimeout(resolve, 40)));
    act(() => document.body.append(document.createElement('i')));
    await act(() => new Promise((resolve) => setTimeout(resolve, 40)));
    expect(document.activeElement).toBe(document.body);
    act(() => rss.focus());
    unmount();
    expect(isBrowsingConversations()).toBe(false);
  });
});

describe('the row to go on at', () => {
  const ORDER = ['project:a', 'a1', 'a2', 'project:b', 'b1', 'more:b'];
  const isConversation = (key: string) => !key.includes(':');
  const beside = (key: string, left: readonly string[]) =>
    rowBeside(key, ORDER, (other) => left.includes(other), isConversation);
  const without = (...gone: string[]) => ORDER.filter((key) => !gone.includes(key));

  it('is the conversation after it, else the row before it, else whatever is left', () => {
    expect(beside('a1', without('a1'))).toBe('a2');
    expect(beside('a2', without('a2'))).toBe('a1');
    expect(beside('b1', without('b1'))).toBe('project:b');
    expect(beside('project:a', without('project:a', 'a1', 'a2'))).toBe('project:b');
    expect(beside('b1', [])).toBeNull();
    expect(beside('gone', ORDER)).toBeNull();
  });
});

describe('the list’s own keys', () => {
  it('go one page down and up, not to the end', async () => {
    const shown = await show();
    const { user, tree, unmount } = shown;
    await goTo(shown, /^app，Developer，/);
    const rows = [...tree.querySelectorAll<HTMLElement>('[role="row"][data-key]')];
    const from = rows.indexOf(document.activeElement as HTMLElement);
    // Rows of 30 in a list that shows 5 of them.
    vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(150);
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (
      this: HTMLElement,
    ) {
      return { top: rows.indexOf(this) * 30, height: 30 } as DOMRect;
    });
    await user.keyboard('{PageDown}');
    expect(document.activeElement).toBe(rows[from + 4]);
    await user.keyboard('{PageDown}');
    expect(document.activeElement).toBe(rows[from + 8]);
    await user.keyboard('{PageUp}');
    expect(document.activeElement).toBe(rows[from + 4]);
    for (let page = 0; page < 3; page += 1) await user.keyboard('{PageUp}');
    expect(document.activeElement).toBe(rows[0]);
    unmount();
  });

  it('put a floating list away with Escape, from the search too once it is empty', async () => {
    vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(520);
    const connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
    const { user, unmount } = renderWithProviders(<TerminalArea view={sampleInstance('work')} />, {
      connection,
    });
    await user.click(await screen.findByRole('button', { name: '顯示對話列表' }));
    const field = await screen.findByRole('searchbox', { name: '搜尋對話' });
    await user.type(field, 'RSS');
    await user.keyboard('{Escape}');
    expect(field).toHaveValue('');
    expect(screen.queryByRole('treegrid')).not.toBeNull();
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('searchbox', { name: '搜尋對話' })).toBeNull());
    unmount();
  });
});
