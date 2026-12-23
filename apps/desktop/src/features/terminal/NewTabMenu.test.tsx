import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { openWorktreeTab, showWorktreeList } from '@/features/claudeChat/worktree/worktreeActions';
import { noteFolder } from '@/features/workspace/currentFolder';
import { createMockConnection } from '@/ipc/mock';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { NewTabMenu } from './NewTabMenu';
import { useTerminalStore } from './terminalStore';

vi.mock('@/features/claudeChat/worktree/worktreeActions', async (original) => ({
  ...(await original<typeof import('@/features/claudeChat/worktree/worktreeActions')>()),
  openWorktreeTab: vi.fn(() => 'tab-new'),
  showWorktreeList: vi.fn(),
}));

const APP = '/Users/me/Developer/app';
const WEBSITE = '/Users/me/Developer/website';
const THIS_COMPUTER = /\/Claude Manager\/Work$/;

const openTabs = () => Object.values(useTerminalStore.getState().tabs);

/** What each item does, and the folder it says it does it in. */
const words = (menu: HTMLElement) =>
  within(menu)
    .getAllByRole('menuitem')
    .map((item) =>
      [item.querySelector('.name') ?? item.querySelector('.label'), item.querySelector('.place')]
        .flatMap((part) => part?.textContent ?? [])
        .join(' → '),
    );

/** The menu once the account's folders are known: `known` is a folder it then names. */
async function openMenu(user: ReturnType<typeof renderWithProviders>['user'], known = 'app') {
  await user.click(await screen.findByRole('button', { name: '新增對話或 Shell' }));
  const menu = await screen.findByRole('menu');
  await within(menu).findAllByText(known);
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
    // Nothing chosen or opened yet: Claude on this computer, the rest in a project.
    expect(words(await openMenu(user))).toEqual([
      '新增 Claude 對話 → 這臺電腦',
      '新增 Claude 對話（Worktree） → app',
      '新增 Shell → app',
      '重新開啟上次關閉的對話',
      '選擇資料夾…',
      'Worktree… → app',
    ]);
    unmount();
  });

  it('starts a Claude tab with the worktree switch on, in the folder a new tab opens in', async () => {
    const { user, unmount } = renderWithProviders(<NewTabMenu view={sampleInstance('work')} />);
    const menu = await openMenu(user);
    await user.click(within(menu).getByRole('menuitem', { name: /^新增 Claude 對話（Worktree）/ }));
    expect(openWorktreeTab).toHaveBeenCalledExactlyOnceWith(1, '/Users/me/Developer/app');
    expect(showWorktreeList).not.toHaveBeenCalled();
    unmount();
  });

  it('shows that folder’s worktrees', async () => {
    const { user, unmount } = renderWithProviders(<NewTabMenu view={sampleInstance('work')} />);
    const menu = await openMenu(user);
    await user.click(within(menu).getByRole('menuitem', { name: /^Worktree…/ }));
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
      within(menu).getByRole('menuitem', { name: /^New Claude conversation \(worktree\)/ }),
    ).toBeInTheDocument();
    expect(within(menu).getByRole('menuitem', { name: /^Worktrees…/ })).toBeInTheDocument();
    unmount();
  });
});

