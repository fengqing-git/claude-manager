import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { OverviewPage } from '@/features/accounts/OverviewPage';
import { noteFolder } from '@/features/workspace/currentFolder';
import { queryKeys } from '@/ipc/queryKeys';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { NewTabMenu } from './NewTabMenu';
import { openTerminalTab } from './tabActions';
import { useTerminalStore } from './terminalStore';

// Tests run with the chat view off; these are about what the app ships with.
vi.mock('@/features/claudeChat/featureFlag', () => ({ CHAT_BY_DEFAULT: true }));

const openTabs = () => Object.values(useTerminalStore.getState().tabs);

async function openNewTabMenu(user: ReturnType<typeof renderWithProviders>['user']) {
  await user.click(await screen.findByRole('button', { name: '新增對話或 Shell' }));
  const menu = await screen.findByRole('menu');
  // The project a shell opens in says the account's folders are known.
  await within(menu).findAllByText('app');
  return menu;
}

afterEach(() => {
  useTerminalStore.getState().closeAll();
  useTerminalStore.setState({ recentFolders: [] });
});

describe('a new Claude tab', () => {
  it('opens on this computer with the chat view from the list’s ＋', async () => {
    const { user, unmount } = renderWithProviders(<NewTabMenu view={sampleInstance('work')} />);
    const menu = await openNewTabMenu(user);
    const item = within(menu).getByRole('menuitem', { name: /^新增 Claude 對話(?!（)/ });
    expect(item).toHaveTextContent('這臺電腦');
    await user.click(item);
    await waitFor(() =>
      expect(openTabs()).toMatchObject([
        {
          slot: 1,
          kind: 'claude',
          cwd: expect.stringMatching(/\/Claude Manager\/Work$/),
          chat: true,
        },
      ]),
    );
    unmount();
  });

  it('opens with the chat view from an account’s menu', async () => {
    const { user, router, queryClient, unmount } = renderWithProviders(<OverviewPage />);
    const actions = await screen.findByRole('button', { name: 'Work 的動作' });
    await waitFor(() => expect(queryClient.getQueryData(queryKeys.folders)).toBeDefined());
    await user.click(actions);
    await user.click(await screen.findByRole('menuitem', { name: '新增 Claude 對話' }));
    await waitFor(() =>
      expect(openTabs()).toMatchObject([
        {
          slot: 1,
          kind: 'claude',
          cwd: expect.stringMatching(/\/Claude Manager\/Work$/),
          chat: true,
        },
      ]),
    );
    await waitFor(() => expect(router.state.location.pathname).toBe('/accounts/1'));
    unmount();
  });

  it('opens from an account’s menu in the folder that account is in, not another’s', async () => {
    const website = '/Users/me/Developer/website';
    noteFolder(1, website);
    const { user, queryClient, unmount } = renderWithProviders(<OverviewPage />);
    const actionsOf = (name: string) => screen.findByRole('button', { name: `${name} 的動作` });
    await actionsOf('Work');
    await waitFor(() => expect(queryClient.getQueryData(queryKeys.folders)).toBeDefined());
    await user.click(await actionsOf('Work'));
    await user.click(await screen.findByRole('menuitem', { name: '新增 Claude 對話' }));
    await waitFor(() => expect(openTabs()).toMatchObject([{ slot: 1, cwd: website }]));
    unmount();
  });
});

describe('a new shell tab', () => {
  it('stays a terminal', async () => {
    const { user, unmount } = renderWithProviders(<NewTabMenu view={sampleInstance('work')} />);
    const menu = await openNewTabMenu(user);
    await user.click(within(menu).getByRole('menuitem', { name: /新增 Shell/ }));
    expect(openTabs()).toMatchObject([{ slot: 1, kind: 'shell', chat: false }]);
    unmount();
  });
});

describe('a tab that starts in a worktree', () => {
  const launch = { name: 'fix-login', base: 'fresh', setsBase: false, isExisting: true } as const;

  it('carries what its `claude` starts with, and always has the chat view that follows it', () => {
    const id = openTerminalTab(1, 'claude', '/Users/me/Developer/app', { worktree: launch });
    expect(useTerminalStore.getState().tabs[id]).toMatchObject({
      kind: 'claude',
      chat: true,
      worktree: launch,
    });
    expect(useTerminalStore.getState().active[1]).toBe(id);
  });

  it('is never a shell', () => {
    const id = openTerminalTab(1, 'shell', '/Users/me/Developer/app', { worktree: launch });
    expect(useTerminalStore.getState().tabs[id]).toMatchObject({ kind: 'shell', chat: false });
    expect(useTerminalStore.getState().tabs[id]).not.toHaveProperty('worktree');
  });

  it('leaves a tab opened without one as it always was', () => {
    const id = openTerminalTab(1, 'claude', '/Users/me/Developer/app');
    expect(useTerminalStore.getState().tabs[id]).not.toHaveProperty('worktree');
  });
});
