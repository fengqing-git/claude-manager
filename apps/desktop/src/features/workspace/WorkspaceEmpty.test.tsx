import { screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { InstanceId } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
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
});
