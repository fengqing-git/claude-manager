// Opening from the list: the conversation chosen last is the one on screen, however long another
// took to check, and an ended one shows where it stopped before anything starts.
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { TerminalArea } from '@/features/terminal/TerminalArea';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import { mockSessionId } from '@/ipc/mock/scripts/chatHistory';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useSidebarStore } from './sidebarStore';

vi.mock('@/features/terminal/TabContent', () => ({
  TabContent: () => <div data-testid="content" />,
}));
vi.mock('@/features/terminal/BackgroundSessions', () => ({ BackgroundSessions: () => null }));

const APP = '/Users/me/Developer/app';
const WEBSITE = '/Users/me/Developer/website';
const PAPERS = '/Users/me/Research/papers';
const SPEED = '0192f7a0-0006-7000-8001-000000000005';
const SITE = '0192f7a0-0006-7000-8001-000000000011';
/** Open in this computer's own Claude Code. */
const PAYMENT = mockSessionId(3);
const CHART = '0192f7a0-0006-7000-8004-000000000002';

const store = () => useTerminalStore.getState();
const tabs = (slot = 1) => store().order[slot] ?? [];
const list = () => screen.findByRole('treegrid', { name: '對話列表' });

function connect() {
  return createMockConnection({ live: false, latency: 0, sampleConversations: true });
}

/** Holds back where `session` is open, as a slow account does, until it is let go. */
function holdCheck(connection: ReturnType<typeof connect>, session: string): () => Promise<void> {
  const call = connection.client.call.bind(connection.client);
  let release = () => {};
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  vi.spyOn(connection.client, 'call').mockImplementation(async (method, params) => {
    if (method === 'conversations.inUse' && (params as { session: string }).session === session) {
      await held;
    }
    return call(method, params as never);
  });
  return () =>
    act(async () => {
      release();
      await new Promise((resolve) => setTimeout(resolve, 50));
    });
}

/** A conversation that runs in a tab already. */
function openSite(): string {
  const id = store().openTab(1, 'claude', WEBSITE, { chat: true, resume: SITE });
  store().updateTab(id, { phase: 'ready' });
  return id;
}

afterEach(() => {
  useSidebarStore.setState({ projects: {}, folded: {}, seen: {}, more: {}, query: {} });
  useChatStore.setState({ chats: {} });
  store().closeAll();
  vi.restoreAllMocks();
});

describe('opening one, then another before it was checked', () => {
  it('opens the first behind the one the person went on to', async () => {
    const connection = connect();
    const release = holdCheck(connection, SPEED);
    const site = openSite();
    const shell = store().openTab(1, 'shell', APP);
    const view = sampleInstance('work');
    const { user, unmount } = renderWithProviders(<TerminalArea view={view} />, { connection });
    const tree = await list();
    await user.click(await within(tree).findByText('首頁載入速度'));
    await user.click(within(tree).getByText('修正 RSS 的日期格式'));
    expect(store().active[1]).toBe(site);
    await release();
    await waitFor(() => expect(tabs()).toHaveLength(3));
    expect(store().active[1]).toBe(site);
    const opened = tabs().find((id) => id !== site && id !== shell) ?? '';
    expect(store().tabs[opened]).toMatchObject({ resume: SPEED, isBackground: true });
    unmount();
  });

  it('opens it on screen when the person stayed', async () => {
    const connection = connect();
    const release = holdCheck(connection, SPEED);
    openSite();
    const view = sampleInstance('work');
    const { user, unmount } = renderWithProviders(<TerminalArea view={view} />, { connection });
    const tree = await list();
    await user.click(await within(tree).findByText('首頁載入速度'));
    await release();
    await waitFor(() => expect(tabs()).toHaveLength(2));
    expect(store().tabs[store().active[1] ?? '']?.resume).toBe(SPEED);
    unmount();
  });

  it('asks where it is open only while the person still waits for it', async () => {
    const connection = connect();
    const release = holdCheck(connection, PAYMENT);
    const site = openSite();
    store().openTab(1, 'shell', APP);
    const view = sampleInstance('work');
    const { user, unmount } = renderWithProviders(<TerminalArea view={view} />, { connection });
    const tree = await list();
    await user.click(await within(tree).findByText('付款流程太亂了，從頭整理'));
    await user.click(within(tree).getByText('修正 RSS 的日期格式'));
    await release();
    expect(screen.queryByRole('alertdialog')).toBeNull();
    expect(store().active[1]).toBe(site);
    // Asked again, with nothing else chosen meanwhile, it does.
    await user.click(within(tree).getByText('付款流程太亂了，從頭整理'));
    expect(await screen.findByRole('alertdialog')).toBeInTheDocument();
    expect(tabs()).toHaveLength(2);
    unmount();
  });
});

describe('an ended conversation of an account that is not running', () => {
  it('shows where it stopped, and goes on without asking once chosen again', async () => {
    const ended = store().openTab(4, 'claude', PAPERS, { chat: true, resume: CHART });
    store().updateTab(ended, { phase: 'exited', endedByStop: true });
    const other = store().openTab(4, 'claude', PAPERS, { chat: true });
    store().updateTab(other, { phase: 'exited', endedByStop: true });
    const view = sampleInstance('research');
    const { user, unmount } = renderWithProviders(<TerminalArea view={view} />, {
      connection: connect(),
    });
    const tree = await list();
    await user.click(await within(tree).findByText('第三章的圖表重畫'));
    expect(store().active[4]).toBe(ended);
    expect(tabs(4)).toHaveLength(2);
    await user.click(within(tree).getByText('第三章的圖表重畫'));
    await waitFor(() => expect(tabs(4)).not.toContain(ended));
    expect(store().tabs[store().active[4] ?? '']).toMatchObject({ resume: CHART });
    expect(screen.queryByRole('alertdialog')).toBeNull();
    unmount();
  });
});
