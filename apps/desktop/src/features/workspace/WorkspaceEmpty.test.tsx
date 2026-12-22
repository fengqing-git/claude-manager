import { screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { InstanceId } from '@/ipc/types';
import { idleAccount } from '@/test/disks';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { noteFolder } from './currentFolder';
import { WorkspaceEmpty } from './WorkspaceEmpty';

afterEach(() => {
  useTerminalStore.getState().closeAll();
});

describe('an account with nothing open', () => {
  it('starts a conversation on this computer, or in a folder of the person’s choosing', async () => {
    const { unmount } = renderWithProviders(<WorkspaceEmpty view={sampleInstance('work')} />);
    expect(await screen.findByRole('heading', { name: '沒有開啟的對話' })).toBeInTheDocument();
    expect(screen.getByText('對話會在這臺電腦開始，不用選資料夾')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '新增 Claude 對話' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '選擇資料夾…' })).toBeInTheDocument();
    expect(screen.queryByText('開啟對話時會自動啟動')).toBeNull();
    unmount();
  });

  it('opens the conversation in the account’s own folder, made on first use', async () => {
    const view = sampleInstance('work');
    const { user, unmount } = renderWithProviders(<WorkspaceEmpty view={view} />);
    await user.click(await screen.findByRole('button', { name: '新增 Claude 對話' }));
    await waitFor(() =>
      expect(Object.values(useTerminalStore.getState().tabs)).toMatchObject([
        { slot: view.instance.slot, kind: 'claude' },
      ]),
    );
    const [tab] = Object.values(useTerminalStore.getState().tabs);
    expect(tab?.cwd).toMatch(/\/Claude Manager\/Work$/);
    unmount();
  });

  it('starts one in the folder chosen in the list, and says which', async () => {
    const website = '/Users/me/Developer/website';
    noteFolder(1, website);
    const { user, unmount } = renderWithProviders(<WorkspaceEmpty view={sampleInstance('work')} />);
    expect(await screen.findByText('對話會在「website」開始')).toBeInTheDocument();
    expect(screen.getByTitle('~/Developer/website')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '新增 Claude 對話' }));
    expect(Object.values(useTerminalStore.getState().tabs)).toMatchObject([
      { slot: 1, kind: 'claude', cwd: website },
    ]);
    unmount();
  });

  it('says a stopped account starts with its first conversation', async () => {
    const { unmount } = renderWithProviders(<WorkspaceEmpty view={sampleInstance('research')} />);
    expect(await screen.findByText('開啟對話時會自動啟動')).toBeInTheDocument();
    unmount();
  });

  it('needs no shared folder to start one', async () => {
    const view = structuredClone(sampleInstance('research'));
    view.instance.id = '0192f7a0-0001-7000-8000-0000000000ff' as InstanceId;
    const { unmount } = renderWithProviders(<WorkspaceEmpty view={view} />);
    expect(await screen.findByRole('button', { name: '新增 Claude 對話' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '選擇資料夾…' })).toBeInTheDocument();
    unmount();
  });

  it('offers no conversation while the disk is missing, and says which way', async () => {
    const view = idleAccount('work');
    view.status.diskMissing = {
      path: '/Volumes/T7/Claude Manager Linux',
      cause: 'notConnected',
      since: '2026-01-02T03:04:05Z',
    };
    const { unmount } = renderWithProviders(<WorkspaceEmpty view={view} />);
    expect(await screen.findByText('磁碟未連接')).toBeVisible();
    expect(screen.queryByRole('button', { name: '新增 Claude 對話' })).toBeNull();
    unmount();
  });

  it('leads to the progress while the sandbox moves', async () => {
    const view = idleAccount('work');
    view.status.state = {
      kind: 'moving',
      to: '/Volumes/T7/Claude Manager Linux',
      stage: 'copying',
      stages: ['preparing', 'copying', 'verifying', 'switching'],
    };
    const { user, unmount } = renderWithProviders(<WorkspaceEmpty view={view} />);
    expect(screen.queryByRole('button', { name: '新增 Claude 對話' })).toBeNull();
    await user.click(await screen.findByRole('button', { name: '檢視進度' }));
    expect(await screen.findByRole('dialog', { name: '搬移「Work」的沙箱' })).toBeVisible();
    unmount();
  });
});