describe('the ＋ menu in a folder', () => {
  it('names the folder once, and keeps this computer a press away', async () => {
    noteFolder(1, WEBSITE);
    const { user, unmount } = renderWithProviders(<NewTabMenu view={sampleInstance('work')} />);
    expect(words(await openMenu(user, 'website'))).toEqual([
      '新增 Claude 對話 → website',
      '新增 Claude 對話（Worktree）',
      '新增 Shell',
      '重新開啟上次關閉的對話',
      '在這臺電腦上',
      '選擇資料夾…',
      'Worktree…',
    ]);
    unmount();
  });

  it('opens Claude, a shell and both worktree items there', async () => {
    noteFolder(1, WEBSITE);
    const { user, unmount } = renderWithProviders(<NewTabMenu view={sampleInstance('work')} />);
    const choose = async (name: RegExp) => {
      const menu = await openMenu(user, 'website');
      await user.click(within(menu).getByRole('menuitem', { name }));
      await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
    };
    await choose(/^新增 Claude 對話（/);
    expect(openWorktreeTab).toHaveBeenCalledExactlyOnceWith(1, WEBSITE);
    await choose(/^Worktree…/);
    expect(showWorktreeList).toHaveBeenCalledExactlyOnceWith(1, WEBSITE);
    await choose(/^新增 Claude 對話(?!（)/);
    await choose(/^新增 Shell/);
    expect(openTabs()).toMatchObject([
      { slot: 1, kind: 'claude', cwd: WEBSITE },
      { slot: 1, kind: 'shell', cwd: WEBSITE },
    ]);
    unmount();
  });

  it('starts one on this computer all the same', async () => {
    noteFolder(1, WEBSITE);
    const { user, unmount } = renderWithProviders(<NewTabMenu view={sampleInstance('work')} />);
    const menu = await openMenu(user, 'website');
    await user.click(within(menu).getByRole('menuitem', { name: '在這臺電腦上新增 Claude 對話' }));
    await waitFor(() =>
      expect(openTabs()).toMatchObject([
        { kind: 'claude', cwd: expect.stringMatching(THIS_COMPUTER) },
      ]),
    );
    unmount();
  });

  it('leaves that folder out of the recent ones, which are for going elsewhere', async () => {
    useTerminalStore.setState({ recentFolders: [WEBSITE, APP] });
    noteFolder(1, `${WEBSITE}/`);
    const { user, unmount } = renderWithProviders(<NewTabMenu view={sampleInstance('work')} />);
    expect(words(await openMenu(user, 'website')).slice(7)).toEqual(['app']);
    unmount();
  });

  it('tells it from another folder of the same name', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const other = '/Users/me/Clients/website';
    await connection.client.call('folder.add', { path: other, instances: [ids.work] });
    noteFolder(1, other);
    const { user, unmount } = renderWithProviders(<NewTabMenu view={sampleInstance('work')} />, {
      connection,
    });
    expect(words(await openMenu(user, 'website · Clients'))[0]).toBe(
      '新增 Claude 對話 → website · Clients',
    );
    unmount();
  });

  it('goes back to this computer when the folder is no longer the account’s to open', async () => {
    // It was replaced by another folder of that name, so the account lost it.
    noteFolder(1, '/Users/me/Developer/legacy-api');
    const { user, unmount } = renderWithProviders(<NewTabMenu view={sampleInstance('work')} />);
    const menu = await openMenu(user);
    expect(words(menu).slice(0, 5)).toEqual([
      '新增 Claude 對話 → 這臺電腦',
      '新增 Claude 對話（Worktree） → app',
      '新增 Shell',
      '重新開啟上次關閉的對話',
      '選擇資料夾…',
    ]);
    unmount();
  });

  it('opens a shell on this computer beside a conversation there, a worktree in a project', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const home = await connection.client.call('folder.workspace', { instance: ids.work });
    useTerminalStore.getState().openTab(1, 'claude', home.path);
    const { user, unmount } = renderWithProviders(<NewTabMenu view={sampleInstance('work')} />, {
      connection,
    });
    const menu = await openMenu(user);
    expect(words(menu).slice(0, 5)).toEqual([
      '新增 Claude 對話 → 這臺電腦',
      '新增 Claude 對話（Worktree） → app',
      '新增 Shell',
      '重新開啟上次關閉的對話',
      '選擇資料夾…',
    ]);
    await user.click(within(menu).getByRole('menuitem', { name: /^新增 Shell/ }));
    await waitFor(() => expect(openTabs()).toHaveLength(2));
    expect(openTabs()[1]).toMatchObject({ kind: 'shell', cwd: home.path });
    unmount();
  });
});
