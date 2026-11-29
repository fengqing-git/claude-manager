import { screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { openWorktreeTab, showWorktreeList } from '@/features/claudeChat/worktree/worktreeActions';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { NewTabMenu } from './NewTabMenu';
import { useTerminalStore } from './terminalStore';

vi.mock('@/features/claudeChat/worktree/worktreeActions', async (original) => ({
  ...(await original<typeof import('@/features/claudeChat/worktree/worktreeActions')>()),
  openWorktreeTab: vi.fn(() => 'tab-new'),
  showWorktreeList: vi.fn(),
}));

async function openMenu(user: ReturnType<typeof renderWithProviders>['user']) {
  await user.click(await screen.findByRole('button', { name: '新增對話或 Shell' }));
  const menu = await screen.findByRole('menu');
  // The project under the shell says the account's folders are known.
  await within(menu).findByText('~/Developer/app');
  return menu;
}

afterEach(() => {
  useTerminalStore.getState().closeAll();
  useTerminalStore.setState({ recentFolders: [] });
  vi.mocked(openWorktreeTab).mockClear();
  vi.mocked(showWorktreeList).mockClear();
});

describe('the ＋ menu', () => {
  it('is off for a blocked company copy, which cannot start', async () => {
    const base = sampleInstance('work');
    const view = { ...base, status: { ...base.status, copyRestricted: true, copyBlocked: true } };
    const { unmount } = renderWithProviders(<NewTabMenu view={view} />);
    const button = await screen.findByRole('button', {
      name: '這個帳號無法在這裡啟動，所以不能開啟對話',
    });
    expect(button).toBeDisabled();
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    unmount();
  });

  it('offers a worktree tab right under the Claude tab, and the worktrees under the folders', async () => {
    const { user, unmount } = renderWithProviders(<NewTabMenu view={sampleInstance('work')} />);
    const menu = await openMenu(user);
    const names = within(menu)
      .getAllByRole('menuitem')
      .map((item) => item.querySelector('.label')?.textContent);
    expect(names.slice(0, 5)).toEqual([
      '新增 Claude 對話',
      '新增 Claude 對話（Worktree）',
      '新增 Shell',
      '選擇資料夾…',
      'Worktree…',
    ]);
    unmount();
  });

  it('starts a Claude tab with the worktree switch on, in the folder a new tab opens in', async () => {
    const { user, unmount } = renderWithProviders(<NewTabMenu view={sampleInstance('work')} />);
    const menu = await openMenu(user);
    await user.click(within(menu).getByRole('menuitem', { name: '新增 Claude 對話（Worktree）' }));
    expect(openWorktreeTab).toHaveBeenCalledExactlyOnceWith(1, '/Users/me/Developer/app');
    expect(showWorktreeList).not.toHaveBeenCalled();
    unmount();
  });

  it('shows that folder’s worktrees', async () => {
    const { user, unmount } = renderWithProviders(<NewTabMenu view={sampleInstance('work')} />);
    const menu = await openMenu(user);
    await user.click(within(menu).getByRole('menuitem', { name: 'Worktree…' }));
    expect(showWorktreeList).toHaveBeenCalledExactlyOnceWith(1, '/Users/me/Developer/app');
    expect(openWorktreeTab).not.toHaveBeenCalled();
    unmount();
  });

  it('names both in English', async () => {
    const { user, unmount } = renderWithProviders(<NewTabMenu view={sampleInstance('work')} />, {
      language: 'en',
    });
    await user.click(await screen.findByRole('button', { name: 'New conversation or shell' }));
    const menu = await screen.findByRole('menu');
    expect(
      within(menu).getByRole('menuitem', { name: 'New Claude conversation (worktree)' }),
    ).toBeInTheDocument();
    expect(within(menu).getByRole('menuitem', { name: 'Worktrees…' })).toBeInTheDocument();
    unmount();
  });
});
