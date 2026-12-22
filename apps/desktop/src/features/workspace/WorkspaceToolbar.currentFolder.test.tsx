import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { useAccountActions } from '@/features/accounts/useAccountActions';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { InstanceView } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { noteFolder } from './currentFolder';
import { useOpenTab } from './useOpenTab';
import { WorkspaceToolbar } from './WorkspaceToolbar';

function Toolbar({ view }: { view: InstanceView }) {
  const actions = useAccountActions(view);
  const tabs = useOpenTab(view);
  return <WorkspaceToolbar view={view} actions={actions} tabs={tabs} />;
}

describe('the workspace’s ⋯ menu', () => {
  const website = '/Users/me/Developer/website';
  afterEach(() => useTerminalStore.getState().closeAll());

  it('opens a conversation and a shell in the current folder, and names it', async () => {
    noteFolder(1, website);
    const { user, unmount } = renderWithProviders(<Toolbar view={sampleInstance('work')} />);
    const choose = async (name: RegExp) => {
      await user.click(await screen.findByRole('button', { name: '更多動作' }));
      const menu = await screen.findByRole('menu', { name: '更多動作' });
      await within(menu).findByText('website');
      await user.click(within(menu).getByRole('menuitem', { name }));
      await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
    };
    await choose(/^新增 Claude 對話/);
    await choose(/^新增 Shell/);
    expect(Object.values(useTerminalStore.getState().tabs)).toMatchObject([
      { slot: 1, kind: 'claude', cwd: website },
      { slot: 1, kind: 'shell', cwd: website },
    ]);
    unmount();
  });
});
