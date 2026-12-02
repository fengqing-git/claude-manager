import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { forgetChat } from '@/features/claudeChat/chatTabs';
import type { SessionWorktree } from '@/features/claudeChat/worktree/worktreeModel';
import {
  openReadyChat,
  type PlayedBridge,
  sessionWorktree,
  worktreePath,
} from '@/features/claudeChat/worktree/worktreeTestBridge';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { TerminalArea } from './TerminalArea';
import { useTerminalStore } from './terminalStore';

// The whole way from the tab strip to the bridge and back; only the terminal itself is left out.
vi.mock('./TabContent', () => ({ TabContent: () => <div data-testid="content" /> }));
vi.mock('./terminalRegistry', () => ({
  terminalSizeOf: () => null,
  disposeTerminal: vi.fn(),
  fitTerminal: vi.fn(),
  focusTerminal: vi.fn(),
  inputTerminal: vi.fn(),
  readTerminalTail: vi.fn(() => ''),
  reconnectTerminal: vi.fn(),
}));

const PATH = worktreePath('fix-login');
const opened: string[] = [];

/** A running conversation whose session is in the worktree `fix-login`, and its tab strip. */
async function strip() {
  const { tabId, bridge } = await openReadyChat();
  opened.push(tabId);
  bridge.event({ kind: 'cwd', cwd: PATH });
  const found = { type: 'worktree_status', path: PATH, worktree: sessionWorktree('fix-login') };
  // Where the session is, then what its worktree holds.
  await bridge.answer('worktree_status', found, { detail: false });
  await bridge.answer('worktree_status', found, { detail: true });
  const rendered = renderWithProviders(<TerminalArea view={sampleInstance('work')} />);
  const tab = await screen.findByRole('row', { name: /^新對話，worktree fix-login，/ });
  return { ...rendered, tabId, bridge, tab };
}

/** What the bridge finds in the worktree when the tab asks to close. */
const holds = (bridge: PlayedBridge, work: Partial<SessionWorktree>) =>
  act(async () => {
    await bridge.answer('worktree_status', {
      type: 'worktree_status',
      path: PATH,
      worktree: sessionWorktree('fix-login', work),
    });
  });

const removed = (bridge: PlayedBridge, answer: { ok: boolean; reason: string }) =>
  act(async () => {
    await bridge.answer('worktree_remove', {
      type: 'worktree_removed',
      isBranchDeleted: answer.ok,
      ...answer,
    });
  });

const isOpen = (tabId: string) => useTerminalStore.getState().tabs[tabId] !== undefined;
/** The question, apart from the notifications, which are dialogs of a kind too. */
const question = () =>
  screen.queryByRole('alertdialog', { name: /^(關閉「fix-login」|要移除「fix-login」嗎？)$/ });

afterEach(() => {
  for (const tabId of opened.splice(0)) forgetChat(tabId);
  useTerminalStore.getState().closeAll();
  useTerminalStore.setState({ recentFolders: [] });
  useChatStore.setState({ chats: {} });
  toastQueue.clear();
});

describe('closing a tab whose worktree holds work', () => {
  it('asks first, and keeps the worktree when told to', async () => {
    const { user, tabId, bridge, tab, unmount } = await strip();
    await user.click(tab.querySelector('[data-tool="close"]') as HTMLElement);
    await holds(bridge, { changes: 3, insertions: 42, deletions: 7, ahead: 2 });

    const dialog = await screen.findByRole('alertdialog', { name: '關閉「fix-login」' });
    expect(
      within(dialog).getByText('這個 worktree 還有 3 個沒有 commit 的變更、2 個新的 commit。'),
    ).toBeInTheDocument();
    // The tab stays open and running while the question stands.
    expect(isOpen(tabId)).toBe(true);

    await user.click(within(dialog).getByRole('button', { name: '保留並關閉' }));
    expect(isOpen(tabId)).toBe(false);
    expect(bridge.waiting('worktree_remove')).toEqual([]);
    expect(
      await screen.findByText('已保留 worktree fix-login，可以從 Worktree 清單接回。'),
    ).toBeInTheDocument();
    await waitFor(() => expect(question()).toBeNull());
    unmount();
  });

  it('leaves everything as it was on Cancel', async () => {
    const { user, tabId, bridge, tab, unmount } = await strip();
    await user.click(tab.querySelector('[data-tool="close"]') as HTMLElement);
    await holds(bridge, { changes: 1 });
    const dialog = await screen.findByRole('alertdialog');
    await user.click(within(dialog).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(question()).toBeNull());
    expect(isOpen(tabId)).toBe(true);
    expect(bridge.waiting('worktree_remove')).toEqual([]);
    unmount();
  });

  it('removes it only after the second question, once the tab is closed', async () => {
    const { user, tabId, bridge, tab, unmount } = await strip();
    await user.click(tab.querySelector('[data-tool="close"]') as HTMLElement);
    await holds(bridge, { changes: 3, ahead: 2 });
    const dialog = await screen.findByRole('alertdialog');
    await user.click(within(dialog).getByRole('button', { name: '移除…' }));
    expect(isOpen(tabId)).toBe(true);
    expect(bridge.waiting('worktree_remove')).toEqual([]);

    await user.click(within(dialog).getByRole('button', { name: '移除並關閉' }));
    expect(isOpen(tabId)).toBe(false);
    expect(bridge.waiting('worktree_remove')).toMatchObject([
      { path: PATH, force: true, wait: true },
    ]);
    // The bridge outlives its tab until the removal has answered.
    expect(bridge.close).not.toHaveBeenCalled();
    await removed(bridge, { ok: true, reason: '' });
    expect(await screen.findByText('已移除 worktree fix-login')).toBeInTheDocument();
    expect(bridge.close).toHaveBeenCalled();
    unmount();
  });

  it('says so when something still used the worktree and it stayed', async () => {
    const { user, bridge, tab, unmount } = await strip();
    await user.click(tab.querySelector('[data-tool="close"]') as HTMLElement);
    await holds(bridge, { ahead: 1 });
    const dialog = await screen.findByRole('alertdialog');
    await user.click(within(dialog).getByRole('button', { name: '移除…' }));
    await user.click(within(dialog).getByRole('button', { name: '移除並關閉' }));
    await removed(bridge, { ok: false, reason: 'busy' });
    expect(
      await screen.findByText('有程式正在使用 worktree fix-login，沒有移除。'),
    ).toBeInTheDocument();
    unmount();
  });
});

describe('closing a tab whose worktree is clean', () => {
  it('asks nothing: the worktree goes with the tab, as Claude Code does it', async () => {
    const { user, tabId, bridge, tab, unmount } = await strip();
    await user.click(tab.querySelector('[data-tool="close"]') as HTMLElement);
    await holds(bridge, { changes: 0, ahead: 0 });
    expect(question()).toBeNull();
    expect(isOpen(tabId)).toBe(false);
    expect(bridge.waiting('worktree_remove')).toMatchObject([
      { path: PATH, force: false, wait: true },
    ]);
    await removed(bridge, { ok: true, reason: '' });
    expect(await screen.findByText('已移除 worktree fix-login')).toBeInTheDocument();
    unmount();
  });
});
